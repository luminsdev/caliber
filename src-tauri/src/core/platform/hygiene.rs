//! Isolated Win32 Registry Run keys, Startup Folders, and Recycle Bin (`trash`) adapter.
//!
//! All `unsafe` Win32 Registry FFI calls for the `hygiene` module reside exclusively
//! in this file behind the pure-Rust [`HygienePlatform`] trait.

#![allow(
    unsafe_code,
    reason = "Isolated Win32 Shell, Registry, and storage FFI adapter for hygiene"
)]

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use specta::Type;

#[cfg(windows)]
use super::to_wide_null;
use crate::core::error::AppError;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DriveStorageOverview {
    pub drive_root: String,
    pub total_bytes: f64,
    pub free_bytes: f64,
    pub used_bytes: f64,
    pub recycle_bin_bytes: f64,
    pub recycle_bin_items: u32,
    pub captured_at: String,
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
fn metadata_result_may_exist<T>(res: &std::io::Result<T>) -> bool {
    !matches!(res, Err(err) if err.kind() == std::io::ErrorKind::NotFound)
}

#[cfg(any(windows, test))]
fn path_may_still_exist(path: &Path) -> bool {
    metadata_result_may_exist(&std::fs::symlink_metadata(path))
}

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

fn is_existing_non_reparse_dir(path: &Path) -> bool {
    let normalized: PathBuf = path.components().collect();
    match std::fs::symlink_metadata(&normalized) {
        Ok(meta) => !is_reparse_or_symlink_meta(&meta) && meta.is_dir(),
        Err(_) => false,
    }
}

fn is_reparse_or_non_dir_if_exists(path: &Path) -> bool {
    let normalized: PathBuf = path.components().collect();
    match std::fs::symlink_metadata(&normalized) {
        Ok(meta) => is_reparse_or_symlink_meta(&meta) || !meta.is_dir(),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => false,
        Err(_) => true,
    }
}

fn resolve_non_reparse_dir_chain(base: &Path, segments: &[&str]) -> Option<PathBuf> {
    if !is_existing_non_reparse_dir(base) {
        return None;
    }
    let mut current = base.to_path_buf();
    for seg in segments {
        current.push(seg);
        if !is_existing_non_reparse_dir(&current) {
            return None;
        }
    }
    Some(current)
}

fn allow_cache_subpath(base: &Path, segments: &[&str]) -> Option<PathBuf> {
    if is_reparse_or_non_dir_if_exists(base) {
        return None;
    }
    let mut current = base.to_path_buf();
    let mut missing_seen = false;
    for seg in segments {
        current.push(seg);
        if !missing_seen {
            match std::fs::symlink_metadata(&current) {
                Ok(meta) => {
                    if is_reparse_or_symlink_meta(&meta) || !meta.is_dir() {
                        return None;
                    }
                }
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                    missing_seen = true;
                }
                Err(_) => return None,
            }
        }
    }
    Some(current)
}

fn slugify_ascii(name: &str) -> String {
    let mut slug = String::with_capacity(name.len());
    let mut prev_underscore = false;
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            prev_underscore = false;
        } else if !prev_underscore && !slug.is_empty() {
            slug.push('_');
            prev_underscore = true;
        }
    }
    while slug.ends_with('_') {
        slug.pop();
    }
    slug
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

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RadarEnvRoots {
    pub local_appdata: Option<PathBuf>,
    pub appdata: Option<PathBuf>,
    pub user_profile: Option<PathBuf>,
    pub downloads: Option<PathBuf>,
    pub pnpm_store: Option<PathBuf>,
    pub local_pnpm_store_fallback: Option<PathBuf>,
    pub docker_wsl: Option<PathBuf>,
    pub packages_dir: Option<PathBuf>,
    pub onedrive_roots: Vec<PathBuf>,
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

fn classify_io_delete_err(err: &std::io::Error) -> DeleteStatus {
    tracing::debug!(
        error = %err,
        raw_os_error = ?err.raw_os_error(),
        kind = ?err.kind(),
        "Filesystem deletion operation failed"
    );
    if matches!(err.raw_os_error(), Some(32 | 33)) {
        DeleteStatus::Locked("File is currently in use by another app.".to_string())
    } else if err.kind() == std::io::ErrorKind::PermissionDenied || err.raw_os_error() == Some(5) {
        DeleteStatus::Failed(
            "Permission denied. Close the app or run with elevated permissions.".to_string(),
        )
    } else if err.raw_os_error() == Some(145) {
        DeleteStatus::Failed(
            "Directory could not be removed because some items remained inside.".to_string(),
        )
    } else {
        DeleteStatus::Failed("Unable to delete item due to a filesystem error.".to_string())
    }
}

fn classify_trash_err(err: &trash::Error) -> DeleteStatus {
    let msg = err.to_string();
    tracing::debug!(error = %msg, "Recycle Bin deletion failed");
    if let trash::Error::Os { code, .. } = err {
        match *code as u32 {
            // COPYENGINE_E_SHARING_VIOLATION_SRC, COPYENGINE_E_SHARING_VIOLATION_DEST,
            // HRESULT_FROM_WIN32(ERROR_SHARING_VIOLATION), HRESULT_FROM_WIN32(ERROR_LOCK_VIOLATION)
            0x8027_000C | 0x8027_000D | 0x8007_0020 | 0x8007_0021 => {
                return DeleteStatus::Locked(
                    "File is currently in use by another app.".to_string(),
                );
            }
            // COPYENGINE_E_ACCESS_DENIED_SRC, E_ACCESSDENIED
            0x8027_0007 | 0x8007_0005 => {
                return DeleteStatus::Failed(
                    "Permission denied while moving item to the Recycle Bin.".to_string(),
                );
            }
            _ => {}
        }
    }

    let lower = msg.to_ascii_lowercase();
    if lower.contains("sharing")
        || lower.contains("being used")
        || lower.contains("in use")
        || lower.contains("0x8027000c")
        || lower.contains("0x8027000d")
        || lower.contains("0x80070020")
        || lower.contains("0x80070021")
    {
        DeleteStatus::Locked("File is currently in use by another app.".to_string())
    } else if lower.contains("access denied")
        || lower.contains("permission")
        || lower.contains("0x80270007")
        || lower.contains("0x80070005")
    {
        DeleteStatus::Failed("Permission denied while moving item to the Recycle Bin.".to_string())
    } else {
        DeleteStatus::Failed("Unable to move item to the Recycle Bin.".to_string())
    }
}

const IDE_CATALOG: &[(&str, &str)] = &[
    ("Code", "VS Code"),
    ("Code - Insiders", "VS Code Insiders"),
    ("Cursor", "Cursor"),
    ("Windsurf", "Windsurf"),
    ("Antigravity", "Antigravity"),
    ("Antigravity IDE", "Antigravity IDE"),
];

const CHROMIUM_BROWSERS: &[(&str, &str, &[&str])] = &[
    ("chrome", "Chrome", &["Google", "Chrome", "User Data"]),
    (
        "edge",
        "Microsoft Edge",
        &["Microsoft", "Edge", "User Data"],
    ),
    (
        "brave",
        "Brave",
        &["BraveSoftware", "Brave-Browser", "User Data"],
    ),
    ("vivaldi", "Vivaldi", &["Vivaldi", "User Data"]),
];

fn collect_non_reparse_child_dirs(parent: &Path, filter: impl Fn(&str) -> bool) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(parent) else {
        return Vec::new();
    };
    let mut dirs: Vec<(String, PathBuf)> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if is_reparse_or_symlink_meta(&meta) || !meta.is_dir() {
            continue;
        }
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if filter(&name) {
            dirs.push((name.to_ascii_lowercase(), path));
        }
    }
    dirs.sort_by(|a, b| a.0.cmp(&b.0));
    dirs.into_iter().map(|(_, path)| path).collect()
}

