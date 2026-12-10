//! Isolated Win32 Restart Manager (`Rstrtmgr.dll`) FFI adapter for zero-driver
//! file lock inspection under Standard User privileges.

#![allow(
    unsafe_code,
    reason = "Isolated Win32 Restart Manager FFI adapter for file lock inspection"
)]

use crate::core::error::{AppError, ErrorCode};
use crate::modules::processes::types::LockAppType;

const WIN32_ERROR_MAX_SESSIONS_REACHED: u32 = 353;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawLockHolder {
    pub pid: u32,
    pub app_name: String,
    pub service_short_name: Option<String>,
    pub app_type: LockAppType,
    pub restartable: bool,
    pub process_start_time: Option<u64>,
}

pub(crate) fn decode_utf16_nul_slice(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end]).trim().to_string()
}

pub(crate) fn map_rm_app_type_raw(raw: i32) -> LockAppType {
    match raw {
        1 => LockAppType::MainWindow,
        2 => LockAppType::OtherWindow,
        3 => LockAppType::Service,
        4 => LockAppType::Explorer,
        5 => LockAppType::Console,
        1000 => LockAppType::Critical,
        _ => LockAppType::Unknown,
    }
}

pub(crate) fn map_rm_start_session_error(code: u32) -> AppError {
    if code == WIN32_ERROR_MAX_SESSIONS_REACHED {
        AppError::unavailable(
            "Windows Restart Manager reached its session limit. Wait a moment and retry.",
        )
        .with_detail(format!("win32_error={code}"))
    } else {
        AppError::internal(
            ErrorCode::Internal,
            "Failed to start Windows Restart Manager session for file lock inspection.",
        )
        .with_detail(format!("win32_error={code}"))
    }
}

pub(crate) fn filetime_parts_to_u64(high: u32, low: u32) -> Option<u64> {
    let raw = (u64::from(high) << 32) | u64::from(low);
    (raw != 0).then_some(raw)
}

#[cfg(windows)]
mod win32_impl {
    use windows::Win32::Foundation::{ERROR_MORE_DATA, ERROR_SUCCESS};
    use windows::Win32::System::RestartManager::{
        CCH_RM_SESSION_KEY, RM_PROCESS_INFO, RmEndSession, RmGetList, RmRegisterResources,
        RmStartSession,
    };
    use windows::core::{PCWSTR, PWSTR};

    use crate::core::platform::to_wide_null;

    use super::*;

    const MAX_RM_GET_LIST_RETRIES: usize = 4;
    const MAX_RM_PROCESS_RESULTS: usize = 256;

    struct RmSessionGuard {
        handle: u32,
    }

    impl Drop for RmSessionGuard {
        fn drop(&mut self) {
            // SAFETY: `self.handle` was created by a successful `RmStartSession` call
            // and is ended exactly once on drop to prevent leaking toward Windows' 64-session cap.
            unsafe {
                let _ = RmEndSession(self.handle);
            }
        }
    }

    fn decode_rm_process_infos(infos: &[RM_PROCESS_INFO]) -> Vec<RawLockHolder> {
        infos
            .iter()
            .map(|info| {
                let app_name = decode_utf16_nul_slice(&info.strAppName);
                let raw_service = decode_utf16_nul_slice(&info.strServiceShortName);
                let service_short_name = (!raw_service.is_empty()).then_some(raw_service);
                let start_time = filetime_parts_to_u64(
                    info.Process.ProcessStartTime.dwHighDateTime,
                    info.Process.ProcessStartTime.dwLowDateTime,
                );
                RawLockHolder {
                    pid: info.Process.dwProcessId,
                    app_name,
                    service_short_name,
                    app_type: map_rm_app_type_raw(info.ApplicationType.0),
                    restartable: info.bRestartable.as_bool(),
                    process_start_time: start_time,
                }
            })
            .collect()
    }

