use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, RwLock};

use serde::{Deserialize, Serialize};
use specta::Type;

use crate::core::audit::{AuditEntry, AuditLog, AuditOutcome, UndoAction};
use crate::core::config::{
    AppConfig, ConfigNotice, ConfigStore, HygieneConfig, MonitorConfig, SessionProfilesConfig,
    SmartIdleConfig, ThemeMode,
};
use crate::core::error::{AppError, ErrorCode};
use crate::core::event_bus::{CoreEvent, EventBus, HotkeyStatus};
use crate::core::module::{ModuleContext, ModuleId, ModuleRegistry, ModuleStatus};
use crate::modules::hygiene::HygieneModule;
use crate::modules::monitor::MonitorModule;
use crate::modules::monitor::types::{FlightIncident, FpsSnapshot, MonitorTelemetryTick};
use crate::modules::power::PowerModule;
use crate::modules::power::types::{KeepAwakeState, PowerSnapshot};
use crate::modules::processes::ProcessesModule;
use crate::modules::processes::types::TameResult;
use crate::modules::register_default_modules;
use crate::runtime::session::{
    SessionKnobKind, SessionState, load_and_reconcile_recovered_session,
};
use crate::runtime::sign_in::SignInRegistration;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AppBootstrap {
    pub app_version: String,
    pub config: AppConfig,
    pub config_notice: Option<ConfigNotice>,
    pub modules: Vec<ModuleStatus>,
    pub hotkey_status: HotkeyStatus,
    pub session: SessionState,
}

/// Internal shared runtime state.
///
/// Lock acquisition order is strictly acyclic across the entire runtime:
/// `session_lock` -> `hotkey_update_lock` -> `config_write_lock` -> `ModuleRegistry.transition_lock`
/// -> `PowerModule.smart_idle_update_lock` / `MonitorModule.config_update_lock`
/// -> `PowerModule.op_gate` / `MonitorModule.op_gate` / `HygieneModule.startup_lock`
/// -> `{states, config, hotkey_status, session_state, module inner locks}` -> `AuditLog` / `EventBus`.
///
/// Note: `PowerModule::stop()` never acquires `smart_idle_update_lock` and
/// `MonitorModule::stop()` never acquires `config_update_lock` (only `op_gate.write()`),
/// keeping `shutdown()` (`transition_lock -> op_gate.write()`) strictly acyclic with
/// `AppRuntime::update_smart_idle()`, `persist_monitor_config()`, and `set_fps_tracking()`.
/// Session manual-override hooks always acquire `session_lock` strictly *after* lower
/// module/config locks have been released.
struct AppRuntimeInner {
    config_store: ConfigStore,
    config: RwLock<AppConfig>,
    config_write_lock: Mutex<()>,
    hotkey_update_lock: Mutex<()>,
    session_lock: Mutex<()>,
    active_session_path: PathBuf,
    mini_window_state_path: PathBuf,
    session_state: RwLock<SessionState>,
    in_flight_undos: Mutex<HashSet<String>>,
    hygiene_scan_gate: Arc<tokio::sync::Semaphore>,
    diagnostics_gate: Arc<tokio::sync::Semaphore>,
    calibration_gate: Arc<tokio::sync::Semaphore>,
    update_check_gate: Arc<tokio::sync::Semaphore>,
    update_install_gate: Arc<tokio::sync::Semaphore>,
    update_cancel_flag: Arc<AtomicBool>,
    config_notice: Option<ConfigNotice>,
    hotkey_status: RwLock<HotkeyStatus>,
    registry: ModuleRegistry,
    monitor: Arc<MonitorModule>,
    power: Arc<PowerModule>,
    processes: Arc<ProcessesModule>,
    hygiene: Arc<HygieneModule>,
    sign_in: SignInRegistration,
    context: ModuleContext,
    shutdown_done: AtomicBool,
}

#[derive(Clone)]
pub struct AppRuntime(Arc<AppRuntimeInner>);

impl AppRuntime {
    pub fn initialize(data_dir: &Path) -> Result<Self, AppError> {
        Self::build_runtime(data_dir, |config, registry| {
            let registered = register_default_modules(
                registry,
                config.monitor.clone(),
                config.power.clone(),
                config.hygiene.clone(),
                data_dir.to_path_buf(),
            );
            (
                registered.monitor,
                registered.power,
                registered.processes,
                registered.hygiene,
            )
        })
    }

    fn build_runtime(
        data_dir: &Path,
        register: impl FnOnce(
            &AppConfig,
            &mut ModuleRegistry,
        ) -> (
            Arc<MonitorModule>,
            Arc<PowerModule>,
            Arc<ProcessesModule>,
            Arc<HygieneModule>,
        ),
    ) -> Result<Self, AppError> {
        let config_store = ConfigStore::new(data_dir.join("config.json"));
        let loaded = config_store.load_or_init()?;
        let audit_log = Arc::new(AuditLog::new(data_dir.join("audit.jsonl")));
        let event_bus = EventBus::default();
        let context = ModuleContext {
            event_bus,
            audit_log,
        };

        let mut registry = ModuleRegistry::new();
        let (monitor, power, processes, hygiene) = register(&loaded.config, &mut registry);
        let _ = registry.sync_with_config(&loaded.config.modules, &context);

        let active_session_path = data_dir.join("active-session.json");
        let mini_window_state_path = data_dir.join("mini-window.json");
        let initial_session = load_and_reconcile_recovered_session(
            &active_session_path,
            &loaded.config,
            power.as_ref(),
            processes.as_ref(),
        );

        Ok(Self(Arc::new(AppRuntimeInner {
            config_store,
            config: RwLock::new(loaded.config),
            config_write_lock: Mutex::new(()),
            hotkey_update_lock: Mutex::new(()),
            session_lock: Mutex::new(()),
            active_session_path,
            mini_window_state_path,
            session_state: RwLock::new(initial_session),
            in_flight_undos: Mutex::new(HashSet::new()),
            hygiene_scan_gate: Arc::new(tokio::sync::Semaphore::new(1)),
            diagnostics_gate: Arc::new(tokio::sync::Semaphore::new(1)),
            calibration_gate: Arc::new(tokio::sync::Semaphore::new(1)),
            update_check_gate: Arc::new(tokio::sync::Semaphore::new(1)),
            update_install_gate: Arc::new(tokio::sync::Semaphore::new(1)),
            update_cancel_flag: Arc::new(AtomicBool::new(false)),
            config_notice: loaded.notice,
            hotkey_status: RwLock::new(HotkeyStatus::Disabled),
            registry,
            monitor,
            power,
            processes,
            sign_in: SignInRegistration::new(hygiene.platform()),
            hygiene,
            context,
            shutdown_done: AtomicBool::new(false),
        })))
    }

    pub fn event_bus(&self) -> EventBus {
        self.0.context.event_bus.clone()
    }

    pub fn monitor(&self) -> Arc<MonitorModule> {
        Arc::clone(&self.0.monitor)
    }

    pub fn power(&self) -> Arc<PowerModule> {
        Arc::clone(&self.0.power)
    }

    pub fn processes(&self) -> Arc<ProcessesModule> {
        Arc::clone(&self.0.processes)
    }

    pub fn hygiene(&self) -> Arc<HygieneModule> {
        Arc::clone(&self.0.hygiene)
    }

    pub fn hygiene_scan_gate(&self) -> Arc<tokio::sync::Semaphore> {
        Arc::clone(&self.0.hygiene_scan_gate)
    }

    pub fn diagnostics_gate(&self) -> Arc<tokio::sync::Semaphore> {
        Arc::clone(&self.0.diagnostics_gate)
    }

    pub fn calibration_gate(&self) -> Arc<tokio::sync::Semaphore> {
        Arc::clone(&self.0.calibration_gate)
    }

    pub fn update_check_gate(&self) -> Arc<tokio::sync::Semaphore> {
        Arc::clone(&self.0.update_check_gate)
    }

    pub fn update_install_gate(&self) -> Arc<tokio::sync::Semaphore> {
        Arc::clone(&self.0.update_install_gate)
    }

