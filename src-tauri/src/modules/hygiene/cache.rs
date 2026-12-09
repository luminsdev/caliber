//! Dry-run cache scanner, stale project artifact finder, and Recycle-Bin-first cleaner.

use std::collections::HashSet;
use std::fs;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, SystemTime};

use chrono::Utc;

use crate::core::config::HygieneConfig;
use crate::core::error::{AppError, ErrorCode};
use crate::core::platform::hygiene::{DeleteStatus, HygienePlatform, KnownCacheSpec};
use crate::modules::hygiene::path_guard::{
    metadata_is_reparse_or_symlink, validate_allowlisted_root,
    validate_candidate_under_canonical_root,
};
use crate::modules::hygiene::types::{
    CacheSafetyTier, CacheScanReport, CacheTargetSummary, CleanCachesResult, CleanItemFailure,
    ProjectArtifactKind, ProjectArtifactSummary,
};

const MAX_CACHE_WALK_DEPTH: usize = 32;
const MAX_PROJECT_WALK_DEPTH: usize = 6;
const MAX_FAILURES_REPORTED: usize = 40;

const SKIP_PROJECT_SUBDIRS: &[&str] = &[
    ".git",
    ".hg",
    ".svn",
    ".venv",
    "dist",
    "build",
    ".next",
    "vendor",
    "__pycache__",
    ".gradle",
    ".vs",
];

#[derive(Default)]
struct WalkStats {
    file_count: u32,
    total_bytes: u64,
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
        // Single `entry.metadata()` reads cached `WIN32_FIND_DATAW` on Windows (zero extra syscalls)
        // and does not follow symlinks or NTFS reparse points.
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if metadata_is_reparse_or_symlink(&meta) {
            stats.reparse_skipped_count = stats.reparse_skipped_count.saturating_add(1);
            continue;
        }

        if meta.is_dir() {
            let path = entry.path();
            walk_dir_safe(&path, depth + 1, stats);
        } else if meta.is_file() {
            stats.file_count = stats.file_count.saturating_add(1);
            stats.total_bytes = stats.total_bytes.saturating_add(meta.len());
        }
    }
}

fn measure_item_bytes(path: &Path) -> u64 {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return 0;
    };
    if metadata_is_reparse_or_symlink(&meta) {
        return 0;
    }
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
    let root_str = spec.display_path.to_string_lossy().into_owned();
    let mut stats = WalkStats::default();
    let mut any_exists = false;

    for root in &spec.roots {
        if let Err(err) = fs::symlink_metadata(root)
            && err.kind() == std::io::ErrorKind::NotFound
        {
            continue;
        }

        match validate_allowlisted_root(root) {
            Ok(canon_root) => {
                any_exists = true;
                walk_dir_safe(&canon_root, 0, &mut stats);
            }
            Err(_) => {
                stats.reparse_skipped_count = stats.reparse_skipped_count.saturating_add(1);
            }
        }
    }

    CacheTargetSummary {
        id: spec.id.clone(),
        name: spec.name.clone(),
        description: spec.description.clone(),
        impact: spec.impact.clone(),
        tier: spec.tier,
        category: spec.category,
        root_path: root_str,
        exists: any_exists,
        file_count: stats.file_count,
        total_bytes: stats.total_bytes as f64,
        top_entries: Vec::new(),
        reparse_skipped_count: stats.reparse_skipped_count,
        min_age_hours: spec.min_age_hours,
        skipped_recent_count: 0,
    }
}

fn days_since_modified_meta(meta: &fs::Metadata, now: SystemTime) -> u32 {
    let modified = meta.modified().unwrap_or(now);
    let elapsed = now.duration_since(modified).unwrap_or(Duration::ZERO);
    u32::try_from(elapsed.as_secs() / 86_400).unwrap_or(u32::MAX)
}

fn days_since_modified(path: &Path, now: SystemTime) -> u32 {
    match fs::symlink_metadata(path) {
        Ok(meta) => days_since_modified_meta(&meta, now),
        Err(_) => 0,
    }
}

