//! Executable 1-click `AuditLog` undo engine and reusable rollback dispatcher.
//!
//! Coordinates reversals across vertical modules through `AppRuntime` without
//! introducing cross-module imports or breaking `core/audit.rs` decoupling.
//! Designed so transactional Session Modes can reuse `AppRuntime::execute_undo_action`
//! directly as their rollback primitive.

use serde::{Deserialize, Serialize};
use specta::Type;

use crate::core::audit::{AuditEntry, AuditOutcome, AuditUndoLookup, UndoAction};
use crate::core::error::{AppError, ErrorCode};
use crate::runtime::state::AppRuntime;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct UndoAuditResult {
    pub original_entry_id: String,
    pub undo_entry: AuditEntry,
    pub summary: String,
}

struct InFlightUndoGuard<'a> {
    runtime: &'a AppRuntime,
    entry_id: String,
}

impl Drop for InFlightUndoGuard<'_> {
    fn drop(&mut self) {
        self.runtime.finish_undo(&self.entry_id);
    }
}

impl AppRuntime {
    /// Executes a structured [`UndoAction`] against the owning module without
    /// writing a duplicate forward `AuditEntry`.
    ///
    /// Returns a concise, user-facing summary string describing what was restored.
    pub fn execute_undo_action(&self, action: &UndoAction) -> Result<String, AppError> {
        match action {
            UndoAction::SwitchPowerPlan {
                plan_guid,
                plan_name,
            } => {
                let snapshot = self.power().switch_power_plan_for_undo(plan_guid)?;
                let resolved_name = snapshot
                    .plans
                    .iter()
                    .find(|plan| plan.is_active)
                    .map(|plan| plan.name.as_str())
                    .unwrap_or(plan_name.as_str());
                Ok(format!("Switched power plan back to {resolved_name}."))
            }
            UndoAction::StopKeepAwake => {
                let was_active = self.power().stop_keep_awake_for_undo()?;
                if was_active {
                    Ok("Stopped Keep Awake.".to_string())
                } else {
                    Ok("Keep Awake was already inactive.".to_string())
                }
            }
            UndoAction::StartKeepAwake {
                duration_minutes,
                keep_display_on,
            } => {
                let _ = self
                    .power()
                    .start_keep_awake_for_undo(*duration_minutes, *keep_display_on)?;
                match duration_minutes {
                    Some(mins) => Ok(format!("Restored Keep Awake ({mins}m).")),
                    None => Ok("Restored Keep Awake.".to_string()),
                }
            }
            UndoAction::SetStartupEnabled {
                entry_id, enabled, ..
            } => {
                let updated = self
                    .hygiene()
                    .set_startup_entry_enabled_for_undo(entry_id, *enabled)?;
                if *enabled {
                    Ok(format!("Re-enabled \"{}\" at sign-in.", updated.name))
                } else {
                    Ok(format!("Disabled \"{}\" at sign-in.", updated.name))
                }
            }
            UndoAction::SetProcessPriority {
                pid,
                process_name,
                creation_time,
                priority,
            } => {
                let actual_name = self.processes().restore_process_priority_for_undo(
                    *pid,
                    process_name,
                    creation_time,
                    *priority,
                )?;
                Ok(format!(
                    "Restored {actual_name} (PID {pid}) priority to {}.",
                    priority.display_label()
                ))
            }
            UndoAction::UntameProcesses {
                target_name,
                targets,
            } => {
                let result = self
                    .processes()
                    .untame_pinned_targets_for_undo(target_name, targets)?;
                if targets.len() == 1 {
                    Ok(format!(
                        "Removed Efficiency mode from {} (PID {}).",
                        targets[0].process_name, targets[0].pid
                    ))
                } else {
                    Ok(format!(
                        "Removed Efficiency mode from {} ({} of {} processes restored).",
                        result.target_name,
                        result.applied_count,
                        targets.len()
                    ))
                }
            }
            UndoAction::SetModuleEnabled { module, enabled } => {
                let _ = self.set_module_enabled_internal(*module, *enabled, false)?;
                if *enabled {
                    Ok(format!("Re-enabled {} module.", module.display_name()))
                } else {
                    Ok(format!("Disabled {} module.", module.display_name()))
                }
            }
            UndoAction::SetFpsTracking { enabled } => {
                let _ = self.set_fps_tracking_internal(*enabled, false)?;
                if *enabled {
                    Ok("Re-enabled FPS tracking.".to_string())
                } else {
                    Ok("Disabled FPS tracking.".to_string())
                }
            }
            UndoAction::SetLaunchAtSignIn { enabled } => {
                self.change_launch_at_sign_in(*enabled)?;
                if *enabled {
                    Ok("Caliber starts at sign-in again.".to_string())
                } else {
                    Ok("Caliber no longer starts at sign-in.".to_string())
                }
            }
        }
    }

