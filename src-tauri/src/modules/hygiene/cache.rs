//! Dry-run cache scanner, stale project artifact finder, and Recycle-Bin-first cleaner.

use std::collections::HashSet;
use std::fs;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, SystemTime};

use jiff::Timestamp;

use crate::core::config::HygieneConfig;
use crate::core::error::{AppError, ErrorCode};
use crate::core::platform::hygiene::{DeleteStatus, HygienePlatform, KnownCacheSpec};
use crate::core::platform::strip_verbatim_prefix;
use crate::modules::hygiene::artifacts::{
    discover_project_artifacts, has_shared_storage, revalidate_artifact_for_clean,
    validate_artifact_for_clean,
};
use crate::modules::hygiene::path_guard::{
    metadata_is_cloud_or_reparse, normalize_comparable, validate_allowlisted_root,
    validate_candidate_under_canonical_root,
};
use crate::modules::hygiene::types::{
    CacheEntryPreview, CacheSafetyTier, CacheScanOptions, CacheScanReport, CacheTargetSummary,
    CleanCachesResult, CleanItemFailure, DriveStorageOverview, ProjectArtifactKind, SpaceRadarItem,
};

const MAX_CACHE_WALK_DEPTH: usize = 32;
const MAX_RECENT_CHECK_DEPTH: usize = 2;
const TOP_ENTRIES_LIMIT: usize = 5;
const MAX_FAILURES_REPORTED: usize = 40;

#[derive(Default)]
struct WalkStats {
    file_count: u32,
    total_bytes: u64,
    reparse_skipped_count: u32,
}

