//! Runs one Hygiene scan: collects the locations to measure, walks them, and builds the report.

use std::collections::HashSet;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::SystemTime;

use jiff::Timestamp;

use crate::core::config::HygieneConfig;
use crate::core::platform::hygiene::{HygienePlatform, KnownCacheSpec};
use crate::modules::hygiene::artifacts::{artifact_units, finalize_artifacts};
use crate::modules::hygiene::cache::{cache_units, global_pnpm_stores_from_platform};
use crate::modules::hygiene::radar::{RadarScan, finalize_radar_items};
use crate::modules::hygiene::space_history::MeasuredSizes;
use crate::modules::hygiene::types::{
    CacheSafetyTier, CacheScanOptions, CacheScanReport, CacheTargetSummary, HygieneScanProgress,
    ProjectArtifactSummary, ScanRow, SpaceRadarItem,
};
use crate::modules::hygiene::walker::{CancelToken, WalkProgress, run_units};

/// Scans that were requested and have not returned yet, including those still waiting their turn.
#[derive(Debug, Default)]
pub(crate) struct ActiveScans {
    scans: Mutex<Vec<(String, CancelToken)>>,
}

impl ActiveScans {
    pub fn register(
        self: &Arc<Self>,
        scan_id: &str,
        module_stopping: &Arc<AtomicBool>,
    ) -> ScanTicket {
        let cancel = CancelToken::new(Arc::clone(module_stopping));
        self.lock().push((scan_id.to_string(), cancel.clone()));
        ScanTicket {
            scan_id: scan_id.to_string(),
            cancel,
            scans: Arc::clone(self),
        }
    }

    pub fn cancel(&self, scan_id: &str) {
        for (id, cancel) in self.lock().iter() {
            if id == scan_id {
                cancel.cancel();
            }
        }
    }

    fn lock(&self) -> MutexGuard<'_, Vec<(String, CancelToken)>> {
        self.scans.lock().unwrap_or_else(|poisoned| {
            tracing::error!("Hygiene active scan list poisoned; recovering");
            poisoned.into_inner()
        })
    }
}

/// Keeps a requested scan cancellable by id until it is dropped.
#[derive(Debug)]
pub struct ScanTicket {
    scan_id: String,
    cancel: CancelToken,
    scans: Arc<ActiveScans>,
}

impl ScanTicket {
    pub(crate) fn scan_id(&self) -> &str {
        &self.scan_id
    }

    pub(crate) fn cancel_token(&self) -> &CancelToken {
        &self.cancel
    }
}

impl Drop for ScanTicket {
    fn drop(&mut self) {
        self.scans
            .lock()
            .retain(|(_, cancel)| !cancel.is_same(&self.cancel));
    }
}

#[derive(Default)]
pub(crate) struct RowsByKind {
    targets: Vec<CacheTargetSummary>,
    project_artifacts: Vec<ProjectArtifactSummary>,
    space_radar: Vec<SpaceRadarItem>,
}

impl FromIterator<ScanRow> for RowsByKind {
    fn from_iter<I: IntoIterator<Item = ScanRow>>(rows: I) -> Self {
        let mut out = Self::default();
        for row in rows {
            match row {
                ScanRow::Target(target) => out.targets.push(target),
                ScanRow::Artifact(artifact) => out.project_artifacts.push(artifact),
                ScanRow::Radar(item) => out.space_radar.push(item),
            }
        }
        out
    }
}

pub(crate) fn to_progress<R>(
    scan_id: &str,
    progress: &WalkProgress<'_, R>,
    rows: RowsByKind,
) -> HygieneScanProgress {
    HygieneScanProgress {
        scan_id: scan_id.to_string(),
        finished_locations: progress.finished,
        total_locations: progress.total,
        scanned_items: u32::try_from(progress.entries).unwrap_or(u32::MAX),
        measured_bytes: progress.bytes as f64,
        current_location: progress.current.to_string(),
        targets: rows.targets,
        project_artifacts: rows.project_artifacts,
        space_radar: rows.space_radar,
    }
}

pub(crate) struct ScanOutcome {
    pub report: CacheScanReport,
    /// Everything that Space Radar measured, or `None` if it was left out.
    pub space_sizes: Option<MeasuredSizes>,
}

