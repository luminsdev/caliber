//! Isolated Win32 COM/STA Shell, Known Folders, shortcut inspection, and storage-query FFI adapter.

#![allow(
    unsafe_code,
    reason = "Isolated Win32 Shell, COM STA, and filesystem storage-query FFI adapter for hygiene"
)]

use std::ffi::OsString;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

use jiff::Timestamp;
use windows::Win32::Foundation::{
    GetLastError, HANDLE, INVALID_HANDLE_VALUE, NO_ERROR, RPC_E_CHANGED_MODE, SetLastError,
};
use windows::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_COMPRESSED, FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_SPARSE_FILE, FindClose,
    FindFirstFileW, GetCompressedFileSizeW, GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives,
    INVALID_FILE_SIZE, WIN32_FIND_DATAW,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoCreateInstance,
    CoInitializeEx, CoTaskMemFree, CoUninitialize, IPersistFile, STGM_READ,
};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    FOLDERID_CommonStartup, FOLDERID_Downloads, FOLDERID_Startup, ILCreateFromPathW, ILFree,
    IShellLinkW, KF_FLAG_DEFAULT, SHGetKnownFolderPath, SHOpenFolderAndSelectItems, SHQUERYRBINFO,
    SHQueryRecycleBinW, SLGP_RAWPATH, ShellExecuteW, ShellLink,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{GUID, Interface, PCWSTR, PWSTR, w};

use crate::core::error::{AppError, ErrorCode};
use crate::core::platform::{strip_verbatim_prefix, to_wide_null};

use super::{
    DriveCapacity, DriveStorageOverview, RadarEnvRoots, StartupFolders, is_reparse_or_symlink_meta,
    non_empty_env_path, normalize_system_drive_root, push_unique_path,
};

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

struct ComGuard(bool);

impl ComGuard {
    fn init_sta() -> Result<Self, AppError> {
        // SAFETY: Standard per-thread COM STA initialization with null reserved pointer.
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
        if hr.is_ok() {
            Ok(Self(true))
        } else if hr == RPC_E_CHANGED_MODE {
            // Thread already initialized COM in another apartment model; do not call CoUninitialize.
            Ok(Self(false))
        } else {
            Err(AppError::internal(
                ErrorCode::Internal,
                "Failed to initialize Windows Shell services.",
            )
            .with_detail(hr.message()))
        }
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: Matches the successful `CoInitializeEx` call on this thread.
            unsafe {
                CoUninitialize();
            }
        }
    }
}

struct PidlGuard(*mut ITEMIDLIST);

impl Drop for PidlGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: `self.0` was allocated by `ILCreateFromPathW` and is freed exactly once.
            unsafe {
                ILFree(Some(self.0.cast_const()));
            }
        }
    }
}

