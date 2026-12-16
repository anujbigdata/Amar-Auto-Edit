//! Process orchestration and verified Auto-Editor 31.11.0 CLI integration.
//!
//! All external subprocess execution, bounded pipe reading, cancellation,
//! process-tree termination (Windows Job Objects), and safe temporary file
//! handling live inside this module.

pub mod analysis;
pub mod audio;
pub mod job;
pub mod locate;
pub mod probe;
pub mod video;

use std::io::Read;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use crate::util;

pub use analysis::{analyze_async, AnalysisMsg, AnalysisRequest};
pub use job::{CancelOutcome, Job, JobEvent, JobSpec};
pub use locate::{locate_engine, validate_exe};
pub use probe::{probe_async, ProbeMsg};

const MAX_CAPTURED_BYTES: usize = 16 * 1024 * 1024;
/// Upper bound on concurrently running probe/analysis helper processes. The
/// UI can import many files at once; queued workers wait without spawning
/// additional Auto-Editor processes until a slot is free.
const MAX_AUX_PROCESSES: usize = 4;
struct ConcurrencyLimiter {
    limit: usize,
    state: (Mutex<usize>, Condvar),
}

struct LimiterGuard<'a> {
    limiter: &'a ConcurrencyLimiter,
}

impl ConcurrencyLimiter {
    fn new(limit: usize) -> Self {
        Self {
            limit: limit.max(1),
            state: (Mutex::new(0), Condvar::new()),
        }
    }

    fn acquire<'a>(
        &'a self,
        cancel: Option<&Arc<AtomicBool>>,
        timeout: Duration,
    ) -> Result<LimiterGuard<'a>, String> {
        let (lock, cvar) = &self.state;
        let mut active = lock
            .lock()
            .map_err(|_| "Engine worker limiter is unavailable.".to_owned())?;
        let started = Instant::now();
        loop {
            if cancel.map(|c| c.load(Ordering::Relaxed)).unwrap_or(false) {
                return Err("Cancelled".to_owned());
            }
            if *active < self.limit {
                *active += 1;
                return Ok(LimiterGuard { limiter: self });
            }
            let elapsed = started.elapsed();
            if elapsed >= timeout {
                return Err("The operation timed out.".to_owned());
            }
            let wait = (timeout - elapsed).min(Duration::from_millis(50));
            let (guard, _) = cvar
                .wait_timeout(active, wait)
                .map_err(|_| "Engine worker limiter is unavailable.".to_owned())?;
            active = guard;
        }
    }
}

impl Drop for LimiterGuard<'_> {
    fn drop(&mut self) {
        let (lock, cvar) = &self.limiter.state;
        if let Ok(mut active) = lock.lock() {
            *active = active.saturating_sub(1);
            cvar.notify_one();
        }
    }
}

static AUX_LIMITER: OnceLock<ConcurrencyLimiter> = OnceLock::new();

fn acquire_aux_slot(
    cancel: Option<&Arc<AtomicBool>>,
    timeout: Duration,
) -> Result<LimiterGuard<'static>, String> {
    AUX_LIMITER
        .get_or_init(|| ConcurrencyLimiter::new(MAX_AUX_PROCESSES))
        .acquire(cancel, timeout)
}

#[derive(Debug)]
pub struct BoundedOutput {
    pub success: bool,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

/// Child process assigned to a Windows Job Object configured with
/// KILL_ON_JOB_CLOSE so the entire process tree (including any ffmpeg helpers)
/// is terminated when the job handle closes, on timeout, on cancel, or on Drop.
pub struct ManagedChild {
    child: Child,
    exited: bool,
    #[cfg(windows)]
    job: Option<JobHandle>,
}

#[cfg(windows)]
struct JobHandle(windows::Win32::Foundation::HANDLE);

// The handle is only ever used by the owning thread/process via Win32 APIs.
#[cfg(windows)]
unsafe impl Send for JobHandle {}

#[cfg(windows)]
fn create_kill_job() -> Result<JobHandle, String> {
    use std::ffi::c_void;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::JobObjects::{
        CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };

    let job = unsafe { CreateJobObjectW(None, PCWSTR::null()) }
        .map_err(|e| format!("Could not create engine job object: {e}"))?;
    let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    let set = unsafe {
        SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            &info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION as *const c_void,
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        )
    };
    if let Err(e) = set {
        let _ = unsafe { CloseHandle(job) };
        return Err(format!("Could not configure engine job object: {e}"));
    }
    Ok(JobHandle(job))
}

