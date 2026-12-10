//! Exclusive boundary for OS-specific adapters and Win32 FFI.
//!
//! All `unsafe` blocks in Caliber must remain isolated inside submodules of
//! `core/platform/` with explicit `// SAFETY:` invariants.

pub(crate) mod cpu_tracker;
pub mod file_dialog;
pub mod hygiene;
pub mod icons;
pub(crate) mod io_tracker;
pub mod job_object;
pub mod monitor;
pub mod power;
pub mod processes;
pub mod restart_manager;

use std::path::{Path, PathBuf};

use crate::core::error::{AppError, ErrorCode};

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
}