pub fn build_known_cache_targets_from_env(
    env: &KnownCacheEnv,
    temp_min_age_hours: u32,
) -> Vec<KnownCacheSpec> {
    let mut specs = Vec::new();

    // -------------------------------------------------------------------------
    // Tier 1: Safe (pure temporary files and strictly allowlisted rebuildable caches)
    // -------------------------------------------------------------------------
    if let Some(ref temp) = env.temp_dir {
        specs.push(KnownCacheSpec {
            id: "windows_temp".to_string(),
            name: "Windows User Temp".to_string(),
            description: "Temporary installer and app scratch files for the current user."
                .to_string(),
            impact:
                "Recent files are skipped automatically; active apps recreate needed scratch files."
                    .to_string(),
            tier: CacheSafetyTier::Safe,
            category: CacheCategory::System,
            display_path: temp.clone(),
            roots: vec![temp.clone()],
            min_age_hours: (temp_min_age_hours > 0).then_some(temp_min_age_hours),
        });
    }

    if let Some(ref local) = env.local_appdata
        && let Some(crash_dumps) = allow_cache_subpath(local, &["CrashDumps"])
    {
        specs.push(KnownCacheSpec {
            id: "windows_crash_dumps".to_string(),
            name: "Windows Crash Dumps".to_string(),
            description: "Local crash dump files saved when desktop apps exit unexpectedly."
                .to_string(),
            impact: "Safe to remove unless you are actively debugging a recent crash.".to_string(),
            tier: CacheSafetyTier::Safe,
            category: CacheCategory::System,
            display_path: crash_dumps.clone(),
            roots: vec![crash_dumps],
            min_age_hours: None,
        });
    }

    // IDE caches (strictly VSIX installers and pure cache subdirs; never User/storage dirs)
    if let Some(ref appdata) = env.appdata
        && is_existing_non_reparse_dir(appdata)
    {
        for &(dir_name, label) in IDE_CATALOG {
            let Some(ide_dir) = resolve_non_reparse_dir_chain(appdata, &[dir_name]) else {
                continue;
            };
            let slug = slugify_ascii(dir_name);

            if let Some(vsix_root) = allow_cache_subpath(&ide_dir, &["CachedExtensionVSIXs"]) {
                specs.push(KnownCacheSpec {
                    id: format!("ide_vsix_{slug}"),
                    name: format!("{label} Extension Installers"),
                    description: format!(
                        "Downloaded extension installer packages cached by {label}."
                    ),
                    impact: "Installed extensions, settings, and workspaces stay untouched."
                        .to_string(),
                    tier: CacheSafetyTier::Safe,
                    category: CacheCategory::Ide,
                    display_path: vsix_root.clone(),
                    roots: vec![vsix_root],
                    min_age_hours: None,
                });
            }

            let cache_roots: Vec<PathBuf> = [
                allow_cache_subpath(&ide_dir, &["CachedData"]),
                allow_cache_subpath(&ide_dir, &["Cache", "Cache_Data"]),
                allow_cache_subpath(&ide_dir, &["Code Cache"]),
                allow_cache_subpath(&ide_dir, &["GPUCache"]),
            ]
            .into_iter()
            .flatten()
            .collect();

            if !cache_roots.is_empty() {
                specs.push(KnownCacheSpec {
                    id: format!("ide_cache_{slug}"),
                    name: format!("{label} App Cache"),
                    description: format!("Pure HTTP, bytecode, and GPU caches created by {label}."),
                    impact: "Settings, extensions, sign-ins, and open workspaces stay untouched."
                        .to_string(),
                    tier: CacheSafetyTier::Safe,
                    category: CacheCategory::Ide,
                    display_path: ide_dir,
                    roots: cache_roots,
                    min_age_hours: None,
                });
            }
        }
    }

    // Browser pure caches (never Cookies, Network, Login Data, Bookmarks, Local Storage, IndexedDB, Sessions)
    if let Some(ref local) = env.local_appdata
        && is_existing_non_reparse_dir(local)
    {
        for &(slug, label, segments) in CHROMIUM_BROWSERS {
            let Some(user_data) = resolve_non_reparse_dir_chain(local, segments) else {
                continue;
            };

            let profiles = collect_non_reparse_child_dirs(&user_data, |name| {
                name.eq_ignore_ascii_case("default")
                    || name.to_ascii_lowercase().starts_with("profile ")
            });

            let mut roots = Vec::new();
            for profile in profiles {
                for sub in [
                    &["Cache", "Cache_Data"][..],
                    &["Code Cache"][..],
                    &["GPUCache"][..],
                ] {
                    if let Some(path) = allow_cache_subpath(&profile, sub) {
                        roots.push(path);
                    }
                }
            }

            if !roots.is_empty() {
                specs.push(KnownCacheSpec {
                    id: format!("browser_{slug}"),
                    name: format!("{label} Web Cache"),
                    description: format!(
                        "Cached web assets, compiled scripts, and GPU shaders across {label} profiles."
                    ),
                    impact: "Sign-ins, cookies, bookmarks, history, and open tabs stay untouched."
                        .to_string(),
                    tier: CacheSafetyTier::Safe,
                    category: CacheCategory::Browser,
                    display_path: user_data,
                    roots,
                    min_age_hours: None,
                });
            }
        }

        if let Some(ff_profiles) =
            resolve_non_reparse_dir_chain(local, &["Mozilla", "Firefox", "Profiles"])
        {
            let profiles = collect_non_reparse_child_dirs(&ff_profiles, |_| true);
            let roots: Vec<PathBuf> = profiles
                .iter()
                .filter_map(|profile| allow_cache_subpath(profile, &["cache2"]))
                .collect();

            if !roots.is_empty() {
                specs.push(KnownCacheSpec {
                    id: "browser_firefox".to_string(),
                    name: "Firefox Web Cache".to_string(),
                    description: "Cached web assets stored across Firefox profiles.".to_string(),
                    impact: "Sign-ins, cookies, bookmarks, history, and open tabs stay untouched."
                        .to_string(),
                    tier: CacheSafetyTier::Safe,
                    category: CacheCategory::Browser,
                    display_path: ff_profiles,
                    roots,
                    min_age_hours: None,
                });
            }
        }
    }

    // Discord pure caches
    if let Some(ref appdata) = env.appdata
        && let Some(discord_dir) = resolve_non_reparse_dir_chain(appdata, &["discord"])
    {
        let roots: Vec<PathBuf> = [
            allow_cache_subpath(&discord_dir, &["Cache", "Cache_Data"]),
            allow_cache_subpath(&discord_dir, &["Code Cache"]),
            allow_cache_subpath(&discord_dir, &["GPUCache"]),
        ]
        .into_iter()
        .flatten()
        .collect();

        if !roots.is_empty() {
            specs.push(KnownCacheSpec {
                id: "discord_cache".to_string(),
                name: "Discord App Cache".to_string(),
                description: "Cached media previews, scripts, and GPU shaders used by Discord."
                    .to_string(),
                impact: "Your login session, servers, and preferences stay untouched.".to_string(),
                tier: CacheSafetyTier::Safe,
                category: CacheCategory::System,
                display_path: discord_dir,
                roots,
                min_age_hours: None,
            });
        }
    }

    // Tier 1 Developer download/build caches (NOTE: global pnpm store is NEVER included here)
    if let Some(ref local) = env.local_appdata {
        let npm_local = allow_cache_subpath(local, &["npm-cache"]);
        let npm_roaming = env
            .appdata
            .as_deref()
            .and_then(|a| allow_cache_subpath(a, &["npm-cache"]));
        let npm_path = if npm_local
            .as_deref()
            .is_some_and(is_existing_non_reparse_dir)
        {
            npm_local
        } else if npm_roaming
            .as_deref()
            .is_some_and(is_existing_non_reparse_dir)
        {
            npm_roaming
        } else {
            npm_local
        };

        if let Some(npm_root) = npm_path {
            specs.push(KnownCacheSpec {
                id: "npm_cache".to_string(),
                name: "npm Cache".to_string(),
                description: "Downloaded npm package archives and registry metadata.".to_string(),
                impact: "Packages re-download automatically on your next install.".to_string(),
                tier: CacheSafetyTier::Safe,
                category: CacheCategory::Developer,
                display_path: npm_root.clone(),
                roots: vec![npm_root],
                min_age_hours: None,
            });
        }

        if let Some(pip_root) = allow_cache_subpath(local, &["pip", "Cache"]) {
            specs.push(KnownCacheSpec {
                id: "pip_cache".to_string(),
                name: "pip Wheel & HTTP Cache".to_string(),
                description: "Cached Python wheels and HTTP responses saved by pip.".to_string(),
                impact: "Wheels re-download automatically on your next pip install.".to_string(),
                tier: CacheSafetyTier::Safe,
                category: CacheCategory::Developer,
                display_path: pip_root.clone(),
                roots: vec![pip_root],
                min_age_hours: None,
            });
        }

        if let Some(nuget_http) = allow_cache_subpath(local, &["NuGet", "v3-cache"]) {
            specs.push(KnownCacheSpec {
                id: "nuget_cache".to_string(),
                name: "NuGet HTTP Cache".to_string(),
                description: "Cached .NET NuGet v3 index and package download responses."
                    .to_string(),
                impact: "Refreshes automatically on the next dotnet or NuGet restore.".to_string(),
                tier: CacheSafetyTier::Safe,
                category: CacheCategory::Developer,
                display_path: nuget_http.clone(),
                roots: vec![nuget_http],
                min_age_hours: None,
            });
        }

        if let Some(uv_root) = allow_cache_subpath(local, &["uv", "cache"]) {
            specs.push(KnownCacheSpec {
                id: "uv_cache".to_string(),
                name: "uv Package Cache".to_string(),
                description: "Cached Python wheels and metadata stored by uv.".to_string(),
                impact: "Rebuilds automatically the next time uv installs packages.".to_string(),
                tier: CacheSafetyTier::Safe,
                category: CacheCategory::Developer,
                display_path: uv_root.clone(),
                roots: vec![uv_root],
                min_age_hours: None,
            });
        }

        if let Some(yarn_root) = allow_cache_subpath(local, &["Yarn", "Cache"]) {
            specs.push(KnownCacheSpec {
                id: "yarn_cache".to_string(),
                name: "Yarn Cache".to_string(),
                description: "Downloaded JavaScript package archives cached by Yarn.".to_string(),
                impact: "Packages re-download automatically on your next yarn install.".to_string(),
                tier: CacheSafetyTier::Safe,
                category: CacheCategory::Developer,
                display_path: yarn_root.clone(),
                roots: vec![yarn_root],
                min_age_hours: None,
            });
        }

        if let Some(go_root) = allow_cache_subpath(local, &["go-build"]) {
            specs.push(KnownCacheSpec {
                id: "go_build_cache".to_string(),
                name: "Go Build Cache".to_string(),
                description: "Compiled Go package objects cached across local builds.".to_string(),
                impact: "Next Go build recompiles needed packages cleanly.".to_string(),
                tier: CacheSafetyTier::Safe,
                category: CacheCategory::Developer,
                display_path: go_root.clone(),
                roots: vec![go_root],
                min_age_hours: None,
            });
        }

        if let Some(sccache_root) = allow_cache_subpath(local, &["Mozilla", "sccache"]) {
            specs.push(KnownCacheSpec {
                id: "sccache".to_string(),
                name: "sccache Compilation Cache".to_string(),
                description: "Cached Rust and C/C++ object files stored by sccache.".to_string(),
                impact: "Next build recompiles cold artifacts and repopulates the cache."
                    .to_string(),
                tier: CacheSafetyTier::Safe,
                category: CacheCategory::Developer,
                display_path: sccache_root.clone(),
                roots: vec![sccache_root],
                min_age_hours: None,
            });
        }
    }

    if let Some(ref profile) = env.user_profile
        && let Some(bun_root) = allow_cache_subpath(profile, &[".bun", "install", "cache"])
    {
        specs.push(KnownCacheSpec {
            id: "bun_cache".to_string(),
            name: "Bun Install Cache".to_string(),
            description: "Downloaded JavaScript packages cached by Bun.".to_string(),
            impact: "Packages re-download automatically on your next bun install.".to_string(),
            tier: CacheSafetyTier::Safe,
            category: CacheCategory::Developer,
            display_path: bun_root.clone(),
            roots: vec![bun_root],
            min_age_hours: None,
        });
    }

    // -------------------------------------------------------------------------
    // Tier 2: Review (re-downloadable or rebuildable, with noticeable warm-up cost)
    // -------------------------------------------------------------------------
    if let Some(ref local) = env.local_appdata {
        if let Some(d3d_root) = allow_cache_subpath(local, &["D3DSCache"]) {
            specs.push(KnownCacheSpec {
                id: "directx_shaders".to_string(),
                name: "DirectX Shader Cache".to_string(),
                description: "Compiled DirectX shaders stored for games and 3D apps.".to_string(),
                impact: "Games may stutter briefly while shaders recompile on next launch."
                    .to_string(),
                tier: CacheSafetyTier::Review,
                category: CacheCategory::System,
                display_path: d3d_root.clone(),
                roots: vec![d3d_root],
                min_age_hours: None,
            });
        }

        let nvidia_roots: Vec<PathBuf> = [
            resolve_non_reparse_dir_chain(local, &["NVIDIA", "DXCache"]),
            resolve_non_reparse_dir_chain(local, &["NVIDIA", "GLCache"]),
            resolve_non_reparse_dir_chain(local, &["NVIDIA Corporation", "NV_Cache"]),
        ]
        .into_iter()
        .flatten()
        .collect();
        if let Some(first) = nvidia_roots.first().cloned() {
            specs.push(KnownCacheSpec {
                id: "nvidia_shaders".to_string(),
                name: "NVIDIA Shader Cache".to_string(),
                description: "Compiled GPU shaders cached by the NVIDIA graphics driver."
                    .to_string(),
                impact: "Games may stutter briefly while shaders recompile on next launch."
                    .to_string(),
                tier: CacheSafetyTier::Review,
                category: CacheCategory::System,
                display_path: first,
                roots: nvidia_roots,
                min_age_hours: None,
            });
        }

        let amd_roots: Vec<PathBuf> = [
            resolve_non_reparse_dir_chain(local, &["AMD", "DxCache"]),
            resolve_non_reparse_dir_chain(local, &["AMD", "GLCache"]),
        ]
        .into_iter()
        .flatten()
        .collect();
        if let Some(first) = amd_roots.first().cloned() {
            specs.push(KnownCacheSpec {
                id: "amd_shaders".to_string(),
                name: "AMD Shader Cache".to_string(),
                description: "Compiled GPU shaders cached by the AMD graphics driver.".to_string(),
                impact: "Games may stutter briefly while shaders recompile on next launch."
                    .to_string(),
                tier: CacheSafetyTier::Review,
                category: CacheCategory::System,
                display_path: first,
                roots: amd_roots,
                min_age_hours: None,
            });
        }

        if let Some(intel_root) = resolve_non_reparse_dir_chain(local, &["Intel", "ShaderCache"]) {
            specs.push(KnownCacheSpec {
                id: "intel_shaders".to_string(),
                name: "Intel Shader Cache".to_string(),
                description: "Compiled GPU shaders cached by the Intel graphics driver."
                    .to_string(),
                impact: "Games and apps may take slightly longer to warm up on next launch."
                    .to_string(),
                tier: CacheSafetyTier::Review,
                category: CacheCategory::System,
                display_path: intel_root.clone(),
                roots: vec![intel_root],
                min_age_hours: None,
            });
        }
    }

    let cargo_home = env
        .cargo_home
        .clone()
        .or_else(|| env.user_profile.as_ref().map(|p| p.join(".cargo")));
    if let Some(ref cargo) = cargo_home {
        if let Some(cargo_cache_root) = allow_cache_subpath(cargo, &["registry", "cache"]) {
            specs.push(KnownCacheSpec {
                id: "cargo_cache".to_string(),
                name: "Cargo Registry Cache".to_string(),
                description: "Downloaded Rust crate archives cached by Cargo.".to_string(),
                impact: "Crates re-download from crates.io when next needed.".to_string(),
                tier: CacheSafetyTier::Review,
                category: CacheCategory::Developer,
                display_path: cargo_cache_root.clone(),
                roots: vec![cargo_cache_root],
                min_age_hours: None,
            });
        }

        let cargo_src_roots: Vec<PathBuf> = [
            allow_cache_subpath(cargo, &["registry", "src"]),
            allow_cache_subpath(cargo, &["git", "checkouts"]),
        ]
        .into_iter()
        .flatten()
        .collect();
        if !cargo_src_roots.is_empty() {
            let display_path = cargo_src_roots
                .iter()
                .find(|p| is_existing_non_reparse_dir(p))
                .cloned()
                .unwrap_or_else(|| cargo_src_roots[0].clone());
            specs.push(KnownCacheSpec {
                id: "cargo_src".to_string(),
                name: "Cargo Unpacked Sources".to_string(),
                description: "Unpacked Rust registry sources and Git dependency checkouts."
                    .to_string(),
                impact: "Cargo re-extracts or re-fetches sources on the next build.".to_string(),
                tier: CacheSafetyTier::Review,
                category: CacheCategory::Developer,
                display_path,
                roots: cargo_src_roots,
                min_age_hours: None,
            });
        }
    }

    if let Some(ref profile) = env.user_profile
        && let Some(nuget_pkgs) = allow_cache_subpath(profile, &[".nuget", "packages"])
    {
        specs.push(KnownCacheSpec {
            id: "nuget_packages".to_string(),
            name: "NuGet Global Packages".to_string(),
            description: "Extracted .NET packages shared across local solutions.".to_string(),
            impact: "Solutions will re-download required packages on the next dotnet restore."
                .to_string(),
            tier: CacheSafetyTier::Review,
            category: CacheCategory::Developer,
            display_path: nuget_pkgs.clone(),
            roots: vec![nuget_pkgs],
            min_age_hours: None,
        });
    }

    if let Some(ref local) = env.local_appdata
        && let Some(pw_root) = allow_cache_subpath(local, &["ms-playwright"])
    {
        specs.push(KnownCacheSpec {
            id: "playwright_browsers".to_string(),
            name: "Playwright Browsers".to_string(),
            description: "Downloaded browser binaries used by Playwright test suites.".to_string(),
            impact: "Requires running playwright install again before end-to-end tests."
                .to_string(),
            tier: CacheSafetyTier::Review,
            category: CacheCategory::Developer,
            display_path: pw_root.clone(),
            roots: vec![pw_root],
            min_age_hours: None,
        });
    }

    if let Some(ref profile) = env.user_profile {
        if let Some(gradle_root) = allow_cache_subpath(profile, &[".gradle", "caches"]) {
            specs.push(KnownCacheSpec {
                id: "gradle_caches".to_string(),
                name: "Gradle Caches".to_string(),
                description: "Downloaded dependencies and build caches stored by Gradle."
                    .to_string(),
                impact: "Gradle re-downloads dependencies on the next build.".to_string(),
                tier: CacheSafetyTier::Review,
                category: CacheCategory::Developer,
                display_path: gradle_root.clone(),
                roots: vec![gradle_root],
                min_age_hours: None,
            });
        }

        if let Some(maven_root) = allow_cache_subpath(profile, &[".m2", "repository"]) {
            specs.push(KnownCacheSpec {
                id: "maven_repository".to_string(),
                name: "Maven Local Repository".to_string(),
                description: "Downloaded JAR artifacts cached locally by Apache Maven.".to_string(),
                impact: "Maven re-downloads project dependencies on the next build.".to_string(),
                tier: CacheSafetyTier::Review,
                category: CacheCategory::Developer,
                display_path: maven_root.clone(),
                roots: vec![maven_root],
                min_age_hours: None,
            });
        }

        let ai_roots: Vec<PathBuf> = [
            resolve_non_reparse_dir_chain(profile, &[".cache", "huggingface"]),
            resolve_non_reparse_dir_chain(profile, &[".cache", "torch"]),
        ]
        .into_iter()
        .flatten()
        .collect();
        if let Some(first) = ai_roots.first().cloned() {
            specs.push(KnownCacheSpec {
                id: "ai_model_caches".to_string(),
                name: "AI Model Caches".to_string(),
                description: "Downloaded model weights cached by Hugging Face and PyTorch."
                    .to_string(),
                impact: "Large models will need to be downloaded again before next local use."
                    .to_string(),
                tier: CacheSafetyTier::Review,
                category: CacheCategory::Developer,
                display_path: first,
                roots: ai_roots,
                min_age_hours: None,
            });
        }
    }

    specs
}

