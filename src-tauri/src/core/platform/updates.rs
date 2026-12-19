//! Isolated Win32 WinHTTP HTTPS GET and `ShellExecuteW` release URL adapters.

#![allow(
    unsafe_code,
    reason = "Isolated Win32 WinHTTP HTTPS GET and ShellExecuteW release URL adapters"
)]

use crate::core::error::{AppError, ErrorCode};

/// Raw HTTP response returned by a one-shot HTTPS GET request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpGetResponse {
    pub status_code: u16,
    pub body: Vec<u8>,
}

/// Performs a one-shot HTTPS GET request over WinHTTP with automatic proxy resolution,
/// bounded timeouts, HTTPS-to-HTTP redirect blocking, and a strict response body cap.
#[cfg(windows)]
pub fn https_get_json(
    host: &str,
    path: &str,
    user_agent: &str,
    max_bytes: usize,
) -> Result<HttpGetResponse, AppError> {
    use std::ffi::c_void;

    use windows::Win32::Foundation::GetLastError;
    use windows::Win32::Networking::WinHttp::{
        INTERNET_DEFAULT_HTTPS_PORT, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
        WINHTTP_ACCESS_TYPE_DEFAULT_PROXY, WINHTTP_ADDREQ_FLAG_ADD, WINHTTP_ADDREQ_FLAG_REPLACE,
        WINHTTP_DECOMPRESSION_FLAG_DEFLATE, WINHTTP_DECOMPRESSION_FLAG_GZIP, WINHTTP_FLAG_SECURE,
        WINHTTP_OPTION_DECOMPRESSION, WINHTTP_OPTION_REDIRECT_POLICY,
        WINHTTP_OPTION_REDIRECT_POLICY_DISALLOW_HTTPS_TO_HTTP, WINHTTP_QUERY_FLAG_NUMBER,
        WINHTTP_QUERY_STATUS_CODE, WinHttpAddRequestHeaders, WinHttpCloseHandle, WinHttpConnect,
        WinHttpOpen, WinHttpOpenRequest, WinHttpQueryDataAvailable, WinHttpQueryHeaders,
        WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetOption,
        WinHttpSetTimeouts,
    };
    use windows::core::{PCWSTR, w};

    use crate::core::platform::to_wide_null;

    struct WinHttpHandleGuard(*mut c_void);

    impl Drop for WinHttpHandleGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: `self.0` is a live WinHTTP handle returned by `WinHttpOpen`,
                // `WinHttpConnect`, or `WinHttpOpenRequest`, closed exactly once on drop.
                let _ = unsafe { WinHttpCloseHandle(self.0) };
            }
        }
    }

    fn network_error(stage: &str, detail: String) -> AppError {
        AppError::unavailable(
            "Unable to reach GitHub Releases. Check your internet connection or proxy settings.",
        )
        .with_detail(format!("{stage}: {detail}"))
    }

    fn win32_err_detail() -> String {
        // SAFETY: `GetLastError` reads the calling thread's Win32 error code with no side effects.
        let code = unsafe { GetLastError().0 };
        format!("win32_error={code}")
    }

    if max_bytes == 0 {
        return Err(AppError::user(
            ErrorCode::InvalidInput,
            "Response size limit must be greater than zero.",
        ));
    }

    let agent_wide = to_wide_null(user_agent);
    // SAFETY: `agent_wide` is a valid NUL-terminated UTF-16 string; proxy name and bypass are
    // null as required for automatic/default proxy resolution.
    let raw_session = unsafe {
        let auto = WinHttpOpen(
            PCWSTR(agent_wide.as_ptr()),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        );
        if auto.is_null() {
            WinHttpOpen(
                PCWSTR(agent_wide.as_ptr()),
                WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
                PCWSTR::null(),
                PCWSTR::null(),
                0,
            )
        } else {
            auto
        }
    };
    if raw_session.is_null() {
        return Err(network_error("WinHttpOpen", win32_err_detail()));
    }
    let session = WinHttpHandleGuard(raw_session);

    // SAFETY: `session.0` is a valid live WinHTTP session handle; timeouts are in milliseconds.
    unsafe { WinHttpSetTimeouts(session.0, 5_000, 5_000, 5_000, 8_000) }
        .map_err(|err| network_error("WinHttpSetTimeouts", err.to_string()))?;

    let redirect_policy = WINHTTP_OPTION_REDIRECT_POLICY_DISALLOW_HTTPS_TO_HTTP.to_ne_bytes();
    // SAFETY: `session.0` is a valid session handle and `redirect_policy` is a 4-byte `u32` buffer
    // matching `WINHTTP_OPTION_REDIRECT_POLICY`.
    unsafe {
        WinHttpSetOption(
            Some(session.0.cast_const()),
            WINHTTP_OPTION_REDIRECT_POLICY,
            Some(&redirect_policy),
        )
    }
    .map_err(|err| network_error("WinHttpSetOption(redirect)", err.to_string()))?;

    let decompression =
        (WINHTTP_DECOMPRESSION_FLAG_GZIP | WINHTTP_DECOMPRESSION_FLAG_DEFLATE).to_ne_bytes();
    // Best-effort decompression support (older configurations may reject this option).
    // SAFETY: `session.0` is a valid session handle and `decompression` is a 4-byte `u32` buffer.
    let _ = unsafe {
        WinHttpSetOption(
            Some(session.0.cast_const()),
            WINHTTP_OPTION_DECOMPRESSION,
            Some(&decompression),
        )
    };

    let host_wide = to_wide_null(host);
    // SAFETY: `session.0` is live and `host_wide` is a valid NUL-terminated UTF-16 host name.
    let raw_connect = unsafe {
        WinHttpConnect(
            session.0,
            PCWSTR(host_wide.as_ptr()),
            INTERNET_DEFAULT_HTTPS_PORT,
            0,
        )
    };
    if raw_connect.is_null() {
        return Err(network_error("WinHttpConnect", win32_err_detail()));
    }
    let connect = WinHttpHandleGuard(raw_connect);

    let path_wide = to_wide_null(path);
    // SAFETY: `connect.0` is live, `w!("GET")` is static UTF-16, `path_wide` is NUL-terminated
    // UTF-16, and optional version/referrer/accept-types parameters are null.
    let raw_request = unsafe {
        WinHttpOpenRequest(
            connect.0,
            w!("GET"),
            PCWSTR(path_wide.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        )
    };
    if raw_request.is_null() {
        return Err(network_error("WinHttpOpenRequest", win32_err_detail()));
    }
    let request = WinHttpHandleGuard(raw_request);

    // Note: `windows` 0.62 `WinHttpAddRequestHeaders` passes `lpszheaders.len()` directly as
    // `dwheaderslength`, so omit the trailing NUL character.
    let headers_utf16: Vec<u16> =
        "Accept: application/vnd.github+json\r\nX-GitHub-Api-Version: 2022-11-28\r\n"
            .encode_utf16()
            .collect();
    // SAFETY: `request.0` is live and `headers_utf16` is a valid UTF-16 slice whose exact element
    // length is passed to WinHTTP.
    unsafe {
        WinHttpAddRequestHeaders(
            request.0,
            &headers_utf16,
            WINHTTP_ADDREQ_FLAG_ADD | WINHTTP_ADDREQ_FLAG_REPLACE,
        )
    }
    .map_err(|err| network_error("WinHttpAddRequestHeaders", err.to_string()))?;

    // SAFETY: `request.0` is live with headers already attached and no request body.
    unsafe { WinHttpSendRequest(request.0, None, None, 0, 0, 0) }
        .map_err(|err| network_error("WinHttpSendRequest", err.to_string()))?;

    // SAFETY: `request.0` is live and `WinHttpSendRequest` succeeded; reserved param is null.
    unsafe { WinHttpReceiveResponse(request.0, std::ptr::null_mut()) }
        .map_err(|err| network_error("WinHttpReceiveResponse", err.to_string()))?;

    let mut status_code_raw: u32 = 0;
    let mut status_len = u32::try_from(std::mem::size_of::<u32>()).unwrap_or(4);
    let mut header_index: u32 = 0;
    // SAFETY: `status_code_raw` is a valid writable `u32` buffer whose byte size is stored in
    // `status_len`; `WINHTTP_QUERY_FLAG_NUMBER` instructs WinHTTP to write a 32-bit integer.
    unsafe {
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&mut status_code_raw as *mut u32).cast::<c_void>()),
            &mut status_len,
            &mut header_index,
        )
    }
    .map_err(|err| network_error("WinHttpQueryHeaders", err.to_string()))?;

    let status_code = u16::try_from(status_code_raw).unwrap_or(0);
    let mut body = Vec::new();
    let mut chunk = [0_u8; 8192];

    loop {
        let mut available: u32 = 0;
        // SAFETY: `request.0` is live after `WinHttpReceiveResponse` and `available` is a valid
        // writable stack `u32`.
        unsafe { WinHttpQueryDataAvailable(request.0, &mut available) }
            .map_err(|err| network_error("WinHttpQueryDataAvailable", err.to_string()))?;

        if available == 0 {
            break;
        }

        let to_read = usize::try_from(available)
            .unwrap_or(chunk.len())
            .min(chunk.len());
        if body.len().saturating_add(to_read) > max_bytes {
            return Err(AppError::unavailable(
                "GitHub Releases response exceeded the safety size limit.",
            )
            .with_detail(format!("max_bytes={max_bytes}")));
        }

        let mut bytes_read: u32 = 0;
        let to_read_u32 = u32::try_from(to_read).unwrap_or(0);
        // SAFETY: `chunk` holds at least `to_read_u32` writable bytes and `bytes_read` is a valid
        // writable stack `u32`.
        unsafe {
            WinHttpReadData(
                request.0,
                chunk.as_mut_ptr().cast::<c_void>(),
                to_read_u32,
                &mut bytes_read,
            )
        }
        .map_err(|err| network_error("WinHttpReadData", err.to_string()))?;

        let read_len = usize::try_from(bytes_read).unwrap_or(0);
        if read_len == 0 {
            break;
        }
        if body.len().saturating_add(read_len) > max_bytes {
            return Err(AppError::unavailable(
                "GitHub Releases response exceeded the safety size limit.",
            )
            .with_detail(format!("max_bytes={max_bytes}")));
        }
        body.extend_from_slice(&chunk[..read_len]);
    }

    Ok(HttpGetResponse { status_code, body })
}

