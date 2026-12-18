use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{
    sync_channel, Receiver, SyncSender, TrySendError,
};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use crate::engine::ManagedChild;
use crate::util;

const MAX_PENDING_LINE_BYTES: usize = 32 * 1024;
/// Bounded UI event queue. Each event is itself bounded to 32 KiB, so worst
/// case buffered UI text stays under ~8 MiB even if the UI thread stalls.
const MAX_CHANNEL_EVENTS: usize = 256;
/// Absolute wall-clock ceiling for a single render.
const MAX_RENDER_DURATION: Duration = Duration::from_secs(12 * 60 * 60);
/// Fail renders whose stdout/stderr has been completely silent this long.
const RENDER_STALL_TIMEOUT: Duration = Duration::from_secs(10 * 60);
const READER_JOIN_TIMEOUT: Duration = Duration::from_millis(250);
/// Cap staged clip-sequence exports so a runaway engine cannot make the
/// commit plan allocate without bound.
const MAX_STAGE_FILES: usize = 10_000;
/// Keep individual console/progress events small even if the child emits a
/// very long line. The pipe pump already caps pending lines at 32 KiB.
const MAX_EVENT_LINE_BYTES: usize = 4096;
const MAX_PROGRESS_TITLE_CHARS: usize = 256;

#[derive(Debug, Clone)]
pub enum JobEvent {
    Line(String),
    Progress {
        title: String,
        done: f64,
        total: f64,
        eta: f64,
    },
    Done {
        ok: bool,
        code: Option<i32>,
        output: PathBuf,
        seconds: f64,
        error: Option<String>,
    },
}

pub struct JobSpec {
    pub exe: PathBuf,
    pub input: PathBuf,
    pub output: PathBuf,
    pub args: Vec<String>,
    pub multi_file_output: bool,
}

pub enum CancelOutcome {
    Clean,
    Removed,
    CleanupFailed(String),
}

pub struct Job {
    child: Option<ManagedChild>,
    pub rx: Receiver<JobEvent>,
    readers: Vec<thread::JoinHandle<()>>,
    temp_file: Option<PathBuf>,
    stage_dir: Option<util::TempDirGuard>,
    final_output: PathBuf,
    multi_file_output: bool,
    started: Instant,
    last_activity_ms: Arc<AtomicU64>,
}

impl Job {
    pub fn start(spec: JobSpec) -> Result<Job, String> {
        let input = util::resolve_abs_path(&spec.input)?;
        let final_output = util::resolve_abs_path(&spec.output)?;
        let output_parent = final_output
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .ok_or_else(|| "The output path needs a folder.".to_owned())?
            .to_path_buf();
        std::fs::create_dir_all(&output_parent)
            .map_err(|e| format!("Could not create the output folder: {e}"))?;
        let parent_meta = std::fs::symlink_metadata(&output_parent)
            .map_err(|e| format!("Could not inspect the output folder: {e}"))?;
        if !parent_meta.is_dir() || util::is_reparse_metadata(&parent_meta) {
            return Err("The output folder is not a plain directory.".to_owned());
        }

        let (target_arg, temp_file, stage_dir) = if spec.multi_file_output {
            let stage = util::TempDirGuard::create_in(&output_parent, "stage")?;
            let target = stage.path().join(util::file_name_or_default(&final_output));
            (target, None, Some(stage))
        } else {
            let temp = sibling_temp(&final_output, &input)?;
            (temp.clone(), Some(temp), None)
        };

        let mut cmd = std::process::Command::new(&spec.exe);
        cmd.arg(&input)
            .arg("-o")
            .arg(&target_arg)
            .args(&spec.args)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        util::secure_engine_command(&mut cmd);

        let mut child = ManagedChild::spawn(&mut cmd).map_err(|e| {
            format!("Could not start {}: {e}", spec.exe.display())
        })?;

        let (tx, rx) = sync_channel(MAX_CHANNEL_EVENTS);
        let started = Instant::now();
        let last_activity_ms = Arc::new(AtomicU64::new(0));
        let mut readers = Vec::new();
        if let Some(stdout) = child.take_stdout() {
            readers.push(spawn_pump(
                stdout,
                tx.clone(),
                Arc::clone(&last_activity_ms),
                started,
            ));
        }
        if let Some(stderr) = child.take_stderr() {
            readers.push(spawn_pump(
                stderr,
                tx,
                Arc::clone(&last_activity_ms),
                started,
            ));
        }

        Ok(Job {
            child: Some(child),
            rx,
            readers,
            temp_file,
            stage_dir,
            final_output,
            multi_file_output: spec.multi_file_output,
            started,
            last_activity_ms,
        })
    }

