//! Isolated Win32 Process & IP Helper Port Table adapter.
//!
//! All `unsafe` Win32 FFI calls for the `processes` module reside exclusively in
//! this file behind the pure-Rust [`ProcessesPlatform`] trait.

#![allow(unsafe_code)]

use std::path::Path;

use crate::core::error::AppError;
use crate::modules::processes::types::{ProcessPriority, TransportProtocol};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawProcessInfo {
    pub pid: u32,
    pub parent_pid: Option<u32>,
    pub name: String,
    pub exe_path: Option<String>,
    pub command_line: Option<String>,
    pub cpu_tenths: u16,
    pub memory_kb: u32,
    pub priority: Option<ProcessPriority>,
    pub access_limited: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawPortBinding {
    pub protocol: TransportProtocol,
    pub local_addr: String,
    pub local_port: u16,
    pub state: String,
    pub pid: u32,
}

pub trait ProcessesPlatform: Send + Sync {
    fn list_processes(&self) -> Result<Vec<RawProcessInfo>, AppError>;
    fn list_port_bindings(&self) -> Result<Vec<RawPortBinding>, AppError>;
    fn terminate_process(&self, pid: u32) -> Result<(), AppError>;
    fn set_process_priority(&self, pid: u32, priority: ProcessPriority) -> Result<(), AppError>;
    fn reveal_path_in_explorer(&self, path: &Path) -> Result<(), AppError>;
    fn reset_cache(&self) {}
}

/// Decodes a Win32 MIB port value (network byte order stored in the low 16 bits).
pub fn decode_win32_port(raw_port: u32) -> u16 {
    u16::from_be((raw_port & 0xFFFF) as u16)
}

/// Strips Windows extended-length verbatim path prefix (`\\?\`) for Explorer compatibility.
pub fn strip_verbatim_prefix(path: &Path) -> String {
    let raw = path.to_string_lossy();
    if let Some(unc) = raw.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{unc}")
    } else if let Some(stripped) = raw.strip_prefix(r"\\?\") {
        stripped.to_string()
    } else {
        raw.into_owned()
    }
}

#[cfg(windows)]
mod win32_impl {
    use std::ffi::{OsStr, c_void};
    use std::mem::size_of;
    use std::net::{Ipv4Addr, Ipv6Addr};
    use std::os::windows::ffi::OsStrExt;
    use std::sync::Mutex;

