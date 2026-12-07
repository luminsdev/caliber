use serde::{Deserialize, Serialize};
use specta::Type;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum CacheCategory {
    System,
    Developer,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CacheTargetSummary {
    pub id: String,
    pub name: String,
    pub description: String,
    pub category: CacheCategory,
    pub root_path: String,
    pub exists: bool,
    pub file_count: u32,
    pub total_bytes: f64,
    pub sample_paths: Vec<String>,
    pub reparse_skipped_count: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum ProjectArtifactKind {
    NodeModules,
    CargoTarget,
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
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CacheScanReport {
    pub targets: Vec<CacheTargetSummary>,
    pub project_artifacts: Vec<ProjectArtifactSummary>,
    pub total_reclaimable_bytes: f64,
    pub scanned_at: String,
    pub warnings: Vec<String>,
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
pub enum StartupSource {
    HkcuRun,
    HklmRun,
    HklmRunWow64,
    UserStartupFolder,
    CommonStartupFolder,
}

impl StartupSource {
    pub fn is_user_modifiable(self) -> bool {
        matches!(self, Self::HkcuRun | Self::UserStartupFolder)
    }

    pub fn prefix(self) -> &'static str {
        match self {
            Self::HkcuRun => "hkcu",
            Self::HklmRun => "hklm",
            Self::HklmRunWow64 => "hklm_wow64",
            Self::UserStartupFolder => "user_folder",
            Self::CommonStartupFolder => "common_folder",
        }
    }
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
    pub read_only_reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct StartupSnapshot {
    pub entries: Vec<StartupEntry>,
    pub read_only_count: u32,
    pub captured_at: String,
}