    /// Poll once per frame. Returns the final event exactly once.
    pub fn poll(&mut self) -> Option<JobEvent> {
        let (status, timed_out_reason) = {
            let child = self.child.as_mut()?;
            match child.try_wait() {
                Ok(Some(status)) => (Some(status), None),
                Ok(None) => {
                    let elapsed = self.started.elapsed();
                    let active_ms = self.last_activity_ms.load(Ordering::Relaxed);
                    let quiet_for = elapsed.saturating_sub(Duration::from_millis(active_ms));
                    let reason = if elapsed > MAX_RENDER_DURATION {
                        Some("Render exceeded the maximum allowed duration and was stopped.".to_owned())
                    } else if quiet_for > RENDER_STALL_TIMEOUT {
                        Some("Render made no progress for too long and was stopped.".to_owned())
                    } else {
                        None
                    };
                    (None, reason)
                }
                Err(e) => (None, Some(format!("Failed while waiting for render: {e}"))),
            }
        };

        if let Some(reason) = timed_out_reason {
            if let Some(child) = self.child.as_mut() {
                child.terminate_and_wait();
            }
            self.child = None;
            self.join_readers();
            let mut error = reason;
            if let Some(cleanup_err) = self.cleanup_partial() {
                error.push_str(&format!(" Could not remove partial output: {cleanup_err}"));
            }
            return Some(JobEvent::Done {
                ok: false,
                code: None,
                output: self.final_output.clone(),
                seconds: self.started.elapsed().as_secs_f64(),
                error: Some(error),
            });
        }

        let status = status?;
        self.child = None;
        self.join_readers();
        let seconds = self.started.elapsed().as_secs_f64();
        let mut ok = status.success();
        let mut error: Option<String> = None;

        if ok {
            let result = if self.multi_file_output {
                match &self.stage_dir {
                    Some(stage) => commit_multi_file_output(stage.path(), &self.final_output),
                    None => Err("Staging folder was unavailable.".to_owned()),
                }
            } else {
                match &self.temp_file {
                    Some(temp) => replace_output_safely(temp, &self.final_output),
                    None => Err("Temporary render path was unavailable.".to_owned()),
                }
            };

            match result {
                Ok(()) => {
                    if !self.multi_file_output {
                        self.temp_file = None;
                    } else {
                        self.cleanup_stage_after_commit();
                    }
                }
                Err(e) => {
                    ok = false;
                    let mut message = format!("Could not finalize export: {e}");
                    if let Some(cleanup_err) = self.cleanup_partial() {
                        message.push_str(&format!(
                            " Could not remove partial output: {cleanup_err}"
                        ));
                    }
                    error = Some(message);
                }
            }
        } else {
            let mut message = format!("Auto-Editor exited with code {:?}.", status.code());
            if let Some(cleanup_err) = self.cleanup_partial() {
                message.push_str(&format!(" Could not remove partial output: {cleanup_err}"));
            }
            error = Some(message);
        }

        Some(JobEvent::Done {
            ok,
            code: status.code(),
            output: self.final_output.clone(),
            seconds,
            error,
        })
    }

    /// Kill the process tree, reap it, and remove any partial render. Reports
    /// whether a partial existed and whether cleanup actually succeeded.
    pub fn cancel(&mut self) -> CancelOutcome {
        if let Some(child) = self.child.as_mut() {
            child.terminate_and_wait();
            self.child = None;
            self.join_readers();
        }
        let had_partial = self.has_partial();
        match self.cleanup_partial() {
            None => {
                if had_partial {
                    CancelOutcome::Removed
                } else {
                    CancelOutcome::Clean
                }
            }
            Some(err) => CancelOutcome::CleanupFailed(err),
        }
    }