fn reveal_path_on_sta(clean_path: &str) -> Result<(), AppError> {
    let _com = ComGuard::init_sta()?;
    let normalized: PathBuf = Path::new(clean_path).components().collect();
    let meta = std::fs::symlink_metadata(&normalized).map_err(|err| {
        if err.kind() == std::io::ErrorKind::NotFound {
            AppError::user(
                ErrorCode::InvalidInput,
                "Target path no longer exists on disk.",
            )
            .with_detail(err.to_string())
        } else {
            AppError::user(
                ErrorCode::PathNotAllowed,
                "Unable to inspect path before opening File Explorer.",
            )
            .with_detail(err.to_string())
        }
    })?;

    if is_reparse_or_symlink_meta(&meta) {
        return Err(AppError::user(
            ErrorCode::PathNotAllowed,
            "Refused to reveal a symlink or NTFS junction in File Explorer.",
        ));
    }

    let normalized_str = normalized.to_string_lossy();
    let wide = to_wide_null(&normalized_str);
    if meta.is_dir() {
        // SAFETY: `wide` is a valid NUL-terminated UTF-16 directory path, `w!("explore")`
        // is a static UTF-16 verb, and we are running on a COM STA thread.
        let ret = unsafe {
            ShellExecuteW(
                None,
                w!("explore"),
                PCWSTR(wide.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            )
        };
        if (ret.0 as isize) <= 32 {
            return Err(AppError::internal(
                ErrorCode::Internal,
                "Failed to open folder in Windows File Explorer.",
            )
            .with_detail(format!("shell_execute_code={}", ret.0 as isize)));
        }
        return Ok(());
    }

    if !meta.is_file() {
        return Err(AppError::user(
            ErrorCode::PathNotAllowed,
            "Only regular files and directories can be revealed in File Explorer.",
        ));
    }

    // SAFETY: `wide` is a valid NUL-terminated UTF-16 file path. `ILCreateFromPathW`
    // returns either null or an owned PIDL immediately wrapped in `PidlGuard`.
    let raw_pidl = unsafe { ILCreateFromPathW(PCWSTR(wide.as_ptr())) };
    if raw_pidl.is_null() {
        return Err(AppError::internal(
            ErrorCode::Internal,
            "Failed to locate item in Windows File Explorer.",
        )
        .with_detail(clean_path.to_string()));
    }
    let pidl = PidlGuard(raw_pidl);

    // SAFETY: `pidl.0` is a valid non-null PIDL pointing to an existing regular file on an STA
    // thread; passing `apidl = None` opens the parent folder and selects that exact item.
    unsafe { SHOpenFolderAndSelectItems(pidl.0.cast_const(), None, 0) }.map_err(|err| {
        AppError::internal(ErrorCode::Internal, "Failed to open File Explorer.")
            .with_detail(err.to_string())
    })?;
    Ok(())
}

fn open_recycle_bin_on_sta() -> Result<(), AppError> {
    let _com = ComGuard::init_sta()?;
    // SAFETY: `w!("open")` and `w!("shell:RecycleBinFolder")` are static NUL-terminated
    // UTF-16 strings invoked on a COM STA thread.
    let ret = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            w!("shell:RecycleBinFolder"),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    if (ret.0 as isize) <= 32 {
        return Err(
            AppError::internal(ErrorCode::Internal, "Failed to open Windows Recycle Bin.")
                .with_detail(format!("shell_execute_code={}", ret.0 as isize)),
        );
    }
    Ok(())
}

fn open_startup_settings_on_sta() -> Result<(), AppError> {
    let _com = ComGuard::init_sta()?;
    // SAFETY: `w!("open")` and `w!("ms-settings:startupapps")` are static NUL-terminated
    // UTF-16 strings invoked on a COM STA thread.
    let ret = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            w!("ms-settings:startupapps"),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    if (ret.0 as isize) <= 32 {
        return Err(AppError::internal(
            ErrorCode::Internal,
            "Failed to open Windows Startup Settings.",
        )
        .with_detail(format!("shell_execute_code={}", ret.0 as isize)));
    }
    Ok(())
}

fn resolve_shortcut_target_on_sta(clean_path: &str) -> Option<PathBuf> {
    let _com = ComGuard::init_sta().ok()?;
    // SAFETY: COM STA is initialized on this thread; `ShellLink` is a standard Windows Shell
    // CLSID instantiated strictly in-process for read-only `.lnk` inspection.
    let shell_link: IShellLinkW =
        unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }.ok()?;
    let persist: IPersistFile = shell_link.cast().ok()?;
    let wide_path = to_wide_null(clean_path);
    // SAFETY: `wide_path` is a valid NUL-terminated UTF-16 path; `STGM_READ` opens the
    // shortcut file strictly read-only without resolving or triggering MSI repair.
    unsafe { persist.Load(PCWSTR(wide_path.as_ptr()), STGM_READ) }.ok()?;

    let mut target_buf = [0_u16; 1024];
    // SAFETY: `target_buf` is a valid writable UTF-16 buffer; `SLGP_RAWPATH` avoids
    // network/filesystem resolution and returns the stored path string.
    unsafe {
        shell_link.GetPath(
            &mut target_buf,
            std::ptr::null_mut(),
            SLGP_RAWPATH.0.cast_unsigned(),
        )
    }
    .ok()?;

    let end = target_buf
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(target_buf.len());
    if end == 0 {
        return None;
    }
    let target = String::from_utf16_lossy(&target_buf[..end]);
    let trimmed = target.trim();
    (!trimmed.is_empty()).then(|| PathBuf::from(trimmed))
}

