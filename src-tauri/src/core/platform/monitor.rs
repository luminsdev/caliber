//! Isolated Win32 OS adapters for the `monitor` module.
//!
//! All `unsafe` Win32 FFI for shared memory, PDH counters, monotonic ticks,
//! and ETW session control resides exclusively in this file behind safe,
//! mockable Rust traits.

#![allow(
    unsafe_code,
    reason = "Isolated Win32 shared memory, PDH, and telemetry FFI adapter for monitor"
)]

use std::path::PathBuf;

use thiserror::Error;

use crate::core::error::{AppError, ErrorCode};

/// Upper bound (16 MiB) on any single shared memory read to prevent
/// untrusted headers from triggering unbounded allocations or mappings.
pub const MAX_SHARED_MEMORY_BYTES: usize = 16 * 1024 * 1024;

/// Maximum number of ACPI thermal zone instances expanded from PDH wildcards.
#[cfg(any(windows, test))]
const MAX_ACPI_THERMAL_ZONES: usize = 16;

/// Maximum UTF-16 code units (including NUL terminator) in an ETW session logger name buffer.
#[cfg(any(windows, test))]
const MAX_ETW_LOGGER_NAME_UNITS: usize = 128;

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum SharedMemoryError {
    #[error("shared memory mapping not found")]
    NotFound,
    #[error("shared memory is marked as no longer in use by its owner")]
    Inactive,
    #[error("access denied opening shared memory mapping")]
    AccessDenied,
    #[error("invalid shared memory layout: {0}")]
    InvalidLayout(String),
    #[error("shared memory OS error: {0}")]
    OsError(String),
}

/// Validates requested header and total mapping lengths against safe bounds.
pub fn validate_shared_memory_bounds(
    header_len: usize,
    required_len: usize,
) -> Result<usize, SharedMemoryError> {
    if header_len == 0 {
        return Err(SharedMemoryError::InvalidLayout(
            "shared memory header length must be greater than zero".to_string(),
        ));
    }
    if header_len > MAX_SHARED_MEMORY_BYTES {
        return Err(SharedMemoryError::InvalidLayout(format!(
            "shared memory header length ({header_len}) exceeds maximum allowed ({MAX_SHARED_MEMORY_BYTES} bytes)"
        )));
    }
    if required_len == 0 {
        return Err(SharedMemoryError::InvalidLayout(
            "shared memory required length must be greater than zero".to_string(),
        ));
    }
    if required_len < header_len {
        return Err(SharedMemoryError::InvalidLayout(format!(
            "shared memory required length ({required_len}) is smaller than header length ({header_len})"
        )));
    }
    if required_len > MAX_SHARED_MEMORY_BYTES {
        return Err(SharedMemoryError::InvalidLayout(format!(
            "shared memory required length ({required_len}) exceeds maximum allowed ({MAX_SHARED_MEMORY_BYTES} bytes)"
        )));
    }
    Ok(required_len)
}

/// Decodes a Windows `REG_MULTI_SZ` / PDH multi-string UTF-16 buffer (double-NUL terminated)
/// into individual strings, stopping at the first empty entry and capping at `max_items`.
#[cfg(any(windows, test))]
fn decode_multi_sz(buf: &[u16], max_items: usize) -> Vec<String> {
    let mut items = Vec::new();
    for segment in buf.split(|&unit| unit == 0) {
        if segment.is_empty() {
            break;
        }
        items.push(String::from_utf16_lossy(segment));
        if items.len() >= max_items {
            break;
        }
    }
    items
}

/// Extracts the parenthesized instance name from an expanded PDH counter path
/// (e.g., `\Thermal Zone Information(\_TZ.THRM)\Temperature` -> `\_TZ.THRM`).
#[cfg(any(windows, test))]
fn extract_pdh_instance_name(counter_path: &str) -> String {
    if let (Some(open), Some(close)) = (counter_path.find('('), counter_path.rfind(')'))
        && open + 1 < close
    {
        return counter_path[open + 1..close].to_string();
    }
    counter_path.to_string()
}

/// Validates and encodes an ETW session name into a NUL-terminated UTF-16 buffer
/// fitting within `MAX_ETW_LOGGER_NAME_UNITS` (127 UTF-16 code units + NUL).
#[cfg(any(windows, test))]
fn encode_etw_session_name(session_name: &str) -> Result<Vec<u16>, AppError> {
    if session_name.is_empty() || session_name.contains('\0') {
        return Err(AppError::user(
            ErrorCode::InvalidInput,
            "ETW session name must be non-empty and contain no NUL characters",
        ));
    }
    let wide = crate::core::platform::to_wide_null(session_name);
    if wide.len() > MAX_ETW_LOGGER_NAME_UNITS {
        return Err(AppError::user(
            ErrorCode::InvalidInput,
            format!(
                "ETW session name exceeds maximum length of {} UTF-16 code units",
                MAX_ETW_LOGGER_NAME_UNITS - 1
            ),
        ));
    }
    Ok(wide)
}

pub trait SharedMemoryReader: Send + Sync {
    fn read_bounded(
        &self,
        name: &str,
        header_len: usize,
        compute_len: &dyn Fn(&[u8]) -> Result<usize, SharedMemoryError>,
    ) -> Result<Vec<u8>, SharedMemoryError>;

    /// Reads a validated shared-memory payload into a caller-owned reusable `scratch` buffer.
    ///
    /// Implementations that override this method avoid per-tick heap allocations (and
    /// Windows `VirtualAlloc`/`VirtualFree` churn on multi-megabyte mappings like RTSS).
    fn read_bounded_into(
        &self,
        name: &str,
        header_len: usize,
        compute_len: &dyn Fn(&[u8]) -> Result<usize, SharedMemoryError>,
        scratch: &mut Vec<u8>,
    ) -> Result<(), SharedMemoryError> {
        let bytes = self.read_bounded(name, header_len, compute_len)?;
        scratch.clear();
        scratch.extend_from_slice(&bytes);
        Ok(())
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct Win32SharedMemoryReader;

pub trait CpuFrequencyReader: Send {
    fn refresh_performance_percent(&mut self) -> Option<f64>;
}

/// Reads the power that the whole processor draws, from the Windows energy meter.
pub trait CpuPowerReader: Send {
    fn read_package_milliwatts(&mut self) -> Option<f64>;
}

/// Reads the power state that Windows last recorded for a device, without waking the device.
pub trait DevicePowerReader: Send {
    /// `None` when Windows does not report a state.
    fn is_asleep(&self) -> Option<bool>;
}

#[derive(Debug, Clone, PartialEq)]
pub struct AcpiZoneReading {
    pub instance_name: String,
    pub celsius: f32,
}

pub trait AcpiThermalReader: Send {
    fn read_zones(&mut self) -> Vec<AcpiZoneReading>;
}

pub trait EtwSessionController: Send + Sync {
    fn stop_session(&self, session_name: &str) -> Result<(), AppError>;
}

#[derive(Debug, Default, Clone, Copy)]
pub struct Win32EtwSessionController;

/// Read-only lookup for a running process's canonical executable path by PID.
pub trait ProcessImagePathReader: Send + Sync {
    fn executable_path(&self, pid: u32) -> Option<PathBuf>;
}

#[derive(Debug, Default, Clone, Copy)]
pub struct Win32ProcessImagePathReader;

/// Lightweight per-process CPU and working-set usage row for on-demand Monitor attribution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawProcessUsage {
    pub pid: u32,
    pub parent_pid: Option<u32>,
    pub name: String,
    /// `FILETIME` ticks, or `None` when the process cannot be opened.
    pub creation_time: Option<u64>,
    pub cpu_tenths: u16,
    pub memory_kb: u32,
}

/// Snapshot batch emitted by [`ProcessUsageReader::sample_usage`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawProcessUsageBatch {
    /// `false` on a cold baseline tick (or after a stale gap > 10s) where two
    /// distinct system timestamps were not yet available for CPU delta computation.
    pub cpu_ready: bool,
    pub processes: Vec<RawProcessUsage>,
}