    fn join_readers(&mut self) {
        let deadline = Instant::now() + READER_JOIN_TIMEOUT;
        let handles = std::mem::take(&mut self.readers);
        for handle in handles {
            while !handle.is_finished() && Instant::now() < deadline {
                thread::sleep(Duration::from_millis(4));
            }
            if handle.is_finished() {
                let _ = handle.join();
            }
            // Otherwise the reader thread detaches; terminating the job tree
            // closes its pipe so it exits promptly on its own.
        }
    }

    fn has_partial(&self) -> bool {
        if let Some(temp) = &self.temp_file {
            if std::fs::symlink_metadata(temp).is_ok() {
                return true;
            }
        }
        if let Some(stage) = &self.stage_dir {
            if let Ok(mut entries) = std::fs::read_dir(stage.path()) {
                if entries.next().is_some() {
                    return true;
                }
            }
        }
        false
    }

    fn cleanup_partial(&mut self) -> Option<String> {
        let mut errors = Vec::new();
        if let Some(temp) = self.temp_file.take() {
            if let Err(e) = remove_file_checked(&temp) {
                errors.push(e);
            }
        }
        if let Some(mut stage) = self.stage_dir.take() {
            if let Err(e) = stage.cleanup_checked() {
                errors.push(format!(
                    "staging folder {} could not be removed: {e}",
                    stage.path().display()
                ));
            }
        }
        if errors.is_empty() {
            None
        } else {
            Some(errors.join("; "))
        }
    }

    fn cleanup_stage_after_commit(&mut self) {
        if let Some(mut stage) = self.stage_dir.take() {
            if stage.cleanup_checked().is_err() {
                // Committed output is already in place; the checked cleanup
                // refused (e.g. a swapped reparse point), so leave it alone
                // rather than traversing anything outside our workspace.
            }
        }
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        if let Some(child) = self.child.as_mut() {
            child.terminate_and_wait();
            self.child = None;
        }
        let _ = self.cleanup_partial();
    }
}

fn remove_file_checked(path: &Path) -> Result<(), String> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("{} could not be removed: {e}", path.display())),
    }
}

fn sibling_temp(output: &Path, input: &Path) -> Result<PathBuf, String> {
    let dir = output
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .or_else(|| input.parent())
        .ok_or_else(|| "The output path needs a folder.".to_owned())?;

    let stem = util::stem_or_default(output);
    let ext = output
        .extension()
        .or_else(|| input.extension())
        .and_then(|s| s.to_str())
        .filter(|e| !e.is_empty())
        .unwrap_or("mp4");

    Ok(dir.join(format!(
        ".{stem}.auto-edit-{}.{ext}",
        util::random_token()
    )))
}

fn validate_destination(dest: &Path) -> Result<(), String> {
    match std::fs::symlink_metadata(dest) {
        Ok(meta) => {
            if meta.file_type().is_symlink() || util::is_reparse_metadata(&meta) {
                return Err(
                    "Refusing to replace an output path that is a symbolic link or reparse point."
                        .to_owned(),
                );
            }
            if meta.is_dir() {
                return Err("Output destination is a directory.".to_owned());
            }
            if !meta.is_file() {
                return Err("Output destination is not a regular file.".to_owned());
            }
            Ok(())
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("Could not inspect output destination: {e}")),
    }
}