fn project_activity_days(parent_dir: &Path, artifact_dir: &Path, now: SystemTime) -> u32 {
    let mut freshest = days_since_modified(artifact_dir, now);
    for marker in [
        "package.json",
        "Cargo.toml",
        "pnpm-lock.yaml",
        "package-lock.json",
        "yarn.lock",
        "Cargo.lock",
        "src",
    ] {
        let candidate = parent_dir.join(marker);
        if let Ok(meta) = fs::symlink_metadata(&candidate)
            && !metadata_is_reparse_or_symlink(&meta)
        {
            freshest = freshest.min(days_since_modified_meta(&meta, now));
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
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if metadata_is_reparse_or_symlink(&meta) || !meta.is_dir() {
            continue;
        }

        let file_name = entry.file_name();
        let Some(dir_name) = file_name.to_str() else {
            continue;
        };
        let lower = dir_name.to_ascii_lowercase();

        if lower == "node_modules" || lower == "target" {
            let matched_kind = if lower == "node_modules" && dir.join("package.json").exists() {
                Some(ProjectArtifactKind::NodeModules)
            } else if lower == "target" && dir.join("Cargo.toml").exists() {
                Some(ProjectArtifactKind::CargoTarget)
            } else {
                None
            };

            if let Some(kind) = matched_kind {
                let path = entry.path();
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
                        is_stale: true,
                    });
                }
            }
            // Never recurse into `node_modules` or `target`, regardless of sibling manifests.
            continue;
        }

        if SKIP_PROJECT_SUBDIRS.contains(&lower.as_str()) {
            continue;
        }

        let path = entry.path();
        discover_stale_artifacts_in_dir(&path, depth + 1, stale_days, now, out);
    }
}

