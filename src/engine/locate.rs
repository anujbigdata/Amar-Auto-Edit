use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use crate::engine::run_bounded;
use crate::util;

pub struct LocatedEngine {
    pub exe: PathBuf,
    pub version: String,
}

/// Locate a valid `auto-editor.exe` without ever searching the current working
/// directory via bare relative executable names (preventing CWD binary hijacking).
pub fn locate_engine(saved: Option<PathBuf>) -> Result<LocatedEngine, String> {
    let mut candidates: Vec<PathBuf> = Vec::new();

    if let Some(path) = saved {
        if path.is_absolute() {
            candidates.push(path);
        }
    }
    if let Some(path) = std::env::var_os("AUTO_EDITOR_EXE") {
        let p = PathBuf::from(path);
        if p.is_absolute() {
            candidates.push(p);
        }
    }
    if let Ok(current) = std::env::current_exe() {
        if let Some(dir) = current.parent() {
            candidates.push(dir.join("auto-editor.exe"));
            candidates.push(dir.join("bin").join("auto-editor.exe"));
        }
    }
    if let Some(dir) = option_env!("CARGO_MANIFEST_DIR") {
        candidates.push(Path::new(dir).join("bin").join("auto-editor.exe"));
    }

    // Search only explicit absolute directories from PATH (never `.` or relative paths).
    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            if dir.is_absolute() {
                candidates.push(dir.join("auto-editor.exe"));
            }
        }
    }

    let mut last_error: Option<String> = None;
    for candidate in candidates {
        if !candidate.is_file() {
            continue;
        }
        match validate_exe(&candidate) {
            Ok(version) => {
                return Ok(LocatedEngine {
                    exe: util::resolve_abs_path(&candidate),
                    version,
                });
            }
            Err(err) => last_error = Some(err),
        }
    }

    Err(last_error.unwrap_or_else(|| "Auto-Editor engine not found".to_owned()))
}

/// Verify that `path` points to an existing executable that responds to `--version`
/// quickly and outputs a plausible Auto-Editor version string.
pub fn validate_exe(path: &Path) -> Result<String, String> {
    let abs = util::resolve_abs_path(path);
    if !abs.is_file() {
        return Err(format!("Engine file does not exist: {}", abs.display()));
    }

    #[cfg(windows)]
    {
        let is_exe = abs
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("exe"))
            .unwrap_or(false);
        if !is_exe {
            return Err("Selected engine must be a .exe executable.".to_owned());
        }
    }

    let mut cmd = Command::new(&abs);
    cmd.arg("--version");
    let output = run_bounded(&mut cmd, Duration::from_secs(6), None)
        .map_err(|e| format!("Could not run {}: {e}", abs.display()))?;

    if !output.success {
        let error = util::sanitize_terminal_text(&String::from_utf8_lossy(&output.stderr));
        return Err(format!(
            "{} did not return a version: {}",
            abs.display(),
            error.trim()
        ));
    }

    let raw = util::sanitize_terminal_text(&String::from_utf8_lossy(&output.stdout));
    let version = raw.trim();
    if !looks_like_auto_editor_version(version) {
        return Err(format!(
            "{} does not look like Auto-Editor (--version returned \"{}\")",
            util::file_name_or_default(&abs),
            util::truncate_middle(version, 32)
        ));
    }

    Ok(version.to_owned())
}

fn looks_like_auto_editor_version(text: &str) -> bool {
    if text.is_empty() || text.len() > 64 {
        return false;
    }
    let lower = text.to_ascii_lowercase();
    if lower.contains("auto-editor") {
        return true;
    }
    // Auto-Editor 31.11.0 outputs e.g. `31.11.0`.
    let mut parts = text.split('.');
    matches!(
        (parts.next(), parts.next()),
        (Some(major), Some(minor))
            if !major.is_empty()
                && !minor.is_empty()
                && major.chars().all(|c| c.is_ascii_digit())
                && minor.chars().all(|c| c.is_ascii_digit())
    )
}
