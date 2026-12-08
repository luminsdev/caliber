//! Isolated Win32 Registry Run keys, Startup Folders, and Recycle Bin (`trash`) adapter.
//!
//! All `unsafe` Win32 Registry FFI calls for the `hygiene` module reside exclusively
//! in this file behind the pure-Rust [`HygienePlatform`] trait.

#![allow(unsafe_code)]

use std::path::{Path, PathBuf};

#[cfg(windows)]
use super::to_wide_null;
use crate::core::error::AppError;
use crate::modules::hygiene::types::{CacheCategory, StartupSource};

#[cfg(any(windows, test))]
const DEFAULT_NAME_BUF_UNITS: usize = 260;
#[cfg(any(windows, test))]
const MAX_REG_NAME_BUF_UNITS: usize = 16_384;
#[cfg(any(windows, test))]
const DEFAULT_DATA_BUF_BYTES: usize = 2048;
#[cfg(any(windows, test))]
const MAX_REG_DATA_BUF_BYTES: usize = 1024 * 1024;

#[cfg(any(windows, test))]
fn metadata_result_may_exist<T>(res: &std::io::Result<T>) -> bool {
    !matches!(res, Err(err) if err.kind() == std::io::ErrorKind::NotFound)
}

#[cfg(any(windows, test))]
fn path_may_still_exist(path: &Path) -> bool {
    metadata_result_may_exist(&std::fs::symlink_metadata(path))
}

#[cfg(any(windows, test))]
fn decode_reg_string(bytes: &[u8]) -> String {
    let mut units = Vec::with_capacity(bytes.len() / 2);
    for chunk in bytes.chunks_exact(2) {
        let unit = u16::from_le_bytes([chunk[0], chunk[1]]);
        if unit == 0 {
            break;
        }
        units.push(unit);
    }
    String::from_utf16_lossy(&units)
}

