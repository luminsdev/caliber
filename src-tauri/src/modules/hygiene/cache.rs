//! Dry-run measurement of known cache targets and the Recycle-Bin-first cleaner.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use crate::core::config::HygieneConfig;
use crate::core::error::{AppError, ErrorCode};
use crate::core::platform::hygiene::{
    DeleteStatus, HygienePlatform, KnownCacheSpec, PermanentDeleteOutcome,
};
use crate::core::platform::strip_verbatim_prefix;
use crate::modules::hygiene::artifacts::{
    has_shared_storage, revalidate_artifact_for_clean, validate_artifact_for_clean,
};
use crate::modules::hygiene::path_guard::{
    normalize_comparable, path_is_cloud_or_reparse, validate_allowlisted_root,
    validate_candidate_under_canonical_root,
};
use crate::modules::hygiene::types::{
    CacheEntryPreview, CacheTargetSummary, CleanCachesResult, CleanItemFailure,
    ProjectArtifactKind, ScanRow,
};
use crate::modules::hygiene::walker::{
    CancelToken, ScanUnit, UnitPlan, WalkFolder, WalkRules, measure_paths,
};

const MAX_RECENT_CHECK_DEPTH: usize = 2;
const TOP_ENTRIES_LIMIT: usize = 5;
const MAX_FAILURES_REPORTED: usize = 40;
/// Windows cannot stop a Recycle Bin batch once it has started, so this limits how long a stop
/// request can wait.
const RECYCLE_BATCH_ENTRIES: usize = 64;