    pub fn query_file_locks(file_paths: &[String]) -> Result<Vec<RawLockHolder>, AppError> {
        if file_paths.is_empty() {
            return Ok(Vec::new());
        }

        let mut session_handle: u32 = 0;
        let mut session_key = [0_u16; CCH_RM_SESSION_KEY as usize + 1];
        // SAFETY: `session_handle` and `session_key` (sized to `CCH_RM_SESSION_KEY + 1` UTF-16 code
        // units) are valid writable stack buffers for `RmStartSession`.
        let start_status =
            unsafe { RmStartSession(&mut session_handle, None, PWSTR(session_key.as_mut_ptr())) };
        if start_status != ERROR_SUCCESS {
            return Err(map_rm_start_session_error(start_status.0));
        }
        let guard = RmSessionGuard {
            handle: session_handle,
        };

        let wide_paths: Vec<Vec<u16>> = file_paths.iter().map(|p| to_wide_null(p)).collect();
        let ptrs: Vec<PCWSTR> = wide_paths.iter().map(|w| PCWSTR(w.as_ptr())).collect();
        // SAFETY: `guard.handle` is an active Restart Manager session and `ptrs` references
        // NUL-terminated UTF-16 strings that live for the duration of this call.
        let reg_status = unsafe { RmRegisterResources(guard.handle, Some(&ptrs), None, None) };
        if reg_status != ERROR_SUCCESS {
            return Err(AppError::internal(
                ErrorCode::Internal,
                "Failed to register paths with Windows Restart Manager.",
            )
            .with_detail(format!("win32_error={}", reg_status.0)));
        }

        let mut buffer: Vec<RM_PROCESS_INFO> = Vec::new();
        for _ in 0..MAX_RM_GET_LIST_RETRIES {
            let mut needed: u32 = 0;
            let mut count: u32 = u32::try_from(buffer.len()).unwrap_or(u32::MAX);
            let mut reboot_reasons: u32 = 0;
            let buf_ptr = if buffer.is_empty() {
                None
            } else {
                Some(buffer.as_mut_ptr())
            };

            // SAFETY: `guard.handle` is valid; when `buf_ptr` is `Some`, `count` equals
            // `buffer.len()`, so `RmGetList` writes at most `buffer.len()` `RM_PROCESS_INFO` items.
            let list_status = unsafe {
                RmGetList(
                    guard.handle,
                    &mut needed,
                    &mut count,
                    buf_ptr,
                    &mut reboot_reasons,
                )
            };

            if list_status == ERROR_SUCCESS {
                let valid_len = (count as usize).min(buffer.len());
                return Ok(decode_rm_process_infos(&buffer[..valid_len]));
            }

            if list_status == ERROR_MORE_DATA {
                if needed == 0 {
                    return Ok(Vec::new());
                }
                if buffer.len() >= MAX_RM_PROCESS_RESULTS && count > 0 {
                    let valid_len = (count as usize).min(buffer.len());
                    return Ok(decode_rm_process_infos(&buffer[..valid_len]));
                }
                let next_len = (needed as usize).min(MAX_RM_PROCESS_RESULTS);
                buffer.resize(next_len, RM_PROCESS_INFO::default());
                continue;
            }

            return Err(AppError::internal(
                ErrorCode::Internal,
                "Failed to query locking processes from Windows Restart Manager.",
            )
            .with_detail(format!("win32_error={}", list_status.0)));
        }

        Err(AppError::unavailable(
            "Locking process list changed rapidly while inspecting; please retry.",
        ))
    }
}

#[cfg(windows)]
pub use win32_impl::query_file_locks;

#[cfg(not(windows))]
pub fn query_file_locks(file_paths: &[String]) -> Result<Vec<RawLockHolder>, AppError> {
    if file_paths.is_empty() {
        return Ok(Vec::new());
    }
    Err(AppError::unavailable(
        "File lock inspection requires Windows",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_paths_returns_empty_without_opening_session() {
        assert_eq!(query_file_locks(&[]), Ok(Vec::new()));
    }

    #[test]
    fn decode_utf16_nul_slice_stops_at_first_nul_and_trims() {
        let buf = [
            b' ' as u16,
            b'V' as u16,
            b'S' as u16,
            b' ' as u16,
            0,
            b'X' as u16,
        ];
        assert_eq!(decode_utf16_nul_slice(&buf), "VS");
        assert_eq!(decode_utf16_nul_slice(&[0, b'A' as u16]), "");
    }

    #[test]
    fn maps_rm_app_types_and_max_sessions_error_code() {
        assert_eq!(map_rm_app_type_raw(0), LockAppType::Unknown);
        assert_eq!(map_rm_app_type_raw(1), LockAppType::MainWindow);
        assert_eq!(map_rm_app_type_raw(2), LockAppType::OtherWindow);
        assert_eq!(map_rm_app_type_raw(3), LockAppType::Service);
        assert_eq!(map_rm_app_type_raw(4), LockAppType::Explorer);
        assert_eq!(map_rm_app_type_raw(5), LockAppType::Console);
        assert_eq!(map_rm_app_type_raw(1000), LockAppType::Critical);
        assert_eq!(map_rm_app_type_raw(999), LockAppType::Unknown);

        let err = map_rm_start_session_error(353);
        assert_eq!(err.code, ErrorCode::Unavailable);
    }

    #[test]
    fn filetime_to_u64_ignores_zero_timestamp() {
        assert_eq!(filetime_parts_to_u64(0, 0), None);
        assert_eq!(filetime_parts_to_u64(1, 2), Some((1_u64 << 32) | 2));
    }
}