pub fn default_known_cache_targets(temp_min_age_hours: u32) -> Vec<KnownCacheSpec> {
    build_known_cache_targets_from_env(&KnownCacheEnv::from_process_env(), temp_min_age_hours)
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

#[cfg(windows)]
mod win32_impl {
    use std::collections::HashSet;
    use std::ffi::OsString;
    use std::mem::size_of;
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use std::sync::Mutex;

    use jiff::Timestamp;
    use windows::Win32::Foundation::{
        CloseHandle, ERROR_ACCESS_DENIED, ERROR_FILE_NOT_FOUND, ERROR_INSUFFICIENT_BUFFER,
        ERROR_INVALID_PARAMETER, ERROR_MORE_DATA, ERROR_NO_MORE_FILES, ERROR_NO_MORE_ITEMS,
        ERROR_SUCCESS, FILETIME, GetLastError, HANDLE, NO_ERROR, RPC_E_CHANGED_MODE, SetLastError,
    };
    use windows::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_COMPRESSED, FILE_ATTRIBUTE_SPARSE_FILE, GetCompressedFileSizeW,
        GetDiskFreeSpaceExW, INVALID_FILE_SIZE,
    };
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoCreateInstance,
        CoInitializeEx, CoTaskMemFree, CoUninitialize, IPersistFile, STGM_READ,
    };
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    use windows::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_SET_VALUE, REG_BINARY,
        REG_DWORD, REG_EXPAND_SZ, REG_OPTION_NON_VOLATILE, REG_QWORD, REG_SZ, REG_VALUE_TYPE,
        RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegEnumKeyExW, RegEnumValueW, RegOpenKeyExW,
        RegQueryInfoKeyW, RegQueryValueExW, RegSetValueExW,
    };
    use windows::Win32::System::Threading::{
        GetProcessTimes, GetSystemTimes, OpenProcess, PROCESS_NAME_WIN32,
        PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    };
    use windows::Win32::UI::Shell::Common::ITEMIDLIST;
    use windows::Win32::UI::Shell::{
        FOLDERID_CommonStartup, FOLDERID_Downloads, FOLDERID_Startup, ILCreateFromPathW, ILFree,
        IShellLinkW, KF_FLAG_DEFAULT, SHGetKnownFolderPath, SHLoadIndirectString,
        SHOpenFolderAndSelectItems, SHQUERYRBINFO, SHQueryRecycleBinW, SLGP_RAWPATH, ShellExecuteW,
        ShellLink,
    };
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::{GUID, Interface, PCWSTR, PWSTR, w};

    use crate::core::error::ErrorCode;
    use crate::core::platform::cpu_tracker::{CpuDeltaTracker, CpuTickContext, ProcessCacheKey};
    use crate::core::platform::strip_verbatim_prefix;

    use super::*;

    const RUN_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const RUN_WOW64_SUBKEY: &str = r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run";
    const STARTUP_APPROVED_RUN_SUBKEY: &str =
        r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
    const STARTUP_APPROVED_RUN32_SUBKEY: &str =
        r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run32";
    const STARTUP_APPROVED_FOLDER_SUBKEY: &str =
        r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\StartupFolder";
    const MSIX_REPO_PACKAGES_SUBKEY: &str = r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\Repository\Packages";
    const MSIX_SYSTEM_APP_DATA_SUBKEY: &str = r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\SystemAppData";
    const MAX_ENUM_ENTRIES: u32 = 512;
    const MAX_MSIX_PACKAGES: u32 = 1024;
    const MAX_MSIX_TASKS_PER_PACKAGE: u32 = 32;
    const MAX_MORE_DATA_RETRIES: usize = 10;
    const MAX_IMAGE_PATH_CHARS: usize = 32_768;
    const RECYCLE_BIN_CHUNK_SIZE: usize = 256;
    const WIN32_ERROR_DIR_NOT_EMPTY: i32 = 145;

    #[expect(
        clippy::permissions_set_readonly_false,
        reason = "Windows-only module: clearing FILE_ATTRIBUTE_READONLY before delete does not alter NTFS ACLs, and Unix PermissionsExt does not exist on Windows"
    )]
    fn clear_readonly_if_set(path: &Path, meta: &std::fs::Metadata) {
        let mut perms = meta.permissions();
        if perms.readonly() {
            perms.set_readonly(false);
            let _ = std::fs::set_permissions(path, perms);
        }
    }

    fn delete_chunk_on_sta(chunk: &[(PathBuf, PathBuf)]) -> Vec<DeleteStatus> {
        let batch_err = match trash::delete_all(chunk.iter().map(|(_, clean)| clean)) {
            Ok(()) => return vec![DeleteStatus::Deleted; chunk.len()],
            Err(err) => err,
        };

        let mut statuses = vec![DeleteStatus::Deleted; chunk.len()];
        let survivors: Vec<usize> = chunk
            .iter()
            .enumerate()
            .filter(|(_, (orig, _))| path_may_still_exist(orig))
            .map(|(idx, _)| idx)
            .collect();

        if survivors.is_empty() {
            return statuses;
        }

        if chunk.len() == 1 {
            statuses[0] = classify_trash_err(&batch_err);
            return statuses;
        }

        // If some paths vanished concurrently (e.g. temp files deleted mid-batch) or were already
        // removed before an item error, retry `trash::delete_all` once on the surviving subset.
        let remaining: Vec<usize> = if survivors.len() < chunk.len() {
            match trash::delete_all(survivors.iter().map(|&idx| &chunk[idx].1)) {
                Ok(()) => return statuses,
                Err(retry_err) => {
                    if survivors.len() == 1 {
                        let idx = survivors[0];
                        if path_may_still_exist(&chunk[idx].0) {
                            statuses[idx] = classify_trash_err(&retry_err);
                        }
                        return statuses;
                    }
                    survivors
                        .into_iter()
                        .filter(|&idx| path_may_still_exist(&chunk[idx].0))
                        .collect()
                }
            }
        } else {
            survivors
        };

        // Classify each remaining survivor individually so unlocked items still succeed and
        // every locked/inaccessible item gets its exact per-item HRESULT classification.
        for idx in remaining {
            if let Err(err) = trash::delete(&chunk[idx].1)
                && path_may_still_exist(&chunk[idx].0)
            {
                statuses[idx] = classify_trash_err(&err);
            }
        }

        statuses
    }

    struct DirDeleteFrame {
        path: PathBuf,
        parent_idx: Option<usize>,
        visited: bool,
        child_locked: bool,
        child_other_failure: bool,
    }

    fn delete_permanently_safe(path: &Path) -> DeleteStatus {
        delete_permanently_safe_with_pre_readdir_hook(path, |_| {})
    }

    pub(super) fn delete_permanently_safe_with_pre_readdir_hook(
        path: &Path,
        mut before_read_dir: impl FnMut(&Path),
    ) -> DeleteStatus {
        // Strip trailing separators / `.` so `symlink_metadata` inspects a junction itself
        // rather than traversing through a trailing backslash on Windows.
        let root: PathBuf = path.components().collect();
        let root_meta = match std::fs::symlink_metadata(&root) {
            Ok(meta) => meta,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                return DeleteStatus::Deleted;
            }
            Err(err) => return classify_io_delete_err(&err),
        };

        if is_reparse_or_symlink_meta(&root_meta) {
            tracing::warn!(
                path = %path.display(),
                "Refused to permanently delete symbolic link or reparse point"
            );
            return DeleteStatus::Failed(
                "Skipped protected link or shortcut for safety.".to_string(),
            );
        }

        if !root_meta.is_dir() {
            clear_readonly_if_set(&root, &root_meta);
            return match std::fs::remove_file(&root) {
                Ok(()) => DeleteStatus::Deleted,
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => DeleteStatus::Deleted,
                Err(err) => classify_io_delete_err(&err),
            };
        }

        let mut stack = vec![DirDeleteFrame {
            path: root,
            parent_idx: None,
            visited: false,
            child_locked: false,
            child_other_failure: false,
        }];
        let mut first_locked: Option<String> = None;
        let mut first_failure: Option<String> = None;

        while let Some(top_idx) = stack.len().checked_sub(1) {
            if !stack[top_idx].visited {
                stack[top_idx].visited = true;
                let dir_path = stack[top_idx].path.clone();

                before_read_dir(&dir_path);

                // Re-verify immediately before `read_dir` to close the TOCTOU window where
                // a queued subdirectory is replaced by a junction or symlink before traversal.
                match std::fs::symlink_metadata(&dir_path) {
                    Ok(dir_meta) => {
                        if is_reparse_or_symlink_meta(&dir_meta) {
                            tracing::warn!(
                                path = %dir_path.display(),
                                "Refused to descend into symbolic link or reparse point during permanent delete"
                            );
                            stack[top_idx].child_other_failure = true;
                            first_failure.get_or_insert_with(|| {
                                "Skipped protected link or shortcut for safety.".to_string()
                            });
                            continue;
                        }
                        if !dir_meta.is_dir() {
                            stack[top_idx].child_other_failure = true;
                            first_failure.get_or_insert_with(|| {
                                "Directory changed unexpectedly during permanent deletion."
                                    .to_string()
                            });
                            continue;
                        }
                    }
                    Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
                    Err(err) => {
                        match classify_io_delete_err(&err) {
                            DeleteStatus::Locked(msg) => {
                                stack[top_idx].child_locked = true;
                                first_locked.get_or_insert(msg);
                            }
                            DeleteStatus::Failed(msg) => {
                                stack[top_idx].child_other_failure = true;
                                first_failure.get_or_insert(msg);
                            }
                            DeleteStatus::Deleted => {}
                        }
                        continue;
                    }
                }

                let entries = match std::fs::read_dir(&dir_path) {
                    Ok(entries) => entries,
                    Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
                    Err(err) => {
                        match classify_io_delete_err(&err) {
                            DeleteStatus::Locked(msg) => {
                                stack[top_idx].child_locked = true;
                                first_locked.get_or_insert(msg);
                            }
                            DeleteStatus::Failed(msg) => {
                                stack[top_idx].child_other_failure = true;
                                first_failure.get_or_insert(msg);
                            }
                            DeleteStatus::Deleted => {}
                        }
                        continue;
                    }
                };

                let mut child_dirs: Vec<PathBuf> = Vec::new();
                for entry_res in entries {
                    let entry = match entry_res {
                        Ok(entry) => entry,
                        Err(err) => {
                            match classify_io_delete_err(&err) {
                                DeleteStatus::Locked(msg) => {
                                    stack[top_idx].child_locked = true;
                                    first_locked.get_or_insert(msg);
                                }
                                DeleteStatus::Failed(msg) => {
                                    stack[top_idx].child_other_failure = true;
                                    first_failure.get_or_insert(msg);
                                }
                                DeleteStatus::Deleted => {}
                            }
                            continue;
                        }
                    };

                    let child_path = entry.path();
                    let child_meta = match std::fs::symlink_metadata(&child_path) {
                        Ok(meta) => meta,
                        Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
                        Err(err) => {
                            match classify_io_delete_err(&err) {
                                DeleteStatus::Locked(msg) => {
                                    stack[top_idx].child_locked = true;
                                    first_locked.get_or_insert(msg);
                                }
                                DeleteStatus::Failed(msg) => {
                                    stack[top_idx].child_other_failure = true;
                                    first_failure.get_or_insert(msg);
                                }
                                DeleteStatus::Deleted => {}
                            }
                            continue;
                        }
                    };

                    if is_reparse_or_symlink_meta(&child_meta) {
                        tracing::warn!(
                            path = %child_path.display(),
                            "Refused to permanently delete nested symbolic link or reparse point"
                        );
                        stack[top_idx].child_other_failure = true;
                        first_failure.get_or_insert_with(|| {
                            "Skipped protected link or shortcut for safety.".to_string()
                        });
                        continue;
                    }

                    if child_meta.is_dir() {
                        child_dirs.push(child_path);
                    } else {
                        clear_readonly_if_set(&child_path, &child_meta);
                        if let Err(err) = std::fs::remove_file(&child_path)
                            && err.kind() != std::io::ErrorKind::NotFound
                        {
                            match classify_io_delete_err(&err) {
                                DeleteStatus::Locked(msg) => {
                                    stack[top_idx].child_locked = true;
                                    first_locked.get_or_insert(msg);
                                }
                                DeleteStatus::Failed(msg) => {
                                    stack[top_idx].child_other_failure = true;
                                    first_failure.get_or_insert(msg);
                                }
                                DeleteStatus::Deleted => {}
                            }
                        }
                    }
                }

                for child_dir in child_dirs {
                    stack.push(DirDeleteFrame {
                        path: child_dir,
                        parent_idx: Some(top_idx),
                        visited: false,
                        child_locked: false,
                        child_other_failure: false,
                    });
                }
            } else if let Some(frame) = stack.pop() {
                let mut frame_locked = frame.child_locked;
                let mut frame_other = frame.child_other_failure;
                let mut remove_err: Option<std::io::Error> = None;

                match std::fs::symlink_metadata(&frame.path) {
                    Ok(meta) => {
                        if is_reparse_or_symlink_meta(&meta) {
                            tracing::warn!(
                                path = %frame.path.display(),
                                "Refused to permanently delete symbolic link or reparse point"
                            );
                            frame_other = true;
                            first_failure.get_or_insert_with(|| {
                                "Skipped protected link or shortcut for safety.".to_string()
                            });
                        } else {
                            clear_readonly_if_set(&frame.path, &meta);
                            if let Err(err) = std::fs::remove_dir(&frame.path)
                                && err.kind() != std::io::ErrorKind::NotFound
                            {
                                remove_err = Some(err);
                            }
                        }
                    }
                    Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                    Err(err) => {
                        remove_err = Some(err);
                    }
                }

                if let Some(err) = remove_err {
                    if err.raw_os_error() == Some(WIN32_ERROR_DIR_NOT_EMPTY) {
                        if !frame_locked && !frame_other {
                            tracing::debug!(
                                path = %frame.path.display(),
                                error = %err,
                                "Directory remained non-empty during permanent delete"
                            );
                            frame_other = true;
                            first_failure.get_or_insert_with(|| {
                                "Directory could not be removed because some items remained inside."
                                    .to_string()
                            });
                        }
                    } else {
                        match classify_io_delete_err(&err) {
                            DeleteStatus::Locked(msg) => {
                                frame_locked = true;
                                first_locked.get_or_insert(msg);
                            }
                            DeleteStatus::Failed(msg) => {
                                frame_other = true;
                                first_failure.get_or_insert(msg);
                            }
                            DeleteStatus::Deleted => {}
                        }
                    }

                    if let Some(parent) = frame.parent_idx.and_then(|idx| stack.get_mut(idx)) {
                        parent.child_locked |= frame_locked;
                        parent.child_other_failure |= frame_other;
                    } else if frame_other {
                        return DeleteStatus::Failed(first_failure.unwrap_or_else(|| {
                            "Unable to permanently delete directory.".to_string()
                        }));
                    } else if frame_locked {
                        return DeleteStatus::Locked(first_locked.unwrap_or_else(|| {
                            "Directory contains files currently in use by another app.".to_string()
                        }));
                    } else {
                        return DeleteStatus::Failed(
                            "Unable to permanently delete directory.".to_string(),
                        );
                    }
                } else if frame_other || frame_locked {
                    // Propagate reparse refusal if directory itself was turned into a reparse point.
                    if let Some(parent) = frame.parent_idx.and_then(|idx| stack.get_mut(idx)) {
                        parent.child_locked |= frame_locked;
                        parent.child_other_failure |= frame_other;
                    } else if path_may_still_exist(&frame.path) {
                        if frame_other {
                            return DeleteStatus::Failed(first_failure.unwrap_or_else(|| {
                                "Unable to permanently delete directory.".to_string()
                            }));
                        }
                        return DeleteStatus::Locked(first_locked.unwrap_or_else(|| {
                            "Directory contains files currently in use by another app.".to_string()
                        }));
                    }
                }
            }
        }

        DeleteStatus::Deleted
    }

    struct HKeyGuard(HKEY);

    impl Drop for HKeyGuard {
        fn drop(&mut self) {
            if !self.0.is_invalid() {
                // SAFETY: `self.0` was opened via `RegOpenKeyExW` and is closed once on drop.
                unsafe {
                    let _ = RegCloseKey(self.0);
                }
            }
        }
    }

    struct CoTaskMemPwstrGuard(PWSTR);

    impl Drop for CoTaskMemPwstrGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: `self.0` was allocated by `SHGetKnownFolderPath` via the COM task
                // allocator and is freed exactly once with `CoTaskMemFree` on drop.
                unsafe {
                    CoTaskMemFree(Some(self.0.0.cast::<std::ffi::c_void>().cast_const()));
                }
            }
        }
    }

    fn known_folder_path(folder_id: &GUID) -> Option<PathBuf> {
        // SAFETY: `folder_id` references a valid static `KNOWNFOLDERID` GUID. On success,
        // `SHGetKnownFolderPath` returns a COM-allocated NUL-terminated UTF-16 path owned
        // immediately by `CoTaskMemPwstrGuard`.
        let raw_ptr = unsafe { SHGetKnownFolderPath(folder_id, KF_FLAG_DEFAULT, None) }.ok()?;
        let guard = CoTaskMemPwstrGuard(raw_ptr);
        if guard.0.is_null() {
            return None;
        }
        // SAFETY: `guard.0` is non-null, NUL-terminated UTF-16, and remains live until `guard` drops.
        let wide = unsafe { guard.0.as_wide() };
        if wide.is_empty() {
            return None;
        }
        Some(PathBuf::from(OsString::from_wide(wide)))
    }

    fn open_hkcu_run_write(action_label: &str) -> Result<HKeyGuard, AppError> {
        let wide_subkey = to_wide_null(RUN_SUBKEY);
        let mut hkey = HKEY::default();
        // SAFETY: `wide_subkey` is NUL-terminated UTF-16; opens current user's Run key for writing.
        let open_res = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(wide_subkey.as_ptr()),
                Some(0),
                KEY_SET_VALUE,
                &mut hkey,
            )
        };
        if open_res != ERROR_SUCCESS {
            return Err(AppError::internal(
                ErrorCode::RegistryError,
                format!("Failed to open current-user Startup registry key for {action_label}."),
            )
            .with_detail(format!("win32_error={}", open_res.0)));
        }
        Ok(HKeyGuard(hkey))
    }

    fn enumerate_run_key(
        root: HKEY,
        subkey: &str,
        source: StartupSource,
        location_label: &str,
        out: &mut Vec<RawRegistryStartupEntry>,
    ) -> Result<(), AppError> {
        let wide_subkey = to_wide_null(subkey);
        let mut hkey = HKEY::default();
        // SAFETY: `wide_subkey` is NUL-terminated UTF-16; `hkey` receives the opened handle on success.
        let open_res = unsafe {
            RegOpenKeyExW(
                root,
                PCWSTR(wide_subkey.as_ptr()),
                Some(0),
                KEY_READ,
                &mut hkey,
            )
        };
        if open_res == ERROR_FILE_NOT_FOUND || open_res == ERROR_ACCESS_DENIED {
            return Ok(());
        }
        if open_res != ERROR_SUCCESS {
            return Err(AppError::internal(
                ErrorCode::RegistryError,
                format!("Failed to open startup key '{location_label}'"),
            )
            .with_detail(format!("win32_error={}", open_res.0)));
        }

        let guard = HKeyGuard(hkey);

        let mut max_value_name_len: u32 = 0;
        let mut max_value_data_len: u32 = 0;
        // SAFETY: `guard.0` is an open `KEY_READ` handle; output pointers are valid stack locals.
        let info_res = unsafe {
            RegQueryInfoKeyW(
                guard.0,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                Some(&mut max_value_name_len),
                Some(&mut max_value_data_len),
                None,
                None,
            )
        };

        let initial_name_cap = if info_res == ERROR_SUCCESS {
            (max_value_name_len as usize)
                .saturating_add(1)
                .clamp(DEFAULT_NAME_BUF_UNITS, MAX_REG_NAME_BUF_UNITS)
        } else {
            DEFAULT_NAME_BUF_UNITS
        };
        let initial_data_cap = if info_res == ERROR_SUCCESS {
            (max_value_data_len as usize)
                .saturating_add(2)
                .clamp(DEFAULT_DATA_BUF_BYTES, MAX_REG_DATA_BUF_BYTES)
        } else {
            DEFAULT_DATA_BUF_BYTES
        };

        let mut name_buf = vec![0_u16; initial_name_cap];
        let mut data_buf = vec![0_u8; initial_data_cap];

        for index in 0..MAX_ENUM_ENTRIES {
            let mut status = ERROR_SUCCESS;
            let mut name_len: u32 = 0;
            let mut value_type: u32 = 0;
            let mut data_len: u32 = 0;

            for _attempt in 0..=MAX_MORE_DATA_RETRIES {
                name_len = u32::try_from(name_buf.len()).unwrap_or(u32::MAX);
                value_type = 0;
                data_len = u32::try_from(data_buf.len()).unwrap_or(u32::MAX);

                // SAFETY: Buffers and length pointers are valid for the duration of `RegEnumValueW`.
                status = unsafe {
                    RegEnumValueW(
                        guard.0,
                        index,
                        Some(PWSTR(name_buf.as_mut_ptr())),
                        &mut name_len,
                        None,
                        Some(&mut value_type),
                        Some(data_buf.as_mut_ptr()),
                        Some(&mut data_len),
                    )
                };

                if status == ERROR_MORE_DATA {
                    if !grow_reg_enum_buffers(&mut name_buf, &mut data_buf, data_len) {
                        break;
                    }
                    continue;
                }
                break;
            }

            if status == ERROR_NO_MORE_ITEMS {
                break;
            }
            if status != ERROR_SUCCESS {
                continue;
            }

            let reg_type = REG_VALUE_TYPE(value_type);
            if reg_type != REG_SZ && reg_type != REG_EXPAND_SZ {
                continue;
            }

            let name_units = (name_len as usize).min(name_buf.len());
            let name = String::from_utf16_lossy(&name_buf[..name_units]);
            // Skip only the unnamed `(Default)` value; preserve whitespace-only value names.
            if name.is_empty() {
                continue;
            }
            let data_bytes = (data_len as usize).min(data_buf.len());
            let command = decode_reg_string(&data_buf[..data_bytes]);

            out.push(RawRegistryStartupEntry {
                source,
                name,
                command,
                location: location_label.to_string(),
                expand_env: reg_type == REG_EXPAND_SZ,
            });
        }

        Ok(())
    }

    struct ComGuard(bool);

    impl ComGuard {
        fn init_sta() -> Result<Self, AppError> {
            // SAFETY: Standard per-thread COM STA initialization with null reserved pointer.
            let hr =
                unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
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

    fn reveal_path_on_sta(clean_path: &str) -> Result<(), AppError> {
        let _com = ComGuard::init_sta()?;
        let normalized: PathBuf = Path::new(clean_path).components().collect();
        let meta = std::fs::symlink_metadata(&normalized).map_err(|err| {
            if err.kind() == std::io::ErrorKind::NotFound {
                AppError::user(
                    ErrorCode::InvalidInput,
                    "Target path no longer exists on disk.",
                )
                .with_detail(err.to_string())
            } else {
                AppError::user(
                    ErrorCode::PathNotAllowed,
                    "Unable to inspect path before opening File Explorer.",
                )
                .with_detail(err.to_string())
            }
        })?;

        if is_reparse_or_symlink_meta(&meta) {
            return Err(AppError::user(
                ErrorCode::PathNotAllowed,
                "Refused to reveal a symlink or NTFS junction in File Explorer.",
            ));
        }

        let normalized_str = normalized.to_string_lossy();
        let wide = to_wide_null(&normalized_str);
        if meta.is_dir() {
            // SAFETY: `wide` is a valid NUL-terminated UTF-16 directory path, `w!("explore")`
            // is a static UTF-16 verb, and we are running on a COM STA thread.
            let ret = unsafe {
                ShellExecuteW(
                    None,
                    w!("explore"),
                    PCWSTR(wide.as_ptr()),
                    PCWSTR::null(),
                    PCWSTR::null(),
                    SW_SHOWNORMAL,
                )
            };
            if (ret.0 as isize) <= 32 {
                return Err(AppError::internal(
                    ErrorCode::Internal,
                    "Failed to open folder in Windows File Explorer.",
                )
                .with_detail(format!("shell_execute_code={}", ret.0 as isize)));
            }
            return Ok(());
        }

        if !meta.is_file() {
            return Err(AppError::user(
                ErrorCode::PathNotAllowed,
                "Only regular files and directories can be revealed in File Explorer.",
            ));
        }

        // SAFETY: `wide` is a valid NUL-terminated UTF-16 file path. `ILCreateFromPathW`
        // returns either null or an owned PIDL immediately wrapped in `PidlGuard`.
        let raw_pidl = unsafe { ILCreateFromPathW(PCWSTR(wide.as_ptr())) };
        if raw_pidl.is_null() {
            return Err(AppError::internal(
                ErrorCode::Internal,
                "Failed to locate item in Windows File Explorer.",
            )
            .with_detail(clean_path.to_string()));
        }
        let pidl = PidlGuard(raw_pidl);

        // SAFETY: `pidl.0` is a valid non-null PIDL pointing to an existing regular file on an STA
        // thread; passing `apidl = None` opens the parent folder and selects that exact item.
        unsafe { SHOpenFolderAndSelectItems(pidl.0.cast_const(), None, 0) }.map_err(|err| {
            AppError::internal(ErrorCode::Internal, "Failed to open File Explorer.")
                .with_detail(err.to_string())
        })?;
        Ok(())
    }

    fn open_recycle_bin_on_sta() -> Result<(), AppError> {
        let _com = ComGuard::init_sta()?;
        // SAFETY: `w!("open")` and `w!("shell:RecycleBinFolder")` are static NUL-terminated
        // UTF-16 strings invoked on a COM STA thread.
        let ret = unsafe {
            ShellExecuteW(
                None,
                w!("open"),
                w!("shell:RecycleBinFolder"),
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            )
        };
        if (ret.0 as isize) <= 32 {
            return Err(AppError::internal(
                ErrorCode::Internal,
                "Failed to open Windows Recycle Bin.",
            )
            .with_detail(format!("shell_execute_code={}", ret.0 as isize)));
        }
        Ok(())
    }

    fn open_startup_settings_on_sta() -> Result<(), AppError> {
        let _com = ComGuard::init_sta()?;
        // SAFETY: `w!("open")` and `w!("ms-settings:startupapps")` are static NUL-terminated
        // UTF-16 strings invoked on a COM STA thread.
        let ret = unsafe {
            ShellExecuteW(
                None,
                w!("open"),
                w!("ms-settings:startupapps"),
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            )
        };
        if (ret.0 as isize) <= 32 {
            return Err(AppError::internal(
                ErrorCode::Internal,
                "Failed to open Windows Startup Settings.",
            )
            .with_detail(format!("shell_execute_code={}", ret.0 as isize)));
        }
        Ok(())
    }

    fn resolve_shortcut_target_on_sta(clean_path: &str) -> Option<PathBuf> {
        let _com = ComGuard::init_sta().ok()?;
        // SAFETY: COM STA is initialized on this thread; `ShellLink` is a standard Windows Shell
        // CLSID instantiated strictly in-process for read-only `.lnk` inspection.
        let shell_link: IShellLinkW =
            unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }.ok()?;
        let persist: IPersistFile = shell_link.cast().ok()?;
        let wide_path = to_wide_null(clean_path);
        // SAFETY: `wide_path` is a valid NUL-terminated UTF-16 path; `STGM_READ` opens the
        // shortcut file strictly read-only without resolving or triggering MSI repair.
        unsafe { persist.Load(PCWSTR(wide_path.as_ptr()), STGM_READ) }.ok()?;

        let mut target_buf = [0_u16; 1024];
        // SAFETY: `target_buf` is a valid writable UTF-16 buffer; `SLGP_RAWPATH` avoids
        // network/filesystem resolution and returns the stored path string.
        unsafe {
            shell_link.GetPath(
                &mut target_buf,
                std::ptr::null_mut(),
                SLGP_RAWPATH.0.cast_unsigned(),
            )
        }
        .ok()?;

        let end = target_buf
            .iter()
            .position(|&unit| unit == 0)
            .unwrap_or(target_buf.len());
        if end == 0 {
            return None;
        }
        let target = String::from_utf16_lossy(&target_buf[..end]);
        let trimmed = target.trim();
        (!trimmed.is_empty()).then(|| PathBuf::from(trimmed))
    }

    fn startup_approved_key_location(scope: StartupApprovedScope) -> (HKEY, &'static str) {
        match scope {
            StartupApprovedScope::HkcuRun => (HKEY_CURRENT_USER, STARTUP_APPROVED_RUN_SUBKEY),
            StartupApprovedScope::HkcuStartupFolder => {
                (HKEY_CURRENT_USER, STARTUP_APPROVED_FOLDER_SUBKEY)
            }
            StartupApprovedScope::HklmRun => (HKEY_LOCAL_MACHINE, STARTUP_APPROVED_RUN_SUBKEY),
            StartupApprovedScope::HklmRun32 => (HKEY_LOCAL_MACHINE, STARTUP_APPROVED_RUN32_SUBKEY),
            StartupApprovedScope::HklmStartupFolder => {
                (HKEY_LOCAL_MACHINE, STARTUP_APPROVED_FOLDER_SUBKEY)
            }
        }
    }

    fn validate_registry_key_segment(segment: &str, label: &str) -> Result<(), AppError> {
        if segment.is_empty()
            || segment.contains('\\')
            || segment.contains('/')
            || segment.contains('\0')
        {
            return Err(AppError::user(
                ErrorCode::InvalidInput,
                format!("Invalid startup {label}."),
            ));
        }
        Ok(())
    }

    fn enumerate_subkey_names(
        root: HKEY,
        subkey: &str,
        max_entries: u32,
    ) -> Result<Vec<String>, AppError> {
        let wide_subkey = to_wide_null(subkey);
        let mut hkey = HKEY::default();
        // SAFETY: `wide_subkey` is NUL-terminated UTF-16; opens key read-only.
        let open_res = unsafe {
            RegOpenKeyExW(
                root,
                PCWSTR(wide_subkey.as_ptr()),
                Some(0),
                KEY_READ,
                &mut hkey,
            )
        };
        if open_res == ERROR_FILE_NOT_FOUND || open_res == ERROR_ACCESS_DENIED {
            return Ok(Vec::new());
        }
        if open_res != ERROR_SUCCESS {
            return Err(AppError::internal(
                ErrorCode::RegistryError,
                "Failed to open Windows startup registry key.",
            )
            .with_detail(format!("win32_error={}", open_res.0)));
        }
        let guard = HKeyGuard(hkey);

        let mut names = Vec::new();
        let mut name_buf = vec![0_u16; DEFAULT_NAME_BUF_UNITS];

        for index in 0..max_entries {
            let mut status = ERROR_SUCCESS;
            let mut name_len: u32 = 0;

            for _attempt in 0..=MAX_MORE_DATA_RETRIES {
                name_len = u32::try_from(name_buf.len()).unwrap_or(u32::MAX);
                // SAFETY: `guard.0` is an open `KEY_READ` handle and `name_buf` is writable for `name_len` code units.
                status = unsafe {
                    RegEnumKeyExW(
                        guard.0,
                        index,
                        Some(PWSTR(name_buf.as_mut_ptr())),
                        &mut name_len,
                        None,
                        None,
                        None,
                        None,
                    )
                };
                if status == ERROR_MORE_DATA {
                    if name_buf.len() >= MAX_REG_NAME_BUF_UNITS {
                        break;
                    }
                    let next = name_buf.len().saturating_mul(2).min(MAX_REG_NAME_BUF_UNITS);
                    name_buf.resize(next, 0);
                    continue;
                }
                break;
            }

            if status == ERROR_NO_MORE_ITEMS {
                break;
            }
            if status != ERROR_SUCCESS {
                continue;
            }
            let units = (name_len as usize).min(name_buf.len());
            let name = String::from_utf16_lossy(&name_buf[..units]);
            if !name.is_empty() {
                names.push(name);
            }
        }

        Ok(names)
    }

    fn query_reg_string_value(hkey: HKEY, value_name: &str) -> Option<String> {
        let wide_name = to_wide_null(value_name);
        let mut value_type = REG_VALUE_TYPE::default();
        let mut data_len: u32 = 0;
        // SAFETY: `hkey` is an open `KEY_READ` handle; first call probes required byte size.
        let probe = unsafe {
            RegQueryValueExW(
                hkey,
                PCWSTR(wide_name.as_ptr()),
                None,
                Some(&mut value_type),
                None,
                Some(&mut data_len),
            )
        };
        if probe != ERROR_SUCCESS || data_len == 0 {
            return None;
        }
        if value_type != REG_SZ && value_type != REG_EXPAND_SZ {
            return None;
        }
        let len = (data_len as usize).min(MAX_REG_DATA_BUF_BYTES);
        let mut buf = vec![0_u8; len];
        let mut out_len = u32::try_from(buf.len()).unwrap_or(u32::MAX);
        // SAFETY: `buf` is writable for `out_len` bytes.
        let read_res = unsafe {
            RegQueryValueExW(
                hkey,
                PCWSTR(wide_name.as_ptr()),
                None,
                Some(&mut value_type),
                Some(buf.as_mut_ptr()),
                Some(&mut out_len),
            )
        };
        if read_res != ERROR_SUCCESS {
            return None;
        }
        let actual = (out_len as usize).min(buf.len());
        let decoded = decode_reg_string(&buf[..actual]);
        let trimmed = decoded.trim();
        (!trimmed.is_empty()).then(|| trimmed.to_string())
    }

    fn query_msix_state_from_handle(hkey: HKEY) -> Option<RawMsixStateValue> {
        let wide_name = to_wide_null("State");
        let mut value_type = REG_VALUE_TYPE::default();
        let mut data_buf = [0_u8; 16];
        let mut data_len = u32::try_from(data_buf.len()).unwrap_or(16);
        // SAFETY: `hkey` is an open `KEY_READ` handle and `data_buf` is a valid stack buffer.
        let res = unsafe {
            RegQueryValueExW(
                hkey,
                PCWSTR(wide_name.as_ptr()),
                None,
                Some(&mut value_type),
                Some(data_buf.as_mut_ptr()),
                Some(&mut data_len),
            )
        };
        if res == ERROR_FILE_NOT_FOUND {
            return None;
        }
        if res == ERROR_MORE_DATA {
            return Some(RawMsixStateValue::Other);
        }
        if res != ERROR_SUCCESS {
            return None;
        }
        if value_type == REG_DWORD && data_len == 4 {
            let val = u32::from_le_bytes([data_buf[0], data_buf[1], data_buf[2], data_buf[3]]);
            Some(RawMsixStateValue::Dword(val))
        } else {
            Some(RawMsixStateValue::Other)
        }
    }

    fn resolve_indirect_string(spec: &str) -> Option<String> {
        let wide_spec = to_wide_null(spec);
        let mut out_buf = [0_u16; 256];
        // SAFETY: `wide_spec` is NUL-terminated UTF-16 and `out_buf` is a bounded 256-unit writable slice.
        unsafe { SHLoadIndirectString(PCWSTR(wide_spec.as_ptr()), &mut out_buf, None) }.ok()?;
        let end = out_buf
            .iter()
            .position(|&unit| unit == 0)
            .unwrap_or(out_buf.len());
        let resolved = String::from_utf16_lossy(&out_buf[..end]);
        let trimmed = resolved.trim();
        (!trimmed.is_empty()).then(|| trimmed.to_string())
    }

    struct InstalledPackageMeta {
        package_full_name: String,
        display_name: Option<String>,
        package_root_folder: Option<String>,
    }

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
        unsafe { GetProcessTimes(handle, &mut creation, &mut exit, &mut kernel, &mut user) }
            .ok()?;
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
            let snap =
                unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }.map_err(|err| {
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
                let handle =
                    match unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) } {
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

    impl HygienePlatform for Win32HygienePlatform {
        fn resolve_known_cache_targets(&self, temp_min_age_hours: u32) -> Vec<KnownCacheSpec> {
            default_known_cache_targets(temp_min_age_hours)
        }

        fn delete_to_recycle_bin(&self, path: &Path) -> DeleteStatus {
            self.delete_batch_to_recycle_bin(&[path.to_path_buf()])
                .into_iter()
                .next()
                .unwrap_or_else(|| {
                    DeleteStatus::Failed("Recycle Bin worker returned no status".to_string())
                })
        }

        fn delete_batch_to_recycle_bin(&self, paths: &[PathBuf]) -> Vec<DeleteStatus> {
            if paths.is_empty() {
                return Vec::new();
            }

            let item_count = paths.len();
            let pairs: Vec<(PathBuf, PathBuf)> = paths
                .iter()
                .map(|orig| {
                    let clean = PathBuf::from(crate::core::platform::strip_verbatim_prefix(orig));
                    (orig.clone(), clean)
                })
                .collect();

            // `trash` initializes COM with COINIT_APARTMENTTHREADED via thread-local storage
            // and panics if called from an already-MTA thread. Execute the entire batch on a
            // fresh uninitialized thread so STA initialization always succeeds.
            let handle = match std::thread::Builder::new()
                .name("caliber-recycle-sta".to_string())
                .spawn(move || {
                    let mut out = Vec::with_capacity(pairs.len());
                    for chunk in pairs.chunks(RECYCLE_BIN_CHUNK_SIZE) {
                        out.extend(delete_chunk_on_sta(chunk));
                    }
                    out
                }) {
                Ok(handle) => handle,
                Err(err) => {
                    return vec![
                        DeleteStatus::Failed(format!(
                            "Failed to start Recycle Bin worker thread: {err}"
                        ));
                        item_count
                    ];
                }
            };

            match handle.join() {
                Ok(statuses) if statuses.len() == item_count => statuses,
                Ok(mut statuses) => {
                    statuses.resize(
                        item_count,
                        DeleteStatus::Failed(
                            "Recycle Bin worker returned incomplete results".to_string(),
                        ),
                    );
                    statuses
                }
                Err(_) => vec![
                    DeleteStatus::Failed(
                        "Recycle Bin worker thread terminated unexpectedly".to_string()
                    );
                    item_count
                ],
            }
        }

        fn delete_permanently(&self, path: &Path) -> DeleteStatus {
            delete_permanently_safe(path)
        }

        fn list_registry_run_entries(&self) -> Result<Vec<RawRegistryStartupEntry>, AppError> {
            let mut entries = Vec::new();
            enumerate_run_key(
                HKEY_CURRENT_USER,
                RUN_SUBKEY,
                StartupSource::HkcuRun,
                r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
                &mut entries,
            )?;
            enumerate_run_key(
                HKEY_LOCAL_MACHINE,
                RUN_SUBKEY,
                StartupSource::HklmRun,
                r"HKLM\Software\Microsoft\Windows\CurrentVersion\Run",
                &mut entries,
            )?;
            enumerate_run_key(
                HKEY_LOCAL_MACHINE,
                RUN_WOW64_SUBKEY,
                StartupSource::HklmRunWow64,
                r"HKLM\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run",
                &mut entries,
            )?;
            Ok(entries)
        }

        fn set_hkcu_run_value(
            &self,
            name: &str,
            command: &str,
            expand_env: bool,
        ) -> Result<(), AppError> {
            let guard = open_hkcu_run_write("writing")?;

            let wide_name = to_wide_null(name);
            let wide_val = to_wide_null(command);
            let byte_slice: &[u8] = {
                // SAFETY: `wide_val` is a valid contiguous `Vec<u16>`, and `u8` has alignment 1.
                unsafe {
                    std::slice::from_raw_parts(
                        wide_val.as_ptr().cast::<u8>(),
                        wide_val.len() * std::mem::size_of::<u16>(),
                    )
                }
            };

            let value_type = if expand_env { REG_EXPAND_SZ } else { REG_SZ };

            // SAFETY: `guard.0` is an open HKCU key; `wide_name` and `byte_slice` are valid UTF-16 buffers.
            let set_res = unsafe {
                RegSetValueExW(
                    guard.0,
                    PCWSTR(wide_name.as_ptr()),
                    Some(0),
                    value_type,
                    Some(byte_slice),
                )
            };
            if set_res != ERROR_SUCCESS {
                return Err(AppError::internal(
                    ErrorCode::RegistryError,
                    format!("Failed to restore startup entry '{name}'."),
                )
                .with_detail(format!("win32_error={}", set_res.0)));
            }
            Ok(())
        }

        fn delete_hkcu_run_value(&self, name: &str) -> Result<(), AppError> {
            let guard = open_hkcu_run_write("editing")?;

            let wide_name = to_wide_null(name);
            // SAFETY: `guard.0` is open for `KEY_SET_VALUE` and `wide_name` is NUL-terminated UTF-16.
            let del_res = unsafe { RegDeleteValueW(guard.0, PCWSTR(wide_name.as_ptr())) };
            if del_res == ERROR_FILE_NOT_FOUND {
                return Err(AppError::user(
                    ErrorCode::RegistryError,
                    format!("Startup entry '{name}' was not found."),
                )
                .with_detail(format!("win32_error={}", del_res.0)));
            }
            if del_res != ERROR_SUCCESS {
                return Err(AppError::internal(
                    ErrorCode::RegistryError,
                    format!("Failed to disable startup entry '{name}'."),
                )
                .with_detail(format!("win32_error={}", del_res.0)));
            }
            Ok(())
        }

        fn startup_folders(&self) -> StartupFolders {
            let user_folder = known_folder_path(&FOLDERID_Startup).or_else(|| {
                std::env::var_os("APPDATA")
                    .filter(|v| !v.is_empty())
                    .map(|p| {
                        PathBuf::from(p)
                            .join("Microsoft")
                            .join("Windows")
                            .join("Start Menu")
                            .join("Programs")
                            .join("Startup")
                    })
            });
            let common_folder = known_folder_path(&FOLDERID_CommonStartup).or_else(|| {
                std::env::var_os("PROGRAMDATA")
                    .filter(|v| !v.is_empty())
                    .map(|p| {
                        PathBuf::from(p)
                            .join("Microsoft")
                            .join("Windows")
                            .join("Start Menu")
                            .join("Programs")
                            .join("Startup")
                    })
            });

            StartupFolders {
                user_folder,
                common_folder,
            }
        }

        fn storage_overview(&self) -> Result<DriveStorageOverview, AppError> {
            let drive_root = normalize_system_drive_root(std::env::var_os("SystemDrive"));
            let wide_root = to_wide_null(&drive_root);

            let mut free_available: u64 = 0;
            let mut total_bytes: u64 = 0;
            let mut total_free: u64 = 0;
            // SAFETY: `wide_root` is a valid NUL-terminated UTF-16 volume root path and all three
            // out-pointers reference valid stack `u64` locals.
            unsafe {
                GetDiskFreeSpaceExW(
                    PCWSTR(wide_root.as_ptr()),
                    Some(&mut free_available),
                    Some(&mut total_bytes),
                    Some(&mut total_free),
                )
            }
            .map_err(|err| {
                AppError::internal(
                    ErrorCode::Internal,
                    format!("Failed to query disk space for '{drive_root}'."),
                )
                .with_detail(err.to_string())
            })?;

            let free_bytes = free_available.min(total_bytes);
            let used_bytes = total_bytes.saturating_sub(free_bytes);

            let mut rb_info = SHQUERYRBINFO {
                cbSize: u32::try_from(std::mem::size_of::<SHQUERYRBINFO>()).unwrap_or(0),
                ..Default::default()
            };
            // SAFETY: Passing `PCWSTR::null()` queries Recycle Bin totals across all local drives;
            // `rb_info.cbSize` is initialized to `size_of::<SHQUERYRBINFO>()`.
            let (recycle_bin_bytes, recycle_bin_items) =
                match unsafe { SHQueryRecycleBinW(PCWSTR::null(), &mut rb_info) } {
                    Ok(()) => (
                        rb_info.i64Size.max(0) as f64,
                        u32::try_from(rb_info.i64NumItems.max(0)).unwrap_or(u32::MAX),
                    ),
                    Err(_) => (0.0, 0),
                };

            Ok(DriveStorageOverview {
                drive_root,
                total_bytes: total_bytes as f64,
                free_bytes: free_bytes as f64,
                used_bytes: used_bytes as f64,
                recycle_bin_bytes,
                recycle_bin_items,
                captured_at: Timestamp::now().to_string(),
            })
        }

        fn physical_file_size(&self, path: &Path, file_attributes: u32, logical_len: u64) -> u64 {
            let is_sparse_or_compressed = (file_attributes
                & (FILE_ATTRIBUTE_SPARSE_FILE.0 | FILE_ATTRIBUTE_COMPRESSED.0))
                != 0;
            let is_vhdx = path
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("vhdx"));
            if !is_sparse_or_compressed && !is_vhdx {
                return logical_len;
            }

            let wide: Vec<u16> = path
                .as_os_str()
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();
            let mut high: u32 = 0;
            // SAFETY: `SetLastError(NO_ERROR)` clears thread-local last error so `INVALID_FILE_SIZE`
            // can be distinguished unambiguously from a valid 4 GiB - 1 file size after
            // `GetCompressedFileSizeW`. `wide` is NUL-terminated UTF-16 and `high` is a valid stack local.
            let (low, last_err) = unsafe {
                SetLastError(NO_ERROR);
                let low = GetCompressedFileSizeW(PCWSTR(wide.as_ptr()), Some(&mut high));
                let err = GetLastError();
                (low, err)
            };

            if low == INVALID_FILE_SIZE && last_err != NO_ERROR {
                logical_len
            } else {
                (u64::from(high) << 32) | u64::from(low)
            }
        }

        fn resolve_radar_env_roots(&self) -> RadarEnvRoots {
            let local_appdata = non_empty_env_path("LOCALAPPDATA");
            let appdata = non_empty_env_path("APPDATA");
            let user_profile = non_empty_env_path("USERPROFILE");

            let downloads = known_folder_path(&FOLDERID_Downloads)
                .or_else(|| user_profile.as_ref().map(|p| p.join("Downloads")));

            let local_pnpm_store_fallback = local_appdata
                .as_ref()
                .map(|local| local.join("pnpm").join("store"));
            let pnpm_store = non_empty_env_path("PNPM_HOME")
                .map(|home| home.join("store"))
                .or_else(|| local_pnpm_store_fallback.clone());

            let docker_wsl = local_appdata
                .as_ref()
                .map(|local| local.join("Docker").join("wsl"));
            let packages_dir = local_appdata.as_ref().map(|local| local.join("Packages"));

            let mut onedrive_roots = Vec::new();
            for key in ["OneDrive", "OneDriveConsumer", "OneDriveCommercial"] {
                if let Some(root) = non_empty_env_path(key) {
                    push_unique_path(&mut onedrive_roots, root);
                }
            }
            if let Some(ref profile) = user_profile {
                push_unique_path(&mut onedrive_roots, profile.join("OneDrive"));
            }

            RadarEnvRoots {
                local_appdata,
                appdata,
                user_profile,
                downloads,
                pnpm_store,
                local_pnpm_store_fallback,
                docker_wsl,
                packages_dir,
                onedrive_roots,
            }
        }

        fn reveal_path_in_explorer(&self, canonical_path: &Path) -> Result<(), AppError> {
            let clean_path = crate::core::platform::strip_verbatim_prefix(canonical_path);
            let handle = std::thread::Builder::new()
                .name("caliber-hygiene-explorer-sta".to_string())
                .spawn(move || reveal_path_on_sta(&clean_path))
                .map_err(|err| {
                    AppError::internal(
                        ErrorCode::Internal,
                        "Failed to launch File Explorer helper thread.",
                    )
                    .with_detail(err.to_string())
                })?;

            handle.join().map_err(|_| {
                AppError::internal(
                    ErrorCode::Internal,
                    "File Explorer helper thread terminated unexpectedly.",
                )
            })?
        }

        fn open_recycle_bin(&self) -> Result<(), AppError> {
            let handle = std::thread::Builder::new()
                .name("caliber-recycle-open-sta".to_string())
                .spawn(open_recycle_bin_on_sta)
                .map_err(|err| {
                    AppError::internal(
                        ErrorCode::Internal,
                        "Failed to launch Recycle Bin helper thread.",
                    )
                    .with_detail(err.to_string())
                })?;

            handle.join().map_err(|_| {
                AppError::internal(
                    ErrorCode::Internal,
                    "Recycle Bin helper thread terminated unexpectedly.",
                )
            })?
        }

        fn read_startup_approved(
            &self,
            scope: StartupApprovedScope,
        ) -> Result<HashMap<String, Vec<u8>>, AppError> {
            let (root, subkey) = startup_approved_key_location(scope);
            let wide_subkey = to_wide_null(subkey);
            let mut hkey = HKEY::default();
            // SAFETY: `wide_subkey` is NUL-terminated UTF-16; opens StartupApproved key read-only.
            let open_res = unsafe {
                RegOpenKeyExW(
                    root,
                    PCWSTR(wide_subkey.as_ptr()),
                    Some(0),
                    KEY_READ,
                    &mut hkey,
                )
            };
            if open_res == ERROR_FILE_NOT_FOUND || open_res == ERROR_ACCESS_DENIED {
                return Ok(HashMap::new());
            }
            if open_res != ERROR_SUCCESS {
                return Err(AppError::internal(
                    ErrorCode::RegistryError,
                    "Failed to read Windows startup approval state.",
                )
                .with_detail(format!("win32_error={}", open_res.0)));
            }
            let guard = HKeyGuard(hkey);

            let mut map = HashMap::new();
            let mut name_buf = vec![0_u16; DEFAULT_NAME_BUF_UNITS];
            let mut data_buf = vec![0_u8; 64];

            for index in 0..MAX_ENUM_ENTRIES {
                let mut status = ERROR_SUCCESS;
                let mut name_len: u32 = 0;
                let mut value_type: u32 = 0;
                let mut data_len: u32 = 0;

                for _attempt in 0..=MAX_MORE_DATA_RETRIES {
                    name_len = u32::try_from(name_buf.len()).unwrap_or(u32::MAX);
                    value_type = 0;
                    data_len = u32::try_from(data_buf.len()).unwrap_or(u32::MAX);

                    // SAFETY: Buffers and length pointers are valid for the duration of `RegEnumValueW`.
                    status = unsafe {
                        RegEnumValueW(
                            guard.0,
                            index,
                            Some(PWSTR(name_buf.as_mut_ptr())),
                            &mut name_len,
                            None,
                            Some(&mut value_type),
                            Some(data_buf.as_mut_ptr()),
                            Some(&mut data_len),
                        )
                    };

                    if status == ERROR_MORE_DATA {
                        if !grow_reg_enum_buffers(&mut name_buf, &mut data_buf, data_len) {
                            break;
                        }
                        continue;
                    }
                    break;
                }

                if status == ERROR_NO_MORE_ITEMS {
                    break;
                }
                if status != ERROR_SUCCESS || REG_VALUE_TYPE(value_type) != REG_BINARY {
                    continue;
                }

                let name_units = (name_len as usize).min(name_buf.len());
                let name = String::from_utf16_lossy(&name_buf[..name_units]);
                if name.is_empty() {
                    continue;
                }
                let actual_len = (data_len as usize).min(data_buf.len());
                map.insert(name.to_ascii_lowercase(), data_buf[..actual_len].to_vec());
            }

            Ok(map)
        }

        fn write_hkcu_startup_approved(
            &self,
            scope: StartupApprovedScope,
            value_name: &str,
            bytes: &[u8],
        ) -> Result<(), AppError> {
            let subkey = match scope {
                StartupApprovedScope::HkcuRun => STARTUP_APPROVED_RUN_SUBKEY,
                StartupApprovedScope::HkcuStartupFolder => STARTUP_APPROVED_FOLDER_SUBKEY,
                StartupApprovedScope::HklmRun
                | StartupApprovedScope::HklmRun32
                | StartupApprovedScope::HklmStartupFolder => {
                    return Err(AppError::permission(
                        "System-wide startup entries cannot be modified in Standard User mode.",
                    ));
                }
            };

            let wide_subkey = to_wide_null(subkey);
            let mut hkey = HKEY::default();
            // SAFETY: `wide_subkey` is NUL-terminated UTF-16; opens or creates the current user's
            // StartupApproved subkey with `KEY_SET_VALUE`.
            let create_res = unsafe {
                RegCreateKeyExW(
                    HKEY_CURRENT_USER,
                    PCWSTR(wide_subkey.as_ptr()),
                    Some(0),
                    PCWSTR::null(),
                    REG_OPTION_NON_VOLATILE,
                    KEY_SET_VALUE,
                    None,
                    &mut hkey,
                    None,
                )
            };
            if create_res != ERROR_SUCCESS {
                return Err(AppError::internal(
                    ErrorCode::RegistryError,
                    "Failed to open current-user Startup approval registry key.",
                )
                .with_detail(format!("win32_error={}", create_res.0)));
            }
            let guard = HKeyGuard(hkey);

            let wide_name = to_wide_null(value_name);
            // SAFETY: `guard.0` is an open HKCU key; `wide_name` is NUL-terminated UTF-16 and
            // `bytes` is a valid `REG_BINARY` slice.
            let set_res = unsafe {
                RegSetValueExW(
                    guard.0,
                    PCWSTR(wide_name.as_ptr()),
                    Some(0),
                    REG_BINARY,
                    Some(bytes),
                )
            };
            if set_res != ERROR_SUCCESS {
                return Err(AppError::internal(
                    ErrorCode::RegistryError,
                    format!("Failed to update startup approval state for '{value_name}'."),
                )
                .with_detail(format!("win32_error={}", set_res.0)));
            }
            Ok(())
        }

        fn delete_hkcu_startup_approved(
            &self,
            scope: StartupApprovedScope,
            value_name: &str,
        ) -> Result<(), AppError> {
            let subkey = match scope {
                StartupApprovedScope::HkcuRun => STARTUP_APPROVED_RUN_SUBKEY,
                StartupApprovedScope::HkcuStartupFolder => STARTUP_APPROVED_FOLDER_SUBKEY,
                StartupApprovedScope::HklmRun
                | StartupApprovedScope::HklmRun32
                | StartupApprovedScope::HklmStartupFolder => {
                    return Err(AppError::permission(
                        "System-wide startup entries cannot be modified in Standard User mode.",
                    ));
                }
            };

            let wide_subkey = to_wide_null(subkey);
            let mut hkey = HKEY::default();
            // SAFETY: `wide_subkey` is NUL-terminated UTF-16; opens current user's StartupApproved key.
            let open_res = unsafe {
                RegOpenKeyExW(
                    HKEY_CURRENT_USER,
                    PCWSTR(wide_subkey.as_ptr()),
                    Some(0),
                    KEY_SET_VALUE,
                    &mut hkey,
                )
            };
            if open_res == ERROR_FILE_NOT_FOUND {
                return Ok(());
            }
            if open_res != ERROR_SUCCESS {
                return Err(AppError::internal(
                    ErrorCode::RegistryError,
                    "Failed to open current-user Startup approval registry key.",
                )
                .with_detail(format!("win32_error={}", open_res.0)));
            }
            let guard = HKeyGuard(hkey);

            let wide_name = to_wide_null(value_name);
            // SAFETY: `guard.0` is open with `KEY_SET_VALUE` and `wide_name` is NUL-terminated UTF-16.
            let del_res = unsafe { RegDeleteValueW(guard.0, PCWSTR(wide_name.as_ptr())) };
            if del_res == ERROR_SUCCESS || del_res == ERROR_FILE_NOT_FOUND {
                Ok(())
            } else {
                Err(AppError::internal(
                    ErrorCode::RegistryError,
                    format!("Failed to remove startup approval state for '{value_name}'."),
                )
                .with_detail(format!("win32_error={}", del_res.0)))
            }
        }

        fn list_msix_startup_tasks(&self) -> Result<Vec<RawMsixStartupTask>, AppError> {
            let package_names = enumerate_subkey_names(
                HKEY_CURRENT_USER,
                MSIX_REPO_PACKAGES_SUBKEY,
                MAX_MSIX_PACKAGES,
            )?;

            let mut installed: HashMap<String, InstalledPackageMeta> = HashMap::new();
            for full_name in package_names {
                let Some(family) = package_family_from_full_name(&full_name) else {
                    continue;
                };
                let family_key = family.to_ascii_lowercase();
                if let Some(existing) = installed.get(&family_key)
                    && compare_msix_package_full_names(&existing.package_full_name, &full_name)
                        != std::cmp::Ordering::Less
                {
                    continue;
                }

                let pkg_subkey = format!(r"{MSIX_REPO_PACKAGES_SUBKEY}\{full_name}");
                let wide_pkg = to_wide_null(&pkg_subkey);
                let mut pkg_hkey = HKEY::default();
                // SAFETY: `wide_pkg` is NUL-terminated UTF-16; opens package metadata key read-only.
                let open_res = unsafe {
                    RegOpenKeyExW(
                        HKEY_CURRENT_USER,
                        PCWSTR(wide_pkg.as_ptr()),
                        Some(0),
                        KEY_READ,
                        &mut pkg_hkey,
                    )
                };
                let (display_name, package_root_folder) = if open_res == ERROR_SUCCESS {
                    let pkg_guard = HKeyGuard(pkg_hkey);
                    (
                        query_reg_string_value(pkg_guard.0, "DisplayName"),
                        query_reg_string_value(pkg_guard.0, "PackageRootFolder"),
                    )
                } else {
                    (None, None)
                };

                installed.insert(
                    family_key,
                    InstalledPackageMeta {
                        package_full_name: full_name,
                        display_name,
                        package_root_folder,
                    },
                );
            }

            let system_app_families = enumerate_subkey_names(
                HKEY_CURRENT_USER,
                MSIX_SYSTEM_APP_DATA_SUBKEY,
                MAX_MSIX_PACKAGES,
            )?;

            let mut tasks = Vec::new();
            for family in system_app_families {
                let family_key = family.to_ascii_lowercase();
                let Some(meta) = installed.get(&family_key) else {
                    continue;
                };

                let family_subkey = format!(r"{MSIX_SYSTEM_APP_DATA_SUBKEY}\{family}");
                let task_ids = enumerate_subkey_names(
                    HKEY_CURRENT_USER,
                    &family_subkey,
                    MAX_MSIX_TASKS_PER_PACKAGE,
                )?;

                for task_id in task_ids {
                    let task_subkey = format!(r"{family_subkey}\{task_id}");
                    let wide_task = to_wide_null(&task_subkey);
                    let mut task_hkey = HKEY::default();
                    // SAFETY: `wide_task` is NUL-terminated UTF-16; opens task subkey read-only.
                    let open_res = unsafe {
                        RegOpenKeyExW(
                            HKEY_CURRENT_USER,
                            PCWSTR(wide_task.as_ptr()),
                            Some(0),
                            KEY_READ,
                            &mut task_hkey,
                        )
                    };
                    if open_res != ERROR_SUCCESS {
                        continue;
                    }
                    let task_guard = HKeyGuard(task_hkey);
                    let Some(state) = query_msix_state_from_handle(task_guard.0) else {
                        continue;
                    };

                    let resolved_display_name = meta.display_name.as_deref().and_then(|raw_name| {
                        if raw_name.starts_with("ms-resource:") || raw_name.starts_with("@{") {
                            let spec = indirect_resource_spec(&meta.package_full_name, raw_name);
                            resolve_indirect_string(&spec)
                        } else {
                            Some(raw_name.to_string())
                        }
                    });

                    tasks.push(RawMsixStartupTask {
                        package_family_name: family.clone(),
                        task_id,
                        state,
                        package_full_name: Some(meta.package_full_name.clone()),
                        display_name: resolved_display_name,
                        package_root_folder: meta.package_root_folder.clone(),
                    });
                }
            }

            Ok(tasks)
        }

        fn read_msix_startup_state(
            &self,
            package_family_name: &str,
            task_id: &str,
        ) -> Result<Option<RawMsixStateValue>, AppError> {
            validate_registry_key_segment(package_family_name, "package family name")?;
            validate_registry_key_segment(task_id, "task identifier")?;

            let subkey = format!(r"{MSIX_SYSTEM_APP_DATA_SUBKEY}\{package_family_name}\{task_id}");
            let wide_subkey = to_wide_null(&subkey);
            let mut hkey = HKEY::default();
            // SAFETY: `wide_subkey` is validated and NUL-terminated UTF-16; opens read-only.
            let open_res = unsafe {
                RegOpenKeyExW(
                    HKEY_CURRENT_USER,
                    PCWSTR(wide_subkey.as_ptr()),
                    Some(0),
                    KEY_READ,
                    &mut hkey,
                )
            };
            if open_res == ERROR_FILE_NOT_FOUND {
                return Ok(None);
            }
            if open_res == ERROR_ACCESS_DENIED {
                return Err(AppError::permission(
                    "Access denied reading Windows App startup state.",
                ));
            }
            if open_res != ERROR_SUCCESS {
                return Err(AppError::internal(
                    ErrorCode::RegistryError,
                    "Failed to read Windows App startup state.",
                )
                .with_detail(format!("win32_error={}", open_res.0)));
            }
            let guard = HKeyGuard(hkey);
            Ok(query_msix_state_from_handle(guard.0))
        }

        fn write_msix_startup_state(
            &self,
            package_family_name: &str,
            task_id: &str,
            state: u32,
            last_disabled_unix_secs: Option<u64>,
            user_enabled_once: Option<u32>,
        ) -> Result<(), AppError> {
            validate_registry_key_segment(package_family_name, "package family name")?;
            validate_registry_key_segment(task_id, "task identifier")?;

            let subkey = format!(r"{MSIX_SYSTEM_APP_DATA_SUBKEY}\{package_family_name}\{task_id}");
            let wide_subkey = to_wide_null(&subkey);
            let mut hkey = HKEY::default();
            // SAFETY: `wide_subkey` is validated and NUL-terminated UTF-16; opens existing task key for writing.
            let open_res = unsafe {
                RegOpenKeyExW(
                    HKEY_CURRENT_USER,
                    PCWSTR(wide_subkey.as_ptr()),
                    Some(0),
                    KEY_SET_VALUE,
                    &mut hkey,
                )
            };
            if open_res == ERROR_ACCESS_DENIED {
                return Err(AppError::permission(
                    "Windows denied modifying this app's startup state. Manage it in Windows Startup Settings.",
                ));
            }
            if open_res != ERROR_SUCCESS {
                return Err(AppError::internal(
                    ErrorCode::RegistryError,
                    "Failed to open Windows App startup state for writing.",
                )
                .with_detail(format!("win32_error={}", open_res.0)));
            }
            let guard = HKeyGuard(hkey);

            let state_bytes = state.to_le_bytes();
            let wide_state = to_wide_null("State");
            // SAFETY: `guard.0` is open with `KEY_SET_VALUE`; `state_bytes` is a 4-byte `REG_DWORD`.
            let state_res = unsafe {
                RegSetValueExW(
                    guard.0,
                    PCWSTR(wide_state.as_ptr()),
                    Some(0),
                    REG_DWORD,
                    Some(&state_bytes),
                )
            };
            if state_res != ERROR_SUCCESS {
                return Err(AppError::internal(
                    ErrorCode::RegistryError,
                    "Failed to update Windows App startup state.",
                )
                .with_detail(format!("win32_error={}", state_res.0)));
            }

            if let Some(ts_secs) = last_disabled_unix_secs {
                let qword_bytes = ts_secs.to_le_bytes();
                let wide_ts = to_wide_null("LastDisabledTime");
                // SAFETY: `guard.0` is open with `KEY_SET_VALUE`; `qword_bytes` is an 8-byte `REG_QWORD`.
                let ts_res = unsafe {
                    RegSetValueExW(
                        guard.0,
                        PCWSTR(wide_ts.as_ptr()),
                        Some(0),
                        REG_QWORD,
                        Some(&qword_bytes),
                    )
                };
                if ts_res != ERROR_SUCCESS {
                    tracing::warn!(
                        package = package_family_name,
                        task = task_id,
                        win32_error = ts_res.0,
                        "Failed to update MSIX LastDisabledTime value"
                    );
                }
            }

            if let Some(flag) = user_enabled_once {
                let flag_bytes = flag.to_le_bytes();
                let wide_flag = to_wide_null("UserEnabledStartupOnce");
                // SAFETY: `guard.0` is open with `KEY_SET_VALUE`; `flag_bytes` is a 4-byte `REG_DWORD`.
                let flag_res = unsafe {
                    RegSetValueExW(
                        guard.0,
                        PCWSTR(wide_flag.as_ptr()),
                        Some(0),
                        REG_DWORD,
                        Some(&flag_bytes),
                    )
                };
                if flag_res != ERROR_SUCCESS {
                    tracing::warn!(
                        package = package_family_name,
                        task = task_id,
                        win32_error = flag_res.0,
                        "Failed to update MSIX UserEnabledStartupOnce value"
                    );
                }
            }

            Ok(())
        }

        fn resolve_shortcut_target(&self, lnk_path: &Path) -> Option<PathBuf> {
            let meta = std::fs::symlink_metadata(lnk_path).ok()?;
            if is_reparse_or_symlink_meta(&meta) || !meta.is_file() {
                return None;
            }
            let clean_path = strip_verbatim_prefix(lnk_path);
            let handle = std::thread::Builder::new()
                .name("caliber-lnk-resolve-sta".to_string())
                .spawn(move || resolve_shortcut_target_on_sta(&clean_path))
                .ok()?;
            handle.join().ok().flatten()
        }

        fn open_startup_settings(&self) -> Result<(), AppError> {
            let handle = std::thread::Builder::new()
                .name("caliber-startup-settings-sta".to_string())
                .spawn(open_startup_settings_on_sta)
                .map_err(|err| {
                    AppError::internal(
                        ErrorCode::Internal,
                        "Failed to launch Windows Startup Settings helper thread.",
                    )
                    .with_detail(err.to_string())
                })?;

            handle.join().map_err(|_| {
                AppError::internal(
                    ErrorCode::Internal,
                    "Windows Startup Settings helper thread terminated unexpectedly.",
                )
            })?
        }
    }
}

