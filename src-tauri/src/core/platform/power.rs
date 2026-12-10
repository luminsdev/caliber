//! Isolated Win32 Power Management, Execution State, and Idle Metrics adapter.
//!
//! All `unsafe` Win32 FFI calls for the `power` module reside exclusively in
//! this file behind the pure-Rust [`PowerPlatform`] trait.

#![allow(
    unsafe_code,
    reason = "Isolated Win32 power management and network counter FFI adapter"
)]

#[cfg(any(windows, test))]
use std::collections::HashMap;
#[cfg(any(windows, test))]
use std::sync::Mutex;
#[cfg(any(windows, test))]
use std::time::Instant;

use crate::core::config::SmartIdleAction;
use crate::core::error::{AppError, ErrorCode};

#[cfg(any(windows, test))]
const IF_TYPE_SOFTWARE_LOOPBACK: u32 = 24;
#[cfg(any(windows, test))]
const IF_TYPE_TUNNEL: u32 = 131;
#[cfg(any(windows, test))]
const IF_OPER_STATUS_UP: i32 = 1;
/// MSVC LSB-first bitfield mask for `MIB_IF_ROW2.InterfaceAndOperStatusFlags.HardwareInterface`.
#[cfg(any(windows, test))]
const IF_FLAG_HARDWARE_INTERFACE: u8 = 0x01;
/// MSVC LSB-first bitfield mask for `MIB_IF_ROW2.InterfaceAndOperStatusFlags.FilterInterface`.
#[cfg(any(windows, test))]
const IF_FLAG_FILTER_INTERFACE: u8 = 0x02;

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

/// Platform-independent parsed representation of a Windows Power Plan GUID.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParsedGuid {
    pub data1: u32,
    pub data2: u16,
    pub data3: u16,
    pub data4: [u8; 8],
}

impl ParsedGuid {
    pub fn to_canonical_string(&self) -> String {
        format!(
            "{:08x}-{:04x}-{:04x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
            self.data1,
            self.data2,
            self.data3,
            self.data4[0],
            self.data4[1],
            self.data4[2],
            self.data4[3],
            self.data4[4],
            self.data4[5],
            self.data4[6],
            self.data4[7],
        )
    }
}

/// Parses a Windows Power Plan GUID (`xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx` or `{...}`).
///
/// Rejects unbalanced or repeated braces and any non-ASCII-hexadecimal characters (such as `+`).
pub fn parse_guid(input: &str) -> Result<ParsedGuid, AppError> {
    let invalid = || {
        AppError::user(
            ErrorCode::InvalidInput,
            format!("Invalid Windows Power Plan GUID: '{input}'"),
        )
    };

    let trimmed = input.trim();
    let core = if trimmed.starts_with('{') || trimmed.ends_with('}') {
        trimmed
            .strip_prefix('{')
            .and_then(|inner| inner.strip_suffix('}'))
            .ok_or_else(invalid)?
    } else {
        trimmed
    };

    let parts: Vec<&str> = core.split('-').collect();
    if parts.len() != 5
        || parts[0].len() != 8
        || parts[1].len() != 4
        || parts[2].len() != 4
        || parts[3].len() != 4
        || parts[4].len() != 12
        || !parts
            .iter()
            .all(|part| part.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        return Err(invalid());
    }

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

    Ok(ParsedGuid {
        data1,
        data2,
        data3,
        data4,
    })
}

/// Validates and normalizes a Windows Power Plan GUID into canonical lowercase dashed form.
pub fn normalize_guid(input: &str) -> Result<String, AppError> {
    Ok(parse_guid(input)?.to_canonical_string())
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

    /// Reads current user idle time and lightweight CPU/network activity deltas using the live
    /// Smart Idle watcher baseline.
    fn sample_idle_metrics(&self) -> Result<IdleMetricsSample, AppError>;

    /// Reads current user idle time and CPU/network activity deltas using an isolated dry-run
    /// baseline so manual previews never perturb the live Smart Idle watcher.
    fn sample_idle_metrics_dry_run(&self) -> Result<IdleMetricsSample, AppError> {
        self.sample_idle_metrics()
    }

    /// Resets any cached CPU/network sampling baselines (e.g., when the `power` module stops).
    fn reset_baselines(&self) {}

    /// Triggers a Smart Idle OS power action (`DisplayOff` or `Sleep`).
    fn execute_idle_action(&self, action: SmartIdleAction) -> Result<(), AppError>;
}

