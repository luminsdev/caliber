//! Isolated Win32 Process & IP Helper Port Table adapter.
//!
//! All `unsafe` Win32 FFI calls for the `processes` module reside exclusively in
//! this file behind the pure-Rust [`ProcessesPlatform`] trait.

#![allow(
    unsafe_code,
    reason = "Isolated Win32 process and IP Helper FFI adapter for processes"
)]

use std::collections::HashSet;
use std::net::Ipv6Addr;
use std::path::Path;

use serde::{Deserialize, Serialize};
use specta::Type;

use crate::core::error::AppError;
use crate::core::platform::restart_manager::RawLockHolder;
pub use crate::core::platform::strip_verbatim_prefix;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum TransportProtocol {
    Tcp,
    Udp,
}

impl TransportProtocol {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Tcp => "TCP",
            Self::Udp => "UDP",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum ProcessPriority {
    Idle,
    BelowNormal,
    Normal,
    AboveNormal,
    High,
}

impl ProcessPriority {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::BelowNormal => "below_normal",
            Self::Normal => "normal",
            Self::AboveNormal => "above_normal",
            Self::High => "high",
        }
    }

    pub fn display_label(self) -> &'static str {
        match self {
            Self::Idle => "Low",
            Self::BelowNormal => "Below Normal",
            Self::Normal => "Normal",
            Self::AboveNormal => "Above Normal",
            Self::High => "High",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct RawProcessInfo {
    pub pid: u32,
    pub parent_pid: Option<u32>,
    pub name: String,
    pub exe_path: Option<String>,
    pub command_line: Option<String>,
    pub creation_time: Option<String>,
    pub cpu_tenths: u16,
    pub memory_kb: u32,
    pub io_bytes_per_sec: f64,
    pub priority: Option<ProcessPriority>,
    pub access_limited: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RawProcessBatch {
    pub processes: Vec<RawProcessInfo>,
    pub io_ready: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TameApplyOutcome {
    pub process_name: String,
    pub creation_time: Option<String>,
    pub previous_priority: Option<ProcessPriority>,
    pub previous_memory_priority: Option<u32>,
    pub memory_priority_applied: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UntameRestoreSpec {
    pub previous_priority: Option<ProcessPriority>,
    pub previous_memory_priority: Option<u32>,
    pub restore_memory_priority: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UntameOutcome {
    pub process_name: String,
    pub creation_time: Option<String>,
    pub priority_restored: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawPortBinding {
    pub protocol: TransportProtocol,
    pub local_addr: String,
    pub local_port: u16,
    pub state: String,
    pub pid: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PinnedProcessIdentity {
    pub pid: u32,
    pub name: String,
    pub exe_path: Option<String>,
    pub creation_time: Option<String>,
    pub is_self_descendant: bool,
}

pub trait ProcessesPlatform: Send + Sync {
    fn list_processes(&self) -> Result<RawProcessBatch, AppError>;
    fn inspect_process(&self, pid: u32) -> Result<Option<RawProcessInfo>, AppError>;
    fn list_port_bindings(&self) -> Result<Vec<RawPortBinding>, AppError>;
    fn terminate_process_verified(
        &self,
        pid: u32,
        validator: &mut dyn FnMut(&PinnedProcessIdentity) -> Result<(), AppError>,
    ) -> Result<String, AppError>;
    /// PIDs with a window that a user could close. Empty when Windows reports none.
    fn list_app_window_pids(&self) -> HashSet<u32> {
        HashSet::new()
    }
    /// Asks every app window of the verified process to close, and returns the process name.
    /// Never ends the process itself.
    fn request_close_verified(
        &self,
        pid: u32,
        validator: &mut dyn FnMut(&PinnedProcessIdentity) -> Result<(), AppError>,
    ) -> Result<String, AppError>;
    /// Whether the process with this PID and start time is still running.
    fn is_process_running(
        &self,
        pid: u32,
        expected_creation_time: Option<&str>,
    ) -> Result<bool, AppError>;
    fn set_process_priority_verified(
        &self,
        pid: u32,
        priority: ProcessPriority,
        validator: &mut dyn FnMut(&PinnedProcessIdentity) -> Result<(), AppError>,
    ) -> Result<(String, Option<ProcessPriority>), AppError>;
    fn tame_process_verified(
        &self,
        pid: u32,
        validator: &mut dyn FnMut(&PinnedProcessIdentity) -> Result<(), AppError>,
    ) -> Result<TameApplyOutcome, AppError>;
    fn untame_process_verified(
        &self,
        pid: u32,
        resolve_restore: &mut dyn FnMut(
            &PinnedProcessIdentity,
        ) -> Result<UntameRestoreSpec, AppError>,
    ) -> Result<UntameOutcome, AppError>;
    fn query_file_locks(&self, file_paths: &[String]) -> Result<Vec<RawLockHolder>, AppError>;
    fn pick_lock_target_path(
        &self,
        pick_folder: bool,
        parent_hwnd: Option<isize>,
    ) -> Result<Option<String>, AppError> {
        let _ = (pick_folder, parent_hwnd);
        Ok(None)
    }
    fn reveal_path_in_explorer(&self, path: &Path) -> Result<(), AppError>;
    fn extract_exe_icon(&self, exe_path: &str) -> Option<String> {
        let _ = exe_path;
        None
    }
    fn reset_cache(&self) {}
}

/// Returns `true` when untaming should restore the process's prior CPU priority class.
///
/// Implements the "Manual Override Wins" rule: if the user manually raised priority
/// away from `Idle` after taming, untaming clears EcoQoS/memory throttling without
/// clobbering their manual priority selection.
pub(crate) fn should_restore_priority_on_untame(current: Option<ProcessPriority>) -> bool {
    matches!(current, Some(ProcessPriority::Idle))
}

/// Decodes a Win32 MIB port value (network byte order stored in the low 16 bits).
pub fn decode_win32_port(raw_port: u32) -> u16 {
    u16::from_be((raw_port & 0xFFFF) as u16)
}

/// Formats an IPv6 local address from a Win32 MIB row, appending `%<scope_id>` for
/// link-local unicast addresses when a non-zero scope ID is present.
pub fn format_ipv6_local_addr(octets: [u8; 16], raw_scope_id: u32) -> String {
    let addr = Ipv6Addr::from(octets);
    if raw_scope_id != 0 && addr.is_unicast_link_local() {
        let scope_id = u32::from_be(raw_scope_id);
        if scope_id != 0 {
            return format!("{addr}%{scope_id}");
        }
    }
    addr.to_string()
}

#[cfg(any(windows, test))]
#[derive(Debug, PartialEq, Eq)]
enum InspectionOpenResult<H> {
    Opened(H, bool),
    AccessDenied,
    Exited,
}

#[cfg(any(windows, test))]
const HRESULT_ERROR_INVALID_PARAMETER: i32 = 0x8007_0057_u32 as i32;

/// Resolves the two-step inspection `OpenProcess` sequence (`full_access`, then read-only fallback).
///
/// If the initial open fails with `ERROR_INVALID_PARAMETER` (process exited between ToolHelp
/// snapshot and `OpenProcess`), immediately returns [`InspectionOpenResult::Exited`] without
/// invoking the read-only fallback. If the fallback fails with `ERROR_INVALID_PARAMETER`, returns
/// `Exited`; otherwise returns [`InspectionOpenResult::AccessDenied`].
#[cfg(any(windows, test))]
fn resolve_inspection_open<H, FFull, FReadOnly>(
    open_full: FFull,
    open_read_only: FReadOnly,
) -> InspectionOpenResult<H>
where
    FFull: FnOnce() -> Result<H, i32>,
    FReadOnly: FnOnce() -> Result<H, i32>,
{
    match open_full() {
        Ok(handle) => InspectionOpenResult::Opened(handle, true),
        Err(code) if code == HRESULT_ERROR_INVALID_PARAMETER => InspectionOpenResult::Exited,
        Err(_) => match open_read_only() {
            Ok(handle) => InspectionOpenResult::Opened(handle, false),
            Err(code) if code == HRESULT_ERROR_INVALID_PARAMETER => InspectionOpenResult::Exited,
            Err(_) => InspectionOpenResult::AccessDenied,
        },
    }
}

#[cfg(windows)]
mod win32_impl {
    use std::collections::HashMap;
    use std::ffi::c_void;
    use std::mem::{align_of, size_of};
    use std::net::Ipv4Addr;
    use std::sync::Mutex;

    use crate::core::platform::app_windows::{CloseRequest, app_window_pids, request_close};
    use crate::core::platform::cpu_tracker::{CpuDeltaTracker, CpuTickContext, ProcessCacheKey};
    use crate::core::platform::file_dialog::pick_path_dialog;
    use crate::core::platform::io_tracker::IoDeltaTracker;
    use crate::core::platform::restart_manager::query_file_locks as query_rm_file_locks;

    use windows::Wdk::System::Threading::{
        NtQueryInformationProcess, ProcessBasicInformation, ProcessCommandLineInformation,
    };
    use windows::Win32::Foundation::{
        CloseHandle, ERROR_ACCESS_DENIED, ERROR_INSUFFICIENT_BUFFER, ERROR_INVALID_PARAMETER,
        ERROR_NO_MORE_FILES, ERROR_NO_MORE_ITEMS, FILETIME, HANDLE, NO_ERROR, RPC_E_CHANGED_MODE,
        STATUS_BUFFER_OVERFLOW, STATUS_BUFFER_TOO_SMALL, STATUS_INFO_LENGTH_MISMATCH,
        UNICODE_STRING, WAIT_OBJECT_0,
    };
    use windows::Win32::NetworkManagement::IpHelper::{
        GetExtendedTcpTable, GetExtendedUdpTable, MIB_TCP_STATE_LISTEN, MIB_TCP6ROW_OWNER_PID,
        MIB_TCP6TABLE_OWNER_PID, MIB_TCPROW_OWNER_PID, MIB_TCPTABLE_OWNER_PID,
        MIB_UDP6ROW_OWNER_PID, MIB_UDP6TABLE_OWNER_PID, MIB_UDPROW_OWNER_PID,
        MIB_UDPTABLE_OWNER_PID, TCP_TABLE_OWNER_PID_LISTENER, UDP_TABLE_OWNER_PID,
    };
    use windows::Win32::Networking::WinSock::{AF_INET, AF_INET6};
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    use windows::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows::Win32::System::Threading::{
        ABOVE_NORMAL_PRIORITY_CLASS, BELOW_NORMAL_PRIORITY_CLASS, GetCurrentProcess,
        GetPriorityClass, GetProcessInformation, GetProcessIoCounters, GetProcessTimes,
        GetSystemTimes, HIGH_PRIORITY_CLASS, IDLE_PRIORITY_CLASS, IO_COUNTERS, MEMORY_PRIORITY,
        MEMORY_PRIORITY_INFORMATION, MEMORY_PRIORITY_NORMAL, MEMORY_PRIORITY_VERY_LOW,
        NORMAL_PRIORITY_CLASS, OpenProcess, PROCESS_ACCESS_RIGHTS, PROCESS_BASIC_INFORMATION,
        PROCESS_CREATION_FLAGS, PROCESS_NAME_WIN32, PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        PROCESS_POWER_THROTTLING_EXECUTION_SPEED, PROCESS_POWER_THROTTLING_STATE,
        PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_INFORMATION, PROCESS_SYNCHRONIZE,
        PROCESS_TERMINATE, ProcessMemoryPriority, ProcessPowerThrottling,
        QueryFullProcessImageNameW, SetPriorityClass, SetProcessInformation, TerminateProcess,
        WaitForSingleObject,
    };
    use windows::Win32::UI::Shell::Common::ITEMIDLIST;
    use windows::Win32::UI::Shell::{ILCreateFromPathW, ILFree, SHOpenFolderAndSelectItems};
    use windows::core::{PCWSTR, PWSTR};

    use crate::core::error::ErrorCode;
    use crate::core::platform::icons::{
        BoundedIconCache, extract_local_exe_icon_data_uri, normalize_local_exe_path,
    };
    use crate::core::platform::to_wide_null;

    use super::*;

    const MAX_TABLE_RETRIES: usize = 4;
    const MAX_IMAGE_PATH_CHARS: usize = 32_768;
    const MAX_CMDLINE_BYTES: usize = 64 * 1024;
    const MAX_PARENT_CHAIN_DEPTH: usize = 6;

    struct HandleGuard(HANDLE);

    impl Drop for HandleGuard {
        fn drop(&mut self) {
            if !self.0.is_invalid() {
                // SAFETY: `self.0` was opened by a Win32 handle-creating API (`OpenProcess` or
                // `CreateToolhelp32Snapshot`) and is closed exactly once on drop.
                unsafe {
                    let _ = CloseHandle(self.0);
                }
            }
        }
    }

    struct ComGuard(bool);

    impl ComGuard {
        fn init_apartment() -> Result<Self, AppError> {
            // SAFETY: Standard per-thread COM STA initialization with null reserved pointer.
            let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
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

    #[derive(Debug, Clone)]
    pub(crate) struct ToolhelpEntry {
        pub(crate) pid: u32,
        pub(crate) parent_pid: Option<u32>,
        pub(crate) name: String,
    }

    #[derive(Debug, Clone)]
    struct CachedProcessMeta {
        exe_path: Option<String>,
        command_line: Option<String>,
    }

    #[derive(Debug, Default)]
    struct CollectorCache {
        cpu: CpuDeltaTracker,
        io: IoDeltaTracker,
        metadata: HashMap<ProcessCacheKey, std::sync::Arc<CachedProcessMeta>>,
    }

    impl CollectorCache {
        fn clear(&mut self) {
            self.cpu.clear();
            self.io.clear();
            self.metadata.clear();
            self.metadata.shrink_to_fit();
        }
    }

    pub struct Win32ProcessesPlatform {
        collector_cache: Mutex<CollectorCache>,
        ip_table_scratch: Mutex<Vec<u32>>,
        icon_cache: Mutex<BoundedIconCache>,
        reset_gen: std::sync::atomic::AtomicU64,
    }

    impl Win32ProcessesPlatform {
        pub fn new() -> Self {
            Self {
                collector_cache: Mutex::new(CollectorCache::default()),
                ip_table_scratch: Mutex::new(Vec::new()),
                icon_cache: Mutex::new(BoundedIconCache::default()),
                reset_gen: std::sync::atomic::AtomicU64::new(0),
            }
        }
    }

    struct RawSampledProcessRow {
        pid: u32,
        parent_pid: Option<u32>,
        name: String,
        exe_path: Option<String>,
        command_line: Option<String>,
        creation_u64: Option<u64>,
        proc_100ns: Option<u64>,
        memory_kb: u32,
        io_total_bytes: Option<u64>,
        priority: Option<ProcessPriority>,
        access_limited: bool,
    }

    impl Default for Win32ProcessesPlatform {
        fn default() -> Self {
            Self::new()
        }
    }

    impl ProcessesPlatform for Win32ProcessesPlatform {
        fn list_processes(&self) -> Result<RawProcessBatch, AppError> {
            use std::sync::atomic::Ordering;

            let entries = enumerate_toolhelp_processes()?;
            let sys_time = query_system_time_100ns();

            // Snapshot immutable metadata cache under a brief lock, then release before
            // running Win32 per-PID syscalls so `reset_cache()` never blocks behind enumeration.
            let (start_gen, metadata_snapshot) = {
                let cache = self
                    .collector_cache
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                (
                    self.reset_gen.load(Ordering::Acquire),
                    cache.metadata.clone(),
                )
            };

            let mut new_metadata: Vec<(ProcessCacheKey, std::sync::Arc<CachedProcessMeta>)> =
                Vec::new();
            let mut raw_rows = Vec::with_capacity(entries.len());

            for entry in entries {
                let pid = entry.pid;
                if pid == 0 || pid == 4 {
                    raw_rows.push(RawSampledProcessRow {
                        pid,
                        parent_pid: entry.parent_pid,
                        name: entry.name,
                        exe_path: None,
                        command_line: None,
                        creation_u64: None,
                        proc_100ns: None,
                        memory_kb: 0,
                        io_total_bytes: None,
                        priority: None,
                        access_limited: true,
                    });
                    continue;
                }

                let (handle, can_modify) = match open_single_inspection_handle(pid) {
                    InspectionOpenResult::Opened(handle, can_modify) => (handle, can_modify),
                    InspectionOpenResult::Exited => {
                        // Process exited between ToolHelp snapshot and OpenProcess; skip it
                        // rather than emitting a phantom `access_limited: true` row.
                        continue;
                    }
                    InspectionOpenResult::AccessDenied => {
                        // Elevated or PPL process (or transient open failure): degrade cleanly
                        // without failing or omitting the entry.
                        raw_rows.push(RawSampledProcessRow {
                            pid,
                            parent_pid: entry.parent_pid,
                            name: entry.name,
                            exe_path: None,
                            command_line: None,
                            creation_u64: None,
                            proc_100ns: None,
                            memory_kb: 0,
                            io_total_bytes: None,
                            priority: None,
                            access_limited: true,
                        });
                        continue;
                    }
                };

                let times = query_process_times(handle.0);
                let creation_u64 = times.and_then(|(ct, _)| ct);
                let proc_100ns = times.map(|(_, total)| total);
                let memory_kb = query_process_memory_kb(handle.0);
                let io_total_bytes = query_process_io_bytes(handle.0);
                // SAFETY: `handle.0` is a valid process handle with `PROCESS_QUERY_LIMITED_INFORMATION`.
                let priority = from_win32_priority(unsafe { GetPriorityClass(handle.0) });

                let (exe_path, command_line) = if let Some(ct) = creation_u64 {
                    let key = ProcessCacheKey {
                        pid,
                        creation_time: ct,
                    };
                    if let Some(cached) = metadata_snapshot.get(&key) {
                        (cached.exe_path.clone(), cached.command_line.clone())
                    } else {
                        let fetched = std::sync::Arc::new(CachedProcessMeta {
                            exe_path: query_process_image_path(handle.0),
                            command_line: query_process_command_line(handle.0),
                        });
                        new_metadata.push((key, std::sync::Arc::clone(&fetched)));
                        (fetched.exe_path.clone(), fetched.command_line.clone())
                    }
                } else {
                    (
                        query_process_image_path(handle.0),
                        query_process_command_line(handle.0),
                    )
                };

                // Close the per-PID handle immediately before moving to the next process.
                drop(handle);

                let access_limited = !can_modify || exe_path.is_none();
                raw_rows.push(RawSampledProcessRow {
                    pid,
                    parent_pid: entry.parent_pid,
                    name: entry.name,
                    exe_path,
                    command_line,
                    creation_u64,
                    proc_100ns,
                    memory_kb,
                    io_total_bytes,
                    priority,
                    access_limited,
                });
            }

            let mut cache = self
                .collector_cache
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if self.reset_gen.load(Ordering::Acquire) != start_gen {
                // `reset_cache()` ran while this sweep was in flight; do not repopulate cleared cache.
                let processes = raw_rows
                    .into_iter()
                    .map(|row| RawProcessInfo {
                        pid: row.pid,
                        parent_pid: row.parent_pid,
                        name: row.name,
                        exe_path: row.exe_path,
                        command_line: row.command_line,
                        creation_time: row.creation_u64.map(|v| v.to_string()),
                        cpu_tenths: 0,
                        memory_kb: row.memory_kb,
                        io_bytes_per_sec: 0.0,
                        priority: row.priority,
                        access_limited: row.access_limited,
                    })
                    .collect();
                return Ok(RawProcessBatch {
                    processes,
                    io_ready: false,
                });
            }

            let tick = match sys_time {
                Some(sys_100ns) => cache.cpu.begin_tick(sys_100ns),
                None => CpuTickContext::ZeroDelta,
            };
            let io_tick = cache.io.begin_tick();

            for (key, meta) in new_metadata {
                cache.metadata.entry(key).or_insert(meta);
            }

            let mut live_keys = HashSet::with_capacity(raw_rows.len());
            let mut results = Vec::with_capacity(raw_rows.len());
            for row in raw_rows {
                let (cpu_tenths, io_bytes_per_sec) = if let Some(ct) = row.creation_u64 {
                    let key = ProcessCacheKey {
                        pid: row.pid,
                        creation_time: ct,
                    };
                    live_keys.insert(key);
                    let cpu_tenths = match row.proc_100ns {
                        Some(total) => cache.cpu.sample_process(&tick, key, total),
                        None => 0,
                    };
                    let io_bytes_per_sec = match row.io_total_bytes {
                        Some(total) => cache.io.sample_process(&io_tick, key, total),
                        None => 0.0,
                    };
                    (cpu_tenths, io_bytes_per_sec)
                } else {
                    (0, 0.0)
                };

                results.push(RawProcessInfo {
                    pid: row.pid,
                    parent_pid: row.parent_pid,
                    name: row.name,
                    exe_path: row.exe_path,
                    command_line: row.command_line,
                    creation_time: row.creation_u64.map(|v| v.to_string()),
                    cpu_tenths,
                    memory_kb: row.memory_kb,
                    io_bytes_per_sec,
                    priority: row.priority,
                    access_limited: row.access_limited,
                });
            }

            cache.cpu.prune(&live_keys);
            cache.io.prune(&live_keys);
            cache.metadata.retain(|k, _| live_keys.contains(k));
            let io_ready = cache.io.is_io_ready();

            Ok(RawProcessBatch {
                processes: results,
                io_ready,
            })
        }

        fn inspect_process(&self, pid: u32) -> Result<Option<RawProcessInfo>, AppError> {
            if pid == 0 {
                return Ok(Some(RawProcessInfo {
                    pid: 0,
                    parent_pid: None,
                    name: "System Idle Process".to_string(),
                    exe_path: None,
                    command_line: None,
                    creation_time: None,
                    cpu_tenths: 0,
                    memory_kb: 0,
                    io_bytes_per_sec: 0.0,
                    priority: None,
                    access_limited: true,
                }));
            }
            if pid == 4 {
                return Ok(Some(RawProcessInfo {
                    pid: 4,
                    parent_pid: None,
                    name: "System".to_string(),
                    exe_path: None,
                    command_line: None,
                    creation_time: None,
                    cpu_tenths: 0,
                    memory_kb: 0,
                    io_bytes_per_sec: 0.0,
                    priority: None,
                    access_limited: true,
                }));
            }

            let full_access =
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SET_INFORMATION | PROCESS_TERMINATE;
            // SAFETY: `OpenProcess` takes plain integer arguments and returns an owned HANDLE on success.
            let (handle, can_modify) = match unsafe { OpenProcess(full_access, false, pid) } {
                Ok(h) => (HandleGuard(h), true),
                Err(err) if err.code() == ERROR_ACCESS_DENIED.to_hresult() => {
                    // SAFETY: Read-only fallback handle open for Standard User inspection.
                    match unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) } {
                        Ok(h) => (HandleGuard(h), false),
                        Err(err2) if err2.code() == ERROR_ACCESS_DENIED.to_hresult() => {
                            // Elevated or PPL process: single ToolHelp lookup recovers szExeFile & parent_pid.
                            return Ok(find_toolhelp_entry(pid)?.map(|entry| RawProcessInfo {
                                pid,
                                parent_pid: entry.parent_pid,
                                name: entry.name,
                                exe_path: None,
                                command_line: None,
                                creation_time: None,
                                cpu_tenths: 0,
                                memory_kb: 0,
                                io_bytes_per_sec: 0.0,
                                priority: None,
                                access_limited: true,
                            }));
                        }
                        Err(err2) if err2.code() == ERROR_INVALID_PARAMETER.to_hresult() => {
                            return Ok(None);
                        }
                        Err(err2) => return Err(map_win32_process_err(pid, "inspect", err2)),
                    }
                }
                Err(err) if err.code() == ERROR_INVALID_PARAMETER.to_hresult() => {
                    return Ok(None);
                }
                Err(err) => return Err(map_win32_process_err(pid, "inspect", err)),
            };

            let creation_u64 = query_process_times(handle.0).and_then(|(ct, _)| ct);
            let exe_path = query_process_image_path(handle.0);
            let command_line = query_process_command_line(handle.0);
            let memory_kb = query_process_memory_kb(handle.0);
            // SAFETY: `handle.0` is a valid process handle with `PROCESS_QUERY_LIMITED_INFORMATION`.
            let priority = from_win32_priority(unsafe { GetPriorityClass(handle.0) });
            let mut parent_pid = query_process_parent_pid(handle.0, pid);
            drop(handle);

            let name = match exe_path.as_deref().and_then(file_name_from_path) {
                Some(file_name) => file_name,
                None => match find_toolhelp_entry(pid)? {
                    Some(entry) => {
                        if parent_pid.is_none() {
                            parent_pid = entry.parent_pid;
                        }
                        entry.name
                    }
                    None => format!("PID {pid}"),
                },
            };

            let access_limited = !can_modify || exe_path.is_none();
            Ok(Some(RawProcessInfo {
                pid,
                parent_pid,
                name,
                exe_path,
                command_line,
                creation_time: creation_u64.map(|v| v.to_string()),
                cpu_tenths: 0,
                memory_kb,
                io_bytes_per_sec: 0.0,
                priority,
                access_limited,
            }))
        }

        fn extract_exe_icon(&self, exe_path: &str) -> Option<String> {
            let normalized = normalize_local_exe_path(exe_path)?;
            {
                let mut cache = self
                    .icon_cache
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                if let Some(hit) = cache.get(&normalized.cache_key) {
                    return hit;
                }
            }

            let extracted = extract_local_exe_icon_data_uri(&normalized);
            let mut cache = self
                .icon_cache
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            cache.insert(normalized.cache_key, extracted.clone());
            extracted
        }

        fn reset_cache(&self) {
            use std::sync::atomic::Ordering;

            let mut cache = self
                .collector_cache
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            cache.clear();
            self.reset_gen.fetch_add(1, Ordering::Release);

            let mut scratch = self
                .ip_table_scratch
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            scratch.clear();
            scratch.shrink_to_fit();
            self.reset_gen.fetch_add(1, Ordering::Release);
            drop(scratch);

            let mut icons = self
                .icon_cache
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            icons.clear();
        }

        fn list_port_bindings(&self) -> Result<Vec<RawPortBinding>, AppError> {
            use std::sync::atomic::Ordering;

            let (start_gen, mut scratch) = {
                let mut guard = self
                    .ip_table_scratch
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                (
                    self.reset_gen.load(Ordering::Acquire),
                    std::mem::take(&mut *guard),
                )
            };
            let mut bindings = Vec::new();

            collect_mib_table::<MIB_TCPROW_OWNER_PID, _, _>(
                &mut scratch,
                std::mem::offset_of!(MIB_TCPTABLE_OWNER_PID, table),
                "TCP IPv4",
                |ptr, size| {
                    // SAFETY: `GetExtendedTcpTable` writes at most `*size` bytes into `ptr` when `Some`.
                    unsafe {
                        GetExtendedTcpTable(
                            ptr,
                            size,
                            false,
                            u32::from(AF_INET.0),
                            TCP_TABLE_OWNER_PID_LISTENER,
                            0,
                        )
                    }
                },
                |row| {
                    if row.dwState != MIB_TCP_STATE_LISTEN.0 as u32 {
                        return None;
                    }
                    Some(RawPortBinding {
                        protocol: TransportProtocol::Tcp,
                        local_addr: Ipv4Addr::from(row.dwLocalAddr.to_ne_bytes()).to_string(),
                        local_port: decode_win32_port(row.dwLocalPort),
                        state: "LISTEN".to_string(),
                        pid: row.dwOwningPid,
                    })
                },
                &mut bindings,
            )?;

            collect_mib_table::<MIB_TCP6ROW_OWNER_PID, _, _>(
                &mut scratch,
                std::mem::offset_of!(MIB_TCP6TABLE_OWNER_PID, table),
                "TCP IPv6",
                |ptr, size| {
                    // SAFETY: `GetExtendedTcpTable` writes at most `*size` bytes into `ptr` when `Some`.
                    unsafe {
                        GetExtendedTcpTable(
                            ptr,
                            size,
                            false,
                            u32::from(AF_INET6.0),
                            TCP_TABLE_OWNER_PID_LISTENER,
                            0,
                        )
                    }
                },
                |row| {
                    if row.dwState != MIB_TCP_STATE_LISTEN.0 as u32 {
                        return None;
                    }
                    Some(RawPortBinding {
                        protocol: TransportProtocol::Tcp,
                        local_addr: format_ipv6_local_addr(row.ucLocalAddr, row.dwLocalScopeId),
                        local_port: decode_win32_port(row.dwLocalPort),
                        state: "LISTEN".to_string(),
                        pid: row.dwOwningPid,
                    })
                },
                &mut bindings,
            )?;

            collect_mib_table::<MIB_UDPROW_OWNER_PID, _, _>(
                &mut scratch,
                std::mem::offset_of!(MIB_UDPTABLE_OWNER_PID, table),
                "UDP IPv4",
                |ptr, size| {
                    // SAFETY: `GetExtendedUdpTable` writes at most `*size` bytes into `ptr` when `Some`.
                    unsafe {
                        GetExtendedUdpTable(
                            ptr,
                            size,
                            false,
                            u32::from(AF_INET.0),
                            UDP_TABLE_OWNER_PID,
                            0,
                        )
                    }
                },
                |row| {
                    Some(RawPortBinding {
                        protocol: TransportProtocol::Udp,
                        local_addr: Ipv4Addr::from(row.dwLocalAddr.to_ne_bytes()).to_string(),
                        local_port: decode_win32_port(row.dwLocalPort),
                        state: "BOUND".to_string(),
                        pid: row.dwOwningPid,
                    })
                },
                &mut bindings,
            )?;

            collect_mib_table::<MIB_UDP6ROW_OWNER_PID, _, _>(
                &mut scratch,
                std::mem::offset_of!(MIB_UDP6TABLE_OWNER_PID, table),
                "UDP IPv6",
                |ptr, size| {
                    // SAFETY: `GetExtendedUdpTable` writes at most `*size` bytes into `ptr` when `Some`.
                    unsafe {
                        GetExtendedUdpTable(
                            ptr,
                            size,
                            false,
                            u32::from(AF_INET6.0),
                            UDP_TABLE_OWNER_PID,
                            0,
                        )
                    }
                },
                |row| {
                    Some(RawPortBinding {
                        protocol: TransportProtocol::Udp,
                        local_addr: format_ipv6_local_addr(row.ucLocalAddr, row.dwLocalScopeId),
                        local_port: decode_win32_port(row.dwLocalPort),
                        state: "BOUND".to_string(),
                        pid: row.dwOwningPid,
                    })
                },
                &mut bindings,
            )?;

            // Return scratch buffer only if `reset_cache()` did not run while sampling.
            {
                let mut guard = self
                    .ip_table_scratch
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                if self.reset_gen.load(Ordering::Acquire) == start_gen
                    && guard.capacity() < scratch.capacity()
                {
                    *guard = scratch;
                }
            }

            Ok(bindings)
        }

        fn terminate_process_verified(
            &self,
            pid: u32,
            validator: &mut dyn FnMut(&PinnedProcessIdentity) -> Result<(), AppError>,
        ) -> Result<String, AppError> {
            let access = PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE;
            let (handle, identity) =
                match open_and_pin_for_mutation(self, pid, access, "terminate", validator)? {
                    Some(pinned) => pinned,
                    None => {
                        return Err(AppError::user(
                            ErrorCode::ProcessNotFound,
                            format!("Process (PID {pid}) is no longer running."),
                        ));
                    }
                };

            // SAFETY: `handle.0` is the exact pinned process handle verified by `validator`
            // and opened with `PROCESS_TERMINATE`.
            unsafe { TerminateProcess(handle.0, 1) }
                .map_err(|err| map_win32_process_err(pid, "terminate", err))?;

            Ok(identity.name)
        }

        fn list_app_window_pids(&self) -> HashSet<u32> {
            app_window_pids()
        }

        fn request_close_verified(
            &self,
            pid: u32,
            validator: &mut dyn FnMut(&PinnedProcessIdentity) -> Result<(), AppError>,
        ) -> Result<String, AppError> {
            // The open handle keeps Windows from reusing the PID while its windows are asked.
            let Some((_handle, identity)) = open_and_pin_for_mutation(
                self,
                pid,
                PROCESS_QUERY_LIMITED_INFORMATION,
                "close",
                validator,
            )?
            else {
                return Err(AppError::user(
                    ErrorCode::ProcessNotFound,
                    format!("Process (PID {pid}) is no longer running."),
                ));
            };

            match request_close(pid).map_err(|err| map_win32_process_err(pid, "close", err))? {
                CloseRequest::Sent => Ok(identity.name),
                CloseRequest::BlockedByDialog => Err(AppError::user(
                    ErrorCode::Unavailable,
                    format!(
                        "{} has a dialog open. Answer it first, then try again.",
                        identity.name
                    ),
                )),
                CloseRequest::NoWindow => Err(AppError::user(
                    ErrorCode::Unavailable,
                    format!("{} has no open window to close.", identity.name),
                )),
            }
        }

        fn is_process_running(
            &self,
            pid: u32,
            expected_creation_time: Option<&str>,
        ) -> Result<bool, AppError> {
            let access = PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE;
            // SAFETY: `OpenProcess` takes plain integer arguments and returns an owned HANDLE on success.
            let handle = match unsafe { OpenProcess(access, false, pid) } {
                Ok(h) => HandleGuard(h),
                Err(err) if err.code() == ERROR_INVALID_PARAMETER.to_hresult() => return Ok(false),
                Err(err) => return Err(map_win32_process_err(pid, "check", err)),
            };
            // An exited process stays openable while any other program holds a handle to it.
            // SAFETY: `handle.0` was opened with `PROCESS_SYNCHRONIZE`; a zero timeout never waits.
            if unsafe { WaitForSingleObject(handle.0, 0) } == WAIT_OBJECT_0 {
                return Ok(false);
            }
            let creation_time = query_process_times(handle.0)
                .and_then(|(creation, _)| creation)
                .map(|creation| creation.to_string());
            Ok(match (expected_creation_time, creation_time.as_deref()) {
                (Some(expected), Some(actual)) => expected.trim() == actual,
                _ => true,
            })
        }

        fn set_process_priority_verified(
            &self,
            pid: u32,
            priority: ProcessPriority,
            validator: &mut dyn FnMut(&PinnedProcessIdentity) -> Result<(), AppError>,
        ) -> Result<(String, Option<ProcessPriority>), AppError> {
            let access = PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SET_INFORMATION;
            let (handle, identity) =
                match open_and_pin_for_mutation(self, pid, access, "change priority", validator)? {
                    Some(pinned) => pinned,
                    None => {
                        return Err(AppError::user(
                            ErrorCode::ProcessNotFound,
                            format!("Process (PID {pid}) is no longer running."),
                        ));
                    }
                };

            // SAFETY: `handle.0` is the exact pinned process handle verified by `validator`
            // and opened with `PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SET_INFORMATION`.
            let previous = from_win32_priority(unsafe { GetPriorityClass(handle.0) });

            let class = to_win32_priority(priority);
            // SAFETY: `handle.0` is the exact pinned process handle opened with `PROCESS_SET_INFORMATION`.
            unsafe { SetPriorityClass(handle.0, class) }
                .map_err(|err| map_win32_process_err(pid, "change priority", err))?;

            Ok((identity.name, previous))
        }

        fn tame_process_verified(
            &self,
            pid: u32,
            validator: &mut dyn FnMut(&PinnedProcessIdentity) -> Result<(), AppError>,
        ) -> Result<TameApplyOutcome, AppError> {
            let access = PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SET_INFORMATION;
            let (handle, identity) =
                match open_and_pin_for_mutation(self, pid, access, "tame", validator)? {
                    Some(pinned) => pinned,
                    None => {
                        return Err(AppError::user(
                            ErrorCode::ProcessNotFound,
                            format!("Process (PID {pid}) is no longer running."),
                        ));
                    }
                };

            // SAFETY: `handle.0` is pinned and opened with `PROCESS_QUERY_LIMITED_INFORMATION`.
            let previous_priority = from_win32_priority(unsafe { GetPriorityClass(handle.0) });

            let mut mem_info = MEMORY_PRIORITY_INFORMATION::default();
            let mem_info_size =
                u32::try_from(size_of::<MEMORY_PRIORITY_INFORMATION>()).unwrap_or(0);
            // SAFETY: `handle.0` has `PROCESS_QUERY_LIMITED_INFORMATION` and `mem_info` is a valid
            // aligned `MEMORY_PRIORITY_INFORMATION` out-buffer.
            let previous_memory_priority = unsafe {
                GetProcessInformation(
                    handle.0,
                    ProcessMemoryPriority,
                    (&mut mem_info as *mut MEMORY_PRIORITY_INFORMATION).cast::<c_void>(),
                    mem_info_size,
                )
            }
            .ok()
            .map(|()| mem_info.MemoryPriority.0);

            let throttle_on = PROCESS_POWER_THROTTLING_STATE {
                Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
                ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
                StateMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
            };
            let throttle_size =
                u32::try_from(size_of::<PROCESS_POWER_THROTTLING_STATE>()).unwrap_or(0);
            // SAFETY: `handle.0` has `PROCESS_SET_INFORMATION` and `throttle_on` is a valid
            // initialized `PROCESS_POWER_THROTTLING_STATE`.
            unsafe {
                SetProcessInformation(
                    handle.0,
                    ProcessPowerThrottling,
                    (&throttle_on as *const PROCESS_POWER_THROTTLING_STATE).cast::<c_void>(),
                    throttle_size,
                )
            }
            .map_err(|err| map_win32_process_err(pid, "enable Efficiency mode for", err))?;

            // SAFETY: `handle.0` has `PROCESS_SET_INFORMATION`.
            if let Err(err) = unsafe { SetPriorityClass(handle.0, IDLE_PRIORITY_CLASS) } {
                let throttle_clear = PROCESS_POWER_THROTTLING_STATE {
                    Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
                    ControlMask: 0,
                    StateMask: 0,
                };
                // SAFETY: Best-effort rollback of power throttling after `SetPriorityClass` failure.
                let _ = unsafe {
                    SetProcessInformation(
                        handle.0,
                        ProcessPowerThrottling,
                        (&throttle_clear as *const PROCESS_POWER_THROTTLING_STATE).cast::<c_void>(),
                        throttle_size,
                    )
                };
                return Err(map_win32_process_err(
                    pid,
                    "enable Efficiency mode for",
                    err,
                ));
            }

            let low_mem = MEMORY_PRIORITY_INFORMATION {
                MemoryPriority: MEMORY_PRIORITY_VERY_LOW,
            };
            // SAFETY: `handle.0` has `PROCESS_SET_INFORMATION` and `low_mem` is valid.
            let memory_priority_applied = match unsafe {
                SetProcessInformation(
                    handle.0,
                    ProcessMemoryPriority,
                    (&low_mem as *const MEMORY_PRIORITY_INFORMATION).cast::<c_void>(),
                    mem_info_size,
                )
            } {
                Ok(()) => true,
                Err(err) => {
                    tracing::warn!(
                        pid,
                        error = %err,
                        "Failed to set low memory priority while enabling Efficiency mode"
                    );
                    false
                }
            };

            Ok(TameApplyOutcome {
                process_name: identity.name,
                creation_time: identity.creation_time,
                previous_priority,
                previous_memory_priority,
                memory_priority_applied,
            })
        }

        fn untame_process_verified(
            &self,
            pid: u32,
            resolve_restore: &mut dyn FnMut(
                &PinnedProcessIdentity,
            ) -> Result<UntameRestoreSpec, AppError>,
        ) -> Result<UntameOutcome, AppError> {
            let access = PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SET_INFORMATION;
            let mut resolved_restore: Option<UntameRestoreSpec> = None;
            let (handle, identity) =
                match open_and_pin_for_mutation(self, pid, access, "untame", &mut |identity| {
                    resolved_restore = Some(resolve_restore(identity)?);
                    Ok(())
                })? {
                    Some(pinned) => pinned,
                    None => {
                        return Err(AppError::user(
                            ErrorCode::ProcessNotFound,
                            format!("Process (PID {pid}) is no longer running."),
                        ));
                    }
                };
            let restore = resolved_restore.ok_or_else(|| {
                AppError::internal(
                    ErrorCode::Internal,
                    "Process validation did not produce restore settings.",
                )
            })?;

            let throttle_clear = PROCESS_POWER_THROTTLING_STATE {
                Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
                ControlMask: 0,
                StateMask: 0,
            };
            let throttle_size =
                u32::try_from(size_of::<PROCESS_POWER_THROTTLING_STATE>()).unwrap_or(0);
            // SAFETY: `handle.0` has `PROCESS_SET_INFORMATION` and `throttle_clear` resets
            // EcoQoS back to OS-managed defaults (`ControlMask = 0, StateMask = 0`).
            unsafe {
                SetProcessInformation(
                    handle.0,
                    ProcessPowerThrottling,
                    (&throttle_clear as *const PROCESS_POWER_THROTTLING_STATE).cast::<c_void>(),
                    throttle_size,
                )
            }
            .map_err(|err| map_win32_process_err(pid, "restore normal mode for", err))?;

            if restore.restore_memory_priority {
                let target_mem = MEMORY_PRIORITY_INFORMATION {
                    MemoryPriority: MEMORY_PRIORITY(
                        restore
                            .previous_memory_priority
                            .unwrap_or(MEMORY_PRIORITY_NORMAL.0),
                    ),
                };
                let mem_info_size =
                    u32::try_from(size_of::<MEMORY_PRIORITY_INFORMATION>()).unwrap_or(0);
                // SAFETY: `handle.0` has `PROCESS_SET_INFORMATION` and `target_mem` is valid.
                if let Err(err) = unsafe {
                    SetProcessInformation(
                        handle.0,
                        ProcessMemoryPriority,
                        (&target_mem as *const MEMORY_PRIORITY_INFORMATION).cast::<c_void>(),
                        mem_info_size,
                    )
                } {
                    tracing::warn!(
                        pid,
                        error = %err,
                        "Failed to restore memory priority while untaming process"
                    );
                }
            }

            // SAFETY: `handle.0` has `PROCESS_QUERY_LIMITED_INFORMATION`.
            let current_priority = from_win32_priority(unsafe { GetPriorityClass(handle.0) });
            let priority_restored = if should_restore_priority_on_untame(current_priority) {
                let target_class =
                    to_win32_priority(restore.previous_priority.unwrap_or(ProcessPriority::Normal));
                // SAFETY: `handle.0` has `PROCESS_SET_INFORMATION`.
                unsafe { SetPriorityClass(handle.0, target_class) }
                    .map_err(|err| map_win32_process_err(pid, "restore priority for", err))?;
                true
            } else {
                false
            };

            Ok(UntameOutcome {
                process_name: identity.name,
                creation_time: identity.creation_time,
                priority_restored,
            })
        }

        fn query_file_locks(&self, file_paths: &[String]) -> Result<Vec<RawLockHolder>, AppError> {
            query_rm_file_locks(file_paths)
        }

        fn pick_lock_target_path(
            &self,
            pick_folder: bool,
            parent_hwnd: Option<isize>,
        ) -> Result<Option<String>, AppError> {
            pick_path_dialog(pick_folder, parent_hwnd)
        }

        fn reveal_path_in_explorer(&self, path: &Path) -> Result<(), AppError> {
            if !path.exists() {
                return Err(AppError::user(
                    ErrorCode::InvalidInput,
                    "Executable file no longer exists on disk.",
                ));
            }
            let canonical = std::fs::canonicalize(path).map_err(|err| {
                AppError::user(ErrorCode::InvalidInput, "Failed to resolve executable path")
                    .with_detail(err.to_string())
            })?;
            let clean_path = strip_verbatim_prefix(&canonical);

            // Spawn a dedicated fresh STA thread so COM apartment initialization never collides
            // with MTA worker threads (avoiding `RPC_E_CHANGED_MODE`).
            let handle = std::thread::Builder::new()
                .name("caliber-explorer-sta".to_string())
                .spawn(move || reveal_in_sta_thread(&clean_path))
                .map_err(|err| {
                    AppError::internal(ErrorCode::Internal, "Failed to launch File Explorer task.")
                        .with_detail(err.to_string())
                })?;

            handle.join().map_err(|_| {
                AppError::internal(
                    ErrorCode::Internal,
                    "File Explorer helper thread terminated unexpectedly.",
                )
            })?
        }
    }

    fn reveal_in_sta_thread(clean_path: &str) -> Result<(), AppError> {
        let _com = ComGuard::init_apartment()?;
        let wide = to_wide_null(clean_path);

        // SAFETY: `wide` is a valid NUL-terminated UTF-16 path. `ILCreateFromPathW` returns
        // either null or an owned PIDL that `PidlGuard` frees with `ILFree`.
        let raw_pidl = unsafe { ILCreateFromPathW(PCWSTR(wide.as_ptr())) };
        if raw_pidl.is_null() {
            return Err(AppError::internal(
                ErrorCode::Internal,
                "Failed to locate executable in Windows File Explorer.",
            )
            .with_detail(clean_path.to_string()));
        }
        let pidl = PidlGuard(raw_pidl);

        // SAFETY: `pidl.0` is a valid non-null PIDL pointing to an existing file on an STA thread.
        // Passing `apidl = None` opens the parent folder and selects that exact item.
        unsafe { SHOpenFolderAndSelectItems(pidl.0.cast_const(), None, 0) }.map_err(|err| {
            AppError::internal(ErrorCode::Internal, "Failed to open File Explorer")
                .with_detail(err.to_string())
        })?;
        Ok(())
    }

    fn open_and_pin_for_mutation(
        platform: &Win32ProcessesPlatform,
        pid: u32,
        access: PROCESS_ACCESS_RIGHTS,
        verb: &str,
        validator: &mut dyn FnMut(&PinnedProcessIdentity) -> Result<(), AppError>,
    ) -> Result<Option<(HandleGuard, PinnedProcessIdentity)>, AppError> {
        // SAFETY: `OpenProcess` takes plain integer arguments and returns an owned HANDLE on success.
        let handle = match unsafe { OpenProcess(access, false, pid) } {
            Ok(h) => HandleGuard(h),
            Err(err) if err.code() == ERROR_ACCESS_DENIED.to_hresult() => {
                let denied_err = map_win32_process_err(pid, verb, err);
                let Some(inspected) = platform.inspect_process(pid)? else {
                    return Ok(None);
                };
                let inspected_ct = inspected
                    .creation_time
                    .as_deref()
                    .and_then(|s| s.parse::<u64>().ok());
                let is_self_descendant =
                    is_parent_chain_self_descendant(pid, inspected.parent_pid, inspected_ct);
                let identity = PinnedProcessIdentity {
                    pid,
                    name: inspected.name,
                    exe_path: inspected.exe_path,
                    creation_time: inspected.creation_time,
                    is_self_descendant,
                };
                // Validate first so protected processes return `ProtectedProcess` and
                // recycled PIDs return `ProcessNotFound`, returning `PermissionDenied`
                // only for unprotected identity-matched elevated targets.
                validator(&identity)?;
                return Err(denied_err);
            }
            Err(err) => return Err(map_win32_process_err(pid, verb, err)),
        };

        let exe_path = query_process_image_path(handle.0);
        let creation_u64 = query_process_times(handle.0).and_then(|(ct, _)| ct);
        let name = match exe_path.as_deref().and_then(file_name_from_path) {
            Some(file_name) => file_name,
            None => find_toolhelp_entry(pid)?
                .map(|entry| entry.name)
                .unwrap_or_else(|| format!("PID {pid}")),
        };
        let is_self_descendant = is_handle_self_descendant(pid, handle.0, creation_u64);

        let identity = PinnedProcessIdentity {
            pid,
            name,
            exe_path,
            creation_time: creation_u64.map(|v| v.to_string()),
            is_self_descendant,
        };
        validator(&identity)?;

        Ok(Some((handle, identity)))
    }

    fn open_single_inspection_handle(pid: u32) -> InspectionOpenResult<HandleGuard> {
        let full_access =
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SET_INFORMATION | PROCESS_TERMINATE;
        resolve_inspection_open(
            || {
                // SAFETY: `OpenProcess` takes plain integer arguments and returns an owned HANDLE on success.
                unsafe { OpenProcess(full_access, false, pid) }
                    .map(HandleGuard)
                    .map_err(|err| err.code().0)
            },
            || {
                // SAFETY: Read-only fallback handle open for Standard User inspection.
                unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }
                    .map(HandleGuard)
                    .map_err(|err| err.code().0)
            },
        )
    }

    pub(crate) fn enumerate_toolhelp_processes() -> Result<Vec<ToolhelpEntry>, AppError> {
        // SAFETY: `CreateToolhelp32Snapshot` with `TH32CS_SNAPPROCESS` takes no pointers and
        // returns an owned snapshot HANDLE wrapped immediately in `HandleGuard`.
        let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }.map_err(|err| {
            AppError::internal(
                ErrorCode::Internal,
                "Failed to enumerate Windows processes.",
            )
            .with_detail(err.to_string())
        })?;
        let snap_guard = HandleGuard(snap);

        let mut entry = PROCESSENTRY32W {
            dwSize: u32::try_from(size_of::<PROCESSENTRY32W>()).unwrap_or(0),
            ..Default::default()
        };

        // SAFETY: `snap_guard.0` is a valid ToolHelp snapshot and `entry.dwSize` matches `size_of::<PROCESSENTRY32W>()`.
        if let Err(err) = unsafe { Process32FirstW(snap_guard.0, &mut entry) } {
            if err.code() == ERROR_NO_MORE_FILES.to_hresult() {
                return Ok(Vec::new());
            }
            return Err(AppError::internal(
                ErrorCode::Internal,
                "Failed to read Windows process list.",
            )
            .with_detail(err.to_string()));
        }

        let mut results = Vec::with_capacity(256);
        loop {
            results.push(parse_toolhelp_entry(&entry));
            // SAFETY: `snap_guard.0` and `entry` remain valid for iterating the snapshot.
            if unsafe { Process32NextW(snap_guard.0, &mut entry) }.is_err() {
                break;
            }
        }

        Ok(results)
    }

    fn find_toolhelp_entry(target_pid: u32) -> Result<Option<ToolhelpEntry>, AppError> {
        // SAFETY: `CreateToolhelp32Snapshot` returns an owned HANDLE wrapped in `HandleGuard`.
        let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }.map_err(|err| {
            AppError::internal(ErrorCode::Internal, "Failed to inspect Windows process.")
                .with_detail(err.to_string())
        })?;
        let snap_guard = HandleGuard(snap);

        let mut entry = PROCESSENTRY32W {
            dwSize: u32::try_from(size_of::<PROCESSENTRY32W>()).unwrap_or(0),
            ..Default::default()
        };

        // SAFETY: `snap_guard.0` is valid and `entry.dwSize` is initialized.
        if let Err(err) = unsafe { Process32FirstW(snap_guard.0, &mut entry) } {
            if err.code() == ERROR_NO_MORE_FILES.to_hresult() {
                return Ok(None);
            }
            return Err(AppError::internal(
                ErrorCode::Internal,
                "Failed to inspect Windows process.",
            )
            .with_detail(err.to_string()));
        }

        loop {
            if entry.th32ProcessID == target_pid {
                return Ok(Some(parse_toolhelp_entry(&entry)));
            }
            // SAFETY: `snap_guard.0` and `entry` remain valid for iterating the snapshot.
            if unsafe { Process32NextW(snap_guard.0, &mut entry) }.is_err() {
                break;
            }
        }

        Ok(None)
    }

    fn parse_toolhelp_entry(entry: &PROCESSENTRY32W) -> ToolhelpEntry {
        let pid = entry.th32ProcessID;
        let parent_pid = if entry.th32ParentProcessID == 0 || entry.th32ParentProcessID == pid {
            None
        } else {
            Some(entry.th32ParentProcessID)
        };
        let end = entry
            .szExeFile
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(entry.szExeFile.len());
        let raw_name = String::from_utf16_lossy(&entry.szExeFile[..end]);
        let trimmed = raw_name.trim();
        let name = if pid == 0
            && (trimmed.is_empty() || trimmed.eq_ignore_ascii_case("[System Process]"))
        {
            "System Idle Process".to_string()
        } else if pid == 4 && trimmed.is_empty() {
            "System".to_string()
        } else if trimmed.is_empty() {
            format!("PID {pid}")
        } else {
            trimmed.to_string()
        };

        ToolhelpEntry {
            pid,
            parent_pid,
            name,
        }
    }

    fn filetime_to_u64(ft: FILETIME) -> u64 {
        (u64::from(ft.dwHighDateTime) << 32) | u64::from(ft.dwLowDateTime)
    }

    pub(crate) fn query_system_time_100ns() -> Option<u64> {
        let mut idle = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        // SAFETY: All three out-pointers reference valid stack `FILETIME` structs.
        unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) }.ok()?;
        // In Win32 `GetSystemTimes`, `kernel` already includes `idle`.
        Some(filetime_to_u64(kernel).saturating_add(filetime_to_u64(user)))
    }

    pub(crate) fn query_process_times(handle: HANDLE) -> Option<(Option<u64>, u64)> {
        let mut creation = FILETIME::default();
        let mut exit = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        // SAFETY: `handle` is a valid process handle and all four out-pointers are valid stack structs.
        unsafe { GetProcessTimes(handle, &mut creation, &mut exit, &mut kernel, &mut user) }
            .ok()?;
        let creation_raw = filetime_to_u64(creation);
        let creation_time = (creation_raw != 0).then_some(creation_raw);
        let proc_100ns = filetime_to_u64(kernel).saturating_add(filetime_to_u64(user));
        Some((creation_time, proc_100ns))
    }

    pub(crate) fn query_process_io_bytes(handle: HANDLE) -> Option<u64> {
        let mut counters = IO_COUNTERS::default();
        // SAFETY: `handle` is a valid process handle with `PROCESS_QUERY_LIMITED_INFORMATION`,
        // and `counters` is a valid writable stack `IO_COUNTERS` struct.
        unsafe { GetProcessIoCounters(handle, &mut counters) }.ok()?;
        Some(
            counters
                .ReadTransferCount
                .saturating_add(counters.WriteTransferCount),
        )
    }

    pub(crate) fn query_process_memory_kb(handle: HANDLE) -> u32 {
        let mut counters = PROCESS_MEMORY_COUNTERS {
            cb: u32::try_from(size_of::<PROCESS_MEMORY_COUNTERS>()).unwrap_or(0),
            ..Default::default()
        };
        // SAFETY: `handle` is a valid process handle with `PROCESS_QUERY_LIMITED_INFORMATION`,
        // and `counters.cb` matches `size_of::<PROCESS_MEMORY_COUNTERS>()`.
        let ok = unsafe { K32GetProcessMemoryInfo(handle, &mut counters, counters.cb) };
        if ok.as_bool() {
            u32::try_from(counters.WorkingSetSize / 1024).unwrap_or(u32::MAX)
        } else {
            0
        }
    }

    fn query_process_image_path(handle: HANDLE) -> Option<String> {
        let mut cap: usize = 512;
        loop {
            let mut buf = vec![0_u16; cap];
            let mut size = u32::try_from(buf.len()).unwrap_or(u32::MAX);
            // SAFETY: `handle` is a valid process handle with `PROCESS_QUERY_LIMITED_INFORMATION`;
            // `buf` is writable for `size` UTF-16 code units.
            match unsafe {
                QueryFullProcessImageNameW(
                    handle,
                    PROCESS_NAME_WIN32,
                    PWSTR(buf.as_mut_ptr()),
                    &mut size,
                )
            } {
                Ok(()) => {
                    let len = (size as usize).min(buf.len());
                    if len == 0 {
                        return None;
                    }
                    let raw_path = String::from_utf16_lossy(&buf[..len]);
                    let cleaned = strip_verbatim_prefix(Path::new(&raw_path));
                    return (!cleaned.is_empty()).then_some(cleaned);
                }
                Err(err) if err.code() == ERROR_INSUFFICIENT_BUFFER.to_hresult() => {
                    if cap >= MAX_IMAGE_PATH_CHARS {
                        return None;
                    }
                    cap = cap.saturating_mul(2).min(MAX_IMAGE_PATH_CHARS);
                }
                Err(_) => return None,
            }
        }
    }

    fn query_process_command_line(handle: HANDLE) -> Option<String> {
        let mut return_len: u32 = 0;
        // SAFETY: `handle` is a valid process handle with `PROCESS_QUERY_LIMITED_INFORMATION`;
        // passing a null buffer of length 0 probes the required byte size into `return_len`.
        let probe_status = unsafe {
            NtQueryInformationProcess(
                handle,
                ProcessCommandLineInformation,
                std::ptr::null_mut(),
                0,
                &mut return_len,
            )
        };
        if probe_status != STATUS_INFO_LENGTH_MISMATCH
            && probe_status != STATUS_BUFFER_OVERFLOW
            && probe_status != STATUS_BUFFER_TOO_SMALL
        {
            return None;
        }

        let mut required_bytes = return_len as usize;
        if required_bytes < size_of::<UNICODE_STRING>() || required_bytes > MAX_CMDLINE_BYTES {
            return None;
        }

        for _ in 0..2 {
            let word_len = required_bytes.div_ceil(size_of::<u64>());
            let mut buf = vec![0_u64; word_len];
            let buf_bytes = word_len.saturating_mul(size_of::<u64>());
            let buf_bytes_u32 = u32::try_from(buf_bytes).ok()?;
            let mut actual_len: u32 = 0;

            // SAFETY: `buf` is 8-byte aligned (satisfying `UNICODE_STRING` alignment) and writable
            // for `buf_bytes_u32` bytes; `actual_len` receives the populated byte length.
            let status = unsafe {
                NtQueryInformationProcess(
                    handle,
                    ProcessCommandLineInformation,
                    buf.as_mut_ptr().cast::<c_void>(),
                    buf_bytes_u32,
                    &mut actual_len,
                )
            };

            if status == STATUS_INFO_LENGTH_MISMATCH
                || status == STATUS_BUFFER_OVERFLOW
                || status == STATUS_BUFFER_TOO_SMALL
            {
                let next_bytes = actual_len as usize;
                if next_bytes < size_of::<UNICODE_STRING>() || next_bytes > MAX_CMDLINE_BYTES {
                    return None;
                }
                required_bytes = next_bytes;
                continue;
            }

            if status.0 < 0 {
                return None;
            }

            let ret_len = (actual_len as usize).min(buf_bytes);
            return decode_command_line_unicode_string(&buf, ret_len);
        }

        None
    }

    fn decode_command_line_unicode_string(buf: &[u64], ret_len: usize) -> Option<String> {
        let buf_bytes = buf.len().saturating_mul(size_of::<u64>());
        let effective_len = ret_len.min(buf_bytes);
        if effective_len < size_of::<UNICODE_STRING>() {
            return None;
        }

        // SAFETY: `buf` is 8-byte aligned (>= `align_of::<UNICODE_STRING>()`) and
        // `effective_len >= size_of::<UNICODE_STRING>()`, so reading the header is valid.
        let header = unsafe { *buf.as_ptr().cast::<UNICODE_STRING>() };
        let data_ptr = header.Buffer.0;
        if data_ptr.is_null() {
            return None;
        }

        let byte_len = usize::from(header.Length);
        if byte_len == 0 || !byte_len.is_multiple_of(2) {
            return None;
        }

        let base_addr = buf.as_ptr() as usize;
        let end_addr = base_addr.checked_add(effective_len)?;
        let data_addr = data_ptr as usize;
        let data_end = data_addr.checked_add(byte_len)?;
        if data_addr < base_addr || data_end > end_addr {
            return None;
        }
        if !data_addr.is_multiple_of(align_of::<u16>()) {
            return None;
        }

        let offset_bytes = data_addr - base_addr;
        let u16_count = byte_len / 2;
        // SAFETY: `data_addr..data_end` is fully within `buf[..effective_len]`, 2-byte aligned,
        // and has an even byte length. Deriving the pointer from `buf.as_ptr()` preserves provenance.
        let units = unsafe {
            let byte_ptr = buf.as_ptr().cast::<u8>().add(offset_bytes);
            std::slice::from_raw_parts(byte_ptr.cast::<u16>(), u16_count)
        };

        let decoded = String::from_utf16_lossy(units);
        let trimmed = decoded.trim_end_matches('\0').trim();
        (!trimmed.is_empty()).then(|| trimmed.to_string())
    }

    fn query_process_parent_pid(handle: HANDLE, pid: u32) -> Option<u32> {
        let mut pbi = PROCESS_BASIC_INFORMATION::default();
        let mut ret_len: u32 = 0;
        let pbi_size = u32::try_from(size_of::<PROCESS_BASIC_INFORMATION>()).ok()?;
        // SAFETY: `handle` is a valid process handle with `PROCESS_QUERY_LIMITED_INFORMATION`,
        // and `pbi` is a valid aligned `PROCESS_BASIC_INFORMATION` out-buffer of `pbi_size` bytes.
        let status = unsafe {
            NtQueryInformationProcess(
                handle,
                ProcessBasicInformation,
                (&mut pbi as *mut PROCESS_BASIC_INFORMATION).cast::<c_void>(),
                pbi_size,
                &mut ret_len,
            )
        };
        if status.0 < 0 {
            return None;
        }
        let parent = u32::try_from(pbi.InheritedFromUniqueProcessId).ok()?;
        if parent == 0 || parent == pid {
            None
        } else {
            Some(parent)
        }
    }

    fn is_handle_self_descendant(
        target_pid: u32,
        target_handle: HANDLE,
        target_creation_time: Option<u64>,
    ) -> bool {
        let parent_pid = query_process_parent_pid(target_handle, target_pid);
        is_parent_chain_self_descendant(target_pid, parent_pid, target_creation_time)
    }

    fn is_parent_chain_self_descendant(
        target_pid: u32,
        initial_parent_pid: Option<u32>,
        target_creation_time: Option<u64>,
    ) -> bool {
        let self_pid = std::process::id();
        // SAFETY: `GetCurrentProcess` returns a pseudo-handle that does not need to be closed.
        let current_handle = unsafe { GetCurrentProcess() };
        let self_creation_time = query_process_times(current_handle).and_then(|(ct, _)| ct);

        let mut visited = [0_u32; MAX_PARENT_CHAIN_DEPTH + 1];
        visited[0] = target_pid;

        let mut child_creation_time = target_creation_time;
        let mut next_parent = initial_parent_pid;

        for visited_len in 1..=MAX_PARENT_CHAIN_DEPTH {
            let Some(parent_pid) = next_parent else {
                return false;
            };
            if parent_pid == 0 {
                return false;
            }
            if parent_pid == self_pid {
                return match (self_creation_time, child_creation_time) {
                    (Some(self_ct), Some(child_ct)) => self_ct <= child_ct,
                    // Fail closed if child_creation_time (or self_creation_time) is unavailable.
                    _ => true,
                };
            }
            if visited[..visited_len].contains(&parent_pid) {
                return false;
            }
            visited[visited_len] = parent_pid;

            // SAFETY: Read-only handle open to inspect ancestor creation time and parent PID.
            let Ok(raw_handle) =
                (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, parent_pid) })
            else {
                return false;
            };
            let parent_handle = HandleGuard(raw_handle);
            let parent_creation_time = query_process_times(parent_handle.0).and_then(|(ct, _)| ct);

            // Enforce ancestor.creation_time <= child.creation_time to reject recycled parent PIDs.
            if let (Some(parent_ct), Some(child_ct)) = (parent_creation_time, child_creation_time)
                && parent_ct > child_ct
            {
                return false;
            }

            next_parent = query_process_parent_pid(parent_handle.0, parent_pid);
            child_creation_time = parent_creation_time;
        }

        false
    }

    fn file_name_from_path(path: &str) -> Option<String> {
        let name = path.rsplit(['\\', '/']).next()?.trim();
        (!name.is_empty()).then(|| name.to_string())
    }

    fn map_win32_process_err(pid: u32, verb: &str, err: windows::core::Error) -> AppError {
        let code = err.code();
        if code == ERROR_ACCESS_DENIED.to_hresult() {
            AppError::permission(format!(
                "Access denied while trying to {verb} process (PID {pid}). It may require administrator privileges."
            ))
            .with_detail(err.to_string())
        } else if code == ERROR_INVALID_PARAMETER.to_hresult() {
            AppError::user(
                ErrorCode::ProcessNotFound,
                format!("Process (PID {pid}) is no longer running."),
            )
            .with_detail(err.to_string())
        } else {
            AppError::internal(
                ErrorCode::Internal,
                format!("Failed to {verb} process (PID {pid})."),
            )
            .with_detail(err.to_string())
        }
    }

    fn to_win32_priority(priority: ProcessPriority) -> PROCESS_CREATION_FLAGS {
        match priority {
            ProcessPriority::Idle => IDLE_PRIORITY_CLASS,
            ProcessPriority::BelowNormal => BELOW_NORMAL_PRIORITY_CLASS,
            ProcessPriority::Normal => NORMAL_PRIORITY_CLASS,
            ProcessPriority::AboveNormal => ABOVE_NORMAL_PRIORITY_CLASS,
            ProcessPriority::High => HIGH_PRIORITY_CLASS,
        }
    }

    fn from_win32_priority(raw: u32) -> Option<ProcessPriority> {
        if raw == IDLE_PRIORITY_CLASS.0 {
            Some(ProcessPriority::Idle)
        } else if raw == BELOW_NORMAL_PRIORITY_CLASS.0 {
            Some(ProcessPriority::BelowNormal)
        } else if raw == NORMAL_PRIORITY_CLASS.0 {
            Some(ProcessPriority::Normal)
        } else if raw == ABOVE_NORMAL_PRIORITY_CLASS.0 {
            Some(ProcessPriority::AboveNormal)
        } else if raw == HIGH_PRIORITY_CLASS.0 {
            Some(ProcessPriority::High)
        } else {
            None
        }
    }

    fn collect_mib_table<Row, Fetch, Parse>(
        scratch: &mut Vec<u32>,
        header_offset: usize,
        label: &str,
        mut fetch: Fetch,
        mut parse_row: Parse,
        out: &mut Vec<RawPortBinding>,
    ) -> Result<(), AppError>
    where
        Fetch: FnMut(Option<*mut c_void>, *mut u32) -> u32,
        Parse: FnMut(Row) -> Option<RawPortBinding>,
    {
        let mut size: u32 = if scratch.is_empty() {
            let mut probe_size: u32 = 0;
            let initial = fetch(None, &mut probe_size);
            if initial == ERROR_NO_MORE_ITEMS.0 || probe_size == 0 {
                return Ok(());
            }
            if initial != ERROR_INSUFFICIENT_BUFFER.0 && initial != NO_ERROR.0 {
                return Err(AppError::internal(
                    ErrorCode::Internal,
                    format!("Failed to size Windows {label} table"),
                )
                .with_detail(format!("win32_error={initial}")));
            }
            probe_size
        } else {
            u32::try_from(scratch.len().saturating_mul(size_of::<u32>())).unwrap_or(u32::MAX)
        };

        for _ in 0..MAX_TABLE_RETRIES {
            let word_len = (size as usize).div_ceil(size_of::<u32>()).max(1);
            if scratch.len() < word_len {
                scratch.resize(word_len, 0);
            }
            scratch[0] = 0;
            let buf_bytes = scratch.len().saturating_mul(size_of::<u32>());
            let mut actual_size = u32::try_from(buf_bytes).unwrap_or(u32::MAX);
            let status = fetch(
                Some(scratch.as_mut_ptr().cast::<c_void>()),
                &mut actual_size,
            );

            if status == ERROR_NO_MORE_ITEMS.0 {
                return Ok(());
            }
            if status == ERROR_INSUFFICIENT_BUFFER.0 {
                size = actual_size.saturating_add(1024);
                continue;
            }
            if status != NO_ERROR.0 {
                return Err(AppError::internal(
                    ErrorCode::Internal,
                    format!("Failed to query Windows {label} table"),
                )
                .with_detail(format!("win32_error={status}")));
            }

            let written_bytes = (actual_size as usize).min(buf_bytes);
            if written_bytes < size_of::<u32>() {
                return Ok(());
            }

            let count = scratch[0] as usize;
            let required = header_offset.saturating_add(count.saturating_mul(size_of::<Row>()));
            if required > written_bytes {
                size = u32::try_from(required.saturating_add(1024)).unwrap_or(u32::MAX);
                continue;
            }

            let base = scratch.as_ptr().cast::<u8>();
            for i in 0..count {
                let offset = header_offset + i * size_of::<Row>();
                // SAFETY: `required <= written_bytes <= buf_bytes`, so `base.add(offset)` has at
                // least `size_of::<Row>()` valid bytes; `read_unaligned` avoids alignment assumptions.
                let row = unsafe { std::ptr::read_unaligned(base.add(offset).cast::<Row>()) };
                if let Some(binding) = parse_row(row) {
                    out.push(binding);
                }
            }
            return Ok(());
        }

        Err(AppError::unavailable(format!(
            "Windows {label} table changed too rapidly while reading; please retry."
        )))
    }
}

