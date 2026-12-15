use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, RwLock};

use jiff::Timestamp;

use crate::core::audit::{AuditEntry, AuditOutcome, UndoAction};
use crate::core::config::HygieneConfig;
use crate::core::error::{AppError, ErrorCode};
use crate::core::module::{Module, ModuleContext, ModuleHealth, ModuleId, ModuleLifecycle};
use crate::core::platform::hygiene::{
    HygienePlatform, StartupProcessReader, Win32HygienePlatform, Win32StartupProcessReader,
};

pub mod artifacts;
pub mod boot_tax;
pub mod cache;
pub mod path_guard;
pub mod radar;
pub mod startup;
pub mod types;

use crate::modules::hygiene::types::{
    CacheScanOptions, CacheScanReport, CleanCachesResult, DriveStorageOverview,
    StartupBootTaxSnapshot, StartupEntry, StartupSnapshot,
};

const ZONE1_LOCAL_APPDATA_DENIED_SUBDIRS: &[&str] = &[
    "Programs",
    "Packages",
    "Microsoft",
    "Temp",
    "ElevatedDiagnostics",
    "PlaceholderTileLogoFolder",
    "ConnectedDevicesPlatform",
    "Comms",
    "Publishers",
];

fn has_parent_traversal(path: &Path) -> bool {
    path.components()
        .any(|component| matches!(component, Component::ParentDir))
}

fn non_reparse_existing_dir(path: &Path) -> Option<PathBuf> {
    if path.as_os_str().is_empty()
        || path_guard::is_unc_path(path)
        || path_guard::is_drive_relative(path)
    {
        return None;
    }
    let clean: PathBuf = path.components().collect();
    let meta = fs::symlink_metadata(&clean).ok()?;
    if path_guard::metadata_is_cloud_or_reparse(&meta) || !meta.is_dir() {
        return None;
    }
    let canon = fs::canonicalize(&clean).ok()?;
    if path_guard::is_unc_path(&canon) || !canon.is_dir() {
        return None;
    }
    Some(canon)
}

fn canonicalize_non_reparse_candidate(candidate: &Path) -> Option<PathBuf> {
    if candidate.as_os_str().is_empty()
        || path_guard::is_unc_path(candidate)
        || path_guard::is_drive_relative(candidate)
        || has_parent_traversal(candidate)
    {
        return None;
    }
    let clean: PathBuf = candidate.components().collect();
    let meta = fs::symlink_metadata(&clean).ok()?;
    if path_guard::metadata_is_cloud_or_reparse(&meta) {
        return None;
    }
    let canon = fs::canonicalize(&clean).ok()?;
    if path_guard::is_unc_path(&canon) {
        return None;
    }
    Some(canon)
}

fn relative_normal_components_under(
    canon_candidate: &Path,
    canon_base: &Path,
) -> Option<Vec<std::ffi::OsString>> {
    if !path_guard::path_is_same_or_under_comparable(canon_candidate, canon_base)
        || path_guard::paths_equal_comparable(canon_candidate, canon_base)
    {
        return None;
    }

    let base_count = canon_base
        .components()
        .filter(|c| !matches!(c, Component::CurDir))
        .count();
    let mut rel = Vec::new();
    for comp in canon_candidate
        .components()
        .filter(|c| !matches!(c, Component::CurDir))
        .skip(base_count)
    {
        match comp {
            Component::Normal(seg) => rel.push(seg.to_os_string()),
            _ => return None,
        }
    }

    if rel.is_empty() { None } else { Some(rel) }
}

fn validate_lazy_zone3_dotfile(
    candidate: &Path,
    canon_candidate: &Path,
    user_profile: &Path,
) -> Option<PathBuf> {
    let canon_profile = non_reparse_existing_dir(user_profile)?;
    let rel = relative_normal_components_under(canon_candidate, &canon_profile)?;
    let first = rel.first()?;
    let first_str = first.to_string_lossy();
    if !first_str.starts_with('.') || first_str == "." || first_str == ".." {
        return None;
    }

    let dot_dir = canon_profile.join(first);
    let canon_dot_dir = non_reparse_existing_dir(&dot_dir)?;

    let validated =
        path_guard::validate_reveal_path_in_scope(candidate, &[canon_dot_dir], &[]).ok()?;
    let _ = path_guard::validate_reveal_path_in_scope(candidate, &[canon_profile], &[]).ok()?;
    Some(validated)
}

fn validate_lazy_wsl_local_state(
    candidate: &Path,
    canon_candidate: &Path,
    packages_dir: &Path,
) -> Option<PathBuf> {
    let canon_packages = non_reparse_existing_dir(packages_dir)?;
    let rel = relative_normal_components_under(canon_candidate, &canon_packages)?;
    if rel.len() < 2 {
        return None;
    }
    if !rel[1].to_string_lossy().eq_ignore_ascii_case("LocalState") {
        return None;
    }

    let pkg_dir = canon_packages.join(&rel[0]);
    let canon_pkg_dir = non_reparse_existing_dir(&pkg_dir)?;
    let local_state_dir = canon_pkg_dir.join(&rel[1]);
    let canon_local_state = non_reparse_existing_dir(&local_state_dir)?;

    let validated =
        path_guard::validate_reveal_path_in_scope(candidate, &[canon_local_state], &[]).ok()?;
    let _ = path_guard::validate_reveal_path_in_scope(candidate, &[canon_packages], &[]).ok()?;
    Some(validated)
}

pub struct HygieneModule {
    lifecycle: ModuleLifecycle,
    op_gate: RwLock<()>,
    scan_lock: Mutex<()>,
    platform: Arc<dyn HygienePlatform>,
    process_reader: Arc<dyn StartupProcessReader>,
    config: RwLock<HygieneConfig>,
    data_dir: PathBuf,
    startup_lock: Mutex<()>,
}

impl HygieneModule {
    pub fn with_config(config: HygieneConfig, data_dir: PathBuf) -> Self {
        Self::with_platform(Arc::new(Win32HygienePlatform::new()), config, data_dir)
    }

    pub fn with_platform(
        platform: Arc<dyn HygienePlatform>,
        config: HygieneConfig,
        data_dir: PathBuf,
    ) -> Self {
        Self::with_platform_and_process_reader(
            platform,
            Arc::new(Win32StartupProcessReader::new()),
            config,
            data_dir,
        )
    }

    pub fn with_platform_and_process_reader(
        platform: Arc<dyn HygienePlatform>,
        process_reader: Arc<dyn StartupProcessReader>,
        config: HygieneConfig,
        data_dir: PathBuf,
    ) -> Self {
        Self {
            lifecycle: ModuleLifecycle::new(),
            op_gate: RwLock::new(()),
            scan_lock: Mutex::new(()),
            platform,
            process_reader,
            config: RwLock::new(config.sanitized()),
            data_dir,
            startup_lock: Mutex::new(()),
        }
    }

    pub fn update_config(&self, next: HygieneConfig) -> HygieneConfig {
        let sanitized = next.sanitized();
        if let Ok(mut guard) = self.config.write() {
            *guard = sanitized.clone();
        }
        sanitized
    }

    fn current_config(&self) -> Result<HygieneConfig, AppError> {
        self.config
            .read()
            .map_err(|_| AppError::internal(ErrorCode::Internal, "Hygiene config lock poisoned"))
            .map(|guard| guard.clone())
    }

    pub fn storage_overview(&self) -> Result<DriveStorageOverview, AppError> {
        let _op = self.read_op_gate();
        self.lifecycle.ensure_active("Hygiene")?;
        self.platform.storage_overview()
    }

    pub fn scan_caches(&self, options: CacheScanOptions) -> Result<CacheScanReport, AppError> {
        let _scan = self.lock_scan();
        let _op = self.read_op_gate();
        self.lifecycle.ensure_active("Hygiene")?;
        let cfg = self.current_config()?;

        let all_specs = self
            .platform
            .resolve_known_cache_targets(cfg.temp_min_age_hours);
        let (space_radar, radar_warnings) = if options.include_space_radar {
            radar::scan_space_radar(self.platform.as_ref(), &cfg, &all_specs)
        } else {
            (Vec::new(), Vec::new())
        };
        let storage_overview = self.platform.storage_overview().ok();

        Ok(cache::scan_caches(
            self.platform.as_ref(),
            &cfg,
            &all_specs,
            &options,
            space_radar,
            radar_warnings,
            storage_overview,
        ))
    }

