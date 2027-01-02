//! Exclusive boundary for OS-specific adapters and Win32 FFI.
//!
//! All `unsafe` blocks in Caliber must remain isolated inside submodules of
//! `core/platform/` with explicit `// SAFETY:` invariants.

pub(crate) mod app_windows;
pub mod calibration;
pub(crate) mod cpu_tracker;
pub mod file_dialog;
pub mod hygiene;
pub mod icons;
pub(crate) mod io_tracker;
pub mod job_object;
pub mod message_box;
pub mod monitor;
pub mod power;
pub mod processes;
pub(crate) mod reparse;
pub mod restart_manager;
pub mod updates;
pub mod webview;

use std::path::{Component, Path, PathBuf, Prefix};

use crate::core::error::{AppError, ErrorCode};

fn is_verbatim_drive_prefix(raw: &str) -> bool {
    let bytes = raw.as_bytes();
    bytes.len() >= 6
        && &bytes[..4] == br"\\?\"
        && bytes[4].is_ascii_alphabetic()
        && bytes[5] == b':'
        && (bytes.len() == 6 || bytes[6] == b'\\' || bytes[6] == b'/')
}

/// Returns `true` if `path` is a UNC (`\\server\share`), verbatim-UNC (`\\?\UNC\...`),
/// Win32 device (`\\.\...`, `\\?\Volume{...}`), or NT object namespace (`\??\...`) path,
/// while allowing local verbatim drive paths (`\\?\<Drive>:\...`).
pub fn is_unc_or_device_path(path: &Path) -> bool {
    if let Some(Component::Prefix(prefix)) = path.components().next() {
        match prefix.kind() {
            Prefix::UNC(..)
            | Prefix::VerbatimUNC(..)
            | Prefix::DeviceNS(..)
            | Prefix::Verbatim(_) => return true,
            Prefix::Disk(_) | Prefix::VerbatimDisk(_) => {}
        }
    }

    let raw = path.to_string_lossy();
    let bytes = raw.as_bytes();
    if bytes.len() >= 4
        && matches!(bytes[0], b'\\' | b'/')
        && bytes[1] == b'?'
        && bytes[2] == b'?'
        && matches!(bytes[3], b'\\' | b'/')
    {
        return true;
    }

    bytes.len() >= 2
        && matches!(bytes[0], b'\\' | b'/')
        && matches!(bytes[1], b'\\' | b'/')
        && !is_verbatim_drive_prefix(&raw)
}

/// Strips Windows extended-length verbatim path prefixes (`\\?\` and `\\?\UNC\`).
pub fn strip_verbatim_prefix(path: &Path) -> String {
    let raw = path.to_string_lossy();
    if raw
        .get(..8)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(r"\\?\unc\"))
    {
        format!(r"\\{}", &raw[8..])
    } else if let Some(stripped) = raw.strip_prefix(r"\\?\") {
        stripped.to_string()
    } else {
        raw.into_owned()
    }
}

/// Encodes a Rust string slice as a NUL-terminated UTF-16 buffer for Win32 wide APIs.
pub fn to_wide_null(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Resolves Caliber's per-user persistent data directory (`%APPDATA%\Caliber` on Windows).
pub fn caliber_data_dir() -> Result<PathBuf, AppError> {
    if let Some(appdata) = std::env::var_os("APPDATA")
        && !appdata.is_empty()
    {
        return Ok(PathBuf::from(appdata).join("Caliber"));
    }

    if let Some(local) = std::env::var_os("LOCALAPPDATA")
        && !local.is_empty()
    {
        return Ok(PathBuf::from(local).join("Caliber"));
    }

    if let Some(home) = std::env::var_os("HOME")
        && !home.is_empty()
    {
        return Ok(PathBuf::from(home).join(".config").join("Caliber"));
    }

    Err(AppError::unavailable(
        "Unable to resolve user configuration directory (APPDATA/HOME missing)",
    )
    .with_detail(format!("code={:?}", ErrorCode::Unavailable)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn to_wide_null_appends_nul_terminator() {
        let wide = to_wide_null("Caliber");
        assert_eq!(wide.last(), Some(&0));
        assert_eq!(String::from_utf16_lossy(&wide[..wide.len() - 1]), "Caliber");
    }

    #[test]
    fn strip_verbatim_prefix_handles_mixed_case_unc_and_drive_paths() {
        assert_eq!(
            strip_verbatim_prefix(Path::new(r"\\?\C:\Dev\app.exe")),
            r"C:\Dev\app.exe"
        );
        assert_eq!(
            strip_verbatim_prefix(Path::new(r"\\?\UNC\server\share\file.txt")),
            r"\\server\share\file.txt"
        );
        assert_eq!(
            strip_verbatim_prefix(Path::new(r"\\?\unc\server\share\file.txt")),
            r"\\server\share\file.txt"
        );
        assert_eq!(
            strip_verbatim_prefix(Path::new(r"\\?\uNc\server\share")),
            r"\\server\share"
        );
        assert_eq!(
            strip_verbatim_prefix(Path::new(r"C:\Normal\path.txt")),
            r"C:\Normal\path.txt"
        );
        assert_eq!(strip_verbatim_prefix(Path::new("éé")), "éé");
    }

    #[test]
    fn is_unc_or_device_path_classifies_network_device_and_local_paths() {
        for forbidden in [
            r"\\server\share\file.txt",
            "//server/share/file.txt",
            r"\\?\UNC\server\share\file.txt",
            r"\\.\NUL",
            r"\\.\C:\Windows",
            "//./PhysicalDrive0",
            r"\??\C:\Windows",
            r"\??\NUL",
            "/??/C:/Temp",
            r"\\?\Volume{01234567-89ab-cdef-0123-456789abcdef}\",
        ] {
            assert!(
                is_unc_or_device_path(Path::new(forbidden)),
                "expected UNC/device path to be detected: {forbidden}"
            );
        }

        for allowed in [
            r"C:\Dev\app.exe",
            "C:/Dev/app.exe",
            r"\\?\C:\Dev\app.exe",
            "relative/path.txt",
        ] {
            assert!(
                !is_unc_or_device_path(Path::new(allowed)),
                "expected local path to be allowed: {allowed}"
            );
        }
    }
}