#[cfg(not(windows))]
pub fn https_get_json(
    _host: &str,
    _path: &str,
    _user_agent: &str,
    _max_bytes: usize,
) -> Result<HttpGetResponse, AppError> {
    Err(AppError::unavailable(
        "Manual update checks are only supported on Windows.",
    ))
}

/// Opens a pre-validated HTTPS release URL in the user's default browser via `ShellExecuteW`.
#[cfg(windows)]
pub fn open_external_https_url(validated_url: &str) -> Result<(), AppError> {
    let url = validated_url.to_string();
    let handle = std::thread::Builder::new()
        .name("caliber-release-url-sta".to_string())
        .spawn(move || open_url_on_sta(&url))
        .map_err(|err| {
            AppError::internal(
                ErrorCode::Internal,
                "Failed to launch release link helper thread.",
            )
            .with_detail(err.to_string())
        })?;

    handle.join().map_err(|_| {
        AppError::internal(
            ErrorCode::Internal,
            "Release link helper thread terminated unexpectedly.",
        )
    })?
}

#[cfg(windows)]
fn open_url_on_sta(url: &str) -> Result<(), AppError> {
    use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
    use windows::Win32::System::Com::{
        COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
    };
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::{PCWSTR, w};

    use crate::core::platform::to_wide_null;

    struct ComGuard(bool);

    impl ComGuard {
        fn init_sta() -> Result<Self, AppError> {
            // SAFETY: Standard per-thread COM STA initialization with null reserved pointer.
            let hr =
                unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
            if hr.is_ok() {
                Ok(Self(true))
            } else if hr == RPC_E_CHANGED_MODE {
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

    let _com = ComGuard::init_sta()?;
    let wide_url = to_wide_null(url);
    // SAFETY: `w!("open")` is a static NUL-terminated UTF-16 verb and `wide_url` is a pre-validated
    // NUL-terminated HTTPS release URL executed on a COM STA thread.
    let ret = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(wide_url.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    if (ret.0 as isize) <= 32 {
        return Err(
            AppError::internal(ErrorCode::Internal, "Failed to open the release page.")
                .with_detail(format!("shell_execute_code={}", ret.0 as isize)),
        );
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn open_external_https_url(_validated_url: &str) -> Result<(), AppError> {
    Err(AppError::unavailable(
        "Opening external release links is only supported on Windows.",
    ))
}