    pub fn reveal_path(&self, raw_path: &str) -> Result<(), AppError> {
        let _op = self.read_op_gate();
        self.lifecycle.ensure_active("Hygiene")?;
        if raw_path.trim().is_empty() {
            return Err(AppError::user(
                ErrorCode::PathNotAllowed,
                "Refused reveal target: path is empty.",
            ));
        }

        let candidate = Path::new(raw_path);
        let cfg = self.current_config()?;
        let all_specs = self
            .platform
            .resolve_known_cache_targets(cfg.temp_min_age_hours);
        let env = self.platform.resolve_radar_env_roots();

        // Tier A: explicit Hygiene roots (`denied_subtrees = &[]`).
        let mut tier_a_roots: Vec<PathBuf> = Vec::new();
        for spec in &all_specs {
            tier_a_roots.push(spec.display_path.clone());
            tier_a_roots.extend(spec.roots.iter().cloned());
        }

        for raw_root in cfg
            .project_scan_roots
            .iter()
            .chain(cfg.radar_extra_roots.iter())
        {
            let trimmed = raw_root.trim();
            if trimmed.is_empty() {
                continue;
            }
            let root_path = Path::new(trimmed);
            if path_guard::is_unc_path(root_path) || has_parent_traversal(root_path) {
                continue;
            }
            if let Ok(canon_root) = path_guard::validate_allowlisted_root(root_path) {
                tier_a_roots.push(canon_root);
            }
        }

        for extra_root in [
            env.pnpm_store.as_ref(),
            env.local_pnpm_store_fallback.as_ref(),
            env.docker_wsl.as_ref(),
            env.downloads.as_ref(),
        ]
        .into_iter()
        .flatten()
        {
            tier_a_roots.push(extra_root.clone());
        }

        if let Ok(canonical) =
            path_guard::validate_reveal_path_in_scope(candidate, &tier_a_roots, &[])
        {
            return self.platform.reveal_path_in_explorer(&canonical);
        }

        // Tier B, Zone 1: `%LOCALAPPDATA%` outside protected/system subdirs.
        if let Some(ref local_appdata) = env.local_appdata {
            let denied: Vec<PathBuf> = ZONE1_LOCAL_APPDATA_DENIED_SUBDIRS
                .iter()
                .map(|child| local_appdata.join(child))
                .collect();
            if let Ok(canonical) = path_guard::validate_reveal_path_in_scope(
                candidate,
                std::slice::from_ref(local_appdata),
                &denied,
            ) {
                return self.platform.reveal_path_in_explorer(&canonical);
            }
        }

        // Tier B, Zone 2: `%APPDATA%` outside `%APPDATA%\Microsoft`.
        if let Some(ref appdata) = env.appdata {
            let denied = [appdata.join("Microsoft")];
            if let Ok(canonical) = path_guard::validate_reveal_path_in_scope(
                candidate,
                std::slice::from_ref(appdata),
                &denied,
            ) {
                return self.platform.reveal_path_in_explorer(&canonical);
            }
        }

        // Tier B, Lazy Zone 3 (`%USERPROFILE%\.<dotfile>`) & Lazy WSL (`Packages\<pkg>\LocalState`),
        // without enumerating `%USERPROFILE%` or `Packages`.
        if let Some(canon_candidate) = canonicalize_non_reparse_candidate(candidate) {
            if let Some(ref user_profile) = env.user_profile
                && let Some(canonical) =
                    validate_lazy_zone3_dotfile(candidate, &canon_candidate, user_profile)
            {
                return self.platform.reveal_path_in_explorer(&canonical);
            }

            if let Some(ref packages_dir) = env.packages_dir
                && let Some(canonical) =
                    validate_lazy_wsl_local_state(candidate, &canon_candidate, packages_dir)
            {
                return self.platform.reveal_path_in_explorer(&canonical);
            }
        }

        Err(AppError::user(
            ErrorCode::PathNotAllowed,
            format!(
                "Refused reveal target '{}': path is outside allowed Hygiene scope.",
                candidate.display()
            ),
        ))
    }

    pub fn open_recycle_bin(&self) -> Result<(), AppError> {
        let _op = self.read_op_gate();
        self.lifecycle.ensure_active("Hygiene")?;
        self.platform.open_recycle_bin()
    }

    pub fn clean_caches(
        &self,
        target_ids: Vec<String>,
        artifact_paths: Vec<String>,
        permanent: bool,
    ) -> Result<CleanCachesResult, AppError> {
        let target_summary = format!(
            "{} cache(s), {} project folder(s)",
            target_ids.len(),
            artifact_paths.len()
        );

        let (ctx, outcome) = {
            let _op = self.read_op_gate();
            let ctx = self.lifecycle.ensure_active("Hygiene")?;
            let cfg = self.current_config()?;
            let outcome = cache::clean_caches(
                self.platform.as_ref(),
                &cfg,
                &target_ids,
                &artifact_paths,
                permanent,
            );
            (ctx, outcome)
        };

        match outcome {
            Ok(result) => {
                let outcome = if result.failed_count > 0 && result.deleted_count == 0 {
                    AuditOutcome::Failed
                } else {
                    AuditOutcome::Success
                };
                let mut entry = AuditEntry::new(
                    "hygiene",
                    if permanent {
                        "cache.clean_permanent"
                    } else {
                        "cache.clean_recycle_bin"
                    },
                    format!(
                        "{target_summary} ({} removed, {} locked skipped)",
                        result.deleted_count, result.skipped_locked_count
                    ),
                    false,
                    outcome,
                );
                if !permanent && result.deleted_count > 0 {
                    entry = entry.with_undo_hint("Restore deleted items from Windows Recycle Bin");
                }
                if result.skipped_locked_count > 0 || result.failed_count > 0 {
                    entry = entry.with_error_code(ErrorCode::CleanupPartial);
                }
                ctx.record_audit(entry);
                Ok(result)
            }
            Err(err) => {
                ctx.record_audit(
                    AuditEntry::new(
                        "hygiene",
                        "cache.clean",
                        target_summary,
                        false,
                        AuditOutcome::Failed,
                    )
                    .with_error_code(err.code),
                );
                Err(err)
            }
        }
    }

    pub fn list_startup_entries(&self) -> Result<StartupSnapshot, AppError> {
        let (ctx, snapshot) = {
            let _op = self.read_op_gate();
            let _guard = self.lock_startup();
            let ctx = self.lifecycle.ensure_active("Hygiene")?;
            let snapshot = startup::list_startup_entries(self.platform.as_ref(), &self.data_dir)?;
            (ctx, snapshot)
        };

        if snapshot.migrated_legacy_count > 0 {
            ctx.record_audit(AuditEntry::new(
                "hygiene",
                "startup.migrate_approved",
                format!("{} legacy startup entries", snapshot.migrated_legacy_count),
                false,
                AuditOutcome::Success,
            ));
        }

        Ok(snapshot)
    }

    pub fn get_startup_boot_tax(&self) -> Result<StartupBootTaxSnapshot, AppError> {
        let _op = self.read_op_gate();
        let hints = {
            let _guard = self.lock_startup();
            self.lifecycle.ensure_active("Hygiene")?;
            startup::collect_startup_match_hints(self.platform.as_ref())?
        };

        // Keep `op_gate` read guard across `sample_processes()` so `stop()` cannot reset
        // `process_reader` before this call completes and leave stale cache entries behind.
        let batch = self.process_reader.sample_processes()?;
        Ok(boot_tax::compute_startup_boot_tax(
            &hints,
            &batch,
            Timestamp::now().to_string(),
        ))
    }

    pub fn open_windows_startup_settings(&self) -> Result<(), AppError> {
        let _op = self.read_op_gate();
        self.lifecycle.ensure_active("Hygiene")?;
        self.platform.open_startup_settings()
    }

    pub fn set_startup_entry_enabled(
        &self,
        entry_id: &str,
        enabled: bool,
    ) -> Result<StartupEntry, AppError> {
        self.set_startup_entry_enabled_inner(entry_id, enabled, true)
    }

    pub fn set_startup_entry_enabled_for_undo(
        &self,
        entry_id: &str,
        enabled: bool,
    ) -> Result<StartupEntry, AppError> {
        self.set_startup_entry_enabled_inner(entry_id, enabled, false)
    }