#[cfg(any(windows, test))]
fn grow_reg_enum_buffers(
    name_buf: &mut Vec<u16>,
    data_buf: &mut Vec<u8>,
    reported_data_len: u32,
) -> bool {
    let mut grew = false;
    let reported_data = reported_data_len as usize;
    if reported_data > data_buf.len() {
        if reported_data > MAX_REG_DATA_BUF_BYTES {
            return false;
        }
        let next_data = reported_data.saturating_add(2).min(MAX_REG_DATA_BUF_BYTES);
        if next_data > data_buf.len() {
            data_buf.resize(next_data, 0);
            grew = true;
        }
    }

    // `RegEnumValueW` updates `data_len` on `ERROR_MORE_DATA`, but does not update `name_len`.
    // When `data_buf` did not need to grow, double `name_buf` up to the Windows 16,384-unit cap.
    if !grew && name_buf.len() < MAX_REG_NAME_BUF_UNITS {
        let next_name = name_buf.len().saturating_mul(2).min(MAX_REG_NAME_BUF_UNITS);
        if next_name > name_buf.len() {
            name_buf.resize(next_name, 0);
            grew = true;
        }
    }

    grew
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnownCacheSpec {
    pub id: String,
    pub name: String,
    pub description: String,
    pub category: CacheCategory,
    pub root_path: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeleteStatus {
    Deleted,
    Locked(String),
    Failed(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawRegistryStartupEntry {
    pub source: StartupSource,
    pub name: String,
    pub command: String,
    pub location: String,
    pub expand_env: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartupFolders {
    pub user_folder: Option<PathBuf>,
    pub common_folder: Option<PathBuf>,
}

pub trait HygienePlatform: Send + Sync {
    fn resolve_known_cache_targets(&self) -> Vec<KnownCacheSpec>;
    fn delete_to_recycle_bin(&self, path: &Path) -> DeleteStatus;
    fn delete_batch_to_recycle_bin(&self, paths: &[PathBuf]) -> Vec<DeleteStatus>;
    fn delete_permanently(&self, path: &Path) -> DeleteStatus;
    fn list_registry_run_entries(&self) -> Result<Vec<RawRegistryStartupEntry>, AppError>;
    fn set_hkcu_run_value(
        &self,
        name: &str,
        command: &str,
        expand_env: bool,
    ) -> Result<(), AppError>;
    fn delete_hkcu_run_value(&self, name: &str) -> Result<(), AppError>;
    fn startup_folders(&self) -> StartupFolders;
}

fn classify_io_delete_err(err: &std::io::Error) -> DeleteStatus {
    if matches!(err.raw_os_error(), Some(32 | 33)) {
        DeleteStatus::Locked(format!("File in use ({err})"))
    } else {
        DeleteStatus::Failed(err.to_string())
    }
}

fn classify_trash_err(err: &trash::Error) -> DeleteStatus {
    let msg = err.to_string();
    if let trash::Error::Os { code, .. } = err {
        match *code as u32 {
            // COPYENGINE_E_SHARING_VIOLATION_SRC, COPYENGINE_E_SHARING_VIOLATION_DEST,
            // HRESULT_FROM_WIN32(ERROR_SHARING_VIOLATION), HRESULT_FROM_WIN32(ERROR_LOCK_VIOLATION)
            0x8027_000C | 0x8027_000D | 0x8007_0020 | 0x8007_0021 => {
                return DeleteStatus::Locked(msg);
            }
            // COPYENGINE_E_ACCESS_DENIED_SRC, E_ACCESSDENIED
            0x8027_0007 | 0x8007_0005 => {
                return DeleteStatus::Failed(msg);
            }
            _ => {}
        }
    }

    let lower = msg.to_ascii_lowercase();
    if lower.contains("sharing")
        || lower.contains("being used")
        || lower.contains("in use")
        || lower.contains("0x8027000c")
        || lower.contains("0x8027000d")
        || lower.contains("0x80070020")
        || lower.contains("0x80070021")
    {
        DeleteStatus::Locked(msg)
    } else {
        DeleteStatus::Failed(msg)
    }
}

pub fn default_known_cache_targets() -> Vec<KnownCacheSpec> {
    let mut specs = Vec::new();

    if let Some(temp) = std::env::var_os("TEMP").filter(|v| !v.is_empty()) {
        specs.push(KnownCacheSpec {
            id: "windows_temp".to_string(),
            name: "Windows User Temp".to_string(),
            description: "Temporary installer and application scratch files for the current user."
                .to_string(),
            category: CacheCategory::System,
            root_path: PathBuf::from(temp),
        });
    }

    if let Some(local) = std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()) {
        let local_path = PathBuf::from(&local);

        specs.push(KnownCacheSpec {
            id: "directx_shaders".to_string(),
            name: "DirectX Shader Cache".to_string(),
            description: "Compiled DirectX shaders rebuilt automatically by games and apps."
                .to_string(),
            category: CacheCategory::System,
            root_path: local_path.join("D3DSCache"),
        });

        let nvidia_dx = local_path.join("NVIDIA").join("DXCache");
        if nvidia_dx.exists() {
            specs.push(KnownCacheSpec {
                id: "nvidia_shaders".to_string(),
                name: "NVIDIA Shader Cache".to_string(),
                description: "Cached GPU shaders generated by the NVIDIA graphics driver."
                    .to_string(),
                category: CacheCategory::System,
                root_path: nvidia_dx,
            });
        }

        let amd_dx = local_path.join("AMD").join("DxCache");
        if amd_dx.exists() {
            specs.push(KnownCacheSpec {
                id: "amd_shaders".to_string(),
                name: "AMD Shader Cache".to_string(),
                description: "Cached GPU shaders generated by the AMD graphics driver.".to_string(),
                category: CacheCategory::System,
                root_path: amd_dx,
            });
        }

        specs.push(KnownCacheSpec {
            id: "pnpm_store".to_string(),
            name: "pnpm Store Cache".to_string(),
            description: "Content-addressable package store managed by pnpm.".to_string(),
            category: CacheCategory::Developer,
            root_path: local_path.join("pnpm").join("store"),
        });

        let npm_local = local_path.join("npm-cache");
        let npm_roaming = std::env::var_os("APPDATA")
            .filter(|v| !v.is_empty())
            .map(|a| PathBuf::from(a).join("npm-cache"));
        let npm_path = if npm_local.exists() {
            npm_local
        } else {
            npm_roaming.unwrap_or(npm_local)
        };
        specs.push(KnownCacheSpec {
            id: "npm_cache".to_string(),
            name: "npm Cache".to_string(),
            description: "Downloaded npm package tarballs and metadata cache.".to_string(),
            category: CacheCategory::Developer,
            root_path: npm_path,
        });

        specs.push(KnownCacheSpec {
            id: "pip_cache".to_string(),
            name: "pip Wheel & HTTP Cache".to_string(),
            description: "Cached Python wheels and HTTP responses managed by pip.".to_string(),
            category: CacheCategory::Developer,
            root_path: local_path.join("pip").join("Cache"),
        });

        specs.push(KnownCacheSpec {
            id: "nuget_cache".to_string(),
            name: "NuGet HTTP Cache".to_string(),
            description: "Cached .NET NuGet v3 index and package download responses.".to_string(),
            category: CacheCategory::Developer,
            root_path: local_path.join("NuGet").join("v3-cache"),
        });
    }

    let cargo_home = std::env::var_os("CARGO_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("USERPROFILE")
                .filter(|v| !v.is_empty())
                .map(|p| PathBuf::from(p).join(".cargo"))
        });
    if let Some(cargo) = cargo_home {
        specs.push(KnownCacheSpec {
            id: "cargo_cache".to_string(),
            name: "Cargo Registry Cache".to_string(),
            description: "Downloaded Rust crate archives (.crate) cached by Cargo.".to_string(),
            category: CacheCategory::Developer,
            root_path: cargo.join("registry").join("cache"),
        });
    }

    specs
}

#[cfg(windows)]
mod win32_impl {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;

    use windows::Win32::Foundation::{
        ERROR_ACCESS_DENIED, ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_NO_MORE_ITEMS,
        ERROR_SUCCESS,
    };
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_SET_VALUE, REG_EXPAND_SZ,
        REG_SZ, REG_VALUE_TYPE, RegCloseKey, RegDeleteValueW, RegEnumValueW, RegOpenKeyExW,
        RegQueryInfoKeyW, RegSetValueExW,
    };
    use windows::Win32::UI::Shell::{
        FOLDERID_CommonStartup, FOLDERID_Startup, KF_FLAG_DEFAULT, SHGetKnownFolderPath,
    };
    use windows::core::{GUID, PCWSTR, PWSTR};

    use crate::core::error::ErrorCode;

    use super::*;

    const RUN_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const RUN_WOW64_SUBKEY: &str = r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run";
    const MAX_ENUM_ENTRIES: u32 = 512;
    const MAX_MORE_DATA_RETRIES: usize = 10;
    const RECYCLE_BIN_CHUNK_SIZE: usize = 256;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
    const WIN32_ERROR_DIR_NOT_EMPTY: i32 = 145;

    fn is_reparse_or_symlink_meta(meta: &std::fs::Metadata) -> bool {
        use std::os::windows::fs::MetadataExt;
        meta.file_type().is_symlink()
            || (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0
    }

    #[expect(
        clippy::permissions_set_readonly_false,
        reason = "Windows-only module: clearing FILE_ATTRIBUTE_READONLY before delete does not alter NTFS ACLs, and Unix PermissionsExt does not exist on Windows"
    )]
    fn clear_readonly_if_set(path: &Path, meta: &std::fs::Metadata) {
        let mut perms = meta.permissions();
        if perms.readonly() {
            perms.set_readonly(false);
            let _ = std::fs::set_permissions(path, perms);
        }
    }

    fn delete_chunk_on_sta(chunk: &[(PathBuf, PathBuf)]) -> Vec<DeleteStatus> {
        let batch_err = match trash::delete_all(chunk.iter().map(|(_, clean)| clean)) {
            Ok(()) => return vec![DeleteStatus::Deleted; chunk.len()],
            Err(err) => err,
        };

        let mut statuses = vec![DeleteStatus::Deleted; chunk.len()];
        let survivors: Vec<usize> = chunk
            .iter()
            .enumerate()
            .filter(|(_, (orig, _))| path_may_still_exist(orig))
            .map(|(idx, _)| idx)
            .collect();

        if survivors.is_empty() {
            return statuses;
        }

        if chunk.len() == 1 {
            statuses[0] = classify_trash_err(&batch_err);
            return statuses;
        }

        // If some paths vanished concurrently (e.g. temp files deleted mid-batch) or were already
        // removed before an item error, retry `trash::delete_all` once on the surviving subset.
        let remaining: Vec<usize> = if survivors.len() < chunk.len() {
            match trash::delete_all(survivors.iter().map(|&idx| &chunk[idx].1)) {
                Ok(()) => return statuses,
                Err(retry_err) => {
                    if survivors.len() == 1 {
                        let idx = survivors[0];
                        if path_may_still_exist(&chunk[idx].0) {
                            statuses[idx] = classify_trash_err(&retry_err);
                        }
                        return statuses;
                    }
                    survivors
                        .into_iter()
                        .filter(|&idx| path_may_still_exist(&chunk[idx].0))
                        .collect()
                }
            }
        } else {
            survivors
        };

        // Classify each remaining survivor individually so unlocked items still succeed and
        // every locked/inaccessible item gets its exact per-item HRESULT classification.
        for idx in remaining {
            if let Err(err) = trash::delete(&chunk[idx].1)
                && path_may_still_exist(&chunk[idx].0)
            {
                statuses[idx] = classify_trash_err(&err);
            }
        }

        statuses
    }

    struct DirDeleteFrame {
        path: PathBuf,
        parent_idx: Option<usize>,
        visited: bool,
        child_locked: bool,
        child_other_failure: bool,
    }

    fn delete_permanently_safe(path: &Path) -> DeleteStatus {
        // Strip trailing separators / `.` so `symlink_metadata` inspects a junction itself
        // rather than traversing through a trailing backslash on Windows.
        let root: PathBuf = path.components().collect();
        let root_meta = match std::fs::symlink_metadata(&root) {
            Ok(meta) => meta,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                return DeleteStatus::Deleted;
            }
            Err(err) => return classify_io_delete_err(&err),
        };

        if is_reparse_or_symlink_meta(&root_meta) {
            return DeleteStatus::Failed(format!(
                "Refused to permanently delete reparse point or symlink '{}'",
                path.display()
            ));
        }

        if !root_meta.is_dir() {
            clear_readonly_if_set(&root, &root_meta);
            return match std::fs::remove_file(&root) {
                Ok(()) => DeleteStatus::Deleted,
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => DeleteStatus::Deleted,
                Err(err) => classify_io_delete_err(&err),
            };
        }

        let mut stack = vec![DirDeleteFrame {
            path: root,
            parent_idx: None,
            visited: false,
            child_locked: false,
            child_other_failure: false,
        }];
        let mut first_locked: Option<String> = None;
        let mut first_failure: Option<String> = None;

        while let Some(top_idx) = stack.len().checked_sub(1) {
            if !stack[top_idx].visited {
                stack[top_idx].visited = true;
                let dir_path = stack[top_idx].path.clone();

                let entries = match std::fs::read_dir(&dir_path) {
                    Ok(entries) => entries,
                    Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
                    Err(err) => {
                        match classify_io_delete_err(&err) {
                            DeleteStatus::Locked(msg) => {
                                stack[top_idx].child_locked = true;
                                first_locked.get_or_insert(msg);
                            }
                            DeleteStatus::Failed(msg) => {
                                stack[top_idx].child_other_failure = true;
                                first_failure.get_or_insert(msg);
                            }
                            DeleteStatus::Deleted => {}
                        }
                        continue;
                    }
                };

                let mut child_dirs: Vec<PathBuf> = Vec::new();
                for entry_res in entries {
                    let entry = match entry_res {
                        Ok(entry) => entry,
                        Err(err) => {
                            match classify_io_delete_err(&err) {
                                DeleteStatus::Locked(msg) => {
                                    stack[top_idx].child_locked = true;
                                    first_locked.get_or_insert(msg);
                                }
                                DeleteStatus::Failed(msg) => {
                                    stack[top_idx].child_other_failure = true;
                                    first_failure.get_or_insert(msg);
                                }
                                DeleteStatus::Deleted => {}
                            }
                            continue;
                        }
                    };

                    let child_path = entry.path();
                    let child_meta = match std::fs::symlink_metadata(&child_path) {
                        Ok(meta) => meta,
                        Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
                        Err(err) => {
                            match classify_io_delete_err(&err) {
                                DeleteStatus::Locked(msg) => {
                                    stack[top_idx].child_locked = true;
                                    first_locked.get_or_insert(msg);
                                }
                                DeleteStatus::Failed(msg) => {
                                    stack[top_idx].child_other_failure = true;
                                    first_failure.get_or_insert(msg);
                                }
                                DeleteStatus::Deleted => {}
                            }
                            continue;
                        }
                    };

                    if is_reparse_or_symlink_meta(&child_meta) {
                        stack[top_idx].child_other_failure = true;
                        first_failure.get_or_insert_with(|| {
                            format!(
                                "Refused to permanently delete nested reparse point or symlink '{}'",
                                child_path.display()
                            )
                        });
                        continue;
                    }

                    if child_meta.is_dir() {
                        child_dirs.push(child_path);
                    } else {
                        clear_readonly_if_set(&child_path, &child_meta);
                        if let Err(err) = std::fs::remove_file(&child_path)
                            && err.kind() != std::io::ErrorKind::NotFound
                        {
                            match classify_io_delete_err(&err) {
                                DeleteStatus::Locked(msg) => {
                                    stack[top_idx].child_locked = true;
                                    first_locked.get_or_insert(msg);
                                }
                                DeleteStatus::Failed(msg) => {
                                    stack[top_idx].child_other_failure = true;
                                    first_failure.get_or_insert(msg);
                                }
                                DeleteStatus::Deleted => {}
                            }
                        }
                    }
                }

                for child_dir in child_dirs {
                    stack.push(DirDeleteFrame {
                        path: child_dir,
                        parent_idx: Some(top_idx),
                        visited: false,
                        child_locked: false,
                        child_other_failure: false,
                    });
                }
            } else if let Some(frame) = stack.pop() {
                let mut frame_locked = frame.child_locked;
                let mut frame_other = frame.child_other_failure;
                let mut remove_err: Option<std::io::Error> = None;

                match std::fs::symlink_metadata(&frame.path) {
                    Ok(meta) => {
                        if is_reparse_or_symlink_meta(&meta) {
                            frame_other = true;
                            first_failure.get_or_insert_with(|| {
                                format!(
                                    "Refused to permanently delete reparse point or symlink '{}'",
                                    frame.path.display()
                                )
                            });
                        } else {
                            clear_readonly_if_set(&frame.path, &meta);
                            if let Err(err) = std::fs::remove_dir(&frame.path)
                                && err.kind() != std::io::ErrorKind::NotFound
                            {
                                remove_err = Some(err);
                            }
                        }
                    }
                    Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                    Err(err) => {
                        remove_err = Some(err);
                    }
                }

                if let Some(err) = remove_err {
                    if err.raw_os_error() == Some(WIN32_ERROR_DIR_NOT_EMPTY) {
                        if !frame_locked && !frame_other {
                            frame_other = true;
                            first_failure.get_or_insert_with(|| err.to_string());
                        }
                    } else {
                        match classify_io_delete_err(&err) {
                            DeleteStatus::Locked(msg) => {
                                frame_locked = true;
                                first_locked.get_or_insert(msg);
                            }
                            DeleteStatus::Failed(msg) => {
                                frame_other = true;
                                first_failure.get_or_insert(msg);
                            }
                            DeleteStatus::Deleted => {}
                        }
                    }

                    if let Some(parent) = frame.parent_idx.and_then(|idx| stack.get_mut(idx)) {
                        parent.child_locked |= frame_locked;
                        parent.child_other_failure |= frame_other;
                    } else if frame_other {
                        return DeleteStatus::Failed(
                            first_failure.unwrap_or_else(|| err.to_string()),
                        );
                    } else if frame_locked {
                        return DeleteStatus::Locked(
                            first_locked.unwrap_or_else(|| err.to_string()),
                        );
                    } else {
                        return DeleteStatus::Failed(err.to_string());
                    }
                } else if frame_other || frame_locked {
                    // Propagate reparse refusal if directory itself was turned into a reparse point.
                    if let Some(parent) = frame.parent_idx.and_then(|idx| stack.get_mut(idx)) {
                        parent.child_locked |= frame_locked;
                        parent.child_other_failure |= frame_other;
                    } else if path_may_still_exist(&frame.path) {
                        if frame_other {
                            return DeleteStatus::Failed(first_failure.unwrap_or_else(|| {
                                "Failed to permanently delete directory".to_string()
                            }));
                        }
                        return DeleteStatus::Locked(first_locked.unwrap_or_else(|| {
                            "Directory contains files in use by another process".to_string()
                        }));
                    }
                }
            }
        }

        DeleteStatus::Deleted
    }

    struct HKeyGuard(HKEY);

    impl Drop for HKeyGuard {
        fn drop(&mut self) {
            if !self.0.is_invalid() {
                // SAFETY: `self.0` was opened via `RegOpenKeyExW` and is closed once on drop.
                unsafe {
                    let _ = RegCloseKey(self.0);
                }
            }
        }
    }

    struct CoTaskMemPwstrGuard(PWSTR);

    impl Drop for CoTaskMemPwstrGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: `self.0` was allocated by `SHGetKnownFolderPath` via the COM task
                // allocator and is freed exactly once with `CoTaskMemFree` on drop.
                unsafe {
                    CoTaskMemFree(Some(self.0.0.cast::<std::ffi::c_void>().cast_const()));
                }
            }
        }
    }

    fn known_folder_path(folder_id: &GUID) -> Option<PathBuf> {
        // SAFETY: `folder_id` references a valid static `KNOWNFOLDERID` GUID. On success,
        // `SHGetKnownFolderPath` returns a COM-allocated NUL-terminated UTF-16 path owned
        // immediately by `CoTaskMemPwstrGuard`.
        let raw_ptr = unsafe { SHGetKnownFolderPath(folder_id, KF_FLAG_DEFAULT, None) }.ok()?;
        let guard = CoTaskMemPwstrGuard(raw_ptr);
        if guard.0.is_null() {
            return None;
        }
        // SAFETY: `guard.0` is non-null, NUL-terminated UTF-16, and remains live until `guard` drops.
        let wide = unsafe { guard.0.as_wide() };
        if wide.is_empty() {
            return None;
        }
        Some(PathBuf::from(OsString::from_wide(wide)))
    }

    fn open_hkcu_run_write(action_label: &str) -> Result<HKeyGuard, AppError> {
        let wide_subkey = to_wide_null(RUN_SUBKEY);
        let mut hkey = HKEY::default();
        // SAFETY: `wide_subkey` is NUL-terminated UTF-16; opens current user's Run key for writing.
        let open_res = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(wide_subkey.as_ptr()),
                Some(0),
                KEY_SET_VALUE,
                &mut hkey,
            )
        };
        if open_res != ERROR_SUCCESS {
            return Err(AppError::internal(
                ErrorCode::RegistryError,
                format!("Failed to open current-user Startup registry key for {action_label}."),
            )
            .with_detail(format!("win32_error={}", open_res.0)));
        }
        Ok(HKeyGuard(hkey))
    }

    fn enumerate_run_key(
        root: HKEY,
        subkey: &str,
        source: StartupSource,
        location_label: &str,
        out: &mut Vec<RawRegistryStartupEntry>,
    ) -> Result<(), AppError> {
        let wide_subkey = to_wide_null(subkey);
        let mut hkey = HKEY::default();
        // SAFETY: `wide_subkey` is NUL-terminated UTF-16; `hkey` receives the opened handle on success.
        let open_res = unsafe {
            RegOpenKeyExW(
                root,
                PCWSTR(wide_subkey.as_ptr()),
                Some(0),
                KEY_READ,
                &mut hkey,
            )
        };
        if open_res == ERROR_FILE_NOT_FOUND || open_res == ERROR_ACCESS_DENIED {
            return Ok(());
        }
        if open_res != ERROR_SUCCESS {
            return Err(AppError::internal(
                ErrorCode::RegistryError,
                format!("Failed to open startup key '{location_label}'"),
            )
            .with_detail(format!("win32_error={}", open_res.0)));
        }

        let guard = HKeyGuard(hkey);

        let mut max_value_name_len: u32 = 0;
        let mut max_value_data_len: u32 = 0;
        // SAFETY: `guard.0` is an open `KEY_READ` handle; output pointers are valid stack locals.
        let info_res = unsafe {
            RegQueryInfoKeyW(
                guard.0,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                Some(&mut max_value_name_len),
                Some(&mut max_value_data_len),
                None,
                None,
            )
        };

        let initial_name_cap = if info_res == ERROR_SUCCESS {
            (max_value_name_len as usize)
                .saturating_add(1)
                .clamp(DEFAULT_NAME_BUF_UNITS, MAX_REG_NAME_BUF_UNITS)
        } else {
            DEFAULT_NAME_BUF_UNITS
        };
        let initial_data_cap = if info_res == ERROR_SUCCESS {
            (max_value_data_len as usize)
                .saturating_add(2)
                .clamp(DEFAULT_DATA_BUF_BYTES, MAX_REG_DATA_BUF_BYTES)
        } else {
            DEFAULT_DATA_BUF_BYTES
        };

        let mut name_buf = vec![0_u16; initial_name_cap];
        let mut data_buf = vec![0_u8; initial_data_cap];

        for index in 0..MAX_ENUM_ENTRIES {
            let mut status = ERROR_SUCCESS;
            let mut name_len: u32 = 0;
            let mut value_type: u32 = 0;
            let mut data_len: u32 = 0;

            for _attempt in 0..=MAX_MORE_DATA_RETRIES {
                name_len = u32::try_from(name_buf.len()).unwrap_or(u32::MAX);
                value_type = 0;
                data_len = u32::try_from(data_buf.len()).unwrap_or(u32::MAX);

                // SAFETY: Buffers and length pointers are valid for the duration of `RegEnumValueW`.
                status = unsafe {
                    RegEnumValueW(
                        guard.0,
                        index,
                        Some(PWSTR(name_buf.as_mut_ptr())),
                        &mut name_len,
                        None,
                        Some(&mut value_type),
                        Some(data_buf.as_mut_ptr()),
                        Some(&mut data_len),
                    )
                };

                if status == ERROR_MORE_DATA {
                    if !grow_reg_enum_buffers(&mut name_buf, &mut data_buf, data_len) {
                        break;
                    }
                    continue;
                }
                break;
            }

            if status == ERROR_NO_MORE_ITEMS {
                break;
            }
            if status != ERROR_SUCCESS {
                continue;
            }

            let reg_type = REG_VALUE_TYPE(value_type);
            if reg_type != REG_SZ && reg_type != REG_EXPAND_SZ {
                continue;
            }

            let name_units = (name_len as usize).min(name_buf.len());
            let name = String::from_utf16_lossy(&name_buf[..name_units]);
            // Skip only the unnamed `(Default)` value; preserve whitespace-only value names.
            if name.is_empty() {
                continue;
            }
            let data_bytes = (data_len as usize).min(data_buf.len());
            let command = decode_reg_string(&data_buf[..data_bytes]);

            out.push(RawRegistryStartupEntry {
                source,
                name,
                command,
                location: location_label.to_string(),
                expand_env: reg_type == REG_EXPAND_SZ,
            });
        }

        Ok(())
    }

    pub struct Win32HygienePlatform;

    impl Win32HygienePlatform {
        pub fn new() -> Self {
            Self
        }
    }

    impl Default for Win32HygienePlatform {
        fn default() -> Self {
            Self::new()
        }
    }

    impl HygienePlatform for Win32HygienePlatform {
        fn resolve_known_cache_targets(&self) -> Vec<KnownCacheSpec> {
            default_known_cache_targets()
        }

        fn delete_to_recycle_bin(&self, path: &Path) -> DeleteStatus {
            self.delete_batch_to_recycle_bin(&[path.to_path_buf()])
                .into_iter()
                .next()
                .unwrap_or_else(|| {
                    DeleteStatus::Failed("Recycle Bin worker returned no status".to_string())
                })
        }

        fn delete_batch_to_recycle_bin(&self, paths: &[PathBuf]) -> Vec<DeleteStatus> {
            if paths.is_empty() {
                return Vec::new();
            }

            let item_count = paths.len();
            let pairs: Vec<(PathBuf, PathBuf)> = paths
                .iter()
                .map(|orig| {
                    let clean = PathBuf::from(crate::core::platform::strip_verbatim_prefix(orig));
                    (orig.clone(), clean)
                })
                .collect();

            // `trash` initializes COM with COINIT_APARTMENTTHREADED via thread-local storage
            // and panics if called from an already-MTA thread. Execute the entire batch on a
            // fresh uninitialized thread so STA initialization always succeeds.
            let handle = match std::thread::Builder::new()
                .name("caliber-recycle-sta".to_string())
                .spawn(move || {
                    let mut out = Vec::with_capacity(pairs.len());
                    for chunk in pairs.chunks(RECYCLE_BIN_CHUNK_SIZE) {
                        out.extend(delete_chunk_on_sta(chunk));
                    }
                    out
                }) {
                Ok(handle) => handle,
                Err(err) => {
                    return vec![
                        DeleteStatus::Failed(format!(
                            "Failed to start Recycle Bin worker thread: {err}"
                        ));
                        item_count
                    ];
                }
            };

            match handle.join() {
                Ok(statuses) if statuses.len() == item_count => statuses,
                Ok(mut statuses) => {
                    statuses.resize(
                        item_count,
                        DeleteStatus::Failed(
                            "Recycle Bin worker returned incomplete results".to_string(),
                        ),
                    );
                    statuses
                }
                Err(_) => vec![
                    DeleteStatus::Failed(
                        "Recycle Bin worker thread terminated unexpectedly".to_string()
                    );
                    item_count
                ],
            }
        }

        fn delete_permanently(&self, path: &Path) -> DeleteStatus {
            delete_permanently_safe(path)
        }

        fn list_registry_run_entries(&self) -> Result<Vec<RawRegistryStartupEntry>, AppError> {
            let mut entries = Vec::new();
            enumerate_run_key(
                HKEY_CURRENT_USER,
                RUN_SUBKEY,
                StartupSource::HkcuRun,
                r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
                &mut entries,
            )?;
            enumerate_run_key(
                HKEY_LOCAL_MACHINE,
                RUN_SUBKEY,
                StartupSource::HklmRun,
                r"HKLM\Software\Microsoft\Windows\CurrentVersion\Run",
                &mut entries,
            )?;
            enumerate_run_key(
                HKEY_LOCAL_MACHINE,
                RUN_WOW64_SUBKEY,
                StartupSource::HklmRunWow64,
                r"HKLM\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run",
                &mut entries,
            )?;
            Ok(entries)
        }

        fn set_hkcu_run_value(
            &self,
            name: &str,
            command: &str,
            expand_env: bool,
        ) -> Result<(), AppError> {
            let guard = open_hkcu_run_write("writing")?;

            let wide_name = to_wide_null(name);
            let wide_val = to_wide_null(command);
            let byte_slice: &[u8] = {
                // SAFETY: `wide_val` is a valid contiguous `Vec<u16>`, and `u8` has alignment 1.
                unsafe {
                    std::slice::from_raw_parts(
                        wide_val.as_ptr().cast::<u8>(),
                        wide_val.len() * std::mem::size_of::<u16>(),
                    )
                }
            };

            let value_type = if expand_env { REG_EXPAND_SZ } else { REG_SZ };

            // SAFETY: `guard.0` is an open HKCU key; `wide_name` and `byte_slice` are valid UTF-16 buffers.
            let set_res = unsafe {
                RegSetValueExW(
                    guard.0,
                    PCWSTR(wide_name.as_ptr()),
                    Some(0),
                    value_type,
                    Some(byte_slice),
                )
            };
            if set_res != ERROR_SUCCESS {
                return Err(AppError::internal(
                    ErrorCode::RegistryError,
                    format!("Failed to restore startup entry '{name}'."),
                )
                .with_detail(format!("win32_error={}", set_res.0)));
            }
            Ok(())
        }

        fn delete_hkcu_run_value(&self, name: &str) -> Result<(), AppError> {
            let guard = open_hkcu_run_write("editing")?;

            let wide_name = to_wide_null(name);
            // SAFETY: `guard.0` is open for `KEY_SET_VALUE` and `wide_name` is NUL-terminated UTF-16.
            let del_res = unsafe { RegDeleteValueW(guard.0, PCWSTR(wide_name.as_ptr())) };
            if del_res == ERROR_FILE_NOT_FOUND {
                return Err(AppError::user(
                    ErrorCode::RegistryError,
                    format!("Startup entry '{name}' was not found."),
                )
                .with_detail(format!("win32_error={}", del_res.0)));
            }
            if del_res != ERROR_SUCCESS {
                return Err(AppError::internal(
                    ErrorCode::RegistryError,
                    format!("Failed to disable startup entry '{name}'."),
                )
                .with_detail(format!("win32_error={}", del_res.0)));
            }
            Ok(())
        }

        fn startup_folders(&self) -> StartupFolders {
            let user_folder = known_folder_path(&FOLDERID_Startup).or_else(|| {
                std::env::var_os("APPDATA")
                    .filter(|v| !v.is_empty())
                    .map(|p| {
                        PathBuf::from(p)
                            .join("Microsoft")
                            .join("Windows")
                            .join("Start Menu")
                            .join("Programs")
                            .join("Startup")
                    })
            });
            let common_folder = known_folder_path(&FOLDERID_CommonStartup).or_else(|| {
                std::env::var_os("PROGRAMDATA")
                    .filter(|v| !v.is_empty())
                    .map(|p| {
                        PathBuf::from(p)
                            .join("Microsoft")
                            .join("Windows")
                            .join("Start Menu")
                            .join("Programs")
                            .join("Startup")
                    })
            });

            StartupFolders {
                user_folder,
                common_folder,
            }
        }
    }
}