#[cfg(windows)]
pub use win32_impl::{Win32HygienePlatform, Win32StartupProcessReader};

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
pub struct Win32HygienePlatform;

#[cfg(not(windows))]
impl Win32HygienePlatform {
    pub fn new() -> Self {
        Self
    }
}

#[cfg(not(windows))]
impl Default for Win32HygienePlatform {
    fn default() -> Self {
        Self::new()
    }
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

    #[cfg(windows)]
    #[test]
    fn delete_permanently_clears_readonly_file_and_dir_and_refuses_junction_without_deleting_outside_target()
     {
        use std::fs;
        use tempfile::TempDir;

        let dir = TempDir::new().unwrap();
        let outside_dir = dir.path().join("outside");
        fs::create_dir_all(&outside_dir).unwrap();
        let keep_file = outside_dir.join("keep.txt");
        fs::write(&keep_file, b"preserve me").unwrap();

        // 1. Read-only standalone file
        let ro_file = dir.path().join("readonly.txt");
        fs::write(&ro_file, b"ro-file").unwrap();
        let mut file_perms = fs::metadata(&ro_file).unwrap().permissions();
        file_perms.set_readonly(true);
        fs::set_permissions(&ro_file, file_perms).unwrap();

        // 2. Read-only standalone subdirectory with read-only child
        let ro_dir = dir.path().join("readonly-dir");
        fs::create_dir_all(&ro_dir).unwrap();
        let ro_inner = ro_dir.join("inner.txt");
        fs::write(&ro_inner, b"ro-inner").unwrap();
        let mut inner_perms = fs::metadata(&ro_inner).unwrap().permissions();
        inner_perms.set_readonly(true);
        fs::set_permissions(&ro_inner, inner_perms).unwrap();
        let mut dir_perms = fs::metadata(&ro_dir).unwrap().permissions();
        dir_perms.set_readonly(true);
        fs::set_permissions(&ro_dir, dir_perms).unwrap();

        // 3. Standalone NTFS junction pointing to outside_dir
        let standalone_junction = dir.path().join("standalone-junction");
        let status = std::process::Command::new("cmd")
            .args([
                "/C",
                "mklink",
                "/J",
                &standalone_junction.to_string_lossy(),
                &outside_dir.to_string_lossy(),
            ])
            .status()
            .unwrap();
        assert!(status.success(), "mklink /J should succeed");

        // 4. Container directory holding read-only file, read-only subdir, and nested junction
        let mixed_dir = dir.path().join("mixed");
        let mixed_ro_sub = mixed_dir.join("ro-sub");
        fs::create_dir_all(&mixed_ro_sub).unwrap();
        let mixed_ro_file = mixed_dir.join("ro.txt");
        fs::write(&mixed_ro_file, b"ro").unwrap();
        let mut p = fs::metadata(&mixed_ro_file).unwrap().permissions();
        p.set_readonly(true);
        fs::set_permissions(&mixed_ro_file, p).unwrap();

        let mixed_sub_file = mixed_ro_sub.join("sub.txt");
        fs::write(&mixed_sub_file, b"sub").unwrap();
        let mut p = fs::metadata(&mixed_sub_file).unwrap().permissions();
        p.set_readonly(true);
        fs::set_permissions(&mixed_sub_file, p).unwrap();
        let mut p = fs::metadata(&mixed_ro_sub).unwrap().permissions();
        p.set_readonly(true);
        fs::set_permissions(&mixed_ro_sub, p).unwrap();

        let nested_junction = mixed_dir.join("nested-junction");
        let status = std::process::Command::new("cmd")
            .args([
                "/C",
                "mklink",
                "/J",
                &nested_junction.to_string_lossy(),
                &outside_dir.to_string_lossy(),
            ])
            .status()
            .unwrap();
        assert!(status.success(), "nested mklink /J should succeed");

        let platform = Win32HygienePlatform::new();

        assert_eq!(platform.delete_permanently(&ro_file), DeleteStatus::Deleted);
        assert!(!ro_file.exists());

        assert_eq!(platform.delete_permanently(&ro_dir), DeleteStatus::Deleted);
        assert!(!ro_dir.exists());

        assert!(matches!(
            platform.delete_permanently(&standalone_junction),
            DeleteStatus::Failed(_)
        ));
        assert!(fs::symlink_metadata(&standalone_junction).is_ok());
        assert_eq!(fs::read(&keep_file).unwrap(), b"preserve me");

        assert!(matches!(
            platform.delete_permanently(&mixed_dir),
            DeleteStatus::Failed(_)
        ));
        assert!(!mixed_ro_file.exists());
        assert!(!mixed_ro_sub.exists());
        assert!(fs::symlink_metadata(&nested_junction).is_ok());
        assert_eq!(fs::read(&keep_file).unwrap(), b"preserve me");

        // Trailing-backslash junction must also be refused without touching target
        let trailing_junction = PathBuf::from(format!("{}\\", standalone_junction.display()));
        assert!(matches!(
            platform.delete_permanently(&trailing_junction),
            DeleteStatus::Failed(_)
        ));
        assert!(fs::symlink_metadata(&standalone_junction).is_ok());
        assert_eq!(fs::read(&keep_file).unwrap(), b"preserve me");

        // Clean up junctions cleanly before TempDir drops.
        let _ = fs::remove_dir(&standalone_junction);
        let _ = fs::remove_dir(&nested_junction);
    }