impl ManagedChild {
    pub fn spawn(cmd: &mut Command) -> Result<Self, std::io::Error> {
        let mut child = cmd.spawn()?;
        #[cfg(windows)]
        {
            use std::os::windows::io::AsRawHandle;
            use windows::Win32::Foundation::{CloseHandle, HANDLE};
            use windows::Win32::System::JobObjects::AssignProcessToJobObject;

            let job = match create_kill_job() {
                Ok(job) => job,
                Err(message) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(std::io::Error::other(message));
                }
            };
            let handle = HANDLE(child.as_raw_handle());
            if let Err(e) = unsafe { AssignProcessToJobObject(job.0, handle) } {
                let _ = unsafe { CloseHandle(job.0) };
                let _ = child.kill();
                let _ = child.wait();
                return Err(std::io::Error::other(format!(
                    "Could not confine engine process to a job object: {e}"
                )));
            }
            Ok(Self {
                child,
                exited: false,
                job: Some(job),
            })
        }
        #[cfg(not(windows))]
        {
            Ok(Self {
                child,
                exited: false,
            })
        }
    }

    pub fn take_stdout(&mut self) -> Option<std::process::ChildStdout> {
        self.child.stdout.take()
    }

    pub fn take_stderr(&mut self) -> Option<std::process::ChildStderr> {
        self.child.stderr.take()
    }

    pub fn try_wait(&mut self) -> std::io::Result<Option<ExitStatus>> {
        let status = self.child.try_wait()?;
        if status.is_some() && !self.exited {
            self.exited = true;
            self.terminate_remaining_and_close();
        }
        Ok(status)
    }

    /// Kill the whole process tree, reap the direct child, and close the job.
    pub fn terminate_and_wait(&mut self) {
        if !self.exited {
            #[cfg(windows)]
            if let Some(job) = &self.job {
                let _ = unsafe { windows::Win32::System::JobObjects::TerminateJobObject(job.0, 1) };
            }
            let _ = self.child.kill();
            let _ = self.child.wait();
            self.exited = true;
        }
        self.terminate_remaining_and_close();
    }

    fn terminate_remaining_and_close(&mut self) {
        #[cfg(windows)]
        if let Some(job) = self.job.take() {
            use windows::Win32::Foundation::CloseHandle;
            let _ = unsafe { windows::Win32::System::JobObjects::TerminateJobObject(job.0, 1) };
            let _ = unsafe { CloseHandle(job.0) };
        }
    }
}

impl Drop for ManagedChild {
    fn drop(&mut self) {
        if !self.exited {
            self.terminate_and_wait();
        } else {
            self.terminate_remaining_and_close();
        }
    }
}

/// Run a child process to completion with bounded stdout/stderr capture,
/// a wall-clock timeout, and cooperative cancellation. Uses a hardened
/// environment, a safe working directory, and kills the entire process tree
/// on timeout, cancellation, or drop.
pub fn run_bounded(
    cmd: &mut Command,
    timeout: Duration,
    cancel: Option<&Arc<AtomicBool>>,
) -> Result<BoundedOutput, String> {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    util::secure_engine_command(cmd);
    let _slot = acquire_aux_slot(cancel, timeout)?;

    let mut child = ManagedChild::spawn(cmd)
        .map_err(|e| format!("Could not start background process: {e}"))?;

    let stdout_handle = child.take_stdout().map(spawn_bounded_reader);
    let stderr_handle = child.take_stderr().map(spawn_bounded_reader);

    let started = Instant::now();
    let status = loop {
        if cancel.map(|c| c.load(Ordering::Relaxed)).unwrap_or(false) {
            child.terminate_and_wait();
            let _ = join_reader_bounded(stdout_handle, Duration::from_secs(2));
            let _ = join_reader_bounded(stderr_handle, Duration::from_secs(2));
            return Err("Cancelled".to_owned());
        }
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if started.elapsed() > timeout {
                    child.terminate_and_wait();
                    let _ = join_reader_bounded(stdout_handle, Duration::from_secs(2));
                    let _ = join_reader_bounded(stderr_handle, Duration::from_secs(2));
                    return Err("The operation timed out.".to_owned());
                }
                thread::sleep(Duration::from_millis(25));
            }
            Err(e) => {
                child.terminate_and_wait();
                let _ = join_reader_bounded(stdout_handle, Duration::from_secs(2));
                let _ = join_reader_bounded(stderr_handle, Duration::from_secs(2));
                return Err(format!("Failed while waiting for process: {e}"));
            }
        }
    };

    let stdout =
        join_reader_bounded(stdout_handle, Duration::from_secs(2)).unwrap_or_default();
    let stderr =
        join_reader_bounded(stderr_handle, Duration::from_secs(2)).unwrap_or_default();

    Ok(BoundedOutput {
        success: status.success(),
        stdout,
        stderr,
    })
}

