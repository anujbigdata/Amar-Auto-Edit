//! Shared utilities for path normalization, terminal/UI text sanitization,
//! temporary directory RAII guards, hardened subprocess environments, and
//! timecode formatting.
//!
//! Kept free of `egui` dependencies so models and engine workers stay pure.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static UNIQUE_COUNTER: AtomicU64 = AtomicU64::new(1);

/// 128-bit cryptographically random token formatted as lowercase hex.
/// Used for private temporary directories, sibling render files and backups.
pub fn random_token() -> String {
    let mut bytes = [0u8; 16];
    #[cfg(windows)]
    {
        use windows::Win32::Security::Cryptography::{
            BCryptGenRandom, BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        };
        let status = unsafe {
            BCryptGenRandom(None, &mut bytes, BCRYPT_USE_SYSTEM_PREFERRED_RNG)
        };
        if status.0 >= 0 {
            return hex_encode(&bytes);
        }
    }
    // Non-Windows fallback (the shipped target is Windows; still deterministic-safe).
    let pid = std::process::id();
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let seq = UNIQUE_COUNTER.fetch_add(1, Ordering::Relaxed);
    bytes[..4].copy_from_slice(&pid.to_le_bytes());
    bytes[4..12].copy_from_slice(&(millis as u64).to_le_bytes());
    bytes[12..16].copy_from_slice(&(seq as u32).to_le_bytes());
    hex_encode(&bytes)
}

fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

/// Strip ANSI CSI/OSC/DCS/PM/APC/SOS and escape sequences, ASCII/C1 control
/// characters, and Unicode bidirectional/invisible format characters so
/// external tool output or filenames cannot spoof logs or UI labels.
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
                    consume_until_st(&mut chars, true);
                }
                // DCS / SOS / PM / APC string sequences: ESC P/^/_/X ... ST
                Some('P' | '^' | '_' | 'X') => {
                    chars.next();
                    consume_until_st(&mut chars, false);
                }
                // Other 2-byte escape sequence
                Some(_) => {
                    chars.next();
                }
                None => {}
            }
            continue;
        }

        // C1 single-byte CSI/OSC/DCS/ST controls.
        if c == '\u{009b}' {
            for next in chars.by_ref() {
                if ('@'..='~').contains(&next) {
                    break;
                }
            }
            continue;
        }
        if c == '\u{009d}' {
            consume_until_st(&mut chars, true);
            continue;
        }
        if matches!(c, '\u{0090}' | '\u{0098}' | '\u{009e}' | '\u{009f}') {
            consume_until_st(&mut chars, false);
            continue;
        }

        if is_invisible_format(c) {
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

/// Consume the remainder of a control string terminated by ST (ESC \\ or C1 ST).
/// OSC also accepts BEL as terminator.
fn consume_until_st(chars: &mut std::iter::Peekable<std::str::Chars<'_>>, allow_bel: bool) {
    while let Some(next) = chars.next() {
        if allow_bel && next == '\u{07}' {
            break;
        }
        if next == '\u{009c}' {
            break;
        }
        if next == '\u{1b}' && chars.peek() == Some(&'\\') {
            chars.next();
            break;
        }
    }
}

/// Remove control characters and Unicode bidi/invisible format characters from display strings.
pub fn sanitize_display_text(text: &str) -> String {
    text.chars()
        .filter(|&c| !c.is_control() && !is_invisible_format(c))
        .collect()
}

fn is_invisible_format(c: char) -> bool {
    matches!(
        c,
        '\u{00AD}'
            | '\u{061C}'
            | '\u{180E}'
            | '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{2064}'
            | '\u{2066}'..='\u{206F}'
            | '\u{FE00}'..='\u{FE0F}'
            | '\u{FEFF}'
            | '\u{E0000}'..='\u{E007F}'
            | '\u{E0100}'..='\u{E01EF}'
    )
}

/// True when filesystem metadata refers to a Windows reparse point (symlink,
/// junction/mount point, cloud placeholder, etc.) rather than a plain object.
pub fn is_reparse_metadata(meta: &std::fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0000_0400;
        meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    {
        meta.file_type().is_symlink()
    }
}

/// Strip a canonicalization-only `\\?\` prefix so paths remain usable with
/// Explorer, command-line tools, and the rest of the app.
fn strip_verbatim_prefix(path: PathBuf) -> PathBuf {
    #[cfg(windows)]
    {
        let text = path.to_string_lossy();
        if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
            return PathBuf::from(format!(r"\\{rest}"));
        }
        if let Some(rest) = text.strip_prefix(r"\\?\") {
            return PathBuf::from(rest);
        }
    }
    path
}