pub(super) fn startup_folders() -> StartupFolders {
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

/// `DRIVE_FIXED` lives in a `windows` crate feature that Caliber does not need otherwise.
const DRIVE_FIXED: u32 = 3;

fn drive_capacity(drive_root: String) -> Result<DriveCapacity, AppError> {
    let wide_root = to_wide_null(&drive_root);

    let mut free_available: u64 = 0;
    let mut total_bytes: u64 = 0;
    let mut total_free: u64 = 0;
    // SAFETY: `wide_root` is a valid NUL-terminated UTF-16 volume root path and all three
    // out-pointers reference valid stack `u64` locals.
    unsafe {
        GetDiskFreeSpaceExW(
            PCWSTR(wide_root.as_ptr()),
            Some(&mut free_available),
            Some(&mut total_bytes),
            Some(&mut total_free),
        )
    }
    .map_err(|err| {
        AppError::internal(
            ErrorCode::Internal,
            format!("Failed to query disk space for '{drive_root}'."),
        )
        .with_detail(err.to_string())
    })?;

    let free_bytes = free_available.min(total_bytes);
    Ok(DriveCapacity {
        drive_root,
        total_bytes: total_bytes as f64,
        free_bytes: free_bytes as f64,
        used_bytes: total_bytes.saturating_sub(free_bytes) as f64,
    })
}

/// Fixed drives besides `system_root`. Drives that cannot be read, such as locked ones, are left
/// out.
fn other_fixed_drives(system_root: &str) -> Vec<DriveCapacity> {
    // SAFETY: `GetLogicalDrives` takes no arguments and returns a bit mask, or 0 on failure.
    let mask = unsafe { GetLogicalDrives() };
    (b'A'..=b'Z')
        .enumerate()
        .filter(|(bit, _)| mask & (1 << bit) != 0)
        .map(|(_, letter)| format!("{}:\\", char::from(letter)))
        .filter(|root| !root.eq_ignore_ascii_case(system_root))
        .filter(|root| {
            let wide_root = to_wide_null(root);
            // SAFETY: `wide_root` is a valid NUL-terminated UTF-16 volume root path.
            unsafe { GetDriveTypeW(PCWSTR(wide_root.as_ptr())) == DRIVE_FIXED }
        })
        .filter_map(|root| drive_capacity(root).ok())
        .filter(|drive| drive.total_bytes > 0.0)
        .collect()
}

pub(super) fn storage_overview() -> Result<DriveStorageOverview, AppError> {
    let system_drive =
        drive_capacity(normalize_system_drive_root(std::env::var_os("SystemDrive")))?;

    let mut rb_info = SHQUERYRBINFO {
        cbSize: u32::try_from(std::mem::size_of::<SHQUERYRBINFO>()).unwrap_or(0),
        ..Default::default()
    };
    // SAFETY: Passing `PCWSTR::null()` queries Recycle Bin totals across all local drives;
    // `rb_info.cbSize` is initialized to `size_of::<SHQUERYRBINFO>()`.
    let (recycle_bin_bytes, recycle_bin_items) =
        match unsafe { SHQueryRecycleBinW(PCWSTR::null(), &mut rb_info) } {
            Ok(()) => (
                rb_info.i64Size.max(0) as f64,
                u32::try_from(rb_info.i64NumItems.max(0)).unwrap_or(u32::MAX),
            ),
            Err(_) => (0.0, 0),
        };

    Ok(DriveStorageOverview {
        other_drives: other_fixed_drives(&system_drive.drive_root),
        drive_root: system_drive.drive_root,
        total_bytes: system_drive.total_bytes,
        free_bytes: system_drive.free_bytes,
        used_bytes: system_drive.used_bytes,
        recycle_bin_bytes,
        recycle_bin_items,
        captured_at: Timestamp::now().to_string(),
    })
}

pub(super) fn physical_file_size(path: &Path, file_attributes: u32, logical_len: u64) -> u64 {
    let is_sparse_or_compressed =
        (file_attributes & (FILE_ATTRIBUTE_SPARSE_FILE.0 | FILE_ATTRIBUTE_COMPRESSED.0)) != 0;
    let is_vhdx = path
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("vhdx"));
    if !is_sparse_or_compressed && !is_vhdx {
        return logical_len;
    }

    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut high: u32 = 0;
    // SAFETY: `SetLastError(NO_ERROR)` clears thread-local last error so `INVALID_FILE_SIZE`
    // can be distinguished unambiguously from a valid 4 GiB - 1 file size after
    // `GetCompressedFileSizeW`. `wide` is NUL-terminated UTF-16 and `high` is a valid stack local.
    let (low, last_err) = unsafe {
        SetLastError(NO_ERROR);
        let low = GetCompressedFileSizeW(PCWSTR(wide.as_ptr()), Some(&mut high));
        let err = GetLastError();
        (low, err)
    };

    if low == INVALID_FILE_SIZE && last_err != NO_ERROR {
        logical_len
    } else {
        (u64::from(high) << 32) | u64::from(low)
    }
}