#[cfg(any(windows, test))]
#[derive(Debug, Clone, Copy)]
struct CpuTimesSnapshot {
    idle: u64,
    kernel: u64,
    user: u64,
}

#[cfg(any(windows, test))]
#[derive(Debug, Clone)]
struct NetTimesSnapshot {
    captured_at: Instant,
    octets_by_luid: HashMap<u64, u64>,
}

#[cfg(any(windows, test))]
#[derive(Debug, Clone, Copy)]
struct InterfaceCounterSample {
    luid: u64,
    if_type: u32,
    oper_status: i32,
    flags: u8,
    octets: u64,
}

/// Computes elapsed idle seconds from 32-bit Windows tick counts, clamping negative multi-core
/// tick skew (`(elapsed_ms as i32) < 0`) to `0`.
#[cfg(any(windows, test))]
fn elapsed_idle_seconds_from_ticks(now_ticks: u32, last_input_ticks: u32) -> u64 {
    let elapsed_ms = now_ticks.wrapping_sub(last_input_ticks);
    if (elapsed_ms as i32) < 0 {
        return 0;
    }
    u64::from(elapsed_ms / 1000)
}

/// Selects non-loopback, non-tunnel, operationally UP interfaces while excluding NDIS filter
/// interfaces (`FilterInterface == 1`). Prefers `HardwareInterface == 1` NICs and falls back to
/// non-filter UP interfaces when zero hardware interfaces are UP (e.g., virtual machines).
#[cfg(any(windows, test))]
fn select_interface_octets(
    rows: impl IntoIterator<Item = InterfaceCounterSample>,
) -> HashMap<u64, u64> {
    let mut hardware_octets = HashMap::new();
    let mut fallback_octets = HashMap::new();

    for row in rows {
        if row.if_type == IF_TYPE_SOFTWARE_LOOPBACK
            || row.if_type == IF_TYPE_TUNNEL
            || row.oper_status != IF_OPER_STATUS_UP
        {
            continue;
        }
        if (row.flags & IF_FLAG_FILTER_INTERFACE) != 0 {
            continue;
        }

        if (row.flags & IF_FLAG_HARDWARE_INTERFACE) != 0 {
            hardware_octets.insert(row.luid, row.octets);
        } else {
            fallback_octets.insert(row.luid, row.octets);
        }
    }

    if !hardware_octets.is_empty() {
        hardware_octets
    } else {
        fallback_octets
    }
}

/// Sums per-interface byte deltas across NICs present in both `prev` and `current`.
///
/// Disconnected NICs are ignored (so their removal does not subtract from active NIC traffic),
/// and newly connected NICs establish their baseline without causing a lifetime-counter spike.
#[cfg(any(windows, test))]
fn compute_per_luid_delta(prev: &HashMap<u64, u64>, current: &HashMap<u64, u64>) -> u64 {
    let mut total_delta: u64 = 0;
    for (&luid, &curr_octets) in current {
        if let Some(&prev_octets) = prev.get(&luid) {
            total_delta = total_delta.saturating_add(curr_octets.saturating_sub(prev_octets));
        }
    }
    total_delta
}