    #[cfg(windows)]
    #[test]
    fn delete_permanently_preserves_locked_on_dir_not_empty_from_locked_child_while_deleting_unlocked_siblings()
     {
        use std::fs::{self, OpenOptions};
        use std::os::windows::fs::OpenOptionsExt;
        use tempfile::TempDir;

        let dir = TempDir::new().unwrap();
        let container = dir.path().join("container");
        let sub = container.join("sub");
        fs::create_dir_all(&sub).unwrap();

        let unlocked_top = container.join("unlocked.tmp");
        let unlocked_nested = sub.join("unlocked-nested.tmp");
        let locked_nested = sub.join("locked.tmp");
        fs::write(&unlocked_top, b"delete-me").unwrap();
        fs::write(&unlocked_nested, b"delete-me-too").unwrap();
        fs::write(&locked_nested, b"keep-locked").unwrap();

        // Hold exclusive handle (`share_mode(0)`) to trigger genuine ERROR_SHARING_VIOLATION (32).
        let _lock_guard = OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(0)
            .open(&locked_nested)
            .unwrap();

        let platform = Win32HygienePlatform::new();
        let status = platform.delete_permanently(&container);

        assert!(
            matches!(status, DeleteStatus::Locked(_)),
            "expected DeleteStatus::Locked when ERROR_DIR_NOT_EMPTY is caused solely by locked child, got: {status:?}"
        );
        assert!(
            !unlocked_top.exists(),
            "unlocked top sibling must be deleted"
        );
        assert!(
            !unlocked_nested.exists(),
            "unlocked nested sibling must be deleted"
        );
        assert!(locked_nested.exists(), "locked child remains intact");
    }

