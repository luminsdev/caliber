//! Isolated Win32 Toolhelp and process-sampling FFI adapter for startup boot-tax measurement.

#![allow(
    unsafe_code,
    reason = "Isolated Win32 Toolhelp and process-query FFI adapter for hygiene boot-tax sampling"
)]

use std::collections::HashSet;
use std::mem::size_of;
use std::path::Path;
use std::sync::Mutex;

use windows::Win32::Foundation::{
    CloseHandle, ERROR_INSUFFICIENT_BUFFER, ERROR_INVALID_PARAMETER, ERROR_NO_MORE_FILES, FILETIME,
    HANDLE,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows::Win32::System::Threading::{
    GetProcessTimes, GetSystemTimes, OpenProcess, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::core::PWSTR;

use crate::core::error::{AppError, ErrorCode};
use crate::core::platform::cpu_tracker::{CpuDeltaTracker, CpuTickContext, ProcessCacheKey};
use crate::core::platform::strip_verbatim_prefix;

use super::{RawStartupProcess, RawStartupProcessBatch, StartupProcessReader};

const MAX_IMAGE_PATH_CHARS: usize = 32_768;

struct HandleGuard(HANDLE);

impl Drop for HandleGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: `self.0` was opened via `OpenProcess` or `CreateToolhelp32Snapshot`
            // and is closed once on drop.
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

fn filetime_to_u64(ft: FILETIME) -> u64 {
    (u64::from(ft.dwHighDateTime) << 32) | u64::from(ft.dwLowDateTime)
}

fn query_system_time_100ns() -> Option<u64> {
    let mut idle = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    // SAFETY: All three out-pointers reference valid stack `FILETIME` structs.
    unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) }.ok()?;
    Some(filetime_to_u64(kernel).saturating_add(filetime_to_u64(user)))
}

fn query_process_times(handle: HANDLE) -> Option<(Option<u64>, u64)> {
    let mut creation = FILETIME::default();
    let mut exit = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    // SAFETY: `handle` is a valid process handle and all four out-pointers are valid stack structs.
    unsafe { GetProcessTimes(handle, &mut creation, &mut exit, &mut kernel, &mut user) }.ok()?;
    let creation_raw = filetime_to_u64(creation);
    let creation_time = (creation_raw != 0).then_some(creation_raw);
    let proc_100ns = filetime_to_u64(kernel).saturating_add(filetime_to_u64(user));
    Some((creation_time, proc_100ns))
}