#[cfg(windows)]
pub use win32_impl::Win32HygienePlatform;

#[cfg(not(windows))]
pub struct Win32HygienePlatform;

#[cfg(not(windows))]
impl Win32HygienePlatform {
    pub fn new() -> Self {
        Self
    }
}

#[cfg(not(windows))]
impl Default for Win32HygienePlatform {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(not(windows))]
impl HygienePlatform for Win32HygienePlatform {
    fn resolve_known_cache_targets(&self) -> Vec<KnownCacheSpec> {
        Vec::new()
    }

    fn delete_to_recycle_bin(&self, _path: &Path) -> DeleteStatus {
        DeleteStatus::Failed("Recycle Bin requires Windows".to_string())
    }

    fn delete_batch_to_recycle_bin(&self, paths: &[PathBuf]) -> Vec<DeleteStatus> {
        vec![DeleteStatus::Failed("Recycle Bin requires Windows".to_string()); paths.len()]
    }

    fn delete_permanently(&self, _path: &Path) -> DeleteStatus {
        DeleteStatus::Failed("Cleanup requires Windows".to_string())
    }

    fn list_registry_run_entries(&self) -> Result<Vec<RawRegistryStartupEntry>, AppError> {
        Ok(Vec::new())
    }

    fn set_hkcu_run_value(
        &self,
        _name: &str,
        _command: &str,
        _expand_env: bool,
    ) -> Result<(), AppError> {
        Err(AppError::unavailable("Startup registry requires Windows"))
    }