pub(super) fn resolve_radar_env_roots() -> RadarEnvRoots {
    let local_appdata = non_empty_env_path("LOCALAPPDATA");
    let appdata = non_empty_env_path("APPDATA");
    let user_profile = non_empty_env_path("USERPROFILE");

    let downloads = known_folder_path(&FOLDERID_Downloads)
        .or_else(|| user_profile.as_ref().map(|p| p.join("Downloads")));

    let local_pnpm_store_fallback = local_appdata
        .as_ref()
        .map(|local| local.join("pnpm").join("store"));
    let pnpm_store = non_empty_env_path("PNPM_HOME")
        .map(|home| home.join("store"))
        .or_else(|| local_pnpm_store_fallback.clone());

    let uv_cache = local_appdata
        .as_ref()
        .map(|local| local.join("uv").join("cache"));
    let bun_cache = user_profile
        .as_ref()
        .map(|profile| profile.join(".bun").join("install").join("cache"));

    let docker_wsl = local_appdata
        .as_ref()
        .map(|local| local.join("Docker").join("wsl"));
    let packages_dir = local_appdata.as_ref().map(|local| local.join("Packages"));

    let mut onedrive_roots = Vec::new();
    for key in ["OneDrive", "OneDriveConsumer", "OneDriveCommercial"] {
        if let Some(root) = non_empty_env_path(key) {
            push_unique_path(&mut onedrive_roots, root);
        }
    }
    if let Some(ref profile) = user_profile {
        push_unique_path(&mut onedrive_roots, profile.join("OneDrive"));
    }

    RadarEnvRoots {
        local_appdata,
        appdata,
        user_profile,
        downloads,
        pnpm_store,
        local_pnpm_store_fallback,
        uv_cache,
        bun_cache,
        docker_wsl,
        packages_dir,
        onedrive_roots,
    }
}

pub(super) fn reveal_path_in_explorer(canonical_path: &Path) -> Result<(), AppError> {
    let clean_path = crate::core::platform::strip_verbatim_prefix(canonical_path);
    let handle = std::thread::Builder::new()
        .name("caliber-hygiene-explorer-sta".to_string())
        .spawn(move || reveal_path_on_sta(&clean_path))
        .map_err(|err| {
            AppError::internal(
                ErrorCode::Internal,
                "Failed to launch File Explorer helper thread.",
            )
            .with_detail(err.to_string())
        })?;

    handle.join().map_err(|_| {
        AppError::internal(
            ErrorCode::Internal,
            "File Explorer helper thread terminated unexpectedly.",
        )
    })?
}

pub(super) fn open_recycle_bin() -> Result<(), AppError> {
    let handle = std::thread::Builder::new()
        .name("caliber-recycle-open-sta".to_string())
        .spawn(open_recycle_bin_on_sta)
        .map_err(|err| {
            AppError::internal(
                ErrorCode::Internal,
                "Failed to launch Recycle Bin helper thread.",
            )
            .with_detail(err.to_string())
        })?;

    handle.join().map_err(|_| {
        AppError::internal(
            ErrorCode::Internal,
            "Recycle Bin helper thread terminated unexpectedly.",
        )
    })?
}

pub(super) fn resolve_shortcut_target(lnk_path: &Path) -> Option<PathBuf> {
    let meta = std::fs::symlink_metadata(lnk_path).ok()?;
    if is_reparse_or_symlink_meta(&meta) || !meta.is_file() {
        return None;
    }
    let clean_path = strip_verbatim_prefix(lnk_path);
    let handle = std::thread::Builder::new()
        .name("caliber-lnk-resolve-sta".to_string())
        .spawn(move || resolve_shortcut_target_on_sta(&clean_path))
        .ok()?;
    handle.join().ok().flatten()
}

pub(super) fn read_reparse_tag(path: &Path) -> Option<u32> {
    struct FindHandleGuard(HANDLE);

    impl Drop for FindHandleGuard {
        fn drop(&mut self) {
            if !self.0.is_invalid() && self.0 != INVALID_HANDLE_VALUE {
                // SAFETY: `self.0` was opened by `FindFirstFileW` and is closed once on drop.
                unsafe {
                    let _ = FindClose(self.0);
                }
            }
        }
    }

    let normalized: PathBuf = path.components().collect();
    let wide = to_wide_null(&normalized.to_string_lossy());
    let mut data = WIN32_FIND_DATAW::default();
    // SAFETY: `wide` is a valid NUL-terminated UTF-16 path and `data` is a writable stack struct.
    // `FindFirstFileW` inspects directory-entry metadata without following the reparse point or
    // hydrating cloud placeholders.
    let handle = unsafe { FindFirstFileW(PCWSTR(wide.as_ptr()), &mut data) }.ok()?;
    let _guard = FindHandleGuard(handle);
    if (data.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT.0) == 0 {
        return None;
    }
    Some(data.dwReserved0)
}

pub(super) fn open_startup_settings() -> Result<(), AppError> {
    let handle = std::thread::Builder::new()
        .name("caliber-startup-settings-sta".to_string())
        .spawn(open_startup_settings_on_sta)
        .map_err(|err| {
            AppError::internal(
                ErrorCode::Internal,
                "Failed to launch Windows Startup Settings helper thread.",
            )
            .with_detail(err.to_string())
        })?;

    handle.join().map_err(|_| {
        AppError::internal(
            ErrorCode::Internal,
            "Windows Startup Settings helper thread terminated unexpectedly.",
        )
    })?
}