    #[cfg(windows)]
    #[test]
    fn delete_permanently_rechecks_reparse_immediately_before_read_dir() {
        use std::fs;
        use tempfile::TempDir;

        let dir = TempDir::new().unwrap();
        let outside_dir = dir.path().join("outside");
        fs::create_dir_all(&outside_dir).unwrap();
        let keep_file = outside_dir.join("keep.txt");
        fs::write(&keep_file, b"must survive").unwrap();

        let target_root = dir.path().join("target");
        let queued_sub = target_root.join("sub");
        fs::create_dir_all(&queued_sub).unwrap();

        let swapped_sub = queued_sub.clone();
        let outside_clone = outside_dir.clone();
        let status =
            win32_impl::delete_permanently_safe_with_pre_readdir_hook(&target_root, |dir_path| {
                if dir_path == swapped_sub {
                    fs::remove_dir(&swapped_sub).expect("remove queued empty subdir");
                    let mk = std::process::Command::new("cmd")
                        .args([
                            "/C",
                            "mklink",
                            "/J",
                            &swapped_sub.to_string_lossy(),
                            &outside_clone.to_string_lossy(),
                        ])
                        .status()
                        .expect("spawn mklink /J");
                    assert!(mk.success(), "mklink /J should succeed");
                }
            });

        assert!(
            keep_file.exists(),
            "outside target file must survive when a queued subdir becomes a junction before read_dir"
        );
        match status {
            DeleteStatus::Failed(reason) => {
                assert!(
                    !reason.contains("reparse point") && !reason.contains("os error"),
                    "unexpected raw error text: {reason}"
                );
            }
            other => panic!("expected DeleteStatus::Failed, got {other:?}"),
        }

        let _ = fs::remove_dir(&queued_sub);
    }