    fn delete_hkcu_run_value(&self, _name: &str) -> Result<(), AppError> {
        Err(AppError::unavailable("Startup registry requires Windows"))
    }

    fn startup_folders(&self) -> StartupFolders {
        StartupFolders {
            user_folder: None,
            common_folder: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn delete_permanently_clears_readonly_file_and_dir_and_refuses_junction_without_deleting_outside_target()
     {
        use std::fs;
        use tempfile::TempDir;

        let dir = TempDir::new().unwrap();
        let outside_dir = dir.path().join("outside");
        fs::create_dir_all(&outside_dir).unwrap();
        let keep_file = outside_dir.join("keep.txt");
        fs::write(&keep_file, b"preserve me").unwrap();

        // 1. Read-only standalone file
        let ro_file = dir.path().join("readonly.txt");
        fs::write(&ro_file, b"ro-file").unwrap();
        let mut file_perms = fs::metadata(&ro_file).unwrap().permissions();
        file_perms.set_readonly(true);
        fs::set_permissions(&ro_file, file_perms).unwrap();

        // 2. Read-only standalone subdirectory with read-only child
        let ro_dir = dir.path().join("readonly-dir");
        fs::create_dir_all(&ro_dir).unwrap();
        let ro_inner = ro_dir.join("inner.txt");
        fs::write(&ro_inner, b"ro-inner").unwrap();
        let mut inner_perms = fs::metadata(&ro_inner).unwrap().permissions();
        inner_perms.set_readonly(true);
        fs::set_permissions(&ro_inner, inner_perms).unwrap();
        let mut dir_perms = fs::metadata(&ro_dir).unwrap().permissions();
        dir_perms.set_readonly(true);
        fs::set_permissions(&ro_dir, dir_perms).unwrap();

        // 3. Standalone NTFS junction pointing to outside_dir
        let standalone_junction = dir.path().join("standalone-junction");
        let status = std::process::Command::new("cmd")
            .args([
                "/C",
                "mklink",
                "/J",
                &standalone_junction.to_string_lossy(),
                &outside_dir.to_string_lossy(),
            ])
            .status()
            .unwrap();
        assert!(status.success(), "mklink /J should succeed");

        // 4. Container directory holding read-only file, read-only subdir, and nested junction
        let mixed_dir = dir.path().join("mixed");
        let mixed_ro_sub = mixed_dir.join("ro-sub");
        fs::create_dir_all(&mixed_ro_sub).unwrap();
        let mixed_ro_file = mixed_dir.join("ro.txt");
        fs::write(&mixed_ro_file, b"ro").unwrap();
        let mut p = fs::metadata(&mixed_ro_file).unwrap().permissions();
        p.set_readonly(true);
        fs::set_permissions(&mixed_ro_file, p).unwrap();

        let mixed_sub_file = mixed_ro_sub.join("sub.txt");
        fs::write(&mixed_sub_file, b"sub").unwrap();
        let mut p = fs::metadata(&mixed_sub_file).unwrap().permissions();
        p.set_readonly(true);
        fs::set_permissions(&mixed_sub_file, p).unwrap();
        let mut p = fs::metadata(&mixed_ro_sub).unwrap().permissions();
        p.set_readonly(true);
        fs::set_permissions(&mixed_ro_sub, p).unwrap();

        let nested_junction = mixed_dir.join("nested-junction");
        let status = std::process::Command::new("cmd")
            .args([
                "/C",
                "mklink",
                "/J",
                &nested_junction.to_string_lossy(),
                &outside_dir.to_string_lossy(),
            ])
            .status()
            .unwrap();
        assert!(status.success(), "nested mklink /J should succeed");

        let platform = Win32HygienePlatform::new();

        assert_eq!(platform.delete_permanently(&ro_file), DeleteStatus::Deleted);
        assert!(!ro_file.exists());

        assert_eq!(platform.delete_permanently(&ro_dir), DeleteStatus::Deleted);
        assert!(!ro_dir.exists());

        assert!(matches!(
            platform.delete_permanently(&standalone_junction),
            DeleteStatus::Failed(_)
        ));
        assert!(fs::symlink_metadata(&standalone_junction).is_ok());
        assert_eq!(fs::read(&keep_file).unwrap(), b"preserve me");

        assert!(matches!(
            platform.delete_permanently(&mixed_dir),
            DeleteStatus::Failed(_)
        ));
        assert!(!mixed_ro_file.exists());
        assert!(!mixed_ro_sub.exists());
        assert!(fs::symlink_metadata(&nested_junction).is_ok());
        assert_eq!(fs::read(&keep_file).unwrap(), b"preserve me");

        // Trailing-backslash junction must also be refused without touching target
        let trailing_junction = PathBuf::from(format!("{}\\", standalone_junction.display()));
        assert!(matches!(
            platform.delete_permanently(&trailing_junction),
            DeleteStatus::Failed(_)
        ));
        assert!(fs::symlink_metadata(&standalone_junction).is_ok());
        assert_eq!(fs::read(&keep_file).unwrap(), b"preserve me");

        // Clean up junctions cleanly before TempDir drops.
        let _ = fs::remove_dir(&standalone_junction);
        let _ = fs::remove_dir(&nested_junction);
    }

    #[cfg(windows)]
    #[test]
    fn delete_permanently_preserves_locked_on_dir_not_empty_from_locked_child_while_deleting_unlocked_siblings()
     {
        use std::fs::{self, OpenOptions};
        use std::os::windows::fs::OpenOptionsExt;
        use tempfile::TempDir;

        let dir = TempDir::new().unwrap();
        let container = dir.path().join("container");
        let sub = container.join("sub");
        fs::create_dir_all(&sub).unwrap();

        let unlocked_top = container.join("unlocked.tmp");
        let unlocked_nested = sub.join("unlocked-nested.tmp");
        let locked_nested = sub.join("locked.tmp");
        fs::write(&unlocked_top, b"delete-me").unwrap();
        fs::write(&unlocked_nested, b"delete-me-too").unwrap();
        fs::write(&locked_nested, b"keep-locked").unwrap();

        // Hold exclusive handle (`share_mode(0)`) to trigger genuine ERROR_SHARING_VIOLATION (32).
        let _lock_guard = OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(0)
            .open(&locked_nested)
            .unwrap();

        let platform = Win32HygienePlatform::new();
        let status = platform.delete_permanently(&container);

        assert!(
            matches!(status, DeleteStatus::Locked(_)),
            "expected DeleteStatus::Locked when ERROR_DIR_NOT_EMPTY is caused solely by locked child, got: {status:?}"
        );
        assert!(
            !unlocked_top.exists(),
            "unlocked top sibling must be deleted"
        );
        assert!(
            !unlocked_nested.exists(),
            "unlocked nested sibling must be deleted"
        );
        assert!(locked_nested.exists(), "locked child remains intact");
    }

    #[test]
    fn classify_trash_err_distinguishes_sharing_locks_from_access_denied() {
        for locked_hr in [0x8027_000C_u32, 0x8027_000D, 0x8007_0020, 0x8007_0021] {
            let err = trash::Error::Os {
                code: locked_hr as i32,
                description: format!("hr={locked_hr:#010x}"),
            };
            assert!(
                matches!(classify_trash_err(&err), DeleteStatus::Locked(_)),
                "expected Locked for HRESULT {locked_hr:#010x}"
            );
        }

        for failed_hr in [0x8027_0007_u32, 0x8007_0005] {
            let err = trash::Error::Os {
                code: failed_hr as i32,
                description: format!("access denied ({failed_hr:#010x})"),
            };
            assert!(
                matches!(classify_trash_err(&err), DeleteStatus::Failed(_)),
                "expected Failed for HRESULT {failed_hr:#010x}"
            );
        }

        assert!(matches!(
            classify_io_delete_err(&std::io::Error::from_raw_os_error(32)),
            DeleteStatus::Locked(_)
        ));
        assert!(matches!(
            classify_io_delete_err(&std::io::Error::from_raw_os_error(33)),
            DeleteStatus::Locked(_)
        ));
        assert!(matches!(
            classify_io_delete_err(&std::io::Error::from_raw_os_error(5)),
            DeleteStatus::Failed(_)
        ));
    }

    #[test]
    fn path_may_still_exist_treats_only_not_found_as_vanished() {
        use tempfile::TempDir;

        assert!(metadata_result_may_exist(&Ok(())));
        assert!(metadata_result_may_exist::<()>(&Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "access denied",
        ))));
        assert!(!metadata_result_may_exist::<()>(&Err(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "missing",
        ))));