/// Reject Win32 device/verbatim namespaces. They bypass normal path validation
/// and are never produced by our own canonicalization after prefix stripping.
fn reject_special_prefix(path: &Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::path::Prefix;
        if let Some(std::path::Component::Prefix(prefix)) = path.components().next() {
            if matches!(
                prefix.kind(),
                Prefix::Verbatim(_)
                    | Prefix::VerbatimUNC(_, _)
                    | Prefix::VerbatimDisk(_)
                    | Prefix::DeviceNS(_)
            ) {
                return Err("Device and verbatim paths are not supported.".to_owned());
            }
        }
    }
    let _ = path;
    Ok(())
}

/// Lexically remove `.` and `..` components. This is deliberately done before
/// resolving links so `link\..\file` cannot escape through a junction target;
/// the result is deterministic regardless of what the link points at.
fn normalize_lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            std::path::Component::Prefix(prefix) => out.push(prefix.as_os_str()),
            std::path::Component::RootDir => out.push(component.as_os_str()),
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                out.pop();
            }
            std::path::Component::Normal(part) => out.push(part),
        }
    }
    out
}

fn canonicalize_existing(path: &Path) -> Result<PathBuf, String> {
    let canonical = std::fs::canonicalize(path)
        .map_err(|e| format!("Could not resolve {}: {e}", path.display()))?;
    let cleaned = strip_verbatim_prefix(canonical);
    reject_special_prefix(&cleaned)?;
    Ok(cleaned)
}

/// Canonicalize an existing directory, following symlinks/junctions and removing
/// any `\\?\` prefix. Fails closed when the path is missing or not a directory.
pub fn canonicalize_existing_dir(path: &Path) -> Result<PathBuf, String> {
    let canonical = canonicalize_existing(path)?;
    let meta = std::fs::metadata(&canonical)
        .map_err(|e| format!("Could not inspect {}: {e}", canonical.display()))?;
    if !meta.is_dir() {
        return Err(format!("{} is not a directory.", canonical.display()));
    }
    Ok(canonical)
}

/// Resolve a path to a clean absolute path without adding a `\\?\` verbatim
/// prefix (which breaks some Windows shell/CLI integrations). Lexical `.` and
/// `..` components are removed before the existing parent directory is
/// canonicalized, so junctions/symlinks in parent folders resolve predictably.
/// A final symlink to a file is intentionally left in place so output
/// validation can reject it instead of silently writing through it.
/// Fails closed on empty, unresolvable, NUL-containing, device, or flag-like
/// paths (leading `-` or `:`).
pub fn resolve_abs_path(path: &Path) -> Result<PathBuf, String> {
    if path.as_os_str().is_empty() {
        return Err("Path is empty.".to_owned());
    }
    let raw = path.to_string_lossy();
    if raw.contains('\0') {
        return Err("Paths may not contain NUL characters.".to_owned());
    }
    if raw.starts_with('-') || raw.starts_with(':') {
        return Err("Paths may not start with '-' or ':'.".to_owned());
    }
    let abs = std::path::absolute(path).map_err(|e| format!("Could not resolve path: {e}"))?;
    let abs = normalize_lexical(&abs);
    if abs.as_os_str().is_empty() || !abs.is_absolute() {
        return Err("Path could not be resolved to an absolute location.".to_owned());
    }
    reject_special_prefix(&abs)?;

    // Existing directories (including junctions to directories) are fully
    // canonicalized. Existing files keep their final component untouched.
    if let Ok(meta) = std::fs::metadata(&abs) {
        if meta.is_dir() {
            return canonicalize_existing(&abs);
        }
    }

    let Some(file_name) = abs.file_name() else {
        return canonicalize_existing(&abs);
    };
    let parent = abs.parent().unwrap_or_else(|| Path::new(""));

    let mut probe = parent.to_path_buf();
    let mut missing: Vec<OsString> = Vec::new();
    loop {
        match std::fs::metadata(&probe) {
            Ok(meta) => {
                if !meta.is_dir() {
                    return Err(format!(
                        "Path component is not a directory: {}",
                        probe.display()
                    ));
                }
                let mut resolved = canonicalize_existing(&probe)?;
                for part in missing.iter().rev() {
                    resolved.push(part);
                }
                resolved.push(file_name);
                return Ok(normalize_lexical(&resolved));
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let Some(part) = probe.file_name() else {
                    return Err("Path has no accessible parent directory.".to_owned());
                };
                missing.push(part.to_os_string());
                let Some(next) = probe.parent() else {
                    return Err("Path has no accessible parent directory.".to_owned());
                };
                if next == probe {
                    break;
                }
                probe = next.to_path_buf();
            }
            Err(e) => {
                return Err(format!(
                    "Could not inspect path component {}: {e}",
                    probe.display()
                ));
            }
        }
    }
    Err("Path has no accessible parent directory.".to_owned())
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
    let aa = resolve_abs_path(a).unwrap_or_else(|_| a.to_path_buf());
    let ab = resolve_abs_path(b).unwrap_or_else(|_| b.to_path_buf());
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
pub fn unique_output_path(path: &Path, reserved: &[PathBuf]) -> Result<PathBuf, String> {
    let abs = resolve_abs_path(path)?;
    let is_taken = |candidate: &Path| -> bool {
        candidate.exists() || reserved.iter().any(|r| same_path(r, candidate))
    };

    if !is_taken(&abs) {
        return Ok(abs);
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
            return Ok(candidate);
        }
    }

    Ok(dir.join(format!("{stem}-{}.{ext}", random_token())))
}