fn normalized_for_metadata(path: &Path) -> PathBuf {
    if path.as_os_str().is_empty() {
        return PathBuf::new();
    }
    path.components().collect()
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
        if metadata_is_cloud_or_reparse(&meta) {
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
    if metadata_is_cloud_or_reparse(&meta) {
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

fn days_since_modified_meta(meta: &fs::Metadata, now: SystemTime) -> u32 {
    let modified = meta.modified().unwrap_or(now);
    let elapsed = now.duration_since(modified).unwrap_or(Duration::ZERO);
    u32::try_from(elapsed.as_secs() / 86_400).unwrap_or(u32::MAX)
}

fn is_mtime_recent_or_unreadable(meta: &fs::Metadata, min_age: Duration, now: SystemTime) -> bool {
    let Ok(modified) = meta.modified() else {
        return true;
    };
    let Ok(elapsed) = now.duration_since(modified) else {
        // Future timestamp or clock skew -> fail closed as recent.
        return true;
    };
    elapsed < min_age
}

fn is_dir_tree_recent(dir: &Path, min_age: Duration, now: SystemTime, depth: usize) -> bool {
    let Ok(entries) = fs::read_dir(dir) else {
        // Unreadable or PermissionDenied directory -> fail closed as recent.
        return true;
    };

    for entry_res in entries {
        let Ok(entry) = entry_res else {
            return true;
        };
        let child_path = entry.path();
        let Ok(child_meta) = fs::symlink_metadata(&child_path) else {
            return true;
        };
        if metadata_is_cloud_or_reparse(&child_meta) {
            continue;
        }
        if is_mtime_recent_or_unreadable(&child_meta, min_age, now) {
            return true;
        }
        if child_meta.is_dir()
            && depth < MAX_RECENT_CHECK_DEPTH
            && is_dir_tree_recent(&child_path, min_age, now, depth + 1)
        {
            return true;
        }
    }

    false
}

fn is_entry_recent(path: &Path, meta: &fs::Metadata, min_age_hours: u32, now: SystemTime) -> bool {
    if min_age_hours == 0 {
        return false;
    }
    let min_age = Duration::from_secs(u64::from(min_age_hours).saturating_mul(3600));
    if is_mtime_recent_or_unreadable(meta, min_age, now) {
        return true;
    }
    if meta.is_dir() {
        return is_dir_tree_recent(path, min_age, now, 1);
    }
    false
}

fn format_preview_entry_name(
    spec: &KnownCacheSpec,
    raw_root: &Path,
    canon_root: &Path,
    child_path: &Path,
    child_name: &str,
) -> String {
    if spec.roots.len() <= 1 {
        return child_name.to_string();
    }

    let raw_child = raw_root.join(child_name);
    if let Ok(rel) = raw_child.strip_prefix(&spec.display_path)
        && !rel.as_os_str().is_empty()
    {
        return rel.to_string_lossy().into_owned();
    }

    let clean_child = PathBuf::from(strip_verbatim_prefix(child_path));
    let clean_display = PathBuf::from(strip_verbatim_prefix(&spec.display_path));
    if let Ok(rel) = clean_child.strip_prefix(&clean_display)
        && !rel.as_os_str().is_empty()
    {
        return rel.to_string_lossy().into_owned();
    }

    if let Ok(canon_display) = fs::canonicalize(&spec.display_path)
        && let Ok(rel) = child_path.strip_prefix(&canon_display)
        && !rel.as_os_str().is_empty()
    {
        return rel.to_string_lossy().into_owned();
    }

    if let Some(root_leaf) = raw_root
        .file_name()
        .or_else(|| canon_root.file_name())
        .filter(|n| !n.is_empty())
    {
        return Path::new(root_leaf)
            .join(child_name)
            .to_string_lossy()
            .into_owned();
    }

    child_name.to_string()
}

fn scan_known_target(spec: &KnownCacheSpec, now: SystemTime) -> CacheTargetSummary {
    let root_str = strip_verbatim_prefix(&spec.display_path);
    let mut file_count: u32 = 0;
    let mut total_bytes: u64 = 0;
    let mut reparse_skipped_count: u32 = 0;
    let mut skipped_recent_count: u32 = 0;
    let mut any_exists = false;
    let mut top_entries: Vec<CacheEntryPreview> = Vec::new();
    let mut seen_roots: HashSet<String> = HashSet::new();

    for root in &spec.roots {
        let meta_root = normalized_for_metadata(root);
        match fs::symlink_metadata(&meta_root) {
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
            Ok(meta) if metadata_is_cloud_or_reparse(&meta) => {
                reparse_skipped_count = reparse_skipped_count.saturating_add(1);
                continue;
            }
            Err(_) => {
                reparse_skipped_count = reparse_skipped_count.saturating_add(1);
                continue;
            }
            Ok(_) => {}
        }

        let canon_root = match validate_allowlisted_root(root) {
            Ok(canon) => canon,
            Err(_) => {
                reparse_skipped_count = reparse_skipped_count.saturating_add(1);
                continue;
            }
        };

        any_exists = true;
        if !seen_roots.insert(normalize_comparable(&canon_root)) {
            continue;
        }

        let Ok(entries) = fs::read_dir(&canon_root) else {
            continue;
        };

        for entry in entries.flatten() {
            let child_path = entry.path();
            let meta = match fs::symlink_metadata(&child_path) {
                Ok(m) => m,
                Err(err) => {
                    if err.kind() != std::io::ErrorKind::NotFound
                        && spec.min_age_hours.is_some_and(|h| h > 0)
                    {
                        skipped_recent_count = skipped_recent_count.saturating_add(1);
                    }
                    continue;
                }
            };

            if metadata_is_cloud_or_reparse(&meta) {
                reparse_skipped_count = reparse_skipped_count.saturating_add(1);
                continue;
            }

            if let Some(min_age_hours) = spec.min_age_hours.filter(|&h| h > 0)
                && is_entry_recent(&child_path, &meta, min_age_hours, now)
            {
                skipped_recent_count = skipped_recent_count.saturating_add(1);
                continue;
            }

            let (child_bytes, child_files, is_dir) = if meta.is_file() {
                (meta.len(), 1_u32, false)
            } else if meta.is_dir() {
                let mut stats = WalkStats::default();
                walk_dir_safe(&child_path, 0, &mut stats);
                reparse_skipped_count =
                    reparse_skipped_count.saturating_add(stats.reparse_skipped_count);
                (stats.total_bytes, stats.file_count, true)
            } else {
                continue;
            };

            total_bytes = total_bytes.saturating_add(child_bytes);
            file_count = file_count.saturating_add(child_files);

            if child_bytes > 0 {
                let child_name = entry.file_name().to_string_lossy().into_owned();
                let display_name =
                    format_preview_entry_name(spec, root, &canon_root, &child_path, &child_name);
                top_entries.push(CacheEntryPreview {
                    name: display_name,
                    path: strip_verbatim_prefix(&child_path),
                    bytes: child_bytes as f64,
                    is_dir,
                    days_since_modified: days_since_modified_meta(&meta, now),
                });
            }
        }
    }

    top_entries.sort_by(|a, b| {
        b.bytes
            .total_cmp(&a.bytes)
            .then_with(|| a.path.cmp(&b.path))
    });
    top_entries.truncate(TOP_ENTRIES_LIMIT);

    CacheTargetSummary {
        id: spec.id.clone(),
        name: spec.name.clone(),
        description: spec.description.clone(),
        impact: spec.impact.clone(),
        tier: spec.tier,
        category: spec.category,
        root_path: root_str,
        exists: any_exists,
        file_count,
        total_bytes: total_bytes as f64,
        top_entries,
        reparse_skipped_count,
        min_age_hours: spec.min_age_hours,
        skipped_recent_count,
    }
}

pub(crate) fn map_bounded_parallel<T, R, F>(items: &[T], work: F) -> Vec<R>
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

fn global_pnpm_stores_from_platform(platform: &dyn HygienePlatform) -> Vec<PathBuf> {
    let radar_roots = platform.resolve_radar_env_roots();
    [
        radar_roots.pnpm_store,
        radar_roots.local_pnpm_store_fallback,
    ]
    .into_iter()
    .flatten()
    .collect()
}

pub fn scan_caches(
    platform: &dyn HygienePlatform,
    config: &HygieneConfig,
    all_specs: &[KnownCacheSpec],
    options: &CacheScanOptions,
    space_radar: Vec<SpaceRadarItem>,
    radar_warnings: Vec<String>,
    storage_overview: Option<DriveStorageOverview>,
) -> CacheScanReport {
    let mut warnings = Vec::new();
    let filter_set: Option<HashSet<String>> = options.target_ids.as_ref().map(|ids| {
        let mut set = HashSet::new();
        for raw_id in ids {
            let trimmed = raw_id.trim();
            if trimmed.is_empty() {
                continue;
            }
            let lower = trimmed.to_ascii_lowercase();
            if set.insert(lower)
                && !all_specs
                    .iter()
                    .any(|spec| spec.id.eq_ignore_ascii_case(trimmed))
            {
                warnings.push(format!("Ignored unknown cache target '{trimmed}'."));
            }
        }
        set
    });

    let selected_specs: Vec<&KnownCacheSpec> = all_specs
        .iter()
        .filter(|spec| {
            filter_set
                .as_ref()
                .is_none_or(|allowed| allowed.contains(&spec.id.to_ascii_lowercase()))
        })
        .collect();

    let now = SystemTime::now();
    let mut targets = map_bounded_parallel(&selected_specs, |spec| scan_known_target(spec, now));
    targets.sort_by(|a, b| {
        b.total_bytes
            .total_cmp(&a.total_bytes)
            .then_with(|| a.name.cmp(&b.name))
    });

    let mut project_artifacts = Vec::new();
    if options.include_project_artifacts {
        let global_pnpm_stores = global_pnpm_stores_from_platform(platform);
        let (found_artifacts, artifact_warnings) = discover_project_artifacts(
            &config.project_scan_roots,
            config.stale_days,
            &global_pnpm_stores,
            now,
        );
        project_artifacts = found_artifacts;
        warnings.extend(artifact_warnings);
    }

    warnings.extend(radar_warnings);

    let total_safe_bytes: f64 = targets
        .iter()
        .filter(|t| t.tier == CacheSafetyTier::Safe)
        .map(|t| t.total_bytes)
        .sum();
    let review_target_bytes: f64 = targets
        .iter()
        .filter(|t| t.tier == CacheSafetyTier::Review)
        .map(|t| t.total_bytes)
        .sum();
    let stale_artifact_bytes: f64 = project_artifacts
        .iter()
        .filter(|a| a.is_stale && !a.shared_storage)
        .map(|a| a.total_bytes)
        .sum();
    let total_review_bytes = review_target_bytes + stale_artifact_bytes;
    let total_active_artifact_bytes: f64 = project_artifacts
        .iter()
        .filter(|a| !a.is_stale && !a.shared_storage)
        .map(|a| a.total_bytes)
        .sum();
    let total_reclaimable_bytes = total_safe_bytes + total_review_bytes;

    CacheScanReport {
        storage_overview,
        targets,
        project_artifacts,
        space_radar,
        total_reclaimable_bytes,
        total_safe_bytes,
        total_review_bytes,
        total_active_artifact_bytes,
        scanned_at: Timestamp::now().to_string(),
        warnings,
    }
}

fn check_clean_candidate(
    canon_root: &Path,
    child_path: &Path,
    min_age_hours: Option<u32>,
    now: SystemTime,
) -> Option<PathBuf> {
    let meta = fs::symlink_metadata(child_path).ok()?;
    if metadata_is_cloud_or_reparse(&meta) {
        return None;
    }
    if let Some(hours) = min_age_hours.filter(|&h| h > 0)
        && is_entry_recent(child_path, &meta, hours, now)
    {
        return None;
    }
    validate_candidate_under_canonical_root(canon_root, child_path).ok()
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

    // 1. Pre-validate and deduplicate ALL requested target_ids BEFORE deleting anything.
    let mut seen_target_ids: HashSet<String> = HashSet::new();
    let mut resolved_specs: Vec<&KnownCacheSpec> = Vec::new();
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
        if seen_target_ids.insert(spec.id.to_ascii_lowercase()) {
            resolved_specs.push(spec);
        }
    }

    // 2. Pre-validate and deduplicate ALL requested artifact_paths BEFORE deleting anything.
    let valid_project_roots: Vec<PathBuf> = config
        .project_scan_roots
        .iter()
        .filter_map(|raw| {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                None
            } else {
                validate_allowlisted_root(Path::new(trimmed)).ok()
            }
        })
        .collect();
    let global_pnpm_stores = global_pnpm_stores_from_platform(platform);

    let mut seen_artifacts: HashSet<String> = HashSet::new();
    let mut validated_artifacts: Vec<(PathBuf, PathBuf, ProjectArtifactKind)> = Vec::new();
    for raw_artifact in artifact_paths {
        let (matched_root, canon_artifact, kind) =
            validate_artifact_for_clean(raw_artifact, &valid_project_roots, &global_pnpm_stores)?;
        if seen_artifacts.insert(normalize_comparable(&canon_artifact)) {
            validated_artifacts.push((matched_root, canon_artifact, kind));
        }
    }

    let mut acc = CleanAccumulator::default();
    let now = SystemTime::now();

    // 3. Clean allowlisted multi-root known cache targets safely.
    for spec in resolved_specs {
        let mut seen_roots: HashSet<String> = HashSet::new();
        for root in &spec.roots {
            let meta_root = normalized_for_metadata(root);
            match fs::symlink_metadata(&meta_root) {
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
                Ok(meta) if metadata_is_cloud_or_reparse(&meta) => {
                    acc.record(
                        root,
                        0,
                        DeleteStatus::Failed(
                            "Skipped cache root: symlinks, junctions, and cloud placeholders are not allowed."
                                .to_string(),
                        ),
                    );
                    continue;
                }
                Err(err) => {
                    tracing::warn!(
                        root = %root.display(),
                        error = %err,
                        "Failed to inspect cache root before cleanup"
                    );
                    acc.record(
                        root,
                        0,
                        DeleteStatus::Failed(format_cache_root_inspect_error(&err)),
                    );
                    continue;
                }
                Ok(_) => {}
            }

            let canon_root = match validate_allowlisted_root(root) {
                Ok(canon) => canon,
                Err(err) => {
                    acc.record(root, 0, DeleteStatus::Failed(err.message));
                    continue;
                }
            };

            if !seen_roots.insert(normalize_comparable(&canon_root)) {
                continue;
            }

            let Ok(children) = fs::read_dir(&canon_root) else {
                acc.skipped_locked_count = acc.skipped_locked_count.saturating_add(1);
                continue;
            };

            // Measure all valid, non-cloud/reparse, non-recent candidates first.
            let mut measured: Vec<(PathBuf, u64)> = Vec::new();
            for entry in children.flatten() {
                let child_path = entry.path();
                let Some(validated) =
                    check_clean_candidate(&canon_root, &child_path, spec.min_age_hours, now)
                else {
                    continue;
                };
                let item_bytes = measure_item_bytes(&validated);
                measured.push((child_path, item_bytes));
            }

            if permanent {
                for (child_path, item_bytes) in measured {
                    let Some(revalidated) =
                        check_clean_candidate(&canon_root, &child_path, spec.min_age_hours, now)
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
                    if let Some(revalidated) =
                        check_clean_candidate(&canon_root, &child_path, spec.min_age_hours, now)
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

    // 4. Clean validated project artifacts safely with immediate pre-delete re-validation.
    let measured_artifacts: Vec<(PathBuf, PathBuf, ProjectArtifactKind, u64)> = validated_artifacts
        .into_iter()
        .map(|(matched_root, canon_artifact, kind)| {
            let item_bytes = if has_shared_storage(kind, &canon_artifact) {
                0
            } else {
                measure_item_bytes(&canon_artifact)
            };
            (matched_root, canon_artifact, kind, item_bytes)
        })
        .collect();

    if permanent {
        for (matched_root, canon_artifact, kind, item_bytes) in measured_artifacts {
            let revalidated = match revalidate_artifact_for_clean(
                &matched_root,
                &canon_artifact,
                kind,
                &global_pnpm_stores,
            ) {
                Ok(path) => path,
                Err(_) => {
                    acc.record(
                        &canon_artifact,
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
        for (matched_root, canon_artifact, kind, item_bytes) in measured_artifacts {
            match revalidate_artifact_for_clean(
                &matched_root,
                &canon_artifact,
                kind,
                &global_pnpm_stores,
            ) {
                Ok(path) => {
                    batch_paths.push(path);
                    batch_bytes.push(item_bytes);
                }
                Err(_) => {
                    acc.record(
                        &canon_artifact,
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

fn format_cache_root_inspect_error(err: &std::io::Error) -> String {
    if err.kind() == std::io::ErrorKind::PermissionDenied || err.raw_os_error() == Some(5) {
        "Permission denied while inspecting cache folder.".to_string()
    } else {
        "Unable to inspect cache folder.".to_string()
    }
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
                        path: strip_verbatim_prefix(path),
                        reason,
                        locked: true,
                    });
                }
            }
            DeleteStatus::Failed(reason) => {
                self.failed_count = self.failed_count.saturating_add(1);
                if self.failures.len() < MAX_FAILURES_REPORTED {
                    self.failures.push(CleanItemFailure {
                        path: strip_verbatim_prefix(path),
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

    #[test]
    fn cache_root_inspect_error_hides_raw_os_codes() {
        for raw_code in [5, 32, 123] {
            let msg = format_cache_root_inspect_error(&std::io::Error::from_raw_os_error(raw_code));
            assert!(!msg.is_empty());
            assert!(
                !msg.contains("os error") && !msg.contains(&raw_code.to_string()),
                "raw OS error leaked into cache root message: {msg}"
            );
        }
        assert!(
            format_cache_root_inspect_error(&std::io::Error::from_raw_os_error(5))
                .to_ascii_lowercase()
                .contains("permission denied")
        );
    }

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

        let (found, warnings) = discover_project_artifacts(
            &[root.to_string_lossy().into_owned()],
            0,
            &[],
            SystemTime::now(),
        );
        assert!(warnings.is_empty(), "unexpected warnings: {warnings:?}");

        assert!(
            found.is_empty(),
            "expected 0 artifacts inside unmarked node_modules/target or skipped dirs, found: {found:?}"
        );
    }

    #[test]
    fn project_activity_days_considers_lockfiles_and_top_level_src() {
        let dir = TempDir::new().unwrap();
        let workspace = dir.path().join("workspace");
        let project = workspace.join("web-app");
        let artifact = project.join("node_modules");
        let src_dir = project.join("src");
        fs::create_dir_all(&artifact).unwrap();
        fs::create_dir_all(&src_dir).unwrap();
        fs::write(project.join("package.json"), b"{}").unwrap();
        fs::write(artifact.join("pkg.js"), vec![1_u8; 64]).unwrap();
        let pkg_lock = project.join("package-lock.json");
        let yarn_lock = project.join("yarn.lock");
        fs::write(&pkg_lock, b"{}").unwrap();
        fs::write(&yarn_lock, b"").unwrap();

        let base = SystemTime::now();
        let future_now = base + Duration::from_secs(45 * 86_400);
        let scan_roots = vec![workspace.to_string_lossy().into_owned()];
        let (found, _) = discover_project_artifacts(&scan_roots, 14, &[], future_now);
        assert_eq!(found.len(), 1);
        assert!(found[0].days_since_modified >= 44);

        // Fresher package-lock.json lowers activity age
        set_file_mtime(&pkg_lock, future_now - Duration::from_secs(4 * 86_400));
        let (found, _) = discover_project_artifacts(&scan_roots, 14, &[], future_now);
        assert_eq!(found[0].days_since_modified, 4);

        // Even fresher yarn.lock lowers activity age further
        set_file_mtime(&yarn_lock, future_now - Duration::from_secs(2 * 86_400));
        let (found, _) = discover_project_artifacts(&scan_roots, 14, &[], future_now);
        assert_eq!(found[0].days_since_modified, 2);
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

        let all_specs = platform.resolve_known_cache_targets(cfg.temp_min_age_hours);
        let options = CacheScanOptions {
            target_ids: None,
            include_project_artifacts: true,
            include_space_radar: false,
        };
        let report = scan_caches(
            &platform,
            &cfg,
            &all_specs,
            &options,
            Vec::new(),
            Vec::new(),
            None,
        );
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

    fn set_file_mtime(path: &Path, mtime: SystemTime) {
        fs::OpenOptions::new()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(mtime)
            .unwrap();
    }

    fn set_dir_mtime(path: &Path, mtime: SystemTime) {
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
            fs::OpenOptions::new()
                .write(true)
                .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
                .open(path)
                .unwrap()
                .set_modified(mtime)
                .unwrap();
        }
        #[cfg(not(windows))]
        {
            let _ = (path, mtime);
        }
    }

    #[test]
    fn temp_age_guard_skips_recent_and_future_files_consistently_across_scan_and_clean() {
        use crate::modules::hygiene::types::CacheScanOptions;

        let dir = TempDir::new().unwrap();
        let temp_root = dir.path().join("sandbox-temp");
        fs::create_dir_all(&temp_root).unwrap();

        let now = SystemTime::now();
        let old_time = now - Duration::from_secs(48 * 3600);
        let recent_time = now - Duration::from_secs(3600);
        let future_time = now + Duration::from_secs(2 * 3600);

        let old_file = temp_root.join("old.tmp");
        let fresh_file = temp_root.join("fresh.tmp");
        let future_file = temp_root.join("future.tmp");
        let fresh_dir = temp_root.join("fresh_dir");
        let fresh_sub = fresh_dir.join("sub");
        let fresh_inner = fresh_sub.join("inner.tmp");

        fs::create_dir_all(&fresh_sub).unwrap();
        fs::write(&old_file, vec![1_u8; 120]).unwrap();
        fs::write(&fresh_file, vec![2_u8; 200]).unwrap();
        fs::write(&future_file, vec![3_u8; 300]).unwrap();
        fs::write(&fresh_inner, vec![4_u8; 400]).unwrap();

        set_file_mtime(&old_file, old_time);
        set_file_mtime(&fresh_file, recent_time);
        set_file_mtime(&future_file, future_time);
        set_file_mtime(&fresh_inner, recent_time);
        set_dir_mtime(&fresh_sub, old_time);
        set_dir_mtime(&fresh_dir, old_time);

        struct AgeAwarePlatform {
            temp_root: PathBuf,
            batch_calls: Mutex<Vec<Vec<PathBuf>>>,
        }

        impl HygienePlatform for AgeAwarePlatform {
            fn resolve_known_cache_targets(&self, temp_min_age_hours: u32) -> Vec<KnownCacheSpec> {
                vec![KnownCacheSpec {
                    id: "windows_temp".to_string(),
                    name: "Windows Temp".to_string(),
                    description: "Sandbox Temp".to_string(),
                    impact: "Safe to clear.".to_string(),
                    tier: CacheSafetyTier::Safe,
                    category: CacheCategory::System,
                    display_path: self.temp_root.clone(),
                    roots: vec![self.temp_root.clone()],
                    min_age_hours: Some(temp_min_age_hours),
                }]
            }

            fn delete_to_recycle_bin(&self, _path: &Path) -> DeleteStatus {
                DeleteStatus::Failed("unexpected single delete".to_string())
            }

            fn delete_batch_to_recycle_bin(&self, paths: &[PathBuf]) -> Vec<DeleteStatus> {
                self.batch_calls.lock().unwrap().push(paths.to_vec());
                paths
                    .iter()
                    .map(|path| {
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

        let platform = AgeAwarePlatform {
            temp_root: temp_root.clone(),
            batch_calls: Mutex::new(Vec::new()),
        };

        let options = CacheScanOptions {
            target_ids: None,
            include_project_artifacts: false,
            include_space_radar: false,
        };

        // 1. With temp_min_age_hours = 0, all 4 files are eligible.
        let cfg_zero = HygieneConfig {
            temp_min_age_hours: 0,
            ..HygieneConfig::default()
        };
        let specs_zero = platform.resolve_known_cache_targets(cfg_zero.temp_min_age_hours);
        let report_zero = scan_caches(
            &platform,
            &cfg_zero,
            &specs_zero,
            &options,
            Vec::new(),
            Vec::new(),
            None,
        );
        assert_eq!(report_zero.targets.len(), 1);
        assert_eq!(report_zero.targets[0].skipped_recent_count, 0);
        assert_eq!(report_zero.targets[0].file_count, 4);
        assert_eq!(report_zero.targets[0].total_bytes, 1020.0);
        let future_preview = report_zero.targets[0]
            .top_entries
            .iter()
            .find(|e| e.name == "future.tmp")
            .unwrap();
        assert_eq!(
            future_preview.days_since_modified, 0,
            "future timestamp must clamp days_since_modified to 0"
        );

        // Unreadable / inaccessible directory must fail closed as recent.
        assert!(is_dir_tree_recent(
            &temp_root.join("missing-or-unreadable-dir"),
            Duration::from_secs(24 * 3600),
            now,
            1
        ));

        // 2. With temp_min_age_hours = 24, only old.tmp is eligible; fresh.tmp, future.tmp, and fresh_dir are skipped.
        let cfg_24 = HygieneConfig {
            temp_min_age_hours: 24,
            ..HygieneConfig::default()
        };
        let specs_24 = platform.resolve_known_cache_targets(cfg_24.temp_min_age_hours);
        let report_24 = scan_caches(
            &platform,
            &cfg_24,
            &specs_24,
            &options,
            Vec::new(),
            Vec::new(),
            None,
        );
        assert_eq!(report_24.targets.len(), 1);
        assert_eq!(report_24.targets[0].file_count, 1);
        assert_eq!(report_24.targets[0].total_bytes, 120.0);
        assert_eq!(report_24.targets[0].skipped_recent_count, 3);
        assert_eq!(report_24.targets[0].top_entries.len(), 1);
        assert_eq!(report_24.targets[0].top_entries[0].name, "old.tmp");

        // 3. Clean with temp_min_age_hours = 24 deletes ONLY old.tmp and preserves recent/future/nested-recent entries.
        let clean = clean_caches(
            &platform,
            &cfg_24,
            &["windows_temp".to_string()],
            &[],
            false,
        )
        .unwrap();
        assert_eq!(clean.deleted_count, 1);
        assert_eq!(clean.reclaimed_bytes, 120.0);
        assert_eq!(clean.failed_count, 0);
        assert!(!old_file.exists());
        assert!(fresh_file.exists());
        assert!(future_file.exists());
        assert!(fresh_inner.exists());
    }

    #[test]
    fn multi_root_target_aggregates_top_five_entries_with_relative_names_and_cleans_all_roots() {
        use crate::modules::hygiene::types::CacheScanOptions;

        let dir = TempDir::new().unwrap();
        let display_root = dir.path().join("browser");
        let root_profile_1 = display_root.join("Profile 1").join("Cache");
        let root_default = display_root.join("Default").join("Cache");
        fs::create_dir_all(&root_profile_1).unwrap();
        fs::create_dir_all(&root_default).unwrap();

        fs::write(root_profile_1.join("data_0"), vec![1_u8; 700]).unwrap();
        fs::write(root_default.join("data_0"), vec![2_u8; 600]).unwrap();
        fs::write(root_profile_1.join("big.bin"), vec![3_u8; 500]).unwrap();
        fs::write(root_default.join("med.bin"), vec![4_u8; 400]).unwrap();
        fs::write(root_profile_1.join("mid.bin"), vec![5_u8; 300]).unwrap();
        fs::write(root_default.join("small.bin"), vec![6_u8; 100]).unwrap();
        fs::write(root_profile_1.join("empty.bin"), Vec::<u8>::new()).unwrap();

        let platform = MockCachePlatform {
            caches: vec![KnownCacheSpec {
                id: "browser_cache".to_string(),
                name: "Browser Cache".to_string(),
                description: "Multi-profile cache".to_string(),
                impact: "Safe to clear.".to_string(),
                tier: CacheSafetyTier::Safe,
                category: CacheCategory::Browser,
                display_path: display_root.clone(),
                roots: vec![root_profile_1.clone(), root_default.clone()],
                min_age_hours: None,
            }],
            locked_name: None,
            batch_calls: Mutex::new(Vec::new()),
            single_calls: Mutex::new(Vec::new()),
        };

        let cfg = HygieneConfig::default();
        let all_specs = platform.resolve_known_cache_targets(cfg.temp_min_age_hours);
        let options = CacheScanOptions {
            target_ids: None,
            include_project_artifacts: false,
            include_space_radar: false,
        };
        let report = scan_caches(
            &platform,
            &cfg,
            &all_specs,
            &options,
            Vec::new(),
            Vec::new(),
            None,
        );

        assert_eq!(report.targets.len(), 1);
        let target = &report.targets[0];
        assert!(target.exists);
        assert_eq!(target.file_count, 7);
        assert_eq!(target.total_bytes, 2600.0);
        assert_eq!(target.top_entries.len(), 5);

        let sizes: Vec<f64> = target.top_entries.iter().map(|e| e.bytes).collect();
        assert_eq!(sizes, vec![700.0, 600.0, 500.0, 400.0, 300.0]);
        assert!(
            target
                .top_entries
                .iter()
                .all(|e| !e.name.contains("empty.bin")),
            "0-byte file must be excluded from top_entries"
        );
        assert_eq!(
            target.top_entries[0].name,
            Path::new("Profile 1")
                .join("Cache")
                .join("data_0")
                .to_string_lossy()
        );
        assert_eq!(
            target.top_entries[1].name,
            Path::new("Default")
                .join("Cache")
                .join("data_0")
                .to_string_lossy()
        );
        assert_ne!(target.top_entries[0].name, target.top_entries[1].name);

        let clean = clean_caches(
            &platform,
            &cfg,
            &["browser_cache".to_string(), "BROWSER_CACHE".to_string()],
            &[],
            false,
        )
        .unwrap();
        assert_eq!(clean.deleted_count, 7);
        assert_eq!(clean.reclaimed_bytes, 2600.0);
        assert_eq!(clean.failed_count, 0);
        assert!(!root_profile_1.join("data_0").exists());
        assert!(!root_default.join("data_0").exists());
        assert!(!root_default.join("small.bin").exists());
        assert!(!root_profile_1.join("empty.bin").exists());
    }

    #[test]
    fn clean_caches_rejects_pnpm_store_merges_radar_warnings_and_excludes_active_artifacts_from_reclaimable()
     {
        use crate::core::platform::hygiene::RadarEnvRoots;
        use crate::modules::hygiene::types::{
            CacheScanOptions, DriveStorageOverview, RadarItemKind, SpaceRadarItem,
        };

        let dir = TempDir::new().unwrap();
        let safe_root = dir.path().join("safe-cache");
        let review_root = dir.path().join("review-cache");
        let workspace = dir.path().join("workspace");
        fs::create_dir_all(&safe_root).unwrap();
        fs::create_dir_all(&review_root).unwrap();
        fs::write(safe_root.join("safe.bin"), vec![1_u8; 1000]).unwrap();
        fs::write(review_root.join("review.bin"), vec![2_u8; 500]).unwrap();

        let now = SystemTime::now();
        let stale_time = now - Duration::from_secs(45 * 86_400);

        // Stale project artifact (node_modules = 400 bytes)
        let stale_proj = workspace.join("old-web");
        let stale_nm = stale_proj.join("node_modules");
        fs::create_dir_all(&stale_nm).unwrap();
        let stale_pkg = stale_proj.join("package.json");
        fs::write(&stale_pkg, b"{}").unwrap();
        let stale_dep = stale_nm.join("dep.js");
        fs::write(&stale_dep, vec![3_u8; 400]).unwrap();
        set_file_mtime(&stale_pkg, stale_time);
        set_file_mtime(&stale_dep, stale_time);
        set_dir_mtime(&stale_nm, stale_time);

        // Active project artifact (Cargo target = 300 bytes)
        let active_proj = workspace.join("active-crate");
        let active_target = active_proj.join("target");
        fs::create_dir_all(&active_target).unwrap();
        fs::write(
            active_proj.join("Cargo.toml"),
            b"[package]\nname = \"a\"\nversion = \"0.1.0\"\n",
        )
        .unwrap();
        fs::write(active_target.join("a.rlib"), vec![4_u8; 300]).unwrap();

        // Stale and active pnpm-managed node_modules -> listed, but never counted in totals
        let shared_stale_proj = workspace.join("old-pnpm-web");
        let shared_stale_nm = shared_stale_proj.join("node_modules");
        fs::create_dir_all(&shared_stale_nm).unwrap();
        let shared_stale_pkg = shared_stale_proj.join("package.json");
        fs::write(&shared_stale_pkg, b"{}").unwrap();
        fs::write(shared_stale_nm.join(".modules.yaml"), vec![6_u8; 700]).unwrap();
        set_file_mtime(&shared_stale_pkg, stale_time);
        set_dir_mtime(&shared_stale_nm, stale_time);
        let shared_active_nm = workspace.join("active-pnpm-web").join("node_modules");
        fs::create_dir_all(&shared_active_nm).unwrap();
        fs::write(
            workspace.join("active-pnpm-web").join("package.json"),
            b"{}",
        )
        .unwrap();
        fs::write(shared_active_nm.join(".modules.yaml"), vec![7_u8; 900]).unwrap();

        // Global pnpm store under workspace with sibling package.json -> must be excluded
        let global_pnpm_parent = workspace.join("global-pnpm");
        let global_pnpm_store = global_pnpm_parent.join(".pnpm-store");
        fs::create_dir_all(&global_pnpm_store).unwrap();
        fs::write(global_pnpm_parent.join("package.json"), b"{}").unwrap();
        fs::write(global_pnpm_store.join("index.bin"), vec![5_u8; 250]).unwrap();

        struct RadarPlatform {
            caches: Vec<KnownCacheSpec>,
            pnpm_store: PathBuf,
        }

        impl HygienePlatform for RadarPlatform {
            fn resolve_known_cache_targets(&self, _temp_min_age_hours: u32) -> Vec<KnownCacheSpec> {
                self.caches.clone()
            }
            fn delete_to_recycle_bin(&self, _path: &Path) -> DeleteStatus {
                DeleteStatus::Deleted
            }
            fn delete_batch_to_recycle_bin(&self, paths: &[PathBuf]) -> Vec<DeleteStatus> {
                vec![DeleteStatus::Deleted; paths.len()]
            }
            fn delete_permanently(&self, _path: &Path) -> DeleteStatus {
                DeleteStatus::Deleted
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
            fn resolve_radar_env_roots(&self) -> RadarEnvRoots {
                RadarEnvRoots {
                    pnpm_store: Some(self.pnpm_store.clone()),
                    ..RadarEnvRoots::default()
                }
            }
        }

        let platform = RadarPlatform {
            caches: vec![
                KnownCacheSpec {
                    id: "safe_cache".to_string(),
                    name: "Safe Cache".to_string(),
                    description: "Tier 1".to_string(),
                    impact: "Safe to clear.".to_string(),
                    tier: CacheSafetyTier::Safe,
                    category: CacheCategory::System,
                    display_path: safe_root.clone(),
                    roots: vec![safe_root.clone()],
                    min_age_hours: None,
                },
                KnownCacheSpec {
                    id: "review_cache".to_string(),
                    name: "Review Cache".to_string(),
                    description: "Tier 2".to_string(),
                    impact: "Review before clearing.".to_string(),
                    tier: CacheSafetyTier::Review,
                    category: CacheCategory::Developer,
                    display_path: review_root.clone(),
                    roots: vec![review_root.clone()],
                    min_age_hours: None,
                },
            ],
            pnpm_store: global_pnpm_store.clone(),
        };

        let cfg = HygieneConfig {
            project_scan_roots: vec![workspace.to_string_lossy().into_owned()],
            stale_days: 14,
            ..HygieneConfig::default()
        };

        // 1. pnpm_store must be rejected with PathNotAllowed (and pre-validation prevents cleaning safe_cache).
        let err = clean_caches(
            &platform,
            &cfg,
            &["safe_cache".to_string(), "pnpm_store".to_string()],
            &[],
            false,
        )
        .unwrap_err();
        assert_eq!(err.code, ErrorCode::PathNotAllowed);
        assert!(
            safe_root.join("safe.bin").exists(),
            "pre-validation must fail before deleting earlier targets"
        );

        let err_only_pnpm =
            clean_caches(&platform, &cfg, &["pnpm_store".to_string()], &[], false).unwrap_err();
        assert_eq!(err_only_pnpm.code, ErrorCode::PathNotAllowed);

        let err_global_pnpm_artifact = clean_caches(
            &platform,
            &cfg,
            &["safe_cache".to_string()],
            &[global_pnpm_store.to_string_lossy().into_owned()],
            false,
        )
        .unwrap_err();
        assert_eq!(err_global_pnpm_artifact.code, ErrorCode::PathNotAllowed);
        assert!(
            safe_root.join("safe.bin").exists(),
            "artifact pre-validation failure must abort before cleaning targets"
        );

        // 2. Scan merges radar warnings, excludes global pnpm store, and computes exact subtotals.
        let all_specs = platform.resolve_known_cache_targets(cfg.temp_min_age_hours);
        let options = CacheScanOptions {
            target_ids: None,
            include_project_artifacts: true,
            include_space_radar: true,
        };
        let radar_items = vec![SpaceRadarItem {
            id: "radar_pnpm".to_string(),
            name: "pnpm Store".to_string(),
            path: global_pnpm_store.to_string_lossy().into_owned(),
            bytes: 9999.0,
            file_count: 10,
            kind: RadarItemKind::ToolManaged,
            reason: "Managed by pnpm".to_string(),
            recommended_command: Some("pnpm store prune".to_string()),
            days_since_modified: 0,
            truncated: false,
        }];
        let radar_warnings = vec!["Space Radar walk budget reached.".to_string()];
        let overview = Some(DriveStorageOverview {
            drive_root: "C:\\".to_string(),
            total_bytes: 500_000.0,
            free_bytes: 100_000.0,
            used_bytes: 400_000.0,
            recycle_bin_bytes: 1_024.0,
            recycle_bin_items: 2,
            captured_at: "2026-01-01T00:00:00Z".to_string(),
        });

        let report = scan_caches(
            &platform,
            &cfg,
            &all_specs,
            &options,
            radar_items,
            radar_warnings,
            overview.clone(),
        );

        assert_eq!(report.storage_overview, overview);
        assert_eq!(report.space_radar.len(), 1);
        assert!(
            report
                .warnings
                .iter()
                .any(|w| w.contains("Space Radar walk budget reached"))
        );
        assert_eq!(report.project_artifacts.len(), 4);
        let shared_sizes: Vec<(f64, bool)> = report
            .project_artifacts
            .iter()
            .filter(|a| a.shared_storage)
            .map(|a| (a.total_bytes, a.is_stale))
            .collect();
        assert_eq!(shared_sizes, [(900.0, false), (700.0, true)]);
        assert_eq!(report.total_safe_bytes, 1000.0);
        assert_eq!(report.total_review_bytes, 500.0 + 400.0);
        assert_eq!(report.total_active_artifact_bytes, 300.0);
        assert_eq!(
            report.total_reclaimable_bytes,
            report.total_safe_bytes + report.total_review_bytes
        );
        assert_eq!(report.total_reclaimable_bytes, 1900.0);

        // 3. Cleaning a shared folder stays possible but never claims its size as reclaimed.
        for permanent in [false, true] {
            let result = clean_caches(
                &platform,
                &cfg,
                &[],
                &[
                    stale_nm.to_string_lossy().into_owned(),
                    shared_stale_nm.to_string_lossy().into_owned(),
                ],
                permanent,
            )
            .unwrap();
            assert_eq!(result.deleted_count, 2);
            assert_eq!(result.reclaimed_bytes, 400.0);
        }
    }
}