/// Validate a planned destination under the output root without letting an
/// intermediate junction/symlink component redirect a nested write elsewhere.
fn validate_destination_under(root: &Path, rel: &Path) -> Result<(), String> {
    let mut prefix = root.to_path_buf();
    let components: Vec<std::path::Component<'_>> = rel.components().collect();
    if components.is_empty() {
        return Err("Staged output contains an empty relative path.".to_owned());
    }
    for (index, component) in components.iter().enumerate() {
        let std::path::Component::Normal(part) = component else {
            return Err("Staged output contains an unsafe relative path.".to_owned());
        };
        prefix.push(part);
        if index + 1 == components.len() {
            validate_destination(&prefix)?;
        } else {
            match std::fs::symlink_metadata(&prefix) {
                Ok(meta) => {
                    if !meta.is_dir() || util::is_reparse_metadata(&meta) {
                        return Err(
                            "Output path component is not a plain directory.".to_owned()
                        );
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => {
                    return Err(format!("Could not inspect output folder: {e}"));
                }
            }
        }
    }
    Ok(())
}

/// Atomic single-file replacement. On Windows uses ReplaceFileW (which keeps
/// the original destination intact if replacement fails) with a random hidden
/// backup file removed only after success. Errors are always reported; a failed
/// replacement never reports success with a temporary path.
pub(crate) fn replace_output_safely(temp: &Path, final_output: &Path) -> Result<(), String> {
    let temp_meta = std::fs::symlink_metadata(temp)
        .map_err(|e| format!("Rendered file is missing: {e}"))?;
    if !temp_meta.is_file()
        || temp_meta.file_type().is_symlink()
        || util::is_reparse_metadata(&temp_meta)
    {
        return Err("Rendered output is not a regular file.".to_owned());
    }
    validate_destination(final_output)?;
    let parent = final_output
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or_else(|| "Output destination has no folder.".to_owned())?;

    if std::fs::symlink_metadata(final_output).is_ok() {
        let backup = parent.join(format!(
            ".{}.bak-{}",
            util::file_name_or_default(final_output),
            util::random_token()
        ));
        replace_existing(temp, final_output, &backup)
    } else {
        move_into_place(temp, final_output)
    }
}

fn restore_backup_if_needed(dest: &Path, backup: &Path) -> Result<(), String> {
    let dest_exists = std::fs::symlink_metadata(dest).is_ok();
    let backup_exists = std::fs::symlink_metadata(backup).is_ok();
    if dest_exists {
        if backup_exists {
            let _ = std::fs::remove_file(backup);
        }
        return Ok(());
    }
    if backup_exists {
        std::fs::rename(backup, dest)
            .map_err(|e| format!("previous file remains at {}: {e}", backup.display()))?;
        return Ok(());
    }
    Err("destination file is missing and no backup exists".to_owned())
}

#[cfg(windows)]
fn replace_existing(temp: &Path, dest: &Path, backup: &Path) -> Result<(), String> {
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::Storage::FileSystem::{
        ReplaceFileW, REPLACEFILE_IGNORE_MERGE_ERRORS, REPLACEFILE_WRITE_THROUGH,
    };

    let dest_w = HSTRING::from(dest.as_os_str());
    let temp_w = HSTRING::from(temp.as_os_str());
    let backup_w = HSTRING::from(backup.as_os_str());
    let result = unsafe {
        ReplaceFileW(
            PCWSTR(dest_w.as_ptr()),
            PCWSTR(temp_w.as_ptr()),
            PCWSTR(backup_w.as_ptr()),
            REPLACEFILE_WRITE_THROUGH | REPLACEFILE_IGNORE_MERGE_ERRORS,
            None,
            None,
        )
    };
    match result {
        Ok(()) => {
            let _ = std::fs::remove_file(backup);
            Ok(())
        }
        Err(e) => match restore_backup_if_needed(dest, backup) {
            Ok(()) => Err(format!("Could not replace existing output file: {e}")),
            Err(rollback) => Err(format!(
                "Could not replace existing output file: {e}; rollback failed: {rollback}"
            )),
        },
    }
}

#[cfg(not(windows))]
fn replace_existing(temp: &Path, dest: &Path, backup: &Path) -> Result<(), String> {
    std::fs::rename(dest, backup).map_err(|e| format!("Could not back up existing file: {e}"))?;
    match std::fs::rename(temp, dest) {
        Ok(()) => {
            let _ = std::fs::remove_file(backup);
            Ok(())
        }
        Err(e) => match restore_backup_if_needed(dest, backup) {
            Ok(()) => Err(format!("Could not replace existing output file: {e}")),
            Err(rollback) => Err(format!(
                "Could not replace existing output file: {e}; rollback failed: {rollback}"
            )),
        },
    }
}

#[cfg(windows)]
fn move_into_place(temp: &Path, dest: &Path) -> Result<(), String> {
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_WRITE_THROUGH};

    let temp_w = HSTRING::from(temp.as_os_str());
    let dest_w = HSTRING::from(dest.as_os_str());
    unsafe {
        MoveFileExW(
            PCWSTR(temp_w.as_ptr()),
            PCWSTR(dest_w.as_ptr()),
            MOVEFILE_WRITE_THROUGH,
        )
    }
    .map_err(|e| format!("Could not move rendered output into place: {e}"))
}

#[cfg(not(windows))]
fn move_into_place(temp: &Path, dest: &Path) -> Result<(), String> {
    std::fs::rename(temp, dest).map_err(|e| format!("Could not move rendered output into place: {e}"))
}

/// Stage multi-file exports (clip-sequence) in a private same-volume folder,
/// then commit every produced file with backup/rollback so a failure never
/// leaves a silently partial export.
pub(crate) fn commit_multi_file_output(stage_dir: &Path, final_output: &Path) -> Result<(), String> {
    let final_dir = final_output
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or_else(|| "Output destination has no folder.".to_owned())?;
    let mut relative_files = Vec::new();
    collect_stage_files(stage_dir, stage_dir, &mut relative_files, 0)?;
    relative_files.sort();
    if relative_files.is_empty() {
        return Err("Auto-Editor did not produce any output files.".to_owned());
    }

    let mut plan: Vec<(PathBuf, PathBuf)> = Vec::with_capacity(relative_files.len());
    for rel in relative_files {
        if rel.components().any(|c| {
            matches!(
                c,
                std::path::Component::ParentDir
                    | std::path::Component::RootDir
                    | std::path::Component::Prefix(_)
            )
        }) {
            return Err("Staged output contains an unsafe relative path.".to_owned());
        }
        let src = stage_dir.join(&rel);
        let dest = final_dir.join(&rel);
        validate_destination_under(final_dir, &rel)?;
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Could not create output folder: {e}"))?;
        }
        plan.push((src, dest));
    }

    let mut committed: Vec<(PathBuf, Option<PathBuf>)> = Vec::with_capacity(plan.len());
    for (src, dest) in &plan {
        let backup = if std::fs::symlink_metadata(dest).is_ok() {
            let parent = dest.parent().unwrap_or_else(|| Path::new("."));
            let backup = parent.join(format!(
                ".{}.bak-{}",
                util::file_name_or_default(dest),
                util::random_token()
            ));
            if let Err(e) = std::fs::rename(dest, &backup) {
                return Err(rollback_committed(
                    committed,
                    format!("Could not stage existing file {}: {e}", dest.display()),
                ));
            }
            Some(backup)
        } else {
            None
        };

        if let Err(e) = move_into_place(src, dest) {
            let mut message = format!("Could not finalize {}: {e}", dest.display());
            if let Some(b) = &backup {
                if let Err(re) = std::fs::rename(b, dest) {
                    message.push_str(&format!(
                        " (previous file remains at {}: {re})",
                        b.display()
                    ));
                }
            }
            return Err(rollback_committed(committed, message));
        }
        committed.push((dest.clone(), backup));
    }

    for (_, backup) in committed {
        if let Some(backup) = backup {
            let _ = std::fs::remove_file(backup);
        }
    }
    Ok(())
}

