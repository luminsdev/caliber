//! Dry-run cache scanner, stale project artifact finder, and Recycle-Bin-first cleaner.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use chrono::Utc;

use crate::core::config::HygieneConfig;
use crate::core::error::{AppError, ErrorCode};
use crate::core::platform::hygiene::{DeleteStatus, HygienePlatform, KnownCacheSpec};
use crate::modules::hygiene::path_guard::{
    is_reparse_or_symlink, validate_allowlisted_root, validate_candidate_under_root,
};
use crate::modules::hygiene::types::{
    CacheScanReport, CacheTargetSummary, CleanCachesResult, CleanItemFailure, ProjectArtifactKind,
    ProjectArtifactSummary,
};

const MAX_CACHE_WALK_DEPTH: usize = 32;
const MAX_PROJECT_WALK_DEPTH: usize = 6;
const MAX_SAMPLE_PATHS: usize = 5;
const MAX_FAILURES_REPORTED: usize = 40;

#[derive(Default)]
struct WalkStats {
    file_count: u32,
    total_bytes: u64,
    sample_paths: Vec<String>,
    reparse_skipped_count: u32,
}

fn walk_dir_safe(dir: &Path, depth: usize, stats: &mut WalkStats) {
    if depth > MAX_CACHE_WALK_DEPTH {
        return;
    }

    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };

    for entry in entries.flatten() {
        let path = entry.path();
        match is_reparse_or_symlink(&path) {
            Ok(true) => {
                stats.reparse_skipped_count = stats.reparse_skipped_count.saturating_add(1);
                continue;
            }
            Err(_) => continue,
            Ok(false) => {}
        }

        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };

        if meta.is_dir() {
            walk_dir_safe(&path, depth + 1, stats);
        } else if meta.is_file() {
            stats.file_count = stats.file_count.saturating_add(1);
            stats.total_bytes = stats.total_bytes.saturating_add(meta.len());
            if stats.sample_paths.len() < MAX_SAMPLE_PATHS {
                stats.sample_paths.push(path.to_string_lossy().into_owned());
            }
        }
    }
}

fn measure_item_bytes(path: &Path) -> u64 {
    if let Ok(true) = is_reparse_or_symlink(path) {
        return 0;
    }
    let Ok(meta) = fs::symlink_metadata(path) else {
        return 0;
    };
    if meta.is_file() {
        return meta.len();
    }
    if meta.is_dir() {
        let mut stats = WalkStats::default();
        walk_dir_safe(path, 0, &mut stats);
        return stats.total_bytes;
    }
    0
}

fn scan_known_target(spec: &KnownCacheSpec) -> CacheTargetSummary {
    let root_str = spec.root_path.to_string_lossy().into_owned();
    if !spec.root_path.exists() {
        return CacheTargetSummary {
            id: spec.id.clone(),
            name: spec.name.clone(),
            description: spec.description.clone(),
            category: spec.category,
            root_path: root_str,
            exists: false,
            file_count: 0,
            total_bytes: 0.0,
            sample_paths: Vec::new(),
            reparse_skipped_count: 0,
        };
    }

    let Ok(canon_root) = validate_allowlisted_root(&spec.root_path) else {
        return CacheTargetSummary {
            id: spec.id.clone(),
            name: spec.name.clone(),
            description: spec.description.clone(),
            category: spec.category,
            root_path: root_str,
            exists: false,
            file_count: 0,
            total_bytes: 0.0,
            sample_paths: Vec::new(),
            reparse_skipped_count: 1,
        };
    };

    let mut stats = WalkStats::default();
    walk_dir_safe(&canon_root, 0, &mut stats);

    CacheTargetSummary {
        id: spec.id.clone(),
        name: spec.name.clone(),
        description: spec.description.clone(),
        category: spec.category,
        root_path: root_str,
        exists: true,
        file_count: stats.file_count,
        total_bytes: stats.total_bytes as f64,
        sample_paths: stats.sample_paths,
        reparse_skipped_count: stats.reparse_skipped_count,
    }
}

fn days_since_modified(path: &Path, now: SystemTime) -> u32 {
    let modified = fs::symlink_metadata(path)
        .and_then(|m| m.modified())
        .unwrap_or(now);
    let elapsed = now.duration_since(modified).unwrap_or(Duration::ZERO);
    u32::try_from(elapsed.as_secs() / 86_400).unwrap_or(u32::MAX)
}

fn project_activity_days(parent_dir: &Path, artifact_dir: &Path, now: SystemTime) -> u32 {
    let mut freshest = days_since_modified(artifact_dir, now);
    for marker in ["package.json", "Cargo.toml", "pnpm-lock.yaml", "Cargo.lock"] {
        let candidate = parent_dir.join(marker);
        if candidate.exists() {
            freshest = freshest.min(days_since_modified(&candidate, now));
        }
    }
    freshest
}

