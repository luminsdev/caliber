//! Isolated Win32 read-only security posture probes for System Calibration.

#![allow(
    unsafe_code,
    reason = "Isolated Win32 read-only token elevation and Performance Log Users group probes"
)]

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SecurityPostureProbe {
    pub is_elevated: Option<bool>,
    pub in_perf_log_users: Option<bool>,
}

pub trait CalibrationSecurityProbe: Send + Sync {
    fn probe(&self) -> SecurityPostureProbe;
}

#[derive(Debug, Default, Clone, Copy)]
pub struct Win32CalibrationSecurityProbe;

pub(crate) fn decode_token_elevation(token_is_elevated: u32) -> bool {
    token_is_elevated != 0
}

#[cfg(windows)]
mod win32_impl {
    use std::ffi::c_void;
    use std::mem::size_of;

    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::Security::{
        CheckTokenMembership, CreateWellKnownSid, GetTokenInformation, PSID, SECURITY_MAX_SID_SIZE,
        TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation, WinBuiltinPerfLoggingUsersSid,
    };
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    use windows::core::BOOL;

    use super::{SecurityPostureProbe, decode_token_elevation};

    struct TokenHandleGuard(HANDLE);

    impl Drop for TokenHandleGuard {
        fn drop(&mut self) {
            if !self.0.is_invalid() {
                // SAFETY: `self.0` is an owned process token handle opened by `OpenProcessToken`
                // and closed exactly once when this guard drops.
                let _ = unsafe { CloseHandle(self.0) };
            }
        }
    }

    #[repr(C, align(8))]
    struct AlignedSidBuffer([u8; SECURITY_MAX_SID_SIZE as usize]);

    fn probe_token_elevation() -> Option<bool> {
        let mut token = HANDLE::default();
        // SAFETY: `GetCurrentProcess` returns the current process pseudo-handle and `token` is a
        // valid writable out-pointer. Read-only `TOKEN_QUERY` requires no elevated privileges.
        if let Err(err) = unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) }
        {
            tracing::warn!(error = %err, "OpenProcessToken(TOKEN_QUERY) failed during calibration");
            return None;
        }
        let _token_guard = TokenHandleGuard(token);

        let mut elevation = TOKEN_ELEVATION::default();
        let mut return_len: u32 = 0;
        let expected_len = size_of::<TOKEN_ELEVATION>() as u32;

        // SAFETY: `token` is a live handle with `TOKEN_QUERY`; `elevation` has size `expected_len`
        // matching `TokenElevation` (`TOKEN_ELEVATION`); `return_len` is a valid out-pointer.
        if let Err(err) = unsafe {
            GetTokenInformation(
                token,
                TokenElevation,
                Some((&mut elevation as *mut TOKEN_ELEVATION).cast::<c_void>()),
                expected_len,
                &mut return_len,
            )
        } {
            tracing::warn!(
                error = %err,
                "GetTokenInformation(TokenElevation) failed during calibration"
            );
            return None;
        }

        if return_len != expected_len {
            tracing::warn!(
                return_len,
                expected_len,
                "Unexpected TOKEN_ELEVATION length returned by GetTokenInformation"
            );
            return None;
        }

        Some(decode_token_elevation(elevation.TokenIsElevated))
    }

    fn probe_perf_log_users_membership() -> Option<bool> {
        let mut sid_buf = AlignedSidBuffer([0_u8; SECURITY_MAX_SID_SIZE as usize]);
        let mut sid_size = sid_buf.0.len() as u32;
        let sid_ptr = PSID(sid_buf.0.as_mut_ptr().cast::<c_void>());

        // SAFETY: `sid_buf` is 8-byte aligned with capacity `SECURITY_MAX_SID_SIZE`, and `sid_size`
        // holds its exact byte length for `CreateWellKnownSid`.
        if let Err(err) = unsafe {
            CreateWellKnownSid(
                WinBuiltinPerfLoggingUsersSid,
                None,
                Some(sid_ptr),
                &mut sid_size,
            )
        } {
            tracing::warn!(
                error = %err,
                "CreateWellKnownSid(WinBuiltinPerfLoggingUsersSid) failed during calibration"
            );
            return None;
        }

        let mut is_member = BOOL(0);
        // SAFETY: `sid_ptr` points to a valid initialized well-known SID in `sid_buf` for the
        // duration of this call; passing `None` checks the caller's effective token read-only.
        if let Err(err) = unsafe { CheckTokenMembership(None, sid_ptr, &mut is_member) } {
            tracing::warn!(
                error = %err,
                "CheckTokenMembership(Performance Log Users) failed during calibration"
            );
            return None;
        }

        Some(is_member.as_bool())
    }

    pub(super) fn probe() -> SecurityPostureProbe {
        SecurityPostureProbe {
            is_elevated: probe_token_elevation(),
            in_perf_log_users: probe_perf_log_users_membership(),
        }
    }
}

impl CalibrationSecurityProbe for Win32CalibrationSecurityProbe {
    fn probe(&self) -> SecurityPostureProbe {
        #[cfg(windows)]
        {
            win32_impl::probe()
        }
        #[cfg(not(windows))]
        {
            SecurityPostureProbe::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_token_elevation_maps_nonzero_to_elevated() {
        assert!(!decode_token_elevation(0));
        assert!(decode_token_elevation(1));
        assert!(decode_token_elevation(42));
    }

    #[cfg(windows)]
    #[test]
    fn win32_security_probe_returns_concrete_booleans_without_panicking() {
        let posture = Win32CalibrationSecurityProbe.probe();
        assert!(
            posture.is_elevated.is_some(),
            "TokenElevation query should succeed on Windows"
        );
        assert!(
            posture.in_perf_log_users.is_some(),
            "Performance Log Users membership check should succeed on Windows"
        );
    }
}