#[cfg(windows)]
pub use win32_impl::Win32ProcessesPlatform;

#[cfg(windows)]
pub(crate) use win32_impl::{
    enumerate_toolhelp_processes, query_process_memory_kb, query_process_times,
    query_system_time_100ns,
};

#[cfg(not(windows))]
pub struct Win32ProcessesPlatform;

#[cfg(not(windows))]
impl Win32ProcessesPlatform {
    pub fn new() -> Self {
        Self
    }
}

#[cfg(not(windows))]
impl Default for Win32ProcessesPlatform {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(not(windows))]
impl ProcessesPlatform for Win32ProcessesPlatform {
    fn list_processes(&self) -> Result<RawProcessBatch, AppError> {
        Err(AppError::unavailable("Process inspection requires Windows"))
    }

    fn inspect_process(&self, _pid: u32) -> Result<Option<RawProcessInfo>, AppError> {
        Err(AppError::unavailable("Process inspection requires Windows"))
    }

    fn list_port_bindings(&self) -> Result<Vec<RawPortBinding>, AppError> {
        Err(AppError::unavailable("Port inspection requires Windows"))
    }

    fn terminate_process_verified(
        &self,
        _pid: u32,
        _validator: &mut dyn FnMut(&PinnedProcessIdentity) -> Result<(), AppError>,
    ) -> Result<String, AppError> {
        Err(AppError::unavailable(
            "Process termination requires Windows",
        ))
    }

