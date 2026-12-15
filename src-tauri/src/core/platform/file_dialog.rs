//! Isolated Win32 `IFileOpenDialog` / `IFileSaveDialog` COM STA adapters for picking
//! files, folders, or report save destinations.

#![allow(
    unsafe_code,
    reason = "Isolated Win32 IFileOpenDialog and IFileSaveDialog COM STA adapters"
)]

use crate::core::error::{AppError, ErrorCode};

const HRESULT_ERROR_CANCELLED: i32 = 0x8007_04C7_u32 as i32;

pub fn default_report_filename(incident_id: Option<u32>, ext: &str) -> String {
    let cleaned_ext: String = ext
        .trim()
        .trim_start_matches('.')
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect();
    let final_ext = if cleaned_ext.is_empty() {
        "md"
    } else {
        cleaned_ext.as_str()
    };
    match incident_id {
        Some(id) => format!("caliber-incident-{id}.{final_ext}"),
        None => format!("caliber-incidents-session.{final_ext}"),
    }
}

pub(crate) fn sanitize_dialog_title(raw: &str) -> &str {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.contains('\0') {
        "Select folder"
    } else {
        trimmed
    }
}

pub(crate) fn map_dialog_show_hresult(hr: i32) -> Result<Option<()>, AppError> {
    if hr == HRESULT_ERROR_CANCELLED {
        Ok(None)
    } else if hr >= 0 {
        Ok(Some(()))
    } else {
        Err(
            AppError::internal(ErrorCode::Internal, "Failed to open Windows file picker.")
                .with_detail(format!("hresult=0x{:08X}", hr as u32)),
        )
    }
}

#[cfg(windows)]
mod win32_impl {
    use std::ffi::c_void;
    use std::path::Path;

