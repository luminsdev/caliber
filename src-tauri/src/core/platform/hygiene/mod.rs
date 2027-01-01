//! Safe trait boundary, DTOs, and shared helpers for `hygiene` platform operations.
//!
//! All `unsafe` Win32 FFI calls reside exclusively inside the Windows-only child modules
//! `win32_registry`, `win32_shell`, and `win32_process`.

mod catalog;
#[cfg(any(windows, test))]
mod delete;
#[cfg(windows)]
mod win32_process;
#[cfg(windows)]
mod win32_registry;
#[cfg(windows)]
mod win32_shell;

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use specta::Type;

use crate::core::error::AppError;

pub use catalog::{build_known_cache_targets_from_env, default_known_cache_targets};
#[cfg(windows)]
pub use win32_process::Win32StartupProcessReader;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DriveStorageOverview {
    pub drive_root: String,
    pub total_bytes: f64,
    pub free_bytes: f64,
    pub used_bytes: f64,
    // Fixed drives other than `drive_root`.
    pub other_drives: Vec<DriveCapacity>,
    pub recycle_bin_bytes: f64,
    pub recycle_bin_items: u32,
    pub captured_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DriveCapacity {
    pub drive_root: String,
    pub total_bytes: f64,
    pub free_bytes: f64,
    pub used_bytes: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum CacheSafetyTier {
    Safe,
    Review,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum CacheCategory {
    System,
    Browser,
    Ide,
    Developer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum StartupSource {
    HkcuRun,
    HklmRun,
    HklmRunWow64,
    UserStartupFolder,
    CommonStartupFolder,
    MsixStartupTask,
}

impl StartupSource {
    pub fn is_user_modifiable(self) -> bool {
        matches!(
            self,
            Self::HkcuRun | Self::UserStartupFolder | Self::MsixStartupTask
        )
    }

    pub fn prefix(self) -> &'static str {
        match self {
            Self::HkcuRun => "hkcu",
            Self::HklmRun => "hklm",
            Self::HklmRunWow64 => "hklm_wow64",
            Self::UserStartupFolder => "user_folder",
            Self::CommonStartupFolder => "common_folder",
            Self::MsixStartupTask => "msix",
        }
    }
}

#[cfg(any(windows, test))]
const DEFAULT_NAME_BUF_UNITS: usize = 260;
#[cfg(any(windows, test))]
const MAX_REG_NAME_BUF_UNITS: usize = 16_384;
#[cfg(any(windows, test))]
const DEFAULT_DATA_BUF_BYTES: usize = 2048;
#[cfg(any(windows, test))]
const MAX_REG_DATA_BUF_BYTES: usize = 1024 * 1024;

#[cfg(any(windows, test))]
fn decode_reg_string(bytes: &[u8]) -> String {
    let mut units = Vec::with_capacity(bytes.len() / 2);
    for chunk in bytes.as_chunks::<2>().0 {
        let unit = u16::from_le_bytes(*chunk);
        if unit == 0 {
            break;
        }
        units.push(unit);
    }
    String::from_utf16_lossy(&units)
}

#[cfg(any(windows, test))]
fn grow_reg_enum_buffers(
    name_buf: &mut Vec<u16>,
    data_buf: &mut Vec<u8>,
    reported_data_len: u32,
) -> bool {
    let mut grew = false;
    let reported_data = reported_data_len as usize;
    if reported_data > data_buf.len() {
        if reported_data > MAX_REG_DATA_BUF_BYTES {
            return false;
        }
        let next_data = reported_data.saturating_add(2).min(MAX_REG_DATA_BUF_BYTES);
        if next_data > data_buf.len() {
            data_buf.resize(next_data, 0);
            grew = true;
        }
    }

    // `RegEnumValueW` updates `data_len` on `ERROR_MORE_DATA`, but does not update `name_len`.
    // When `data_buf` did not need to grow, double `name_buf` up to the Windows 16,384-unit cap.
    if !grew && name_buf.len() < MAX_REG_NAME_BUF_UNITS {
        let next_name = name_buf.len().saturating_mul(2).min(MAX_REG_NAME_BUF_UNITS);
        if next_name > name_buf.len() {
            name_buf.resize(next_name, 0);
            grew = true;
        }
    }

    grew
}

fn is_reparse_or_symlink_meta(meta: &std::fs::Metadata) -> bool {
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        if (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
            return true;
        }
    }
    false
}

fn non_empty_env_path(key: &str) -> Option<PathBuf> {
    std::env::var_os(key)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnownCacheSpec {
    pub id: String,
    pub name: String,
    pub description: String,
    pub impact: String,
    pub tier: CacheSafetyTier,
    pub category: CacheCategory,
    /// Display root shown in UI and opened by default when revealing the target.
    pub display_path: PathBuf,
    /// One or more exact allowlisted directories whose immediate children may be cleaned.
    pub roots: Vec<PathBuf>,
    /// Optional minimum file age in hours (e.g. `Some(config.temp_min_age_hours)` for `windows_temp`).
    pub min_age_hours: Option<u32>,
}

const PLAYWRIGHT_BROWSERS_ID: &str = "playwright_browsers";

impl KnownCacheSpec {
    /// Whether an entry of a root is not a cache, so that a cleanup must leave it alone.
    pub fn keeps_entry(&self, name: &str) -> bool {
        // Older versions of Playwright MCP store a signed-in browser profile next to the browsers.
        self.id == PLAYWRIGHT_BROWSERS_ID && name.starts_with("mcp-")
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RadarEnvRoots {
    pub local_appdata: Option<PathBuf>,
    pub appdata: Option<PathBuf>,
    pub user_profile: Option<PathBuf>,
    pub downloads: Option<PathBuf>,
    pub pnpm_store: Option<PathBuf>,
    pub local_pnpm_store_fallback: Option<PathBuf>,
    pub uv_cache: Option<PathBuf>,
    pub bun_cache: Option<PathBuf>,
    pub docker_wsl: Option<PathBuf>,
    pub packages_dir: Option<PathBuf>,
    pub onedrive_roots: Vec<PathBuf>,
}

impl RadarEnvRoots {
    /// Stores that only their own tool may clean. Space Radar lists each one once.
    pub fn tool_managed_roots(&self) -> impl Iterator<Item = &Path> {
        [
            &self.pnpm_store,
            &self.local_pnpm_store_fallback,
            &self.uv_cache,
            &self.bun_cache,
            &self.docker_wsl,
        ]
        .into_iter()
        .filter_map(|root| root.as_deref())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KnownCacheEnv {
    pub temp_dir: Option<PathBuf>,
    pub local_appdata: Option<PathBuf>,
    pub appdata: Option<PathBuf>,
    pub user_profile: Option<PathBuf>,
    pub cargo_home: Option<PathBuf>,
}

impl KnownCacheEnv {
    pub fn from_process_env() -> Self {
        Self {
            temp_dir: non_empty_env_path("TEMP"),
            local_appdata: non_empty_env_path("LOCALAPPDATA"),
            appdata: non_empty_env_path("APPDATA"),
            user_profile: non_empty_env_path("USERPROFILE"),
            cargo_home: non_empty_env_path("CARGO_HOME"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeleteStatus {
    Deleted,
    Locked(String),
    Failed(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PermanentDeleteOutcome {
    pub status: DeleteStatus,
    /// Exact bytes of regular files removed on disk before returning.
    /// `None` indicates the backend does not report per-file progress (e.g. test mocks).
    pub deleted_bytes: Option<u64>,
    /// `true` when deletion stopped early because cancellation was requested.
    pub cancelled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawRegistryStartupEntry {
    pub source: StartupSource,
    pub name: String,
    pub command: String,
    pub location: String,
    pub expand_env: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartupFolders {
    pub user_folder: Option<PathBuf>,
    pub common_folder: Option<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StartupApprovedScope {
    HkcuRun,
    HkcuStartupFolder,
    HklmRun,
    HklmRun32,
    HklmStartupFolder,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RawMsixStateValue {
    Dword(u32),
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawMsixStartupTask {
    pub package_family_name: String,
    pub task_id: String,
    pub state: RawMsixStateValue,
    pub package_full_name: Option<String>,
    pub display_name: Option<String>,
    pub package_root_folder: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawStartupProcess {
    pub pid: u32,
    pub parent_pid: Option<u32>,
    pub name: String,
    /// `FILETIME` ticks, or `None` when the process cannot be opened.
    pub creation_time: Option<u64>,
    pub exe_path: Option<String>,
    pub cpu_tenths: u16,
    pub memory_kb: u32,
    pub access_limited: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawStartupProcessBatch {
    pub cpu_ready: bool,
    pub processes: Vec<RawStartupProcess>,
}

pub trait StartupProcessReader: Send + Sync {
    fn sample_processes(&self) -> Result<RawStartupProcessBatch, AppError>;
    fn reset(&self);
}

#[cfg(any(windows, test))]
pub(crate) fn package_family_from_full_name(full_name: &str) -> Option<String> {
    let parts: Vec<&str> = full_name.split('_').collect();
    if parts.len() != 5 || parts[0].is_empty() || parts[4].is_empty() {
        return None;
    }
    Some(format!("{}_{}", parts[0], parts[4]))
}

#[cfg(any(windows, test))]
pub(crate) fn parse_msix_package_version(full_name: &str) -> Option<(u16, u16, u16, u16)> {
    let mut parts = full_name.split('_');
    let name = parts.next()?;
    let version_str = parts.next()?;
    let _arch = parts.next()?;
    let _resource = parts.next()?;
    let publisher = parts.next()?;
    if parts.next().is_some() || name.is_empty() || publisher.is_empty() {
        return None;
    }

    let mut nums = version_str.split('.');
    let major = nums.next()?.parse::<u16>().ok()?;
    let minor = nums.next()?.parse::<u16>().ok()?;
    let build = nums.next()?.parse::<u16>().ok()?;
    let revision = nums.next()?.parse::<u16>().ok()?;
    if nums.next().is_some() {
        return None;
    }
    Some((major, minor, build, revision))
}

#[cfg(any(windows, test))]
pub(crate) fn compare_msix_package_full_names(a: &str, b: &str) -> std::cmp::Ordering {
    parse_msix_package_version(a)
        .cmp(&parse_msix_package_version(b))
        .then_with(|| a.cmp(b))
}

#[cfg(any(windows, test))]
pub(crate) fn indirect_resource_spec(package_full_name: &str, raw_display_name: &str) -> String {
    if raw_display_name.starts_with("@{") {
        raw_display_name.to_string()
    } else {
        format!("@{{{package_full_name}?{raw_display_name}}}")
    }
}

pub trait HygienePlatform: Send + Sync {
    fn resolve_known_cache_targets(&self, temp_min_age_hours: u32) -> Vec<KnownCacheSpec>;
    fn delete_to_recycle_bin(&self, path: &Path) -> DeleteStatus;
    fn delete_batch_to_recycle_bin(&self, paths: &[PathBuf]) -> Vec<DeleteStatus>;
    fn delete_permanently(&self, path: &Path) -> DeleteStatus;
    fn delete_permanently_cancellable(
        &self,
        path: &Path,
        _is_cancelled: &dyn Fn() -> bool,
    ) -> PermanentDeleteOutcome {
        PermanentDeleteOutcome {
            status: self.delete_permanently(path),
            deleted_bytes: None,
            cancelled: false,
        }
    }
    fn list_registry_run_entries(&self) -> Result<Vec<RawRegistryStartupEntry>, AppError>;
    fn set_hkcu_run_value(
        &self,
        name: &str,
        command: &str,
        expand_env: bool,
    ) -> Result<(), AppError>;
    fn delete_hkcu_run_value(&self, name: &str) -> Result<(), AppError>;
    fn startup_folders(&self) -> StartupFolders;

    fn read_startup_approved(
        &self,
        _scope: StartupApprovedScope,
    ) -> Result<HashMap<String, Vec<u8>>, AppError> {
        Ok(HashMap::new())
    }

    fn write_hkcu_startup_approved(
        &self,
        _scope: StartupApprovedScope,
        _value_name: &str,
        _bytes: &[u8],
    ) -> Result<(), AppError> {
        Err(AppError::unavailable(
            "Startup approval state requires Windows.",
        ))
    }

    fn delete_hkcu_startup_approved(
        &self,
        _scope: StartupApprovedScope,
        _value_name: &str,
    ) -> Result<(), AppError> {
        Ok(())
    }

    fn list_msix_startup_tasks(&self) -> Result<Vec<RawMsixStartupTask>, AppError> {
        Ok(Vec::new())
    }

    fn read_msix_startup_state(
        &self,
        _package_family_name: &str,
        _task_id: &str,
    ) -> Result<Option<RawMsixStateValue>, AppError> {
        Ok(None)
    }

    fn write_msix_startup_state(
        &self,
        _package_family_name: &str,
        _task_id: &str,
        _state: u32,
        _last_disabled_unix_secs: Option<u64>,
        _user_enabled_once: Option<u32>,
    ) -> Result<(), AppError> {
        Err(AppError::unavailable(
            "Windows App startup control requires Windows.",
        ))
    }

    fn resolve_shortcut_target(&self, _lnk_path: &Path) -> Option<PathBuf> {
        None
    }

    fn open_startup_settings(&self) -> Result<(), AppError> {
        Err(AppError::unavailable(
            "Windows Startup Settings is unavailable.",
        ))
    }

    fn storage_overview(&self) -> Result<DriveStorageOverview, AppError> {
        Err(AppError::unavailable("Storage overview is unavailable."))
    }

    fn physical_file_size(&self, _path: &Path, _file_attributes: u32, logical_len: u64) -> u64 {
        logical_len
    }

    fn resolve_radar_env_roots(&self) -> RadarEnvRoots {
        RadarEnvRoots::default()
    }

    fn reveal_path_in_explorer(&self, _canonical_path: &Path) -> Result<(), AppError> {
        Err(AppError::unavailable("Explorer reveal is unavailable."))
    }

    fn open_recycle_bin(&self) -> Result<(), AppError> {
        Err(AppError::unavailable("Recycle Bin open is unavailable."))
    }
}

#[cfg(any(windows, test))]
fn normalize_system_drive_root(raw: Option<std::ffi::OsString>) -> String {
    let raw_str = raw
        .and_then(|v| (!v.is_empty()).then(|| v.to_string_lossy().into_owned()))
        .unwrap_or_else(|| "C:".to_string());
    let trimmed = raw_str.trim().trim_end_matches(['\\', '/']);
    if trimmed.is_empty() {
        r"C:\".to_string()
    } else {
        format!(r"{trimmed}\")
    }
}

#[cfg(any(windows, test))]
fn push_unique_path(list: &mut Vec<PathBuf>, candidate: PathBuf) {
    let norm = candidate
        .to_string_lossy()
        .trim_end_matches(['\\', '/'])
        .to_ascii_lowercase();
    if norm.is_empty() {
        return;
    }
    let exists = list.iter().any(|existing| {
        existing
            .to_string_lossy()
            .trim_end_matches(['\\', '/'])
            .eq_ignore_ascii_case(&norm)
    });
    if !exists {
        list.push(candidate);
    }
}

pub struct Win32HygienePlatform;

impl Win32HygienePlatform {
    pub fn new() -> Self {
        Self
    }
}

impl Default for Win32HygienePlatform {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(windows)]
impl HygienePlatform for Win32HygienePlatform {
    fn resolve_known_cache_targets(&self, temp_min_age_hours: u32) -> Vec<KnownCacheSpec> {
        default_known_cache_targets(temp_min_age_hours)
    }

    fn delete_to_recycle_bin(&self, path: &Path) -> DeleteStatus {
        delete::delete_to_recycle_bin(path)
    }

    fn delete_batch_to_recycle_bin(&self, paths: &[PathBuf]) -> Vec<DeleteStatus> {
        delete::delete_batch_to_recycle_bin(paths)
    }

    fn delete_permanently(&self, path: &Path) -> DeleteStatus {
        delete::delete_permanently_safe(path)
    }

    fn delete_permanently_cancellable(
        &self,
        path: &Path,
        is_cancelled: &dyn Fn() -> bool,
    ) -> PermanentDeleteOutcome {
        delete::delete_permanently_safe_cancellable(path, is_cancelled)
    }

    fn list_registry_run_entries(&self) -> Result<Vec<RawRegistryStartupEntry>, AppError> {
        win32_registry::list_registry_run_entries()
    }

    fn set_hkcu_run_value(
        &self,
        name: &str,
        command: &str,
        expand_env: bool,
    ) -> Result<(), AppError> {
        win32_registry::set_hkcu_run_value(name, command, expand_env)
    }

    fn delete_hkcu_run_value(&self, name: &str) -> Result<(), AppError> {
        win32_registry::delete_hkcu_run_value(name)
    }

    fn startup_folders(&self) -> StartupFolders {
        win32_shell::startup_folders()
    }

    fn storage_overview(&self) -> Result<DriveStorageOverview, AppError> {
        win32_shell::storage_overview()
    }

    fn physical_file_size(&self, path: &Path, file_attributes: u32, logical_len: u64) -> u64 {
        win32_shell::physical_file_size(path, file_attributes, logical_len)
    }

    fn resolve_radar_env_roots(&self) -> RadarEnvRoots {
        win32_shell::resolve_radar_env_roots()
    }

    fn reveal_path_in_explorer(&self, canonical_path: &Path) -> Result<(), AppError> {
        win32_shell::reveal_path_in_explorer(canonical_path)
    }

    fn open_recycle_bin(&self) -> Result<(), AppError> {
        win32_shell::open_recycle_bin()
    }

    fn read_startup_approved(
        &self,
        scope: StartupApprovedScope,
    ) -> Result<HashMap<String, Vec<u8>>, AppError> {
        win32_registry::read_startup_approved(scope)
    }

    fn write_hkcu_startup_approved(
        &self,
        scope: StartupApprovedScope,
        value_name: &str,
        bytes: &[u8],
    ) -> Result<(), AppError> {
        win32_registry::write_hkcu_startup_approved(scope, value_name, bytes)
    }

    fn delete_hkcu_startup_approved(
        &self,
        scope: StartupApprovedScope,
        value_name: &str,
    ) -> Result<(), AppError> {
        win32_registry::delete_hkcu_startup_approved(scope, value_name)
    }

    fn list_msix_startup_tasks(&self) -> Result<Vec<RawMsixStartupTask>, AppError> {
        win32_registry::list_msix_startup_tasks()
    }

    fn read_msix_startup_state(
        &self,
        package_family_name: &str,
        task_id: &str,
    ) -> Result<Option<RawMsixStateValue>, AppError> {
        win32_registry::read_msix_startup_state(package_family_name, task_id)
    }

    fn write_msix_startup_state(
        &self,
        package_family_name: &str,
        task_id: &str,
        state: u32,
        last_disabled_unix_secs: Option<u64>,
        user_enabled_once: Option<u32>,
    ) -> Result<(), AppError> {
        win32_registry::write_msix_startup_state(
            package_family_name,
            task_id,
            state,
            last_disabled_unix_secs,
            user_enabled_once,
        )
    }

    fn resolve_shortcut_target(&self, lnk_path: &Path) -> Option<PathBuf> {
        win32_shell::resolve_shortcut_target(lnk_path)
    }

    fn open_startup_settings(&self) -> Result<(), AppError> {
        win32_shell::open_startup_settings()
    }
}

#[cfg(not(windows))]
pub struct Win32StartupProcessReader;

#[cfg(not(windows))]
impl Win32StartupProcessReader {
    pub fn new() -> Self {
        Self
    }
}

#[cfg(not(windows))]
impl Default for Win32StartupProcessReader {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(not(windows))]
impl StartupProcessReader for Win32StartupProcessReader {
    fn sample_processes(&self) -> Result<RawStartupProcessBatch, AppError> {
        Ok(RawStartupProcessBatch {
            cpu_ready: false,
            processes: Vec::new(),
        })
    }

    fn reset(&self) {}
}

#[cfg(not(windows))]
impl HygienePlatform for Win32HygienePlatform {
    fn resolve_known_cache_targets(&self, _temp_min_age_hours: u32) -> Vec<KnownCacheSpec> {
        Vec::new()
    }

    fn delete_to_recycle_bin(&self, _path: &Path) -> DeleteStatus {
        DeleteStatus::Failed("Recycle Bin requires Windows".to_string())
    }

    fn delete_batch_to_recycle_bin(&self, paths: &[PathBuf]) -> Vec<DeleteStatus> {
        vec![DeleteStatus::Failed("Recycle Bin requires Windows".to_string()); paths.len()]
    }

    fn delete_permanently(&self, _path: &Path) -> DeleteStatus {
        DeleteStatus::Failed("Cleanup requires Windows".to_string())
    }

    fn list_registry_run_entries(&self) -> Result<Vec<RawRegistryStartupEntry>, AppError> {
        Ok(Vec::new())
    }

    fn set_hkcu_run_value(
        &self,
        _name: &str,
        _command: &str,
        _expand_env: bool,
    ) -> Result<(), AppError> {
        Err(AppError::unavailable("Startup registry requires Windows"))
    }

    fn delete_hkcu_run_value(&self, _name: &str) -> Result<(), AppError> {
        Err(AppError::unavailable("Startup registry requires Windows"))
    }

    fn startup_folders(&self) -> StartupFolders {
        StartupFolders {
            user_folder: None,
            common_folder: None,
        }
    }

    fn storage_overview(&self) -> Result<DriveStorageOverview, AppError> {
        Err(AppError::unavailable("Storage overview requires Windows"))
    }

    fn physical_file_size(&self, _path: &Path, _file_attributes: u32, logical_len: u64) -> u64 {
        logical_len
    }

    fn resolve_radar_env_roots(&self) -> RadarEnvRoots {
        RadarEnvRoots::default()
    }

    fn reveal_path_in_explorer(&self, _canonical_path: &Path) -> Result<(), AppError> {
        Err(AppError::unavailable(
            "File Explorer reveal requires Windows",
        ))
    }

    fn open_recycle_bin(&self) -> Result<(), AppError> {
        Err(AppError::unavailable("Recycle Bin requires Windows"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delete_batch_to_recycle_bin_short_circuits_empty_input() {
        let platform = Win32HygienePlatform::new();
        assert!(platform.delete_batch_to_recycle_bin(&[]).is_empty());
    }

    #[test]
    fn decode_reg_string_stops_at_first_nul_and_ignores_trailing_garbage() {
        let wide: Vec<u16> = "app.exe\0garbage\0".encode_utf16().collect();
        let bytes: Vec<u8> = wide.into_iter().flat_map(u16::to_le_bytes).collect();
        assert_eq!(decode_reg_string(&bytes), "app.exe");
    }

    #[test]
    fn grow_reg_enum_buffers_grows_data_and_name_within_caps() {
        let mut name_buf = vec![0_u16; DEFAULT_NAME_BUF_UNITS];
        let mut data_buf = vec![0_u8; DEFAULT_DATA_BUF_BYTES];

        // Larger reported data grows data_buf (+2 for UTF-16 NUL) without touching name_buf.
        assert!(grow_reg_enum_buffers(&mut name_buf, &mut data_buf, 4096));
        assert_eq!(data_buf.len(), 4098);
        assert_eq!(name_buf.len(), DEFAULT_NAME_BUF_UNITS);

        // When reported_data fits in data_buf, name_buf doubles up to 16_384.
        let mut doublings = 0;
        while name_buf.len() < MAX_REG_NAME_BUF_UNITS {
            assert!(grow_reg_enum_buffers(&mut name_buf, &mut data_buf, 128));
            doublings += 1;
        }
        assert_eq!(name_buf.len(), MAX_REG_NAME_BUF_UNITS);
        assert!(doublings <= 8);

        // At cap with fitting data_len, returns false so retry loop terminates.
        assert!(!grow_reg_enum_buffers(&mut name_buf, &mut data_buf, 128));

        // Data up to 1 MiB is allowed; data exceeding 1 MiB is refused.
        assert!(grow_reg_enum_buffers(
            &mut name_buf,
            &mut data_buf,
            MAX_REG_DATA_BUF_BYTES as u32
        ));
        assert_eq!(data_buf.len(), MAX_REG_DATA_BUF_BYTES);
        assert!(!grow_reg_enum_buffers(
            &mut name_buf,
            &mut data_buf,
            (MAX_REG_DATA_BUF_BYTES + 1) as u32
        ));
    }

    #[cfg(windows)]
    #[test]
    fn startup_folders_resolves_user_startup_via_known_folder_path() {
        let platform = Win32HygienePlatform::new();
        let folders = platform.startup_folders();
        let user_dir = folders
            .user_folder
            .expect("Windows user Startup folder should resolve");
        assert!(!user_dir.as_os_str().is_empty());
        assert!(
            user_dir
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.eq_ignore_ascii_case("Startup")),
            "unexpected user Startup path: {}",
            user_dir.display()
        );
    }

    #[cfg(windows)]
    #[test]
    fn win32_storage_overview_physical_size_radar_roots_and_reparse_reveal_guard() {
        use std::fs;
        use tempfile::TempDir;

        let platform = Win32HygienePlatform::new();

        // 1. Read-only storage overview returns plausible positive disk totals
        let overview = platform
            .storage_overview()
            .expect("storage_overview should succeed on Windows");
        assert!(overview.drive_root.ends_with('\\'));
        assert!(overview.total_bytes > 0.0);
        assert!(overview.free_bytes >= 0.0);
        assert!(overview.used_bytes >= 0.0);
        assert!(overview.used_bytes <= overview.total_bytes);
        assert!(!overview.captured_at.is_empty());
        for drive in &overview.other_drives {
            assert_ne!(drive.drive_root, overview.drive_root);
            assert!(drive.drive_root.ends_with(":\\"), "{drive:?}");
            assert!(drive.total_bytes > 0.0, "{drive:?}");
            assert!(drive.used_bytes <= drive.total_bytes, "{drive:?}");
        }

        // 2. physical_file_size fast-path skips Win32 call for ordinary files, queries .vhdx,
        //    and falls back to logical_len on missing .vhdx without panicking.
        let dir = TempDir::new().unwrap();
        let regular_file = dir.path().join("normal.bin");
        fs::write(&regular_file, vec![7_u8; 4096]).unwrap();
        assert_eq!(
            platform.physical_file_size(&regular_file, 0, 12_345),
            12_345
        );

        let vhdx_file = dir.path().join("disk.vhdx");
        fs::write(&vhdx_file, vec![9_u8; 8192]).unwrap();
        assert_eq!(platform.physical_file_size(&vhdx_file, 0, 999), 8192);

        let missing_vhdx = dir.path().join("missing.vhdx");
        assert_eq!(platform.physical_file_size(&missing_vhdx, 0, 777), 777);

        // 3. resolve_radar_env_roots populates standard Windows paths without duplicates
        let radar_roots = platform.resolve_radar_env_roots();
        assert!(radar_roots.local_appdata.is_some());
        assert!(radar_roots.user_profile.is_some());
        assert!(radar_roots.downloads.is_some());
        assert_eq!(
            radar_roots.uv_cache,
            radar_roots
                .local_appdata
                .as_ref()
                .map(|local| local.join(r"uv\cache"))
        );
        assert_eq!(
            radar_roots.bun_cache,
            radar_roots
                .user_profile
                .as_ref()
                .map(|profile| profile.join(r".bun\install\cache"))
        );

        // 4. reveal_path_in_explorer refuses an NTFS junction without invoking ShellExecuteW
        let outside = dir.path().join("target-dir");
        fs::create_dir_all(&outside).unwrap();
        let junction = dir.path().join("junction-reveal");
        let status = std::process::Command::new("cmd")
            .args([
                "/C",
                "mklink",
                "/J",
                &junction.to_string_lossy(),
                &outside.to_string_lossy(),
            ])
            .status()
            .unwrap();
        assert!(status.success(), "mklink /J should succeed");

        let reveal_err = platform
            .reveal_path_in_explorer(&junction)
            .expect_err("reveal_path_in_explorer must refuse junctions");
        assert_eq!(
            reveal_err.code,
            crate::core::error::ErrorCode::PathNotAllowed
        );

        let _ = fs::remove_dir(&junction);
    }

    #[test]
    fn normalize_system_drive_root_and_push_unique_path_handle_variants() {
        assert_eq!(normalize_system_drive_root(None), r"C:\");
        assert_eq!(
            normalize_system_drive_root(Some(std::ffi::OsString::from("D:"))),
            r"D:\"
        );
        assert_eq!(
            normalize_system_drive_root(Some(std::ffi::OsString::from(r"E:\"))),
            r"E:\"
        );

        let mut list = Vec::new();
        push_unique_path(&mut list, PathBuf::from(r"C:\Users\Dev\OneDrive"));
        push_unique_path(&mut list, PathBuf::from(r"c:\users\dev\onedrive\"));
        push_unique_path(&mut list, PathBuf::from(r"C:\Users\Dev\OneDrive - Work"));
        assert_eq!(list.len(), 2);
    }

    #[test]
    fn package_family_and_indirect_resource_helpers_parse_valid_and_reject_malformed() {
        assert_eq!(
            package_family_from_full_name(
                "Microsoft.6365217CE6EB4_102.2504.16004.0_x64__8wekyb3d8bbwe"
            ),
            Some("Microsoft.6365217CE6EB4_8wekyb3d8bbwe".to_string())
        );
        assert_eq!(
            package_family_from_full_name("SpotifyAB.SpotifyMusic_1.313.2972.0_x64__zpdnekdrzrea0"),
            Some("SpotifyAB.SpotifyMusic_zpdnekdrzrea0".to_string())
        );
        assert_eq!(package_family_from_full_name("malformed"), None);
        assert_eq!(package_family_from_full_name("a_b"), None);
        assert_eq!(package_family_from_full_name("_1.0_x64__pub"), None);
        assert_eq!(package_family_from_full_name("pkg_1.0_x64__"), None);

        assert_eq!(
            indirect_resource_spec(
                "SpotifyAB.SpotifyMusic_1.313_x64__zpdnekdrzrea0",
                "ms-resource:AppTitle"
            ),
            "@{SpotifyAB.SpotifyMusic_1.313_x64__zpdnekdrzrea0?ms-resource:AppTitle}"
        );
        assert_eq!(
            indirect_resource_spec(
                "SpotifyAB.SpotifyMusic_1.313_x64__zpdnekdrzrea0",
                "@{already?wrapped}"
            ),
            "@{already?wrapped}"
        );

        assert_eq!(StartupSource::MsixStartupTask.prefix(), "msix");
        assert!(StartupSource::MsixStartupTask.is_user_modifiable());
    }

    mod prop_tests {
        use proptest::prelude::*;

        use super::*;

        fn non_nul_string_strategy() -> impl Strategy<Value = String> {
            prop::collection::vec(
                any::<char>().prop_filter("must not contain NUL", |&ch| ch != '\0'),
                0..=48,
            )
            .prop_map(|chars| chars.into_iter().collect())
        }

        proptest! {
            #![proptest_config(ProptestConfig {
                failure_persistence: None,
                cases: 256,
                ..ProptestConfig::default()
            })]

            #[test]
            fn prop_decode_reg_string_stops_at_first_nul(
                prefix_str in non_nul_string_strategy(),
                prefix_units in prop::collection::vec(1_u16..=u16::MAX, 0..=48),
                trailing_garbage in prop::collection::vec(any::<u8>(), 0..=64),
                raw_arbitrary in prop::collection::vec(any::<u8>(), 0..=97),
                odd_tail_byte in any::<u8>(),
            ) {
                // 1. Valid Unicode string followed by UTF-16 NUL + arbitrary trailing garbage (even/odd).
                let mut str_bytes: Vec<u8> = prefix_str
                    .encode_utf16()
                    .flat_map(u16::to_le_bytes)
                    .collect();
                str_bytes.extend_from_slice(&[0x00, 0x00]);
                str_bytes.extend_from_slice(&trailing_garbage);

                let decoded_str = decode_reg_string(&str_bytes);
                prop_assert_eq!(decoded_str.as_str(), prefix_str.as_str());
                prop_assert!(!decoded_str.contains('\0'));

                // 2. Arbitrary non-zero UTF-16 code units (including lone surrogates) + NUL + trailing garbage.
                let mut unit_bytes: Vec<u8> = prefix_units
                    .iter()
                    .copied()
                    .flat_map(u16::to_le_bytes)
                    .collect();
                unit_bytes.extend_from_slice(&[0x00, 0x00]);
                unit_bytes.extend_from_slice(&trailing_garbage);

                let decoded_units = decode_reg_string(&unit_bytes);
                let expected_units = String::from_utf16_lossy(&prefix_units);
                prop_assert_eq!(decoded_units.as_str(), expected_units.as_str());
                prop_assert!(!decoded_units.contains('\0'));

                // 3. Completely arbitrary raw bytes (including empty and odd lengths) never panic.
                let decoded_raw = decode_reg_string(&raw_arbitrary);
                prop_assert!(!decoded_raw.contains('\0'));
                let expected_raw_units: Vec<u16> = raw_arbitrary
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|chunk| u16::from_le_bytes(*chunk))
                    .take_while(|&u| u != 0)
                    .collect();
                let expected_raw = String::from_utf16_lossy(&expected_raw_units);
                prop_assert_eq!(decoded_raw.as_str(), expected_raw.as_str());

                // 4. Appending a single trailing odd byte to an even-length slice does not alter decoding.
                if raw_arbitrary.len() % 2 == 0 {
                    let mut odd_buf = raw_arbitrary.clone();
                    odd_buf.push(odd_tail_byte);
                    prop_assert_eq!(decode_reg_string(&odd_buf), decoded_raw);
                }
            }
        }
    }

    #[test]
    fn compare_msix_package_full_names_uses_numeric_four_part_version() {
        use std::cmp::Ordering;

        assert_eq!(
            parse_msix_package_version("Contoso.App_1.10.2.30_x64__8wekyb3d8bbwe"),
            Some((1, 10, 2, 30))
        );
        assert_eq!(
            parse_msix_package_version("Contoso.App_1.10.2_x64__8wekyb3d8bbwe"),
            None
        );
        assert_eq!(
            parse_msix_package_version("Contoso.App_70000.0.0.0_x64__8wekyb3d8bbwe"),
            None
        );

        // Numeric 1.10.0.0 must beat 1.9.0.0 (lexicographic comparison gets this backwards).
        assert_eq!(
            compare_msix_package_full_names(
                "Contoso.App_1.10.0.0_x64__8wekyb3d8bbwe",
                "Contoso.App_1.9.0.0_x64__8wekyb3d8bbwe",
            ),
            Ordering::Greater
        );
        assert_eq!(
            compare_msix_package_full_names(
                "Contoso.App_1.2.3.10_x64__8wekyb3d8bbwe",
                "Contoso.App_1.2.3.2_x64__8wekyb3d8bbwe",
            ),
            Ordering::Greater
        );
        assert_eq!(
            compare_msix_package_full_names(
                "Contoso.App_2.0.0.0_x64__8wekyb3d8bbwe",
                "Contoso.App_1.65535.65535.65535_x64__8wekyb3d8bbwe",
            ),
            Ordering::Greater
        );
        // Valid 4-part version beats malformed version string.
        assert_eq!(
            compare_msix_package_full_names(
                "Contoso.App_1.0.0.0_x64__8wekyb3d8bbwe",
                "Contoso.App_badver_x64__8wekyb3d8bbwe",
            ),
            Ordering::Greater
        );
    }
}
