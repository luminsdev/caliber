//! Isolated Win32 Power Management, Execution State, and Idle Metrics adapter.
//!
//! All `unsafe` Win32 FFI calls for the `power` module reside exclusively in
//! this file behind the pure-Rust [`PowerPlatform`] trait.

#![allow(unsafe_code)]

use std::sync::Mutex;
use std::time::Instant;

use crate::core::config::SmartIdleAction;
use crate::core::error::{AppError, ErrorCode};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawPowerPlan {
    pub guid: String,
    pub name: String,
    pub is_active: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IdleMetricsSample {
    /// Seconds elapsed since the last keyboard or mouse input event.
    pub user_idle_seconds: u64,
    /// Aggregate system CPU busy percentage (`0..=100`), `None` on the very first baseline sample.
    pub cpu_percent: Option<u8>,
    /// Aggregate non-loopback network throughput in KB/s, `None` on the very first baseline sample.
    pub net_kbps: Option<u32>,
}

pub trait PowerPlatform: Send + Sync {
    /// Applies `ES_CONTINUOUS` (plus optional `ES_SYSTEM_REQUIRED` / `ES_DISPLAY_REQUIRED`)
    /// on the **calling thread**. Callers must invoke set and clear on the exact same OS thread.
    fn set_thread_execution_state(
        &self,
        keep_system: bool,
        keep_display: bool,
    ) -> Result<(), AppError>;

    /// Lists all Windows Power Plans installed on this host and marks the active plan.
    fn list_power_plans(&self) -> Result<Vec<RawPowerPlan>, AppError>;

    /// Switches the active Windows Power Plan by canonical GUID string.
    fn set_active_power_plan(&self, guid: &str) -> Result<(), AppError>;

    /// Reads current user idle time and lightweight CPU/network activity deltas.
    fn sample_idle_metrics(&self) -> Result<IdleMetricsSample, AppError>;

    /// Triggers a Smart Idle OS power action (`DisplayOff` or `Sleep`).
    fn execute_idle_action(&self, action: SmartIdleAction) -> Result<(), AppError>;
}

#[cfg(windows)]
mod win32_impl {
    use std::ffi::c_void;
    use std::mem::size_of;
    use std::ptr;

    use windows::Win32::Foundation::{
        ERROR_ACCESS_DENIED, ERROR_NO_MORE_ITEMS, ERROR_SUCCESS, FILETIME, HLOCAL, LPARAM,
        LocalFree, WPARAM,
    };
    use windows::Win32::NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2, MIB_IF_TABLE2};
    use windows::Win32::System::Power::{
        ACCESS_SCHEME, ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED, EXECUTION_STATE,
        PowerEnumerate, PowerGetActiveScheme, PowerReadFriendlyName, PowerSetActiveScheme,
        SetSuspendState, SetThreadExecutionState,
    };
    use windows::Win32::System::SystemInformation::GetTickCount;
    use windows::Win32::System::Threading::GetSystemTimes;
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    use windows::Win32::UI::WindowsAndMessaging::{
        HWND_BROADCAST, SC_MONITORPOWER, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_SYSCOMMAND,
    };
    use windows::core::GUID;

    use super::*;

    const IF_TYPE_SOFTWARE_LOOPBACK: u32 = 24;
    const IF_TYPE_TUNNEL: u32 = 131;
    const IF_OPER_STATUS_UP: i32 = 1;
    const MAX_ENUMERATED_PLANS: u32 = 256;

    #[derive(Debug, Clone, Copy)]
    struct CpuTimesSnapshot {
        idle: u64,
        kernel: u64,
        user: u64,
    }

    #[derive(Debug, Clone, Copy)]
    struct NetTimesSnapshot {
        captured_at: Instant,
        total_octets: u64,
    }

    struct LocalFreeGuard(*mut c_void);

    impl Drop for LocalFreeGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: `self.0` was allocated by `PowerGetActiveScheme` via Windows `LocalAlloc`
                // and is freed exactly once when this guard drops.
                unsafe {
                    let _ = LocalFree(Some(HLOCAL(self.0)));
                }
            }
        }
    }

    struct MibTableGuard(*mut MIB_IF_TABLE2);

    impl Drop for MibTableGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: `self.0` was allocated by `GetIfTable2` and must be released once
                // using `FreeMibTable`.
                unsafe {
                    FreeMibTable(self.0.cast());
                }
            }
        }
    }

    pub struct Win32PowerPlatform {
        prev_cpu: Mutex<Option<CpuTimesSnapshot>>,
        prev_net: Mutex<Option<NetTimesSnapshot>>,
    }

    impl Win32PowerPlatform {
        pub fn new() -> Self {
            Self {
                prev_cpu: Mutex::new(None),
                prev_net: Mutex::new(None),
            }
        }
    }

    impl Default for Win32PowerPlatform {
        fn default() -> Self {
            Self::new()
        }
    }

    impl PowerPlatform for Win32PowerPlatform {
        fn set_thread_execution_state(
            &self,
            keep_system: bool,
            keep_display: bool,
        ) -> Result<(), AppError> {
            let mut flags = ES_CONTINUOUS;
            if keep_system {
                flags |= ES_SYSTEM_REQUIRED;
            }
            if keep_display {
                flags |= ES_DISPLAY_REQUIRED;
            }

            // SAFETY: `SetThreadExecutionState` takes a bitmask value with no pointer arguments
            // and applies execution-state flags strictly to the calling OS thread.
            let prev = unsafe { SetThreadExecutionState(flags) };
            if prev == EXECUTION_STATE(0) {
                return Err(AppError::new(
                    ErrorCode::PowerApiFailed,
                    crate::core::error::ErrorCategory::Internal,
                    "Windows failed to update thread execution state",
                    true,
                ));
            }
            Ok(())
        }

        fn list_power_plans(&self) -> Result<Vec<RawPowerPlan>, AppError> {
            let active_guid = get_active_scheme_guid()?;
            let mut plans = Vec::new();

            for index in 0..MAX_ENUMERATED_PLANS {
                let mut guid = GUID::zeroed();
                let mut buffer_size = size_of::<GUID>() as u32;

                // SAFETY: `guid` is a valid writable 16-byte buffer matching `buffer_size`.
                let status = unsafe {
                    PowerEnumerate(
                        None,
                        None,
                        None,
                        ACCESS_SCHEME,
                        index,
                        Some((&mut guid as *mut GUID).cast::<u8>()),
                        &mut buffer_size,
                    )
                };

                if status == ERROR_NO_MORE_ITEMS {
                    break;
                }
                if status != ERROR_SUCCESS {
                    return Err(AppError::new(
                        ErrorCode::PowerApiFailed,
                        crate::core::error::ErrorCategory::Unavailable,
                        "Failed to enumerate Windows Power Plans",
                        true,
                    )
                    .with_detail(format!("win32_error={}", status.0)));
                }

                let guid_str = format_guid(&guid);
                let name = read_friendly_name(&guid).unwrap_or_else(|| guid_str.clone());
                plans.push(RawPowerPlan {
                    guid: guid_str,
                    name,
                    is_active: guid == active_guid,
                });
            }

            // Ensure the active plan is always present even if enumeration returned none.
            if !plans.iter().any(|p| p.is_active) {
                let active_str = format_guid(&active_guid);
                let name = read_friendly_name(&active_guid).unwrap_or_else(|| active_str.clone());
                plans.insert(
                    0,
                    RawPowerPlan {
                        guid: active_str,
                        name,
                        is_active: true,
                    },
                );
            }

            Ok(plans)
        }

        fn set_active_power_plan(&self, guid: &str) -> Result<(), AppError> {
            let parsed = parse_guid(guid)?;

            // SAFETY: `parsed` is a valid stack-allocated `GUID` passed by const pointer for
            // the duration of `PowerSetActiveScheme`.
            let status = unsafe { PowerSetActiveScheme(None, Some(&parsed)) };
            if status == ERROR_SUCCESS {
                return Ok(());
            }
            if status == ERROR_ACCESS_DENIED {
                return Err(AppError::permission(
                    "Windows denied changing the active Power Plan (check Group Policy or admin restrictions)",
                )
                .with_detail(format!("guid={guid}")));
            }

            Err(AppError::new(
                ErrorCode::PowerApiFailed,
                crate::core::error::ErrorCategory::Unavailable,
                "Failed to switch Windows Power Plan",
                true,
            )
            .with_detail(format!("guid={guid}, win32_error={}", status.0)))
        }

        fn sample_idle_metrics(&self) -> Result<IdleMetricsSample, AppError> {
            let user_idle_seconds = read_user_idle_seconds()?;
            let cpu_percent = sample_cpu_percent(&self.prev_cpu)?;
            let net_kbps = sample_net_kbps(&self.prev_net)?;

            Ok(IdleMetricsSample {
                user_idle_seconds,
                cpu_percent,
                net_kbps,
            })
        }

        fn execute_idle_action(&self, action: SmartIdleAction) -> Result<(), AppError> {
            match action {
                SmartIdleAction::DisplayOff => {
                    // SAFETY: `SendMessageTimeoutW` with `HWND_BROADCAST` and `SMTO_ABORTIFHUNG`
                    // uses scalar message parameters (`WM_SYSCOMMAND`, `SC_MONITORPOWER`, `2`)
                    // and bounds wait time to 1000ms so hung windows cannot block Caliber.
                    let sent = unsafe {
                        SendMessageTimeoutW(
                            HWND_BROADCAST,
                            WM_SYSCOMMAND,
                            WPARAM(SC_MONITORPOWER as usize),
                            LPARAM(2),
                            SMTO_ABORTIFHUNG,
                            1000,
                            None,
                        )
                    };
                    if sent.0 == 0 {
                        tracing::warn!("SendMessageTimeoutW(SC_MONITORPOWER) returned 0");
                    }
                    Ok(())
                }
                SmartIdleAction::Sleep => {
                    // SAFETY: `SetSuspendState(false, false, false)` requests standard S3/Modern
                    // Standby sleep (not hibernate, not forced, wake events enabled).
                    let ok = unsafe { SetSuspendState(false, false, false) };
                    if !ok {
                        return Err(AppError::permission(
                            "Windows refused the sleep request (check power settings or privileges)",
                        ));
                    }
                    Ok(())
                }
            }
        }
    }

    fn get_active_scheme_guid() -> Result<GUID, AppError> {
        let mut active_ptr: *mut GUID = ptr::null_mut();

        // SAFETY: `active_ptr` receives a `LocalAlloc`-allocated `GUID` pointer on success,
        // which is immediately wrapped in `LocalFreeGuard` before dereferencing.
        let status = unsafe { PowerGetActiveScheme(None, &mut active_ptr) };
        if status != ERROR_SUCCESS || active_ptr.is_null() {
            return Err(AppError::new(
                ErrorCode::PowerApiFailed,
                crate::core::error::ErrorCategory::Unavailable,
                "Failed to query the active Windows Power Plan",
                true,
            )
            .with_detail(format!("win32_error={}", status.0)));
        }

        let _guard = LocalFreeGuard(active_ptr.cast());
        // SAFETY: `status == ERROR_SUCCESS` and `active_ptr` is non-null and valid for `GUID`.
        let guid = unsafe { *active_ptr };
        Ok(guid)
    }

    fn read_friendly_name(scheme_guid: &GUID) -> Option<String> {
        let mut byte_len: u32 = 0;

        // SAFETY: Querying required buffer length with `buffer = None` writes the byte size into `byte_len`.
        let status = unsafe {
            PowerReadFriendlyName(None, Some(scheme_guid), None, None, None, &mut byte_len)
        };
        if status != ERROR_SUCCESS || byte_len < 2 {
            return None;
        }

        let mut raw = vec![0u8; byte_len as usize];
        // SAFETY: `raw` has capacity `byte_len` bytes and stays valid for the duration of the call.
        let status = unsafe {
            PowerReadFriendlyName(
                None,
                Some(scheme_guid),
                None,
                None,
                Some(raw.as_mut_ptr()),
                &mut byte_len,
            )
        };
        if status != ERROR_SUCCESS {
            return None;
        }

        let valid_len = (byte_len as usize).min(raw.len());
        let utf16: Vec<u16> = raw[..valid_len]
            .chunks_exact(2)
            .map(|chunk| u16::from_le_bytes([chunk[0], chunk[1]]))
            .take_while(|&unit| unit != 0)
            .collect();

        let text = String::from_utf16_lossy(&utf16).trim().to_string();
        if text.is_empty() { None } else { Some(text) }
    }

    fn read_user_idle_seconds() -> Result<u64, AppError> {
        let mut info = LASTINPUTINFO {
            cbSize: size_of::<LASTINPUTINFO>() as u32,
            dwTime: 0,
        };

        // SAFETY: `info` has `cbSize` initialized to `size_of::<LASTINPUTINFO>()` and is writable.
        let ok = unsafe { GetLastInputInfo(&mut info) };
        if !ok.as_bool() {
            return Err(AppError::new(
                ErrorCode::PowerApiFailed,
                crate::core::error::ErrorCategory::Unavailable,
                "Failed to read Windows user idle time",
                true,
            ));
        }

        // SAFETY: `GetTickCount` takes no parameters and returns 32-bit uptime ticks matching `dwTime`.
        let now_ticks = unsafe { GetTickCount() };
        let elapsed_ms = now_ticks.wrapping_sub(info.dwTime);
        Ok(u64::from(elapsed_ms / 1000))
    }

    fn filetime_to_u64(ft: FILETIME) -> u64 {
        (u64::from(ft.dwHighDateTime) << 32) | u64::from(ft.dwLowDateTime)
    }

    fn sample_cpu_percent(
        prev_slot: &Mutex<Option<CpuTimesSnapshot>>,
    ) -> Result<Option<u8>, AppError> {
        let mut idle = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();

        // SAFETY: All three `FILETIME` pointers point to valid stack-allocated structs.
        unsafe {
            GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)).map_err(|err| {
                AppError::new(
                    ErrorCode::PowerApiFailed,
                    crate::core::error::ErrorCategory::Unavailable,
                    "Failed to sample system CPU times",
                    true,
                )
                .with_detail(err.to_string())
            })?;
        }

        let current = CpuTimesSnapshot {
            idle: filetime_to_u64(idle),
            kernel: filetime_to_u64(kernel),
            user: filetime_to_u64(user),
        };

        let previous = {
            let mut guard = prev_slot
                .lock()
                .map_err(|_| AppError::internal(ErrorCode::Internal, "CPU sample lock poisoned"))?;
            guard.replace(current)
        };

        let Some(prev) = previous else {
            return Ok(None);
        };

        let idle_delta = current.idle.saturating_sub(prev.idle);
        let kernel_delta = current.kernel.saturating_sub(prev.kernel);
        let user_delta = current.user.saturating_sub(prev.user);
        // Note: Windows `GetSystemTimes` includes idle time inside `kernel_time`.
        let total = kernel_delta.saturating_add(user_delta);
        if total == 0 {
            return Ok(Some(0));
        }

        let busy = total.saturating_sub(idle_delta);
        let pct = ((busy.saturating_mul(100)) / total).min(100);
        Ok(Some(u8::try_from(pct).unwrap_or(100)))
    }

    fn sample_net_kbps(
        prev_slot: &Mutex<Option<NetTimesSnapshot>>,
    ) -> Result<Option<u32>, AppError> {
        let mut table_ptr: *mut MIB_IF_TABLE2 = ptr::null_mut();

        // SAFETY: `table_ptr` receives a Windows-allocated `MIB_IF_TABLE2` freed via `MibTableGuard`.
        let status = unsafe { GetIfTable2(&mut table_ptr) };
        if status != ERROR_SUCCESS || table_ptr.is_null() {
            return Err(AppError::new(
                ErrorCode::PowerApiFailed,
                crate::core::error::ErrorCategory::Unavailable,
                "Failed to sample Windows network interface counters",
                true,
            )
            .with_detail(format!("win32_error={}", status.0)));
        }

        let _guard = MibTableGuard(table_ptr);
        let total_octets = {
            // SAFETY: `table_ptr` is non-null and `NumEntries` indicates the valid count of
            // `MIB_IF_ROW2` elements in the flexible array member `Table`.
            let table = unsafe { &*table_ptr };
            let count = usize::try_from(table.NumEntries).unwrap_or(0);
            let rows = unsafe { std::slice::from_raw_parts(table.Table.as_ptr(), count) };

            let mut octets: u64 = 0;
            for row in rows {
                if row.Type == IF_TYPE_SOFTWARE_LOOPBACK
                    || row.Type == IF_TYPE_TUNNEL
                    || row.OperStatus.0 != IF_OPER_STATUS_UP
                {
                    continue;
                }
                octets = octets
                    .saturating_add(row.InOctets)
                    .saturating_add(row.OutOctets);
            }
            octets
        };

        let now = Instant::now();
        let current = NetTimesSnapshot {
            captured_at: now,
            total_octets,
        };

        let previous = {
            let mut guard = prev_slot.lock().map_err(|_| {
                AppError::internal(ErrorCode::Internal, "Network sample lock poisoned")
            })?;
            guard.replace(current)
        };

        let Some(prev) = previous else {
            return Ok(None);
        };

        let elapsed_ms = now.duration_since(prev.captured_at).as_millis();
        if elapsed_ms == 0 {
            return Ok(Some(0));
        }

        let delta_bytes = current.total_octets.saturating_sub(prev.total_octets);
        // bytes/ms ~= KB/s (exact: delta_bytes * 1000 / (elapsed_ms * 1024))
        let kbps = (u128::from(delta_bytes).saturating_mul(1000))
            / (elapsed_ms.saturating_mul(1024)).max(1);
        Ok(Some(u32::try_from(kbps).unwrap_or(u32::MAX)))
    }

    pub fn format_guid(guid: &GUID) -> String {
        format!(
            "{:08x}-{:04x}-{:04x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
            guid.data1,
            guid.data2,
            guid.data3,
            guid.data4[0],
            guid.data4[1],
            guid.data4[2],
            guid.data4[3],
            guid.data4[4],
            guid.data4[5],
            guid.data4[6],
            guid.data4[7],
        )
    }

    pub fn parse_guid(input: &str) -> Result<GUID, AppError> {
        let trimmed = input.trim().trim_start_matches('{').trim_end_matches('}');
        let parts: Vec<&str> = trimmed.split('-').collect();
        if parts.len() != 5
            || parts[0].len() != 8
            || parts[1].len() != 4
            || parts[2].len() != 4
            || parts[3].len() != 4
            || parts[4].len() != 12
        {
            return Err(AppError::user(
                ErrorCode::InvalidInput,
                format!("Invalid Windows Power Plan GUID: '{input}'"),
            ));
        }

        let invalid = || {
            AppError::user(
                ErrorCode::InvalidInput,
                format!("Invalid Windows Power Plan GUID: '{input}'"),
            )
        };

        let data1 = u32::from_str_radix(parts[0], 16).map_err(|_| invalid())?;
        let data2 = u16::from_str_radix(parts[1], 16).map_err(|_| invalid())?;
        let data3 = u16::from_str_radix(parts[2], 16).map_err(|_| invalid())?;
        let d4_hi = u16::from_str_radix(parts[3], 16).map_err(|_| invalid())?;
        let d4_lo = u64::from_str_radix(parts[4], 16).map_err(|_| invalid())?;

        let hi_bytes = d4_hi.to_be_bytes();
        let lo_bytes = d4_lo.to_be_bytes();
        let data4 = [
            hi_bytes[0],
            hi_bytes[1],
            lo_bytes[2],
            lo_bytes[3],
            lo_bytes[4],
            lo_bytes[5],
            lo_bytes[6],
            lo_bytes[7],
        ];

        Ok(GUID::from_values(data1, data2, data3, data4))
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn guid_round_trip_preserves_canonical_lowercase_form() {
            let original = "381b4222-f694-41f0-9685-ff5bb260df2e";
            let parsed = parse_guid(&format!("{{{}}}", original.to_uppercase())).unwrap();
            assert_eq!(format_guid(&parsed), original);
        }

        #[test]
        fn invalid_guid_returns_structured_invalid_input_error() {
            let err = parse_guid("not-a-guid").unwrap_err();
            assert_eq!(err.code, ErrorCode::InvalidInput);
        }
    }
}