/// Measures the requested locations without modifying anything.
///
/// `on_progress` returns `false` when the event could not be shown; its rows are then repeated in
/// the next one. A cancelled scan returns the rows it finished and is marked `incomplete`.
pub(crate) fn run_scan(
    platform: &dyn HygienePlatform,
    config: &HygieneConfig,
    all_specs: &[KnownCacheSpec],
    options: &CacheScanOptions,
    ticket: &ScanTicket,
    on_progress: &mut dyn FnMut(HygieneScanProgress) -> bool,
) -> ScanOutcome {
    let now = SystemTime::now();
    let (selected_specs, mut warnings) = select_specs(all_specs, options);
    let radar = options
        .include_space_radar
        .then(|| RadarScan::new(platform, config, all_specs, now));

    // Project discovery goes first so the number of locations settles early.
    let mut units = Vec::new();
    if options.include_project_artifacts {
        let (artifact_units, artifact_warnings) = artifact_units(
            &config.project_scan_roots,
            config.stale_days,
            &global_pnpm_stores_from_platform(platform),
            now,
        );
        units.extend(artifact_units);
        warnings.extend(artifact_warnings);
    }
    units.extend(cache_units(selected_specs, now));
    if let Some(radar) = &radar {
        let (radar_units, radar_warnings) = radar.units(config);
        units.extend(radar_units);
        warnings.extend(radar_warnings);
    }

    let outcome = run_units(units, &ticket.cancel, &mut |progress| {
        let rows = progress.rows.iter().cloned().collect();
        on_progress(to_progress(&ticket.scan_id, &progress, rows))
    });
    let incomplete = outcome.is_incomplete();
    let rows: RowsByKind = outcome.rows.into_iter().collect();

    let mut targets = rows.targets;
    targets.sort_by(|a, b| {
        b.total_bytes
            .total_cmp(&a.total_bytes)
            .then_with(|| a.name.cmp(&b.name))
    });
    let project_artifacts = finalize_artifacts(rows.project_artifacts);
    let space_sizes = radar
        .as_ref()
        .map(|radar| radar.measured_sizes(&rows.space_radar));

    let total_safe_bytes = target_bytes(&targets, CacheSafetyTier::Safe);
    let total_review_bytes =
        target_bytes(&targets, CacheSafetyTier::Review) + artifact_bytes(&project_artifacts, true);

    let report = CacheScanReport {
        // Querying the Recycle Bin can take a while, so a cancelled scan leaves it out.
        storage_overview: if incomplete {
            None
        } else {
            platform.storage_overview().ok()
        },
        total_reclaimable_bytes: total_safe_bytes + total_review_bytes,
        total_safe_bytes,
        total_review_bytes,
        total_active_artifact_bytes: artifact_bytes(&project_artifacts, false),
        targets,
        project_artifacts,
        space_coverage: radar.as_ref().map(RadarScan::coverage),
        space_radar: finalize_radar_items(rows.space_radar),
        scanned_at: Timestamp::now().to_string(),
        warnings,
        incomplete,
        finished_locations: outcome.finished,
        total_locations: outcome.total,
    };
    ScanOutcome {
        report,
        space_sizes,
    }
}

fn select_specs<'a>(
    all_specs: &'a [KnownCacheSpec],
    options: &CacheScanOptions,
) -> (Vec<&'a KnownCacheSpec>, Vec<String>) {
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

    let selected = all_specs
        .iter()
        .filter(|spec| {
            filter_set
                .as_ref()
                .is_none_or(|allowed| allowed.contains(&spec.id.to_ascii_lowercase()))
        })
        .collect();
    (selected, warnings)
}

fn target_bytes(targets: &[CacheTargetSummary], tier: CacheSafetyTier) -> f64 {
    targets
        .iter()
        .filter(|target| target.tier == tier)
        .map(|target| target.total_bytes)
        .sum()
}

/// Bytes that deleting the stale or active artifacts frees. Hard-linked storage is left out.
fn artifact_bytes(artifacts: &[ProjectArtifactSummary], stale: bool) -> f64 {
    artifacts
        .iter()
        .filter(|artifact| artifact.is_stale == stale && !artifact.shared_storage)
        .map(|artifact| artifact.total_bytes)
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancelling_reaches_only_the_requested_scan_until_its_ticket_is_dropped() {
        let scans = Arc::new(ActiveScans::default());
        let stopping = Arc::default();
        let first = scans.register("first", &stopping);
        let second = scans.register("second", &stopping);

        scans.cancel("unknown");
        scans.cancel("first");
        assert!(first.cancel.is_cancelled());
        assert!(!second.cancel.is_cancelled());

        drop(first);
        assert_eq!(scans.lock().len(), 1);
        drop(second);
        assert!(scans.lock().is_empty());
    }
}