fn normalized_for_metadata(path: &Path) -> PathBuf {
    if path.as_os_str().is_empty() {
        return PathBuf::new();
    }
    path.components().collect()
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

fn is_dir_tree_recent(
    dir: &Path,
    min_age: Duration,
    now: SystemTime,
    depth: usize,
    cancel: &CancelToken,
) -> bool {
    let Ok(entries) = fs::read_dir(dir) else {
        // Unreadable or PermissionDenied directory -> fail closed as recent.
        return true;
    };

    for entry_res in entries {
        let Ok(entry) = entry_res else {
            return true;
        };
        if cancel.is_cancelled() {
            // An unfinished check must never make an entry look old enough to delete.
            return true;
        }
        let child_path = entry.path();
        let Ok(child_meta) = fs::symlink_metadata(&child_path) else {
            return true;
        };
        if path_is_cloud_or_reparse(&child_path, &child_meta) {
            continue;
        }
        if is_mtime_recent_or_unreadable(&child_meta, min_age, now) {
            return true;
        }
        if child_meta.is_dir()
            && depth < MAX_RECENT_CHECK_DEPTH
            && is_dir_tree_recent(&child_path, min_age, now, depth + 1, cancel)
        {
            return true;
        }
    }

    false
}

fn is_entry_recent(
    path: &Path,
    meta: &fs::Metadata,
    min_age_hours: u32,
    now: SystemTime,
    cancel: &CancelToken,
) -> bool {
    if min_age_hours == 0 {
        return false;
    }
    let min_age = Duration::from_secs(u64::from(min_age_hours).saturating_mul(3600));
    if is_mtime_recent_or_unreadable(meta, min_age, now) {
        return true;
    }
    if meta.is_dir() {
        return is_dir_tree_recent(path, min_age, now, 1, cancel);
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

/// One scan unit per cache target, in the given order.
pub(crate) fn cache_units<'a>(
    specs: impl IntoIterator<Item = &'a KnownCacheSpec>,
    now: SystemTime,
) -> Vec<ScanUnit<'a, ScanRow>> {
    specs
        .into_iter()
        .map(|spec| {
            ScanUnit::new(&spec.name, move |cancel| {
                plan_known_target(spec, now, cancel)
            })
        })
        .collect()
}

fn plan_known_target<'a>(
    spec: &'a KnownCacheSpec,
    now: SystemTime,
    cancel: &CancelToken,
) -> UnitPlan<'a, ScanRow> {
    let mut file_count: u32 = 0;
    let mut total_bytes: u64 = 0;
    let mut reparse_skipped_count: u32 = 0;
    let mut skipped_recent_count: u32 = 0;
    let mut any_exists = false;
    let mut top_entries: Vec<CacheEntryPreview> = Vec::new();
    let mut folders: Vec<WalkFolder<'a>> = Vec::new();
    // Previews of `folders`, in the same order. Their size is known only after the walk.
    let mut folder_previews: Vec<CacheEntryPreview> = Vec::new();
    let mut seen_roots: HashSet<String> = HashSet::new();

    for root in &spec.roots {
        let meta_root = normalized_for_metadata(root);
        match fs::symlink_metadata(&meta_root) {
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
            Ok(meta) if path_is_cloud_or_reparse(&meta_root, &meta) => {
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
            if cancel.is_cancelled() {
                return UnitPlan::ready(Vec::new());
            }
            let child_name = entry.file_name().to_string_lossy().into_owned();
            if spec.keeps_entry(&child_name) {
                continue;
            }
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

            if path_is_cloud_or_reparse(&child_path, &meta) {
                reparse_skipped_count = reparse_skipped_count.saturating_add(1);
                continue;
            }

            if let Some(min_age_hours) = spec.min_age_hours.filter(|&h| h > 0)
                && is_entry_recent(&child_path, &meta, min_age_hours, now, cancel)
            {
                skipped_recent_count = skipped_recent_count.saturating_add(1);
                continue;
            }

            let is_dir = meta.is_dir();
            if !is_dir && !meta.is_file() {
                continue;
            }
            let preview = CacheEntryPreview {
                name: format_preview_entry_name(spec, root, &canon_root, &child_path, &child_name),
                path: strip_verbatim_prefix(&child_path),
                bytes: 0.0,
                is_dir,
                days_since_modified: days_since_modified_meta(&meta, now),
            };
            if is_dir {
                folders.push(WalkFolder {
                    path: child_path,
                    rules: WalkRules::default(),
                });
                folder_previews.push(preview);
                continue;
            }

            total_bytes = total_bytes.saturating_add(meta.len());
            file_count = file_count.saturating_add(1);
            if meta.len() > 0 {
                top_entries.push(CacheEntryPreview {
                    bytes: meta.len() as f64,
                    ..preview
                });
            }
        }
    }

    UnitPlan::measure(folders, move |totals| {
        for (preview, folder) in folder_previews.into_iter().zip(totals) {
            total_bytes = total_bytes.saturating_add(folder.bytes);
            file_count = file_count.saturating_add(folder.file_count);
            reparse_skipped_count = reparse_skipped_count.saturating_add(folder.reparse_skipped);
            if folder.bytes > 0 {
                top_entries.push(CacheEntryPreview {
                    bytes: folder.bytes as f64,
                    ..preview
                });
            }
        }
        top_entries.sort_by(|a, b| {
            b.bytes
                .total_cmp(&a.bytes)
                .then_with(|| a.path.cmp(&b.path))
        });
        top_entries.truncate(TOP_ENTRIES_LIMIT);

        vec![ScanRow::Target(CacheTargetSummary {
            id: spec.id.clone(),
            name: spec.name.clone(),
            description: spec.description.clone(),
            impact: spec.impact.clone(),
            tier: spec.tier,
            category: spec.category,
            root_path: strip_verbatim_prefix(&spec.display_path),
            exists: any_exists,
            file_count,
            total_bytes: total_bytes as f64,
            top_entries,
            reparse_skipped_count,
            min_age_hours: spec.min_age_hours,
            skipped_recent_count,
        })]
    })
}

pub(crate) fn global_pnpm_stores_from_platform(platform: &dyn HygienePlatform) -> Vec<PathBuf> {
    let radar_roots = platform.resolve_radar_env_roots();
    [
        radar_roots.pnpm_store,
        radar_roots.local_pnpm_store_fallback,
    ]
    .into_iter()
    .flatten()
    .collect()
}

fn check_clean_candidate(
    canon_root: &Path,
    child_path: &Path,
    min_age_hours: Option<u32>,
    now: SystemTime,
    cancel: &CancelToken,
) -> Option<PathBuf> {
    let meta = fs::symlink_metadata(child_path).ok()?;
    if path_is_cloud_or_reparse(child_path, &meta) {
        return None;
    }
    if let Some(hours) = min_age_hours.filter(|&h| h > 0)
        && is_entry_recent(child_path, &meta, hours, now, cancel)
    {
        return None;
    }
    validate_candidate_under_canonical_root(canon_root, child_path).ok()
}