    fn request_close_verified(
        &self,
        _pid: u32,
        _validator: &mut dyn FnMut(&PinnedProcessIdentity) -> Result<(), AppError>,
    ) -> Result<String, AppError> {
        Err(AppError::unavailable("Closing apps requires Windows"))
    }

    fn is_process_running(
        &self,
        _pid: u32,
        _expected_creation_time: Option<&str>,
    ) -> Result<bool, AppError> {
        Err(AppError::unavailable("Process inspection requires Windows"))
    }

    fn set_process_priority_verified(
        &self,
        _pid: u32,
        _priority: ProcessPriority,
        _validator: &mut dyn FnMut(&PinnedProcessIdentity) -> Result<(), AppError>,
    ) -> Result<(String, Option<ProcessPriority>), AppError> {
        Err(AppError::unavailable(
            "Priority adjustment requires Windows",
        ))
    }

    fn tame_process_verified(
        &self,
        _pid: u32,
        _validator: &mut dyn FnMut(&PinnedProcessIdentity) -> Result<(), AppError>,
    ) -> Result<TameApplyOutcome, AppError> {
        Err(AppError::unavailable(
            "Efficiency mode taming requires Windows",
        ))
    }

    fn untame_process_verified(
        &self,
        _pid: u32,
        _resolve_restore: &mut dyn FnMut(
            &PinnedProcessIdentity,
        ) -> Result<UntameRestoreSpec, AppError>,
    ) -> Result<UntameOutcome, AppError> {
        Err(AppError::unavailable(
            "Efficiency mode restore requires Windows",
        ))
    }