fn discover_stale_artifacts_in_dir(
    dir: &Path,
    depth: usize,
    stale_days: u32,
    now: SystemTime,
    out: &mut Vec<ProjectArtifactSummary>,
) {
    if depth > MAX_PROJECT_WALK_DEPTH {
        return;
    }

    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };

    for entry in entries.flatten() {
        let path = entry.path();
        if matches!(is_reparse_or_symlink(&path), Ok(true) | Err(_)) {
            continue;
        }
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if !meta.is_dir() {
            continue;
        }

        let Some(dir_name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let lower = dir_name.to_ascii_lowercase();

        // Skip hidden VCS/editor folders
        if lower == ".git" || lower == ".hg" || lower == ".svn" || lower == ".venv" {
            continue;
        }

        let matched_kind = if lower == "node_modules" && dir.join("package.json").exists() {
            Some(ProjectArtifactKind::NodeModules)
        } else if lower == "target" && dir.join("Cargo.toml").exists() {
            Some(ProjectArtifactKind::CargoTarget)
        } else {
            None
        };

        if let Some(kind) = matched_kind {
            let age_days = project_activity_days(dir, &path, now);
            if age_days >= stale_days {
                let mut stats = WalkStats::default();
                walk_dir_safe(&path, 0, &mut stats);
                let project_name = dir
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("project")
                    .to_string();
                out.push(ProjectArtifactSummary {
                    path: path.to_string_lossy().into_owned(),
                    project_name,
                    kind,
                    file_count: stats.file_count,
                    total_bytes: stats.total_bytes as f64,
                    days_since_modified: age_days,
                });
            }
            // Never recurse into `node_modules` or `target` looking for nested projects.
            continue;
        }

        discover_stale_artifacts_in_dir(&path, depth + 1, stale_days, now, out);
    }
}

pub fn scan_caches(
    platform: &dyn HygienePlatform,
    config: &HygieneConfig,
    target_filter: Option<&[String]>,
    include_project_artifacts: bool,
) -> CacheScanReport {
    let filter_set: Option<HashSet<String>> = target_filter.map(|ids| {
        ids.iter()
            .map(|id| id.trim().to_ascii_lowercase())
            .filter(|id| !id.is_empty())
            .collect()
    });

    let specs = platform.resolve_known_cache_targets();
    let mut targets = Vec::new();
    for spec in &specs {
        if let Some(ref allowed) = filter_set
            && !allowed.contains(&spec.id.to_ascii_lowercase())
        {
            continue;
        }
        targets.push(scan_known_target(spec));
    }

    targets.sort_by(|a, b| {
        b.total_bytes
            .total_cmp(&a.total_bytes)
            .then_with(|| a.name.cmp(&b.name))
    });

    let mut project_artifacts = Vec::new();
    let mut warnings = Vec::new();
    if include_project_artifacts {
        let now = SystemTime::now();
        for raw_root in &config.project_scan_roots {
            let root = PathBuf::from(raw_root);
            match validate_allowlisted_root(&root) {
                Ok(canon) => {
                    discover_stale_artifacts_in_dir(
                        &canon,
                        0,
                        config.stale_days,
                        now,
                        &mut project_artifacts,
                    );
                }
                Err(err) => {
                    warnings.push(format!(
                        "Skipped project scan root '{raw_root}': {}",
                        err.message
                    ));
                }
            }
        }
        project_artifacts.sort_by(|a, b| b.total_bytes.total_cmp(&a.total_bytes));
    }

    let target_bytes: f64 = targets.iter().map(|t| t.total_bytes).sum();
    let artifact_bytes: f64 = project_artifacts.iter().map(|a| a.total_bytes).sum();

    CacheScanReport {
        targets,
        project_artifacts,
        total_reclaimable_bytes: target_bytes + artifact_bytes,
        scanned_at: Utc::now().to_rfc3339(),
        warnings,
    }
}