    use windows::Win32::Foundation::{HWND, RPC_E_CHANGED_MODE};
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
        CoTaskMemFree, CoUninitialize,
    };
    use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
    use windows::Win32::UI::Shell::{
        FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_OVERWRITEPROMPT, FOS_PATHMUSTEXIST,
        FOS_PICKFOLDERS, FileOpenDialog, FileSaveDialog, IFileOpenDialog, IFileSaveDialog,
        SIGDN_FILESYSPATH,
    };
    use windows::core::{PCWSTR, PWSTR};

    use crate::core::platform::{strip_verbatim_prefix, to_wide_null};

    use super::*;

    struct ComGuard(bool);

    impl ComGuard {
        fn init_apartment() -> Result<Self, AppError> {
            // SAFETY: Standard per-thread COM STA initialization with null reserved pointer.
            let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
            if hr.is_ok() {
                Ok(Self(true))
            } else if hr == RPC_E_CHANGED_MODE {
                Ok(Self(false))
            } else {
                Err(AppError::internal(
                    ErrorCode::Internal,
                    "Failed to initialize Windows file picker services.",
                )
                .with_detail(hr.message()))
            }
        }
    }

    impl Drop for ComGuard {
        fn drop(&mut self) {
            if self.0 {
                // SAFETY: Matches the successful `CoInitializeEx` call on this STA thread.
                unsafe {
                    CoUninitialize();
                }
            }
        }
    }

    struct CoTaskMemGuard(PWSTR);

    impl Drop for CoTaskMemGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: `self.0` was allocated by `IShellItem::GetDisplayName` using COM's task
                // allocator and is freed exactly once on drop.
                unsafe {
                    CoTaskMemFree(Some(self.0.0.cast::<c_void>()));
                }
            }
        }
    }

    fn pick_in_sta_thread(
        pick_folder: bool,
        title: &str,
        parent_hwnd: Option<isize>,
    ) -> Result<Option<String>, AppError> {
        let _com = ComGuard::init_apartment()?;

        // SAFETY: COM STA is initialized on this dedicated thread; instantiates standard Windows
        // `FileOpenDialog` in-process COM server.
        let dialog: IFileOpenDialog =
            unsafe { CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER) }.map_err(
                |err| {
                    AppError::internal(ErrorCode::Internal, "Failed to create Windows file picker.")
                        .with_detail(err.to_string())
                },
            )?;

        // SAFETY: `dialog` is a valid `IFileOpenDialog` interface on this STA thread.
        let current_options = unsafe { dialog.GetOptions() }.map_err(|err| {
            AppError::internal(
                ErrorCode::Internal,
                "Failed to read Windows file picker options.",
            )
            .with_detail(err.to_string())
        })?;

        let extra_flags = if pick_folder {
            FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST | FOS_PICKFOLDERS
        } else {
            FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST | FOS_FILEMUSTEXIST
        };

        // SAFETY: `dialog` is a valid `IFileOpenDialog` interface and flags are valid `FILEOPENDIALOGOPTIONS`.
        unsafe { dialog.SetOptions(current_options | extra_flags) }.map_err(|err| {
            AppError::internal(
                ErrorCode::Internal,
                "Failed to configure Windows file picker.",
            )
            .with_detail(err.to_string())
        })?;

        let title_wide = to_wide_null(sanitize_dialog_title(title));
        // SAFETY: `title_wide` is a valid NUL-terminated UTF-16 string for the duration of `SetTitle`.
        unsafe { dialog.SetTitle(PCWSTR(title_wide.as_ptr())) }.map_err(|err| {
            AppError::internal(
                ErrorCode::Internal,
                "Failed to set Windows file picker title.",
            )
            .with_detail(err.to_string())
        })?;

        let owner = parent_hwnd
            .filter(|&raw| raw != 0)
            .map(|raw| HWND(raw as *mut c_void));

        // SAFETY: `dialog` is valid on this STA thread and `owner` is either `None` or the main window HWND.
        if let Err(err) = unsafe { dialog.Show(owner) } {
            if map_dialog_show_hresult(err.code().0)?.is_none() {
                return Ok(None);
            }
            return Err(AppError::internal(
                ErrorCode::Internal,
                "Failed to open Windows file picker.",
            )
            .with_detail(err.to_string()));
        }

        // SAFETY: `Show` succeeded, so `GetResult` returns the chosen `IShellItem`.
        let item = unsafe { dialog.GetResult() }.map_err(|err| {
            AppError::internal(
                ErrorCode::Internal,
                "Failed to read selected item from Windows file picker.",
            )
            .with_detail(err.to_string())
        })?;

        // SAFETY: `item` is a valid `IShellItem`; returned `PWSTR` is immediately wrapped in `CoTaskMemGuard`.
        let raw_ptr = unsafe { item.GetDisplayName(SIGDN_FILESYSPATH) }.map_err(|err| {
            AppError::internal(
                ErrorCode::Internal,
                "Failed to resolve filesystem path from Windows file picker.",
            )
            .with_detail(err.to_string())
        })?;
        let display_guard = CoTaskMemGuard(raw_ptr);

        // SAFETY: `display_guard.0` is a non-null NUL-terminated UTF-16 string allocated by Windows Shell.
        let raw_string = unsafe { display_guard.0.to_string() }.map_err(|err| {
            AppError::internal(
                ErrorCode::Internal,
                "Selected file path contained invalid Unicode.",
            )
            .with_detail(err.to_string())
        })?;

        let cleaned = strip_verbatim_prefix(Path::new(&raw_string));
        Ok((!cleaned.is_empty()).then_some(cleaned))
    }

    fn spawn_pick_dialog(
        pick_folder: bool,
        title: String,
        parent_hwnd: Option<isize>,
    ) -> Result<Option<String>, AppError> {
        let handle = std::thread::Builder::new()
            .name("caliber-file-dialog-sta".to_string())
            .spawn(move || pick_in_sta_thread(pick_folder, &title, parent_hwnd))
            .map_err(|err| {
                AppError::internal(ErrorCode::Internal, "Failed to launch Windows file picker.")
                    .with_detail(err.to_string())
            })?;

        handle.join().map_err(|_| {
            AppError::internal(
                ErrorCode::Internal,
                "Windows file picker helper thread terminated unexpectedly.",
            )
        })?
    }

    pub fn pick_path_dialog(
        pick_folder: bool,
        parent_hwnd: Option<isize>,
    ) -> Result<Option<String>, AppError> {
        let title = if pick_folder {
            "Select folder to inspect locks"
        } else {
            "Select file to inspect locks"
        };
        spawn_pick_dialog(pick_folder, title.to_string(), parent_hwnd)
    }

    pub fn pick_folder_dialog(
        title: &str,
        parent_hwnd: Option<isize>,
    ) -> Result<Option<String>, AppError> {
        spawn_pick_dialog(true, sanitize_dialog_title(title).to_string(), parent_hwnd)
    }

    fn save_in_sta_thread(
        default_file_name: &str,
        filter_label: &str,
        filter_pattern: &str,
        default_ext: &str,
        parent_hwnd: Option<isize>,
    ) -> Result<Option<String>, AppError> {
        let _com = ComGuard::init_apartment()?;

        // SAFETY: COM STA is initialized on this dedicated thread; instantiates standard Windows
        // `FileSaveDialog` in-process COM server.
        let dialog: IFileSaveDialog =
            unsafe { CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER) }.map_err(
                |err| {
                    AppError::internal(ErrorCode::Internal, "Failed to create Windows save dialog.")
                        .with_detail(err.to_string())
                },
            )?;

        // SAFETY: `dialog` is a valid `IFileSaveDialog` interface on this STA thread.
        let current_options = unsafe { dialog.GetOptions() }.map_err(|err| {
            AppError::internal(
                ErrorCode::Internal,
                "Failed to read Windows save dialog options.",
            )
            .with_detail(err.to_string())
        })?;

        let extra_flags = FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST | FOS_OVERWRITEPROMPT;
        // SAFETY: `dialog` is a valid `IFileSaveDialog` interface and flags are valid `FILEOPENDIALOGOPTIONS`.
        unsafe { dialog.SetOptions(current_options | extra_flags) }.map_err(|err| {
            AppError::internal(
                ErrorCode::Internal,
                "Failed to configure Windows save dialog.",
            )
            .with_detail(err.to_string())
        })?;

        let title_wide = to_wide_null("Save Flight Recorder report");
        // SAFETY: `title_wide` is a valid NUL-terminated UTF-16 string for the duration of `SetTitle`.
        unsafe { dialog.SetTitle(PCWSTR(title_wide.as_ptr())) }.map_err(|err| {
            AppError::internal(
                ErrorCode::Internal,
                "Failed to set Windows save dialog title.",
            )
            .with_detail(err.to_string())
        })?;

        let filter_label_wide = to_wide_null(filter_label);
        let filter_pattern_wide = to_wide_null(filter_pattern);
        let filter_spec = [COMDLG_FILTERSPEC {
            pszName: PCWSTR(filter_label_wide.as_ptr()),
            pszSpec: PCWSTR(filter_pattern_wide.as_ptr()),
        }];
        // SAFETY: `filter_spec` points to NUL-terminated UTF-16 strings kept alive across `SetFileTypes`.
        unsafe { dialog.SetFileTypes(&filter_spec) }.map_err(|err| {
            AppError::internal(
                ErrorCode::Internal,
                "Failed to configure Windows save dialog file filters.",
            )
            .with_detail(err.to_string())
        })?;

        let ext_wide = to_wide_null(default_ext);
        // SAFETY: `ext_wide` is a valid NUL-terminated UTF-16 string for `SetDefaultExtension`.
        unsafe { dialog.SetDefaultExtension(PCWSTR(ext_wide.as_ptr())) }.map_err(|err| {
            AppError::internal(
                ErrorCode::Internal,
                "Failed to set Windows save dialog default extension.",
            )
            .with_detail(err.to_string())
        })?;

        let name_wide = to_wide_null(default_file_name);
        // SAFETY: `name_wide` is a valid NUL-terminated UTF-16 string for `SetFileName`.
        unsafe { dialog.SetFileName(PCWSTR(name_wide.as_ptr())) }.map_err(|err| {
            AppError::internal(
                ErrorCode::Internal,
                "Failed to set Windows save dialog default file name.",
            )
            .with_detail(err.to_string())
        })?;

        let owner = parent_hwnd
            .filter(|&raw| raw != 0)
            .map(|raw| HWND(raw as *mut c_void));

        // SAFETY: `dialog` is valid on this STA thread and `owner` is either `None` or the main window HWND.
        if let Err(err) = unsafe { dialog.Show(owner) } {
            if map_dialog_show_hresult(err.code().0)?.is_none() {
                return Ok(None);
            }
            return Err(AppError::internal(
                ErrorCode::Internal,
                "Failed to open Windows save dialog.",
            )
            .with_detail(err.to_string()));
        }

        // SAFETY: `Show` succeeded, so `GetResult` returns the chosen `IShellItem`.
        let item = unsafe { dialog.GetResult() }.map_err(|err| {
            AppError::internal(
                ErrorCode::Internal,
                "Failed to read destination from Windows save dialog.",
            )
            .with_detail(err.to_string())
        })?;

        // SAFETY: `item` is a valid `IShellItem`; returned `PWSTR` is immediately wrapped in `CoTaskMemGuard`.
        let raw_ptr = unsafe { item.GetDisplayName(SIGDN_FILESYSPATH) }.map_err(|err| {
            AppError::internal(
                ErrorCode::Internal,
                "Failed to resolve filesystem path from Windows save dialog.",
            )
            .with_detail(err.to_string())
        })?;
        let display_guard = CoTaskMemGuard(raw_ptr);

        // SAFETY: `display_guard.0` is a non-null NUL-terminated UTF-16 string allocated by Windows Shell.
        let raw_string = unsafe { display_guard.0.to_string() }.map_err(|err| {
            AppError::internal(
                ErrorCode::Internal,
                "Selected destination path contained invalid Unicode.",
            )
            .with_detail(err.to_string())
        })?;

        let cleaned = strip_verbatim_prefix(Path::new(&raw_string));
        Ok((!cleaned.is_empty()).then_some(cleaned))
    }

    pub fn pick_save_path_dialog(
        default_file_name: &str,
        filter_label: &str,
        filter_pattern: &str,
        default_ext: &str,
        parent_hwnd: Option<isize>,
    ) -> Result<Option<String>, AppError> {
        let owned_name = default_file_name.to_string();
        let owned_label = filter_label.to_string();
        let owned_pattern = filter_pattern.to_string();
        let owned_ext = default_ext.to_string();

        let handle = std::thread::Builder::new()
            .name("caliber-save-dialog-sta".to_string())
            .spawn(move || {
                save_in_sta_thread(
                    &owned_name,
                    &owned_label,
                    &owned_pattern,
                    &owned_ext,
                    parent_hwnd,
                )
            })
            .map_err(|err| {
                AppError::internal(ErrorCode::Internal, "Failed to launch Windows save dialog.")
                    .with_detail(err.to_string())
            })?;

        handle.join().map_err(|_| {
            AppError::internal(
                ErrorCode::Internal,
                "Windows save dialog helper thread terminated unexpectedly.",
            )
        })?
    }
}