fn query_process_memory_kb(handle: HANDLE) -> Option<u32> {
    let mut counters = PROCESS_MEMORY_COUNTERS {
        cb: u32::try_from(size_of::<PROCESS_MEMORY_COUNTERS>()).unwrap_or(0),
        ..Default::default()
    };
    // SAFETY: `handle` is a valid process handle with `PROCESS_QUERY_LIMITED_INFORMATION`,
    // and `counters.cb` matches `size_of::<PROCESS_MEMORY_COUNTERS>()`.
    let ok = unsafe { K32GetProcessMemoryInfo(handle, &mut counters, counters.cb) };
    ok.as_bool()
        .then(|| u32::try_from(counters.WorkingSetSize / 1024).unwrap_or(u32::MAX))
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

pub struct Win32StartupProcessReader {
    cpu_tracker: Mutex<CpuDeltaTracker>,
    reset_gen: std::sync::atomic::AtomicU64,
}

impl Win32StartupProcessReader {
    pub fn new() -> Self {
        Self {
            cpu_tracker: Mutex::new(CpuDeltaTracker::default()),
            reset_gen: std::sync::atomic::AtomicU64::new(0),
        }
    }
}

struct RawSampledStartupEntry {
    pid: u32,
    parent_pid: Option<u32>,
    name: String,
    exe_path: Option<String>,
    memory_kb: u32,
    access_limited: bool,
    cpu_sample: Option<(ProcessCacheKey, u64)>,
}

impl Default for Win32StartupProcessReader {
    fn default() -> Self {
        Self::new()
    }
}

impl StartupProcessReader for Win32StartupProcessReader {
    fn sample_processes(&self) -> Result<RawStartupProcessBatch, AppError> {
        use std::sync::atomic::Ordering;

        let start_gen = self.reset_gen.load(Ordering::Acquire);
        // SAFETY: `CreateToolhelp32Snapshot` with `TH32CS_SNAPPROCESS` takes no pointers
        // and returns an owned snapshot HANDLE wrapped immediately in `HandleGuard`.
        let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }.map_err(|err| {
            AppError::internal(
                ErrorCode::Internal,
                "Failed to enumerate running startup processes.",
            )
            .with_detail(err.to_string())
        })?;
        let snap_guard = HandleGuard(snap);

        let mut entry = PROCESSENTRY32W {
            dwSize: u32::try_from(size_of::<PROCESSENTRY32W>()).unwrap_or(0),
            ..Default::default()
        };

        let mut toolhelp_entries: Vec<(u32, Option<u32>, String)> = Vec::with_capacity(256);
        // SAFETY: `snap_guard.0` is a valid ToolHelp snapshot and `entry.dwSize` is initialized.
        match unsafe { Process32FirstW(snap_guard.0, &mut entry) } {
            Ok(()) => loop {
                let pid = entry.th32ProcessID;
                let parent_pid =
                    if entry.th32ParentProcessID == 0 || entry.th32ParentProcessID == pid {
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
                let name = if pid == 4 && trimmed.is_empty() {
                    "System".to_string()
                } else if trimmed.is_empty() {
                    format!("PID {pid}")
                } else {
                    trimmed.to_string()
                };
                toolhelp_entries.push((pid, parent_pid, name));

                // SAFETY: `snap_guard.0` and `entry` remain valid for iterating the snapshot.
                if unsafe { Process32NextW(snap_guard.0, &mut entry) }.is_err() {
                    break;
                }
            },
            Err(err) if err.code() == ERROR_NO_MORE_FILES.to_hresult() => {}
            Err(err) => {
                return Err(AppError::internal(
                    ErrorCode::Internal,
                    "Failed to read running startup processes.",
                )
                .with_detail(err.to_string()));
            }
        }
        drop(snap_guard);

        // Execute all Win32 per-PID syscalls outside `cpu_tracker` lock so `reset()`
        // on Hygiene disable never blocks behind process enumeration.
        let sys_time = query_system_time_100ns();
        let mut raw_entries = Vec::with_capacity(toolhelp_entries.len());

        for (pid, parent_pid, name) in toolhelp_entries {
            if pid == 0 {
                continue;
            }
            if pid == 4 {
                raw_entries.push(RawSampledStartupEntry {
                    pid,
                    parent_pid,
                    name,
                    exe_path: None,
                    memory_kb: 0,
                    access_limited: true,
                    cpu_sample: None,
                });
                continue;
            }

            // SAFETY: `OpenProcess` takes plain integer arguments and returns an owned HANDLE on success.
            let handle = match unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }
            {
                Ok(h) => HandleGuard(h),
                Err(err) if err.code() == ERROR_INVALID_PARAMETER.to_hresult() => {
                    continue;
                }
                Err(_) => {
                    raw_entries.push(RawSampledStartupEntry {
                        pid,
                        parent_pid,
                        name,
                        exe_path: None,
                        memory_kb: 0,
                        access_limited: true,
                        cpu_sample: None,
                    });
                    continue;
                }
            };

            let exe_path = query_process_image_path(handle.0);
            let times = query_process_times(handle.0);
            let memory_opt = query_process_memory_kb(handle.0);
            drop(handle);

            let cpu_sample = match times {
                Some((Some(ct), proc_100ns)) => Some((
                    ProcessCacheKey {
                        pid,
                        creation_time: ct,
                    },
                    proc_100ns,
                )),
                _ => None,
            };
            let access_limited = exe_path.is_none() || memory_opt.is_none();

            raw_entries.push(RawSampledStartupEntry {
                pid,
                parent_pid,
                name,
                exe_path,
                memory_kb: memory_opt.unwrap_or(0),
                access_limited,
                cpu_sample,
            });
        }

        let mut tracker = self.cpu_tracker.lock().unwrap_or_else(|poisoned| {
            tracing::warn!("Hygiene startup CPU tracker lock poisoned; recovering");
            poisoned.into_inner()
        });
        if self.reset_gen.load(Ordering::Acquire) != start_gen {
            let processes = raw_entries
                .into_iter()
                .map(|item| RawStartupProcess {
                    pid: item.pid,
                    parent_pid: item.parent_pid,
                    name: item.name,
                    creation_time: item.cpu_sample.map(|(key, _)| key.creation_time),
                    exe_path: item.exe_path,
                    cpu_tenths: 0,
                    memory_kb: item.memory_kb,
                    access_limited: item.access_limited,
                })
                .collect();
            return Ok(RawStartupProcessBatch {
                cpu_ready: false,
                processes,
            });
        }

        let tick = match sys_time {
            Some(sys_100ns) => tracker.begin_tick(sys_100ns),
            None => CpuTickContext::ZeroDelta,
        };

        let mut live_keys: HashSet<ProcessCacheKey> = HashSet::with_capacity(raw_entries.len());
        let mut processes = Vec::with_capacity(raw_entries.len());
        for item in raw_entries {
            let cpu_tenths = match item.cpu_sample {
                Some((key, proc_100ns)) => {
                    live_keys.insert(key);
                    tracker.sample_process(&tick, key, proc_100ns)
                }
                None => 0,
            };
            processes.push(RawStartupProcess {
                pid: item.pid,
                parent_pid: item.parent_pid,
                name: item.name,
                creation_time: item.cpu_sample.map(|(key, _)| key.creation_time),
                exe_path: item.exe_path,
                cpu_tenths,
                memory_kb: item.memory_kb,
                access_limited: item.access_limited,
            });
        }

        tracker.prune(&live_keys);
        let cpu_ready = tracker.is_cpu_ready();

        Ok(RawStartupProcessBatch {
            cpu_ready,
            processes,
        })
    }

    fn reset(&self) {
        use std::sync::atomic::Ordering;

        let mut tracker = self
            .cpu_tracker
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        tracker.clear();
        self.reset_gen.fetch_add(1, Ordering::Release);
    }
}
