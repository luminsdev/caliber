//! Isolated Win32 WinHTTP HTTPS GET/streaming download, NSIS handoff, and `ShellExecuteW` adapters.

#![allow(
    unsafe_code,
    reason = "Isolated Win32 WinHTTP HTTPS GET/streaming download and ShellExecuteW release URL adapters"
)]

use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::core::error::{AppError, ErrorCode};

const MAX_REDIRECT_HOPS: usize = 5;
const MAX_LOCATION_HEADER_BYTES: usize = 8 * 1024;
const DOWNLOAD_CHUNK_BYTES: usize = 64 * 1024;

/// Raw HTTP response returned by a one-shot HTTPS GET request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpGetResponse {
    pub status_code: u16,
    pub body: Vec<u8>,
}

/// Outcome of a cancellable HTTPS download stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DownloadTransportOutcome {
    Completed { bytes_written: u32 },
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ParsedHttpsUrl {
    pub host: String,
    pub port: u16,
    pub path_and_query: String,
}

/// Parses and validates an HTTPS URL, rejecting non-HTTPS schemes, userinfo, fragments,
/// control characters, localhost/local domains, and raw IP literals (SSRF defense).
pub(crate) fn parse_https_url(raw: &str) -> Result<ParsedHttpsUrl, AppError> {
    if raw.bytes().any(|b| b <= 0x20 || b == 0x7f) {
        return Err(AppError::unavailable(
            "Update download received a malformed HTTPS URL.",
        ));
    }
    let Some(rest) = raw.strip_prefix("https://") else {
        return Err(AppError::unavailable(
            "Update download rejected a non-HTTPS URL.",
        ));
    };

    if rest.is_empty() || rest.contains('#') {
        return Err(AppError::unavailable(
            "Update download received a malformed HTTPS URL.",
        ));
    }

    let authority_end = rest.find(['/', '?']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    let tail = &rest[authority_end..];

    if authority.is_empty()
        || authority.contains('@')
        || authority.contains('[')
        || authority.contains(']')
    {
        return Err(AppError::unavailable(
            "Update download rejected an unsafe redirect host.",
        ));
    }

    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p)) => {
            let parsed_port = p.parse::<u16>().ok().filter(|&v| v != 0).ok_or_else(|| {
                AppError::unavailable("Update download received an invalid HTTPS port.")
            })?;
            (h, parsed_port)
        }
        None => (authority, 443),
    };

    let host_lower = host.to_ascii_lowercase();
    let host_trimmed = host_lower.trim_end_matches('.');
    let last_label = host_trimmed.rsplit('.').next().unwrap_or("");
    if host_trimmed.is_empty()
        || !host_trimmed.contains('.')
        || !last_label
            .bytes()
            .next()
            .is_some_and(|b| b.is_ascii_alphabetic())
        || host_trimmed == "localhost"
        || host_trimmed.ends_with(".localhost")
        || host_trimmed.ends_with(".local")
        || host_trimmed.parse::<std::net::IpAddr>().is_ok()
        || !host_trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.')
    {
        return Err(AppError::unavailable(
            "Update download rejected an untrusted redirect host.",
        ));
    }

    let path_and_query = if tail.is_empty() {
        "/".to_string()
    } else if tail.starts_with('?') {
        format!("/{tail}")
    } else {
        tail.to_string()
    };

    Ok(ParsedHttpsUrl {
        host: host_lower,
        port,
        path_and_query,
    })
}