    pub fn update_cancel_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.0.update_cancel_flag)
    }

    pub fn cancel_update_download(&self) {
        self.0.update_cancel_flag.store(true, Ordering::Release);
    }

    pub fn record_update_install_audit(
        &self,
        version: &str,
        installer_name: &str,
        outcome: AuditOutcome,
        error_code: Option<ErrorCode>,
    ) {
        let mut entry = AuditEntry::new(
            "shell",
            "update.install",
            format!("v{version} ({installer_name})"),
            false,
            outcome,
        );
        if let Some(code) = error_code {
            entry = entry.with_error_code(code);
        }
        self.0.context.record_audit(entry);
    }

    pub fn set_calibration_dismissed(&self, dismissed: bool) -> Result<AppConfig, AppError> {
        let updated = self.mutate_config(|cfg| {
            cfg.calibration.dismissed = dismissed;
        })?;
        self.publish_config_updated(updated.clone());
        Ok(updated)
    }

    pub fn cached_power_snapshot(&self) -> Option<PowerSnapshot> {
        self.0.power.cached_snapshot()
    }

    pub fn cached_keep_awake_state(&self) -> Option<KeepAwakeState> {
        self.0.power.keep_awake_state()
    }

    pub fn is_power_enabled(&self) -> bool {
        self.0
            .config
            .read()
            .map(|cfg| cfg.modules.power)
            .unwrap_or(false)
    }

    pub fn cached_monitor_tick(&self) -> Option<MonitorTelemetryTick> {
        self.0.monitor.cached_tick()
    }

    pub fn cached_monitor_fps(&self) -> FpsSnapshot {
        self.0.monitor.cached_fps()
    }

    pub fn cached_monitor_incidents(&self) -> Vec<FlightIncident> {
        self.0.monitor.cached_incidents()
    }

    pub(crate) fn lock_hotkey_update(&self) -> MutexGuard<'_, ()> {
        self.0.hotkey_update_lock.lock().unwrap_or_else(|poisoned| {
            tracing::error!("AppRuntime hotkey_update_lock poisoned; recovering");
            poisoned.into_inner()
        })
    }

    pub fn palette_shortcut(&self) -> String {
        self.0
            .config
            .read()
            .map(|cfg| cfg.palette_shortcut.clone())
            .unwrap_or_default()
    }

    pub(crate) fn store_hotkey_status(&self, status: HotkeyStatus) -> bool {
        if let Ok(mut guard) = self.0.hotkey_status.write() {
            *guard = status;
            true
        } else {
            false
        }
    }

    pub(crate) fn publish_hotkey_status(&self, status: HotkeyStatus) {
        self.0
            .context
            .event_bus
            .publish(CoreEvent::HotkeyStatusChanged { status });
    }

    pub(crate) fn publish_config_updated(&self, config: AppConfig) {
        self.0.context.event_bus.publish(CoreEvent::ConfigUpdated {
            config: Box::new(config),
        });
    }

    pub fn set_hotkey_status(&self, status: HotkeyStatus) {
        if self.store_hotkey_status(status.clone()) {
            self.publish_hotkey_status(status);
        }
    }

    pub fn bootstrap(&self) -> Result<AppBootstrap, AppError> {
        // Intentionally avoids config_write_lock so UI bootstrap never stalls behind disk sync_all().
        let config = self
            .0
            .config
            .read()
            .map_err(|_| AppError::internal(ErrorCode::Internal, "Config lock poisoned"))?
            .clone();

        let hotkey_status = self
            .0
            .hotkey_status
            .read()
            .map_err(|_| AppError::internal(ErrorCode::Internal, "Hotkey status lock poisoned"))?
            .clone();

        let session = self.session_state();

        Ok(AppBootstrap {
            app_version: env!("CARGO_PKG_VERSION").to_string(),
            config,
            config_notice: self.0.config_notice.clone(),
            modules: self.0.registry.statuses(),
            hotkey_status,
            session,
        })
    }

    pub fn session_state(&self) -> SessionState {
        self.0
            .session_state
            .read()
            .unwrap_or_else(|poisoned| {
                tracing::error!("AppRuntime session_state read lock poisoned; recovering");
                poisoned.into_inner()
            })
            .clone()
    }

    pub(crate) fn lock_session(&self) -> MutexGuard<'_, ()> {
        self.0.session_lock.lock().unwrap_or_else(|poisoned| {
            tracing::error!("AppRuntime session_lock poisoned; recovering");
            poisoned.into_inner()
        })
    }

    pub(crate) fn active_session_path(&self) -> &Path {
        &self.0.active_session_path
    }

    pub(crate) fn mini_window_state_path(&self) -> &Path {
        &self.0.mini_window_state_path
    }

    pub fn current_theme(&self) -> ThemeMode {
        self.0
            .config
            .read()
            .map(|cfg| cfg.theme)
            .unwrap_or_default()
    }

    pub(crate) fn store_session_state(&self, next: SessionState) {
        let mut guard = self.0.session_state.write().unwrap_or_else(|poisoned| {
            tracing::error!("AppRuntime session_state write lock poisoned; recovering");
            poisoned.into_inner()
        });
        *guard = next;
    }

    pub(crate) fn current_config(&self) -> Result<AppConfig, AppError> {
        self.0
            .config
            .read()
            .map_err(|_| AppError::internal(ErrorCode::Internal, "Config lock poisoned"))
            .map(|cfg| cfg.clone())
    }

    pub fn persist_session_profiles(
        &self,
        profiles: SessionProfilesConfig,
    ) -> Result<AppConfig, AppError> {
        let sanitized = profiles.sanitized();
        let updated_config = self.mutate_config(|cfg| {
            cfg.sessions = sanitized.clone();
        })?;

        self.0.context.event_bus.publish(CoreEvent::ConfigUpdated {
            config: Box::new(updated_config.clone()),
        });
        self.0.context.record_audit(AuditEntry::new(
            "session",
            "session.profiles_update",
            format!(
                "focus={}, game={}, battery={}, present={}",
                sanitized.focus.tame_apps.len(),
                sanitized.game.tame_apps.len(),
                sanitized.battery.tame_apps.len(),
                sanitized.present.tame_apps.len(),
            ),
            false,
            AuditOutcome::Success,
        ));
        Ok(updated_config)
    }

    pub fn switch_power_plan(&self, plan_guid: &str) -> Result<PowerSnapshot, AppError> {
        let snapshot = self.0.power.switch_power_plan(plan_guid)?;
        let active_name = snapshot
            .plans
            .iter()
            .find(|p| p.is_active)
            .map(|p| p.name.as_str())
            .unwrap_or(plan_guid);
        self.mark_session_knob_overridden(
            SessionKnobKind::PowerPlan,
            format!("Changed manually to {active_name}."),
        );
        Ok(snapshot)
    }

    pub fn stop_keep_awake(&self) -> Result<PowerSnapshot, AppError> {
        let snapshot = self.0.power.stop_keep_awake()?;
        self.mark_session_knob_overridden(
            SessionKnobKind::KeepAwake,
            "Keep Awake stopped manually.".to_string(),
        );
        Ok(snapshot)
    }

    pub fn set_process_tamed(
        &self,
        pid: u32,
        expected_name: &str,
        expected_creation_time: Option<&str>,
        tamed: bool,
        include_children: bool,
    ) -> Result<TameResult, AppError> {
        let (result, affected_targets) = self.0.processes.set_process_tamed_with_targets(
            pid,
            expected_name,
            expected_creation_time,
            tamed,
            include_children,
        )?;
        if !tamed && !affected_targets.is_empty() {
            self.mark_session_processes_overridden(&affected_targets);
        }
        Ok(result)
    }

    pub fn tame_processes_by_name(&self, query: &str, tamed: bool) -> Result<TameResult, AppError> {
        let (result, affected_targets) = self
            .0
            .processes
            .tame_processes_by_name_with_targets(query, tamed)?;
        if !tamed && !affected_targets.is_empty() {
            self.mark_session_processes_overridden(&affected_targets);
        }
        Ok(result)
    }

    pub fn set_module_enabled(
        &self,
        module: ModuleId,
        enabled: bool,
    ) -> Result<ModuleStatus, AppError> {
        self.set_module_enabled_internal(module, enabled, true)
    }

    pub(crate) fn set_module_enabled_internal(
        &self,
        module: ModuleId,
        enabled: bool,
        record_audit: bool,
    ) -> Result<ModuleStatus, AppError> {
        let action = if enabled {
            "module.enable"
        } else {
            "module.disable"
        };

        let transition_result: Result<(ModuleStatus, AppConfig), AppError> = {
            let config_guard = self.lock_config_write();
            let previously_enabled = self
                .0
                .config
                .read()
                .map_err(|_| AppError::internal(ErrorCode::Internal, "Config lock poisoned"))?
                .modules
                .is_enabled(module);

            match self
                .0
                .registry
                .set_enabled(module, enabled, &self.0.context)
            {
                Ok(status) => match self.mutate_config_locked(&config_guard, |cfg| {
                    cfg.modules.set_enabled(module, enabled);
                }) {
                    Ok(updated_config) => Ok((status, updated_config)),
                    Err(save_err) => {
                        if previously_enabled != enabled
                            && let Err(rollback_err) = self.0.registry.set_enabled(
                                module,
                                previously_enabled,
                                &self.0.context,
                            )
                        {
                            tracing::error!(
                                module = module.as_str(),
                                error = %rollback_err,
                                "Failed to roll back module state after config persistence error"
                            );
                        }
                        Err(save_err)
                    }
                },
                Err(err) => Err(err),
            }
        };

        match transition_result {
            Ok((status, updated_config)) => {
                self.0.context.event_bus.publish(CoreEvent::ConfigUpdated {
                    config: Box::new(updated_config),
                });

                if record_audit {
                    let entry = AuditEntry::new(
                        "shell",
                        action,
                        module.as_str(),
                        false,
                        AuditOutcome::Success,
                    )
                    .with_undo_hint(format!(
                        "{} '{}' in Settings",
                        if enabled { "Disable" } else { "Enable" },
                        module.display_name()
                    ))
                    .with_undo_action(UndoAction::SetModuleEnabled {
                        module,
                        enabled: !enabled,
                    });
                    self.0.context.record_audit(entry);
                }

                Ok(status)
            }
            Err(err) => {
                if record_audit {
                    let entry = AuditEntry::new(
                        "shell",
                        action,
                        module.as_str(),
                        false,
                        AuditOutcome::Failed,
                    )
                    .with_error_code(err.code);
                    self.0.context.record_audit(entry);
                }
                Err(err)
            }
        }
    }

    pub fn update_shell_settings(
        &self,
        theme: ThemeMode,
        start_minimized: bool,
    ) -> Result<AppConfig, AppError> {
        let updated_config = self.mutate_config(|cfg| {
            cfg.theme = theme;
            cfg.start_minimized = start_minimized;
        })?;

        self.0.context.event_bus.publish(CoreEvent::ConfigUpdated {
            config: Box::new(updated_config.clone()),
        });

        self.0.context.record_audit(AuditEntry::new(
            "shell",
            "settings.update",
            format!("theme={theme:?}, start_minimized={start_minimized}"),
            false,
            AuditOutcome::Success,
        ));

        Ok(updated_config)
    }

    pub fn start_keep_awake(
        &self,
        duration_minutes: Option<u32>,
        keep_display_on: bool,
    ) -> Result<PowerSnapshot, AppError> {
        let (snapshot, persisted_config) = {
            // Serialize Keep Awake activation + preference persistence under `config_write_lock`
            // so concurrent calls or Power disable cannot interleave with rollback.
            let config_guard = self.lock_config_write();
            let snapshot = self
                .0
                .power
                .start_keep_awake(duration_minutes, keep_display_on)?;
            match self.mutate_config_if_changed_locked(&config_guard, |cfg| {
                if cfg.power.keep_display_on == keep_display_on {
                    return false;
                }
                cfg.power.keep_display_on = keep_display_on;
                true
            }) {
                Ok(updated) => (snapshot, updated),
                Err(err) => {
                    if let Err(stop_err) = self.0.power.stop_keep_awake() {
                        tracing::error!(
                            error = %stop_err,
                            "Failed to roll back Keep Awake after display preference persistence error"
                        );
                    }
                    return Err(err);
                }
            }
        };

        if let Some(updated_config) = persisted_config {
            self.0.context.event_bus.publish(CoreEvent::ConfigUpdated {
                config: Box::new(updated_config),
            });
        }
        self.mark_session_knob_overridden(
            SessionKnobKind::KeepAwake,
            "Keep Awake updated manually.".to_string(),
        );
        Ok(snapshot)
    }

    pub fn set_keep_awake_display(&self, keep_display_on: bool) -> Result<PowerSnapshot, AppError> {
        let (snapshot, persisted_config) = {
            let config_guard = self.lock_config_write();
            let prev_display = self
                .0
                .config
                .read()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .power
                .keep_display_on;
            let snapshot = self.0.power.set_keep_awake_display(keep_display_on)?;
            match self.mutate_config_if_changed_locked(&config_guard, |cfg| {
                if cfg.power.keep_display_on == keep_display_on {
                    return false;
                }
                cfg.power.keep_display_on = keep_display_on;
                true
            }) {
                Ok(updated) => (snapshot, updated),
                Err(err) => {
                    if let Err(rollback_err) = self.0.power.set_keep_awake_display(prev_display) {
                        tracing::error!(
                            error = %rollback_err,
                            "Failed to roll back Keep Awake display flag after persistence error"
                        );
                    }
                    return Err(err);
                }
            }
        };

        if let Some(updated_config) = persisted_config {
            self.0.context.event_bus.publish(CoreEvent::ConfigUpdated {
                config: Box::new(updated_config),
            });
        }
        if snapshot.keep_awake.active {
            self.mark_session_knob_overridden(
                SessionKnobKind::KeepAwake,
                "Keep Awake display setting updated manually.".to_string(),
            );
        }
        Ok(snapshot)
    }

    pub fn update_smart_idle(&self, config: SmartIdleConfig) -> Result<PowerSnapshot, AppError> {
        let mut persisted_config: Option<AppConfig> = None;
        let snapshot = {
            let config_guard = self.lock_config_write();
            self.0
                .power
                .update_smart_idle_with_persist(config, |next| {
                    let updated = self.mutate_config_locked(&config_guard, |cfg| {
                        cfg.power.smart_idle = next;
                    })?;
                    persisted_config = Some(updated);
                    Ok(())
                })?
        };

        if let Some(updated_config) = persisted_config {
            self.0.context.event_bus.publish(CoreEvent::ConfigUpdated {
                config: Box::new(updated_config),
            });
        }
        Ok(snapshot)
    }

    pub fn persist_hygiene_config(
        &self,
        hygiene_config: HygieneConfig,
    ) -> Result<AppConfig, AppError> {
        let sanitized = hygiene_config.sanitized();
        let updated_config = {
            let config_guard = self.lock_config_write();
            let updated = self.mutate_config_locked(&config_guard, |cfg| {
                cfg.hygiene = sanitized.clone();
            })?;
            self.0.hygiene.update_config(sanitized.clone());
            updated
        };

        self.0.context.event_bus.publish(CoreEvent::ConfigUpdated {
            config: Box::new(updated_config.clone()),
        });
        self.0.context.record_audit(AuditEntry::new(
            "hygiene",
            "settings.update",
            format!(
                "roots={}, stale_days={}, temp_age_h={}, radar_mb={}, radar_roots={}",
                sanitized.project_scan_roots.len(),
                sanitized.stale_days,
                sanitized.temp_min_age_hours,
                sanitized.radar_threshold_mb,
                sanitized.radar_extra_roots.len(),
            ),
            false,
            AuditOutcome::Success,
        ));
        Ok(updated_config)
    }

    pub fn persist_monitor_config(
        &self,
        monitor_config: MonitorConfig,
    ) -> Result<AppConfig, AppError> {
        let sanitized = monitor_config.sanitized();
        let (previous_fps_enabled, updated_config) = {
            let config_guard = self.lock_config_write();
            let previous_fps_enabled = self
                .0
                .config
                .read()
                .map_err(|_| AppError::internal(ErrorCode::Internal, "Config lock poisoned"))?
                .monitor
                .fps_enabled;
            let updated = self
                .0
                .monitor
                .update_config_with_persist(sanitized.clone(), |next| {
                    self.mutate_config_locked(&config_guard, |cfg| {
                        cfg.monitor = next.clone();
                    })
                })?;
            (previous_fps_enabled, updated)
        };

        self.0.context.event_bus.publish(CoreEvent::ConfigUpdated {
            config: Box::new(updated_config.clone()),
        });
        self.0.context.record_audit(AuditEntry::new(
            "monitor",
            "settings.update",
            format!(
                "interval={}ms, sensors={}, acpi={}, fps={}, prometheus={} (:{})",
                sanitized.sample_interval_ms,
                sanitized.sensors_enabled,
                sanitized.acpi_thermal_fallback,
                sanitized.fps_enabled,
                sanitized.prometheus_enabled,
                sanitized.prometheus_port,
            ),
            false,
            AuditOutcome::Success,
        ));
        if previous_fps_enabled != updated_config.monitor.fps_enabled {
            self.mark_session_knob_overridden(
                SessionKnobKind::FpsTracking,
                format!(
                    "FPS tracking {} manually.",
                    if updated_config.monitor.fps_enabled {
                        "enabled"
                    } else {
                        "disabled"
                    }
                ),
            );
        }
        Ok(updated_config)
    }

    pub fn set_fps_tracking(&self, enabled: bool) -> Result<FpsSnapshot, AppError> {
        self.set_fps_tracking_internal(enabled, true)
    }

    pub(crate) fn set_fps_tracking_internal(
        &self,
        enabled: bool,
        record_audit: bool,
    ) -> Result<FpsSnapshot, AppError> {
        let mut persisted_config: Option<AppConfig> = None;
        let snapshot = {
            let config_guard = self.lock_config_write();
            self.0
                .monitor
                .set_fps_tracking_with_persist(enabled, |next_enabled| {
                    let updated = self.mutate_config_locked(&config_guard, |cfg| {
                        cfg.monitor.fps_enabled = next_enabled;
                    })?;
                    persisted_config = Some(updated);
                    Ok(())
                })?
        };

        if let Some(updated_config) = persisted_config {
            self.0.context.event_bus.publish(CoreEvent::ConfigUpdated {
                config: Box::new(updated_config),
            });
        }

        if record_audit {
            let action = if enabled { "fps.enable" } else { "fps.disable" };
            let undo_hint = if enabled {
                "Disable FPS tracking in Monitor"
            } else {
                "Enable FPS tracking in Monitor"
            };
            self.0.context.record_audit(
                AuditEntry::new(
                    "monitor",
                    action,
                    format!("fps_enabled={enabled}"),
                    false,
                    AuditOutcome::Success,
                )
                .with_undo_hint(undo_hint)
                .with_undo_action(UndoAction::SetFpsTracking { enabled: !enabled }),
            );
            self.mark_session_knob_overridden(
                SessionKnobKind::FpsTracking,
                format!(
                    "FPS tracking {} manually.",
                    if enabled { "enabled" } else { "disabled" }
                ),
            );
        }
        Ok(snapshot)
    }

    pub(crate) fn save_palette_shortcut(
        &self,
        next_shortcut: String,
    ) -> Result<AppConfig, AppError> {
        self.mutate_config(|cfg| {
            cfg.palette_shortcut = next_shortcut;
        })
    }

    pub fn list_audit_entries(&self, limit: usize) -> Result<Vec<AuditEntry>, AppError> {
        self.0.context.audit_log.recent(limit)
    }

    pub(crate) fn sign_in_registration(&self) -> &SignInRegistration {
        &self.0.sign_in
    }

    pub(crate) fn context(&self) -> &ModuleContext {
        &self.0.context
    }

    pub(crate) fn try_begin_undo(&self, entry_id: &str) -> Result<bool, AppError> {
        let mut set = self
            .0
            .in_flight_undos
            .lock()
            .map_err(|_| AppError::internal(ErrorCode::Internal, "Undo lock poisoned"))?;
        Ok(set.insert(entry_id.to_string()))
    }

    pub(crate) fn finish_undo(&self, entry_id: &str) {
        if let Ok(mut set) = self.0.in_flight_undos.lock() {
            set.remove(entry_id);
        }
    }

    #[cfg(test)]
    pub(crate) fn initialize_with_modules(
        data_dir: &Path,
        monitor: Arc<MonitorModule>,
        power: Arc<PowerModule>,
        processes: Arc<ProcessesModule>,
        hygiene: Arc<HygieneModule>,
    ) -> Result<Self, AppError> {
        Self::build_runtime(data_dir, |_config, registry| {
            registry.register(Arc::clone(&monitor) as Arc<dyn crate::core::module::Module>);
            registry.register(Arc::clone(&power) as Arc<dyn crate::core::module::Module>);
            registry.register(Arc::clone(&processes) as Arc<dyn crate::core::module::Module>);
            registry.register(Arc::clone(&hygiene) as Arc<dyn crate::core::module::Module>);
            (monitor, power, processes, hygiene)
        })
    }

    pub fn should_start_minimized(&self) -> bool {
        self.0
            .config
            .read()
            .map(|cfg| cfg.start_minimized)
            .unwrap_or(false)
    }

    pub fn shutdown(&self) {
        if self
            .0
            .shutdown_done
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return;
        }
        self.0.registry.stop_all_reverse();
    }

    fn lock_config_write(&self) -> MutexGuard<'_, ()> {
        self.0.config_write_lock.lock().unwrap_or_else(|poisoned| {
            tracing::error!("AppRuntime config_write_lock poisoned; recovering");
            poisoned.into_inner()
        })
    }

    fn mutate_config(&self, apply: impl FnOnce(&mut AppConfig)) -> Result<AppConfig, AppError> {
        let guard = self.lock_config_write();
        self.mutate_config_locked(&guard, apply)
    }

    fn mutate_config_locked(
        &self,
        guard: &MutexGuard<'_, ()>,
        apply: impl FnOnce(&mut AppConfig),
    ) -> Result<AppConfig, AppError> {
        self.mutate_config_if_changed_locked(guard, |cfg| {
            apply(cfg);
            true
        })?
        .ok_or_else(|| {
            AppError::internal(
                ErrorCode::Internal,
                "Unconditional config mutation unexpectedly returned no change",
            )
        })
    }

    fn mutate_config_if_changed_locked(
        &self,
        _guard: &MutexGuard<'_, ()>,
        apply: impl FnOnce(&mut AppConfig) -> bool,
    ) -> Result<Option<AppConfig>, AppError> {
        let updated = {
            let mut next = self
                .0
                .config
                .read()
                .map_err(|_| AppError::internal(ErrorCode::Internal, "Config lock poisoned"))?
                .clone();
            if !apply(&mut next) {
                return Ok(None);
            }
            next
        };

        self.0.config_store.save(&updated)?;

        {
            let mut guard = self
                .0
                .config
                .write()
                .map_err(|_| AppError::internal(ErrorCode::Internal, "Config lock poisoned"))?;
            *guard = updated.clone();
        }

        Ok(Some(updated))
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::{Arc, Barrier};
    use std::thread;

    use tempfile::TempDir;

    use crate::core::config::{ConfigStore, HygieneConfig, SmartIdleAction};
    use crate::core::module::ModuleHealth;

    use super::*;

    #[test]
    fn runtime_toggle_persists_config_and_records_audit_entry() {
        let dir = TempDir::new().unwrap();
        let runtime = AppRuntime::initialize(dir.path()).unwrap();

        let boot = runtime.bootstrap().unwrap();
        assert_eq!(boot.modules.len(), 4);
        assert!(boot.config.modules.hygiene);

        let disabled = runtime
            .set_module_enabled(ModuleId::Hygiene, false)
            .unwrap();
        assert!(!disabled.enabled);
        assert_eq!(disabled.health, ModuleHealth::Disabled);

        let entries = runtime.list_audit_entries(10).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].action, "module.disable");
        assert_eq!(entries[0].target, "hygiene");

        // Re-initializing from disk preserves disabled state
        drop(runtime);
        let reloaded = AppRuntime::initialize(dir.path()).unwrap();
        let reloaded_boot = reloaded.bootstrap().unwrap();
        assert!(!reloaded_boot.config.modules.hygiene);
        let hygiene = reloaded_boot
            .modules
            .iter()
            .find(|m| m.id == ModuleId::Hygiene)
            .unwrap();
        assert_eq!(hygiene.health, ModuleHealth::Disabled);
    }

    #[test]
    fn runtime_updates_shell_settings_and_smart_idle_config() {
        let dir = TempDir::new().unwrap();
        let runtime = AppRuntime::initialize(dir.path()).unwrap();

        let updated = runtime
            .update_shell_settings(ThemeMode::Light, true)
            .unwrap();
        assert_eq!(updated.theme, ThemeMode::Light);
        assert!(updated.start_minimized);

        let snap = runtime
            .update_smart_idle(SmartIdleConfig {
                enabled: true,
                idle_minutes: 20,
                max_cpu_percent: 12,
                max_net_kbps: 75,
                action: SmartIdleAction::DisplayOff,
            })
            .unwrap();
        assert!(snap.smart_idle.config.enabled);
        assert_eq!(snap.smart_idle.config.idle_minutes, 20);
        let persisted = runtime.bootstrap().unwrap().config.power.smart_idle;
        assert_eq!(persisted, snap.smart_idle.config);
        assert!(runtime.power().is_smart_idle_watcher_running());

        let entries = runtime.list_audit_entries(5).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].action, "smart_idle.update");
        assert_eq!(entries[1].action, "settings.update");

        runtime.shutdown();
        assert!(!runtime.power().has_active_workers());
    }

    #[test]
    fn concurrent_mutate_config_is_linearizable_and_matches_disk() {
        let dir = TempDir::new().unwrap();
        let runtime = Arc::new(AppRuntime::initialize(dir.path()).unwrap());
        let config_path = dir.path().join("config.json");

        for round in 0..8_u32 {
            let target_theme = if round % 2 == 0 {
                ThemeMode::Light
            } else {
                ThemeMode::System
            };
            let target_start_minimized = round % 2 == 0;
            let target_hygiene_enabled = round % 2 == 1;

            let barrier = Arc::new(Barrier::new(2));

            let rt_shell = Arc::clone(&runtime);
            let b_shell = Arc::clone(&barrier);
            let shell_handle = thread::spawn(move || {
                b_shell.wait();
                rt_shell
                    .update_shell_settings(target_theme, target_start_minimized)
                    .unwrap();
            });

            let rt_module = Arc::clone(&runtime);
            let b_module = Arc::clone(&barrier);
            let module_handle = thread::spawn(move || {
                b_module.wait();
                rt_module
                    .set_module_enabled(ModuleId::Hygiene, target_hygiene_enabled)
                    .unwrap();
            });

            shell_handle.join().unwrap();
            module_handle.join().unwrap();

            let in_memory = runtime.bootstrap().unwrap().config;
            let on_disk = ConfigStore::new(config_path.clone())
                .load_or_init()
                .unwrap()
                .config;

            assert_eq!(
                in_memory.theme, target_theme,
                "round {round}: lost theme update under concurrency"
            );
            assert_eq!(
                in_memory.start_minimized, target_start_minimized,
                "round {round}: lost start_minimized update under concurrency"
            );
            assert_eq!(
                in_memory.modules.hygiene, target_hygiene_enabled,
                "round {round}: lost module toggle under concurrency"
            );
            assert_eq!(
                in_memory, on_disk,
                "round {round}: in-memory config diverged from disk"
            );
        }
    }

    #[test]
    fn shutdown_is_idempotent_when_invoked_multiple_times() {
        let dir = TempDir::new().unwrap();
        let runtime = AppRuntime::initialize(dir.path()).unwrap();

        runtime.shutdown();
        runtime.shutdown();
        runtime.shutdown();

        let boot = runtime.bootstrap().unwrap();
        assert!(
            boot.modules
                .iter()
                .all(|m| !m.enabled && m.health == ModuleHealth::Disabled)
        );
        assert!(runtime.set_module_enabled(ModuleId::Hygiene, true).is_err());
    }

    #[test]
    fn persist_hygiene_config_does_not_mutate_module_when_disk_write_fails() {
        let dir = TempDir::new().unwrap();
        let runtime = AppRuntime::initialize(dir.path()).unwrap();
        let prior_config = runtime.bootstrap().unwrap().config.hygiene;

        // Replace config.json with a directory so atomic_write_json rename fails with ConfigIo.
        let config_path = dir.path().join("config.json");
        fs::remove_file(&config_path).unwrap();
        fs::create_dir(&config_path).unwrap();

        let bad_root = dir
            .path()
            .join("nonexistent-project-root")
            .to_string_lossy()
            .into_owned();
        let err = runtime
            .persist_hygiene_config(HygieneConfig {
                project_scan_roots: vec![bad_root],
                stale_days: 30,
                ..HygieneConfig::default()
            })
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::ConfigIo);

        assert_eq!(runtime.bootstrap().unwrap().config.hygiene, prior_config);

        // Scanning with empty target filter and project artifacts enabled inspects HygieneModule's
        // live internal config: if HygieneModule had mutated before disk save failed, the invalid
        // root would appear in scan warnings.
        let scan = runtime
            .hygiene()
            .scan_caches(crate::modules::hygiene::types::CacheScanOptions {
                target_ids: Some(Vec::new()),
                include_project_artifacts: true,
                include_space_radar: false,
            })
            .unwrap();
        assert!(
            scan.warnings.is_empty(),
            "HygieneModule internal config must not mutate when disk persistence fails; warnings={:?}",
            scan.warnings
        );
    }

    #[test]
    fn set_module_enabled_rolls_back_registry_when_disk_write_fails() {
        let dir = TempDir::new().unwrap();
        let runtime = AppRuntime::initialize(dir.path()).unwrap();

        let config_path = dir.path().join("config.json");
        fs::remove_file(&config_path).unwrap();
        fs::create_dir(&config_path).unwrap();

        let err = runtime
            .set_module_enabled(ModuleId::Hygiene, false)
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::ConfigIo);

        let boot = runtime.bootstrap().unwrap();
        assert!(boot.config.modules.hygiene);
        let hygiene = boot
            .modules
            .iter()
            .find(|m| m.id == ModuleId::Hygiene)
            .unwrap();
        assert!(hygiene.enabled);
        assert_eq!(hygiene.health, ModuleHealth::Running);
        assert!(
            runtime
                .hygiene()
                .scan_caches(crate::modules::hygiene::types::CacheScanOptions {
                    target_ids: Some(Vec::new()),
                    include_project_artifacts: false,
                    include_space_radar: false,
                })
                .is_ok(),
            "Hygiene module must remain active after rollback"
        );
    }

    #[test]
    fn cloned_runtime_shares_state_and_keep_display_preference_skips_noop_writes() {
        let dir = TempDir::new().unwrap();
        let runtime = AppRuntime::initialize(dir.path()).unwrap();
        let cloned = runtime.clone();
        let mut rx = runtime.event_bus().subscribe();

        // Default keep_display_on is true; starting with true again does not emit ConfigUpdated.
        cloned.start_keep_awake(Some(30), true).unwrap();
        let mut saw_config_event = false;
        while let Ok(ev) = rx.try_recv() {
            if matches!(ev, CoreEvent::ConfigUpdated { .. }) {
                saw_config_event = true;
            }
        }
        assert!(
            !saw_config_event,
            "unchanged keep_display_on must not emit ConfigUpdated"
        );

        // Switching keep_display_on to false mutates shared state visible through both handles and publishes once.
        cloned.start_keep_awake(Some(30), false).unwrap();
        assert!(!runtime.bootstrap().unwrap().config.power.keep_display_on);
        let mut updated_events = 0usize;
        while let Ok(ev) = rx.try_recv() {
            if let CoreEvent::ConfigUpdated { config } = ev {
                assert!(!config.power.keep_display_on);
                updated_events += 1;
            }
        }
        assert_eq!(updated_events, 1);
        runtime.shutdown();
    }

    #[test]
    fn set_hotkey_status_updates_state_and_publishes_core_event() {
        let dir = TempDir::new().unwrap();
        let runtime = AppRuntime::initialize(dir.path()).unwrap();
        let mut rx = runtime.event_bus().subscribe();

        let status = HotkeyStatus::Conflict {
            shortcut: "Alt+Space".to_string(),
            reason: "Already claimed".to_string(),
        };
        runtime.set_hotkey_status(status.clone());

        assert_eq!(runtime.bootstrap().unwrap().hotkey_status, status);
        let mut hotkey_events = 0usize;
        while let Ok(ev) = rx.try_recv() {
            if let CoreEvent::HotkeyStatusChanged { status: ev_status } = ev {
                assert_eq!(ev_status, status);
                hotkey_events += 1;
            }
        }
        assert_eq!(hotkey_events, 1);
        runtime.shutdown();
    }

    #[test]
    fn concurrent_update_smart_idle_keeps_persisted_config_live_status_and_watcher_in_sync() {
        let dir = TempDir::new().unwrap();
        let runtime = Arc::new(AppRuntime::initialize(dir.path()).unwrap());
        let config_path = dir.path().join("config.json");

        for round in 0..6_u32 {
            let candidates = [
                SmartIdleConfig {
                    enabled: true,
                    idle_minutes: 10 + round,
                    max_cpu_percent: 10,
                    max_net_kbps: 40,
                    action: SmartIdleAction::DisplayOff,
                },
                SmartIdleConfig {
                    enabled: false,
                    idle_minutes: 20 + round,
                    max_cpu_percent: 15,
                    max_net_kbps: 80,
                    action: SmartIdleAction::Sleep,
                },
                SmartIdleConfig {
                    enabled: true,
                    idle_minutes: 30 + round,
                    max_cpu_percent: 25,
                    max_net_kbps: 120,
                    action: SmartIdleAction::Sleep,
                },
                SmartIdleConfig {
                    enabled: false,
                    idle_minutes: 40 + round,
                    max_cpu_percent: 5,
                    max_net_kbps: 20,
                    action: SmartIdleAction::DisplayOff,
                },
            ];

            let barrier = Arc::new(Barrier::new(candidates.len()));
            let handles: Vec<_> = candidates
                .into_iter()
                .map(|cfg| {
                    let rt = Arc::clone(&runtime);
                    let b = Arc::clone(&barrier);
                    thread::spawn(move || {
                        b.wait();
                        rt.update_smart_idle(cfg).unwrap();
                    })
                })
                .collect();

            for handle in handles {
                handle.join().unwrap();
            }

            let in_memory = runtime.bootstrap().unwrap().config.power.smart_idle;
            let on_disk = ConfigStore::new(config_path.clone())
                .load_or_init()
                .unwrap()
                .config
                .power
                .smart_idle;
            let live = runtime.power().snapshot().unwrap().smart_idle;

            assert_eq!(
                in_memory, on_disk,
                "round {round}: in-memory Smart Idle config diverged from config.json"
            );
            assert_eq!(
                in_memory, live.config,
                "round {round}: persisted Smart Idle config diverged from live PowerModule engine"
            );
            assert_eq!(
                runtime.power().is_smart_idle_watcher_running(),
                live.config.enabled,
                "round {round}: Smart Idle watcher thread state diverged from live config.enabled"
            );
        }

        runtime.shutdown();
        assert!(
            !runtime.power().has_active_workers(),
            "zero PowerModule worker threads may remain active after shutdown()"
        );
    }

    #[test]
    fn runtime_power_tray_accessors_track_module_enabled_and_keep_awake() {
        let dir = TempDir::new().unwrap();
        let runtime = AppRuntime::initialize(dir.path()).unwrap();

        assert!(runtime.is_power_enabled());
        let initial = runtime.cached_keep_awake_state().unwrap();
        assert!(!initial.active);

        runtime.start_keep_awake(Some(30), true).unwrap();
        let active = runtime.cached_keep_awake_state().unwrap();
        assert!(active.active);

        runtime.set_module_enabled(ModuleId::Power, false).unwrap();
        assert!(!runtime.is_power_enabled());
        assert!(runtime.cached_keep_awake_state().is_none());

        runtime.shutdown();
    }

    mod prop_tests {
        use std::collections::HashSet;
        use std::sync::{Arc, Barrier};
        use std::thread;

        use proptest::prelude::*;
        use tempfile::TempDir;

        use super::*;

        #[derive(Debug, Clone)]
        enum ConfigMutation {
            Theme(ThemeMode),
            StartMinimized(bool),
            PaletteShortcut(String),
            KeepDisplayOn(bool),
            HygieneStaleDays(u32),
            ModuleEnabled(ModuleId, bool),
        }

        impl ConfigMutation {
            fn apply(&self, cfg: &mut AppConfig) {
                match self {
                    Self::Theme(theme) => cfg.theme = *theme,
                    Self::StartMinimized(val) => cfg.start_minimized = *val,
                    Self::PaletteShortcut(sc) => cfg.palette_shortcut = sc.clone(),
                    Self::KeepDisplayOn(val) => cfg.power.keep_display_on = *val,
                    Self::HygieneStaleDays(days) => cfg.hygiene.stale_days = *days,
                    Self::ModuleEnabled(id, enabled) => cfg.modules.set_enabled(*id, *enabled),
                }
            }
        }

        fn config_mutation_strategy() -> impl Strategy<Value = ConfigMutation> {
            prop_oneof![
                prop::sample::select(vec![ThemeMode::Dark, ThemeMode::Light, ThemeMode::System])
                    .prop_map(ConfigMutation::Theme),
                any::<bool>().prop_map(ConfigMutation::StartMinimized),
                prop::sample::select(vec![
                    "Alt+Space".to_string(),
                    "Ctrl+Alt+Space".to_string(),
                    "Ctrl+Shift+K".to_string(),
                ])
                .prop_map(ConfigMutation::PaletteShortcut),
                any::<bool>().prop_map(ConfigMutation::KeepDisplayOn),
                (1_u32..=365).prop_map(ConfigMutation::HygieneStaleDays),
                (
                    prop::sample::select(vec![
                        ModuleId::Monitor,
                        ModuleId::Power,
                        ModuleId::Processes,
                        ModuleId::Hygiene,
                    ]),
                    any::<bool>(),
                )
                    .prop_map(|(id, enabled)| ConfigMutation::ModuleEnabled(id, enabled)),
            ]
        }

        fn assert_field_linearizable<T: Eq + std::fmt::Debug>(
            field_name: &str,
            actual: &T,
            initial: &T,
            per_thread_last_writes: &[Option<T>],
        ) -> Result<(), TestCaseError> {
            let writers: Vec<&T> = per_thread_last_writes
                .iter()
                .filter_map(Option::as_ref)
                .collect();
            match writers.as_slice() {
                [] => prop_assert_eq!(
                    actual,
                    initial,
                    "unmodified field '{}' unexpectedly changed",
                    field_name
                ),
                [only] => prop_assert_eq!(
                    actual,
                    *only,
                    "single-writer field '{}' suffered a lost update",
                    field_name
                ),
                many => prop_assert!(
                    many.contains(&actual),
                    "multi-writer field '{}' final value {:?} did not match any thread's last write {:?}",
                    field_name,
                    actual,
                    many
                ),
            }
            Ok(())
        }

        proptest! {
            #![proptest_config(ProptestConfig {
                failure_persistence: None,
                cases: 12,
                ..ProptestConfig::default()
            })]

            #[test]
            fn prop_concurrent_mutate_config_is_linearizable(
                thread_ops in prop::collection::vec(
                    prop::collection::vec(config_mutation_strategy(), 1..=2),
                    2..=4,
                )
            ) {
                let dir = TempDir::new().unwrap();
                let runtime = Arc::new(AppRuntime::initialize(dir.path()).unwrap());
                let initial = runtime.bootstrap().unwrap().config;
                let config_path = dir.path().join("config.json");

                let barrier = Arc::new(Barrier::new(thread_ops.len()));
                let mut handles = Vec::with_capacity(thread_ops.len());
                for ops in &thread_ops {
                    let rt = Arc::clone(&runtime);
                    let b = Arc::clone(&barrier);
                    let owned_ops = ops.clone();
                    handles.push(thread::spawn(move || {
                        b.wait();
                        let mut last_snapshot = None;
                        for op in &owned_ops {
                            let updated = rt.mutate_config(|cfg| op.apply(cfg))?;
                            last_snapshot = Some(updated);
                        }
                        Ok::<Option<AppConfig>, AppError>(last_snapshot)
                    }));
                }

                let mut thread_last_snapshots = Vec::with_capacity(handles.len());
                for handle in handles {
                    let result = handle
                        .join()
                        .expect("concurrent mutate_config worker thread must not panic");
                    let snapshot = result.expect("concurrent mutate_config must return zero errors");
                    if let Some(cfg) = snapshot {
                        thread_last_snapshots.push(cfg);
                    }
                }

                let in_memory = runtime.bootstrap().unwrap().config;
                let loaded = ConfigStore::new(config_path)
                    .load_or_init()
                    .expect("config.json must reload cleanly after concurrent mutations");

                prop_assert!(loaded.notice.is_none());
                prop_assert_eq!(&in_memory, &loaded.config);
                prop_assert!(
                    thread_last_snapshots.contains(&in_memory),
                    "final config must equal the last linearized thread snapshot"
                );

                let last_themes: Vec<_> = thread_ops
                    .iter()
                    .map(|ops| {
                        ops.iter().rev().find_map(|op| match op {
                            ConfigMutation::Theme(v) => Some(*v),
                            _ => None,
                        })
                    })
                    .collect();
                assert_field_linearizable("theme", &in_memory.theme, &initial.theme, &last_themes)?;

                let last_start_min: Vec<_> = thread_ops
                    .iter()
                    .map(|ops| {
                        ops.iter().rev().find_map(|op| match op {
                            ConfigMutation::StartMinimized(v) => Some(*v),
                            _ => None,
                        })
                    })
                    .collect();
                assert_field_linearizable(
                    "start_minimized",
                    &in_memory.start_minimized,
                    &initial.start_minimized,
                    &last_start_min,
                )?;

                let last_shortcuts: Vec<_> = thread_ops
                    .iter()
                    .map(|ops| {
                        ops.iter().rev().find_map(|op| match op {
                            ConfigMutation::PaletteShortcut(v) => Some(v.clone()),
                            _ => None,
                        })
                    })
                    .collect();
                assert_field_linearizable(
                    "palette_shortcut",
                    &in_memory.palette_shortcut,
                    &initial.palette_shortcut,
                    &last_shortcuts,
                )?;

                let last_keep_display: Vec<_> = thread_ops
                    .iter()
                    .map(|ops| {
                        ops.iter().rev().find_map(|op| match op {
                            ConfigMutation::KeepDisplayOn(v) => Some(*v),
                            _ => None,
                        })
                    })
                    .collect();
                assert_field_linearizable(
                    "power.keep_display_on",
                    &in_memory.power.keep_display_on,
                    &initial.power.keep_display_on,
                    &last_keep_display,
                )?;

                let last_stale_days: Vec<_> = thread_ops
                    .iter()
                    .map(|ops| {
                        ops.iter().rev().find_map(|op| match op {
                            ConfigMutation::HygieneStaleDays(v) => Some(*v),
                            _ => None,
                        })
                    })
                    .collect();
                assert_field_linearizable(
                    "hygiene.stale_days",
                    &in_memory.hygiene.stale_days,
                    &initial.hygiene.stale_days,
                    &last_stale_days,
                )?;

                for module_id in [
                    ModuleId::Monitor,
                    ModuleId::Power,
                    ModuleId::Processes,
                    ModuleId::Hygiene,
                ] {
                    let last_enabled: Vec<_> = thread_ops
                        .iter()
                        .map(|ops| {
                            ops.iter().rev().find_map(|op| match op {
                                ConfigMutation::ModuleEnabled(id, v) if *id == module_id => {
                                    Some(*v)
                                }
                                _ => None,
                            })
                        })
                        .collect();
                    assert_field_linearizable(
                        module_id.as_str(),
                        &in_memory.modules.is_enabled(module_id),
                        &initial.modules.is_enabled(module_id),
                        &last_enabled,
                    )?;
                }

                // Zero leftover .tmp files in the config directory.
                let leftover_tmps: HashSet<_> = fs::read_dir(dir.path())
                    .unwrap()
                    .filter_map(Result::ok)
                    .filter(|entry| {
                        entry
                            .path()
                            .extension()
                            .and_then(|ext| ext.to_str())
                            .is_some_and(|ext| ext.eq_ignore_ascii_case("tmp"))
                    })
                    .map(|entry| entry.file_name())
                    .collect();
                prop_assert!(
                    leftover_tmps.is_empty(),
                    "leftover .tmp files found after concurrent mutate_config: {:?}",
                    leftover_tmps
                );

                runtime.shutdown();
            }
        }
    }

    #[test]
    fn disabled_monitor_holds_zero_workers_and_allows_config_persistence_without_starting() {
        let dir = TempDir::new().unwrap();
        let runtime = AppRuntime::initialize(dir.path()).unwrap();
        let config_path = dir.path().join("config.json");

        // Disable Monitor and assert zero active workers
        let disabled = runtime
            .set_module_enabled(ModuleId::Monitor, false)
            .unwrap();
        assert!(!disabled.enabled);
        assert_eq!(disabled.health, ModuleHealth::Disabled);
        assert!(!runtime.monitor().has_active_workers());

        // Persisting config while disabled succeeds, sanitizes bounds, writes v5 to disk,
        // and spawns ZERO workers.
        let updated = runtime
            .persist_monitor_config(MonitorConfig {
                sample_interval_ms: 100, // clamped to 500
                sensors_enabled: false,
                acpi_thermal_fallback: false,
                fps_enabled: true,
                prometheus_enabled: true,
                prometheus_port: 80, // clamped to 1024
            })
            .unwrap();
        assert_eq!(
            updated.schema_version,
            crate::core::config::CONFIG_SCHEMA_VERSION
        );
        assert_eq!(updated.monitor.sample_interval_ms, 500);
        assert_eq!(updated.monitor.prometheus_port, 1024);
        assert!(updated.monitor.fps_enabled);
        assert!(updated.monitor.prometheus_enabled);
        assert!(
            !runtime.monitor().has_active_workers(),
            "Updating Monitor config while disabled must spawn zero workers"
        );

        let on_disk = ConfigStore::new(config_path).load_or_init().unwrap().config;
        assert_eq!(on_disk.monitor, updated.monitor);

        // Active-only Monitor operations reject with ModuleDisabled without mutating config.
        assert_eq!(
            runtime.monitor().snapshot().unwrap_err().code,
            ErrorCode::ModuleDisabled
        );
        assert_eq!(
            runtime.set_fps_tracking(false).unwrap_err().code,
            ErrorCode::ModuleDisabled
        );
        assert_eq!(
            runtime.monitor().resume_fps_tracking().unwrap_err().code,
            ErrorCode::ModuleDisabled
        );
        assert!(runtime.bootstrap().unwrap().config.monitor.fps_enabled);

        runtime.shutdown();
    }

    #[test]
    fn persist_monitor_config_does_not_mutate_module_when_disk_write_fails() {
        let dir = TempDir::new().unwrap();
        let runtime = AppRuntime::initialize(dir.path()).unwrap();
        let prior_config = runtime.bootstrap().unwrap().config.monitor;
        let prior_prometheus = runtime.monitor().snapshot().unwrap().prometheus;

        // Replace config.json with a directory so atomic_write_json fails with ConfigIo.
        let config_path = dir.path().join("config.json");
        fs::remove_file(&config_path).unwrap();
        fs::create_dir(&config_path).unwrap();

        let err = runtime
            .persist_monitor_config(MonitorConfig {
                sample_interval_ms: 2_500,
                sensors_enabled: false,
                acpi_thermal_fallback: false,
                fps_enabled: true,
                prometheus_enabled: true,
                prometheus_port: 9465,
            })
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::ConfigIo);

        assert_eq!(runtime.bootstrap().unwrap().config.monitor, prior_config);
        let live_snapshot = runtime.monitor().snapshot().unwrap();
        assert_eq!(live_snapshot.config, prior_config);
        assert_eq!(live_snapshot.prometheus, prior_prometheus);
        assert!(!live_snapshot.fps.enabled);

        runtime.shutdown();
    }

    #[test]
    fn active_set_fps_tracking_persists_audits_and_rolls_back_on_disk_failure() {
        use crate::modules::monitor::types::FpsState;

        let dir = TempDir::new().unwrap();
        let runtime = AppRuntime::initialize(dir.path()).unwrap();
        let config_path = dir.path().join("config.json");
        let mut rx = runtime.event_bus().subscribe();

        // Monitor starts enabled by default with FPS tracking disabled.
        let boot = runtime.bootstrap().unwrap();
        assert!(boot.config.modules.monitor);
        assert!(!boot.config.monitor.fps_enabled);

        // Enable FPS tracking on an active MonitorModule.
        let enabled_snap = runtime.set_fps_tracking(true).unwrap();
        assert!(enabled_snap.enabled);
        assert!(runtime.bootstrap().unwrap().config.monitor.fps_enabled);
        let on_disk_enabled = ConfigStore::new(config_path.clone())
            .load_or_init()
            .unwrap()
            .config;
        assert!(on_disk_enabled.monitor.fps_enabled);

        let mut saw_enable_event = false;
        while let Ok(ev) = rx.try_recv() {
            if let CoreEvent::ConfigUpdated { config } = ev
                && config.monitor.fps_enabled
            {
                saw_enable_event = true;
            }
        }
        assert!(
            saw_enable_event,
            "expected CoreEvent::ConfigUpdated after enabling FPS tracking"
        );

        let entries_after_enable = runtime.list_audit_entries(5).unwrap();
        assert_eq!(entries_after_enable[0].module, "monitor");
        assert_eq!(entries_after_enable[0].action, "fps.enable");
        assert_eq!(entries_after_enable[0].outcome, AuditOutcome::Success);

        // Disable FPS tracking on an active MonitorModule.
        let disabled_snap = runtime.set_fps_tracking(false).unwrap();
        assert!(!disabled_snap.enabled);
        assert_eq!(disabled_snap.status, FpsState::Disabled);
        assert!(!runtime.bootstrap().unwrap().config.monitor.fps_enabled);
        let on_disk_disabled = ConfigStore::new(config_path.clone())
            .load_or_init()
            .unwrap()
            .config;
        assert!(!on_disk_disabled.monitor.fps_enabled);

        let mut saw_disable_event = false;
        while let Ok(ev) = rx.try_recv() {
            if let CoreEvent::ConfigUpdated { config } = ev
                && !config.monitor.fps_enabled
            {
                saw_disable_event = true;
            }
        }
        assert!(
            saw_disable_event,
            "expected CoreEvent::ConfigUpdated after disabling FPS tracking"
        );

        let entries_after_disable = runtime.list_audit_entries(5).unwrap();
        assert_eq!(entries_after_disable[0].module, "monitor");
        assert_eq!(entries_after_disable[0].action, "fps.disable");
        assert_eq!(entries_after_disable[0].outcome, AuditOutcome::Success);

        // Disk-write failure leaves both persisted config and live FPS engine rolled back.
        fs::remove_file(&config_path).unwrap();
        fs::create_dir(&config_path).unwrap();

        let err = runtime.set_fps_tracking(true).unwrap_err();
        assert_eq!(err.code, ErrorCode::ConfigIo);
        assert!(!runtime.bootstrap().unwrap().config.monitor.fps_enabled);
        assert!(!runtime.monitor().cached_fps().enabled);
        assert!(!runtime.monitor().snapshot().unwrap().fps.enabled);

        runtime.shutdown();
        assert!(!runtime.monitor().has_active_workers());
    }

    #[test]
    fn active_persist_monitor_config_updates_interval_and_prometheus_live() {
        use std::net::TcpListener;

        use crate::modules::monitor::types::PrometheusStatus;

        let free_port = {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            listener.local_addr().unwrap().port()
        };
        assert!(free_port >= 1024);

        let dir = TempDir::new().unwrap();
        let runtime = AppRuntime::initialize(dir.path()).unwrap();
        let config_path = dir.path().join("config.json");
        let mut rx = runtime.event_bus().subscribe();

        let updated = runtime
            .persist_monitor_config(MonitorConfig {
                sample_interval_ms: 2_000,
                sensors_enabled: true,
                acpi_thermal_fallback: true,
                fps_enabled: false,
                prometheus_enabled: true,
                prometheus_port: free_port,
            })
            .unwrap();
        assert_eq!(updated.monitor.sample_interval_ms, 2_000);
        assert!(updated.monitor.prometheus_enabled);
        assert_eq!(updated.monitor.prometheus_port, free_port);

        let on_disk = ConfigStore::new(config_path.clone())
            .load_or_init()
            .unwrap()
            .config;
        assert_eq!(on_disk.monitor, updated.monitor);

        let mut saw_config_event = false;
        while let Ok(ev) = rx.try_recv() {
            if let CoreEvent::ConfigUpdated { config } = ev
                && config.monitor == updated.monitor
            {
                saw_config_event = true;
            }
        }
        assert!(
            saw_config_event,
            "expected CoreEvent::ConfigUpdated for active persist_monitor_config"
        );

        let live = runtime.monitor().snapshot().unwrap();
        assert_eq!(live.config, updated.monitor);
        assert_eq!(
            live.prometheus,
            PrometheusStatus::Listening {
                url: format!("http://127.0.0.1:{free_port}/metrics"),
                port: free_port,
            }
        );

        let audit = runtime.list_audit_entries(5).unwrap();
        assert_eq!(audit[0].module, "monitor");
        assert_eq!(audit[0].action, "settings.update");
        assert_eq!(audit[0].outcome, AuditOutcome::Success);

        // Disabling Prometheus and lowering sample interval updates the active module cleanly.
        let updated_off = runtime
            .persist_monitor_config(MonitorConfig {
                sample_interval_ms: 500,
                sensors_enabled: true,
                acpi_thermal_fallback: true,
                fps_enabled: false,
                prometheus_enabled: false,
                prometheus_port: free_port,
            })
            .unwrap();
        assert_eq!(updated_off.monitor.sample_interval_ms, 500);
        assert!(!updated_off.monitor.prometheus_enabled);

        let live_off = runtime.monitor().snapshot().unwrap();
        assert_eq!(live_off.config, updated_off.monitor);
        assert_eq!(live_off.prometheus, PrometheusStatus::Disabled);

        runtime.shutdown();
        assert!(!runtime.monitor().has_active_workers());
    }

    #[test]
    fn start_keep_awake_does_not_mutate_config_when_disabled_or_invalid() {
        let dir = TempDir::new().unwrap();
        let runtime = AppRuntime::initialize(dir.path()).unwrap();

        // Invalid duration must not persist keep_display_on = false.
        let invalid_err = runtime.start_keep_awake(Some(0), false).unwrap_err();
        assert_eq!(invalid_err.code, ErrorCode::InvalidInput);
        assert!(runtime.bootstrap().unwrap().config.power.keep_display_on);

        // Disabled Power module must not persist keep_display_on = false.
        runtime.set_module_enabled(ModuleId::Power, false).unwrap();
        let disabled_err = runtime.start_keep_awake(Some(30), false).unwrap_err();
        assert_eq!(disabled_err.code, ErrorCode::ModuleDisabled);
        assert!(runtime.bootstrap().unwrap().config.power.keep_display_on);
        runtime.shutdown();
    }

    #[test]
    fn start_keep_awake_stops_session_when_disk_persistence_fails() {
        let dir = TempDir::new().unwrap();
        let runtime = AppRuntime::initialize(dir.path()).unwrap();

        // Replace config.json with a directory so saving keep_display_on = false fails.
        let config_path = dir.path().join("config.json");
        fs::remove_file(&config_path).unwrap();
        fs::create_dir(&config_path).unwrap();

        let err = runtime.start_keep_awake(Some(30), false).unwrap_err();
        assert_eq!(err.code, ErrorCode::ConfigIo);
        assert!(
            !runtime.power().snapshot().unwrap().keep_awake.active,
            "Keep Awake must be rolled back and stopped when disk persistence fails"
        );
        assert!(runtime.bootstrap().unwrap().config.power.keep_display_on);
        runtime.shutdown();
    }

    #[test]
    fn set_keep_awake_display_preserves_expires_at_and_rolls_back_on_disk_failure() {
        let dir = TempDir::new().unwrap();
        let runtime = AppRuntime::initialize(dir.path()).unwrap();

        let started = runtime.start_keep_awake(Some(30), true).unwrap();
        assert!(started.keep_awake.active);
        assert!(started.keep_awake.keep_display_on);
        let original_expires_at = started.keep_awake.expires_at.clone();
        assert!(original_expires_at.is_some());

        // Toggling display off persists config and keeps the exact original expires_at.
        let updated = runtime.set_keep_awake_display(false).unwrap();
        assert!(updated.keep_awake.active);
        assert!(!updated.keep_awake.keep_display_on);
        assert_eq!(updated.keep_awake.expires_at, original_expires_at);
        assert!(!runtime.bootstrap().unwrap().config.power.keep_display_on);

        // Replace config.json with a directory so saving keep_display_on = true fails and rolls back.
        let config_path = dir.path().join("config.json");
        fs::remove_file(&config_path).unwrap();
        fs::create_dir(&config_path).unwrap();

        let err = runtime.set_keep_awake_display(true).unwrap_err();
        assert_eq!(err.code, ErrorCode::ConfigIo);
        let after_rollback = runtime.power().snapshot().unwrap();
        assert!(after_rollback.keep_awake.active);
        assert!(!after_rollback.keep_awake.keep_display_on);
        assert_eq!(after_rollback.keep_awake.expires_at, original_expires_at);
        assert!(!runtime.bootstrap().unwrap().config.power.keep_display_on);
        runtime.shutdown();
    }

    #[test]
    fn update_smart_idle_blocking_writes_single_audit_and_rejects_disabled_without_config_mutation()
    {
        let dir = TempDir::new().unwrap();
        let runtime = AppRuntime::initialize(dir.path()).unwrap();
        let config_path = dir.path().join("config.json");

        // Active update persists sanitized config and writes exactly one AuditEntry.
        let snapshot = runtime
            .update_smart_idle(SmartIdleConfig {
                enabled: false,
                idle_minutes: 25,
                max_cpu_percent: 15,
                max_net_kbps: 100,
                action: SmartIdleAction::Sleep,
            })
            .unwrap();
        assert_eq!(snapshot.smart_idle.config.idle_minutes, 25);
        let on_disk = ConfigStore::new(config_path).load_or_init().unwrap().config;
        assert_eq!(on_disk.power.smart_idle.idle_minutes, 25);

        let entries = runtime.list_audit_entries(10).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].action, "smart_idle.update");
        assert_eq!(entries[0].outcome, AuditOutcome::Success);

        // Disabled Power module rejects Smart Idle update without mutating config.
        runtime.set_module_enabled(ModuleId::Power, false).unwrap();
        let before_count = runtime.list_audit_entries(10).unwrap().len();
        let err = runtime
            .update_smart_idle(SmartIdleConfig {
                enabled: true,
                idle_minutes: 45,
                max_cpu_percent: 5,
                max_net_kbps: 20,
                action: SmartIdleAction::DisplayOff,
            })
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::ModuleDisabled);
        assert_eq!(
            runtime
                .bootstrap()
                .unwrap()
                .config
                .power
                .smart_idle
                .idle_minutes,
            25
        );
        assert_eq!(runtime.list_audit_entries(10).unwrap().len(), before_count);
        runtime.shutdown();
    }

    #[test]
    fn set_calibration_dismissed_persists_and_publishes_config_updated_without_audit_noise() {
        let dir = TempDir::new().unwrap();
        let runtime = AppRuntime::initialize(dir.path()).unwrap();
        let config_path = dir.path().join("config.json");
        let mut rx = runtime.event_bus().subscribe();

        assert!(!runtime.bootstrap().unwrap().config.calibration.dismissed);

        let updated = runtime.set_calibration_dismissed(true).unwrap();
        assert!(updated.calibration.dismissed);
        let on_disk = ConfigStore::new(config_path.clone())
            .load_or_init()
            .unwrap()
            .config;
        assert!(on_disk.calibration.dismissed);
        let mut config_events = 0usize;
        while let Ok(ev) = rx.try_recv() {
            match ev {
                CoreEvent::ConfigUpdated { config } => {
                    assert_eq!(*config, updated);
                    config_events += 1;
                }
                CoreEvent::AuditEntryRecorded { .. } => {
                    panic!("dismissing calibration must not emit AuditEntryRecorded");
                }
                _ => {}
            }
        }
        assert_eq!(config_events, 1);
        assert!(
            runtime.list_audit_entries(10).unwrap().is_empty(),
            "dismissing calibration must not pollute AuditLog"
        );

        let restored = runtime.set_calibration_dismissed(false).unwrap();
        assert!(!restored.calibration.dismissed);
        let on_disk_restored = ConfigStore::new(config_path).load_or_init().unwrap().config;
        assert!(!on_disk_restored.calibration.dismissed);
        let mut restored_config_events = 0usize;
        while let Ok(ev) = rx.try_recv() {
            match ev {
                CoreEvent::ConfigUpdated { config } => {
                    assert_eq!(*config, restored);
                    restored_config_events += 1;
                }
                CoreEvent::AuditEntryRecorded { .. } => {
                    panic!("restoring calibration must not emit AuditEntryRecorded");
                }
                _ => {}
            }
        }
        assert_eq!(restored_config_events, 1);
        runtime.shutdown();
    }
}