fn collect_stage_files(
    root: &Path,
    dir: &Path,
    out: &mut Vec<PathBuf>,
    depth: usize,
) -> Result<(), String> {
    if depth > 8 {
        return Err("Staged output is nested too deeply.".to_owned());
    }
    let entries = std::fs::read_dir(dir)
        .map_err(|e| format!("Could not inspect staged output: {e}"))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("Could not inspect staged output: {e}"))?;
        let path = entry.path();
        let meta = std::fs::symlink_metadata(&path)
            .map_err(|e| format!("Could not inspect staged output: {e}"))?;
        if meta.file_type().is_symlink() || util::is_reparse_metadata(&meta) {
            return Err("Staged output contains a symbolic link or reparse point.".to_owned());
        }
        if meta.is_dir() {
            collect_stage_files(root, &path, out, depth + 1)?;
        } else if meta.is_file() {
            if out.len() >= MAX_STAGE_FILES {
                return Err("Staged output contains too many files.".to_owned());
            }
            let rel = path
                .strip_prefix(root)
                .map_err(|_| "Staged output path escaped its folder.".to_owned())?;
            out.push(rel.to_path_buf());
        } else {
            return Err("Staged output contains an unsupported filesystem entry.".to_owned());
        }
    }
    Ok(())
}

fn rollback_committed(committed: Vec<(PathBuf, Option<PathBuf>)>, base: String) -> String {
    let mut problems = Vec::new();
    for (dest, backup) in committed.into_iter().rev() {
        if let Some(backup) = backup {
            if let Err(e) = std::fs::remove_file(&dest) {
                if e.kind() != std::io::ErrorKind::NotFound {
                    problems.push(format!("could not remove {}: {e}", dest.display()));
                }
            }
            if let Err(e) = std::fs::rename(&backup, &dest) {
                problems.push(format!(
                    "could not restore {} from {}: {e}",
                    dest.display(),
                    backup.display()
                ));
            }
        } else if let Err(e) = std::fs::remove_file(&dest) {
            if e.kind() != std::io::ErrorKind::NotFound {
                problems.push(format!("could not remove {}: {e}", dest.display()));
            }
        }
    }
    if problems.is_empty() {
        base
    } else {
        format!("{base}; rollback problems: {}", problems.join("; "))
    }
}

