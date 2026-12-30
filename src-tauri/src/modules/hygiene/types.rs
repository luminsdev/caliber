use serde::{Deserialize, Serialize};
use specta::Type;

pub use crate::core::platform::hygiene::{
    CacheCategory, CacheSafetyTier, DriveStorageOverview, StartupSource,
};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CacheEntryPreview {
    pub name: String,
    pub path: String,
    pub bytes: f64,
    pub is_dir: bool,
    pub days_since_modified: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CacheTargetSummary {
    pub id: String,
    pub name: String,
    pub description: String,
    pub impact: String,
    pub tier: CacheSafetyTier,
    pub category: CacheCategory,
    pub root_path: String,
    pub exists: bool,
    pub file_count: u32,
    pub total_bytes: f64,
    pub top_entries: Vec<CacheEntryPreview>,
    pub reparse_skipped_count: u32,
    pub min_age_hours: Option<u32>,
    pub skipped_recent_count: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum ProjectArtifactKind {
    NodeModules,
    CargoTarget,
    PythonVenv,
    NextBuild,
    NuxtBuild,
    DotnetBuild,
    LocalPnpmStore,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ProjectArtifactSummary {
    pub path: String,
    pub project_name: String,
    pub kind: ProjectArtifactKind,
    pub file_count: u32,
    pub total_bytes: f64,
    pub days_since_modified: u32,
    pub is_stale: bool,
    // File data is hard-linked with a pnpm store or project, so deleting this folder alone frees
    // little space. Excluded from every byte total in `CacheScanReport`.
    pub shared_storage: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum RadarItemKind {
    ToolManaged,
    AppData,
    DotfileData,
    BackupFolder,
    LargeInstaller,
    VirtualDisk,
    CustomRootItem,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SpaceRadarItem {
    pub id: String,
    pub name: String,
    pub path: String,
    // `false` for a single file. Only folders can be explored.
    pub is_folder: bool,
    pub bytes: f64,
    pub file_count: u32,
    pub kind: RadarItemKind,
    pub reason: String,
    pub recommended_command: Option<String>,
    pub days_since_modified: u32,
    pub truncated: bool,
    // `None` if there is no earlier scan to compare with.
    pub earlier: Option<EarlierSize>,
}

/// Size of a [`SpaceRadarItem`] in an earlier scan.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct EarlierSize {
    pub scanned_at: String,
    // `None` if that scan did not see the item.
    pub bytes: Option<f64>,
}

/// A folder that Space Radar leaves out, although it exists and can be large.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SkippedLocation {
    pub name: String,
    pub path: String,
}

/// What a Space Radar scan did not measure.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SpaceCoverage {
    pub skipped: Vec<SkippedLocation>,
    pub unreadable_folder_count: u32,
}

/// One step of the path from the analyzed folder down to the shown one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct FolderCrumb {
    pub folder: u32,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct FolderRow {
    // Identifies the folder within its analysis.
    pub folder: u32,
    pub name: String,
    pub path: String,
    pub bytes: f64,
    pub file_count: u32,
    // Age of the newest file, or `None` without files.
    pub days_since_modified: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct FolderFile {
    pub name: String,
    pub path: String,
    pub bytes: f64,
    pub days_since_modified: Option<u32>,
}

/// Contents of one folder of an analysis. All sizes include subfolders unless they say otherwise.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct FolderListing {
    pub analysis_id: String,
    pub folder: u32,
    pub path: String,
    // Starts with the analyzed folder and ends with this one.
    pub crumbs: Vec<FolderCrumb>,
    pub bytes: f64,
    pub file_count: u32,
    pub folder_count: u32,
    // Largest first.
    pub folders: Vec<FolderRow>,
    // Smaller subfolders that `folders` leaves out.
    pub unlisted_folder_count: u32,
    pub unlisted_folder_bytes: f64,
    // Largest files directly in this folder, or `None` if it can no longer be read.
    pub files: Option<Vec<FolderFile>>,
    pub direct_file_count: u32,
    pub direct_bytes: f64,
    // Subfolders could not be indexed. They are part of `direct_bytes` and `direct_file_count`.
    pub has_unindexed_folders: bool,
    pub unreadable_folder_count: u32,
    pub skipped_link_count: u32,
    // The analysis stopped at its safety limit, so totals are too low.
    pub capped: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CacheScanOptions {
    pub target_ids: Option<Vec<String>>,
    pub include_project_artifacts: bool,
    pub include_space_radar: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CacheScanReport {
    pub storage_overview: Option<DriveStorageOverview>,
    pub targets: Vec<CacheTargetSummary>,
    pub project_artifacts: Vec<ProjectArtifactSummary>,
    pub space_radar: Vec<SpaceRadarItem>,
    // `None` if the scan left out Space Radar.
    pub space_coverage: Option<SpaceCoverage>,
    pub total_reclaimable_bytes: f64,
    pub total_safe_bytes: f64,
    pub total_review_bytes: f64,
    pub total_active_artifact_bytes: f64,
    pub scanned_at: String,
    pub warnings: Vec<String>,
    // The scan was cancelled or could not finish. Rows that are present are complete, but other
    // locations are missing.
    pub incomplete: bool,
    pub finished_locations: u32,
    pub total_locations: u32,
}

/// One finished row of a running scan.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum ScanRow {
    Target(CacheTargetSummary),
    Artifact(ProjectArtifactSummary),
    Radar(SpaceRadarItem),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct HygieneScanProgress {
    pub scan_id: String,
    pub finished_locations: u32,
    // Grows while project folders are still being found.
    pub total_locations: u32,
    pub scanned_items: u32,
    pub measured_bytes: f64,
    pub current_location: String,
    // Rows finished since the previous event. `CacheScanReport` stays authoritative because a
    // suspended window misses events.
    pub targets: Vec<CacheTargetSummary>,
    pub project_artifacts: Vec<ProjectArtifactSummary>,
    pub space_radar: Vec<SpaceRadarItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CleanItemFailure {
    pub path: String,
    pub reason: String,
    pub locked: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CleanCachesResult {
    pub permanent: bool,
    pub deleted_count: u32,
    pub skipped_locked_count: u32,
    pub failed_count: u32,
    pub reclaimed_bytes: f64,
    pub failures: Vec<CleanItemFailure>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum StartupReadOnlyKind {
    AdminRequired,
    PolicyManaged,
    WindowsSettingsManaged,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct StartupEntry {
    pub id: String,
    pub name: String,
    pub command: String,
    pub location: String,
    pub source: StartupSource,
    pub enabled: bool,
    pub can_modify: bool,
    pub read_only_kind: Option<StartupReadOnlyKind>,
    pub read_only_reason: Option<String>,
    pub package_family_name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct StartupSnapshot {
    pub entries: Vec<StartupEntry>,
    pub read_only_count: u32,
    pub migrated_legacy_count: u32,
    pub warnings: Vec<String>,
    pub captured_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct StartupEntryFootprint {
    pub entry_id: String,
    pub primary_pid: u32,
    pub primary_process_name: String,
    pub matched_root_pids: Vec<u32>,
    pub process_count: u32,
    pub memory_bytes: f64,
    pub cpu_usage_percent: f32,
    pub access_limited: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct StartupRootFootprint {
    pub pid: u32,
    pub memory_bytes: f64,
    pub cpu_usage_percent: f32,
    pub access_limited: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct StartupBootTaxSnapshot {
    pub cpu_ready: bool,
    pub footprints: Vec<StartupEntryFootprint>,
    pub unique_roots: Vec<StartupRootFootprint>,
    pub captured_at: String,
}