    fn query_file_locks(&self, file_paths: &[String]) -> Result<Vec<RawLockHolder>, AppError> {
        crate::core::platform::restart_manager::query_file_locks(file_paths)
    }

    fn pick_lock_target_path(
        &self,
        pick_folder: bool,
        parent_hwnd: Option<isize>,
    ) -> Result<Option<String>, AppError> {
        crate::core::platform::file_dialog::pick_path_dialog(pick_folder, parent_hwnd)
    }

    fn reveal_path_in_explorer(&self, _path: &Path) -> Result<(), AppError> {
        Err(AppError::unavailable("File Explorer requires Windows"))
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    #[test]
    fn should_restore_priority_on_untame_honors_manual_override() {
        assert!(should_restore_priority_on_untame(Some(
            ProcessPriority::Idle
        )));
        assert!(!should_restore_priority_on_untame(Some(
            ProcessPriority::BelowNormal
        )));
        assert!(!should_restore_priority_on_untame(Some(
            ProcessPriority::Normal
        )));
        assert!(!should_restore_priority_on_untame(Some(
            ProcessPriority::AboveNormal
        )));
        assert!(!should_restore_priority_on_untame(Some(
            ProcessPriority::High
        )));
        assert!(!should_restore_priority_on_untame(None));
    }

    #[test]
    fn decodes_win32_network_byte_order_ports() {
        let raw_3000 = u32::from(3000_u16.to_be());
        let raw_80 = u32::from(80_u16.to_be());
        let raw_5173 = u32::from(5173_u16.to_be());
        assert_eq!(decode_win32_port(raw_3000), 3000);
        assert_eq!(decode_win32_port(raw_80), 80);
        assert_eq!(decode_win32_port(raw_5173), 5173);
    }

    #[test]
    fn formats_link_local_ipv6_scope_id_and_omits_for_global_or_zero_scope() {
        let link_local = Ipv6Addr::new(0xfe80, 0, 0, 0, 0, 0, 0, 1).octets();
        let raw_scope_12 = 12_u32.to_be();
        assert_eq!(
            format_ipv6_local_addr(link_local, raw_scope_12),
            "fe80::1%12"
        );
        assert_eq!(format_ipv6_local_addr(link_local, 0), "fe80::1");

        let loopback = Ipv6Addr::LOCALHOST.octets();
        assert_eq!(format_ipv6_local_addr(loopback, raw_scope_12), "::1");
    }

    #[test]
    fn strips_windows_verbatim_path_prefixes() {
        assert_eq!(
            strip_verbatim_prefix(&PathBuf::from(r"\\?\C:\Dev\node.exe")),
            r"C:\Dev\node.exe"
        );
        assert_eq!(
            strip_verbatim_prefix(&PathBuf::from(r"\\?\UNC\server\share\app.exe")),
            r"\\server\share\app.exe"
        );
        assert_eq!(
            strip_verbatim_prefix(&PathBuf::from(r"C:\Tools\app.exe")),
            r"C:\Tools\app.exe"
        );
    }

    #[test]
    fn resolve_inspection_open_distinguishes_exited_from_access_denied_and_short_circuits_fallback()
    {
        use std::cell::Cell;

        const HRESULT_ACCESS_DENIED: i32 = 0x8007_0005_u32 as i32;

        #[cfg(windows)]
        {
            use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_INVALID_PARAMETER};
            assert_eq!(
                HRESULT_ERROR_INVALID_PARAMETER,
                ERROR_INVALID_PARAMETER.to_hresult().0
            );
            assert_eq!(HRESULT_ACCESS_DENIED, ERROR_ACCESS_DENIED.to_hresult().0);
        }

        // 1. Full open succeeds -> Opened(handle, true) without invoking fallback.
        let fallback_called = Cell::new(false);
        assert_eq!(
            resolve_inspection_open(
                || Ok(1_u32),
                || {
                    fallback_called.set(true);
                    Ok(2_u32)
                }
            ),
            InspectionOpenResult::Opened(1, true)
        );
        assert!(!fallback_called.get());

        // 2. Full open returns ERROR_INVALID_PARAMETER -> Exited immediately without fallback.
        let fallback_called = Cell::new(false);
        assert_eq!(
            resolve_inspection_open::<u32, _, _>(
                || Err(HRESULT_ERROR_INVALID_PARAMETER),
                || {
                    fallback_called.set(true);
                    Err(HRESULT_ACCESS_DENIED)
                }
            ),
            InspectionOpenResult::Exited
        );
        assert!(
            !fallback_called.get(),
            "fallback OpenProcess must not run when initial open reports ERROR_INVALID_PARAMETER"
        );

        // 3. Full open denied, read-only fallback succeeds -> Opened(handle, false).
        assert_eq!(
            resolve_inspection_open(|| Err(HRESULT_ACCESS_DENIED), || Ok(9_u32)),
            InspectionOpenResult::Opened(9, false)
        );

        // 4. Full open denied, read-only fallback returns ERROR_INVALID_PARAMETER -> Exited.
        assert_eq!(
            resolve_inspection_open::<u32, _, _>(
                || Err(HRESULT_ACCESS_DENIED),
                || Err(HRESULT_ERROR_INVALID_PARAMETER)
            ),
            InspectionOpenResult::Exited
        );

        // 5. Both opens denied -> AccessDenied.
        assert_eq!(
            resolve_inspection_open::<u32, _, _>(
                || Err(HRESULT_ACCESS_DENIED),
                || Err(HRESULT_ACCESS_DENIED)
            ),
            InspectionOpenResult::AccessDenied
        );
    }

