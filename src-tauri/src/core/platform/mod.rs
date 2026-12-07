//! Exclusive boundary for OS-specific adapters and Win32 FFI.
//!
//! Milestone 0 keeps `#![forbid(unsafe_code)]` at crate root. When Win32 FFI
//! is introduced in Milestones 1–3, all `unsafe` blocks must remain isolated
//! inside this module with explicit `// SAFETY:` invariants.

use std::path::PathBuf;

use crate::core::error::{AppError, ErrorCode};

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