fn spawn_pump<R: Read + Send + 'static>(
    mut pipe: R,
    tx: SyncSender<JobEvent>,
    last_activity_ms: Arc<AtomicU64>,
    started: Instant,
) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        let mut pending: Vec<u8> = Vec::new();
        let mut chunk = [0u8; 8192];

        loop {
            let read = match pipe.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(n) => n,
            };
            let elapsed_ms = started.elapsed().as_millis().min(u64::MAX as u128) as u64;
            last_activity_ms.fetch_max(elapsed_ms.max(1), Ordering::Relaxed);
            pending.extend_from_slice(&chunk[..read]);

            while let Some(end) = pending.iter().position(|&b| b == b'\r' || b == b'\n') {
                let mut raw: Vec<u8> = pending.drain(..=end).collect();
                raw.pop();
                let text = util::sanitize_terminal_text(&String::from_utf8_lossy(&raw));
                let line = text.trim();
                if !line.is_empty() && !emit_bounded(&tx, parse_line(line)) {
                    return;
                }
            }

            if pending.len() > MAX_PENDING_LINE_BYTES {
                let text = util::sanitize_terminal_text(&String::from_utf8_lossy(&pending));
                pending.clear();
                let line = text.trim();
                if !line.is_empty() && !emit_bounded(&tx, parse_line(line)) {
                    return;
                }
            }
        }

        if !pending.is_empty() {
            let text = util::sanitize_terminal_text(&String::from_utf8_lossy(&pending));
            let line = text.trim();
            if !line.is_empty() {
                let _ = emit_bounded(&tx, parse_line(line));
            }
        }
    })
}

/// Non-blocking bounded send: drops events under backpressure instead of
/// blocking the pipe reader (which would stall the child) or growing memory.
/// Returns false only when the receiver is gone and the pump should exit.
fn emit_bounded(tx: &SyncSender<JobEvent>, event: JobEvent) -> bool {
    match tx.try_send(event) {
        Ok(()) => true,
        Err(TrySendError::Full(_)) => true,
        Err(TrySendError::Disconnected(_)) => false,
    }
}

pub fn parse_line(line: &str) -> JobEvent {
    let line = bounded_line(line);
    let fields: Vec<&str> = line.rsplitn(4, '~').collect();
    if fields.len() == 4 {
        if let (Ok(eta), Ok(total), Ok(done)) = (
            fields[0].trim().parse::<f64>(),
            fields[1].trim().parse::<f64>(),
            fields[2].trim().parse::<f64>(),
        ) {
            if eta.is_finite() && total.is_finite() && done.is_finite() {
                // Defense in depth: direct callers bypass the pipe sanitizer.
                let title: String = util::sanitize_terminal_text(fields[3].trim())
                    .chars()
                    .take(MAX_PROGRESS_TITLE_CHARS)
                    .collect();
                return JobEvent::Progress {
                    title,
                    done,
                    total,
                    eta,
                };
            }
        }
    }
    JobEvent::Line(util::sanitize_terminal_text(line))
}

fn bounded_line(line: &str) -> &str {
    if line.len() <= MAX_EVENT_LINE_BYTES {
        return line;
    }
    let mut end = MAX_EVENT_LINE_BYTES;
    while end > 0 && !line.is_char_boundary(end) {
        end -= 1;
    }
    &line[..end]
}
