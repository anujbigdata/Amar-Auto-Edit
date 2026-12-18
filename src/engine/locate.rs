use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use crate::engine::run_bounded;
use crate::util;

/// SHA-256 of the official Auto-Editor 31.11.0 Windows x64 executable distributed
/// with Amar Studio. Automatic discovery refuses any other file.
pub const PINNED_ENGINE_SHA256: &str =
    "2adae0f8020d23de491357f7d79215365720d67b8722204eaca2ae33876c88fa";
/// Auto-Editor CLI surface used by this app was verified against this version.
pub const SUPPORTED_ENGINE_VERSION: &str = "31.11.0";
/// Publisher shown in the Authenticode signer certificate.
pub const EXPECTED_SIGNER: &str = "Basswood-io LLC";

pub struct LocatedEngine {
    pub exe: PathBuf,
    pub version: String,
}

/// Locate the bundled, signed Auto-Editor engine beside the application binary.
/// Only the app directory candidates are searched: no environment variables,
/// PATH directories, persisted paths or compile-time developer paths are used.
pub fn locate_engine() -> Result<LocatedEngine, String> {
    let current = std::env::current_exe()
        .map_err(|e| format!("Could not determine the application path: {e}"))?;
    let dir = current
        .parent()
        .ok_or_else(|| "The application path has no parent folder.".to_owned())?;

    let candidates = [
        dir.join("bin").join("auto-editor.exe"),
        dir.join("auto-editor.exe"),
    ];

    let mut errors: Vec<String> = Vec::new();
    for candidate in candidates {
        if !candidate.is_file() {
            continue;
        }
        match verify_engine(&candidate, true) {
            Ok(version) => {
                return Ok(LocatedEngine {
                    exe: util::resolve_abs_path(&candidate)?,
                    version,
                });
            }
            Err(err) => errors.push(err),
        }
    }

    if errors.is_empty() {
        Err(
            "Bundled Auto-Editor 31.11.0 engine not found beside the app. Place the signed engine at bin\\auto-editor.exe or use Locate engine."
                .to_owned(),
        )
    } else {
        Err(errors.join(" "))
    }
}

/// Verify an explicitly user-selected engine executable. Requires a valid
/// Authenticode signature from `Basswood-io LLC` and exact version 31.11.0.
pub fn validate_exe(path: &Path) -> Result<String, String> {
    verify_engine(path, false)
}