#[cfg(not(windows))]
mod fallback_impl {
    use super::*;

    #[derive(Default)]
    pub struct FallbackPowerPlatform;

    impl FallbackPowerPlatform {
        pub fn new() -> Self {
            Self
        }
    }

    impl PowerPlatform for FallbackPowerPlatform {
        fn set_thread_execution_state(&self, _: bool, _: bool) -> Result<(), AppError> {
            Err(AppError::unavailable(
                "Windows Power Management APIs are only supported on Windows",
            ))
        }

        fn list_power_plans(&self) -> Result<Vec<RawPowerPlan>, AppError> {
            Err(AppError::unavailable(
                "Windows Power Plans are only supported on Windows",
            ))
        }

        fn set_active_power_plan(&self, _: &str) -> Result<(), AppError> {
            Err(AppError::unavailable(
                "Windows Power Plans are only supported on Windows",
            ))
        }

        fn sample_idle_metrics(&self) -> Result<IdleMetricsSample, AppError> {
            Err(AppError::unavailable(
                "Windows idle metrics are only supported on Windows",
            ))
        }

        fn execute_idle_action(&self, _: SmartIdleAction) -> Result<(), AppError> {
            Err(AppError::unavailable(
                "Windows Smart Idle actions are only supported on Windows",
            ))
        }
    }
}

#[cfg(windows)]
pub type SystemPowerPlatform = win32_impl::Win32PowerPlatform;

#[cfg(not(windows))]
pub type SystemPowerPlatform = fallback_impl::FallbackPowerPlatform;