fn resolve_redirect_url(
    current: &ParsedHttpsUrl,
    location: &str,
) -> Result<ParsedHttpsUrl, AppError> {
    let trimmed = location.trim_matches([' ', '\t']);
    if trimmed.starts_with("https://") {
        return parse_https_url(trimmed);
    }
    if trimmed.starts_with('/') && !trimmed.starts_with("//") {
        let joined = if current.port == 443 {
            format!("https://{}{trimmed}", current.host)
        } else {
            format!("https://{}:{}{trimmed}", current.host, current.port)
        };
        return parse_https_url(&joined);
    }
    Err(AppError::unavailable(
        "Update download rejected an insecure redirect target.",
    ))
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

/// Streams a validated HTTPS resource into `writer` with manual HTTPS-only redirect validation,
/// strict byte cap, cancellation checks, and chunk progress callbacks.
#[cfg(windows)]
pub fn https_download_to_writer<W, F>(
    initial_url: &str,
    user_agent: &str,
    max_bytes: u32,
    cancel_flag: &AtomicBool,
    writer: &mut W,
    mut on_progress: F,
) -> Result<DownloadTransportOutcome, AppError>
where
    W: Write,
    F: FnMut(u32, Option<u32>),
{
    use std::ffi::c_void;

    use windows::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, GetLastError};
    use windows::Win32::Networking::WinHttp::{
        WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
        WINHTTP_FLAG_SECURE, WINHTTP_OPTION_REDIRECT_POLICY, WINHTTP_OPTION_REDIRECT_POLICY_NEVER,
        WINHTTP_QUERY_CONTENT_LENGTH, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_LOCATION,
        WINHTTP_QUERY_STATUS_CODE, WinHttpCloseHandle, WinHttpConnect, WinHttpOpen,
        WinHttpOpenRequest, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse,
        WinHttpSendRequest, WinHttpSetOption, WinHttpSetTimeouts,
    };
    use windows::core::{PCWSTR, w};

    use crate::core::platform::to_wide_null;

    struct WinHttpHandleGuard(*mut c_void);

    impl Drop for WinHttpHandleGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: `self.0` is a live WinHTTP handle closed exactly once on drop.
                let _ = unsafe { WinHttpCloseHandle(self.0) };
            }
        }
    }

    fn download_error(stage: &str, detail: String) -> AppError {
        AppError::unavailable(
            "Unable to download the Caliber update. Check your internet connection or use the Releases page.",
        )
        .with_detail(format!("{stage}: {detail}"))
    }

    fn win32_err_detail() -> String {
        // SAFETY: `GetLastError` reads the calling thread's Win32 error code with no side effects.
        let code = unsafe { GetLastError().0 };
        format!("win32_error={code}")
    }

    fn query_string_header(
        request: *mut c_void,
        query_flag: u32,
        max_header_bytes: usize,
    ) -> Result<Option<String>, AppError> {
        let mut required_bytes: u32 = 0;
        let mut header_index: u32 = 0;
        // SAFETY: First call probes the required byte length with a null buffer.
        let probe = unsafe {
            WinHttpQueryHeaders(
                request,
                query_flag,
                PCWSTR::null(),
                None,
                &mut required_bytes,
                &mut header_index,
            )
        };
        if probe.is_ok() {
            return Ok(Some(String::new()));
        }
        // SAFETY: Reads the Win32 error set by the preceding `WinHttpQueryHeaders` probe.
        let err_code = unsafe { GetLastError() };
        if err_code != ERROR_INSUFFICIENT_BUFFER {
            return Ok(None);
        }
        let byte_len = usize::try_from(required_bytes).unwrap_or(0);
        if byte_len == 0 || byte_len > max_header_bytes {
            return Err(AppError::unavailable(
                "Update server returned an unexpectedly large HTTP header.",
            ));
        }

        let wide_len = byte_len.div_ceil(2) + 1;
        let mut buf = vec![0_u16; wide_len];
        let mut buf_bytes = u32::try_from(buf.len().saturating_mul(2)).unwrap_or(u32::MAX);
        header_index = 0;
        // SAFETY: `buf` is a valid writable UTF-16 buffer of `buf_bytes` bytes.
        unsafe {
            WinHttpQueryHeaders(
                request,
                query_flag,
                PCWSTR::null(),
                Some(buf.as_mut_ptr().cast::<c_void>()),
                &mut buf_bytes,
                &mut header_index,
            )
        }
        .map_err(|err| download_error("WinHttpQueryHeaders(string)", err.to_string()))?;

        let written_units = usize::try_from(buf_bytes).unwrap_or(0) / 2;
        let slice = &buf[..written_units.min(buf.len())];
        let trimmed_len = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
        Ok(Some(String::from_utf16_lossy(&slice[..trimmed_len])))
    }

    if max_bytes == 0 {
        return Err(AppError::user(
            ErrorCode::InvalidInput,
            "Download size limit must be greater than zero.",
        ));
    }

    let mut current = parse_https_url(initial_url)?;
    let agent_wide = to_wide_null(user_agent);

    // SAFETY: `agent_wide` is NUL-terminated UTF-16; proxy strings are null for auto/default proxy.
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
        return Err(download_error("WinHttpOpen", win32_err_detail()));
    }
    let session = WinHttpHandleGuard(raw_session);

    // SAFETY: `session.0` is live; timeouts are in milliseconds.
    unsafe { WinHttpSetTimeouts(session.0, 10_000, 10_000, 10_000, 30_000) }
        .map_err(|err| download_error("WinHttpSetTimeouts", err.to_string()))?;

    let redirect_policy = WINHTTP_OPTION_REDIRECT_POLICY_NEVER.to_ne_bytes();
    // SAFETY: `session.0` is live and `redirect_policy` is a 4-byte `u32` buffer.
    unsafe {
        WinHttpSetOption(
            Some(session.0.cast_const()),
            WINHTTP_OPTION_REDIRECT_POLICY,
            Some(&redirect_policy),
        )
    }
    .map_err(|err| download_error("WinHttpSetOption(redirect)", err.to_string()))?;

    for hop in 0..=MAX_REDIRECT_HOPS {
        if cancel_flag.load(Ordering::Acquire) {
            return Ok(DownloadTransportOutcome::Cancelled);
        }

        let host_wide = to_wide_null(&current.host);
        // SAFETY: `session.0` is live and `host_wide` is NUL-terminated UTF-16.
        let raw_connect =
            unsafe { WinHttpConnect(session.0, PCWSTR(host_wide.as_ptr()), current.port, 0) };
        if raw_connect.is_null() {
            return Err(download_error("WinHttpConnect", win32_err_detail()));
        }
        let connect = WinHttpHandleGuard(raw_connect);

        let path_wide = to_wide_null(&current.path_and_query);
        // SAFETY: `connect.0` is live and `path_wide` is NUL-terminated UTF-16.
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
            return Err(download_error("WinHttpOpenRequest", win32_err_detail()));
        }
        let request = WinHttpHandleGuard(raw_request);

        // SAFETY: `request.0` is live with no request body.
        unsafe { WinHttpSendRequest(request.0, None, None, 0, 0, 0) }
            .map_err(|err| download_error("WinHttpSendRequest", err.to_string()))?;

        // SAFETY: `request.0` is live and `WinHttpSendRequest` succeeded.
        unsafe { WinHttpReceiveResponse(request.0, std::ptr::null_mut()) }
            .map_err(|err| download_error("WinHttpReceiveResponse", err.to_string()))?;

        if cancel_flag.load(Ordering::Acquire) {
            return Ok(DownloadTransportOutcome::Cancelled);
        }

        let mut status_code_raw: u32 = 0;
        let mut status_len = u32::try_from(std::mem::size_of::<u32>()).unwrap_or(4);
        let mut header_index: u32 = 0;
        // SAFETY: `status_code_raw` is a writable `u32` buffer matching `WINHTTP_QUERY_FLAG_NUMBER`.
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
        .map_err(|err| download_error("WinHttpQueryHeaders(status)", err.to_string()))?;

        let status_code = u16::try_from(status_code_raw).unwrap_or(0);
        if matches!(status_code, 301 | 302 | 303 | 307 | 308) {
            if hop == MAX_REDIRECT_HOPS {
                return Err(AppError::unavailable(
                    "Update download exceeded the maximum redirect limit.",
                ));
            }
            let location =
                query_string_header(request.0, WINHTTP_QUERY_LOCATION, MAX_LOCATION_HEADER_BYTES)?
                    .ok_or_else(|| {
                        AppError::unavailable(
                            "Update redirect response did not include a Location header.",
                        )
                    })?;
            current = resolve_redirect_url(&current, &location)?;
            continue;
        }

        match status_code {
            200 => {}
            404 => {
                return Err(AppError::unavailable(
                    "The release asset was not found on GitHub.",
                ));
            }
            403 | 429 => {
                return Err(AppError::unavailable(
                    "GitHub rate limit reached while downloading the update. Try again later or use the Releases page.",
                )
                .with_detail(format!("http_status={status_code}")));
            }
            other => {
                return Err(AppError::unavailable(format!(
                    "Update download failed with HTTP {other}."
                )));
            }
        }

        let content_length = query_string_header(request.0, WINHTTP_QUERY_CONTENT_LENGTH, 128)?
            .and_then(|raw| raw.trim().parse::<u64>().ok());
        let expected_total = if let Some(len) = content_length {
            if len > u64::from(max_bytes) {
                return Err(AppError::unavailable(
                    "Update artifact exceeded the safety size limit.",
                )
                .with_detail(format!("content_length={len}, max_bytes={max_bytes}")));
            }
            u32::try_from(len).ok()
        } else {
            None
        };

        let mut downloaded_bytes: u32 = 0;
        let mut chunk = vec![0_u8; DOWNLOAD_CHUNK_BYTES];
        on_progress(0, expected_total);

        loop {
            if cancel_flag.load(Ordering::Acquire) {
                return Ok(DownloadTransportOutcome::Cancelled);
            }

            let mut bytes_read: u32 = 0;
            let chunk_len = u32::try_from(chunk.len()).unwrap_or(65_536);
            // SAFETY: `chunk` holds `chunk_len` writable bytes and `bytes_read` is a writable `u32`.
            unsafe {
                WinHttpReadData(
                    request.0,
                    chunk.as_mut_ptr().cast::<c_void>(),
                    chunk_len,
                    &mut bytes_read,
                )
            }
            .map_err(|err| download_error("WinHttpReadData", err.to_string()))?;

            if bytes_read == 0 {
                break;
            }

            if cancel_flag.load(Ordering::Acquire) {
                return Ok(DownloadTransportOutcome::Cancelled);
            }

            let next_total = downloaded_bytes.checked_add(bytes_read).ok_or_else(|| {
                AppError::unavailable("Update artifact exceeded the safety size limit.")
            })?;
            if next_total > max_bytes {
                return Err(AppError::unavailable(
                    "Update artifact exceeded the safety size limit.",
                )
                .with_detail(format!("max_bytes={max_bytes}")));
            }

            let read_len = usize::try_from(bytes_read).unwrap_or(0);
            writer.write_all(&chunk[..read_len]).map_err(|err| {
                AppError::internal(
                    ErrorCode::Internal,
                    "Failed to write downloaded update artifact to temporary storage.",
                )
                .with_detail(err.to_string())
            })?;

            downloaded_bytes = next_total;
            on_progress(downloaded_bytes, expected_total);
        }

        if let Some(expected) = expected_total
            && downloaded_bytes != expected
        {
            return Err(AppError::unavailable(
                "Update download ended unexpectedly before completion.",
            )
            .with_detail(format!(
                "downloaded_bytes={downloaded_bytes}, expected={expected}"
            )));
        }

        return Ok(DownloadTransportOutcome::Completed {
            bytes_written: downloaded_bytes,
        });
    }

    Err(AppError::unavailable(
        "Update download exceeded the maximum redirect limit.",
    ))
}

