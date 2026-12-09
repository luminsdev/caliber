use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, RwLock};

use crate::core::audit::{AuditEntry, AuditOutcome};
use crate::core::config::HygieneConfig;
use crate::core::error::{AppError, ErrorCode};
use crate::core::module::{Module, ModuleContext, ModuleHealth, ModuleId, ModuleLifecycle};
use crate::core::platform::hygiene::{HygienePlatform, Win32HygienePlatform};

pub mod artifacts;
pub mod cache;
pub mod path_guard;
pub mod radar;
pub mod startup;
pub mod types;

use crate::modules::hygiene::types::{
    CacheScanOptions, CacheScanReport, CleanCachesResult, StartupEntry, StartupSnapshot,
};

pub struct HygieneModule {
    lifecycle: ModuleLifecycle,
    platform: Arc<dyn HygienePlatform>,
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
        Self {
            lifecycle: ModuleLifecycle::new(),
            platform,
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

    pub fn scan_caches(
        &self,
        target_ids: Option<Vec<String>>,
        include_project_artifacts: bool,
    ) -> Result<CacheScanReport, AppError> {
        self.lifecycle.ensure_active("Hygiene")?;
        let cfg = self
            .config
            .read()
            .map_err(|_| AppError::internal(ErrorCode::Internal, "Hygiene config lock poisoned"))?
            .clone();

        let all_specs = self
            .platform
            .resolve_known_cache_targets(cfg.temp_min_age_hours);
        let options = CacheScanOptions {
            target_ids,
            include_project_artifacts,
            include_space_radar: false,
        };

        Ok(cache::scan_caches(
            self.platform.as_ref(),
            &cfg,
            &all_specs,
            &options,
            Vec::new(),
            Vec::new(),
            None,
        ))
    }

    pub fn clean_caches(
        &self,
        target_ids: Vec<String>,
        artifact_paths: Vec<String>,
        permanent: bool,
    ) -> Result<CleanCachesResult, AppError> {
        let ctx = self.lifecycle.ensure_active("Hygiene")?;
        let cfg = self
            .config
            .read()
            .map_err(|_| AppError::internal(ErrorCode::Internal, "Hygiene config lock poisoned"))?
            .clone();

        let target_summary = format!(
            "{} cache(s), {} project folder(s)",
            target_ids.len(),
            artifact_paths.len()
        );

        match cache::clean_caches(
            self.platform.as_ref(),
            &cfg,
            &target_ids,
            &artifact_paths,
            permanent,
        ) {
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
        let _guard = self.lock_startup();
        self.lifecycle.ensure_active("Hygiene")?;
        startup::list_startup_entries(self.platform.as_ref(), &self.data_dir)
    }

    pub fn set_startup_entry_enabled(
        &self,
        entry_id: &str,
        enabled: bool,
    ) -> Result<StartupEntry, AppError> {
        let action = if enabled {
            "startup.restore"
        } else {
            "startup.disable"
        };

        let (ctx, outcome) = {
            let _guard = self.lock_startup();
            let ctx = self.lifecycle.ensure_active("Hygiene")?;
            let outcome = startup::set_startup_entry_enabled(
                self.platform.as_ref(),
                &self.data_dir,
                entry_id,
                enabled,
            );
            (ctx, outcome)
        };

        match outcome {
            Ok(updated) => {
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
                    .with_undo_hint(hint),
                );
                Ok(updated)
            }
            Err(err) => {
                ctx.record_audit(
                    AuditEntry::new("hygiene", action, entry_id, false, AuditOutcome::Failed)
                        .with_error_code(err.code),
                );
                Err(err)
            }
        }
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
        let _guard = self.lock_startup();
        self.lifecycle.start(ctx);
        Ok(())
    }

    fn stop(&self) -> Result<(), AppError> {
        let _guard = self.lock_startup();
        self.lifecycle.stop();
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
    use std::fs;
    use std::path::Path;
    use std::sync::Mutex;

    use tempfile::TempDir;

    use crate::core::audit::AuditLog;
    use crate::core::event_bus::EventBus;
    use crate::core::platform::hygiene::{
        DeleteStatus, KnownCacheSpec, RawRegistryStartupEntry, StartupFolders,
    };
    use crate::modules::hygiene::types::{CacheCategory, CacheSafetyTier, StartupSource};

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
    }

    impl HygienePlatform for MockHygienePlatform {
        fn resolve_known_cache_targets(&self, _temp_min_age_hours: u32) -> Vec<KnownCacheSpec> {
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
        let platform = Arc::new(MockHygienePlatform {
            caches: Vec::new(),
            locked_name: None,
            recycle_calls: Mutex::new(Vec::new()),
            permanent_calls: Mutex::new(Vec::new()),
            hkcu_entries: Mutex::new(Vec::new()),
            hklm_entries: Vec::new(),
            user_startup_dir: None,
            common_startup_dir: None,
        });
        let module = HygieneModule::with_platform(
            platform,
            HygieneConfig::default(),
            dir.path().to_path_buf(),
        );
        assert_eq!(module.health(), ModuleHealth::Disabled);
        assert_eq!(
            module.scan_caches(None, false).unwrap_err().code,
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
            recycle_calls: Mutex::new(Vec::new()),
            permanent_calls: Mutex::new(Vec::new()),
            hkcu_entries: Mutex::new(Vec::new()),
            hklm_entries: Vec::new(),
            user_startup_dir: None,
            common_startup_dir: None,
        });

        let (module, audit_log) =
            start_hygiene(Arc::clone(&platform), HygieneConfig::default(), &data_dir);

        // Dry run measures exact bytes and touches nothing
        let scan = module.scan_caches(None, false).unwrap();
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

        let platform = Arc::new(MockHygienePlatform {
            caches: Vec::new(),
            locked_name: None,
            recycle_calls: Mutex::new(Vec::new()),
            permanent_calls: Mutex::new(Vec::new()),
            hkcu_entries: Mutex::new(Vec::new()),
            hklm_entries: Vec::new(),
            user_startup_dir: None,
            common_startup_dir: None,
        });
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
            caches: Vec::new(),
            locked_name: None,
            recycle_calls: Mutex::new(Vec::new()),
            permanent_calls: Mutex::new(Vec::new()),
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
            common_startup_dir: None,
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

        // Disable then restore HKCU entry
        let hkcu_id = startup::make_entry_id(StartupSource::HkcuRun, "DevHelper");
        let disabled = module.set_startup_entry_enabled(&hkcu_id, false).unwrap();
        assert!(!disabled.enabled);
        assert!(platform.hkcu_entries.lock().unwrap().is_empty());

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

        // Disable then restore User Startup folder shortcut
        let folder_id = startup::make_entry_id(StartupSource::UserStartupFolder, "MyTool.lnk");
        let disabled_shortcut = module.set_startup_entry_enabled(&folder_id, false).unwrap();
        assert!(!disabled_shortcut.enabled);
        assert!(!shortcut.exists());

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
            caches: Vec::new(),
            locked_name: None,
            recycle_calls: Mutex::new(Vec::new()),
            permanent_calls: Mutex::new(Vec::new()),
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
            hklm_entries: Vec::new(),
            user_startup_dir: None,
            common_startup_dir: None,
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
                if let Some(tx) = self.entered_tx.lock().unwrap().take() {
                    let _ = tx.send(());
                }
                if let Some(rx) = self.release_rx.lock().unwrap().take() {
                    let _ = rx.recv_timeout(Duration::from_secs(5));
                }
                let mut list = self.hkcu_entries.lock().unwrap();
                list.retain(|(n, _, _)| !n.eq_ignore_ascii_case(name));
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
}