fn map_bounded_parallel<T, R, F>(items: &[T], work: F) -> Vec<R>
where
    T: Sync,
    R: Send,
    F: Fn(&T) -> R + Sync,
{
    if items.is_empty() {
        return Vec::new();
    }
    if items.len() == 1 {
        return vec![work(&items[0])];
    }

    let worker_count = std::thread::available_parallelism()
        .map(NonZeroUsize::get)
        .unwrap_or(4)
        .clamp(2, 6)
        .min(items.len());
    let next_index = AtomicUsize::new(0);

    let mut indexed: Vec<(usize, R)> = std::thread::scope(|scope| {
        let mut handles = Vec::with_capacity(worker_count);
        for _ in 0..worker_count {
            handles.push(scope.spawn(|| {
                let mut local = Vec::new();
                loop {
                    let idx = next_index.fetch_add(1, Ordering::Relaxed);
                    let Some(item) = items.get(idx) else {
                        break;
                    };
                    local.push((idx, work(item)));
                }
                local
            }));
        }

        let mut merged = Vec::with_capacity(items.len());
        for handle in handles {
            if let Ok(mut local) = handle.join() {
                merged.append(&mut local);
            }
        }
        merged
    });

    indexed.sort_by_key(|(idx, _)| *idx);
    indexed.into_iter().map(|(_, res)| res).collect()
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

    let specs = platform.resolve_known_cache_targets(config.temp_min_age_hours);
    let selected_specs: Vec<&KnownCacheSpec> = specs
        .iter()
        .filter(|spec| {
            filter_set
                .as_ref()
                .is_none_or(|allowed| allowed.contains(&spec.id.to_ascii_lowercase()))
        })
        .collect();

    let mut targets = map_bounded_parallel(&selected_specs, |spec| scan_known_target(spec));
    targets.sort_by(|a, b| {
        b.total_bytes
            .total_cmp(&a.total_bytes)
            .then_with(|| a.name.cmp(&b.name))
    });

    let mut project_artifacts = Vec::new();
    let mut warnings = Vec::new();
    if include_project_artifacts {
        let now = SystemTime::now();
        let stale_days = config.stale_days;
        let root_outcomes = map_bounded_parallel(&config.project_scan_roots, |raw_root| {
            let root = PathBuf::from(raw_root);
            match validate_allowlisted_root(&root) {
                Ok(canon) => {
                    let mut found = Vec::new();
                    discover_stale_artifacts_in_dir(&canon, 0, stale_days, now, &mut found);
                    Ok(found)
                }
                Err(err) => Err(format!(
                    "Skipped project scan root '{raw_root}': {}",
                    err.message
                )),
            }
        });

        for outcome in root_outcomes {
            match outcome {
                Ok(mut found) => project_artifacts.append(&mut found),
                Err(warning) => warnings.push(warning),
            }
        }
        project_artifacts.sort_by(|a, b| {
            b.total_bytes
                .total_cmp(&a.total_bytes)
                .then_with(|| a.path.cmp(&b.path))
        });
    }

    let total_safe_bytes: f64 = targets
        .iter()
        .filter(|t| t.tier == CacheSafetyTier::Safe)
        .map(|t| t.total_bytes)
        .sum();
    let total_review_bytes: f64 = targets
        .iter()
        .filter(|t| t.tier == CacheSafetyTier::Review)
        .map(|t| t.total_bytes)
        .sum();
    let target_bytes = total_safe_bytes + total_review_bytes;
    let artifact_bytes: f64 = project_artifacts.iter().map(|a| a.total_bytes).sum();

    CacheScanReport {
        storage_overview: None,
        targets,
        project_artifacts,
        space_radar: Vec::new(),
        total_reclaimable_bytes: target_bytes + artifact_bytes,
        total_safe_bytes,
        total_review_bytes,
        total_active_artifact_bytes: 0.0,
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

    let known_specs = platform.resolve_known_cache_targets(config.temp_min_age_hours);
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

        for root in &spec.roots {
            if let Err(err) = fs::symlink_metadata(root)
                && err.kind() == std::io::ErrorKind::NotFound
            {
                continue;
            }

            let canon_root = validate_allowlisted_root(root)?;
            let Ok(children) = fs::read_dir(&canon_root) else {
                acc.skipped_locked_count = acc.skipped_locked_count.saturating_add(1);
                continue;
            };

            // Measure all valid candidate sizes first.
            let mut measured: Vec<(PathBuf, u64)> = Vec::new();
            for entry in children.flatten() {
                let child_path = entry.path();
                let Ok(validated) =
                    validate_candidate_under_canonical_root(&canon_root, &child_path)
                else {
                    continue; // Skip symlinks/junctions/vanished entries silently without deleting
                };
                let item_bytes = measure_item_bytes(&validated);
                measured.push((child_path, item_bytes));
            }

            if permanent {
                for (child_path, item_bytes) in measured {
                    let Ok(revalidated) =
                        validate_candidate_under_canonical_root(&canon_root, &child_path)
                    else {
                        continue;
                    };
                    let status = platform.delete_permanently(&revalidated);
                    acc.record(&revalidated, item_bytes, status);
                }
            } else {
                // Re-validate every candidate immediately before dispatching the Recycle Bin batch.
                let mut batch_paths: Vec<PathBuf> = Vec::with_capacity(measured.len());
                let mut batch_bytes: Vec<u64> = Vec::with_capacity(measured.len());
                for (child_path, item_bytes) in measured {
                    if let Ok(revalidated) =
                        validate_candidate_under_canonical_root(&canon_root, &child_path)
                    {
                        batch_paths.push(revalidated);
                        batch_bytes.push(item_bytes);
                    }
                }

                if !batch_paths.is_empty() {
                    let mut statuses = platform
                        .delete_batch_to_recycle_bin(&batch_paths)
                        .into_iter();
                    for (path, item_bytes) in batch_paths.iter().zip(batch_bytes) {
                        let status = statuses.next().unwrap_or_else(|| {
                            DeleteStatus::Failed("Recycle Bin batch returned no status".to_string())
                        });
                        acc.record(path, item_bytes, status);
                    }
                }
            }
        }
    }

    // 2. Clean user-selected stale `node_modules` / `target` directories strictly inside configured roots.
    let valid_project_roots: Vec<PathBuf> = config
        .project_scan_roots
        .iter()
        .filter_map(|raw| validate_allowlisted_root(Path::new(raw)).ok())
        .collect();

    let mut measured_artifacts: Vec<(PathBuf, PathBuf, &'static str, u64)> = Vec::new();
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

        let mut matched: Option<(PathBuf, PathBuf)> = None;
        for root in &valid_project_roots {
            if let Ok(canon) = validate_candidate_under_canonical_root(root, &artifact) {
                matched = Some((root.clone(), canon));
                break;
            }
        }

        let (matched_root, canon_artifact) = matched.ok_or_else(|| {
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
        measured_artifacts.push((matched_root, artifact, marker_name, item_bytes));
    }

    if permanent {
        for (matched_root, artifact, marker_name, item_bytes) in measured_artifacts {
            let revalidated = match validate_candidate_under_canonical_root(
                &matched_root,
                &artifact,
            ) {
                Ok(path)
                    if path.is_dir()
                        && path
                            .parent()
                            .is_some_and(|parent| parent.join(marker_name).exists()) =>
                {
                    path
                }
                _ => {
                    acc.record(
                            &artifact,
                            0,
                            DeleteStatus::Failed(
                                "Skipped artifact: failed safety re-validation immediately before deletion."
                                    .to_string(),
                            ),
                        );
                    continue;
                }
            };
            let status = platform.delete_permanently(&revalidated);
            acc.record(&revalidated, item_bytes, status);
        }
    } else if !measured_artifacts.is_empty() {
        let mut batch_paths: Vec<PathBuf> = Vec::with_capacity(measured_artifacts.len());
        let mut batch_bytes: Vec<u64> = Vec::with_capacity(measured_artifacts.len());
        for (matched_root, artifact, marker_name, item_bytes) in measured_artifacts {
            match validate_candidate_under_canonical_root(&matched_root, &artifact) {
                Ok(path)
                    if path.is_dir()
                        && path
                            .parent()
                            .is_some_and(|parent| parent.join(marker_name).exists()) =>
                {
                    batch_paths.push(path);
                    batch_bytes.push(item_bytes);
                }
                _ => {
                    acc.record(
                        &artifact,
                        0,
                        DeleteStatus::Failed(
                            "Skipped artifact: failed safety re-validation immediately before deletion."
                                .to_string(),
                        ),
                    );
                }
            }
        }

        if !batch_paths.is_empty() {
            let mut statuses = platform
                .delete_batch_to_recycle_bin(&batch_paths)
                .into_iter();
            for (path, item_bytes) in batch_paths.iter().zip(batch_bytes) {
                let status = statuses.next().unwrap_or_else(|| {
                    DeleteStatus::Failed("Recycle Bin batch returned no status".to_string())
                });
                acc.record(path, item_bytes, status);
            }
        }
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

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use tempfile::TempDir;

    use crate::core::platform::hygiene::{RawRegistryStartupEntry, StartupFolders};
    use crate::modules::hygiene::types::CacheCategory;

    use super::*;

    struct MockCachePlatform {
        caches: Vec<KnownCacheSpec>,
        locked_name: Option<String>,
        batch_calls: Mutex<Vec<Vec<PathBuf>>>,
        single_calls: Mutex<Vec<PathBuf>>,
    }

    impl HygienePlatform for MockCachePlatform {
        fn resolve_known_cache_targets(&self, _temp_min_age_hours: u32) -> Vec<KnownCacheSpec> {
            self.caches.clone()
        }

        fn delete_to_recycle_bin(&self, path: &Path) -> DeleteStatus {
            self.single_calls.lock().unwrap().push(path.to_path_buf());
            if self
                .locked_name
                .as_deref()
                .is_some_and(|locked| path.file_name().and_then(|n| n.to_str()) == Some(locked))
            {
                return DeleteStatus::Locked("Simulated lock".to_string());
            }
            let res = if path.is_dir() {
                fs::remove_dir_all(path)
            } else {
                fs::remove_file(path)
            };
            match res {
                Ok(()) => DeleteStatus::Deleted,
                Err(err) => DeleteStatus::Failed(err.to_string()),
            }
        }

        fn delete_batch_to_recycle_bin(&self, paths: &[PathBuf]) -> Vec<DeleteStatus> {
            self.batch_calls.lock().unwrap().push(paths.to_vec());
            paths
                .iter()
                .map(|path| {
                    if self.locked_name.as_deref().is_some_and(|locked| {
                        path.file_name().and_then(|n| n.to_str()) == Some(locked)
                    }) {
                        return DeleteStatus::Locked("Simulated lock".to_string());
                    }
                    let res = if path.is_dir() {
                        fs::remove_dir_all(path)
                    } else {
                        fs::remove_file(path)
                    };
                    match res {
                        Ok(()) => DeleteStatus::Deleted,
                        Err(err) => DeleteStatus::Failed(err.to_string()),
                    }
                })
                .collect()
        }

        fn delete_permanently(&self, _path: &Path) -> DeleteStatus {
            DeleteStatus::Failed("unexpected permanent delete".to_string())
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
            Ok(())
        }

        fn delete_hkcu_run_value(&self, _name: &str) -> Result<(), AppError> {
            Ok(())
        }

        fn startup_folders(&self) -> StartupFolders {
            StartupFolders {
                user_folder: None,
                common_folder: None,
            }
        }
    }

    #[test]
    fn discover_stale_artifacts_never_recurses_into_unmarked_node_modules_or_target() {
        let dir = TempDir::new().unwrap();
        let root = dir.path().join("workspace");

        // Unmarked node_modules (no root package.json) containing a nested package with its own node_modules
        let nested_nm = root
            .join("node_modules")
            .join("nested_pkg")
            .join("node_modules");
        fs::create_dir_all(&nested_nm).unwrap();
        fs::write(
            root.join("node_modules")
                .join("nested_pkg")
                .join("package.json"),
            b"{}",
        )
        .unwrap();
        fs::write(nested_nm.join("dep.js"), b"module.exports = {};").unwrap();

        // Unmarked target (no root Cargo.toml) containing a nested crate with its own target
        let nested_target = root.join("target").join("nested_crate").join("target");
        fs::create_dir_all(&nested_target).unwrap();
        fs::write(
            root.join("target").join("nested_crate").join("Cargo.toml"),
            b"[package]\nname = \"x\"\nversion = \"0.1.0\"\n",
        )
        .unwrap();
        fs::write(nested_target.join("artifact.bin"), b"bin").unwrap();

        // Ignored build/VCS directories must never be recursed into either
        for skipped in [
            ".git",
            ".hg",
            ".svn",
            ".venv",
            "dist",
            "build",
            ".next",
            "vendor",
            "__pycache__",
            ".gradle",
            ".vs",
        ] {
            let nested = root.join(skipped).join("inner_app").join("node_modules");
            fs::create_dir_all(&nested).unwrap();
            fs::write(
                root.join(skipped).join("inner_app").join("package.json"),
                b"{}",
            )
            .unwrap();
            fs::write(nested.join("x.js"), b"1").unwrap();
        }

        let canon_root = validate_allowlisted_root(&root).unwrap();
        let mut found = Vec::new();
        discover_stale_artifacts_in_dir(&canon_root, 0, 0, SystemTime::now(), &mut found);

        assert!(
            found.is_empty(),
            "expected 0 artifacts inside unmarked node_modules/target or skipped dirs, found: {found:?}"
        );
    }

    #[test]
    fn project_activity_days_considers_lockfiles_and_top_level_src() {
        let dir = TempDir::new().unwrap();
        let project = dir.path().join("web-app");
        let artifact = project.join("node_modules");
        let src_dir = project.join("src");
        fs::create_dir_all(&artifact).unwrap();
        fs::create_dir_all(&src_dir).unwrap();
        fs::write(project.join("package.json"), b"{}").unwrap();
        let pkg_lock = project.join("package-lock.json");
        let yarn_lock = project.join("yarn.lock");
        fs::write(&pkg_lock, b"{}").unwrap();
        fs::write(&yarn_lock, b"").unwrap();

        let base = SystemTime::now();
        let future_now = base + Duration::from_secs(45 * 86_400);
        assert!(project_activity_days(&project, &artifact, future_now) >= 44);

        // Fresher package-lock.json lowers activity age
        fs::OpenOptions::new()
            .write(true)
            .open(&pkg_lock)
            .unwrap()
            .set_modified(future_now - Duration::from_secs(4 * 86_400))
            .unwrap();
        assert_eq!(project_activity_days(&project, &artifact, future_now), 4);

        // Even fresher yarn.lock lowers activity age further
        fs::OpenOptions::new()
            .write(true)
            .open(&yarn_lock)
            .unwrap()
            .set_modified(future_now - Duration::from_secs(2 * 86_400))
            .unwrap();
        assert_eq!(project_activity_days(&project, &artifact, future_now), 2);
    }

    #[test]
    fn scan_caches_parallel_scans_multiple_targets_and_roots_deterministically() {
        let dir = TempDir::new().unwrap();
        let c1 = dir.path().join("cache-a");
        let c2 = dir.path().join("cache-b");
        let c3 = dir.path().join("cache-c");
        fs::create_dir_all(&c1).unwrap();
        fs::create_dir_all(&c2).unwrap();
        fs::create_dir_all(&c3).unwrap();
        fs::write(c1.join("a.bin"), vec![0_u8; 100]).unwrap();
        fs::write(c2.join("b.bin"), vec![0_u8; 500]).unwrap();
        fs::write(c3.join("c.bin"), vec![0_u8; 250]).unwrap();

        let p_root_1 = dir.path().join("projects-1");
        let p_root_2 = dir.path().join("projects-2");
        let app1_nm = p_root_1.join("app1").join("node_modules");
        let app2_target = p_root_2.join("crate2").join("target");
        fs::create_dir_all(&app1_nm).unwrap();
        fs::create_dir_all(&app2_target).unwrap();
        fs::write(p_root_1.join("app1").join("package.json"), b"{}").unwrap();
        fs::write(app1_nm.join("index.js"), vec![1_u8; 64]).unwrap();
        fs::write(
            p_root_2.join("crate2").join("Cargo.toml"),
            b"[package]\nname = \"c\"\nversion = \"0.1.0\"\n",
        )
        .unwrap();
        fs::write(app2_target.join("out.rlib"), vec![2_u8; 128]).unwrap();

        let missing_root = dir.path().join("does-not-exist");

        let platform = MockCachePlatform {
            caches: vec![
                KnownCacheSpec {
                    id: "c1".to_string(),
                    name: "Cache A".to_string(),
                    description: "A".to_string(),
                    impact: "Safe to clear.".to_string(),
                    tier: CacheSafetyTier::Safe,
                    category: CacheCategory::System,
                    display_path: c1.clone(),
                    roots: vec![c1],
                    min_age_hours: None,
                },
                KnownCacheSpec {
                    id: "c2".to_string(),
                    name: "Cache B".to_string(),
                    description: "B".to_string(),
                    impact: "Safe to clear.".to_string(),
                    tier: CacheSafetyTier::Safe,
                    category: CacheCategory::Developer,
                    display_path: c2.clone(),
                    roots: vec![c2],
                    min_age_hours: None,
                },
                KnownCacheSpec {
                    id: "c3".to_string(),
                    name: "Cache C".to_string(),
                    description: "C".to_string(),
                    impact: "Review before clearing.".to_string(),
                    tier: CacheSafetyTier::Review,
                    category: CacheCategory::Developer,
                    display_path: c3.clone(),
                    roots: vec![c3],
                    min_age_hours: None,
                },
            ],
            locked_name: None,
            batch_calls: Mutex::new(Vec::new()),
            single_calls: Mutex::new(Vec::new()),
        };

        let cfg = HygieneConfig {
            project_scan_roots: vec![
                p_root_1.to_string_lossy().into_owned(),
                missing_root.to_string_lossy().into_owned(),
                p_root_2.to_string_lossy().into_owned(),
            ],
            stale_days: 0,
            ..HygieneConfig::default()
        };

        let report = scan_caches(&platform, &cfg, None, true);
        assert_eq!(report.targets.len(), 3);
        assert_eq!(report.targets[0].id, "c2");
        assert_eq!(report.targets[1].id, "c3");
        assert_eq!(report.targets[2].id, "c1");
        assert_eq!(report.project_artifacts.len(), 2);
        assert_eq!(report.project_artifacts[0].project_name, "crate2");
        assert_eq!(report.project_artifacts[1].project_name, "app1");
        assert_eq!(report.warnings.len(), 1);
        assert!(report.warnings[0].contains("does-not-exist"));
        assert_eq!(
            report.total_reclaimable_bytes,
            100.0 + 500.0 + 250.0 + 64.0 + 128.0
        );
    }

    #[test]
    fn clean_caches_uses_batch_recycle_bin_and_tolerates_locked_siblings() {
        let dir = TempDir::new().unwrap();
        let cache_dir = dir.path().join("batch-cache");
        let outside_dir = dir.path().join("outside-keep");
        fs::create_dir_all(&cache_dir).unwrap();
        fs::create_dir_all(&outside_dir).unwrap();
        fs::write(outside_dir.join("keep.txt"), b"keep-me").unwrap();
        fs::write(cache_dir.join("a.tmp"), vec![1_u8; 100]).unwrap();
        fs::write(cache_dir.join("b.tmp"), vec![2_u8; 200]).unwrap();
        fs::write(cache_dir.join("busy.lock"), vec![3_u8; 50]).unwrap();

        #[cfg(windows)]
        let junction_sibling = {
            let link = cache_dir.join("linked-outside");
            let status = std::process::Command::new("cmd")
                .args([
                    "/C",
                    "mklink",
                    "/J",
                    &link.to_string_lossy(),
                    &outside_dir.to_string_lossy(),
                ])
                .status()
                .unwrap();
            assert!(status.success());
            link
        };

        let platform = MockCachePlatform {
            caches: vec![KnownCacheSpec {
                id: "test_cache".to_string(),
                name: "Test Cache".to_string(),
                description: "Batch test".to_string(),
                impact: "Safe to clear.".to_string(),
                tier: CacheSafetyTier::Safe,
                category: CacheCategory::System,
                display_path: cache_dir.clone(),
                roots: vec![cache_dir.clone()],
                min_age_hours: None,
            }],
            locked_name: Some("busy.lock".to_string()),
            batch_calls: Mutex::new(Vec::new()),
            single_calls: Mutex::new(Vec::new()),
        };

        let result = clean_caches(
            &platform,
            &HygieneConfig::default(),
            &["test_cache".to_string()],
            &[],
            false,
        )
        .unwrap();

        assert_eq!(result.deleted_count, 2);
        assert_eq!(result.skipped_locked_count, 1);
        assert_eq!(result.failed_count, 0);
        assert_eq!(result.reclaimed_bytes, 300.0);
        assert!(!cache_dir.join("a.tmp").exists());
        assert!(!cache_dir.join("b.tmp").exists());
        assert!(cache_dir.join("busy.lock").exists());
        assert_eq!(fs::read(outside_dir.join("keep.txt")).unwrap(), b"keep-me");

        let batches = platform.batch_calls.lock().unwrap();
        assert_eq!(
            batches.len(),
            1,
            "expected exactly one delete_batch_to_recycle_bin call for target batch"
        );
        assert_eq!(
            batches[0].len(),
            3,
            "reparse sibling must be excluded from delete batch"
        );
        assert!(
            platform.single_calls.lock().unwrap().is_empty(),
            "clean_caches must not call single-item delete_to_recycle_bin"
        );

        #[cfg(windows)]
        {
            assert!(fs::symlink_metadata(&junction_sibling).is_ok());
            let _ = fs::remove_dir(&junction_sibling);
        }
    }
}
