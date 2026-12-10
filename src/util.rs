//! Shared utilities for path normalization, terminal/UI text sanitization,
//! temporary directory RAII guards, and timecode formatting.
//!
//! Kept free of `egui` dependencies so models and engine workers stay pure.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static UNIQUE_COUNTER: AtomicU64 = AtomicU64::new(1);

/// Monotonically unique token combining process id, epoch millis, and an atomic counter.
pub fn next_unique_token() -> String {
    let pid = std::process::id();
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let seq = UNIQUE_COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("{pid}-{millis}-{seq}")
}

/// Strip ANSI CSI/OSC/escape sequences, ASCII control characters, and Unicode
/// bidirectional override characters so external tool output or filenames cannot
/// spoof logs or UI labels.
pub fn sanitize_terminal_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();

    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            match chars.peek().copied() {
                // CSI sequence: ESC [ ... final_byte (@..=~)
                Some('[') => {
                    chars.next();
                    for next in chars.by_ref() {
                        if ('@'..='~').contains(&next) {
                            break;
                        }
                    }
                }
                // OSC sequence: ESC ] ... (BEL | ST)
                Some(']') => {
                    chars.next();
                    while let Some(next) = chars.next() {
                        if next == '\u{07}' {
                            break;
                        }
                        if next == '\u{1b}' && chars.peek() == Some(&'\\') {
                            chars.next();
                            break;
                        }
                    }
                }
                // Other 2-byte escape sequence
                Some(_) => {
                    chars.next();
                }
                None => {}
            }
            continue;
        }

        if is_bidi_control(c) {
            continue;
        }

        if c.is_control() {
            if c == '\t' {
                out.push(' ');
            }
            continue;
        }

        out.push(c);
    }

    out
}

/// Remove control characters and Unicode bidi controls from display strings.
pub fn sanitize_display_text(text: &str) -> String {
    text.chars()
        .filter(|&c| !c.is_control() && !is_bidi_control(c))
        .collect()
}

fn is_bidi_control(c: char) -> bool {
    matches!(
        c,
        '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'
    )
}

/// Resolve a path to a clean absolute path without adding a `\\?\` verbatim prefix
/// (which breaks some Windows shell/CLI integrations). Ensures paths starting with
/// `-` or `:` cannot be parsed as CLI flags or special `:mic` sources.
pub fn resolve_abs_path(path: &Path) -> PathBuf {
    std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf())
}

/// Compare two filesystem paths safely, accounting for Windows case-insensitivity
/// even when one or both target files do not exist yet.
pub fn same_path(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    if let (Ok(ca), Ok(cb)) = (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        if ca == cb {
            return true;
        }
    }
    let aa = resolve_abs_path(a);
    let ab = resolve_abs_path(b);
    #[cfg(windows)]
    {
        aa.to_string_lossy()
            .eq_ignore_ascii_case(&ab.to_string_lossy())
    }
    #[cfg(not(windows))]
    {
        aa == ab
    }
}

pub fn stem_or_default(path: &Path) -> String {
    let raw = path
        .file_stem()
        .map(|s| sanitize_display_text(&s.to_string_lossy()))
        .unwrap_or_default();
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
        "untitled".to_owned()
    } else {
        trimmed.to_owned()
    }
}

pub fn file_name_or_default(path: &Path) -> String {
    let raw = path
        .file_name()
        .map(|n| sanitize_display_text(&n.to_string_lossy()))
        .unwrap_or_default();
    if raw.is_empty() {
        "output".to_owned()
    } else {
        raw
    }
}

/// Return a non-colliding output path considering both existing files on disk
/// and any paths already reserved by queued/active jobs.
pub fn unique_output_path(path: &Path, reserved: &[PathBuf]) -> PathBuf {
    let abs = resolve_abs_path(path);
    let is_taken = |candidate: &Path| -> bool {
        candidate.exists() || reserved.iter().any(|r| same_path(r, candidate))
    };

    if !is_taken(&abs) {
        return abs;
    }

    let dir = abs.parent().unwrap_or_else(|| Path::new("."));
    let stem = stem_or_default(&abs);
    let ext = abs
        .extension()
        .map(|e| e.to_string_lossy().into_owned())
        .filter(|e| !e.is_empty())
        .unwrap_or_else(|| "mp4".to_owned());

    for n in 2..10_000 {
        let candidate = dir.join(format!("{stem} ({n}).{ext}"));
        if !is_taken(&candidate) {
            return candidate;
        }
    }

    dir.join(format!("{stem}-{}.{ext}", next_unique_token()))
}