    #[cfg(windows)]
    #[test]
    fn running_check_sees_an_exit_even_while_a_handle_keeps_the_pid() {
        let platform = Win32ProcessesPlatform::new();
        let self_pid = std::process::id();
        let created = platform.inspect_process(self_pid).unwrap().unwrap();
        let created = created.creation_time.as_deref();
        assert!(platform.is_process_running(self_pid, created).unwrap());
        assert!(!platform.is_process_running(self_pid, Some("1")).unwrap());

        // `child` holds a handle, so Windows keeps the PID of the exited process reserved.
        let mut child = std::process::Command::new("cmd.exe")
            .args(["/d", "/c", "exit 0"])
            .spawn()
            .unwrap();
        child.wait().unwrap();
        assert!(!platform.is_process_running(child.id(), None).unwrap());
    }

    #[cfg(windows)]
    #[test]
    fn win32_platform_collects_self_degrades_kernel_pids_and_lists_ports() {
        let platform = Win32ProcessesPlatform::new();
        let self_pid = std::process::id();

        // Two consecutive ticks exercise baseline recording + cached metadata lookup.
        let first = platform.list_processes().unwrap();
        let second = platform.list_processes().unwrap();
        let self_proc = second.processes.iter().find(|p| p.pid == self_pid).unwrap();
        assert!(self_proc.exe_path.is_some());
        assert!(self_proc.creation_time.is_some());
        assert!(self_proc.command_line.is_some());
        assert!(!self_proc.access_limited);
        assert!(first.processes.iter().any(|p| p.pid == self_pid));

        // PID 4 (System) must degrade cleanly without failing list_processes or inspect_process.
        if let Some(system_proc) = second.processes.iter().find(|p| p.pid == 4) {
            assert_eq!(system_proc.name, "System");
            assert!(system_proc.access_limited);
            assert!(system_proc.exe_path.is_none());
            assert!(system_proc.creation_time.is_none());
            assert!(system_proc.priority.is_none());
            assert_eq!(system_proc.io_bytes_per_sec, 0.0);
        }

        let inspected_self = platform.inspect_process(self_pid).unwrap().unwrap();
        assert_eq!(inspected_self.pid, self_pid);
        assert_eq!(inspected_self.creation_time, self_proc.creation_time);
        assert!(inspected_self.exe_path.is_some());

        let inspected_sys = platform.inspect_process(4).unwrap().unwrap();
        assert_eq!(inspected_sys.name, "System");
        assert!(inspected_sys.access_limited);
        assert!(inspected_sys.creation_time.is_none());
        assert!(inspected_sys.exe_path.is_none());
        assert!(inspected_sys.priority.is_none());

        // IP table collection succeeds on cold and warm scratch buffer, and reset_cache clears cleanly.
        let _ports_cold = platform.list_port_bindings().unwrap();
        let _ports_warm = platform.list_port_bindings().unwrap();
        platform.reset_cache();
        let _ports_after_reset = platform.list_port_bindings().unwrap();
    }
}