pub fn clean_caches(
    platform: &dyn HygienePlatform,
    config: &HygieneConfig,
    target_ids: &[String],
    artifact_paths: &[String],
    permanent: bool,
) -> Result<CleanCachesResult, AppError> {
    if target_ids.is_empty() && artifact_paths.is_empty() {
        return Err(AppError::user(
            ErrorCode::InvalidInput,
            "Select at least one cache target or stale project folder to clean.",
        ));
    }

    let known_specs = platform.resolve_known_cache_targets();
    let mut acc = CleanAccumulator::default();

    // 1. Clean allowlisted known cache targets (immediate children under each allowlisted root).
    for raw_id in target_ids {
        let id = raw_id.trim();
        let spec = known_specs
            .iter()
            .find(|s| s.id.eq_ignore_ascii_case(id))
            .ok_or_else(|| {
                AppError::user(
                    ErrorCode::PathNotAllowed,
                    format!("Unknown cache target '{id}' is not on the allowlist."),
                )
            })?;

        if !spec.root_path.exists() {
            continue;
        }

        let canon_root = validate_allowlisted_root(&spec.root_path)?;
        let Ok(children) = fs::read_dir(&canon_root) else {
            acc.skipped_locked_count = acc.skipped_locked_count.saturating_add(1);
            continue;
        };

        for entry in children.flatten() {
            let child_path = entry.path();
            let validated = match validate_candidate_under_root(&canon_root, &child_path) {
                Ok(p) => p,
                Err(_) => continue, // Skip symlinks/junctions silently without deleting
            };

            let item_bytes = measure_item_bytes(&validated);
            let status = if permanent {
                platform.delete_permanently(&validated)
            } else {
                platform.delete_to_recycle_bin(&validated)
            };

            acc.record(&validated, item_bytes, status);
        }
    }

    // 2. Clean user-selected stale `node_modules` / `target` directories strictly inside configured roots.
    let valid_project_roots: Vec<PathBuf> = config
        .project_scan_roots
        .iter()
        .filter_map(|raw| validate_allowlisted_root(Path::new(raw)).ok())
        .collect();

    for raw_artifact in artifact_paths {
        let artifact = PathBuf::from(raw_artifact.trim());
        let file_name = artifact
            .file_name()
            .and_then(|n| n.to_str())
            .map(|n| n.to_ascii_lowercase());
        if !matches!(file_name.as_deref(), Some("node_modules" | "target")) {
            return Err(AppError::user(
                ErrorCode::PathNotAllowed,
                format!(
                    "Refused artifact '{}': only 'node_modules' and 'target' directories may be cleaned.",
                    artifact.display()
                ),
            ));
        }

        let mut validated: Option<PathBuf> = None;
        for root in &valid_project_roots {
            if let Ok(canon) = validate_candidate_under_root(root, &artifact) {
                validated = Some(canon);
                break;
            }
        }

        let canon_artifact = validated.ok_or_else(|| {
            AppError::user(
                ErrorCode::PathNotAllowed,
                format!(
                    "Refused artifact '{}': path is outside configured project scan roots or contains a symlink/junction.",
                    artifact.display()
                ),
            )
        })?;

        if !canon_artifact.is_dir() {
            return Err(AppError::user(
                ErrorCode::PathNotAllowed,
                format!(
                    "Refused artifact '{}': target must be a directory.",
                    artifact.display()
                ),
            ));
        }

        let marker_name = if file_name.as_deref() == Some("node_modules") {
            "package.json"
        } else {
            "Cargo.toml"
        };
        let has_marker = canon_artifact
            .parent()
            .is_some_and(|parent| parent.join(marker_name).exists());
        if !has_marker {
            return Err(AppError::user(
                ErrorCode::PathNotAllowed,
                format!(
                    "Refused artifact '{}': parent directory is missing '{marker_name}'.",
                    artifact.display()
                ),
            ));
        }

        let item_bytes = measure_item_bytes(&canon_artifact);
        let status = if permanent {
            platform.delete_permanently(&canon_artifact)
        } else {
            platform.delete_to_recycle_bin(&canon_artifact)
        };

        acc.record(&canon_artifact, item_bytes, status);
    }

    Ok(CleanCachesResult {
        permanent,
        deleted_count: acc.deleted_count,
        skipped_locked_count: acc.skipped_locked_count,
        failed_count: acc.failed_count,
        reclaimed_bytes: acc.reclaimed_bytes as f64,
        failures: acc.failures,
    })
}

#[derive(Default)]
struct CleanAccumulator {
    deleted_count: u32,
    skipped_locked_count: u32,
    failed_count: u32,
    reclaimed_bytes: u64,
    failures: Vec<CleanItemFailure>,
}

impl CleanAccumulator {
    fn record(&mut self, path: &Path, item_bytes: u64, status: DeleteStatus) {
        match status {
            DeleteStatus::Deleted => {
                self.deleted_count = self.deleted_count.saturating_add(1);
                self.reclaimed_bytes = self.reclaimed_bytes.saturating_add(item_bytes);
            }
            DeleteStatus::Locked(reason) => {
                self.skipped_locked_count = self.skipped_locked_count.saturating_add(1);
                if self.failures.len() < MAX_FAILURES_REPORTED {
                    self.failures.push(CleanItemFailure {
                        path: path.to_string_lossy().into_owned(),
                        reason,
                        locked: true,
                    });
                }
            }
            DeleteStatus::Failed(reason) => {
                self.failed_count = self.failed_count.saturating_add(1);
                if self.failures.len() < MAX_FAILURES_REPORTED {
                    self.failures.push(CleanItemFailure {
                        path: path.to_string_lossy().into_owned(),
                        reason,
                        locked: false,
                    });
                }
            }
        }
    }
}