/// RAII temporary directory guard. Guarantees cleanup even on early error returns.
pub struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    pub fn create(prefix: &str) -> Result<Self, String> {
        Self::create_in(&std::env::temp_dir(), prefix)
    }

    /// Create a private random-named directory inside the given base folder. Used for both
    /// %TEMP% workspaces and same-volume output staging directories. The base is
    /// canonicalized first, and the new workspace must be a plain directory (never
    /// a symlink, junction, or other reparse point).
    pub fn create_in(base: &Path, prefix: &str) -> Result<Self, String> {
        let clean_prefix: String = prefix
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
            .take(24)
            .collect();
        let clean_prefix = if clean_prefix.is_empty() {
            "work".to_owned()
        } else {
            clean_prefix
        };
        let base = canonicalize_existing_dir(base).map_err(|_| {
            "Temporary workspace parent directory is unavailable.".to_owned()
        })?;

        for _ in 0..8 {
            let candidate = base.join(format!("amar-{clean_prefix}-{}", random_token()));
            match std::fs::create_dir(&candidate) {
                Ok(()) => {
                    let meta = match std::fs::symlink_metadata(&candidate) {
                        Ok(meta) => meta,
                        Err(e) => {
                            let _ = std::fs::remove_dir(&candidate);
                            return Err(format!("Could not verify temp workspace: {e}"));
                        }
                    };
                    if meta.is_dir() && !is_reparse_metadata(&meta) {
                        return Ok(Self { path: candidate });
                    }
                    let _ = std::fs::remove_dir(&candidate);
                    return Err("Temp workspace resolved to a reparse point.".to_owned());
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(format!("Could not create temp workspace: {e}")),
            }
        }
        Err("Could not allocate a unique temporary workspace.".to_owned())
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Remove the workspace and report any failure. On success the guard
    /// becomes a no-op for later `Drop`. Refuses to follow a swapped-in
    /// reparse point, so cleanup can never delete a junction target.
    pub fn cleanup_checked(&mut self) -> Result<(), std::io::Error> {
        if self.path.as_os_str().is_empty() {
            return Ok(());
        }
        let meta = match std::fs::symlink_metadata(&self.path) {
            Ok(meta) => meta,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                self.path = PathBuf::new();
                return Ok(());
            }
            Err(e) => return Err(e),
        };
        if !meta.is_dir() || is_reparse_metadata(&meta) {
            return Err(std::io::Error::other(
                "temporary workspace is no longer a plain directory",
            ));
        }
        match std::fs::remove_dir_all(&self.path) {
            Ok(()) => {
                self.path = PathBuf::new();
                Ok(())
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                self.path = PathBuf::new();
                Ok(())
            }
            Err(e) => Err(e),
        }
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        // Route Drop through the checked cleanup so a directory swapped for a
        // junction/reparse point is never recursively traversed.
        let _ = self.cleanup_checked();
    }
}

/// Suppress Windows console windows for child processes.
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