#[cfg(windows)]
pub use win32_impl::{pick_folder_dialog, pick_path_dialog, pick_save_path_dialog};

#[cfg(not(windows))]
pub fn pick_path_dialog(
    _pick_folder: bool,
    _parent_hwnd: Option<isize>,
) -> Result<Option<String>, AppError> {
    Err(AppError::unavailable("File picker requires Windows"))
}

#[cfg(not(windows))]
pub fn pick_folder_dialog(
    _title: &str,
    _parent_hwnd: Option<isize>,
) -> Result<Option<String>, AppError> {
    Err(AppError::unavailable("Folder picker requires Windows"))
}

#[cfg(not(windows))]
pub fn pick_save_path_dialog(
    _default_file_name: &str,
    _filter_label: &str,
    _filter_pattern: &str,
    _default_ext: &str,
    _parent_hwnd: Option<isize>,
) -> Result<Option<String>, AppError> {
    Err(AppError::unavailable("Save dialog requires Windows"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancelled_hresult_maps_to_ok_none_and_other_errors_map_to_internal() {
        let cancelled = 0x8007_04C7_u32 as i32;
        assert_eq!(map_dialog_show_hresult(cancelled), Ok(None));

        let failed = 0x8000_4005_u32 as i32;
        let err = map_dialog_show_hresult(failed).expect_err("expected Err for E_FAIL");
        assert_eq!(err.code, ErrorCode::Internal);
    }

    #[test]
    fn default_report_filename_sanitizes_and_matches_format() {
        assert_eq!(
            default_report_filename(Some(4), "md"),
            "caliber-incident-4.md"
        );
        assert_eq!(
            default_report_filename(Some(12), ".JSON"),
            "caliber-incident-12.json"
        );
        assert_eq!(
            default_report_filename(None, "md"),
            "caliber-incidents-session.md"
        );
        assert_eq!(
            default_report_filename(None, "json"),
            "caliber-incidents-session.json"
        );
        assert_eq!(
            default_report_filename(None, "../bad!"),
            "caliber-incidents-session.bad"
        );
        assert_eq!(
            default_report_filename(None, "..."),
            "caliber-incidents-session.md"
        );
    }

    #[test]
    fn sanitize_dialog_title_falls_back_on_blank_or_nul() {
        assert_eq!(
            sanitize_dialog_title("Select project root folder"),
            "Select project root folder"
        );
        assert_eq!(sanitize_dialog_title("   "), "Select folder");
        assert_eq!(sanitize_dialog_title("bad\0title"), "Select folder");
    }
}