#[cfg(not(windows))]
pub fn https_download_to_writer<W, F>(
    _initial_url: &str,
    _user_agent: &str,
    _max_bytes: u32,
    _cancel_flag: &AtomicBool,
    _writer: &mut W,
    _on_progress: F,
) -> Result<DownloadTransportOutcome, AppError>
where
    W: Write,
    F: FnMut(u32, Option<u32>),
{
    Err(AppError::unavailable(
        "In-app updates are only supported on Windows.",
    ))
}

/// Fetches a small UTF-8 text asset (such as a `.sig` file) over WinHTTP.
pub fn https_get_text(
    initial_url: &str,
    user_agent: &str,
    max_bytes: u32,
    cancel_flag: &AtomicBool,
) -> Result<Option<String>, AppError> {
    let mut buf = Vec::new();
    match https_download_to_writer(
        initial_url,
        user_agent,
        max_bytes,
        cancel_flag,
        &mut buf,
        |_, _| {},
    )? {
        DownloadTransportOutcome::Cancelled => Ok(None),
        DownloadTransportOutcome::Completed { .. } => {
            let text = String::from_utf8(buf).map_err(|err| {
                AppError::unavailable("Release signature payload is not valid UTF-8.")
                    .with_detail(err.to_string())
            })?;
            Ok(Some(text))
        }
    }
}