/// Read-only on-demand process CPU/memory usage sampler used by `Monitor`.
pub trait ProcessUsageReader: Send + Sync {
    fn sample_usage(&self) -> Result<RawProcessUsageBatch, AppError>;
    fn reset(&self);
}

/// Raw page-based Windows system memory performance counters returned by `K32GetPerformanceInfo`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RawSystemMemoryPerformance {
    pub page_size_bytes: u64,
    pub commit_total_pages: u64,
    pub commit_limit_pages: u64,
    pub commit_peak_pages: u64,
    pub system_cache_pages: u64,
}

/// Read-only system virtual-memory commit and system-cache reader.
pub trait MemoryPerformanceReader: Send + Sync {
    fn read_memory_performance(&self) -> Option<RawSystemMemoryPerformance>;
}

#[derive(Debug, Default, Clone, Copy)]
pub struct Win32MemoryPerformanceReader;

#[cfg(windows)]
mod win32_impl {
    use std::collections::HashSet;
    use std::mem::size_of;
    use std::path::Path;
    use std::ptr;
    use std::sync::Mutex;

    use windows::Win32::Devices::DeviceAndDriverInstallation::{
        CM_DEVNODE_STATUS_FLAGS, CM_DRP_ADDRESS, CM_DRP_BUSNUMBER, CM_DRP_DEVICE_POWER_DATA,
        CM_DRP_DEVICEDESC, CM_DRP_DRIVER, CM_GETIDLIST_FILTER_CLASS, CM_GETIDLIST_FILTER_PRESENT,
        CM_Get_DevNode_Registry_PropertyW, CM_Get_DevNode_Status, CM_Get_Device_ID_List_SizeW,
        CM_Get_Device_ID_ListW, CM_LOCATE_DEVNODE_NORMAL, CM_Locate_DevNodeW, CM_PROB, CR_SUCCESS,
        DN_STARTED,
    };
    use windows::Win32::Foundation::{
        CloseHandle, ERROR_ACCESS_DENIED, ERROR_FILE_NOT_FOUND, ERROR_INSUFFICIENT_BUFFER,
        ERROR_INVALID_PARAMETER, ERROR_SUCCESS, ERROR_WMI_INSTANCE_NOT_FOUND, GetLastError, HANDLE,
    };
    use windows::Win32::System::Diagnostics::Etw::{
        CONTROLTRACE_HANDLE, ControlTraceW, EVENT_TRACE_CONTROL_STOP, EVENT_TRACE_PROPERTIES,
        WNODE_FLAG_TRACED_GUID,
    };
    use windows::Win32::System::Memory::{
        FILE_MAP_READ, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile, OpenFileMappingW, UnmapViewOfFile,
    };
    use windows::Win32::System::Performance::{
        PDH_CSTATUS_NEW_DATA, PDH_CSTATUS_VALID_DATA, PDH_FMT_COUNTERVALUE, PDH_FMT_DOUBLE,
        PDH_HCOUNTER, PDH_HQUERY, PDH_MORE_DATA, PdhAddCounterW, PdhAddEnglishCounterW,
        PdhCloseQuery, PdhCollectQueryData, PdhExpandWildCardPathW, PdhGetFormattedCounterValue,
        PdhOpenQueryW,
    };
    use windows::Win32::System::Power::{
        CM_POWER_DATA, DEVICE_POWER_STATE, PowerDeviceD3, PowerDeviceUnspecified,
    };
    use windows::Win32::System::ProcessStatus::{K32GetPerformanceInfo, PERFORMANCE_INFORMATION};
    use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_QWORD, RegGetValueW};
    use windows::Win32::System::SystemInformation::GetTickCount;
    use windows::Win32::System::Threading::{
        OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
        QueryFullProcessImageNameW,
    };
    use windows::core::{PCWSTR, PWSTR, w};

    use super::*;
    use crate::core::platform::cpu_tracker::{CpuDeltaTracker, CpuTickContext, ProcessCacheKey};
    use crate::core::platform::processes::{
        enumerate_toolhelp_processes, query_process_memory_kb, query_process_times,
        query_system_time_100ns,
    };
    use crate::core::platform::{strip_verbatim_prefix, to_wide_null};

    const CPU_PERFORMANCE_COUNTER_PATH: &str =
        r"\Processor Information(_Total)\% Processor Performance";
    const ACPI_THERMAL_WILDCARD_PATH: &str = r"\Thermal Zone Information(*)\Temperature";
    /// Dual-socket workstations have two processor packages.
    const MAX_CPU_PACKAGES: u32 = 2;
    const MAX_EXPANDED_PATH_UTF16_LEN: u32 = 65_536;
    const MAX_IMAGE_PATH_UTF16_LEN: usize = 32_768;

    struct MappingHandleGuard(HANDLE);

    impl Drop for MappingHandleGuard {
        fn drop(&mut self) {
            if !self.0.is_invalid() {
                // SAFETY: `self.0` is an owned file-mapping handle returned by `OpenFileMappingW`
                // and is closed exactly once when this guard drops.
                unsafe {
                    let _ = CloseHandle(self.0);
                }
                self.0 = HANDLE::default();
            }
        }
    }

    struct MappedViewGuard(MEMORY_MAPPED_VIEW_ADDRESS);

    impl Drop for MappedViewGuard {
        fn drop(&mut self) {
            if !self.0.Value.is_null() {
                // SAFETY: `self.0` was returned by a successful `MapViewOfFile` call and is
                // unmapped exactly once when this guard drops.
                unsafe {
                    let _ = UnmapViewOfFile(self.0);
                }
                self.0.Value = ptr::null_mut();
            }
        }
    }

    impl SharedMemoryReader for Win32SharedMemoryReader {
        fn read_bounded(
            &self,
            name: &str,
            header_len: usize,
            compute_len: &dyn Fn(&[u8]) -> Result<usize, SharedMemoryError>,
        ) -> Result<Vec<u8>, SharedMemoryError> {
            let mut result = Vec::new();
            self.read_bounded_into(name, header_len, compute_len, &mut result)?;
            Ok(result)
        }

        fn read_bounded_into(
            &self,
            name: &str,
            header_len: usize,
            compute_len: &dyn Fn(&[u8]) -> Result<usize, SharedMemoryError>,
            scratch: &mut Vec<u8>,
        ) -> Result<(), SharedMemoryError> {
            if name.is_empty() || name.contains('\0') {
                return Err(SharedMemoryError::InvalidLayout(
                    "shared memory name must be non-empty and contain no NUL characters"
                        .to_string(),
                ));
            }
            // Validate header_len up front before touching Win32 APIs.
            validate_shared_memory_bounds(header_len, header_len)?;

            let wide_name = to_wide_null(name);

            // SAFETY: `wide_name` is a valid NUL-terminated UTF-16 string; opening with
            // `FILE_MAP_READ` requests read-only access and returns an owned handle wrapped
            // immediately in `MappingHandleGuard`.
            let mapping_handle =
                unsafe { OpenFileMappingW(FILE_MAP_READ.0, false, PCWSTR(wide_name.as_ptr())) }
                    .map_err(|err| {
                        let code = err.code();
                        if code == ERROR_FILE_NOT_FOUND.to_hresult() {
                            SharedMemoryError::NotFound
                        } else if code == ERROR_ACCESS_DENIED.to_hresult() {
                            SharedMemoryError::AccessDenied
                        } else {
                            SharedMemoryError::OsError(err.to_string())
                        }
                    })?;

            if mapping_handle.is_invalid() {
                return Err(SharedMemoryError::OsError(
                    "OpenFileMappingW returned an invalid handle".to_string(),
                ));
            }
            let mapping = MappingHandleGuard(mapping_handle);

            // First read: map only the header into the reusable `scratch` buffer, then unmap.
            {
                // SAFETY: `mapping.0` is a valid read-only file mapping handle, and `header_len`
                // has been validated to be in `1..=MAX_SHARED_MEMORY_BYTES`.
                let header_view =
                    unsafe { MapViewOfFile(mapping.0, FILE_MAP_READ, 0, 0, header_len) };
                if header_view.Value.is_null() {
                    // SAFETY: `GetLastError` reads the calling thread's last Win32 error code.
                    let err = unsafe { GetLastError() };
                    return Err(SharedMemoryError::OsError(format!(
                        "MapViewOfFile(header, {header_len} bytes) failed (win32_error={})",
                        err.0
                    )));
                }
                let _header_guard = MappedViewGuard(header_view);

                scratch.resize(header_len, 0);
                // SAFETY: `header_view.Value` is non-null and mapped for at least `header_len`
                // readable bytes; `scratch` has length `header_len` and does not overlap the mapping.
                unsafe {
                    ptr::copy_nonoverlapping(
                        header_view.Value.cast::<u8>(),
                        scratch.as_mut_ptr(),
                        header_len,
                    );
                }
            }

            let required_len = compute_len(&scratch[..header_len])?;
            let required_len = validate_shared_memory_bounds(header_len, required_len)?;

            // Second read: map the validated exact `required_len` bytes into `scratch`.
            // SAFETY: `mapping.0` is a valid read-only file mapping handle, and `required_len`
            // has been validated to lie in `header_len..=MAX_SHARED_MEMORY_BYTES`.
            let body_view = unsafe { MapViewOfFile(mapping.0, FILE_MAP_READ, 0, 0, required_len) };
            if body_view.Value.is_null() {
                // SAFETY: `GetLastError` reads the calling thread's last Win32 error code.
                let err = unsafe { GetLastError() };
                return Err(SharedMemoryError::OsError(format!(
                    "MapViewOfFile(body, {required_len} bytes) failed (win32_error={})",
                    err.0
                )));
            }
            let _body_guard = MappedViewGuard(body_view);

            scratch.resize(required_len, 0);
            // SAFETY: `body_view.Value` is non-null and mapped for at least `required_len`
            // readable bytes; `scratch` has length `required_len` and does not overlap the mapping.
            unsafe {
                ptr::copy_nonoverlapping(
                    body_view.Value.cast::<u8>(),
                    scratch.as_mut_ptr(),
                    required_len,
                );
            }

            Ok(())
        }
    }

    /// An open PDH query with its counters. Closing the query also frees the counters.
    struct PdhQuery {
        query: PDH_HQUERY,
        counters: Vec<PDH_HCOUNTER>,
    }

    // SAFETY: `PdhQuery` exclusively owns its handles, and its readers use it only through
    // `&mut self`, so the handles are never accessed concurrently.
    unsafe impl Send for PdhQuery {}

    impl PdhQuery {
        fn open() -> Option<Self> {
            let mut query = PDH_HQUERY::default();
            // SAFETY: `PdhOpenQueryW` initializes `query` on `ERROR_SUCCESS`; on success
            // it is immediately placed in `Self` so `Drop` always closes it.
            let status = unsafe { PdhOpenQueryW(PCWSTR::null(), 0, &mut query) };
            (status == ERROR_SUCCESS.0 && !query.is_invalid()).then_some(Self {
                query,
                counters: Vec::new(),
            })
        }

        /// Adds a counter by its English path, which works in every Windows language.
        fn add_english(&mut self, path: &str) -> bool {
            let wide_path = to_wide_null(path);
            let mut counter = PDH_HCOUNTER::default();
            // SAFETY: `self.query` is an open PDH query handle and `wide_path` is a valid
            // NUL-terminated UTF-16 English counter path.
            let status = unsafe {
                PdhAddEnglishCounterW(self.query, PCWSTR(wide_path.as_ptr()), 0, &mut counter)
            };
            self.keep(status, counter)
        }

        /// Adds a counter by a path that `PdhExpandWildCardPathW` returned.
        fn add_expanded(&mut self, path: &str) -> bool {
            let wide_path = to_wide_null(path);
            let mut counter = PDH_HCOUNTER::default();
            // SAFETY: `self.query` is an open PDH query and `wide_path` is a valid
            // NUL-terminated UTF-16 counter path returned by `PdhExpandWildCardPathW`.
            let status =
                unsafe { PdhAddCounterW(self.query, PCWSTR(wide_path.as_ptr()), 0, &mut counter) };
            self.keep(status, counter)
        }

        fn keep(&mut self, status: u32, counter: PDH_HCOUNTER) -> bool {
            let added = status == ERROR_SUCCESS.0 && !counter.is_invalid();
            if added {
                self.counters.push(counter);
            }
            added
        }

        fn collect(&mut self) -> bool {
            // SAFETY: `self.query` is a valid open PDH query owned exclusively by `&mut self`.
            unsafe { PdhCollectQueryData(self.query) == ERROR_SUCCESS.0 }
        }

        /// The last collected value of the counter at `index`, in the order of adding.
        fn value(&self, index: usize) -> Option<f64> {
            let counter = *self.counters.get(index)?;
            let mut value = PDH_FMT_COUNTERVALUE::default();
            // SAFETY: `counter` is attached to `self.query` and `value` is a valid
            // stack-allocated output struct for `PDH_FMT_DOUBLE`.
            let status =
                unsafe { PdhGetFormattedCounterValue(counter, PDH_FMT_DOUBLE, None, &mut value) };
            if status != ERROR_SUCCESS.0
                || (value.CStatus != PDH_CSTATUS_VALID_DATA
                    && value.CStatus != PDH_CSTATUS_NEW_DATA)
            {
                return None;
            }
            // SAFETY: `PdhGetFormattedCounterValue` succeeded with `PDH_FMT_DOUBLE`,
            // initializing the `doubleValue` union variant.
            let number = unsafe { value.Anonymous.doubleValue };
            number.is_finite().then_some(number)
        }
    }

    impl Drop for PdhQuery {
        fn drop(&mut self) {
            // SAFETY: `self.query` is an owned PDH query handle closed exactly once.
            unsafe {
                let _ = PdhCloseQuery(self.query);
            }
        }
    }

    pub struct PdhCpuFrequencyReader(PdhQuery);

    impl PdhCpuFrequencyReader {
        pub fn new() -> Option<Self> {
            let mut query = PdhQuery::open()?;
            // The first sample primes the rate counter, so the next refresh yields a delta.
            (query.add_english(CPU_PERFORMANCE_COUNTER_PATH) && query.collect())
                .then_some(Self(query))
        }
    }

    impl CpuFrequencyReader for PdhCpuFrequencyReader {
        fn refresh_performance_percent(&mut self) -> Option<f64> {
            if !self.0.collect() {
                return None;
            }
            self.0.value(0).filter(|&percent| percent >= 0.0)
        }
    }

    pub struct PdhCpuPowerReader(PdhQuery);

    impl PdhCpuPowerReader {
        /// `None` when Windows has no energy meter for the processor, as in virtual machines.
        pub fn new() -> Option<Self> {
            let mut query = PdhQuery::open()?;
            for package in 0..MAX_CPU_PACKAGES {
                // A package that does not exist is accepted here and reads as invalid later.
                query.add_english(&format!(r"\Energy Meter(RAPL_Package{package}_PKG)\Power"));
            }
            (!query.counters.is_empty() && query.collect()).then_some(Self(query))
        }
    }

    impl CpuPowerReader for PdhCpuPowerReader {
        fn read_package_milliwatts(&mut self) -> Option<f64> {
            if !self.0.collect() {
                return None;
            }
            (0..self.0.counters.len())
                .filter_map(|index| self.0.value(index))
                .reduce(|total, package| total + package)
        }
    }

    /// One display adapter, as the Plug and Play manager knows it. Nothing here asks its driver,
    /// so a sleeping GPU stays asleep.
    pub struct DisplayAdapter {
        device_node: u32,
    }

    impl DisplayAdapter {
        /// The running NVIDIA adapter, or `None` when there is not exactly one.
        pub fn only_nvidia() -> Option<Self> {
            let nvidia: Vec<u16> = r"PCI\VEN_10DE&".encode_utf16().collect();
            let mut running = display_adapter_ids()
                .into_iter()
                .filter(|id| id.starts_with(&nvidia))
                .filter_map(|id| locate_device_node(&id))
                .filter(|&node| is_device_started(node));
            let device_node = running.next()?;
            running.next().is_none().then_some(Self { device_node })
        }

        pub fn at_pci_address(bus: u32, device: u32) -> Option<Self> {
            display_adapter_ids()
                .iter()
                .filter_map(|id| locate_device_node(id))
                .find(|&node| {
                    let property = |id| read_device_dwords(node, id).map(|dwords| dwords[0]);
                    // The address of a PCI device holds its device number in the high word.
                    property(CM_DRP_BUSNUMBER) == Some(bus)
                        && property(CM_DRP_ADDRESS).is_some_and(|address| address >> 16 == device)
                })
                .map(|device_node| Self { device_node })
        }

        pub fn name(&self) -> Option<String> {
            read_device_text(self.device_node, CM_DRP_DEVICEDESC)
        }

        /// The size of the video memory that the driver recorded when it was installed.
        pub fn memory_total_bytes(&self) -> Option<u64> {
            let driver = read_device_text(self.device_node, CM_DRP_DRIVER)?;
            let key = to_wide_null(&format!(r"SYSTEM\CurrentControlSet\Control\Class\{driver}"));
            let mut bytes = 0u64;
            let mut length = u32::try_from(size_of_val(&bytes)).ok()?;
            // SAFETY: `key` is NUL-terminated and outlives the call, `bytes` is a live buffer of
            // `length` bytes, and `length` is a valid in-out pointer.
            let result = unsafe {
                RegGetValueW(
                    HKEY_LOCAL_MACHINE,
                    PCWSTR(key.as_ptr()),
                    w!("HardwareInformation.qwMemorySize"),
                    RRF_RT_QWORD,
                    None,
                    Some((&raw mut bytes).cast()),
                    Some(&raw mut length),
                )
            };
            (result == ERROR_SUCCESS && bytes > 0).then_some(bytes)
        }
    }

    /// The device instance IDs of the display adapters that are present.
    fn display_adapter_ids() -> Vec<Vec<u16>> {
        // The setup class of display adapters (`GUID_DEVCLASS_DISPLAY`).
        let class = w!("{4d36e968-e325-11ce-bfc1-08002be10318}");
        let flags = CM_GETIDLIST_FILTER_CLASS | CM_GETIDLIST_FILTER_PRESENT;
        let mut length = 0u32;
        // SAFETY: `length` is a valid out-pointer and `class` is a NUL-terminated constant.
        if unsafe { CM_Get_Device_ID_List_SizeW(&raw mut length, class, flags) } != CR_SUCCESS {
            return Vec::new();
        }
        let mut ids = vec![0u16; usize::try_from(length).unwrap_or(0)];
        // SAFETY: `ids` is a live buffer and its length is passed along with it.
        if ids.is_empty() || unsafe { CM_Get_Device_ID_ListW(class, &mut ids, flags) } != CR_SUCCESS
        {
            return Vec::new();
        }
        ids.split(|&unit| unit == 0)
            .filter(|id| !id.is_empty())
            .map(<[u16]>::to_vec)
            .collect()
    }

    /// False for an adapter that is disabled or has no working driver.
    fn is_device_started(node: u32) -> bool {
        let mut status = CM_DEVNODE_STATUS_FLAGS(0);
        let mut problem = CM_PROB(0);
        // SAFETY: `status` and `problem` are valid out-pointers.
        let result = unsafe { CM_Get_DevNode_Status(&raw mut status, &raw mut problem, node, 0) };
        result == CR_SUCCESS && status.0 & DN_STARTED.0 != 0
    }

    impl DevicePowerReader for DisplayAdapter {
        fn is_asleep(&self) -> Option<bool> {
            // `CM_POWER_DATA` starts with its size, followed by the most recent power state.
            let state = read_device_dwords(self.device_node, CM_DRP_DEVICE_POWER_DATA)?[1];
            let state = DEVICE_POWER_STATE(i32::try_from(state).ok()?);
            (state != PowerDeviceUnspecified).then_some(state == PowerDeviceD3)
        }
    }

    fn locate_device_node(device_id: &[u16]) -> Option<u32> {
        let device_id: Vec<u16> = device_id.iter().copied().chain([0]).collect();
        let mut node = 0u32;
        // SAFETY: `node` is a valid out-pointer and `device_id` is NUL-terminated and outlives
        // the call.
        let result = unsafe {
            CM_Locate_DevNodeW(
                &raw mut node,
                PCWSTR(device_id.as_ptr()),
                CM_LOCATE_DEVNODE_NORMAL,
            )
        };
        (result == CR_SUCCESS).then_some(node)
    }

    const DEVICE_PROPERTY_DWORDS: usize = size_of::<CM_POWER_DATA>() / size_of::<u32>();

    /// Reads a device property made of 32-bit values. Entries past its end stay zero.
    fn read_device_dwords(node: u32, property: u32) -> Option<[u32; DEVICE_PROPERTY_DWORDS]> {
        let mut dwords = [0u32; DEVICE_PROPERTY_DWORDS];
        let mut length = u32::try_from(size_of_val(&dwords)).ok()?;
        // SAFETY: `dwords` is a live buffer of `length` bytes, every bit pattern is a valid `u32`,
        // and `length` is a valid in-out pointer.
        let result = unsafe {
            CM_Get_DevNode_Registry_PropertyW(
                node,
                property,
                None,
                Some(dwords.as_mut_ptr().cast()),
                &raw mut length,
                0,
            )
        };
        (result == CR_SUCCESS).then_some(dwords)
    }

    /// Reads a device property made of text. `None` when it is missing, empty, or very long.
    fn read_device_text(node: u32, property: u32) -> Option<String> {
        let mut text = [0u16; 256];
        let mut length = u32::try_from(size_of_val(&text)).ok()?;
        // SAFETY: `text` is a live buffer of `length` bytes, every bit pattern is a valid `u16`,
        // and `length` is a valid in-out pointer.
        let result = unsafe {
            CM_Get_DevNode_Registry_PropertyW(
                node,
                property,
                None,
                Some(text.as_mut_ptr().cast()),
                &raw mut length,
                0,
            )
        };
        if result != CR_SUCCESS {
            return None;
        }
        let end = text.iter().position(|&unit| unit == 0)?;
        let text = String::from_utf16_lossy(&text[..end]).trim().to_string();
        (!text.is_empty()).then_some(text)
    }

    pub struct PdhAcpiThermalReader {
        query: PdhQuery,
        zones: Vec<String>,
    }

    impl PdhAcpiThermalReader {
        pub fn new() -> Option<Self> {
            let paths = expand_acpi_thermal_paths()?;
            let mut query = PdhQuery::open()?;
            let zones: Vec<String> = paths
                .iter()
                .filter(|path| query.add_expanded(path))
                .map(|path| extract_pdh_instance_name(path))
                .collect();
            (!zones.is_empty()).then_some(Self { query, zones })
        }
    }

    impl AcpiThermalReader for PdhAcpiThermalReader {
        fn read_zones(&mut self) -> Vec<AcpiZoneReading> {
            if !self.query.collect() {
                return Vec::new();
            }
            self.zones
                .iter()
                .enumerate()
                .filter_map(|(index, instance_name)| {
                    let kelvin = self.query.value(index).filter(|&kelvin| kelvin > 0.0)?;
                    Some(AcpiZoneReading {
                        instance_name: instance_name.clone(),
                        celsius: (kelvin - 273.15) as f32,
                    })
                })
                .collect()
        }
    }

    fn expand_acpi_thermal_paths() -> Option<Vec<String>> {
        let wildcard = to_wide_null(ACPI_THERMAL_WILDCARD_PATH);
        let mut required_chars: u32 = 0;

        // First call: probe required UTF-16 character length for the multi-SZ list.
        // SAFETY: Passing a null output buffer with `required_chars = 0` asks PDH to
        // write the required buffer length into `required_chars`.
        let probe_status = unsafe {
            PdhExpandWildCardPathW(
                PCWSTR::null(),
                PCWSTR(wildcard.as_ptr()),
                None,
                &mut required_chars,
                0,
            )
        };
        if probe_status != PDH_MORE_DATA
            || required_chars == 0
            || required_chars > MAX_EXPANDED_PATH_UTF16_LEN
        {
            return None;
        }

        // Second call (with one retry if thermal zone list grew between probe and fetch).
        for _ in 0..2 {
            let mut buf = vec![0u16; required_chars as usize];
            let mut cap = required_chars;
            // SAFETY: `buf` has capacity `cap` UTF-16 code units and remains valid for the
            // duration of `PdhExpandWildCardPathW`.
            let status = unsafe {
                PdhExpandWildCardPathW(
                    PCWSTR::null(),
                    PCWSTR(wildcard.as_ptr()),
                    Some(PWSTR(buf.as_mut_ptr())),
                    &mut cap,
                    0,
                )
            };
            if status == ERROR_SUCCESS.0 {
                let valid_len = (cap as usize).min(buf.len());
                return Some(decode_multi_sz(&buf[..valid_len], MAX_ACPI_THERMAL_ZONES));
            }
            if status == PDH_MORE_DATA && cap > 0 && cap <= MAX_EXPANDED_PATH_UTF16_LEN {
                required_chars = cap;
                continue;
            }
            return None;
        }

        None
    }

    /// Returns the 32-bit monotonic system uptime tick count in milliseconds.
    pub fn monotonic_tick_count_ms() -> u32 {
        // SAFETY: `GetTickCount` takes no parameters, has no pointer preconditions,
        // and returns the 32-bit monotonic system uptime tick counter in milliseconds.
        unsafe { GetTickCount() }
    }

    #[repr(C)]
    pub(super) struct EventTracePropertiesBuf {
        pub(super) props: EVENT_TRACE_PROPERTIES,
        pub(super) logger_name: [u16; MAX_ETW_LOGGER_NAME_UNITS],
    }

    impl EtwSessionController for Win32EtwSessionController {
        fn stop_session(&self, session_name: &str) -> Result<(), AppError> {
            let wide_name = encode_etw_session_name(session_name)?;

            let mut buf = EventTracePropertiesBuf {
                props: EVENT_TRACE_PROPERTIES::default(),
                logger_name: [0u16; MAX_ETW_LOGGER_NAME_UNITS],
            };
            buf.props.Wnode.BufferSize = size_of::<EventTracePropertiesBuf>() as u32;
            buf.props.Wnode.Flags = WNODE_FLAG_TRACED_GUID;
            buf.props.LoggerNameOffset = size_of::<EVENT_TRACE_PROPERTIES>() as u32;

            // SAFETY: `buf` is a compiler-aligned `#[repr(C)]` struct containing
            // `EVENT_TRACE_PROPERTIES` immediately followed by `logger_name: [u16; 128]`;
            // `BufferSize` matches the full struct byte size and `LoggerNameOffset` points
            // to `buf.logger_name`. `wide_name` is NUL-terminated UTF-16.
            let status = unsafe {
                ControlTraceW(
                    CONTROLTRACE_HANDLE::default(),
                    PCWSTR(wide_name.as_ptr()),
                    &mut buf.props,
                    EVENT_TRACE_CONTROL_STOP,
                )
            };

            if status == ERROR_SUCCESS
                || status == ERROR_WMI_INSTANCE_NOT_FOUND
                || status == ERROR_ACCESS_DENIED
            {
                Ok(())
            } else {
                Err(AppError::unavailable("Failed to stop ETW trace session")
                    .with_detail(format!("session={session_name}, win32_error={}", status.0)))
            }
        }
    }

    struct ProcessHandleGuard(HANDLE);

    impl Drop for ProcessHandleGuard {
        fn drop(&mut self) {
            if !self.0.is_invalid() {
                // SAFETY: `self.0` is an owned process handle returned by `OpenProcess`
                // and is closed exactly once when this guard drops.
                unsafe {
                    let _ = CloseHandle(self.0);
                }
                self.0 = HANDLE::default();
            }
        }
    }

    impl ProcessImagePathReader for Win32ProcessImagePathReader {
        fn executable_path(&self, pid: u32) -> Option<PathBuf> {
            if pid == 0 {
                return None;
            }

            // SAFETY: Read-only `PROCESS_QUERY_LIMITED_INFORMATION` handle with non-inheritable
            // flag; closed unconditionally by `ProcessHandleGuard`.
            let handle =
                unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
            let _guard = ProcessHandleGuard(handle);

            let mut cap: usize = 512;
            loop {
                let mut buf = vec![0_u16; cap];
                let mut size = u32::try_from(buf.len()).unwrap_or(u32::MAX);
                // SAFETY: `handle` is a valid process handle with `PROCESS_QUERY_LIMITED_INFORMATION`,
                // and `buf` is writable for `size` UTF-16 code units.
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
                        return (!cleaned.is_empty()).then(|| PathBuf::from(cleaned));
                    }
                    Err(err) if err.code() == ERROR_INSUFFICIENT_BUFFER.to_hresult() => {
                        if cap >= MAX_IMAGE_PATH_UTF16_LEN {
                            return None;
                        }
                        cap = cap.saturating_mul(2).min(MAX_IMAGE_PATH_UTF16_LEN);
                    }
                    Err(_) => return None,
                }
            }
        }
    }

    /// Lightweight Standard-User Win32 process usage reader using `CreateToolhelp32Snapshot`,
    /// `GetSystemTimes`, `OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION)`, `GetProcessTimes`,
    /// and `K32GetProcessMemoryInfo` (zero PEB command lines, zero ports, zero icons).
    #[derive(Debug, Default)]
    pub struct Win32ProcessUsageReader {
        cpu_tracker: Mutex<CpuDeltaTracker>,
        reset_gen: std::sync::atomic::AtomicU64,
    }

    impl Win32ProcessUsageReader {
        pub fn new() -> Self {
            Self {
                cpu_tracker: Mutex::new(CpuDeltaTracker::default()),
                reset_gen: std::sync::atomic::AtomicU64::new(0),
            }
        }
    }

    struct RawSampledUsageEntry {
        pid: u32,
        parent_pid: Option<u32>,
        name: String,
        memory_kb: u32,
        cpu_sample: Option<(ProcessCacheKey, u64)>,
    }

    impl ProcessUsageReader for Win32ProcessUsageReader {
        fn sample_usage(&self) -> Result<RawProcessUsageBatch, AppError> {
            use std::sync::atomic::Ordering;

            let start_gen = self.reset_gen.load(Ordering::Acquire);
            let entries = enumerate_toolhelp_processes()?;
            let sys_time = query_system_time_100ns();

            // Perform all Win32 per-PID syscalls outside `cpu_tracker` lock so UI-thread
            // `reset()` on window hide never blocks behind process enumeration.
            let mut raw_entries = Vec::with_capacity(entries.len());
            for entry in entries {
                let pid = entry.pid;
                if pid == 0 {
                    continue;
                }
                if pid == 4 {
                    raw_entries.push(RawSampledUsageEntry {
                        pid,
                        parent_pid: entry.parent_pid,
                        name: entry.name,
                        memory_kb: 0,
                        cpu_sample: None,
                    });
                    continue;
                }

                // SAFETY: Read-only `PROCESS_QUERY_LIMITED_INFORMATION` handle with non-inheritable
                // flag; closed immediately at the end of this loop iteration by `ProcessHandleGuard`.
                let open_result =
                    unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) };
                match open_result {
                    Err(err) if err.code() == ERROR_INVALID_PARAMETER.to_hresult() => {
                        // Process exited between ToolHelp snapshot and OpenProcess: skip cleanly.
                        continue;
                    }
                    Err(_) => {
                        // Protected/elevated process under Standard User: preserve tree link with zero metrics.
                        raw_entries.push(RawSampledUsageEntry {
                            pid,
                            parent_pid: entry.parent_pid,
                            name: entry.name,
                            memory_kb: 0,
                            cpu_sample: None,
                        });
                    }
                    Ok(handle) => {
                        let guard = ProcessHandleGuard(handle);
                        let times = query_process_times(guard.0);
                        let memory_kb = query_process_memory_kb(guard.0);
                        drop(guard);

                        let cpu_sample = match times {
                            Some((Some(creation_time), proc_100ns)) => {
                                Some((ProcessCacheKey { pid, creation_time }, proc_100ns))
                            }
                            _ => None,
                        };
                        raw_entries.push(RawSampledUsageEntry {
                            pid,
                            parent_pid: entry.parent_pid,
                            name: entry.name,
                            memory_kb,
                            cpu_sample,
                        });
                    }
                }
            }

            let mut tracker = self
                .cpu_tracker
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if self.reset_gen.load(Ordering::Acquire) != start_gen {
                // `reset()` ran while this sweep was in flight; do not repopulate cleared state.
                let processes = raw_entries
                    .into_iter()
                    .map(|item| RawProcessUsage {
                        pid: item.pid,
                        parent_pid: item.parent_pid,
                        name: item.name,
                        creation_time: item.cpu_sample.map(|(key, _)| key.creation_time),
                        cpu_tenths: 0,
                        memory_kb: item.memory_kb,
                    })
                    .collect();
                return Ok(RawProcessUsageBatch {
                    cpu_ready: false,
                    processes,
                });
            }

            let tick = match sys_time {
                Some(sys_100ns) => tracker.begin_tick(sys_100ns),
                None => CpuTickContext::ZeroDelta,
            };

            let mut live_keys = HashSet::with_capacity(raw_entries.len());
            let mut processes = Vec::with_capacity(raw_entries.len());
            for item in raw_entries {
                let cpu_tenths = match item.cpu_sample {
                    Some((key, proc_100ns)) => {
                        live_keys.insert(key);
                        tracker.sample_process(&tick, key, proc_100ns)
                    }
                    None => 0,
                };
                processes.push(RawProcessUsage {
                    pid: item.pid,
                    parent_pid: item.parent_pid,
                    name: item.name,
                    creation_time: item.cpu_sample.map(|(key, _)| key.creation_time),
                    cpu_tenths,
                    memory_kb: item.memory_kb,
                });
            }

            tracker.prune(&live_keys);
            let cpu_ready = tracker.is_cpu_ready();
            Ok(RawProcessUsageBatch {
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

    impl MemoryPerformanceReader for Win32MemoryPerformanceReader {
        fn read_memory_performance(&self) -> Option<RawSystemMemoryPerformance> {
            let mut info = PERFORMANCE_INFORMATION {
                cb: size_of::<PERFORMANCE_INFORMATION>() as u32,
                ..Default::default()
            };
            // SAFETY: `info` is a stack-allocated `PERFORMANCE_INFORMATION` struct with `cb`
            // initialized to its exact byte size; `K32GetPerformanceInfo` requires no special
            // privileges and writes strictly within `info`.
            let ok = unsafe { K32GetPerformanceInfo(&mut info, info.cb) };
            if !ok.as_bool() || info.PageSize == 0 || info.CommitLimit == 0 {
                return None;
            }
            Some(RawSystemMemoryPerformance {
                page_size_bytes: info.PageSize as u64,
                commit_total_pages: info.CommitTotal as u64,
                commit_limit_pages: info.CommitLimit as u64,
                commit_peak_pages: info.CommitPeak as u64,
                system_cache_pages: info.SystemCache as u64,
            })
        }
    }
}

#[cfg(not(windows))]
mod fallback_impl {
    use super::*;

    impl SharedMemoryReader for Win32SharedMemoryReader {
        fn read_bounded(
            &self,
            _name: &str,
            header_len: usize,
            _compute_len: &dyn Fn(&[u8]) -> Result<usize, SharedMemoryError>,
        ) -> Result<Vec<u8>, SharedMemoryError> {
            validate_shared_memory_bounds(header_len, header_len)?;
            Err(SharedMemoryError::NotFound)
        }
    }

    pub struct PdhCpuFrequencyReader;

    impl PdhCpuFrequencyReader {
        pub fn new() -> Option<Self> {
            None
        }
    }

    impl CpuFrequencyReader for PdhCpuFrequencyReader {
        fn refresh_performance_percent(&mut self) -> Option<f64> {
            None
        }
    }

    pub struct PdhCpuPowerReader;

    impl PdhCpuPowerReader {
        pub fn new() -> Option<Self> {
            None
        }
    }

    impl CpuPowerReader for PdhCpuPowerReader {
        fn read_package_milliwatts(&mut self) -> Option<f64> {
            None
        }
    }

    pub struct DisplayAdapter;

    impl DisplayAdapter {
        pub fn only_nvidia() -> Option<Self> {
            None
        }

        pub fn at_pci_address(_bus: u32, _device: u32) -> Option<Self> {
            None
        }

        pub fn name(&self) -> Option<String> {
            None
        }

        pub fn memory_total_bytes(&self) -> Option<u64> {
            None
        }
    }

    impl DevicePowerReader for DisplayAdapter {
        fn is_asleep(&self) -> Option<bool> {
            None
        }
    }

    pub struct PdhAcpiThermalReader;

    impl PdhAcpiThermalReader {
        pub fn new() -> Option<Self> {
            None
        }
    }

    impl AcpiThermalReader for PdhAcpiThermalReader {
        fn read_zones(&mut self) -> Vec<AcpiZoneReading> {
            Vec::new()
        }
    }

    pub fn monotonic_tick_count_ms() -> u32 {
        0
    }

    impl EtwSessionController for Win32EtwSessionController {
        fn stop_session(&self, session_name: &str) -> Result<(), AppError> {
            let _ = encode_etw_session_name(session_name)?;
            Ok(())
        }
    }

    impl ProcessImagePathReader for Win32ProcessImagePathReader {
        fn executable_path(&self, _pid: u32) -> Option<PathBuf> {
            None
        }
    }

    #[derive(Debug, Default)]
    pub struct Win32ProcessUsageReader;

    impl Win32ProcessUsageReader {
        pub fn new() -> Self {
            Self
        }
    }

    impl ProcessUsageReader for Win32ProcessUsageReader {
        fn sample_usage(&self) -> Result<RawProcessUsageBatch, AppError> {
            Err(AppError::unavailable(
                "Process usage sampling requires Windows",
            ))
        }

        fn reset(&self) {}
    }

    impl MemoryPerformanceReader for Win32MemoryPerformanceReader {
        fn read_memory_performance(&self) -> Option<RawSystemMemoryPerformance> {
            None
        }
    }
}

#[cfg(windows)]
pub use win32_impl::{
    DisplayAdapter, PdhAcpiThermalReader, PdhCpuFrequencyReader, PdhCpuPowerReader,
    Win32ProcessUsageReader, monotonic_tick_count_ms,
};

#[cfg(not(windows))]
pub use fallback_impl::{
    DisplayAdapter, PdhAcpiThermalReader, PdhCpuFrequencyReader, PdhCpuPowerReader,
    Win32ProcessUsageReader, monotonic_tick_count_ms,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_shared_memory_returns_not_found_for_missing_mapping() {
        let reader = Win32SharedMemoryReader;
        let result = reader.read_bounded("Local\\CaliberNonexistentMappingTest_99999", 16, &|_| {
            Ok(16)
        });
        assert_eq!(result, Err(SharedMemoryError::NotFound));
    }

    #[test]
    fn read_shared_memory_rejects_oversized_length_before_mapping_body() {
        assert!(matches!(
            validate_shared_memory_bounds(16, 0),
            Err(SharedMemoryError::InvalidLayout(_))
        ));
        assert!(matches!(
            validate_shared_memory_bounds(16, 8),
            Err(SharedMemoryError::InvalidLayout(_))
        ));
        assert!(matches!(
            validate_shared_memory_bounds(16, MAX_SHARED_MEMORY_BYTES + 1),
            Err(SharedMemoryError::InvalidLayout(_))
        ));
        assert!(matches!(
            validate_shared_memory_bounds(0, 16),
            Err(SharedMemoryError::InvalidLayout(_))
        ));
        assert!(matches!(
            validate_shared_memory_bounds(MAX_SHARED_MEMORY_BYTES + 1, MAX_SHARED_MEMORY_BYTES + 1),
            Err(SharedMemoryError::InvalidLayout(_))
        ));
        assert_eq!(validate_shared_memory_bounds(16, 16), Ok(16));
        assert_eq!(
            validate_shared_memory_bounds(16, MAX_SHARED_MEMORY_BYTES),
            Ok(MAX_SHARED_MEMORY_BYTES)
        );
    }

    #[test]
    fn stop_etw_trace_session_treats_missing_session_as_ok() {
        let controller = Win32EtwSessionController;
        let result = controller.stop_session("CaliberNonexistentEtwSession_99999");
        assert!(result.is_ok(), "expected Ok(()), got {result:?}");
    }

    #[test]
    fn stop_etw_trace_session_rejects_empty_nul_and_oversized_names() {
        let controller = Win32EtwSessionController;
        assert!(controller.stop_session("").is_err());
        assert!(controller.stop_session("bad\0name").is_err());

        let too_long = "A".repeat(MAX_ETW_LOGGER_NAME_UNITS);
        assert!(controller.stop_session(&too_long).is_err());

        let max_valid = "A".repeat(MAX_ETW_LOGGER_NAME_UNITS - 1);
        assert!(controller.stop_session(&max_valid).is_ok());
    }

    #[test]
    fn no_display_adapter_is_found_at_an_impossible_pci_address() {
        assert!(DisplayAdapter::at_pci_address(u32::MAX, u32::MAX).is_none());
    }

    #[test]
    fn windows_describes_the_nvidia_adapter_without_its_driver() {
        // Virtual machines and many PCs have none.
        let Some(adapter) = DisplayAdapter::only_nvidia() else {
            return;
        };
        let name = adapter.name().expect("an adapter has a device description");
        assert!(!name.is_empty() && !name.starts_with('@'), "{name}");
        if let Some(bytes) = adapter.memory_total_bytes() {
            assert!((1 << 28..1 << 40).contains(&bytes), "{bytes}");
        }
    }

    #[test]
    fn pdh_cpu_frequency_and_tick_count_smoke() {
        let _tick: u32 = monotonic_tick_count_ms();
        let mut reader = PdhCpuFrequencyReader::new()
            .expect("expected PdhCpuFrequencyReader::new() to initialize on Windows");
        let _sample = reader.refresh_performance_percent();
        drop(reader);

        // Virtual machines have no energy meter. Where one exists, the draw must be plausible.
        if let Some(mut power) = PdhCpuPowerReader::new() {
            std::thread::sleep(std::time::Duration::from_millis(200));
            if let Some(milliwatts) = power.read_package_milliwatts() {
                assert!((0.0..2_000_000.0).contains(&milliwatts), "{milliwatts}");
            }
        }

        // ACPI thermal zones may not exist on all VMs/desktops; construction/drop must never panic.
        if let Some(mut acpi) = PdhAcpiThermalReader::new() {
            let _zones = acpi.read_zones();
        }
    }

    #[test]
    fn decode_multi_sz_and_instance_name_parsing() {
        let mut raw: Vec<u16> = Vec::new();
        for i in 0..20 {
            let s = format!(r"\Thermal Zone Information(\_TZ.TZ{i:02})\Temperature");
            raw.extend(s.encode_utf16());
            raw.push(0);
        }
        raw.push(0);

        let decoded = decode_multi_sz(&raw, MAX_ACPI_THERMAL_ZONES);
        assert_eq!(decoded.len(), MAX_ACPI_THERMAL_ZONES);
        assert_eq!(extract_pdh_instance_name(&decoded[0]), r"\_TZ.TZ00");
        assert_eq!(extract_pdh_instance_name(&decoded[15]), r"\_TZ.TZ15");
        assert_eq!(
            extract_pdh_instance_name("fallback_no_parens"),
            "fallback_no_parens"
        );
    }

    #[cfg(windows)]
    #[test]
    fn event_trace_properties_buf_layout_has_zero_padding_before_logger_name() {
        use std::mem::{offset_of, size_of};
        use windows::Win32::System::Diagnostics::Etw::EVENT_TRACE_PROPERTIES;

        assert_eq!(
            offset_of!(win32_impl::EventTracePropertiesBuf, logger_name),
            size_of::<EVENT_TRACE_PROPERTIES>()
        );
    }

    #[cfg(windows)]
    #[test]
    fn read_shared_memory_roundtrip_and_live_oversized_rejection() {
        use std::ptr;
        use windows::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
        use windows::Win32::System::Memory::{
            CreateFileMappingW, FILE_MAP_WRITE, MapViewOfFile, PAGE_READWRITE, UnmapViewOfFile,
        };
        use windows::core::PCWSTR;

        let name = format!("Local\\CaliberShmTest_{}", std::process::id());
        let wide_name = crate::core::platform::to_wide_null(&name);

        let mut payload = Vec::with_capacity(64);
        payload.extend_from_slice(&(64u32).to_le_bytes()); // total length in 4-byte header
        payload.extend_from_slice(&(0xCAFE_BABEu32).to_le_bytes());
        for i in 8u8..64u8 {
            payload.push(i);
        }

        struct TestHandleGuard(windows::Win32::Foundation::HANDLE);
        impl Drop for TestHandleGuard {
            fn drop(&mut self) {
                if !self.0.is_invalid() {
                    // SAFETY: Closing the test mapping handle created in this test.
                    unsafe {
                        let _ = CloseHandle(self.0);
                    }
                }
            }
        }

        // SAFETY: Creating a pagefile-backed named section strictly for this test,
        // wrapped immediately in `TestHandleGuard` for unconditional cleanup.
        let _mapping_guard = TestHandleGuard(unsafe {
            CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                None,
                PAGE_READWRITE,
                0,
                payload.len() as u32,
                PCWSTR(wide_name.as_ptr()),
            )
            .expect("create local test file mapping")
        });

        // SAFETY: Writing `payload` into the newly created mapping view and unmapping immediately.
        unsafe {
            let view = MapViewOfFile(_mapping_guard.0, FILE_MAP_WRITE, 0, 0, payload.len());
            assert!(!view.Value.is_null(), "map writable view");
            ptr::copy_nonoverlapping(payload.as_ptr(), view.Value.cast::<u8>(), payload.len());
            let _ = UnmapViewOfFile(view);
        }

        let reader = Win32SharedMemoryReader;

        // Valid two-phase read: 8-byte header -> 64-byte full payload.
        let read_back = reader
            .read_bounded(&name, 8, &|header| {
                let total =
                    u32::from_le_bytes([header[0], header[1], header[2], header[3]]) as usize;
                Ok(total)
            })
            .expect("read bounded live shared memory");
        assert_eq!(read_back, payload);

        // Oversized length computed from header must be rejected before Phase 2 mapping.
        let oversized = reader.read_bounded(&name, 8, &|_| Ok(MAX_SHARED_MEMORY_BYTES + 1));
        assert!(matches!(
            oversized,
            Err(SharedMemoryError::InvalidLayout(_))
        ));
    }

    #[cfg(windows)]
    #[test]
    fn win32_process_image_path_reader_resolves_current_process_and_rejects_pid_zero() {
        let reader = Win32ProcessImagePathReader;
        assert!(reader.executable_path(0).is_none());

        let current_path = reader
            .executable_path(std::process::id())
            .expect("current test process image path must resolve");
        assert!(current_path.is_file());
        assert!(
            current_path
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("exe")),
            "expected .exe path, got {}",
            current_path.display()
        );
    }

    #[cfg(windows)]
    #[test]
    fn win32_process_usage_reader_samples_self_excludes_pid_zero_and_resets_cold_baseline() {
        let reader = Win32ProcessUsageReader::new();
        let first = reader
            .sample_usage()
            .expect("initial Win32 process usage sample should succeed");
        assert!(
            !first.cpu_ready,
            "first sample must report cpu_ready == false"
        );
        assert!(
            first.processes.iter().all(|proc| proc.pid != 0),
            "System Idle Process (PID 0) must never be emitted"
        );
        let self_pid = std::process::id();
        let self_entry = first
            .processes
            .iter()
            .find(|proc| proc.pid == self_pid)
            .expect("current test process must be present in usage sample");
        assert!(
            self_entry.memory_kb > 0,
            "current process should report non-zero working set memory"
        );

        std::thread::sleep(std::time::Duration::from_millis(40));
        let second = reader
            .sample_usage()
            .expect("second Win32 process usage sample should succeed");
        assert!(
            second.cpu_ready,
            "second sample after 40ms must compute CPU delta and report cpu_ready == true"
        );

        reader.reset();
        let after_reset = reader
            .sample_usage()
            .expect("sample after reset should succeed");
        assert!(
            !after_reset.cpu_ready,
            "sample immediately after reset() must report cpu_ready == false"
        );
    }

    #[cfg(windows)]
    #[test]
    fn win32_memory_performance_reader_returns_valid_commit_pages() {
        let reader = Win32MemoryPerformanceReader;
        let perf = reader
            .read_memory_performance()
            .expect("K32GetPerformanceInfo should succeed on Windows");
        assert!(perf.page_size_bytes >= 4096);
        assert!(perf.commit_limit_pages > 0);
        assert!(perf.commit_total_pages > 0);
        assert!(perf.commit_peak_pages >= perf.commit_total_pages);
    }
}