pub(crate) struct CleanOutcome {
    pub result: CleanCachesResult,
    /// Cleanup stopped before every selected item was handled.
    pub stopped: bool,
}

/// Deletes the selected items. `cancel` takes effect before deletion starts, between items, and
/// between Recycle Bin batches of up to [`RECYCLE_BATCH_ENTRIES`] cache entries.
pub(crate) fn clean_caches(
    platform: &dyn HygienePlatform,
    config: &HygieneConfig,
    target_ids: &[String],
    artifact_paths: &[String],
    permanent: bool,
    cancel: &CancelToken,
) -> Result<CleanOutcome, AppError> {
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
                Ok(meta) if path_is_cloud_or_reparse(&meta_root, &meta) => {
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
            let mut candidates: Vec<PathBuf> = Vec::new();
            let mut validated_paths: Vec<PathBuf> = Vec::new();
            for entry in children.flatten() {
                if spec.keeps_entry(&entry.file_name().to_string_lossy()) {
                    continue;
                }
                let child_path = entry.path();
                if let Some(validated) =
                    check_clean_candidate(&canon_root, &child_path, spec.min_age_hours, now, cancel)
                {
                    candidates.push(child_path);
                    validated_paths.push(validated);
                }
            }
            // Age checks end early once a stop is requested, so the candidates may not be complete.
            if cancel.is_cancelled() {
                return Ok(acc.into_outcome(permanent, true));
            }
            let Some(sizes) = measure_paths(&validated_paths, cancel) else {
                return Ok(acc.into_outcome(permanent, true));
            };
            let measured: Vec<(PathBuf, u64)> = candidates.into_iter().zip(sizes).collect();

            if permanent {
                for (child_path, item_bytes) in measured {
                    let candidate = check_clean_candidate(
                        &canon_root,
                        &child_path,
                        spec.min_age_hours,
                        now,
                        cancel,
                    );
                    if cancel.is_cancelled() {
                        return Ok(acc.into_outcome(permanent, true));
                    }
                    let Some(revalidated) = candidate else {
                        continue;
                    };
                    let outcome = platform
                        .delete_permanently_cancellable(&revalidated, &|| cancel.is_cancelled());
                    let stopped = acc.record_permanent(&revalidated, item_bytes, true, outcome);
                    if stopped {
                        return Ok(acc.into_outcome(permanent, true));
                    }
                }
            } else {
                for batch in measured.chunks(RECYCLE_BATCH_ENTRIES) {
                    // Re-validate every candidate immediately before dispatching its batch.
                    let ready: Vec<(PathBuf, u64)> = batch
                        .iter()
                        .filter_map(|(child_path, item_bytes)| {
                            check_clean_candidate(
                                &canon_root,
                                child_path,
                                spec.min_age_hours,
                                now,
                                cancel,
                            )
                            .map(|revalidated| (revalidated, *item_bytes))
                        })
                        .collect();
                    if cancel.is_cancelled() {
                        return Ok(acc.into_outcome(permanent, true));
                    }
                    acc.recycle(platform, ready);
                }
            }
        }
    }

    // 4. Clean validated project artifacts safely with immediate pre-delete re-validation.
    let (shared, owned): (Vec<_>, Vec<_>) = validated_artifacts
        .into_iter()
        .partition(|(_, canon_artifact, kind)| has_shared_storage(*kind, canon_artifact));
    let owned_paths: Vec<PathBuf> = owned.iter().map(|(_, path, _)| path.clone()).collect();
    let Some(owned_sizes) = measure_paths(&owned_paths, cancel) else {
        return Ok(acc.into_outcome(permanent, true));
    };
    let measured_artifacts: Vec<((PathBuf, PathBuf, ProjectArtifactKind), u64, bool)> = owned
        .into_iter()
        .zip(owned_sizes)
        .map(|(artifact, bytes)| (artifact, bytes, true))
        .chain(shared.into_iter().map(|artifact| (artifact, 0, false)))
        .collect();

    // One at a time in both modes, because a single project folder can already take long to delete.
    for ((matched_root, canon_artifact, kind), item_bytes, count_reclaimed) in measured_artifacts {
        if cancel.is_cancelled() {
            return Ok(acc.into_outcome(permanent, true));
        }
        let Ok(revalidated) = revalidate_artifact_for_clean(
            &matched_root,
            &canon_artifact,
            kind,
            &global_pnpm_stores,
        ) else {
            acc.record(
                &canon_artifact,
                0,
                DeleteStatus::Failed(
                    "Skipped artifact: failed safety re-validation immediately before deletion."
                        .to_string(),
                ),
            );
            continue;
        };
        if permanent {
            let outcome =
                platform.delete_permanently_cancellable(&revalidated, &|| cancel.is_cancelled());
            let stopped = acc.record_permanent(&revalidated, item_bytes, count_reclaimed, outcome);
            if stopped {
                return Ok(acc.into_outcome(permanent, true));
            }
        } else {
            acc.recycle(platform, vec![(revalidated, item_bytes)]);
        }
    }

    Ok(acc.into_outcome(permanent, false))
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
    fn into_outcome(self, permanent: bool, stopped: bool) -> CleanOutcome {
        CleanOutcome {
            result: CleanCachesResult {
                permanent,
                deleted_count: self.deleted_count,
                skipped_locked_count: self.skipped_locked_count,
                failed_count: self.failed_count,
                reclaimed_bytes: self.reclaimed_bytes as f64,
                failures: self.failures,
            },
            stopped,
        }
    }

    /// Moves `items` to the Recycle Bin in one batch and records the result of each.
    fn recycle(&mut self, platform: &dyn HygienePlatform, items: Vec<(PathBuf, u64)>) {
        if items.is_empty() {
            return;
        }
        let (paths, sizes): (Vec<PathBuf>, Vec<u64>) = items.into_iter().unzip();
        let mut statuses = platform.delete_batch_to_recycle_bin(&paths).into_iter();
        for (path, item_bytes) in paths.iter().zip(sizes) {
            let status = statuses.next().unwrap_or_else(|| {
                DeleteStatus::Failed("Recycle Bin batch returned no status".to_string())
            });
            self.record(path, item_bytes, status);
        }
    }

    fn record_permanent(
        &mut self,
        path: &Path,
        item_bytes: u64,
        count_reclaimed: bool,
        outcome: PermanentDeleteOutcome,
    ) -> bool {
        if outcome.cancelled {
            if count_reclaimed && let Some(actual) = outcome.deleted_bytes {
                self.reclaimed_bytes = self.reclaimed_bytes.saturating_add(actual);
            }
            return true;
        }
        match outcome.status {
            DeleteStatus::Deleted => {
                self.deleted_count = self.deleted_count.saturating_add(1);
                if count_reclaimed {
                    let reclaimed = outcome.deleted_bytes.unwrap_or(item_bytes);
                    self.reclaimed_bytes = self.reclaimed_bytes.saturating_add(reclaimed);
                }
            }
            DeleteStatus::Locked(reason) => {
                if count_reclaimed && let Some(actual) = outcome.deleted_bytes {
                    self.reclaimed_bytes = self.reclaimed_bytes.saturating_add(actual);
                }
                self.record(path, 0, DeleteStatus::Locked(reason));
            }
            DeleteStatus::Failed(reason) => {
                if count_reclaimed && let Some(actual) = outcome.deleted_bytes {
                    self.reclaimed_bytes = self.reclaimed_bytes.saturating_add(actual);
                }
                self.record(path, 0, DeleteStatus::Failed(reason));
            }
        }
        false
    }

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
    use std::sync::{Arc, Mutex};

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

    use crate::core::platform::hygiene::{
        KnownCacheEnv, RawRegistryStartupEntry, StartupFolders, build_known_cache_targets_from_env,
    };
    use crate::modules::hygiene::artifacts::discover_project_artifacts;
    use crate::modules::hygiene::scan::{ActiveScans, run_scan};
    use crate::modules::hygiene::types::{
        CacheCategory, CacheSafetyTier, CacheScanOptions, CacheScanReport,
    };

    use super::*;

    fn scan_caches(
        platform: &dyn HygienePlatform,
        config: &HygieneConfig,
        all_specs: &[KnownCacheSpec],
        options: &CacheScanOptions,
    ) -> CacheScanReport {
        let ticket = Arc::new(ActiveScans::default()).register("test", &Arc::default());
        let report = run_scan(platform, config, all_specs, options, &ticket, &mut |_| true).report;
        assert!(!report.incomplete);
        assert_eq!(report.finished_locations, report.total_locations);
        report
    }

    fn clean_caches(
        platform: &dyn HygienePlatform,
        config: &HygieneConfig,
        target_ids: &[String],
        artifact_paths: &[String],
        permanent: bool,
    ) -> Result<CleanCachesResult, AppError> {
        let cancel = CancelToken::default();
        super::clean_caches(
            platform,
            config,
            target_ids,
            artifact_paths,
            permanent,
            &cancel,
        )
        .map(|outcome| {
            assert!(!outcome.stopped);
            outcome.result
        })
    }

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
    fn cancelled_cleanup_stops_before_the_recycle_bin_receives_anything() {
        let dir = TempDir::new().unwrap();
        let root = dir.path().join("cache");
        fs::create_dir_all(root.join("folder")).unwrap();
        fs::write(root.join("folder").join("a.bin"), b"1").unwrap();
        let nm = dir.path().join("work").join("web").join("node_modules");
        fs::create_dir_all(&nm).unwrap();
        fs::write(nm.join("dep.js"), b"1").unwrap();
        fs::write(nm.with_file_name("package.json"), b"{}").unwrap();

        let cache = |id: &str, min_age_hours| KnownCacheSpec {
            id: id.to_string(),
            name: "Cache".to_string(),
            description: "Cache".to_string(),
            impact: "Safe to clear.".to_string(),
            tier: CacheSafetyTier::Safe,
            category: CacheCategory::System,
            display_path: root.clone(),
            roots: vec![root.clone()],
            min_age_hours,
        };
        let platform = MockCachePlatform {
            caches: vec![cache("cache", None), cache("aged", Some(24))],
            locked_name: None,
            batch_calls: Mutex::new(Vec::new()),
            single_calls: Mutex::new(Vec::new()),
        };
        let cfg = HygieneConfig {
            project_scan_roots: vec![dir.path().join("work").to_string_lossy().into_owned()],
            ..HygieneConfig::default()
        };
        let cancel = CancelToken::default();
        cancel.cancel();

        let project = nm.to_string_lossy().into_owned();
        let selections = [
            (vec!["cache".to_string()], vec![]),
            (vec!["aged".to_string()], vec![]),
            (vec![], vec![project]),
        ];
        for (targets, projects) in &selections {
            for permanent in [false, true] {
                let outcome =
                    super::clean_caches(&platform, &cfg, targets, projects, permanent, &cancel)
                        .unwrap();
                assert!(outcome.stopped, "{targets:?} permanent: {permanent}");
                assert_eq!(outcome.result.deleted_count, 0);
                assert_eq!(outcome.result.failed_count, 0);
            }
        }
        assert!(platform.batch_calls.lock().unwrap().is_empty());
        assert!(root.join("folder").join("a.bin").exists());
        assert!(nm.join("dep.js").exists());
    }

    #[test]
    fn playwright_cleanup_keeps_the_signed_in_browser_profile() {
        let dir = TempDir::new().unwrap();
        let browsers = dir.path().join("ms-playwright");
        for folder in ["chromium-1187", "mcp-chrome-profile"] {
            fs::create_dir_all(browsers.join(folder)).unwrap();
            fs::write(browsers.join(folder).join("data.bin"), [0_u8; 100]).unwrap();
        }
        let env = KnownCacheEnv {
            local_appdata: Some(dir.path().to_path_buf()),
            ..KnownCacheEnv::default()
        };
        let mut caches = build_known_cache_targets_from_env(&env, 0);
        caches.retain(|spec| spec.id == "playwright_browsers");

        let platform = MockCachePlatform {
            caches,
            locked_name: None,
            batch_calls: Mutex::new(Vec::new()),
            single_calls: Mutex::new(Vec::new()),
        };
        let cfg = HygieneConfig::default();
        let options = CacheScanOptions {
            target_ids: None,
            include_project_artifacts: false,
            include_space_radar: false,
        };

        let report = scan_caches(&platform, &cfg, &platform.caches, &options);
        let names: Vec<&str> = report.targets[0]
            .top_entries
            .iter()
            .map(|entry| entry.name.as_str())
            .collect();
        assert_eq!(names, ["chromium-1187"]);
        assert_eq!(report.targets[0].total_bytes, 100.0);

        let target = ["playwright_browsers".to_string()];
        let result = clean_caches(&platform, &cfg, &target, &[], false).unwrap();
        assert_eq!(result.deleted_count, 1);
        assert!(!browsers.join("chromium-1187").exists());
        assert!(
            browsers
                .join("mcp-chrome-profile")
                .join("data.bin")
                .exists()
        );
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
        let report = scan_caches(&platform, &cfg, &all_specs, &options);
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
        let report_zero = scan_caches(&platform, &cfg_zero, &specs_zero, &options);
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
            1,
            &CancelToken::default(),
        ));

        // 2. With temp_min_age_hours = 24, only old.tmp is eligible; fresh.tmp, future.tmp, and fresh_dir are skipped.
        let cfg_24 = HygieneConfig {
            temp_min_age_hours: 24,
            ..HygieneConfig::default()
        };
        let specs_24 = platform.resolve_known_cache_targets(cfg_24.temp_min_age_hours);
        let report_24 = scan_caches(&platform, &cfg_24, &specs_24, &options);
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
        let report = scan_caches(&platform, &cfg, &all_specs, &options);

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
        use crate::modules::hygiene::types::DriveStorageOverview;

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
            overview: DriveStorageOverview,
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
            fn storage_overview(&self) -> Result<DriveStorageOverview, AppError> {
                Ok(self.overview.clone())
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
            overview: DriveStorageOverview {
                drive_root: "C:\\".to_string(),
                total_bytes: 500_000.0,
                free_bytes: 100_000.0,
                used_bytes: 400_000.0,
                other_drives: Vec::new(),
                recycle_bin_bytes: 1_024.0,
                recycle_bin_items: 2,
                captured_at: "2026-01-01T00:00:00Z".to_string(),
            },
        };

        let cfg = HygieneConfig {
            project_scan_roots: vec![workspace.to_string_lossy().into_owned()],
            radar_extra_roots: vec![r"C:\radar\..\root".to_string()],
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
        let report = scan_caches(&platform, &cfg, &all_specs, &options);

        assert_eq!(report.storage_overview.as_ref(), Some(&platform.overview));
        assert_eq!(report.space_radar.len(), 1);
        assert_eq!(report.space_radar[0].id, "tool:pnpm_store");
        assert_eq!(report.space_radar[0].bytes, 250.0);
        assert!(
            report
                .warnings
                .iter()
                .any(|w| w.contains("Skipped Space Radar root"))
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

    #[test]
    fn record_permanent_tracks_partial_bytes_and_never_counts_shared_storage() {
        let mut acc = CleanAccumulator::default();
        // Partial locked failure still accounts for the 900 bytes permanently deleted before hitting the lock.
        let stopped = acc.record_permanent(
            Path::new(r"C:\Temp\folder"),
            1000,
            true,
            PermanentDeleteOutcome {
                status: DeleteStatus::Locked("locked".to_string()),
                deleted_bytes: Some(900),
                cancelled: false,
            },
        );
        assert!(!stopped);
        assert_eq!(acc.skipped_locked_count, 1);
        assert_eq!(acc.reclaimed_bytes, 900);

        // Shared storage (count_reclaimed = false) never adds reclaimed bytes even when files are deleted.
        let stopped = acc.record_permanent(
            Path::new(r"C:\Dev\app\node_modules"),
            0,
            false,
            PermanentDeleteOutcome {
                status: DeleteStatus::Deleted,
                deleted_bytes: Some(50_000),
                cancelled: false,
            },
        );
        assert!(!stopped);
        assert_eq!(acc.deleted_count, 1);
        assert_eq!(acc.reclaimed_bytes, 900);

        // Mid-tree cancellation accounts for already-deleted bytes and signals early stop.
        let stopped = acc.record_permanent(
            Path::new(r"C:\Temp\big"),
            5000,
            true,
            PermanentDeleteOutcome {
                status: DeleteStatus::Deleted,
                deleted_bytes: Some(300),
                cancelled: true,
            },
        );
        assert!(stopped);
        assert_eq!(acc.reclaimed_bytes, 1200);
        assert_eq!(acc.failed_count, 0);
    }
}