    fn set_startup_entry_enabled_inner(
        &self,
        entry_id: &str,
        enabled: bool,
        record_audit: bool,
    ) -> Result<StartupEntry, AppError> {
        let action = if enabled {
            "startup.restore"
        } else {
            "startup.disable"
        };

        let (ctx, outcome) = {
            let _op = self.read_op_gate();
            let _guard = self.lock_startup();
            let ctx = self.lifecycle.ensure_active("Hygiene")?;
            let outcome = startup::set_startup_entry_enabled_with_migration(
                self.platform.as_ref(),
                &self.data_dir,
                entry_id,
                enabled,
            );
            (ctx, outcome)
        };

        match outcome {
            Ok((updated, migrated_count)) => {
                if migrated_count > 0 {
                    ctx.record_audit(AuditEntry::new(
                        "hygiene",
                        "startup.migrate_approved",
                        format!("{migrated_count} legacy startup entries"),
                        false,
                        AuditOutcome::Success,
                    ));
                }
                if record_audit {
                    let hint = if enabled {
                        format!("Disable '{}' in Hygiene -> Startup Manager", updated.name)
                    } else {
                        format!("Restore '{}' in Hygiene -> Startup Manager", updated.name)
                    };
                    ctx.record_audit(
                        AuditEntry::new(
                            "hygiene",
                            action,
                            updated.name.clone(),
                            false,
                            AuditOutcome::Success,
                        )
                        .with_undo_hint(hint)
                        .with_undo_action(UndoAction::SetStartupEnabled {
                            entry_id: updated.id.clone(),
                            entry_name: updated.name.clone(),
                            enabled: !enabled,
                        }),
                    );
                }
                Ok(updated)
            }
            Err(err) => {
                if record_audit {
                    ctx.record_audit(
                        AuditEntry::new("hygiene", action, entry_id, false, AuditOutcome::Failed)
                            .with_error_code(err.code),
                    );
                }
                Err(err)
            }
        }
    }

    fn read_op_gate(&self) -> std::sync::RwLockReadGuard<'_, ()> {
        self.op_gate.read().unwrap_or_else(|poisoned| {
            tracing::error!("Hygiene op_gate poisoned; recovering");
            poisoned.into_inner()
        })
    }

    fn write_op_gate(&self) -> std::sync::RwLockWriteGuard<'_, ()> {
        self.op_gate.write().unwrap_or_else(|poisoned| {
            tracing::error!("Hygiene op_gate poisoned; recovering");
            poisoned.into_inner()
        })
    }

    fn lock_scan(&self) -> MutexGuard<'_, ()> {
        self.scan_lock.lock().unwrap_or_else(|poisoned| {
            tracing::error!("Hygiene scan lock poisoned; recovering");
            poisoned.into_inner()
        })
    }

    fn lock_startup(&self) -> MutexGuard<'_, ()> {
        self.startup_lock.lock().unwrap_or_else(|poisoned| {
            tracing::error!("Hygiene startup lock poisoned; recovering");
            poisoned.into_inner()
        })
    }
}

impl Module for HygieneModule {
    fn id(&self) -> ModuleId {
        ModuleId::Hygiene
    }

    fn start(&self, ctx: &ModuleContext) -> Result<(), AppError> {
        let _op = self.write_op_gate();
        let _guard = self.lock_startup();
        self.lifecycle.start(ctx);
        Ok(())
    }

    fn stop(&self) -> Result<(), AppError> {
        let _op = self.write_op_gate();
        let _guard = self.lock_startup();
        self.lifecycle.stop();
        self.process_reader.reset();
        Ok(())
    }