/// RAII temporary directory guard. Guarantees cleanup even on early error returns.
pub struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    pub fn create(prefix: &str) -> Result<Self, String> {
        let base = std::env::temp_dir().join("amar-auto-edit");
        std::fs::create_dir_all(&base)
            .map_err(|e| format!("Could not create temp base folder: {e}"))?;

        for _ in 0..8 {
            let candidate = base.join(format!("{prefix}-{}", next_unique_token()));
            match std::fs::create_dir(&candidate) {
                Ok(()) => return Ok(Self { path: candidate }),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(format!("Could not create temp workspace: {e}")),
            }
        }
        Err("Could not allocate a unique temporary workspace.".to_owned())
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// Configure a `Command` to suppress Windows console popups for child processes.
pub fn configure_silent_command(cmd: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    {
        let _ = cmd;
    }
}

/// Open Windows Explorer highlighting the specified regular file.
pub fn reveal_in_explorer(path: &Path) -> Result<(), String> {
    let abs = resolve_abs_path(path);
    if !abs.is_file() {
        return Err("The output file does not exist yet.".to_owned());
    }

    #[cfg(windows)]
    {
        let explorer = Path::new(r"C:\Windows\explorer.exe");
        let bin = if explorer.is_file() {
            explorer
        } else {
            Path::new("explorer.exe")
        };
        let mut cmd = Command::new(bin);
        cmd.arg("/select,").arg(&abs);
        configure_silent_command(&mut cmd);
        cmd.spawn()
            .map_err(|e| format!("Could not open File Explorer: {e}"))?;
        Ok(())
    }

    #[cfg(not(windows))]
    {
        let _ = abs;
        Err("Reveal in folder is only implemented on Windows.".to_owned())
    }
}

/// Open an existing exported file or directory with Windows Shell default handler.
pub fn open_file(path: &Path) -> Result<(), String> {
    let abs = resolve_abs_path(path);
    if !abs.exists() {
        return Err("The exported file no longer exists.".to_owned());
    }

    #[cfg(windows)]
    {
        let explorer = Path::new(r"C:\Windows\explorer.exe");
        let bin = if explorer.is_file() {
            explorer
        } else {
            Path::new("explorer.exe")
        };
        let mut cmd = Command::new(bin);
        cmd.arg(&abs);
        configure_silent_command(&mut cmd);
        cmd.spawn()
            .map_err(|e| format!("Could not open exported file: {e}"))?;
        Ok(())
    }

    #[cfg(not(windows))]
    {
        let _ = abs;
        Err("Open file is only implemented on Windows.".to_owned())
    }
}

pub fn format_duration(secs: f64) -> String {
    if !secs.is_finite() || secs < 0.0 {
        return "—".to_owned();
    }
    let total = secs.round() as u64;
    let h = total / 3600;
    let m = (total % 3600) / 60;
    let s = total % 60;
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

pub fn format_duration_precise(secs: f64) -> String {
    if !secs.is_finite() || secs < 0.0 {
        return "—".to_owned();
    }
    let m = (secs / 60.0).floor() as u64;
    let rem = secs - (m as f64 * 60.0);
    if m > 0 {
        format!("{m}:{rem:05.2}")
    } else {
        format!("{rem:.2}s")
    }
}

pub fn format_timecode(secs: f64, fps: f64) -> String {
    let fps = if fps.is_finite() && fps > 1.0 {
        fps.min(240.0)
    } else {
        30.0
    };
    let secs = if secs.is_finite() {
        secs.clamp(0.0, 359_999.0)
    } else {
        0.0
    };
    let whole = secs.floor() as u64;
    let h = whole / 3600;
    let m = (whole % 3600) / 60;
    let s = whole % 60;
    let max_frame = (fps.round().max(1.0) as u64).saturating_sub(1);
    let frame = ((secs - whole as f64) * fps).floor() as u64;
    format!("{h:02}:{m:02}:{s:02}:{:02}", frame.min(max_frame))
}

pub fn truncate_middle(text: &str, max: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= max || max < 8 {
        return text.to_owned();
    }
    let head = (max - 3) / 2;
    let tail = max - 3 - head;
    format!(
        "{}...{}",
        chars.iter().take(head).collect::<String>(),
        chars.iter().skip(chars.len() - tail).collect::<String>()
    )
}