    /// Reverts a recorded `AuditEntry` by ID, appending a single linked undo
    /// `AuditEntry` (`undoes_entry_id = Some(entry.id)`) while keeping `audit.jsonl`
    /// strictly append-only.
    pub fn undo_audit_entry(&self, entry_id: &str) -> Result<UndoAuditResult, AppError> {
        let trimmed = entry_id.trim();
        if trimmed.is_empty() {
            return Err(AppError::user(
                ErrorCode::InvalidInput,
                "An audit entry ID is required to undo an action.",
            ));
        }

        if !self.try_begin_undo(trimmed)? {
            return Err(AppError::user(
                ErrorCode::InvalidInput,
                "An undo is already in progress for this audit entry.",
            ));
        }
        let _guard = InFlightUndoGuard {
            runtime: self,
            entry_id: trimmed.to_string(),
        };

        let entry = match self.context().audit_log.lookup_for_undo(trimmed)? {
            AuditUndoLookup::NotFound => {
                return Err(AppError::user(
                    ErrorCode::InvalidInput,
                    "This audit entry could not be found in recent history.",
                ));
            }
            AuditUndoLookup::AlreadyReverted { .. } => {
                return Err(AppError::user(
                    ErrorCode::InvalidInput,
                    "This action has already been reverted.",
                ));
            }
            AuditUndoLookup::Entry(entry) => *entry,
        };

        if entry.outcome != AuditOutcome::Success {
            return Err(AppError::user(
                ErrorCode::InvalidInput,
                "Only successfully applied actions can be undone.",
            ));
        }

        let Some(undo_action) = entry.undo_action.clone() else {
            return Err(AppError::user(
                ErrorCode::InvalidInput,
                "This audit entry does not support automatic undo.",
            ));
        };

        let undo_audit_action = format!("{}.undo", entry.action);

        match self.execute_undo_action(&undo_action) {
            Ok(summary) => {
                let undo_entry = self.context().record_audit_returning(
                    AuditEntry::new(
                        entry.module.clone(),
                        undo_audit_action,
                        summary.clone(),
                        false,
                        AuditOutcome::Success,
                    )
                    .with_undoes_entry_id(entry.id.clone()),
                );
                self.mark_session_override_for_undo_action(&undo_action);
                Ok(UndoAuditResult {
                    original_entry_id: entry.id,
                    undo_entry,
                    summary,
                })
            }
            Err(err) => {
                self.context().record_audit(
                    AuditEntry::new(
                        entry.module.clone(),
                        undo_audit_action,
                        undo_action.describe(),
                        false,
                        AuditOutcome::Failed,
                    )
                    .with_undoes_entry_id(entry.id)
                    .with_error_code(err.code),
                );
                Err(err)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Mutex};

    use tempfile::TempDir;

    use crate::core::audit::{AuditEntry, AuditOutcome, PinnedProcessTarget, UndoAction};
    use crate::core::config::{HygieneConfig, MonitorConfig, PowerConfig, SmartIdleAction};
    use crate::core::error::{AppError, ErrorCode};
    use crate::core::module::ModuleId;
    use crate::core::platform::hygiene::{
        DeleteStatus, HygienePlatform, KnownCacheSpec, RawRegistryStartupEntry,
        StartupApprovedScope, StartupFolders, StartupSource,
    };
    use crate::core::platform::power::{
        IdleMetricsSample, PowerPlatform, RawPowerPlan, normalize_guid,
    };
    use crate::core::platform::processes::{
        PinnedProcessIdentity, ProcessPriority, ProcessesPlatform, RawPortBinding, RawProcessBatch,
        RawProcessInfo, TameApplyOutcome, UntameOutcome, UntameRestoreSpec,
    };
    use crate::core::platform::restart_manager::RawLockHolder;
    use crate::modules::hygiene::HygieneModule;
    use crate::modules::monitor::MonitorModule;
    use crate::modules::power::PowerModule;
    use crate::modules::processes::ProcessesModule;
    use crate::runtime::sign_in::LaunchAtSignIn;
    use crate::runtime::state::AppRuntime;

    const BALANCED_GUID: &str = "381b4222-f694-41f0-9685-ff5bb260df2e";
    const HIGH_PERF_GUID: &str = "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c";

    struct MockPowerPlatform {
        active_guid: Mutex<String>,
        exec_calls: Mutex<Vec<(bool, bool)>>,
    }

    impl MockPowerPlatform {
        fn new() -> Self {
            Self {
                active_guid: Mutex::new(BALANCED_GUID.to_string()),
                exec_calls: Mutex::new(Vec::new()),
            }
        }

        fn active_guid(&self) -> String {
            self.active_guid.lock().unwrap().clone()
        }
    }

    impl PowerPlatform for MockPowerPlatform {
        fn set_thread_execution_state(
            &self,
            keep_system_awake: bool,
            keep_display_on: bool,
        ) -> Result<(), AppError> {
            self.exec_calls
                .lock()
                .unwrap()
                .push((keep_system_awake, keep_display_on));
            Ok(())
        }

        fn list_power_plans(&self) -> Result<Vec<RawPowerPlan>, AppError> {
            let active = self.active_guid.lock().unwrap().clone();
            Ok(vec![
                RawPowerPlan {
                    guid: BALANCED_GUID.to_string(),
                    name: "Balanced".to_string(),
                    is_active: active.eq_ignore_ascii_case(BALANCED_GUID),
                },
                RawPowerPlan {
                    guid: HIGH_PERF_GUID.to_string(),
                    name: "High Performance".to_string(),
                    is_active: active.eq_ignore_ascii_case(HIGH_PERF_GUID),
                },
            ])
        }

        fn set_active_power_plan(&self, guid: &str) -> Result<(), AppError> {
            let norm = normalize_guid(guid)?;
            *self.active_guid.lock().unwrap() = norm;
            Ok(())
        }

        fn sample_idle_metrics(&self) -> Result<IdleMetricsSample, AppError> {
            Ok(IdleMetricsSample {
                user_idle_seconds: 0,
                cpu_percent: Some(1),
                net_kbps: Some(0),
            })
        }

        fn execute_idle_action(&self, _action: SmartIdleAction) -> Result<(), AppError> {
            Ok(())
        }
    }

    struct MockHygienePlatform {
        approved_run: Mutex<HashMap<String, Vec<u8>>>,
        run_values: Mutex<Vec<(String, String)>>,
    }

    impl MockHygienePlatform {
        fn new() -> Self {
            Self {
                approved_run: Mutex::new(HashMap::new()),
                run_values: Mutex::new(vec![(
                    "DevHelper".to_string(),
                    r#""C:\Tools\DevHelper.exe" --tray"#.to_string(),
                )]),
            }
        }
    }

    impl HygienePlatform for MockHygienePlatform {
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
            let values = self.run_values.lock().unwrap();
            Ok(values
                .iter()
                .map(|(name, command)| RawRegistryStartupEntry {
                    source: StartupSource::HkcuRun,
                    name: name.clone(),
                    command: command.clone(),
                    location: r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run".to_string(),
                    expand_env: false,
                })
                .collect())
        }

        fn set_hkcu_run_value(
            &self,
            name: &str,
            command: &str,
            _expand_env: bool,
        ) -> Result<(), AppError> {
            let mut values = self.run_values.lock().unwrap();
            values.retain(|(existing, _)| existing != name);
            values.push((name.to_string(), command.to_string()));
            Ok(())
        }

        fn delete_hkcu_run_value(&self, name: &str) -> Result<(), AppError> {
            let mut values = self.run_values.lock().unwrap();
            values.retain(|(existing, _)| existing != name);
            Ok(())
        }

        fn startup_folders(&self) -> StartupFolders {
            StartupFolders {
                user_folder: None,
                common_folder: None,
            }
        }

        fn read_startup_approved(
            &self,
            scope: StartupApprovedScope,
        ) -> Result<HashMap<String, Vec<u8>>, AppError> {
            if scope == StartupApprovedScope::HkcuRun {
                Ok(self.approved_run.lock().unwrap().clone())
            } else {
                Ok(HashMap::new())
            }
        }

        fn write_hkcu_startup_approved(
            &self,
            scope: StartupApprovedScope,
            value_name: &str,
            bytes: &[u8],
        ) -> Result<(), AppError> {
            if scope == StartupApprovedScope::HkcuRun {
                self.approved_run
                    .lock()
                    .unwrap()
                    .insert(value_name.to_ascii_lowercase(), bytes.to_vec());
            }
            Ok(())
        }

        fn delete_hkcu_startup_approved(
            &self,
            scope: StartupApprovedScope,
            value_name: &str,
        ) -> Result<(), AppError> {
            if scope == StartupApprovedScope::HkcuRun {
                let mut approved = self.approved_run.lock().unwrap();
                approved.remove(&value_name.to_ascii_lowercase());
            }
            Ok(())
        }
    }

    #[derive(Clone)]
    struct FakeProc {
        pid: u32,
        parent_pid: Option<u32>,
        name: String,
        creation_time: String,
        priority: ProcessPriority,
        tamed: bool,
    }

    struct MockProcessesPlatform {
        procs: Mutex<HashMap<u32, FakeProc>>,
    }

    impl MockProcessesPlatform {
        fn new(initial: Vec<FakeProc>) -> Self {
            let map = initial.into_iter().map(|p| (p.pid, p)).collect();
            Self {
                procs: Mutex::new(map),
            }
        }

        fn get(&self, pid: u32) -> Option<FakeProc> {
            self.procs.lock().unwrap().get(&pid).cloned()
        }

        fn replace_pid(&self, proc: FakeProc) {
            self.procs.lock().unwrap().insert(proc.pid, proc);
        }

        fn remove_pid(&self, pid: u32) {
            self.procs.lock().unwrap().remove(&pid);
        }
    }

    impl ProcessesPlatform for MockProcessesPlatform {
        fn list_processes(&self) -> Result<RawProcessBatch, AppError> {
            let procs = self
                .procs
                .lock()
                .unwrap()
                .values()
                .map(|p| RawProcessInfo {
                    pid: p.pid,
                    parent_pid: p.parent_pid,
                    name: p.name.clone(),
                    exe_path: Some(format!(r"C:\Apps\{}", p.name)),
                    command_line: None,
                    creation_time: Some(p.creation_time.clone()),
                    cpu_tenths: 10,
                    memory_kb: 1024,
                    io_bytes_per_sec: 0.0,
                    priority: Some(p.priority),
                    access_limited: false,
                })
                .collect();
            Ok(RawProcessBatch {
                processes: procs,
                io_ready: true,
            })
        }

        fn inspect_process(&self, pid: u32) -> Result<Option<RawProcessInfo>, AppError> {
            Ok(self.get(pid).map(|p| RawProcessInfo {
                pid: p.pid,
                parent_pid: p.parent_pid,
                name: p.name.clone(),
                exe_path: Some(format!(r"C:\Apps\{}", p.name)),
                command_line: None,
                creation_time: Some(p.creation_time),
                cpu_tenths: 10,
                memory_kb: 1024,
                io_bytes_per_sec: 0.0,
                priority: Some(p.priority),
                access_limited: false,
            }))
        }

        fn list_port_bindings(&self) -> Result<Vec<RawPortBinding>, AppError> {
            Ok(Vec::new())
        }

        fn terminate_process_verified(
            &self,
            _pid: u32,
            _validator: &mut dyn FnMut(&PinnedProcessIdentity) -> Result<(), AppError>,
        ) -> Result<String, AppError> {
            Err(AppError::unavailable("unused in undo tests"))
        }

        fn request_close_verified(
            &self,
            _pid: u32,
            _validator: &mut dyn FnMut(&PinnedProcessIdentity) -> Result<(), AppError>,
        ) -> Result<String, AppError> {
            unimplemented!("closing apps is not part of these tests")
        }

        fn is_process_running(
            &self,
            _pid: u32,
            _expected_creation_time: Option<&str>,
        ) -> Result<bool, AppError> {
            unimplemented!("closing apps is not part of these tests")
        }

        fn set_process_priority_verified(
            &self,
            pid: u32,
            priority: ProcessPriority,
            validator: &mut dyn FnMut(&PinnedProcessIdentity) -> Result<(), AppError>,
        ) -> Result<(String, Option<ProcessPriority>), AppError> {
            let mut map = self.procs.lock().unwrap();
            let Some(proc) = map.get_mut(&pid) else {
                return Err(AppError::user(
                    ErrorCode::ProcessNotFound,
                    format!("Process (PID {pid}) is no longer running."),
                ));
            };
            let identity = PinnedProcessIdentity {
                pid: proc.pid,
                name: proc.name.clone(),
                exe_path: Some(format!(r"C:\Apps\{}", proc.name)),
                creation_time: Some(proc.creation_time.clone()),
                is_self_descendant: false,
            };
            validator(&identity)?;
            let previous = proc.priority;
            proc.priority = priority;
            Ok((proc.name.clone(), Some(previous)))
        }

        fn tame_process_verified(
            &self,
            pid: u32,
            validator: &mut dyn FnMut(&PinnedProcessIdentity) -> Result<(), AppError>,
        ) -> Result<TameApplyOutcome, AppError> {
            let mut map = self.procs.lock().unwrap();
            let Some(proc) = map.get_mut(&pid) else {
                return Err(AppError::user(
                    ErrorCode::ProcessNotFound,
                    format!("Process (PID {pid}) is no longer running."),
                ));
            };
            let identity = PinnedProcessIdentity {
                pid: proc.pid,
                name: proc.name.clone(),
                exe_path: Some(format!(r"C:\Apps\{}", proc.name)),
                creation_time: Some(proc.creation_time.clone()),
                is_self_descendant: false,
            };
            validator(&identity)?;
            let prev = proc.priority;
            proc.priority = ProcessPriority::Idle;
            proc.tamed = true;
            Ok(TameApplyOutcome {
                process_name: proc.name.clone(),
                creation_time: Some(proc.creation_time.clone()),
                previous_priority: Some(prev),
                previous_memory_priority: Some(5),
                memory_priority_applied: true,
            })
        }

        fn untame_process_verified(
            &self,
            pid: u32,
            resolve_restore: &mut dyn FnMut(
                &PinnedProcessIdentity,
            ) -> Result<UntameRestoreSpec, AppError>,
        ) -> Result<UntameOutcome, AppError> {
            let mut map = self.procs.lock().unwrap();
            let Some(proc) = map.get_mut(&pid) else {
                return Err(AppError::user(
                    ErrorCode::ProcessNotFound,
                    format!("Process (PID {pid}) is no longer running."),
                ));
            };
            let identity = PinnedProcessIdentity {
                pid: proc.pid,
                name: proc.name.clone(),
                exe_path: Some(format!(r"C:\Apps\{}", proc.name)),
                creation_time: Some(proc.creation_time.clone()),
                is_self_descendant: false,
            };
            let spec = resolve_restore(&identity)?;
            if let Some(prev) = spec.previous_priority {
                proc.priority = prev;
            }
            proc.tamed = false;
            Ok(UntameOutcome {
                process_name: proc.name.clone(),
                creation_time: Some(proc.creation_time.clone()),
                priority_restored: true,
            })
        }

        fn query_file_locks(&self, _file_paths: &[String]) -> Result<Vec<RawLockHolder>, AppError> {
            Ok(Vec::new())
        }

        fn reveal_path_in_explorer(&self, _path: &Path) -> Result<(), AppError> {
            Ok(())
        }
    }

    struct TestHarness {
        _dir: TempDir,
        runtime: AppRuntime,
        power_platform: Arc<MockPowerPlatform>,
        processes_platform: Arc<MockProcessesPlatform>,
    }

    impl TestHarness {
        fn new(procs: Vec<FakeProc>) -> Self {
            let dir = TempDir::new().unwrap();
            let power_platform = Arc::new(MockPowerPlatform::new());
            let hygiene_platform = Arc::new(MockHygienePlatform::new());
            let processes_platform = Arc::new(MockProcessesPlatform::new(procs));

            let monitor = Arc::new(MonitorModule::with_config(MonitorConfig::default()));
            let power = Arc::new(PowerModule::with_platform_and_config(
                Arc::clone(&power_platform) as Arc<dyn PowerPlatform>,
                PowerConfig::default(),
            ));
            let processes = Arc::new(ProcessesModule::with_platform(
                Arc::clone(&processes_platform) as Arc<dyn ProcessesPlatform>,
                99_999,
            ));
            let hygiene = Arc::new(HygieneModule::with_platform(
                Arc::clone(&hygiene_platform) as Arc<dyn HygienePlatform>,
                HygieneConfig::default(),
                dir.path().to_path_buf(),
            ));

            let runtime =
                AppRuntime::initialize_with_modules(dir.path(), monitor, power, processes, hygiene)
                    .unwrap();
            Self {
                _dir: dir,
                runtime,
                power_platform,
                processes_platform,
            }
        }
    }

    impl Drop for TestHarness {
        fn drop(&mut self) {
            self.runtime.shutdown();
        }
    }

    #[test]
    fn undo_power_plan_and_keep_awake_and_reject_double_undo() {
        let h = TestHarness::new(vec![]);

        // Switch power plan: Balanced -> High Performance
        h.runtime.power().switch_power_plan(HIGH_PERF_GUID).unwrap();
        assert_eq!(h.power_platform.active_guid(), HIGH_PERF_GUID);
        let plan_entry = h.runtime.list_audit_entries(5).unwrap()[0].clone();
        assert_eq!(plan_entry.action, "plan.switch");
        assert!(matches!(
            plan_entry.undo_action,
            Some(UndoAction::SwitchPowerPlan { .. })
        ));

        let undo_res = h.runtime.undo_audit_entry(&plan_entry.id).unwrap();
        assert_eq!(undo_res.original_entry_id, plan_entry.id);
        assert_eq!(
            undo_res.undo_entry.undoes_entry_id.as_deref(),
            Some(plan_entry.id.as_str())
        );
        assert!(undo_res.undo_entry.undo_action.is_none());
        assert_eq!(h.power_platform.active_guid(), BALANCED_GUID);
        // Only 2 total entries (original + single undo entry, no duplicate forward plan.switch).
        assert_eq!(h.runtime.list_audit_entries(10).unwrap().len(), 2);

        // Second undo on the same entry must be rejected cleanly.
        let dup_err = h.runtime.undo_audit_entry(&plan_entry.id).unwrap_err();
        assert_eq!(dup_err.code, ErrorCode::InvalidInput);

        // Start Keep Awake -> Undo stops it.
        h.runtime.start_keep_awake(Some(30), true).unwrap();
        assert!(h.runtime.power().snapshot().unwrap().keep_awake.active);
        let awake_entry = h.runtime.list_audit_entries(1).unwrap()[0].clone();
        assert_eq!(awake_entry.undo_action, Some(UndoAction::StopKeepAwake));

        let stop_res = h.runtime.undo_audit_entry(&awake_entry.id).unwrap();
        assert_eq!(stop_res.summary, "Stopped Keep Awake.");
        assert!(!h.runtime.power().snapshot().unwrap().keep_awake.active);
    }

    #[test]
    fn undo_startup_toggle_and_retry_after_disabled_module_failure() {
        let h = TestHarness::new(vec![]);
        let entries = h.runtime.hygiene().list_startup_entries().unwrap().entries;
        assert_eq!(entries.len(), 1);
        let id = entries[0].id.clone();

        let disabled = h
            .runtime
            .hygiene()
            .set_startup_entry_enabled(&id, false)
            .unwrap();
        assert!(!disabled.enabled);
        let audit = h.runtime.list_audit_entries(1).unwrap()[0].clone();
        assert!(matches!(
            audit.undo_action,
            Some(UndoAction::SetStartupEnabled { enabled: true, .. })
        ));

        // Disabling Hygiene module prevents undo without starting the module.
        h.runtime
            .set_module_enabled(ModuleId::Hygiene, false)
            .unwrap();
        let err = h.runtime.undo_audit_entry(&audit.id).unwrap_err();
        assert_eq!(err.code, ErrorCode::ModuleDisabled);
        let failed_undo = h.runtime.list_audit_entries(1).unwrap()[0].clone();
        assert_eq!(failed_undo.outcome, AuditOutcome::Failed);
        assert_eq!(
            failed_undo.undoes_entry_id.as_deref(),
            Some(audit.id.as_str())
        );

        // Re-enable Hygiene -> retrying the exact same audit entry now succeeds!
        h.runtime
            .set_module_enabled(ModuleId::Hygiene, true)
            .unwrap();
        let restored = h.runtime.undo_audit_entry(&audit.id).unwrap();
        assert_eq!(restored.undo_entry.outcome, AuditOutcome::Success);
        let refreshed = h.runtime.hygiene().list_startup_entries().unwrap().entries;
        assert!(refreshed[0].enabled);
    }

    #[test]
    fn undo_process_priority_and_tame_enforces_pid_reuse_and_partial_group_recovery() {
        let h = TestHarness::new(vec![
            FakeProc {
                pid: 4100,
                parent_pid: None,
                name: "node.exe".to_string(),
                creation_time: "1000".to_string(),
                priority: ProcessPriority::Normal,
                tamed: false,
            },
            FakeProc {
                pid: 4101,
                parent_pid: Some(4100),
                name: "node.exe".to_string(),
                creation_time: "1001".to_string(),
                priority: ProcessPriority::AboveNormal,
                tamed: false,
            },
        ]);

        // Priority change + Undo restores exact prior priority.
        h.runtime
            .processes()
            .set_process_priority(4100, "node.exe", Some("1000"), ProcessPriority::BelowNormal)
            .unwrap();
        assert_eq!(
            h.processes_platform.get(4100).unwrap().priority,
            ProcessPriority::BelowNormal
        );
        let prio_entry = h.runtime.list_audit_entries(1).unwrap()[0].clone();
        h.runtime.undo_audit_entry(&prio_entry.id).unwrap();
        assert_eq!(
            h.processes_platform.get(4100).unwrap().priority,
            ProcessPriority::Normal
        );

        // Priority undo rejects PID reuse when creation_time changes.
        h.runtime
            .processes()
            .set_process_priority(4100, "node.exe", Some("1000"), ProcessPriority::Idle)
            .unwrap();
        let reuse_entry = h.runtime.list_audit_entries(1).unwrap()[0].clone();
        h.processes_platform.replace_pid(FakeProc {
            pid: 4100,
            parent_pid: None,
            name: "node.exe".to_string(),
            creation_time: "9999".to_string(),
            priority: ProcessPriority::High,
            tamed: false,
        });
        let reuse_err = h.runtime.undo_audit_entry(&reuse_entry.id).unwrap_err();
        assert_eq!(reuse_err.code, ErrorCode::ProcessNotFound);
        assert_eq!(
            h.processes_platform.get(4100).unwrap().priority,
            ProcessPriority::High,
            "PID-reused process must never be modified by stale undo"
        );

        // Subtree tame + partial exit: undo restores surviving child process cleanly.
        // PID 4101 was started by the process that held PID 4100 before the reuse above.
        h.processes_platform.replace_pid(FakeProc {
            pid: 4102,
            parent_pid: Some(4100),
            name: "node.exe".to_string(),
            creation_time: "10000".to_string(),
            priority: ProcessPriority::AboveNormal,
            tamed: false,
        });
        h.runtime
            .processes()
            .set_process_tamed(4100, "node.exe", Some("9999"), true, true)
            .unwrap();
        let tame_entry = h.runtime.list_audit_entries(1).unwrap()[0].clone();
        match &tame_entry.undo_action {
            Some(UndoAction::UntameProcesses { targets, .. }) => {
                let mut pids: Vec<u32> = targets.iter().map(|target| target.pid).collect();
                pids.sort_unstable();
                assert_eq!(pids, vec![4100, 4102]);
            }
            other => panic!("expected UntameProcesses undo action, got {other:?}"),
        }
        assert!(h.processes_platform.get(4102).unwrap().tamed);
        assert!(
            !h.processes_platform.get(4101).unwrap().tamed,
            "a child of the exited process must not be tamed with the one that reused its PID"
        );
        // Root exits before undo; child 4102 remains alive and should still be untamed.
        h.processes_platform.remove_pid(4100);
        let untame_res = h.runtime.undo_audit_entry(&tame_entry.id).unwrap();
        assert!(untame_res.summary.contains("1 of 2"));
        let child = h.processes_platform.get(4102).unwrap();
        assert!(!child.tamed);
        assert_eq!(child.priority, ProcessPriority::AboveNormal);
    }

    #[test]
    fn undo_module_toggle_fps_tracking_and_reject_non_undoable_entries() {
        let h = TestHarness::new(vec![]);

        // Module toggle undo
        h.runtime
            .set_module_enabled(ModuleId::Power, false)
            .unwrap();
        assert!(!h.runtime.bootstrap().unwrap().config.modules.power);
        let mod_entry = h.runtime.list_audit_entries(1).unwrap()[0].clone();
        h.runtime.undo_audit_entry(&mod_entry.id).unwrap();
        assert!(h.runtime.bootstrap().unwrap().config.modules.power);

        // FPS tracking undo
        h.runtime.set_fps_tracking(false).unwrap();
        assert!(!h.runtime.bootstrap().unwrap().config.monitor.fps_enabled);
        let fps_entry = h.runtime.list_audit_entries(1).unwrap()[0].clone();
        h.runtime.undo_audit_entry(&fps_entry.id).unwrap();
        assert!(h.runtime.bootstrap().unwrap().config.monitor.fps_enabled);

        // Non-undoable entry (e.g. settings.update) fails cleanly with InvalidInput
        let non_undoable = h.runtime.context().record_audit_returning(AuditEntry::new(
            "shell",
            "settings.update",
            "theme=Dark",
            false,
            AuditOutcome::Success,
        ));
        let err = h.runtime.undo_audit_entry(&non_undoable.id).unwrap_err();
        assert_eq!(err.code, ErrorCode::InvalidInput);

        // Tampered undo action with empty creation_time is rejected
        let empty_ct_err = h
            .runtime
            .execute_undo_action(&UndoAction::UntameProcesses {
                target_name: "node.exe".to_string(),
                targets: vec![PinnedProcessTarget {
                    pid: 4100,
                    process_name: "node.exe".to_string(),
                    creation_time: "   ".to_string(),
                }],
            })
            .unwrap_err();
        assert_eq!(empty_ct_err.code, ErrorCode::InvalidInput);
    }

    #[test]
    fn launch_at_sign_in_is_audited_once_per_change_and_undoable() {
        let h = TestHarness::new(vec![]);
        assert_eq!(h.runtime.launch_at_sign_in().unwrap(), LaunchAtSignIn::Off);

        let on = h.runtime.set_launch_at_sign_in(true).unwrap();
        assert_eq!(on, LaunchAtSignIn::On);
        // Asking again changes nothing, so it leaves no second entry.
        h.runtime.set_launch_at_sign_in(true).unwrap();
        let entries = h.runtime.list_audit_entries(10).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].module, "shell");
        assert_eq!(entries[0].action, "sign_in.enable");
        assert_eq!(
            entries[0].undo_action,
            Some(UndoAction::SetLaunchAtSignIn { enabled: false })
        );