pub(crate) fn verify_engine(path: &Path, require_pinned_hash: bool) -> Result<String, String> {
    let abs = util::resolve_abs_path(path)?;
    if util::is_network_or_device_path(&abs) {
        return Err("Refusing to run an engine from a network or device path.".to_owned());
    }
    let meta = std::fs::symlink_metadata(&abs)
        .map_err(|_| format!("Engine file does not exist: {}", abs.display()))?;
    if !meta.is_file() || meta.file_type().is_symlink() || util::is_reparse_metadata(&meta) {
        return Err(format!(
            "Engine must be a regular local file (not a link or reparse point): {}",
            abs.display()
        ));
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

        let signer = verify_authenticode(&abs)?;
        if !signer_matches(&signer) {
            return Err(format!(
                "Engine signature is not from {EXPECTED_SIGNER} (found \"{}\").",
                util::truncate_middle(&util::sanitize_display_text(&signer), 64)
            ));
        }
    }

    if require_pinned_hash {
        let hash = sha256_file(&abs)
            .map_err(|e| format!("Could not hash {}: {e}", abs.display()))?;
        if !hash.eq_ignore_ascii_case(PINNED_ENGINE_SHA256) {
            return Err(format!(
                "Bundled engine hash does not match the pinned Auto-Editor {SUPPORTED_ENGINE_VERSION} build (found {}).",
                util::truncate_middle(&hash, 32)
            ));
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
    if version != SUPPORTED_ENGINE_VERSION {
        return Err(format!(
            "Unsupported Auto-Editor version {version}; Amar Studio requires exactly {SUPPORTED_ENGINE_VERSION}."
        ));
    }

    Ok(version.to_owned())
}

fn signer_matches(signer: &str) -> bool {
    signer.trim().eq_ignore_ascii_case(EXPECTED_SIGNER)
}

/// Parse `major.minor.patch` numeric versions only. This intentionally rejects
/// arbitrary text containing `auto-editor` so a spoofed `--version` alone cannot pass.
pub(crate) fn looks_like_auto_editor_version(text: &str) -> bool {
    if text.is_empty() || text.len() > 64 {
        return false;
    }
    let mut parts = text.split('.');
    let (Some(major), Some(minor), Some(patch), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return false;
    };
    [major, minor, patch].iter().all(|part| {
        !part.is_empty() && part.len() <= 6 && part.chars().all(|c| c.is_ascii_digit())
    })
}

#[cfg(windows)]
fn verify_authenticode(path: &Path) -> Result<String, String> {
    use std::ffi::c_void;
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::Foundation::{HANDLE, HWND};
    use windows::Win32::Security::Cryptography::{
        CertGetNameStringW, CERT_NAME_SIMPLE_DISPLAY_TYPE,
    };
    use windows::Win32::Security::WinTrust::{
        WTHelperGetProvCertFromChain, WTHelperGetProvSignerFromChain,
        WTHelperProvDataFromStateData, WinVerifyTrust, WINTRUST_ACTION_GENERIC_VERIFY_V2,
        WINTRUST_DATA, WINTRUST_DATA_0, WINTRUST_FILE_INFO, WTD_CACHE_ONLY_URL_RETRIEVAL,
        WTD_CHOICE_FILE, WTD_REVOKE_NONE, WTD_STATEACTION_CLOSE, WTD_STATEACTION_VERIFY,
        WTD_UI_NONE,
    };

    let wide = HSTRING::from(path.as_os_str());
    let mut file_info = WINTRUST_FILE_INFO {
        cbStruct: std::mem::size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: PCWSTR(wide.as_ptr()),
        hFile: HANDLE::default(),
        pgKnownSubject: std::ptr::null_mut(),
    };
    let mut data = WINTRUST_DATA {
        cbStruct: std::mem::size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        fdwRevocationChecks: WTD_REVOKE_NONE,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 {
            pFile: &mut file_info,
        },
        dwStateAction: WTD_STATEACTION_VERIFY,
        dwProvFlags: WTD_CACHE_ONLY_URL_RETRIEVAL,
        ..Default::default()
    };
    let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    let status = unsafe {
        WinVerifyTrust(
            HWND::default(),
            &mut action,
            &mut data as *mut WINTRUST_DATA as *mut c_void,
        )
    };

    let mut signer: Option<String> = None;
    if status == 0 && !data.hWVTStateData.is_invalid() {
        unsafe {
            let provider = WTHelperProvDataFromStateData(data.hWVTStateData);
            if !provider.is_null() {
                let prov_signer = WTHelperGetProvSignerFromChain(provider, 0, false, 0);
                if !prov_signer.is_null() {
                    let prov_cert = WTHelperGetProvCertFromChain(prov_signer, 0);
                    if !prov_cert.is_null() && !(*prov_cert).pCert.is_null() {
                        let cert = (*prov_cert).pCert;
                        let mut buf = [0u16; 256];
                        let n = CertGetNameStringW(
                            cert,
                            CERT_NAME_SIMPLE_DISPLAY_TYPE,
                            0,
                            None,
                            Some(&mut buf),
                        );
                        let len = (n as usize).min(buf.len());
                        if len > 0 {
                            let taken = if buf[len - 1] == 0 { len - 1 } else { len };
                            signer = Some(String::from_utf16_lossy(&buf[..taken]));
                        }
                    }
                }
            }
        }
    }

    // Always release WinTrust provider state.
    data.dwStateAction = WTD_STATEACTION_CLOSE;
    unsafe {
        WinVerifyTrust(
            HWND::default(),
            &mut action,
            &mut data as *mut WINTRUST_DATA as *mut c_void,
        );
    }

    if status != 0 {
        return Err(format!(
            "Authenticode verification failed for {} (0x{:08X}).",
            path.display(),
            status as u32
        ));
    }
    signer.ok_or_else(|| "Authenticode signature has no signer certificate.".to_owned())
}

#[cfg(not(windows))]
fn verify_authenticode(_path: &Path) -> Result<String, String> {
    Err("Authenticode verification is only supported on Windows.".to_owned())
}

fn sha256_file(path: &Path) -> Result<String, String> {
    let mut file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finalize_hex())
}

/// Compact streaming SHA-256 for pinning/verifying engine binaries without
/// allocating the whole file in memory.
struct Sha256 {
    state: [u32; 8],
    block: [u8; 64],
    block_len: usize,
    total_len: u64,
}

impl Sha256 {
    fn new() -> Self {
        Self {
            state: [
                0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c,
                0x1f83d9ab, 0x5be0cd19,
            ],
            block: [0u8; 64],
            block_len: 0,
            total_len: 0,
        }
    }

    fn update(&mut self, mut data: &[u8]) {
        self.total_len = self.total_len.wrapping_add(data.len() as u64);
        if self.block_len > 0 {
            let need = 64 - self.block_len;
            let take = need.min(data.len());
            self.block[self.block_len..self.block_len + take].copy_from_slice(&data[..take]);
            self.block_len += take;
            data = &data[take..];
            if self.block_len == 64 {
                let block = self.block;
                self.compress(&block);
                self.block_len = 0;
            }
        }
        let (blocks, rem) = data.as_chunks::<64>();
        for block in blocks {
            self.compress(block);
        }
        if !rem.is_empty() {
            self.block[..rem.len()].copy_from_slice(rem);
            self.block_len = rem.len();
        }
    }

    fn finalize_hex(mut self) -> String {
        let bit_len = self.total_len.wrapping_mul(8);
        let mut padding = [0u8; 128];
        padding[..self.block_len].copy_from_slice(&self.block[..self.block_len]);
        padding[self.block_len] = 0x80;
        let total = if self.block_len < 56 { 64 } else { 128 };
        padding[total - 8..total].copy_from_slice(&bit_len.to_be_bytes());
        let (blocks, _) = padding[..total].as_chunks::<64>();
        for block in blocks {
            self.compress(block);
        }
        let mut out = String::with_capacity(64);
        for word in self.state {
            for byte in word.to_be_bytes() {
                out.push_str(&format!("{byte:02x}"));
            }
        }
        out
    }

    fn compress(&mut self, block: &[u8; 64]) {
        const K: [u32; 64] = [
            0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
            0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
            0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
            0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
            0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
            0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
            0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
            0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
            0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
            0xc67178f2,
        ];
        let mut w = [0u32; 64];
        for (i, word) in w.iter_mut().take(16).enumerate() {
            *word = u32::from_be_bytes([
                block[i * 4],
                block[i * 4 + 1],
                block[i * 4 + 2],
                block[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }

        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = self.state;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ (!e & g);
            let temp1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        self.state[0] = self.state[0].wrapping_add(a);
        self.state[1] = self.state[1].wrapping_add(b);
        self.state[2] = self.state[2].wrapping_add(c);
        self.state[3] = self.state[3].wrapping_add(d);
        self.state[4] = self.state[4].wrapping_add(e);
        self.state[5] = self.state[5].wrapping_add(f);
        self.state[6] = self.state[6].wrapping_add(g);
        self.state[7] = self.state[7].wrapping_add(h);
    }
}

#[cfg(test)]
pub(crate) fn sha256_bytes_for_test(data: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(data);
    h.finalize_hex()
}