/// Restrict a child process to an allowlisted environment and a safe system-only
/// PATH so untrusted media folders/environment variables cannot influence it.
/// Allowlist an engine child environment. Exposed for tests/inspection.
pub fn harden_engine_env(cmd: &mut Command) {
    cmd.env_clear();

    // Deliberately excludes USERPROFILE/HOME/APPDATA/LOCALAPPDATA and
    // ProgramFiles-style variables: the engine only needs Windows system
    // locations plus a temp directory, and profile variables can redirect
    // config/cache discovery at user-controlled content.
    const ALLOW: &[&str] = &[
        "SystemRoot",
        "WINDIR",
        "SystemDrive",
        "TEMP",
        "TMP",
        "ComSpec",
        "OS",
        "PATHEXT",
        "NUMBER_OF_PROCESSORS",
        "PROCESSOR_ARCHITECTURE",
        "PROCESSOR_IDENTIFIER",
        "PROCESSOR_LEVEL",
        "PROCESSOR_REVISION",
    ];
    for key in ALLOW {
        if let Some(value) = std::env::var_os(key) {
            cmd.env(key, value);
        }
    }

    let system_root = std::env::var_os("SystemRoot")
        .or_else(|| std::env::var_os("WINDIR"))
        .unwrap_or_else(|| OsString::from(r"C:\Windows"));
    let root = PathBuf::from(&system_root);
    let mut path = OsString::new();
    path.push(root.join("System32"));
    path.push(";");
    path.push(&root);
    path.push(";");
    path.push(root.join("System32").join("Wbem"));
    cmd.env("PATH", path);
}

/// Harden a Command that launches the Auto-Editor engine: allowlisted
/// environment, system-only PATH, silent console, and a neutral working
/// directory (the engine folder) instead of the untrusted media folder.
pub fn secure_engine_command(cmd: &mut Command) {
    harden_engine_env(cmd);
    configure_silent_command(cmd);
    let program = PathBuf::from(cmd.get_program());
    let cwd = program
        .parent()
        .filter(|p| !p.as_os_str().is_empty() && p.is_dir())
        .map(Path::to_path_buf)
        .unwrap_or_else(std::env::temp_dir);
    cmd.current_dir(cwd);
}

/// Sanitized single-line text for showing an arbitrary path or filename in the
/// UI (hover tooltips, labels) without control/bidirectional spoofing.
pub fn sanitize_path_text(path: &Path) -> String {
    sanitize_display_text(&path.to_string_lossy())
}

pub fn is_network_or_device_path(path: &Path) -> bool {
    let text = path.to_string_lossy();
    text.starts_with(r"\\") || text.starts_with("//")
}

/// Reject a final symlink/junction on the caller-supplied path before
/// resolution canonicalizes existing directories and follows the link.
fn reject_reparse_input(path: &Path) -> Result<(), String> {
    if path.as_os_str().is_empty() {
        return Ok(());
    }
    let abs = std::path::absolute(path).map_err(|e| format!("Could not resolve path: {e}"))?;
    let abs = normalize_lexical(&abs);
    reject_special_prefix(&abs)?;
    if let Ok(meta) = std::fs::symlink_metadata(&abs) {
        if meta.file_type().is_symlink() || is_reparse_metadata(&meta) {
            return Err("Refusing to open a symbolic link or reparse point.".to_owned());
        }
    }
    Ok(())
}

/// Reject final symlink/reparse path components for shell-open helpers, plus
/// non-file/non-directory objects such as devices or pipes.
fn validate_shell_target(path: &Path, require_file: bool) -> Result<std::fs::Metadata, String> {
    let meta = std::fs::symlink_metadata(path)
        .map_err(|_| "The exported file no longer exists.".to_owned())?;
    if meta.file_type().is_symlink() || is_reparse_metadata(&meta) {
        return Err("Refusing to open a symbolic link or reparse point.".to_owned());
    }
    if require_file {
        if !meta.is_file() {
            return Err("The output file does not exist yet.".to_owned());
        }
    } else if !meta.is_file() && !meta.is_dir() {
        return Err("Only regular files and folders can be opened.".to_owned());
    }
    Ok(meta)
}

#[cfg(windows)]
struct ShellComGuard {
    initialized: bool,
}

#[cfg(windows)]
impl ShellComGuard {
    fn init() -> Result<Self, String> {
        use windows::Win32::Foundation::{RPC_E_CHANGED_MODE, S_FALSE, S_OK};
        use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        if hr == S_OK || hr == S_FALSE {
            Ok(Self { initialized: true })
        } else if hr == RPC_E_CHANGED_MODE {
            Ok(Self { initialized: false })
        } else {
            Err(format!("Windows Shell is unavailable: {hr:?}"))
        }
    }
}

#[cfg(windows)]
impl Drop for ShellComGuard {
    fn drop(&mut self) {
        if self.initialized {
            unsafe { windows::Win32::System::Com::CoUninitialize() };
        }
    }
}