        let undo = h.runtime.undo_audit_entry(&entries[0].id).unwrap();
        assert_eq!(undo.summary, "Caliber no longer starts at sign-in.");
        assert_eq!(h.runtime.launch_at_sign_in().unwrap(), LaunchAtSignIn::Off);
        assert_eq!(h.runtime.list_audit_entries(10).unwrap().len(), 2);
    }

    #[test]
    fn launch_at_sign_in_follows_startup_manager() {
        let h = TestHarness::new(vec![]);
        h.runtime.set_launch_at_sign_in(true).unwrap();

        let startup = h.runtime.hygiene().list_startup_entries().unwrap();
        let caliber = startup
            .entries
            .iter()
            .find(|e| e.name == "Caliber")
            .unwrap();
        assert!(caliber.enabled && caliber.can_modify);

        h.runtime
            .hygiene()
            .set_startup_entry_enabled(&caliber.id, false)
            .unwrap();
        assert_eq!(h.runtime.launch_at_sign_in().unwrap(), LaunchAtSignIn::Off);

        // Settings can turn it on again, and Startup Manager shows that.
        let on = h.runtime.set_launch_at_sign_in(true).unwrap();
        assert_eq!(on, LaunchAtSignIn::On);
        let startup = h.runtime.hygiene().list_startup_entries().unwrap();
        assert!(
            startup
                .entries
                .iter()
                .any(|e| e.id == caliber.id && e.enabled)
        );
    }

    #[test]
    fn execute_undo_action_start_keep_awake_restores_without_forward_audit() {
        let h = TestHarness::new(vec![]);
        assert!(h.runtime.list_audit_entries(10).unwrap().is_empty());

        let indefinite_summary = h
            .runtime
            .execute_undo_action(&UndoAction::StartKeepAwake {
                duration_minutes: None,
                keep_display_on: true,
            })
            .unwrap();
        assert!(indefinite_summary.contains("Keep Awake"));
        let snap_indef = h.runtime.power().snapshot().unwrap();
        assert!(snap_indef.keep_awake.active);
        assert_eq!(
            snap_indef.keep_awake.mode,
            crate::modules::power::types::KeepAwakeMode::Indefinite
        );
        assert!(snap_indef.keep_awake.keep_display_on);
        assert!(
            h.runtime.list_audit_entries(10).unwrap().is_empty(),
            "StartKeepAwake undo must not emit a duplicate forward keep_awake.start audit entry"
        );

        let timed_summary = h
            .runtime
            .execute_undo_action(&UndoAction::StartKeepAwake {
                duration_minutes: Some(30),
                keep_display_on: false,
            })
            .unwrap();
        assert!(timed_summary.contains("30m"));
        let snap_timed = h.runtime.power().snapshot().unwrap();
        assert!(snap_timed.keep_awake.active);
        assert_eq!(
            snap_timed.keep_awake.mode,
            crate::modules::power::types::KeepAwakeMode::Timed
        );
        assert_eq!(snap_timed.keep_awake.duration_minutes, Some(30));
        assert!(!snap_timed.keep_awake.keep_display_on);
        assert!(
            h.runtime.bootstrap().unwrap().config.power.keep_display_on,
            "StartKeepAwake undo must not mutate persisted config.power.keep_display_on"
        );
        assert!(
            h.runtime.list_audit_entries(10).unwrap().is_empty(),
            "StartKeepAwake undo must remain audit-silent"
        );
    }
}