    use sysinfo::{CpuRefreshKind, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
    use windows::Win32::Foundation::{
        CloseHandle, ERROR_ACCESS_DENIED, ERROR_INSUFFICIENT_BUFFER, ERROR_INVALID_PARAMETER,
        ERROR_NO_MORE_ITEMS, HANDLE, NO_ERROR, RPC_E_CHANGED_MODE,
    };
    use windows::Win32::NetworkManagement::IpHelper::{
        GetExtendedTcpTable, GetExtendedUdpTable, MIB_TCP_STATE_LISTEN, MIB_TCP6ROW_OWNER_PID,
        MIB_TCP6TABLE_OWNER_PID, MIB_TCPROW_OWNER_PID, MIB_TCPTABLE_OWNER_PID,
        MIB_UDP6ROW_OWNER_PID, MIB_UDP6TABLE_OWNER_PID, MIB_UDPROW_OWNER_PID,
        MIB_UDPTABLE_OWNER_PID, TCP_TABLE_OWNER_PID_LISTENER, UDP_TABLE_OWNER_PID,
    };
    use windows::Win32::Networking::WinSock::{AF_INET, AF_INET6};
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
    use windows::Win32::System::Threading::{
        ABOVE_NORMAL_PRIORITY_CLASS, BELOW_NORMAL_PRIORITY_CLASS, GetPriorityClass,
        HIGH_PRIORITY_CLASS, IDLE_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS, OpenProcess,
        PROCESS_CREATION_FLAGS, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_INFORMATION,
        PROCESS_TERMINATE, SetPriorityClass, TerminateProcess,
    };
    use windows::Win32::UI::Shell::Common::ITEMIDLIST;
    use windows::Win32::UI::Shell::{ILCreateFromPathW, ILFree, SHOpenFolderAndSelectItems};
    use windows::core::PCWSTR;

    use crate::core::error::ErrorCode;

    use super::*;

    const MAX_TABLE_RETRIES: usize = 4;

    struct HandleGuard(HANDLE);

    impl Drop for HandleGuard {
        fn drop(&mut self) {
            if !self.0.is_invalid() {
                // SAFETY: `self.0` was opened via `OpenProcess` and is closed exactly once on drop.
                unsafe {
                    let _ = CloseHandle(self.0);
                }
            }
        }
    }

    struct ComGuard(bool);

    impl ComGuard {
        fn init_apartment() -> Result<Self, AppError> {
            // SAFETY: Standard per-thread COM apartment initialization with null reserved pointer.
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

    pub struct Win32ProcessesPlatform {
        system: Mutex<Option<System>>,
    }

    impl Win32ProcessesPlatform {
        pub fn new() -> Self {
            Self {
                system: Mutex::new(None),
            }
        }
    }

    impl Default for Win32ProcessesPlatform {
        fn default() -> Self {
            Self::new()
        }
    }

    impl ProcessesPlatform for Win32ProcessesPlatform {
        fn list_processes(&self) -> Result<Vec<RawProcessInfo>, AppError> {
            let mut guard = self
                .system
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let system = guard.get_or_insert_with(|| {
                let mut sys = System::new();
                sys.refresh_cpu_list(CpuRefreshKind::nothing());
                sys
            });

            let refresh_kind = ProcessRefreshKind::nothing()
                .with_cpu()
                .with_memory()
                .with_exe(UpdateKind::OnlyIfNotSet)
                .with_cmd(UpdateKind::OnlyIfNotSet);
            system.refresh_processes_specifics(ProcessesToUpdate::All, true, refresh_kind);

            let logical_cpus = system.cpus().len().max(1) as f32;
            let mut results = Vec::with_capacity(system.processes().len());
            for (pid_obj, process) in system.processes() {
                let pid = pid_obj.as_u32();
                let parent_pid = process.parent().map(|p| p.as_u32());
                let name = process.name().to_string_lossy().into_owned();
                let exe_path = process
                    .exe()
                    .map(|p| p.to_string_lossy().into_owned())
                    .filter(|s| !s.is_empty());

                let cmd_parts: Vec<String> = process
                    .cmd()
                    .iter()
                    .map(|part| part.to_string_lossy().into_owned())
                    .filter(|part| !part.is_empty())
                    .collect();
                let command_line = if cmd_parts.is_empty() {
                    None
                } else {
                    Some(cmd_parts.join(" "))
                };

                let normalized_cpu = (process.cpu_usage() / logical_cpus).clamp(0.0, 100.0);
                let cpu_tenths = (normalized_cpu * 10.0).round() as u16;
                let memory_kb = u32::try_from(process.memory() / 1024).unwrap_or(u32::MAX);
                let (priority, access_limited) = query_priority_and_access(pid, exe_path.is_none());

                results.push(RawProcessInfo {
                    pid,
                    parent_pid,
                    name,
                    exe_path,
                    command_line,
                    cpu_tenths,
                    memory_kb,
                    priority,
                    access_limited,
                });
            }

            Ok(results)
        }

        fn reset_cache(&self) {
            let mut guard = self
                .system
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            *guard = None;
        }

        fn list_port_bindings(&self) -> Result<Vec<RawPortBinding>, AppError> {
            let mut bindings = Vec::new();
            collect_tcp_v4(&mut bindings)?;
            collect_tcp_v6(&mut bindings)?;
            collect_udp_v4(&mut bindings)?;
            collect_udp_v6(&mut bindings)?;
            Ok(bindings)
        }

        fn terminate_process(&self, pid: u32) -> Result<(), AppError> {
            let handle = open_process_checked(PROCESS_TERMINATE, pid, "terminate")?;
            // SAFETY: `handle.0` is a valid process handle opened with `PROCESS_TERMINATE`.
            unsafe { TerminateProcess(handle.0, 1) }
                .map_err(|err| map_win32_process_err(pid, "terminate", err))
        }

        fn set_process_priority(
            &self,
            pid: u32,
            priority: ProcessPriority,
        ) -> Result<(), AppError> {
            let handle = open_process_checked(PROCESS_SET_INFORMATION, pid, "change priority")?;
            let class = to_win32_priority(priority);
            // SAFETY: `handle.0` is a valid process handle opened with `PROCESS_SET_INFORMATION`.
            unsafe { SetPriorityClass(handle.0, class) }
                .map_err(|err| map_win32_process_err(pid, "change priority", err))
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

            let _com = ComGuard::init_apartment()?;
            let wide: Vec<u16> = OsStr::new(&clean_path)
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();

            // SAFETY: `wide` is a valid null-terminated UTF-16 path. `ILCreateFromPathW` returns
            // either null or an owned PIDL that `PidlGuard` frees with `ILFree`.
            let raw_pidl = unsafe { ILCreateFromPathW(PCWSTR(wide.as_ptr())) };
            if raw_pidl.is_null() {
                return Err(AppError::internal(
                    ErrorCode::Internal,
                    "Failed to locate executable in Windows File Explorer.",
                )
                .with_detail(clean_path));
            }
            let pidl = PidlGuard(raw_pidl);

            // SAFETY: `pidl.0` is a valid non-null PIDL pointing to an existing file.
            // Passing `apidl = None` opens the parent folder and selects that exact item.
            unsafe { SHOpenFolderAndSelectItems(pidl.0.cast_const(), None, 0) }.map_err(|err| {
                AppError::internal(ErrorCode::Internal, "Failed to open File Explorer")
                    .with_detail(err.to_string())
            })?;
            Ok(())
        }
    }

    fn open_process_checked(
        access: windows::Win32::System::Threading::PROCESS_ACCESS_RIGHTS,
        pid: u32,
        verb: &str,
    ) -> Result<HandleGuard, AppError> {
        // SAFETY: `OpenProcess` takes plain integer arguments and returns an owned HANDLE on success.
        let handle = unsafe { OpenProcess(access, false, pid) }
            .map_err(|err| map_win32_process_err(pid, verb, err))?;
        Ok(HandleGuard(handle))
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

    fn query_priority_and_access(pid: u32, missing_exe: bool) -> (Option<ProcessPriority>, bool) {
        if pid == 0 || pid == 4 {
            return (None, true);
        }

        // SAFETY: `OpenProcess` with `PROCESS_QUERY_LIMITED_INFORMATION` is read-only.
        let Ok(handle) = (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) })
        else {
            return (None, true);
        };
        let guard = HandleGuard(handle);

        // SAFETY: `guard.0` is a valid process handle for querying priority class.
        let raw_priority = unsafe { GetPriorityClass(guard.0) };
        let priority = from_win32_priority(raw_priority);

        // Check whether current user has modify permissions (without mutating anything).
        // SAFETY: Opening with `PROCESS_SET_INFORMATION` only checks access rights; handle closes immediately.
        let can_modify = unsafe { OpenProcess(PROCESS_SET_INFORMATION, false, pid) }
            .map(|h| {
                let _ = HandleGuard(h);
                true
            })
            .unwrap_or(false);

        (priority, missing_exe || !can_modify)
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

    fn fetch_ip_table(
        fetch: impl Fn(Option<*mut c_void>, *mut u32) -> u32,
        label: &str,
    ) -> Result<Vec<u32>, AppError> {
        let mut size: u32 = 0;
        let initial = fetch(None, &mut size);
        if initial == ERROR_NO_MORE_ITEMS.0 || size == 0 {
            return Ok(Vec::new());
        }
        if initial != ERROR_INSUFFICIENT_BUFFER.0 && initial != NO_ERROR.0 {
            return Err(AppError::internal(
                ErrorCode::Internal,
                format!("Failed to size Windows {label} table"),
            )
            .with_detail(format!("win32_error={initial}")));
        }

        for _ in 0..MAX_TABLE_RETRIES {
            let word_len = (size as usize).div_ceil(size_of::<u32>()).max(1);
            let mut buffer = vec![0_u32; word_len];
            let mut actual_size = u32::try_from(word_len * size_of::<u32>()).unwrap_or(u32::MAX);
            let status = fetch(Some(buffer.as_mut_ptr().cast::<c_void>()), &mut actual_size);
            if status == NO_ERROR.0 {
                return Ok(buffer);
            }
            if status == ERROR_NO_MORE_ITEMS.0 {
                return Ok(Vec::new());
            }
            if status == ERROR_INSUFFICIENT_BUFFER.0 {
                size = actual_size.saturating_add(1024);
                continue;
            }
            return Err(AppError::internal(
                ErrorCode::Internal,
                format!("Failed to query Windows {label} table"),
            )
            .with_detail(format!("win32_error={status}")));
        }

        Err(AppError::unavailable(format!(
            "Windows {label} table changed too rapidly while reading; please retry."
        )))
    }

    fn collect_tcp_v4(out: &mut Vec<RawPortBinding>) -> Result<(), AppError> {
        let buf = fetch_ip_table(
            |ptr, size| {
                // SAFETY: `GetExtendedTcpTable` writes at most `*size` bytes into `ptr` when `Some`.
                unsafe {
                    GetExtendedTcpTable(
                        ptr,
                        size,
                        true,
                        u32::from(AF_INET.0),
                        TCP_TABLE_OWNER_PID_LISTENER,
                        0,
                    )
                }
            },
            "TCP IPv4",
        )?;
        if buf.is_empty() {
            return Ok(());
        }

        let byte_len = buf.len() * size_of::<u32>();
        if byte_len < size_of::<u32>() {
            return Ok(());
        }

        let base = buf.as_ptr().cast::<u8>();
        let header_offset = std::mem::offset_of!(MIB_TCPTABLE_OWNER_PID, table);
        let count = buf[0] as usize;
        let required =
            header_offset.saturating_add(count.saturating_mul(size_of::<MIB_TCPROW_OWNER_PID>()));
        if required > byte_len {
            return Ok(());
        }

        for i in 0..count {
            let offset = header_offset + i * size_of::<MIB_TCPROW_OWNER_PID>();
            // SAFETY: Bounds were verified against `byte_len` above; `read_unaligned` avoids alignment assumptions.
            let row = unsafe {
                std::ptr::read_unaligned(base.add(offset).cast::<MIB_TCPROW_OWNER_PID>())
            };
            if row.dwState != MIB_TCP_STATE_LISTEN.0 as u32 {
                continue;
            }
            let addr = Ipv4Addr::from(row.dwLocalAddr.to_ne_bytes()).to_string();
            out.push(RawPortBinding {
                protocol: TransportProtocol::Tcp,
                local_addr: addr,
                local_port: decode_win32_port(row.dwLocalPort),
                state: "LISTEN".to_string(),
                pid: row.dwOwningPid,
            });
        }
        Ok(())
    }

    fn collect_tcp_v6(out: &mut Vec<RawPortBinding>) -> Result<(), AppError> {
        let buf = fetch_ip_table(
            |ptr, size| {
                // SAFETY: `GetExtendedTcpTable` writes at most `*size` bytes into `ptr` when `Some`.
                unsafe {
                    GetExtendedTcpTable(
                        ptr,
                        size,
                        true,
                        u32::from(AF_INET6.0),
                        TCP_TABLE_OWNER_PID_LISTENER,
                        0,
                    )
                }
            },
            "TCP IPv6",
        )?;
        if buf.is_empty() {
            return Ok(());
        }

        let byte_len = buf.len() * size_of::<u32>();
        let base = buf.as_ptr().cast::<u8>();
        let header_offset = std::mem::offset_of!(MIB_TCP6TABLE_OWNER_PID, table);
        let count = buf[0] as usize;
        let required =
            header_offset.saturating_add(count.saturating_mul(size_of::<MIB_TCP6ROW_OWNER_PID>()));
        if required > byte_len {
            return Ok(());
        }

        for i in 0..count {
            let offset = header_offset + i * size_of::<MIB_TCP6ROW_OWNER_PID>();
            // SAFETY: Bounds verified against `byte_len` above.
            let row = unsafe {
                std::ptr::read_unaligned(base.add(offset).cast::<MIB_TCP6ROW_OWNER_PID>())
            };
            if row.dwState != MIB_TCP_STATE_LISTEN.0 as u32 {
                continue;
            }
            let addr = Ipv6Addr::from(row.ucLocalAddr).to_string();
            out.push(RawPortBinding {
                protocol: TransportProtocol::Tcp,
                local_addr: addr,
                local_port: decode_win32_port(row.dwLocalPort),
                state: "LISTEN".to_string(),
                pid: row.dwOwningPid,
            });
        }
        Ok(())
    }

    fn collect_udp_v4(out: &mut Vec<RawPortBinding>) -> Result<(), AppError> {
        let buf = fetch_ip_table(
            |ptr, size| {
                // SAFETY: `GetExtendedUdpTable` writes at most `*size` bytes into `ptr` when `Some`.
                unsafe {
                    GetExtendedUdpTable(
                        ptr,
                        size,
                        true,
                        u32::from(AF_INET.0),
                        UDP_TABLE_OWNER_PID,
                        0,
                    )
                }
            },
            "UDP IPv4",
        )?;
        if buf.is_empty() {
            return Ok(());
        }

        let byte_len = buf.len() * size_of::<u32>();
        let base = buf.as_ptr().cast::<u8>();
        let header_offset = std::mem::offset_of!(MIB_UDPTABLE_OWNER_PID, table);
        let count = buf[0] as usize;
        let required =
            header_offset.saturating_add(count.saturating_mul(size_of::<MIB_UDPROW_OWNER_PID>()));
        if required > byte_len {
            return Ok(());
        }

        for i in 0..count {
            let offset = header_offset + i * size_of::<MIB_UDPROW_OWNER_PID>();
            // SAFETY: Bounds verified against `byte_len` above.
            let row = unsafe {
                std::ptr::read_unaligned(base.add(offset).cast::<MIB_UDPROW_OWNER_PID>())
            };
            let addr = Ipv4Addr::from(row.dwLocalAddr.to_ne_bytes()).to_string();
            out.push(RawPortBinding {
                protocol: TransportProtocol::Udp,
                local_addr: addr,
                local_port: decode_win32_port(row.dwLocalPort),
                state: "BOUND".to_string(),
                pid: row.dwOwningPid,
            });
        }
        Ok(())
    }

    fn collect_udp_v6(out: &mut Vec<RawPortBinding>) -> Result<(), AppError> {
        let buf = fetch_ip_table(
            |ptr, size| {
                // SAFETY: `GetExtendedUdpTable` writes at most `*size` bytes into `ptr` when `Some`.
                unsafe {
                    GetExtendedUdpTable(
                        ptr,
                        size,
                        true,
                        u32::from(AF_INET6.0),
                        UDP_TABLE_OWNER_PID,
                        0,
                    )
                }
            },
            "UDP IPv6",
        )?;
        if buf.is_empty() {
            return Ok(());
        }

        let byte_len = buf.len() * size_of::<u32>();
        let base = buf.as_ptr().cast::<u8>();
        let header_offset = std::mem::offset_of!(MIB_UDP6TABLE_OWNER_PID, table);
        let count = buf[0] as usize;
        let required =
            header_offset.saturating_add(count.saturating_mul(size_of::<MIB_UDP6ROW_OWNER_PID>()));
        if required > byte_len {
            return Ok(());
        }

        for i in 0..count {
            let offset = header_offset + i * size_of::<MIB_UDP6ROW_OWNER_PID>();
            // SAFETY: Bounds verified against `byte_len` above.
            let row = unsafe {
                std::ptr::read_unaligned(base.add(offset).cast::<MIB_UDP6ROW_OWNER_PID>())
            };
            let addr = Ipv6Addr::from(row.ucLocalAddr).to_string();
            out.push(RawPortBinding {
                protocol: TransportProtocol::Udp,
                local_addr: addr,
                local_port: decode_win32_port(row.dwLocalPort),
                state: "BOUND".to_string(),
                pid: row.dwOwningPid,
            });
        }
        Ok(())
    }
}

#[cfg(windows)]
pub use win32_impl::Win32ProcessesPlatform;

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
    fn list_processes(&self) -> Result<Vec<RawProcessInfo>, AppError> {
        Err(AppError::unavailable("Process inspection requires Windows"))
    }

    fn list_port_bindings(&self) -> Result<Vec<RawPortBinding>, AppError> {
        Err(AppError::unavailable("Port inspection requires Windows"))
    }

    fn terminate_process(&self, _pid: u32) -> Result<(), AppError> {
        Err(AppError::unavailable(
            "Process termination requires Windows",
        ))
    }

    fn set_process_priority(&self, _pid: u32, _priority: ProcessPriority) -> Result<(), AppError> {
        Err(AppError::unavailable(
            "Priority adjustment requires Windows",
        ))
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
    fn decodes_win32_network_byte_order_ports() {
        // Port 3000 = 0x0BB8 -> network bytes [0x0B, 0xB8] -> u16::from_be(0xB80B) = 3000 on LE?
        // Verify round-trip using explicit big-endian conversion matching Windows DWORD layout.
        let raw_3000 = u32::from(3000_u16.to_be());
        let raw_80 = u32::from(80_u16.to_be());
        let raw_5173 = u32::from(5173_u16.to_be());
        assert_eq!(decode_win32_port(raw_3000), 3000);
        assert_eq!(decode_win32_port(raw_80), 80);
        assert_eq!(decode_win32_port(raw_5173), 5173);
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
}
