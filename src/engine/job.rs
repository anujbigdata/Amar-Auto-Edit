use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::thread;
use std::time::Instant;

use crate::util;

const MAX_PENDING_LINE_BYTES: usize = 32 * 1024;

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
    },
}

pub struct JobSpec {
    pub exe: PathBuf,
    pub input: PathBuf,
    pub output: PathBuf,
    pub args: Vec<String>,
    pub multi_file_output: bool,
}

pub struct Job {
    child: Option<Child>,
    pub rx: Receiver<JobEvent>,
    temp: PathBuf,
    final_output: PathBuf,
    multi_file_output: bool,
    started: Instant,
}

impl Job {
    pub fn start(spec: JobSpec) -> Result<Job, String> {
        let input = util::resolve_abs_path(&spec.input);
        let final_output = util::resolve_abs_path(&spec.output);
        let target_arg = if spec.multi_file_output {
            final_output.clone()
        } else {
            sibling_temp(&final_output, &input)?
        };

        let mut cmd = Command::new(&spec.exe);
        cmd.arg(&input)
            .arg("-o")
            .arg(&target_arg)
            .args(&spec.args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(dir) = input.parent() {
            cmd.current_dir(dir);
        }
        util::configure_silent_command(&mut cmd);

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("Could not start {}: {e}", spec.exe.display()))?;

        let (tx, rx) = channel();
        if let Some(stdout) = child.stdout.take() {
            pump(stdout, tx.clone());
        }
        if let Some(stderr) = child.stderr.take() {
            pump(stderr, tx);
        }

        Ok(Job {
            child: Some(child),
            rx,
            temp: target_arg,
            final_output,
            multi_file_output: spec.multi_file_output,
            started: Instant::now(),
        })
    }

    /// Poll once per frame. Returns the final event exactly once.
    pub fn poll(&mut self) -> Option<JobEvent> {
        let status = self.child.as_mut()?.try_wait().ok().flatten()?;
        self.child = None;

        let ok = status.success();
        let mut output = self.final_output.clone();

        if !self.multi_file_output {
            if ok {
                if let Err(_err) = replace_output_safely(&self.temp, &self.final_output) {
                    output = self.temp.clone();
                }
            } else {
                let _ = std::fs::remove_file(&self.temp);
            }
        }

        Some(JobEvent::Done {
            ok,
            code: status.code(),
            output,
            seconds: self.started.elapsed().as_secs_f64(),
        })
    }

    /// Kill the process, reap it, and remove the partial render.
    pub fn cancel(&mut self) -> bool {
        let Some(mut child) = self.child.take() else {
            return false;
        };
        let _ = child.kill();
        let _ = child.wait();
        if self.multi_file_output {
            return false;
        }
        let removed = self.temp.is_file();
        let _ = std::fs::remove_file(&self.temp);
        removed
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
            if !self.multi_file_output {
                let _ = std::fs::remove_file(&self.temp);
            }
        }
    }
}

/// Replace `final_output` with `temp` without permanently deleting an existing
/// destination file if the move fails (e.g., locked by another application).
fn replace_output_safely(temp: &Path, final_output: &Path) -> Result<(), std::io::Error> {
    if let Ok(meta) = std::fs::symlink_metadata(final_output) {
        if meta.is_dir() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::AlreadyExists,
                "Destination is a directory",
            ));
        }
        let backup = final_output.with_file_name(format!(
            ".{}.bak-{}",
            util::file_name_or_default(final_output),
            util::next_unique_token()
        ));
        std::fs::rename(final_output, &backup)?;
        match std::fs::rename(temp, final_output) {
            Ok(()) => {
                let _ = std::fs::remove_file(&backup);
                Ok(())
            }
            Err(e) => {
                // Roll back so the user's previous file is preserved.
                let _ = std::fs::rename(&backup, final_output);
                Err(e)
            }
        }
    } else {
        std::fs::rename(temp, final_output)
    }
}

fn pump<R: Read + Send + 'static>(mut pipe: R, tx: Sender<JobEvent>) {
    thread::spawn(move || {
        let mut pending: Vec<u8> = Vec::new();
        let mut chunk = [0u8; 8192];

        loop {
            let read = match pipe.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(n) => n,
            };
            pending.extend_from_slice(&chunk[..read]);

            while let Some(end) = pending.iter().position(|&b| b == b'\r' || b == b'\n') {
                let mut raw: Vec<u8> = pending.drain(..=end).collect();
                raw.pop();
                let text = util::sanitize_terminal_text(&String::from_utf8_lossy(&raw));
                let line = text.trim();
                if !line.is_empty() && tx.send(parse_line(line)).is_err() {
                    return;
                }
            }

            if pending.len() > MAX_PENDING_LINE_BYTES {
                let text = util::sanitize_terminal_text(&String::from_utf8_lossy(&pending));
                pending.clear();
                let line = text.trim();
                if !line.is_empty() && tx.send(parse_line(line)).is_err() {
                    return;
                }
            }
        }

        if !pending.is_empty() {
            let text = util::sanitize_terminal_text(&String::from_utf8_lossy(&pending));
            let line = text.trim();
            if !line.is_empty() {
                let _ = tx.send(parse_line(line));
            }
        }
    });
}

pub fn parse_line(line: &str) -> JobEvent {
    let fields: Vec<&str> = line.rsplitn(4, '~').collect();
    if fields.len() == 4 {
        if let (Ok(eta), Ok(total), Ok(done)) = (
            fields[0].trim().parse::<f64>(),
            fields[1].trim().parse::<f64>(),
            fields[2].trim().parse::<f64>(),
        ) {
            if eta.is_finite() && total.is_finite() && done.is_finite() {
                return JobEvent::Progress {
                    title: fields[3].trim().to_owned(),
                    done,
                    total,
                    eta,
                };
            }
        }
    }
    JobEvent::Line(line.to_owned())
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
        util::next_unique_token()
    )))
}