#[cfg(windows)]
fn wide_path(path: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    path.as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

/// Open Windows Explorer highlighting the specified regular local file using
/// the Shell API (no command line, so commas/quotes in filenames are safe).
pub fn reveal_in_explorer(path: &Path) -> Result<(), String> {
    reject_reparse_input(path)?;
    let abs = resolve_abs_path(path)?;
    if is_network_or_device_path(&abs) {
        return Err("Network or device paths are not opened automatically.".to_owned());
    }
    let _ = validate_shell_target(&abs, true)?;

    #[cfg(windows)]
    {
        use windows::core::PCWSTR;
        use windows::Win32::UI::Shell::{ILCreateFromPathW, ILFree, SHOpenFolderAndSelectItems};
        let _com = ShellComGuard::init()?;
        let wide = wide_path(&abs);
        let pidl = unsafe { ILCreateFromPathW(PCWSTR(wide.as_ptr())) };
        if pidl.is_null() {
            return Err("Could not resolve the output file in Windows Explorer.".to_owned());
        }
        let result = unsafe { SHOpenFolderAndSelectItems(pidl, None, 0) };
        unsafe { ILFree(Some(pidl as *const _)) };
        result.map_err(|e| format!("Could not open File Explorer: {e}"))
    }

    #[cfg(not(windows))]
    {
        Err("Reveal in folder is only implemented on Windows.".to_owned())
    }
}

fn is_dangerous_shell_extension(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "exe"
            | "bat"
            | "cmd"
            | "com"
            | "pif"
            | "scr"
            | "msi"
            | "msp"
            | "msu"
            | "ps1"
            | "psm1"
            | "psd1"
            | "vbs"
            | "vbe"
            | "js"
            | "jse"
            | "wsf"
            | "wsh"
            | "hta"
            | "lnk"
            | "url"
            | "scf"
            | "inf"
            | "reg"
            | "cpl"
            | "msc"
            | "jar"
            | "dll"
            | "ocx"
            | "sys"
            | "drv"
            | "appref-ms"
            | "diagcab"
            | "iso"
            | "img"
            | "vhd"
            | "vhdx"
    )
}

/// Open an existing exported local file or directory with the Windows Shell
/// "open" handler without going through a shell command line.
pub fn open_file(path: &Path) -> Result<(), String> {
    reject_reparse_input(path)?;
    let abs = resolve_abs_path(path)?;
    if is_network_or_device_path(&abs) {
        return Err("Network or device paths are not opened automatically.".to_owned());
    }
    let meta = validate_shell_target(&abs, false)?;
    if meta.is_file() && is_dangerous_shell_extension(&abs) {
        return Err("Refusing to launch executable or script files automatically.".to_owned());
    }

    #[cfg(windows)]
    {
        use windows::core::PCWSTR;
        use windows::Win32::UI::Shell::ShellExecuteW;
        use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        let _com = ShellComGuard::init()?;
        let wide = wide_path(&abs);
        let result = unsafe {
            ShellExecuteW(
                None,
                windows::core::w!("open"),
                PCWSTR(wide.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            )
        };
        if result.0 as isize <= 32 {
            return Err("Could not open the file with its default application.".to_owned());
        }
        Ok(())
    }

    #[cfg(not(windows))]
    {
        Err("Open file is only implemented on Windows.".to_owned())
    }
}

/// Wait briefly for a worker thread to exit, joining when it finishes and
/// otherwise leaving it detached so app shutdown never hangs on a stuck
/// decoder/driver call. The worker's own shutdown flag should make it exit
/// promptly in the common case.
pub fn join_thread_bounded(handle: Option<std::thread::JoinHandle<()>>, timeout: std::time::Duration) {
    join_threads_bounded(handle, timeout);
}

/// Join a collection of worker threads under one shared deadline. Threads that
/// are still running at the deadline are detached (their JoinHandles dropped)
/// so there is a single bounded shutdown wait regardless of thread count.
pub fn join_threads_bounded(
    handles: impl IntoIterator<Item = std::thread::JoinHandle<()>>,
    timeout: std::time::Duration,
) {
    let deadline = std::time::Instant::now() + timeout;
    for handle in handles {
        while !handle.is_finished() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        if handle.is_finished() {
            let _ = handle.join();
        }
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
    let total_cs = (secs * 100.0).round() as u64;
    let m = total_cs / 6000;
    let rem = (total_cs % 6000) as f64 / 100.0;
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