#[cfg(any(windows, test))]
fn update_cpu_baseline_and_compute(
    prev_slot: &Mutex<Option<CpuTimesSnapshot>>,
    current: CpuTimesSnapshot,
) -> Option<u8> {
    let mut guard = prev_slot
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let Some(prev) = *guard else {
        *guard = Some(current);
        return None;
    };

    let idle_delta = current.idle.saturating_sub(prev.idle);
    let kernel_delta = current.kernel.saturating_sub(prev.kernel);
    let user_delta = current.user.saturating_sub(prev.user);
    // Note: Windows `GetSystemTimes` includes idle time inside `kernel_time`.
    let total = kernel_delta.saturating_add(user_delta);
    if total == 0 {
        // Do not overwrite `prev_slot` when no clock ticks have elapsed.
        return None;
    }

    *guard = Some(current);
    drop(guard);

    let busy = total.saturating_sub(idle_delta);
    let pct = ((busy.saturating_mul(100)) / total).min(100);
    Some(u8::try_from(pct).unwrap_or(100))
}

#[cfg(any(windows, test))]
fn update_net_baseline_and_compute(
    prev_slot: &Mutex<Option<NetTimesSnapshot>>,
    current: NetTimesSnapshot,
) -> Option<u32> {
    let mut guard = prev_slot
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let Some(prev) = guard.as_ref() else {
        *guard = Some(current);
        return None;
    };

    let elapsed_ms = current
        .captured_at
        .saturating_duration_since(prev.captured_at)
        .as_millis();
    if elapsed_ms == 0 {
        // Do not overwrite `prev_slot` when zero milliseconds have elapsed.
        return None;
    }

    let delta_bytes = compute_per_luid_delta(&prev.octets_by_luid, &current.octets_by_luid);
    *guard = Some(current);
    drop(guard);

    // Exact KiB/s: delta_bytes * 1000 / (elapsed_ms * 1024)
    let kbps =
        (u128::from(delta_bytes).saturating_mul(1000)) / (elapsed_ms.saturating_mul(1024)).max(1);
    Some(u32::try_from(kbps).unwrap_or(u32::MAX))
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
        HWND_BROADCAST, SC_MONITORPOWER, SendNotifyMessageW, WM_SYSCOMMAND,
    };
    use windows::core::GUID;

    use super::*;

    const MAX_ENUMERATED_PLANS: u32 = 256;

    struct IdleBaselineSlot {
        prev_cpu: Mutex<Option<CpuTimesSnapshot>>,
        prev_net: Mutex<Option<NetTimesSnapshot>>,
    }

    impl IdleBaselineSlot {
        fn new() -> Self {
            Self {
                prev_cpu: Mutex::new(None),
                prev_net: Mutex::new(None),
            }
        }

        fn reset(&self) {
            *self
                .prev_cpu
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
            *self
                .prev_net
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
        }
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
        watcher_baseline: IdleBaselineSlot,
        dry_run_baseline: IdleBaselineSlot,
    }

    impl Win32PowerPlatform {
        pub fn new() -> Self {
            Self {
                watcher_baseline: IdleBaselineSlot::new(),
                dry_run_baseline: IdleBaselineSlot::new(),
            }
        }

        fn sample_with_baseline(
            &self,
            baseline: &IdleBaselineSlot,
        ) -> Result<IdleMetricsSample, AppError> {
            let user_idle_seconds = read_user_idle_seconds()?;
            let cpu_percent = sample_cpu_percent(&baseline.prev_cpu)?;
            let net_kbps = sample_net_kbps(&baseline.prev_net)?;

            Ok(IdleMetricsSample {
                user_idle_seconds,
                cpu_percent,
                net_kbps,
            })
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
            let win_guid =
                GUID::from_values(parsed.data1, parsed.data2, parsed.data3, parsed.data4);

            // SAFETY: `win_guid` is a valid stack-allocated `GUID` passed by const pointer for
            // the duration of `PowerSetActiveScheme`.
            let status = unsafe { PowerSetActiveScheme(None, Some(&win_guid)) };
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
            self.sample_with_baseline(&self.watcher_baseline)
        }

        fn sample_idle_metrics_dry_run(&self) -> Result<IdleMetricsSample, AppError> {
            self.sample_with_baseline(&self.dry_run_baseline)
        }

        fn reset_baselines(&self) {
            self.watcher_baseline.reset();
            self.dry_run_baseline.reset();
        }

        fn execute_idle_action(&self, action: SmartIdleAction) -> Result<(), AppError> {
            match action {
                SmartIdleAction::DisplayOff => {
                    // SAFETY: `SendNotifyMessageW` broadcasts scalar `WM_SYSCOMMAND`
                    // (`SC_MONITORPOWER`, `LPARAM(2)` = display off) to top-level windows without
                    // blocking on hung threads or producing false `ERROR_TIMEOUT` failures.
                    unsafe {
                        SendNotifyMessageW(
                            HWND_BROADCAST,
                            WM_SYSCOMMAND,
                            WPARAM(SC_MONITORPOWER as usize),
                            LPARAM(2),
                        )
                    }
                    .map_err(|err| {
                        AppError::new(
                            ErrorCode::PowerApiFailed,
                            crate::core::error::ErrorCategory::Unavailable,
                            "Failed to broadcast display power-off notification",
                            true,
                        )
                        .with_detail(err.to_string())
                    })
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
            .as_chunks::<2>()
            .0
            .iter()
            .map(|chunk| u16::from_le_bytes(*chunk))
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
        Ok(elapsed_idle_seconds_from_ticks(now_ticks, info.dwTime))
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

        Ok(update_cpu_baseline_and_compute(prev_slot, current))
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
        let octets_by_luid = {
            // SAFETY: `table_ptr` is non-null and initialized by `GetIfTable2`.
            let table = unsafe { &*table_ptr };
            let count = usize::try_from(table.NumEntries).unwrap_or(0);
            // SAFETY: `table.Table` is a flexible array member with `count` (`NumEntries`)
            // valid `MIB_IF_ROW2` elements allocated by `GetIfTable2` and guarded by `_guard`.
            let rows = unsafe { std::slice::from_raw_parts(table.Table.as_ptr(), count) };

            select_interface_octets(rows.iter().map(|row| {
                // SAFETY: `NET_LUID_LH` is a C union of `Value: u64` and its 64-bit bitfield
                // representation; every row in `GetIfTable2`'s output table is fully initialized.
                let luid = unsafe { row.InterfaceLuid.Value };
                InterfaceCounterSample {
                    luid,
                    if_type: row.Type,
                    oper_status: row.OperStatus.0,
                    flags: row.InterfaceAndOperStatusFlags._bitfield,
                    octets: row.InOctets.saturating_add(row.OutOctets),
                }
            }))
        };

        let current = NetTimesSnapshot {
            captured_at: Instant::now(),
            octets_by_luid,
        };

        Ok(update_net_baseline_and_compute(prev_slot, current))
    }

    pub fn format_guid(guid: &GUID) -> String {
        ParsedGuid {
            data1: guid.data1,
            data2: guid.data2,
            data3: guid.data3,
            data4: guid.data4,
        }
        .to_canonical_string()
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

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn guid_round_trip_preserves_canonical_lowercase_form() {
        let original = "381b4222-f694-41f0-9685-ff5bb260df2e";
        let braced = format!("{{{}}}", original.to_uppercase());
        let parsed = parse_guid(&braced).unwrap();
        assert_eq!(parsed.to_canonical_string(), original);
        assert_eq!(normalize_guid(&braced).unwrap(), original);
        assert_eq!(
            normalize_guid(&format!("  {original}  ")).unwrap(),
            original
        );
    }

    #[test]
    fn invalid_guid_returns_structured_invalid_input_error() {
        let err = parse_guid("not-a-guid").unwrap_err();
        assert_eq!(err.code, ErrorCode::InvalidInput);
    }

    #[test]
    fn parse_guid_rejects_plus_sign_and_unbalanced_braces() {
        for bad in [
            "+0000001-+002-+003-+004-+00000000005",
            "{{381b4222-f694-41f0-9685-ff5bb260df2e",
            "{381b4222-f694-41f0-9685-ff5bb260df2e",
            "381b4222-f694-41f0-9685-ff5bb260df2e}",
            "{{381b4222-f694-41f0-9685-ff5bb260df2e}}",
        ] {
            let err = parse_guid(bad).unwrap_err();
            assert_eq!(
                err.code,
                ErrorCode::InvalidInput,
                "expected InvalidInput for '{bad}'"
            );
        }
    }

    #[test]
    fn per_interface_luid_delta_ignores_disconnected_nic_drop() {
        let prev = HashMap::from([(1_u64, 10_000_000_u64), (2_u64, 1_000_000_u64)]);
        let current = HashMap::from([(2_u64, 2_000_000_u64)]);
        assert_eq!(compute_per_luid_delta(&prev, &current), 1_000_000);

        // Newly connected NIC C does not inject its lifetime byte counter into the delta.
        let with_new = HashMap::from([(2_u64, 2_500_000_u64), (3_u64, 50_000_000_u64)]);
        assert_eq!(compute_per_luid_delta(&current, &with_new), 500_000);
    }

    #[test]
    fn select_interface_octets_prefers_hardware_excludes_filters_and_falls_back_for_vms() {
        let mixed = vec![
            // Loopback (excluded)
            InterfaceCounterSample {
                luid: 1,
                if_type: IF_TYPE_SOFTWARE_LOOPBACK,
                oper_status: IF_OPER_STATUS_UP,
                flags: IF_FLAG_HARDWARE_INTERFACE,
                octets: 999,
            },
            // Tunnel (excluded)
            InterfaceCounterSample {
                luid: 2,
                if_type: IF_TYPE_TUNNEL,
                oper_status: IF_OPER_STATUS_UP,
                flags: IF_FLAG_HARDWARE_INTERFACE,
                octets: 888,
            },
            // NDIS filter stacked over hardware NIC (excluded)
            InterfaceCounterSample {
                luid: 3,
                if_type: 6,
                oper_status: IF_OPER_STATUS_UP,
                flags: IF_FLAG_HARDWARE_INTERFACE | IF_FLAG_FILTER_INTERFACE,
                octets: 500,
            },
            // Real hardware NIC (selected)
            InterfaceCounterSample {
                luid: 4,
                if_type: 6,
                oper_status: IF_OPER_STATUS_UP,
                flags: IF_FLAG_HARDWARE_INTERFACE,
                octets: 500,
            },
            // Virtual non-hardware adapter (ignored when hardware NIC is UP)
            InterfaceCounterSample {
                luid: 5,
                if_type: 6,
                oper_status: IF_OPER_STATUS_UP,
                flags: 0,
                octets: 500,
            },
        ];
        let selected = select_interface_octets(mixed);
        assert_eq!(selected, HashMap::from([(4_u64, 500_u64)]));

        // VM fallback: zero hardware NICs UP -> uses non-filter UP non-loopback non-tunnel NIC.
        let vm_only = vec![
            InterfaceCounterSample {
                luid: 10,
                if_type: 6,
                oper_status: IF_OPER_STATUS_UP,
                flags: IF_FLAG_FILTER_INTERFACE,
                octets: 700,
            },
            InterfaceCounterSample {
                luid: 11,
                if_type: 6,
                oper_status: IF_OPER_STATUS_UP,
                flags: 0,
                octets: 700,
            },
        ];
        assert_eq!(
            select_interface_octets(vm_only),
            HashMap::from([(11_u64, 700_u64)])
        );
    }

    #[test]
    fn elapsed_idle_seconds_clamps_negative_multicore_skew_to_zero() {
        // Multi-core skew where GetLastInputInfo dwTime is slightly ahead of GetTickCount.
        assert_eq!(elapsed_idle_seconds_from_ticks(1_000, 1_016), 0);
        assert_eq!(elapsed_idle_seconds_from_ticks(0, 1), 0);

        // Normal positive idle time and 32-bit tick rollover.
        assert_eq!(elapsed_idle_seconds_from_ticks(15_500, 10_000), 5);
        assert_eq!(elapsed_idle_seconds_from_ticks(500, u32::MAX - 1_499), 2);
    }

    #[test]
    fn zero_cpu_total_and_zero_net_elapsed_preserve_baseline_slot() {
        let cpu_slot = Mutex::new(None);
        let t0 = CpuTimesSnapshot {
            idle: 100,
            kernel: 200,
            user: 100,
        };
        assert_eq!(update_cpu_baseline_and_compute(&cpu_slot, t0), None);
        // Same snapshot (total == 0) returns None and must NOT clobber t0.
        assert_eq!(update_cpu_baseline_and_compute(&cpu_slot, t0), None);
        // Next snapshot advances by total=200 (idle +100, kernel +150, user +50 -> busy=100 -> 50%).
        let t1 = CpuTimesSnapshot {
            idle: 200,
            kernel: 350,
            user: 150,
        };
        assert_eq!(update_cpu_baseline_and_compute(&cpu_slot, t1), Some(50));

        let net_slot = Mutex::new(None);
        let start = Instant::now();
        let n0 = NetTimesSnapshot {
            captured_at: start,
            octets_by_luid: HashMap::from([(1_u64, 1_024_u64)]),
        };
        assert_eq!(update_net_baseline_and_compute(&net_slot, n0), None);
        // Same timestamp (elapsed_ms == 0) returns None and preserves n0's counter (1024).
        let n_same_ms = NetTimesSnapshot {
            captured_at: start,
            octets_by_luid: HashMap::from([(1_u64, 5_120_u64)]),
        };
        assert_eq!(update_net_baseline_and_compute(&net_slot, n_same_ms), None);
        // 1 second later with 11_264 bytes -> delta from preserved n0 is 10_240 bytes = 10 KiB/s.
        let n1 = NetTimesSnapshot {
            captured_at: start + Duration::from_secs(1),
            octets_by_luid: HashMap::from([(1_u64, 11_264_u64)]),
        };
        assert_eq!(update_net_baseline_and_compute(&net_slot, n1), Some(10));
    }

    mod prop_tests {
        use proptest::prelude::*;

        use super::*;

        fn apply_hex_case(input: &str, mask: u64) -> String {
            input
                .chars()
                .enumerate()
                .map(|(idx, ch)| {
                    if ch.is_ascii_alphabetic() {
                        if ((mask >> (idx % 64)) & 1) == 1 {
                            ch.to_ascii_uppercase()
                        } else {
                            ch.to_ascii_lowercase()
                        }
                    } else {
                        ch
                    }
                })
                .collect()
        }

        fn non_hex_char_strategy() -> impl Strategy<Value = char> {
            prop_oneof![
                prop::char::range('g', 'z'),
                prop::char::range('G', 'Z'),
                prop::sample::select(vec!['+', '-', '_', '/', '{', '}', ' ', '!', 'é']),
            ]
        }

        proptest! {
            #![proptest_config(ProptestConfig {
                failure_persistence: None,
                cases: 256,
                ..ProptestConfig::default()
            })]

            #[test]
            fn prop_guid_roundtrip_and_strict_hex_rejection(
                bytes in any::<[u8; 16]>(),
                case_mask in any::<u64>(),
                braced in any::<bool>(),
                pad_left in 0_usize..=3,
                pad_right in 0_usize..=3,
                plus_segment in 0_usize..5,
                hex_slot in 0_usize..32,
                non_hex in non_hex_char_strategy(),
                brace_corrupt in 0_u8..5,
                len_corrupt in 0_u8..4,
                arbitrary_raw in any::<String>(),
            ) {
                let expected = ParsedGuid {
                    data1: u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]),
                    data2: u16::from_be_bytes([bytes[4], bytes[5]]),
                    data3: u16::from_be_bytes([bytes[6], bytes[7]]),
                    data4: [
                        bytes[8], bytes[9], bytes[10], bytes[11], bytes[12], bytes[13], bytes[14],
                        bytes[15],
                    ],
                };
                let canonical = expected.to_canonical_string();
                let cased = apply_hex_case(&canonical, case_mask);
                let wrapped = if braced {
                    format!("{{{cased}}}")
                } else {
                    cased
                };
                let padded = format!("{}{}{}", " ".repeat(pad_left), wrapped, " ".repeat(pad_right));

                let parsed = parse_guid(&padded).expect("valid GUID must parse losslessly");
                prop_assert_eq!(parsed, expected);
                prop_assert_eq!(parsed.to_canonical_string(), canonical.as_str());
                prop_assert_eq!(normalize_guid(&padded).unwrap(), canonical.as_str());

                // 1. Inject '+' at start of any segment -> must fail with InvalidInput.
                let mut parts: Vec<String> = canonical.split('-').map(ToString::to_string).collect();
                parts[plus_segment].replace_range(0..1, "+");
                let with_plus = parts.join("-");
                let plus_err = parse_guid(&with_plus).expect_err("GUID containing '+' must be rejected");
                prop_assert_eq!(plus_err.code, ErrorCode::InvalidInput);
                prop_assert_eq!(normalize_guid(&with_plus).unwrap_err().code, ErrorCode::InvalidInput);

                // 2. Replace any hex position with a non-hex character -> InvalidInput.
                let mut hex_positions = Vec::with_capacity(32);
                for (idx, b) in canonical.bytes().enumerate() {
                    if b != b'-' {
                        hex_positions.push(idx);
                    }
                }
                let replace_idx = hex_positions[hex_slot];
                let mut with_non_hex = canonical.clone();
                with_non_hex.replace_range(replace_idx..=replace_idx, &non_hex.to_string());
                let non_hex_err =
                    parse_guid(&with_non_hex).expect_err("GUID with non-hex char must be rejected");
                prop_assert_eq!(non_hex_err.code, ErrorCode::InvalidInput);

                // 3. Unbalanced or repeated braces -> InvalidInput.
                let bad_braces = match brace_corrupt {
                    0 => format!("{{{canonical}"),
                    1 => format!("{canonical}}}"),
                    2 => format!("{{{{{canonical}}}}}"),
                    3 => format!("{{{{{canonical}}}"),
                    _ => format!("{{{canonical}}}}}"),
                };
                let brace_err =
                    parse_guid(&bad_braces).expect_err("unbalanced/repeated braces must be rejected");
                prop_assert_eq!(brace_err.code, ErrorCode::InvalidInput);

                // 4. Wrong length or missing hyphen -> InvalidInput.
                let wrong_len = match len_corrupt {
                    0 => canonical[..canonical.len() - 1].to_string(),
                    1 => format!("{canonical}a"),
                    2 => canonical.replacen('-', "", 1),
                    _ => format!("{canonical}-0"),
                };
                let len_err =
                    parse_guid(&wrong_len).expect_err("wrong-length GUID must be rejected");
                prop_assert_eq!(len_err.code, ErrorCode::InvalidInput);

                // 5. Arbitrary string totality check.
                match parse_guid(&arbitrary_raw) {
                    Ok(ok_guid) => {
                        let trimmed = arbitrary_raw.trim();
                        let core = trimmed
                            .strip_prefix('{')
                            .and_then(|s| s.strip_suffix('}'))
                            .unwrap_or(trimmed);
                        prop_assert_eq!(core.len(), 36);
                        prop_assert_eq!(
                            normalize_guid(&arbitrary_raw).unwrap(),
                            ok_guid.to_canonical_string()
                        );
                    }
                    Err(err) => {
                        prop_assert_eq!(err.code, ErrorCode::InvalidInput);
                    }
                }
            }
        }
    }
}