    #[test]
    fn classify_trash_err_distinguishes_sharing_locks_from_access_denied() {
        for locked_hr in [0x8027_000C_u32, 0x8027_000D, 0x8007_0020, 0x8007_0021] {
            let err = trash::Error::Os {
                code: locked_hr as i32,
                description: format!("hr={locked_hr:#010x}"),
            };
            assert!(
                matches!(classify_trash_err(&err), DeleteStatus::Locked(_)),
                "expected Locked for HRESULT {locked_hr:#010x}"
            );
        }

        for failed_hr in [0x8027_0007_u32, 0x8007_0005] {
            let err = trash::Error::Os {
                code: failed_hr as i32,
                description: format!("access denied ({failed_hr:#010x})"),
            };
            assert!(
                matches!(classify_trash_err(&err), DeleteStatus::Failed(_)),
                "expected Failed for HRESULT {failed_hr:#010x}"
            );
        }

        assert!(matches!(
            classify_io_delete_err(&std::io::Error::from_raw_os_error(32)),
            DeleteStatus::Locked(_)
        ));
        assert!(matches!(
            classify_io_delete_err(&std::io::Error::from_raw_os_error(33)),
            DeleteStatus::Locked(_)
        ));
        assert!(matches!(
            classify_io_delete_err(&std::io::Error::from_raw_os_error(5)),
            DeleteStatus::Failed(_)
        ));
    }

    #[test]
    fn classify_delete_errors_hide_raw_os_codes_and_hresults() {
        for locked_hr in [0x8027_000C_u32, 0x8027_000D, 0x8007_0020, 0x8007_0021] {
            let err = trash::Error::Os {
                code: locked_hr as i32,
                description: format!("HRESULT({locked_hr:#010X}) sharing violation"),
            };
            match classify_trash_err(&err) {
                DeleteStatus::Locked(reason) => {
                    assert!(!reason.is_empty());
                    assert!(
                        !reason.contains("0x80")
                            && !reason.contains("HRESULT")
                            && !reason.contains("os error"),
                        "leaked raw trash lock error: {reason}"
                    );
                }
                other => panic!("expected Locked, got {other:?}"),
            }
        }

        for failed_hr in [0x8027_0007_u32, 0x8007_0005, 0x8000_4005] {
            let err = trash::Error::Os {
                code: failed_hr as i32,
                description: format!("HRESULT({failed_hr:#010X}) failure"),
            };
            match classify_trash_err(&err) {
                DeleteStatus::Failed(reason) => {
                    assert!(!reason.is_empty());
                    assert!(
                        !reason.contains("0x80")
                            && !reason.contains("HRESULT")
                            && !reason.contains("os error"),
                        "leaked raw trash failure: {reason}"
                    );
                }
                other => panic!("expected Failed, got {other:?}"),
            }
        }

        for raw_code in [32, 33, 5, 145] {
            let status = classify_io_delete_err(&std::io::Error::from_raw_os_error(raw_code));
            let reason = match status {
                DeleteStatus::Locked(msg) | DeleteStatus::Failed(msg) => msg,
                DeleteStatus::Deleted => panic!("expected error status for os code {raw_code}"),
            };
            assert!(
                !reason.contains("os error") && !reason.contains(&raw_code.to_string()),
                "leaked raw os error {raw_code} in: {reason}"
            );
        }
    }