    fn health(&self) -> ModuleHealth {
        if self.lifecycle.is_active() {
            ModuleHealth::Running
        } else {
            ModuleHealth::Disabled
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::fs;
    use std::path::Path;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use tempfile::TempDir;

    use crate::core::audit::AuditLog;
    use crate::core::event_bus::EventBus;
    use crate::core::platform::hygiene::{
        DeleteStatus, KnownCacheSpec, RadarEnvRoots, RawRegistryStartupEntry, RawStartupProcess,
        RawStartupProcessBatch, StartupApprovedScope, StartupFolders, StartupProcessReader,
    };
    use crate::modules::hygiene::types::{
        CacheCategory, CacheSafetyTier, DriveStorageOverview, StartupSource,
    };

    use super::*;

    struct MockHygienePlatform {
        caches: Vec<KnownCacheSpec>,
        locked_name: Option<String>,
        recycle_calls: Mutex<Vec<Vec<PathBuf>>>,
        permanent_calls: Mutex<Vec<PathBuf>>,
        hkcu_entries: Mutex<Vec<(String, String, bool)>>,
        hklm_entries: Vec<(String, String)>,
        user_startup_dir: Option<PathBuf>,
        common_startup_dir: Option<PathBuf>,
        storage_overview_result: Option<Result<DriveStorageOverview, AppError>>,
        radar_env_roots: RadarEnvRoots,
        resolve_target_calls: AtomicUsize,
        resolve_delay_ms: u64,
        active_resolve_scans: AtomicUsize,
        peak_resolve_scans: AtomicUsize,
        revealed_paths: Mutex<Vec<PathBuf>>,
        open_recycle_bin_calls: AtomicUsize,
        open_startup_settings_calls: AtomicUsize,
        approved: Mutex<HashMap<StartupApprovedScope, HashMap<String, Vec<u8>>>>,
    }

    impl MockHygienePlatform {
        fn empty() -> Self {
            Self {
                caches: Vec::new(),
                locked_name: None,
                recycle_calls: Mutex::new(Vec::new()),
                permanent_calls: Mutex::new(Vec::new()),
                hkcu_entries: Mutex::new(Vec::new()),
                hklm_entries: Vec::new(),
                user_startup_dir: None,
                common_startup_dir: None,
                storage_overview_result: None,
                radar_env_roots: RadarEnvRoots::default(),
                resolve_target_calls: AtomicUsize::new(0),
                resolve_delay_ms: 0,
                active_resolve_scans: AtomicUsize::new(0),
                peak_resolve_scans: AtomicUsize::new(0),
                revealed_paths: Mutex::new(Vec::new()),
                open_recycle_bin_calls: AtomicUsize::new(0),
                open_startup_settings_calls: AtomicUsize::new(0),
                approved: Mutex::new(HashMap::new()),
            }
        }
    }

    impl HygienePlatform for MockHygienePlatform {
        fn resolve_known_cache_targets(&self, _temp_min_age_hours: u32) -> Vec<KnownCacheSpec> {
            self.resolve_target_calls.fetch_add(1, Ordering::SeqCst);
            let active = self.active_resolve_scans.fetch_add(1, Ordering::SeqCst) + 1;
            self.peak_resolve_scans.fetch_max(active, Ordering::SeqCst);
            if self.resolve_delay_ms > 0 {
                std::thread::sleep(std::time::Duration::from_millis(self.resolve_delay_ms));
            }
            self.active_resolve_scans.fetch_sub(1, Ordering::SeqCst);
            self.caches.clone()
        }

        fn delete_to_recycle_bin(&self, path: &Path) -> DeleteStatus {
            self.delete_batch_to_recycle_bin(&[path.to_path_buf()])
                .into_iter()
                .next()
                .unwrap_or_else(|| DeleteStatus::Failed("empty batch".to_string()))
        }

        fn delete_batch_to_recycle_bin(&self, paths: &[PathBuf]) -> Vec<DeleteStatus> {
            self.recycle_calls.lock().unwrap().push(paths.to_vec());
            paths
                .iter()
                .map(|path| {
                    if let Some(ref locked) = self.locked_name
                        && path.file_name().and_then(|n| n.to_str()) == Some(locked.as_str())
                    {
                        return DeleteStatus::Locked("Simulated sharing violation".to_string());
                    }
                    let res = if path.is_dir() {
                        fs::remove_dir_all(path)
                    } else {
                        fs::remove_file(path)
                    };
                    match res {
                        Ok(()) => DeleteStatus::Deleted,
                        Err(e) => DeleteStatus::Failed(e.to_string()),
                    }
                })
                .collect()
        }

        fn delete_permanently(&self, path: &Path) -> DeleteStatus {
            self.permanent_calls
                .lock()
                .unwrap()
                .push(path.to_path_buf());
            let res = if path.is_dir() {
                fs::remove_dir_all(path)
            } else {
                fs::remove_file(path)
            };
            match res {
                Ok(()) => DeleteStatus::Deleted,
                Err(e) => DeleteStatus::Failed(e.to_string()),
            }
        }

        fn list_registry_run_entries(&self) -> Result<Vec<RawRegistryStartupEntry>, AppError> {
            let mut out = Vec::new();
            for (name, cmd, expand_env) in self.hkcu_entries.lock().unwrap().iter() {
                out.push(RawRegistryStartupEntry {
                    source: StartupSource::HkcuRun,
                    name: name.clone(),
                    command: cmd.clone(),
                    location: r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run".to_string(),
                    expand_env: *expand_env,
                });
            }
            for (name, cmd) in &self.hklm_entries {
                out.push(RawRegistryStartupEntry {
                    source: StartupSource::HklmRun,
                    name: name.clone(),
                    command: cmd.clone(),
                    location: r"HKLM\Software\Microsoft\Windows\CurrentVersion\Run".to_string(),
                    expand_env: false,
                });
            }
            Ok(out)
        }

        fn set_hkcu_run_value(
            &self,
            name: &str,
            command: &str,
            expand_env: bool,
        ) -> Result<(), AppError> {
            let mut list = self.hkcu_entries.lock().unwrap();
            list.retain(|(n, _, _)| !n.eq_ignore_ascii_case(name));
            list.push((name.to_string(), command.to_string(), expand_env));
            Ok(())
        }

        fn delete_hkcu_run_value(&self, name: &str) -> Result<(), AppError> {
            let mut list = self.hkcu_entries.lock().unwrap();
            list.retain(|(n, _, _)| !n.eq_ignore_ascii_case(name));
            Ok(())
        }

        fn startup_folders(&self) -> StartupFolders {
            StartupFolders {
                user_folder: self.user_startup_dir.clone(),
                common_folder: self.common_startup_dir.clone(),
            }
        }

        fn storage_overview(&self) -> Result<DriveStorageOverview, AppError> {
            self.storage_overview_result
                .clone()
                .unwrap_or_else(|| Err(AppError::unavailable("Mock storage overview unavailable.")))
        }

        fn resolve_radar_env_roots(&self) -> RadarEnvRoots {
            self.radar_env_roots.clone()
        }

        fn reveal_path_in_explorer(&self, canonical_path: &Path) -> Result<(), AppError> {
            self.revealed_paths
                .lock()
                .unwrap()
                .push(canonical_path.to_path_buf());
            Ok(())
        }

        fn open_recycle_bin(&self) -> Result<(), AppError> {
            self.open_recycle_bin_calls.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }

        fn open_startup_settings(&self) -> Result<(), AppError> {
            self.open_startup_settings_calls
                .fetch_add(1, Ordering::SeqCst);
            Ok(())
        }

        fn read_startup_approved(
            &self,
            scope: StartupApprovedScope,
        ) -> Result<HashMap<String, Vec<u8>>, AppError> {
            Ok(self
                .approved
                .lock()
                .unwrap()
                .get(&scope)
                .cloned()
                .unwrap_or_default())
        }

        fn write_hkcu_startup_approved(
            &self,
            scope: StartupApprovedScope,
            value_name: &str,
            bytes: &[u8],
        ) -> Result<(), AppError> {
            self.approved
                .lock()
                .unwrap()
                .entry(scope)
                .or_default()
                .insert(value_name.to_ascii_lowercase(), bytes.to_vec());
            Ok(())
        }

        fn delete_hkcu_startup_approved(
            &self,
            scope: StartupApprovedScope,
            value_name: &str,
        ) -> Result<(), AppError> {
            if let Some(map) = self.approved.lock().unwrap().get_mut(&scope) {
                map.remove(&value_name.to_ascii_lowercase());
            }
            Ok(())
        }
    }

    fn start_hygiene(
        platform: Arc<MockHygienePlatform>,
        cfg: HygieneConfig,
        data_dir: &Path,
    ) -> (HygieneModule, Arc<AuditLog>) {
        let audit_log = Arc::new(AuditLog::new(data_dir.join("audit.jsonl")));
        let ctx = ModuleContext {
            event_bus: EventBus::default(),
            audit_log: Arc::clone(&audit_log),
        };
        let module = HygieneModule::with_platform(platform, cfg, data_dir.to_path_buf());
        module.start(&ctx).unwrap();
        (module, audit_log)
    }

    #[test]
    fn disabled_module_rejects_scan_clean_and_startup_operations() {
        let dir = TempDir::new().unwrap();
        let platform = Arc::new(MockHygienePlatform::empty());
        let module = HygieneModule::with_platform(
            platform,
            HygieneConfig::default(),
            dir.path().to_path_buf(),
        );
        assert_eq!(module.health(), ModuleHealth::Disabled);
        assert_eq!(
            module
                .scan_caches(CacheScanOptions {
                    target_ids: None,
                    include_project_artifacts: false,
                    include_space_radar: false,
                })
                .unwrap_err()
                .code,
            ErrorCode::ModuleDisabled
        );
        assert_eq!(
            module.list_startup_entries().unwrap_err().code,
            ErrorCode::ModuleDisabled
        );
    }

    #[test]
    fn dry_run_scans_without_deleting_and_clean_uses_recycle_bin_tolerating_locked_files() {
        let dir = TempDir::new().unwrap();
        let data_dir = dir.path().join("data");
        let cache_dir = dir.path().join("sandbox-temp");
        fs::create_dir_all(&cache_dir).unwrap();
        fs::write(cache_dir.join("ok.tmp"), vec![1_u8; 512]).unwrap();
        fs::write(cache_dir.join("in-use.lock"), vec![2_u8; 256]).unwrap();

        let platform = Arc::new(MockHygienePlatform {
            caches: vec![KnownCacheSpec {
                id: "windows_temp".to_string(),
                name: "Sandbox Temp".to_string(),
                description: "Test cache".to_string(),
                impact: "Safe to clear.".to_string(),
                tier: CacheSafetyTier::Safe,
                category: CacheCategory::System,
                display_path: cache_dir.clone(),
                roots: vec![cache_dir.clone()],
                min_age_hours: None,
            }],
            locked_name: Some("in-use.lock".to_string()),
            ..MockHygienePlatform::empty()
        });

        let (module, audit_log) =
            start_hygiene(Arc::clone(&platform), HygieneConfig::default(), &data_dir);

        // Dry run measures exact bytes and touches nothing
        let scan = module
            .scan_caches(CacheScanOptions {
                target_ids: None,
                include_project_artifacts: false,
                include_space_radar: false,
            })
            .unwrap();
        assert_eq!(scan.targets.len(), 1);
        assert_eq!(scan.targets[0].file_count, 2);
        assert_eq!(scan.targets[0].total_bytes, 768.0);
        assert!(cache_dir.join("ok.tmp").exists());

        // Clean defaults to Recycle Bin, deletes ok.tmp, skips locked file gracefully
        let result = module
            .clean_caches(vec!["windows_temp".to_string()], vec![], false)
            .unwrap();
        assert!(!result.permanent);
        assert_eq!(result.deleted_count, 1);
        assert_eq!(result.skipped_locked_count, 1);
        assert_eq!(result.failed_count, 0);
        assert_eq!(result.reclaimed_bytes, 512.0);
        let recycle_batches = platform.recycle_calls.lock().unwrap();
        assert_eq!(recycle_batches.len(), 1);
        assert_eq!(recycle_batches[0].len(), 2);
        drop(recycle_batches);
        assert!(platform.permanent_calls.lock().unwrap().is_empty());
        assert!(!cache_dir.join("ok.tmp").exists());
        assert!(cache_dir.join("in-use.lock").exists());

        let entries = audit_log.recent(5).unwrap();
        assert_eq!(entries[0].action, "cache.clean_recycle_bin");
        assert_eq!(entries[0].error_code, Some(ErrorCode::CleanupPartial));
        assert!(
            entries[0]
                .undo_hint
                .as_deref()
                .unwrap()
                .contains("Recycle Bin")
        );
    }

    #[test]
    fn clean_refuses_unlisted_target_and_non_artifact_directory_names() {
        let dir = TempDir::new().unwrap();
        let data_dir = dir.path().join("data");
        let project_root = dir.path().join("projects");
        let app_src = project_root.join("my-app").join("src");
        fs::create_dir_all(&app_src).unwrap();

        let platform = Arc::new(MockHygienePlatform::empty());
        let cfg = HygieneConfig {
            project_scan_roots: vec![project_root.to_string_lossy().into_owned()],
            stale_days: 1,
            ..HygieneConfig::default()
        };
        let (module, _audit) = start_hygiene(platform, cfg, &data_dir);

        let err_id = module
            .clean_caches(vec!["unknown_target".to_string()], vec![], false)
            .unwrap_err();
        assert_eq!(err_id.code, ErrorCode::PathNotAllowed);

        let err_src = module
            .clean_caches(vec![], vec![app_src.to_string_lossy().into_owned()], false)
            .unwrap_err();
        assert_eq!(err_src.code, ErrorCode::PathNotAllowed);
    }

    #[test]
    fn startup_manager_reversibly_disables_and_restores_hkcu_and_folder_while_blocking_hklm() {
        let dir = TempDir::new().unwrap();
        let data_dir = dir.path().join("data");
        let user_startup = dir.path().join("user-startup");
        fs::create_dir_all(&user_startup).unwrap();
        let shortcut = user_startup.join("MyTool.lnk");
        fs::write(&shortcut, b"shortcut-bytes").unwrap();

        let platform = Arc::new(MockHygienePlatform {
            hkcu_entries: Mutex::new(vec![(
                "DevHelper".to_string(),
                r#""%LOCALAPPDATA%\Tools\DevHelper.exe" --tray"#.to_string(),
                true,
            )]),
            hklm_entries: vec![(
                "SecurityHealth".to_string(),
                r"C:\Windows\System32\SecurityHealthSystray.exe".to_string(),
            )],
            user_startup_dir: Some(user_startup.clone()),
            ..MockHygienePlatform::empty()
        });

        let (module, audit_log) =
            start_hygiene(Arc::clone(&platform), HygieneConfig::default(), &data_dir);

        let initial = module.list_startup_entries().unwrap();
        assert_eq!(initial.entries.len(), 3);
        assert_eq!(initial.read_only_count, 1);

        // HKLM entry is read-only and returns PermissionDenied
        let hklm_id = startup::make_entry_id(StartupSource::HklmRun, "SecurityHealth");
        let perm_err = module
            .set_startup_entry_enabled(&hklm_id, false)
            .unwrap_err();
        assert_eq!(perm_err.code, ErrorCode::PermissionDenied);

        // Disable then restore HKCU entry via StartupApproved (Run value remains intact)
        let hkcu_id = startup::make_entry_id(StartupSource::HkcuRun, "DevHelper");
        let disabled = module.set_startup_entry_enabled(&hkcu_id, false).unwrap();
        assert!(!disabled.enabled);
        assert_eq!(platform.hkcu_entries.lock().unwrap().len(), 1);

        // Still appears in snapshot as disabled!
        let mid = module.list_startup_entries().unwrap();
        let mid_hkcu = mid.entries.iter().find(|e| e.id == hkcu_id).unwrap();
        assert!(!mid_hkcu.enabled);

        let restored = module.set_startup_entry_enabled(&hkcu_id, true).unwrap();
        assert!(restored.enabled);
        let restored_reg = platform.hkcu_entries.lock().unwrap()[0].clone();
        assert_eq!(
            restored_reg.1,
            r#""%LOCALAPPDATA%\Tools\DevHelper.exe" --tray"#
        );
        assert!(
            restored_reg.2,
            "REG_EXPAND_SZ expand_env flag must be preserved across disable/restore"
        );

        // Disable then restore User Startup folder shortcut via StartupApproved (file stays in place)
        let folder_id = startup::make_entry_id(StartupSource::UserStartupFolder, "MyTool.lnk");
        let disabled_shortcut = module.set_startup_entry_enabled(&folder_id, false).unwrap();
        assert!(!disabled_shortcut.enabled);
        assert!(shortcut.exists());

        let restored_shortcut = module.set_startup_entry_enabled(&folder_id, true).unwrap();
        assert!(restored_shortcut.enabled);
        assert!(shortcut.exists());
        assert_eq!(fs::read(&shortcut).unwrap(), b"shortcut-bytes");

        let entries = audit_log.recent(10).unwrap();
        assert_eq!(entries.len(), 5);
        assert_eq!(entries[0].action, "startup.restore");
    }

    #[test]
    fn concurrent_startup_mutations_are_serialized_without_losing_backup_entries() {
        use std::sync::Barrier;
        use std::thread;

        let dir = TempDir::new().unwrap();
        let data_dir = dir.path().join("data");
        let platform = Arc::new(MockHygienePlatform {
            hkcu_entries: Mutex::new(
                (0..6_u32)
                    .map(|idx| {
                        (
                            format!("App{idx}"),
                            format!(r"C:\Apps\App{idx}.exe"),
                            idx % 2 == 0,
                        )
                    })
                    .collect(),
            ),
            ..MockHygienePlatform::empty()
        });

        let (module, audit_log) =
            start_hygiene(Arc::clone(&platform), HygieneConfig::default(), &data_dir);
        let module = Arc::new(module);
        let barrier = Arc::new(Barrier::new(6));

        let handles: Vec<_> = (0..6_u32)
            .map(|idx| {
                let module = Arc::clone(&module);
                let barrier = Arc::clone(&barrier);
                thread::spawn(move || {
                    let id = startup::make_entry_id(StartupSource::HkcuRun, &format!("App{idx}"));
                    barrier.wait();
                    module.set_startup_entry_enabled(&id, false).unwrap();
                })
            })
            .collect();

        for handle in handles {
            handle.join().unwrap();
        }

        let snapshot = module.list_startup_entries().unwrap();
        assert_eq!(snapshot.entries.len(), 6);
        assert!(
            snapshot.entries.iter().all(|e| !e.enabled),
            "all 6 concurrently disabled entries must survive in startup-backup.json"
        );
        assert_eq!(audit_log.recent(10).unwrap().len(), 6);
    }

    #[test]
    fn stop_serializes_with_in_flight_startup_mutation_and_rejects_post_stop_mutations() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::mpsc;
        use std::thread;
        use std::time::Duration;

        struct BlockingDeletePlatform {
            hkcu_entries: Mutex<Vec<(String, String, bool)>>,
            approved: Mutex<HashMap<StartupApprovedScope, HashMap<String, Vec<u8>>>>,
            entered_tx: Mutex<Option<mpsc::Sender<()>>>,
            release_rx: Mutex<Option<mpsc::Receiver<()>>>,
            mutation_calls: AtomicUsize,
        }

        impl HygienePlatform for BlockingDeletePlatform {
            fn resolve_known_cache_targets(&self, _temp_min_age_hours: u32) -> Vec<KnownCacheSpec> {
                Vec::new()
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
                Ok(self
                    .hkcu_entries
                    .lock()
                    .unwrap()
                    .iter()
                    .map(|(name, cmd, expand_env)| RawRegistryStartupEntry {
                        source: StartupSource::HkcuRun,
                        name: name.clone(),
                        command: cmd.clone(),
                        location: r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run".to_string(),
                        expand_env: *expand_env,
                    })
                    .collect())
            }
            fn set_hkcu_run_value(
                &self,
                name: &str,
                command: &str,
                expand_env: bool,
            ) -> Result<(), AppError> {
                self.mutation_calls.fetch_add(1, Ordering::SeqCst);
                let mut list = self.hkcu_entries.lock().unwrap();
                list.retain(|(n, _, _)| !n.eq_ignore_ascii_case(name));
                list.push((name.to_string(), command.to_string(), expand_env));
                Ok(())
            }
            fn delete_hkcu_run_value(&self, name: &str) -> Result<(), AppError> {
                self.mutation_calls.fetch_add(1, Ordering::SeqCst);
                let mut list = self.hkcu_entries.lock().unwrap();
                list.retain(|(n, _, _)| !n.eq_ignore_ascii_case(name));
                Ok(())
            }
            fn read_startup_approved(
                &self,
                scope: StartupApprovedScope,
            ) -> Result<HashMap<String, Vec<u8>>, AppError> {
                Ok(self
                    .approved
                    .lock()
                    .unwrap()
                    .get(&scope)
                    .cloned()
                    .unwrap_or_default())
            }
            fn write_hkcu_startup_approved(
                &self,
                scope: StartupApprovedScope,
                value_name: &str,
                bytes: &[u8],
            ) -> Result<(), AppError> {
                self.mutation_calls.fetch_add(1, Ordering::SeqCst);
                if let Some(tx) = self.entered_tx.lock().unwrap().take() {
                    let _ = tx.send(());
                }
                if let Some(rx) = self.release_rx.lock().unwrap().take() {
                    let _ = rx.recv_timeout(Duration::from_secs(5));
                }
                self.approved
                    .lock()
                    .unwrap()
                    .entry(scope)
                    .or_default()
                    .insert(value_name.to_ascii_lowercase(), bytes.to_vec());
                Ok(())
            }
            fn startup_folders(&self) -> StartupFolders {
                StartupFolders {
                    user_folder: None,
                    common_folder: None,
                }
            }
        }

        let dir = TempDir::new().unwrap();
        let data_dir = dir.path().join("data");
        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let platform = Arc::new(BlockingDeletePlatform {
            hkcu_entries: Mutex::new(vec![(
                "GateApp".to_string(),
                r"C:\Apps\GateApp.exe".to_string(),
                false,
            )]),
            approved: Mutex::new(HashMap::new()),
            entered_tx: Mutex::new(Some(entered_tx)),
            release_rx: Mutex::new(Some(release_rx)),
            mutation_calls: AtomicUsize::new(0),
        });

        let audit_log = Arc::new(AuditLog::new(data_dir.join("audit.jsonl")));
        let ctx = ModuleContext {
            event_bus: EventBus::default(),
            audit_log,
        };
        let module = Arc::new(HygieneModule::with_platform(
            Arc::clone(&platform) as Arc<dyn HygienePlatform>,
            HygieneConfig::default(),
            data_dir,
        ));
        module.start(&ctx).unwrap();

        let id = startup::make_entry_id(StartupSource::HkcuRun, "GateApp");
        let mod_mut = Arc::clone(&module);
        let id_mut = id.clone();
        let mut_handle = thread::spawn(move || mod_mut.set_startup_entry_enabled(&id_mut, false));

        // Wait until the startup mutation holds `startup_lock`.
        entered_rx.recv_timeout(Duration::from_secs(2)).unwrap();

        // Launch `stop()` concurrently; it must block behind `startup_lock` until the in-flight
        // mutation completes.
        let (stop_done_tx, stop_done_rx) = mpsc::channel();
        let mod_stop = Arc::clone(&module);
        let stop_handle = thread::spawn(move || {
            mod_stop.stop().unwrap();
            let _ = stop_done_tx.send(());
        });

        assert!(
            stop_done_rx
                .recv_timeout(Duration::from_millis(40))
                .is_err(),
            "HygieneModule::stop() must wait for in-flight startup mutation holding startup_lock"
        );

        // Release the in-flight mutation and wait for both threads to finish.
        release_tx.send(()).unwrap();
        let updated = mut_handle.join().unwrap().unwrap();
        assert!(!updated.enabled);
        stop_done_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        stop_handle.join().unwrap();

        assert_eq!(module.health(), ModuleHealth::Disabled);
        assert_eq!(platform.mutation_calls.load(Ordering::SeqCst), 1);

        // Post-stop startup read and write calls must reject immediately with ModuleDisabled
        // without touching the platform.
        assert_eq!(
            module.list_startup_entries().unwrap_err().code,
            ErrorCode::ModuleDisabled
        );
        assert_eq!(
            module
                .set_startup_entry_enabled(&id, true)
                .unwrap_err()
                .code,
            ErrorCode::ModuleDisabled
        );
        assert_eq!(platform.mutation_calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn disabled_module_rejects_storage_overview_reveal_path_and_open_recycle_bin() {
        let dir = TempDir::new().unwrap();
        let target_dir = dir.path().join("cache");
        fs::create_dir_all(&target_dir).unwrap();

        let platform = Arc::new(MockHygienePlatform {
            storage_overview_result: Some(Ok(DriveStorageOverview {
                drive_root: r"C:\".to_string(),
                total_bytes: 500_000_000_000.0,
                free_bytes: 125_000_000_000.0,
                used_bytes: 375_000_000_000.0,
                recycle_bin_bytes: 1024.0,
                recycle_bin_items: 2,
                captured_at: "2026-01-01T00:00:00Z".to_string(),
            })),
            ..MockHygienePlatform::empty()
        });

        let module = HygieneModule::with_platform(
            Arc::clone(&platform) as Arc<dyn HygienePlatform>,
            HygieneConfig::default(),
            dir.path().to_path_buf(),
        );
        assert_eq!(module.health(), ModuleHealth::Disabled);

        assert_eq!(
            module.storage_overview().unwrap_err().code,
            ErrorCode::ModuleDisabled
        );
        assert_eq!(
            module
                .reveal_path(&target_dir.to_string_lossy())
                .unwrap_err()
                .code,
            ErrorCode::ModuleDisabled
        );
        assert_eq!(
            module.open_recycle_bin().unwrap_err().code,
            ErrorCode::ModuleDisabled
        );
        assert!(platform.revealed_paths.lock().unwrap().is_empty());
        assert_eq!(platform.open_recycle_bin_calls.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn reveal_path_enforces_hygiene_scope_and_blocks_outside_and_denylisted_paths() {
        let dir = TempDir::new().unwrap();
        let data_dir = dir.path().join("data");

        // Tier A: Known cache target (display_path + roots)
        let cache_display = dir.path().join("app_cache_root");
        let cache_root = cache_display.join("Cache");
        let cache_file = cache_root.join("entry.bin");
        fs::create_dir_all(&cache_root).unwrap();
        fs::write(&cache_file, b"cache-bytes").unwrap();

        // Tier A: Valid config.project_scan_roots and config.radar_extra_roots
        let project_root = dir.path().join("projects");
        let project_file = project_root.join("my-app").join("index.ts");
        fs::create_dir_all(project_file.parent().unwrap()).unwrap();
        fs::write(&project_file, b"export {}").unwrap();

        let radar_extra_root = dir.path().join("extra_root");
        let radar_extra_sub = radar_extra_root.join("large_dir");
        fs::create_dir_all(&radar_extra_sub).unwrap();

        // Tier B: Space Radar zones
        let local_appdata = dir.path().join("local_appdata");
        let custom_local_app = local_appdata.join("CustomApp");
        let denied_local_ms = local_appdata.join("Microsoft").join("Vault");
        let denied_local_programs = local_appdata.join("Programs").join("Editor");
        let wsl_vhdx = local_appdata
            .join("Packages")
            .join("Ubuntu")
            .join("LocalState")
            .join("ext4.vhdx");
        let pkg_settings = local_appdata
            .join("Packages")
            .join("Ubuntu")
            .join("Settings")
            .join("settings.dat");
        // Explicit KnownCacheSpec living under local_appdata\Microsoft must still be allowed by Tier A
        let explicit_edge_cache = local_appdata
            .join("Microsoft")
            .join("Edge")
            .join("User Data")
            .join("Default")
            .join("Cache");
        fs::create_dir_all(&custom_local_app).unwrap();
        fs::create_dir_all(&denied_local_ms).unwrap();
        fs::create_dir_all(&denied_local_programs).unwrap();
        fs::create_dir_all(wsl_vhdx.parent().unwrap()).unwrap();
        fs::write(&wsl_vhdx, b"vhdx-data").unwrap();
        fs::create_dir_all(pkg_settings.parent().unwrap()).unwrap();
        fs::write(&pkg_settings, b"settings").unwrap();
        fs::create_dir_all(&explicit_edge_cache).unwrap();

        let appdata = dir.path().join("appdata");
        let allowed_roaming_app = appdata.join("ToolSuite").join("state.bin");
        let denied_roaming_ms = appdata.join("Microsoft").join("Protect");
        fs::create_dir_all(allowed_roaming_app.parent().unwrap()).unwrap();
        fs::write(&allowed_roaming_app, b"state").unwrap();
        fs::create_dir_all(&denied_roaming_ms).unwrap();

        let user_profile = dir.path().join("profile");
        let dot_sub = user_profile.join(".mytool").join("sub");
        let non_dot = user_profile.join("Notes").join("private.txt");
        fs::create_dir_all(&dot_sub).unwrap();
        fs::create_dir_all(non_dot.parent().unwrap()).unwrap();
        fs::write(&non_dot, b"private").unwrap();

        let outside_sibling = dir.path().join("outside_sibling").join("secret.txt");
        fs::create_dir_all(outside_sibling.parent().unwrap()).unwrap();
        fs::write(&outside_sibling, b"secret").unwrap();

        let forbidden_system_path = std::env::var_os("WINDIR")
            .or_else(|| std::env::var_os("SYSTEMROOT"))
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
            .join("System32");

        let platform = Arc::new(MockHygienePlatform {
            caches: vec![
                KnownCacheSpec {
                    id: "sandbox_cache".to_string(),
                    name: "Sandbox Cache".to_string(),
                    description: "Test cache".to_string(),
                    impact: "Safe to clear.".to_string(),
                    tier: CacheSafetyTier::Safe,
                    category: CacheCategory::System,
                    display_path: cache_display.clone(),
                    roots: vec![cache_root.clone()],
                    min_age_hours: None,
                },
                KnownCacheSpec {
                    id: "edge_cache".to_string(),
                    name: "Edge Cache".to_string(),
                    description: "Edge cache under Microsoft dir".to_string(),
                    impact: "Safe to clear.".to_string(),
                    tier: CacheSafetyTier::Safe,
                    category: CacheCategory::Browser,
                    display_path: explicit_edge_cache.clone(),
                    roots: vec![explicit_edge_cache.clone()],
                    min_age_hours: None,
                },
            ],
            radar_env_roots: RadarEnvRoots {
                local_appdata: Some(local_appdata.clone()),
                appdata: Some(appdata.clone()),
                user_profile: Some(user_profile.clone()),
                packages_dir: Some(local_appdata.join("Packages")),
                ..RadarEnvRoots::default()
            },
            ..MockHygienePlatform::empty()
        });

        let cfg = HygieneConfig {
            project_scan_roots: vec![
                project_root.to_string_lossy().into_owned(),
                forbidden_system_path.to_string_lossy().into_owned(),
            ],
            radar_extra_roots: vec![
                radar_extra_root.to_string_lossy().into_owned(),
                forbidden_system_path.to_string_lossy().into_owned(),
            ],
            ..HygieneConfig::default()
        };

        let (module, _audit) = start_hygiene(Arc::clone(&platform), cfg, &data_dir);

        // Allowed paths across Tier A & Tier B
        let allowed_cases = [
            cache_display.clone(),
            cache_file.clone(),
            explicit_edge_cache.clone(),
            project_file.clone(),
            radar_extra_sub.clone(),
            custom_local_app.clone(),
            allowed_roaming_app.clone(),
            dot_sub.clone(),
            wsl_vhdx.clone(),
        ];
        for allowed in &allowed_cases {
            let before = platform.revealed_paths.lock().unwrap().len();
            module
                .reveal_path(&allowed.to_string_lossy())
                .unwrap_or_else(|err| {
                    panic!(
                        "expected '{}' to be allowed for Explorer reveal, got: {err}",
                        allowed.display()
                    )
                });
            assert_eq!(
                platform.revealed_paths.lock().unwrap().len(),
                before + 1,
                "platform reveal should be invoked for '{}'",
                allowed.display()
            );
        }

        // Rejected paths: empty, outside sibling, denylisted AppData subdirs, non-LocalState
        // Packages subpath, non-dotfile under profile, and forbidden system root smuggled in config
        let count_after_allowed = platform.revealed_paths.lock().unwrap().len();
        let rejected_cases = [
            "".to_string(),
            "   ".to_string(),
            outside_sibling.to_string_lossy().into_owned(),
            denied_local_ms.to_string_lossy().into_owned(),
            denied_local_programs.to_string_lossy().into_owned(),
            denied_roaming_ms.to_string_lossy().into_owned(),
            pkg_settings.to_string_lossy().into_owned(),
            non_dot.to_string_lossy().into_owned(),
            forbidden_system_path.to_string_lossy().into_owned(),
        ];
        for rejected in &rejected_cases {
            let err = module.reveal_path(rejected).unwrap_err();
            assert_eq!(
                err.code,
                ErrorCode::PathNotAllowed,
                "expected PathNotAllowed for '{rejected}', got: {err}"
            );
        }
        assert_eq!(
            platform.revealed_paths.lock().unwrap().len(),
            count_after_allowed,
            "platform.reveal_path_in_explorer must NEVER be invoked for rejected paths"
        );
    }

    #[test]
    fn scan_caches_resolves_specs_once_merges_radar_warnings_and_respects_include_space_radar() {
        let dir = TempDir::new().unwrap();
        let data_dir = dir.path().join("data");
        let cache_dir = dir.path().join("cache");
        let pnpm_store = dir.path().join("pnpm-store");
        fs::create_dir_all(&cache_dir).unwrap();
        fs::create_dir_all(&pnpm_store).unwrap();
        fs::write(cache_dir.join("item.tmp"), vec![1_u8; 256]).unwrap();
        fs::write(pnpm_store.join("pkg.bin"), vec![7_u8; 4096]).unwrap();

        let overview = DriveStorageOverview {
            drive_root: r"C:\".to_string(),
            total_bytes: 1_000_000_000_000.0,
            free_bytes: 250_000_000_000.0,
            used_bytes: 750_000_000_000.0,
            recycle_bin_bytes: 65_536.0,
            recycle_bin_items: 4,
            captured_at: "2026-01-01T00:00:00Z".to_string(),
        };

        let platform = Arc::new(MockHygienePlatform {
            caches: vec![KnownCacheSpec {
                id: "sandbox_cache".to_string(),
                name: "Sandbox Cache".to_string(),
                description: "Test cache".to_string(),
                impact: "Safe to clear.".to_string(),
                tier: CacheSafetyTier::Safe,
                category: CacheCategory::System,
                display_path: cache_dir.clone(),
                roots: vec![cache_dir.clone()],
                min_age_hours: None,
            }],
            storage_overview_result: Some(Ok(overview.clone())),
            radar_env_roots: RadarEnvRoots {
                pnpm_store: Some(pnpm_store),
                ..RadarEnvRoots::default()
            },
            ..MockHygienePlatform::empty()
        });

        let cfg = HygieneConfig {
            radar_extra_roots: vec![r"\\server\share\blocked".to_string()],
            ..HygieneConfig::default()
        };
        let (module, _audit) = start_hygiene(Arc::clone(&platform), cfg, &data_dir);

        // With include_space_radar = true: specs resolved ONCE, overview & radar populated, radar warnings merged
        let report_with_radar = module
            .scan_caches(CacheScanOptions {
                target_ids: None,
                include_project_artifacts: false,
                include_space_radar: true,
            })
            .unwrap();
        assert_eq!(
            platform.resolve_target_calls.load(Ordering::SeqCst),
            1,
            "resolve_known_cache_targets must be called exactly ONCE per scan"
        );
        assert_eq!(report_with_radar.storage_overview.as_ref(), Some(&overview));
        assert!(
            report_with_radar
                .space_radar
                .iter()
                .any(|item| item.id == "tool:pnpm_store"),
            "expected pnpm store item in space_radar: {:?}",
            report_with_radar.space_radar
        );
        assert!(
            report_with_radar
                .warnings
                .iter()
                .any(|w| w.contains(r"\\server\share\blocked")),
            "expected Space Radar warning to be merged into CacheScanReport.warnings: {:?}",
            report_with_radar.warnings
        );

        // With include_space_radar = false: specs still resolved ONCE, space_radar empty, no radar warnings
        let report_without_radar = module
            .scan_caches(CacheScanOptions {
                target_ids: None,
                include_project_artifacts: false,
                include_space_radar: false,
            })
            .unwrap();
        assert_eq!(
            platform.resolve_target_calls.load(Ordering::SeqCst),
            2,
            "resolve_known_cache_targets must be called exactly ONCE per scan"
        );
        assert_eq!(
            report_without_radar.storage_overview.as_ref(),
            Some(&overview)
        );
        assert!(report_without_radar.space_radar.is_empty());
        assert!(report_without_radar.warnings.is_empty());
    }

    struct MockStartupProcessReader {
        batch: RawStartupProcessBatch,
        reset_calls: AtomicUsize,
    }

    impl StartupProcessReader for MockStartupProcessReader {
        fn sample_processes(&self) -> Result<RawStartupProcessBatch, AppError> {
            Ok(self.batch.clone())
        }

        fn reset(&self) {
            self.reset_calls.fetch_add(1, Ordering::SeqCst);
        }
    }

    #[test]
    fn disabled_hygiene_rejects_boot_tax_and_startup_settings() {
        let dir = TempDir::new().unwrap();
        let platform = Arc::new(MockHygienePlatform::empty());
        let module = HygieneModule::with_platform(
            platform,
            HygieneConfig::default(),
            dir.path().to_path_buf(),
        );
        assert_eq!(
            module.get_startup_boot_tax().unwrap_err().code,
            ErrorCode::ModuleDisabled
        );
        assert_eq!(
            module.open_windows_startup_settings().unwrap_err().code,
            ErrorCode::ModuleDisabled
        );
    }

    #[test]
    fn stop_resets_startup_process_reader_state() {
        let dir = TempDir::new().unwrap();
        let data_dir = dir.path().join("data");
        let platform = Arc::new(MockHygienePlatform {
            hkcu_entries: Mutex::new(vec![(
                "DevHelper".to_string(),
                r"C:\Tools\DevHelper.exe".to_string(),
                false,
            )]),
            ..MockHygienePlatform::empty()
        });
        let reader = Arc::new(MockStartupProcessReader {
            batch: RawStartupProcessBatch {
                cpu_ready: true,
                processes: vec![RawStartupProcess {
                    pid: 512,
                    parent_pid: None,
                    name: "DevHelper.exe".to_string(),
                    exe_path: Some(r"C:\Tools\DevHelper.exe".to_string()),
                    cpu_tenths: 12,
                    memory_kb: 64 * 1024,
                    access_limited: false,
                }],
            },
            reset_calls: AtomicUsize::new(0),
        });

        let audit_log = Arc::new(AuditLog::new(data_dir.join("audit.jsonl")));
        let ctx = ModuleContext {
            event_bus: EventBus::default(),
            audit_log,
        };
        let module = HygieneModule::with_platform_and_process_reader(
            platform,
            Arc::clone(&reader) as Arc<dyn StartupProcessReader>,
            HygieneConfig::default(),
            data_dir,
        );
        module.start(&ctx).unwrap();

        let tax = module.get_startup_boot_tax().unwrap();
        assert!(tax.cpu_ready);
        assert_eq!(tax.footprints.len(), 1);
        assert_eq!(tax.footprints[0].primary_pid, 512);
        assert_eq!(reader.reset_calls.load(Ordering::SeqCst), 0);

        module.stop().unwrap();
        assert_eq!(reader.reset_calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn list_startup_entries_records_audit_entry_when_legacy_migration_runs() {
        let dir = TempDir::new().unwrap();
        let data_dir = dir.path().join("data");
        fs::create_dir_all(&data_dir).unwrap();

        fs::write(
            data_dir.join("startup-backup.json"),
            r#"{
                "entries": [{
                    "id": "hkcu:legacyapp",
                    "name": "LegacyApp",
                    "command": "C:\\Tools\\LegacyApp.exe",
                    "location": "HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run",
                    "source": "hkcu_run",
                    "disabledAt": "2026-01-01T00:00:00Z",
                    "expandEnv": false,
                    "originalFilePath": null,
                    "backupFilePath": null
                }]
            }"#,
        )
        .unwrap();

        let platform = Arc::new(MockHygienePlatform::empty());
        let (module, audit_log) = start_hygiene(platform, HygieneConfig::default(), &data_dir);

        let first = module.list_startup_entries().unwrap();
        assert_eq!(first.migrated_legacy_count, 1);
        let audit_after_first = audit_log.recent(5).unwrap();
        assert_eq!(audit_after_first.len(), 1);
        assert_eq!(audit_after_first[0].action, "startup.migrate_approved");
        assert_eq!(audit_after_first[0].outcome, AuditOutcome::Success);

        let second = module.list_startup_entries().unwrap();
        assert_eq!(second.migrated_legacy_count, 0);
        assert_eq!(audit_log.recent(5).unwrap().len(), 1);
    }

    #[test]
    fn open_windows_startup_settings_delegates_to_platform() {
        let dir = TempDir::new().unwrap();
        let data_dir = dir.path().join("data");
        let platform = Arc::new(MockHygienePlatform::empty());
        let (module, _) = start_hygiene(Arc::clone(&platform), HygieneConfig::default(), &data_dir);

        module.open_windows_startup_settings().unwrap();
        assert_eq!(
            platform.open_startup_settings_calls.load(Ordering::SeqCst),
            1
        );
    }

    #[test]
    fn stop_waits_for_in_flight_boot_tax_before_resetting_process_reader() {
        use std::sync::atomic::AtomicBool;
        use std::sync::mpsc;

        struct BlockingProcessReader {
            entered_tx: Mutex<Option<mpsc::Sender<()>>>,
            release_rx: Mutex<Option<mpsc::Receiver<()>>>,
            reset_while_sampling: AtomicBool,
            in_sample: AtomicBool,
            reset_calls: AtomicUsize,
        }

        impl StartupProcessReader for BlockingProcessReader {
            fn sample_processes(&self) -> Result<RawStartupProcessBatch, AppError> {
                self.in_sample.store(true, Ordering::SeqCst);
                if let Some(tx) = self.entered_tx.lock().unwrap().take() {
                    let _ = tx.send(());
                }
                if let Some(rx) = self.release_rx.lock().unwrap().take() {
                    let _ = rx.recv_timeout(std::time::Duration::from_secs(3));
                }
                self.in_sample.store(false, Ordering::SeqCst);
                Ok(RawStartupProcessBatch {
                    cpu_ready: false,
                    processes: Vec::new(),
                })
            }

            fn reset(&self) {
                if self.in_sample.load(Ordering::SeqCst) {
                    self.reset_while_sampling.store(true, Ordering::SeqCst);
                }
                self.reset_calls.fetch_add(1, Ordering::SeqCst);
            }
        }

        let dir = TempDir::new().unwrap();
        let data_dir = dir.path().join("data");
        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let reader = Arc::new(BlockingProcessReader {
            entered_tx: Mutex::new(Some(entered_tx)),
            release_rx: Mutex::new(Some(release_rx)),
            reset_while_sampling: AtomicBool::new(false),
            in_sample: AtomicBool::new(false),
            reset_calls: AtomicUsize::new(0),
        });
        let module = Arc::new(HygieneModule::with_platform_and_process_reader(
            Arc::new(MockHygienePlatform::empty()),
            Arc::clone(&reader) as Arc<dyn StartupProcessReader>,
            HygieneConfig::default(),
            data_dir,
        ));
        let ctx = ModuleContext {
            event_bus: EventBus::new(16),
            audit_log: Arc::new(AuditLog::new(dir.path().join("audit.jsonl"))),
        };
        module.start(&ctx).unwrap();

        let mod_for_tax = Arc::clone(&module);
        let tax_thread = std::thread::spawn(move || mod_for_tax.get_startup_boot_tax());
        entered_rx
            .recv_timeout(std::time::Duration::from_secs(2))
            .expect("boot_tax entered sample_processes");

        let mod_for_stop = Arc::clone(&module);
        let stop_thread = std::thread::spawn(move || mod_for_stop.stop());
        std::thread::sleep(std::time::Duration::from_millis(40));
        // `stop()` must still be waiting on `op_gate` while `sample_processes()` is in flight.
        assert_eq!(reader.reset_calls.load(Ordering::SeqCst), 0);

        release_tx.send(()).unwrap();
        tax_thread.join().unwrap().unwrap();
        stop_thread.join().unwrap().unwrap();

        assert!(!reader.reset_while_sampling.load(Ordering::SeqCst));
        assert_eq!(reader.reset_calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn concurrent_cache_scans_are_serialized_single_flight() {
        let dir = TempDir::new().unwrap();
        let mut mock = MockHygienePlatform::empty();
        mock.resolve_delay_ms = 25;
        let platform = Arc::new(mock);
        let module = Arc::new(HygieneModule::with_platform(
            Arc::clone(&platform) as Arc<dyn HygienePlatform>,
            HygieneConfig::default(),
            dir.path().to_path_buf(),
        ));
        let ctx = ModuleContext {
            event_bus: EventBus::new(16),
            audit_log: Arc::new(AuditLog::new(dir.path().join("audit.jsonl"))),
        };
        module.start(&ctx).unwrap();

        let barrier = Arc::new(std::sync::Barrier::new(4));
        let handles: Vec<_> = (0..4)
            .map(|_| {
                let m = Arc::clone(&module);
                let b = Arc::clone(&barrier);
                std::thread::spawn(move || {
                    b.wait();
                    m.scan_caches(CacheScanOptions {
                        target_ids: None,
                        include_project_artifacts: false,
                        include_space_radar: false,
                    })
                })
            })
            .collect();

        for handle in handles {
            handle.join().unwrap().unwrap();
        }

        assert_eq!(platform.resolve_target_calls.load(Ordering::SeqCst), 4);
        assert_eq!(
            platform.peak_resolve_scans.load(Ordering::SeqCst),
            1,
            "concurrent cache scans must never overlap"
        );
    }
}