fn spawn_bounded_reader<R: Read + Send + 'static>(mut pipe: R) -> thread::JoinHandle<Vec<u8>> {
    thread::spawn(move || {
        let mut buf = Vec::new();
        let mut chunk = [0u8; 8192];
        loop {
            match pipe.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if buf.len() < MAX_CAPTURED_BYTES {
                        let remaining = MAX_CAPTURED_BYTES - buf.len();
                        buf.extend_from_slice(&chunk[..n.min(remaining)]);
                    }
                }
            }
        }
        buf
    })
}

/// Wait briefly for a reader thread to observe pipe EOF (normally immediate
/// after the process tree is terminated). Never blocks shutdown forever.
fn join_reader_bounded(
    handle: Option<thread::JoinHandle<Vec<u8>>>,
    timeout: Duration,
) -> Option<Vec<u8>> {
    let handle = handle?;
    let started = Instant::now();
    while !handle.is_finished() && started.elapsed() < timeout {
        thread::sleep(Duration::from_millis(5));
    }
    if handle.is_finished() {
        handle.join().ok()
    } else {
        None
    }
}

pub fn readable_error(stderr: &[u8]) -> String {
    let text = util::sanitize_terminal_text(&String::from_utf8_lossy(stderr));
    for line in text.lines().rev() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix("Error! ") {
            return rest.to_owned();
        }
        if line.contains("Error") || line.contains("error") {
            return line.to_owned();
        }
    }
    "Auto-Editor reported an error. Open Console for details.".to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn limiter_bounds_concurrency_and_honors_cancel() {
        let limiter = Arc::new(ConcurrencyLimiter::new(2));
        let first = limiter
            .acquire(None, Duration::from_secs(1))
            .expect("first slot");
        let second = limiter
            .acquire(None, Duration::from_secs(1))
            .expect("second slot");

        let cancel = Arc::new(AtomicBool::new(true));
        let cancelled = limiter
            .acquire(Some(&cancel), Duration::from_secs(1))
            .err()
            .expect("cancelled acquire must fail");
        assert_eq!(cancelled, "Cancelled");

        let started = Instant::now();
        let timed_out = limiter
            .acquire(None, Duration::from_millis(40))
            .err()
            .expect("saturated limiter must time out");
        assert!(timed_out.contains("timed out"));
        assert!(started.elapsed() < Duration::from_secs(1));

        let waiting_limiter = Arc::clone(&limiter);
        let (tx, rx) = mpsc::channel();
        let waiter = thread::spawn(move || {
            let guard = waiting_limiter
                .acquire(None, Duration::from_secs(2))
                .expect("queued slot");
            tx.send(()).expect("notify acquisition");
            thread::sleep(Duration::from_millis(40));
            drop(guard);
        });
        assert!(
            rx.recv_timeout(Duration::from_millis(80)).is_err(),
            "third acquire must wait while both slots are busy"
        );
        drop(first);
        rx.recv_timeout(Duration::from_secs(1))
            .expect("slot release must wake waiter");
        waiter.join().expect("waiter thread");
        drop(second);
    }
}
