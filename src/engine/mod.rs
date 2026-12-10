//! Process orchestration and verified Auto-Editor 31.11.0 CLI integration.
//!
//! All external subprocess execution, bounded pipe reading, cancellation, and
//! safe temporary file handling live inside this module.

pub mod analysis;
pub mod audio;
pub mod job;
pub mod locate;
pub mod probe;
pub mod video;

use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use crate::util;

pub use analysis::{analyze_async, AnalysisMsg, AnalysisRequest};
pub use job::{Job, JobEvent, JobSpec};
pub use locate::{locate_engine, validate_exe};
pub use probe::{probe_async, ProbeMsg};

const MAX_CAPTURED_BYTES: usize = 16 * 1024 * 1024;

pub struct BoundedOutput {
    pub success: bool,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

/// Run a child process to completion with bounded stdout/stderr capture,
/// a wall-clock timeout, and cooperative cancellation.
pub fn run_bounded(
    cmd: &mut Command,
    timeout: Duration,
    cancel: Option<&Arc<AtomicBool>>,
) -> Result<BoundedOutput, String> {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    util::configure_silent_command(cmd);

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Could not start background process: {e}"))?;

    let stdout_handle = child.stdout.take().map(spawn_bounded_reader);
    let stderr_handle = child.stderr.take().map(spawn_bounded_reader);

    let started = Instant::now();
    let status = loop {
        if cancel.map(|c| c.load(Ordering::Relaxed)).unwrap_or(false) {
            kill_and_reap(&mut child);
            join_reader(stdout_handle);
            join_reader(stderr_handle);
            return Err("Cancelled".to_owned());
        }
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if started.elapsed() > timeout {
                    kill_and_reap(&mut child);
                    join_reader(stdout_handle);
                    join_reader(stderr_handle);
                    return Err("The operation timed out.".to_owned());
                }
                thread::sleep(Duration::from_millis(25));
            }
            Err(e) => {
                kill_and_reap(&mut child);
                join_reader(stdout_handle);
                join_reader(stderr_handle);
                return Err(format!("Failed while waiting for process: {e}"));
            }
        }
    };

    let stdout = join_reader(stdout_handle);
    let stderr = join_reader(stderr_handle);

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

fn join_reader(handle: Option<thread::JoinHandle<Vec<u8>>>) -> Vec<u8> {
    handle.and_then(|h| h.join().ok()).unwrap_or_default()
}

fn kill_and_reap(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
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