    #[test]
    fn path_may_still_exist_treats_only_not_found_as_vanished() {
        use tempfile::TempDir;

        assert!(metadata_result_may_exist(&Ok(())));
        assert!(metadata_result_may_exist::<()>(&Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "access denied",
        ))));
        assert!(!metadata_result_may_exist::<()>(&Err(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "missing",
        ))));

        let dir = TempDir::new().unwrap();
        let existing = dir.path().join("present.tmp");
        std::fs::write(&existing, b"data").unwrap();
        let missing = dir.path().join("vanished.tmp");

        assert!(path_may_still_exist(&existing));
        assert!(!path_may_still_exist(&missing));
    }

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

    #[test]
    fn curated_catalog_omits_global_pnpm_store_and_sets_temp_age_guard() {
        use std::fs;
        use tempfile::TempDir;

        let dir = TempDir::new().unwrap();
        let temp = dir.path().join("Temp");
        let local = dir.path().join("LocalAppData");
        let appdata = dir.path().join("AppData");
        let profile = dir.path().join("UserProfile");
        fs::create_dir_all(&temp).unwrap();
        fs::create_dir_all(local.join("pnpm").join("store")).unwrap();
        fs::create_dir_all(&appdata).unwrap();
        fs::create_dir_all(&profile).unwrap();

        let env = KnownCacheEnv {
            temp_dir: Some(temp.clone()),
            local_appdata: Some(local.clone()),
            appdata: Some(appdata),
            user_profile: Some(profile),
            cargo_home: None,
        };

        let specs = build_known_cache_targets_from_env(&env, 24);
        assert!(
            specs.iter().all(|s| s.id != "pnpm_store"),
            "global pnpm store must NEVER appear in curated auto-clean catalog"
        );
        assert!(
            specs.iter().all(|s| {
                !s.roots.iter().any(|r| {
                    r.to_string_lossy()
                        .to_ascii_lowercase()
                        .contains("pnpm\\store")
                })
            }),
            "no curated cache root may point at global pnpm store"
        );

        let win_temp = specs
            .iter()
            .find(|s| s.id == "windows_temp")
            .expect("windows_temp must be emitted");
        assert_eq!(win_temp.tier, CacheSafetyTier::Safe);
        assert_eq!(win_temp.category, CacheCategory::System);
        assert_eq!(win_temp.display_path, temp);
        assert_eq!(win_temp.roots, vec![temp.clone()]);
        assert_eq!(win_temp.min_age_hours, Some(24));

        // When temp_min_age_hours == 0, min_age_hours must be None
        let specs_zero = build_known_cache_targets_from_env(&env, 0);
        let win_temp_zero = specs_zero
            .iter()
            .find(|s| s.id == "windows_temp")
            .expect("windows_temp must be emitted when age guard is 0");
        assert_eq!(win_temp_zero.min_age_hours, None);

        // Tier 1 safe developer and system targets should be present
        for expected_id in [
            "windows_crash_dumps",
            "npm_cache",
            "pip_cache",
            "nuget_cache",
            "uv_cache",
            "yarn_cache",
            "bun_cache",
            "go_build_cache",
            "sccache",
        ] {
            let spec = specs
                .iter()
                .find(|s| s.id == expected_id)
                .unwrap_or_else(|| panic!("expected safe target '{expected_id}'"));
            assert_eq!(spec.tier, CacheSafetyTier::Safe);
        }
    }

    #[test]
    fn curated_catalog_discovers_ide_and_browser_pure_caches_without_touching_session_dirs() {
        use std::fs;
        use tempfile::TempDir;

        let dir = TempDir::new().unwrap();
        let local = dir.path().join("LocalAppData");
        let appdata = dir.path().join("AppData");
        let profile = dir.path().join("UserProfile");

        // IDE dirs: Code - Insiders and Antigravity IDE
        let code_insiders = appdata.join("Code - Insiders");
        fs::create_dir_all(code_insiders.join("CachedExtensionVSIXs")).unwrap();
        fs::create_dir_all(code_insiders.join("Cache").join("Cache_Data")).unwrap();
        fs::create_dir_all(code_insiders.join("User").join("globalStorage")).unwrap();
        fs::create_dir_all(code_insiders.join("Local Storage")).unwrap();

        let antigravity_ide = appdata.join("Antigravity IDE");
        fs::create_dir_all(antigravity_ide.join("CachedData")).unwrap();

        // Chrome with Default and Profile 2 + sensitive session dirs
        let chrome_ud = local.join("Google").join("Chrome").join("User Data");
        fs::create_dir_all(chrome_ud.join("Default").join("Cache").join("Cache_Data")).unwrap();
        fs::create_dir_all(chrome_ud.join("Default").join("Network")).unwrap();
        fs::create_dir_all(chrome_ud.join("Default").join("Local Storage")).unwrap();
        fs::create_dir_all(chrome_ud.join("Profile 2").join("GPUCache")).unwrap();
        fs::create_dir_all(chrome_ud.join("System Profile").join("GPUCache")).unwrap();

        // Firefox profile
        let ff_profiles = local.join("Mozilla").join("Firefox").join("Profiles");
        fs::create_dir_all(ff_profiles.join("abc123.default-release").join("cache2")).unwrap();

        // Discord
        let discord = appdata.join("discord");
        fs::create_dir_all(discord.join("Cache").join("Cache_Data")).unwrap();
        fs::create_dir_all(discord.join("Local Storage")).unwrap();

        let env = KnownCacheEnv {
            temp_dir: None,
            local_appdata: Some(local),
            appdata: Some(appdata),
            user_profile: Some(profile),
            cargo_home: None,
        };

        let specs = build_known_cache_targets_from_env(&env, 24);

        let vsix = specs
            .iter()
            .find(|s| s.id == "ide_vsix_code_insiders")
            .expect("ide_vsix_code_insiders must be emitted");
        assert_eq!(vsix.tier, CacheSafetyTier::Safe);
        assert_eq!(vsix.category, CacheCategory::Ide);
        assert_eq!(
            vsix.display_path,
            code_insiders.join("CachedExtensionVSIXs")
        );
        assert_eq!(vsix.roots, vec![code_insiders.join("CachedExtensionVSIXs")]);

        let ide_cache = specs
            .iter()
            .find(|s| s.id == "ide_cache_code_insiders")
            .expect("ide_cache_code_insiders must be emitted");
        assert_eq!(ide_cache.tier, CacheSafetyTier::Safe);
        assert_eq!(ide_cache.category, CacheCategory::Ide);
        assert_eq!(ide_cache.display_path, code_insiders);
        assert!(ide_cache.roots.contains(&code_insiders.join("CachedData")));
        assert!(
            ide_cache
                .roots
                .contains(&code_insiders.join("Cache").join("Cache_Data"))
        );
        assert!(ide_cache.roots.contains(&code_insiders.join("Code Cache")));
        assert!(ide_cache.roots.contains(&code_insiders.join("GPUCache")));
        assert_eq!(ide_cache.roots.len(), 4);

        assert!(
            specs.iter().any(|s| s.id == "ide_vsix_antigravity_ide"),
            "slug for 'Antigravity IDE' must be antigravity_ide"
        );
        assert!(specs.iter().any(|s| s.id == "ide_cache_antigravity_ide"));

        let chrome = specs
            .iter()
            .find(|s| s.id == "browser_chrome")
            .expect("browser_chrome must be emitted");
        assert_eq!(chrome.tier, CacheSafetyTier::Safe);
        assert_eq!(chrome.category, CacheCategory::Browser);
        assert_eq!(chrome.display_path, chrome_ud);
        assert!(
            chrome
                .roots
                .contains(&chrome_ud.join("Default").join("Cache").join("Cache_Data"))
        );
        assert!(
            chrome
                .roots
                .contains(&chrome_ud.join("Profile 2").join("GPUCache"))
        );
        assert!(
            chrome
                .roots
                .iter()
                .all(|r| !r.to_string_lossy().contains("System Profile")),
            "System Profile must not be matched as Default or Profile *"
        );

        let firefox = specs
            .iter()
            .find(|s| s.id == "browser_firefox")
            .expect("browser_firefox must be emitted");
        assert_eq!(firefox.tier, CacheSafetyTier::Safe);
        assert_eq!(firefox.category, CacheCategory::Browser);
        assert_eq!(firefox.display_path, ff_profiles);
        assert_eq!(
            firefox.roots,
            vec![ff_profiles.join("abc123.default-release").join("cache2")]
        );

        let discord_spec = specs
            .iter()
            .find(|s| s.id == "discord_cache")
            .expect("discord_cache must be emitted");
        assert_eq!(discord_spec.tier, CacheSafetyTier::Safe);
        assert_eq!(discord_spec.category, CacheCategory::System);
        assert_eq!(discord_spec.display_path, discord);
        assert_eq!(discord_spec.roots.len(), 3);

        // No sensitive session/profile directories may appear in ANY emitted root
        for forbidden in [
            "user",
            "globalstorage",
            "workspacestorage",
            "local storage",
            "cookies",
            "network",
            "login data",
            "bookmarks",
            "indexeddb",
            "sessions",
        ] {
            for spec in &specs {
                for root in &spec.roots {
                    let lower = root.to_string_lossy().to_ascii_lowercase();
                    assert!(
                        !lower.ends_with(forbidden) && !lower.contains(&format!("\\{forbidden}\\")),
                        "sensitive dir '{forbidden}' leaked into root '{}' of '{}'",
                        root.display(),
                        spec.id
                    );
                }
            }
        }
    }

    #[test]
    fn curated_catalog_classifies_shaders_cargo_nuget_packages_playwright_and_ai_as_review() {
        use std::fs;
        use tempfile::TempDir;

        let dir = TempDir::new().unwrap();
        let local = dir.path().join("LocalAppData");
        let profile = dir.path().join("UserProfile");
        let cargo = dir.path().join("CargoHome");

        fs::create_dir_all(local.join("NVIDIA").join("DXCache")).unwrap();
        fs::create_dir_all(local.join("NVIDIA Corporation").join("NV_Cache")).unwrap();
        fs::create_dir_all(local.join("AMD").join("GLCache")).unwrap();
        fs::create_dir_all(local.join("Intel").join("ShaderCache")).unwrap();
        fs::create_dir_all(profile.join(".cache").join("huggingface")).unwrap();
        fs::create_dir_all(cargo.join("git").join("checkouts")).unwrap();

        let env = KnownCacheEnv {
            temp_dir: None,
            local_appdata: Some(local.clone()),
            appdata: None,
            user_profile: Some(profile.clone()),
            cargo_home: Some(cargo.clone()),
        };

        let specs = build_known_cache_targets_from_env(&env, 24);

        for (id, expected_cat) in [
            ("directx_shaders", CacheCategory::System),
            ("nvidia_shaders", CacheCategory::System),
            ("amd_shaders", CacheCategory::System),
            ("intel_shaders", CacheCategory::System),
            ("cargo_cache", CacheCategory::Developer),
            ("cargo_src", CacheCategory::Developer),
            ("nuget_packages", CacheCategory::Developer),
            ("playwright_browsers", CacheCategory::Developer),
            ("gradle_caches", CacheCategory::Developer),
            ("maven_repository", CacheCategory::Developer),
            ("ai_model_caches", CacheCategory::Developer),
        ] {
            let spec = specs
                .iter()
                .find(|s| s.id == id)
                .unwrap_or_else(|| panic!("expected review target '{id}'"));
            assert_eq!(
                spec.tier,
                CacheSafetyTier::Review,
                "target '{id}' must be Review"
            );
            assert_eq!(
                spec.category, expected_cat,
                "target '{id}' category mismatch"
            );
        }

        let nvidia = specs.iter().find(|s| s.id == "nvidia_shaders").unwrap();
        assert_eq!(
            nvidia.roots,
            vec![
                local.join("NVIDIA").join("DXCache"),
                local.join("NVIDIA Corporation").join("NV_Cache"),
            ]
        );
        assert_eq!(nvidia.display_path, local.join("NVIDIA").join("DXCache"));

        let cargo_src = specs.iter().find(|s| s.id == "cargo_src").unwrap();
        assert_eq!(cargo_src.display_path, cargo.join("git").join("checkouts"));

        let ai = specs.iter().find(|s| s.id == "ai_model_caches").unwrap();
        assert_eq!(ai.roots, vec![profile.join(".cache").join("huggingface")]);
        assert_eq!(ai.display_path, profile.join(".cache").join("huggingface"));
    }

    #[cfg(windows)]
    #[test]
    fn curated_catalog_skips_reparse_parent_ide_and_browser_profile_dirs() {
        use std::fs;
        use tempfile::TempDir;

        let dir = TempDir::new().unwrap();
        let local = dir.path().join("LocalAppData");
        let appdata = dir.path().join("AppData");
        let outside = dir.path().join("OutsideTarget");
        fs::create_dir_all(&local).unwrap();
        fs::create_dir_all(&appdata).unwrap();
        fs::create_dir_all(outside.join("Cache").join("Cache_Data")).unwrap();
        fs::create_dir_all(outside.join("Default").join("GPUCache")).unwrap();
        fs::create_dir_all(outside.join("cache2")).unwrap();

        let make_junction = |link: &Path, target: &Path| {
            let status = std::process::Command::new("cmd")
                .args([
                    "/C",
                    "mklink",
                    "/J",
                    &link.to_string_lossy(),
                    &target.to_string_lossy(),
                ])
                .status()
                .unwrap();
            assert!(status.success(), "mklink /J should succeed");
        };

        // 1. IDE dir `Code` is itself a junction -> must be skipped completely
        let code_junction = appdata.join("Code");
        make_junction(&code_junction, &outside);

        // 2. IDE dir `Cursor` is real, but its `Cache` intermediate dir is a junction ->
        //    `Cache\Cache_Data` must be omitted while other safe subdirs remain.
        let cursor_dir = appdata.join("Cursor");
        fs::create_dir_all(&cursor_dir).unwrap();
        let cursor_cache_junction = cursor_dir.join("Cache");
        make_junction(&cursor_cache_junction, &outside);

        // 3. Chrome `User Data` is real with a real `Default` profile and a junction `Profile 1`
        let chrome_ud = local.join("Google").join("Chrome").join("User Data");
        fs::create_dir_all(chrome_ud.join("Default").join("GPUCache")).unwrap();
        let chrome_profile_junction = chrome_ud.join("Profile 1");
        make_junction(&chrome_profile_junction, &outside);

        // 4. Edge `User Data` itself is a junction -> `browser_edge` must be skipped
        let edge_parent = local.join("Microsoft").join("Edge");
        fs::create_dir_all(&edge_parent).unwrap();
        let edge_ud_junction = edge_parent.join("User Data");
        make_junction(&edge_ud_junction, &outside);

        // 5. Firefox `Profiles` contains a junction profile -> must be skipped
        let ff_profiles = local.join("Mozilla").join("Firefox").join("Profiles");
        fs::create_dir_all(&ff_profiles).unwrap();
        let ff_profile_junction = ff_profiles.join("linked.default");
        make_junction(&ff_profile_junction, &outside);

        // 6. NVIDIA parent dir is a junction -> `nvidia_shaders` must be skipped
        let nvidia_junction = local.join("NVIDIA");
        make_junction(&nvidia_junction, &outside);
        fs::create_dir_all(outside.join("DXCache")).unwrap();

        let env = KnownCacheEnv {
            temp_dir: None,
            local_appdata: Some(local),
            appdata: Some(appdata),
            user_profile: None,
            cargo_home: None,
        };

        let specs = build_known_cache_targets_from_env(&env, 24);

        assert!(
            specs.iter().all(|s| !s.id.ends_with("_code")),
            "junction IDE dir 'Code' must not produce any targets"
        );

        let cursor_cache = specs
            .iter()
            .find(|s| s.id == "ide_cache_cursor")
            .expect("real Cursor dir should still emit ide_cache_cursor");
        assert!(
            cursor_cache
                .roots
                .iter()
                .all(|r| !r.to_string_lossy().contains("Cache_Data")),
            "junction intermediate 'Cache' must exclude Cache\\Cache_Data"
        );

        let chrome = specs
            .iter()
            .find(|s| s.id == "browser_chrome")
            .expect("Chrome with real Default profile must still be emitted");
        assert!(
            chrome
                .roots
                .iter()
                .all(|r| !r.to_string_lossy().contains("Profile 1")),
            "junction browser profile 'Profile 1' must be skipped"
        );
        assert!(
            chrome
                .roots
                .iter()
                .any(|r| r.to_string_lossy().contains("Default"))
        );

        assert!(
            specs.iter().all(|s| s.id != "browser_edge"),
            "junction Edge User Data dir must be skipped"
        );
        assert!(
            specs.iter().all(|s| s.id != "browser_firefox"),
            "Firefox Profiles containing only a junction profile must be skipped"
        );
        assert!(
            specs.iter().all(|s| s.id != "nvidia_shaders"),
            "junction NVIDIA parent dir must be skipped"
        );

        // Clean up junctions before TempDir drops
        let _ = fs::remove_dir(&nvidia_junction);
        let _ = fs::remove_dir(&ff_profile_junction);
        let _ = fs::remove_dir(&edge_ud_junction);
        let _ = fs::remove_dir(&chrome_profile_junction);
        let _ = fs::remove_dir(&cursor_cache_junction);
        let _ = fs::remove_dir(&code_junction);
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