/// Spawns a cryptographically verified per-user NSIS installer in passive update+relaunch mode.
#[cfg(windows)]
pub fn launch_verified_nsis_installer(installer_path: &Path) -> Result<(), AppError> {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};

    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;

    let mut cmd = Command::new(installer_path);
    cmd.args(["/P", "/UPDATE", "/R"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NEW_PROCESS_GROUP);
    if let Some(parent) = installer_path.parent() {
        cmd.current_dir(parent);
    }
    cmd.spawn()
        .map_err(|err| {
            AppError::unavailable(
                "Unable to launch the verified Caliber installer. You can open the GitHub Release page to install manually.",
            )
            .with_detail(format!("spawn_installer: {err}"))
        })?;

    Ok(())
}

#[cfg(not(windows))]
pub fn launch_verified_nsis_installer(_installer_path: &Path) -> Result<(), AppError> {
    Err(AppError::unavailable(
        "Launching NSIS installers is only supported on Windows.",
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_https_url_allows_public_https_and_rejects_unsafe_targets() {
        let parsed = parse_https_url(
            "https://release-assets.githubusercontent.com/github-production-release-asset/123?sig=abc",
        )
        .unwrap();
        assert_eq!(parsed.host, "release-assets.githubusercontent.com");
        assert_eq!(parsed.port, 443);
        assert_eq!(
            parsed.path_and_query,
            "/github-production-release-asset/123?sig=abc"
        );

        let custom_port = parse_https_url("https://github.com:8443/luminsdev/caliber").unwrap();
        assert_eq!(custom_port.host, "github.com");
        assert_eq!(custom_port.port, 8443);
        assert_eq!(custom_port.path_and_query, "/luminsdev/caliber");

        for rejected in [
            "http://github.com/luminsdev/caliber",
            "https://localhost/file.exe",
            "https://foo.localhost/file.exe",
            "https://printer.local/file.exe",
            "https://127.0.0.1/file.exe",
            "https://127.1/file.exe",
            "https://0177.0.0.1/file.exe",
            "https://0x7f.0.0.1/file.exe",
            "https://2130706433/file.exe",
            "https://10.0.0.1/file.exe",
            "https://169.254.169.254/latest/meta-data",
            "https://[::1]/file.exe",
            "https://user:pass@github.com/file.exe",
            "https://github.com/file.exe#frag",
            "https://github.com/file.exe\r\n",
            "https://github.com:0/file.exe",
            "https://intranet/file.exe",
        ] {
            assert!(
                parse_https_url(rejected).is_err(),
                "expected rejected URL: {rejected:?}"
            );
        }
    }

    #[test]
    fn resolve_redirect_url_blocks_downgrades_and_protocol_relative_hops() {
        let base =
            parse_https_url("https://github.com/luminsdev/caliber/releases/download/v1.2.0/a.exe")
                .unwrap();

        let relative = resolve_redirect_url(&base, "/assets/a.exe?token=1").unwrap();
        assert_eq!(relative.host, "github.com");
        assert_eq!(relative.path_and_query, "/assets/a.exe?token=1");

        let cdn = resolve_redirect_url(
            &base,
            "https://objects.githubusercontent.com/github-production-release-asset/a.exe",
        )
        .unwrap();
        assert_eq!(cdn.host, "objects.githubusercontent.com");

        for rejected in [
            "http://objects.githubusercontent.com/a.exe",
            "//evil.example/a.exe",
            "https://127.0.0.1/a.exe",
            "file:///C:/Windows/System32/cmd.exe",
        ] {
            assert!(
                resolve_redirect_url(&base, rejected).is_err(),
                "expected rejected redirect: {rejected:?}"
            );
        }
    }
}