        let dir = TempDir::new().unwrap();
        let existing = dir.path().join("present.tmp");
        std::fs::write(&existing, b"data").unwrap();
        let missing = dir.path().join("vanished.tmp");

        assert!(path_may_still_exist(&existing));
        assert!(!path_may_still_exist(&missing));
    }

    #[test]
    fn delete_batch_to_recycle_bin_short_circuits_empty_input() {
        let platform = Win32HygienePlatform::new();
        assert!(platform.delete_batch_to_recycle_bin(&[]).is_empty());
    }

    #[test]
    fn decode_reg_string_stops_at_first_nul_and_ignores_trailing_garbage() {
        let wide: Vec<u16> = "app.exe\0garbage\0".encode_utf16().collect();
        let bytes: Vec<u8> = wide.into_iter().flat_map(u16::to_le_bytes).collect();
        assert_eq!(decode_reg_string(&bytes), "app.exe");
    }

    #[test]
    fn grow_reg_enum_buffers_grows_data_and_name_within_caps() {
        let mut name_buf = vec![0_u16; DEFAULT_NAME_BUF_UNITS];
        let mut data_buf = vec![0_u8; DEFAULT_DATA_BUF_BYTES];

        // Larger reported data grows data_buf (+2 for UTF-16 NUL) without touching name_buf.
        assert!(grow_reg_enum_buffers(&mut name_buf, &mut data_buf, 4096));
        assert_eq!(data_buf.len(), 4098);
        assert_eq!(name_buf.len(), DEFAULT_NAME_BUF_UNITS);

        // When reported_data fits in data_buf, name_buf doubles up to 16_384.
        let mut doublings = 0;
        while name_buf.len() < MAX_REG_NAME_BUF_UNITS {
            assert!(grow_reg_enum_buffers(&mut name_buf, &mut data_buf, 128));
            doublings += 1;
        }
        assert_eq!(name_buf.len(), MAX_REG_NAME_BUF_UNITS);
        assert!(doublings <= 8);

        // At cap with fitting data_len, returns false so retry loop terminates.
        assert!(!grow_reg_enum_buffers(&mut name_buf, &mut data_buf, 128));

        // Data up to 1 MiB is allowed; data exceeding 1 MiB is refused.
        assert!(grow_reg_enum_buffers(
            &mut name_buf,
            &mut data_buf,
            MAX_REG_DATA_BUF_BYTES as u32
        ));
        assert_eq!(data_buf.len(), MAX_REG_DATA_BUF_BYTES);
        assert!(!grow_reg_enum_buffers(
            &mut name_buf,
            &mut data_buf,
            (MAX_REG_DATA_BUF_BYTES + 1) as u32
        ));
    }

    #[cfg(windows)]
    #[test]
    fn startup_folders_resolves_user_startup_via_known_folder_path() {
        let platform = Win32HygienePlatform::new();
        let folders = platform.startup_folders();
        let user_dir = folders
            .user_folder
            .expect("Windows user Startup folder should resolve");
        assert!(!user_dir.as_os_str().is_empty());
        assert!(
            user_dir
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.eq_ignore_ascii_case("Startup")),
            "unexpected user Startup path: {}",
            user_dir.display()
        );
    }

    mod prop_tests {
        use proptest::prelude::*;

        use super::*;

        fn non_nul_string_strategy() -> impl Strategy<Value = String> {
            prop::collection::vec(
                any::<char>().prop_filter("must not contain NUL", |&ch| ch != '\0'),
                0..=48,
            )
            .prop_map(|chars| chars.into_iter().collect())
        }

        proptest! {
            #![proptest_config(ProptestConfig {
                failure_persistence: None,
                cases: 256,
                ..ProptestConfig::default()
            })]

            #[test]
            fn prop_decode_reg_string_stops_at_first_nul(
                prefix_str in non_nul_string_strategy(),
                prefix_units in prop::collection::vec(1_u16..=u16::MAX, 0..=48),
                trailing_garbage in prop::collection::vec(any::<u8>(), 0..=64),
                raw_arbitrary in prop::collection::vec(any::<u8>(), 0..=97),
                odd_tail_byte in any::<u8>(),
            ) {
                // 1. Valid Unicode string followed by UTF-16 NUL + arbitrary trailing garbage (even/odd).
                let mut str_bytes: Vec<u8> = prefix_str
                    .encode_utf16()
                    .flat_map(u16::to_le_bytes)
                    .collect();
                str_bytes.extend_from_slice(&[0x00, 0x00]);
                str_bytes.extend_from_slice(&trailing_garbage);

                let decoded_str = decode_reg_string(&str_bytes);
                prop_assert_eq!(decoded_str.as_str(), prefix_str.as_str());
                prop_assert!(!decoded_str.contains('\0'));

                // 2. Arbitrary non-zero UTF-16 code units (including lone surrogates) + NUL + trailing garbage.
                let mut unit_bytes: Vec<u8> = prefix_units
                    .iter()
                    .copied()
                    .flat_map(u16::to_le_bytes)
                    .collect();
                unit_bytes.extend_from_slice(&[0x00, 0x00]);
                unit_bytes.extend_from_slice(&trailing_garbage);

                let decoded_units = decode_reg_string(&unit_bytes);
                let expected_units = String::from_utf16_lossy(&prefix_units);
                prop_assert_eq!(decoded_units.as_str(), expected_units.as_str());
                prop_assert!(!decoded_units.contains('\0'));

                // 3. Completely arbitrary raw bytes (including empty and odd lengths) never panic.
                let decoded_raw = decode_reg_string(&raw_arbitrary);
                prop_assert!(!decoded_raw.contains('\0'));
                let expected_raw_units: Vec<u16> = raw_arbitrary
                    .chunks_exact(2)
                    .map(|chunk| u16::from_le_bytes([chunk[0], chunk[1]]))
                    .take_while(|&u| u != 0)
                    .collect();
                let expected_raw = String::from_utf16_lossy(&expected_raw_units);
                prop_assert_eq!(decoded_raw.as_str(), expected_raw.as_str());

                // 4. Appending a single trailing odd byte to an even-length slice does not alter decoding.
                if raw_arbitrary.len() % 2 == 0 {
                    let mut odd_buf = raw_arbitrary.clone();
                    odd_buf.push(odd_tail_byte);
                    prop_assert_eq!(decode_reg_string(&odd_buf), decoded_raw);
                }
            }
        }
    }
}
