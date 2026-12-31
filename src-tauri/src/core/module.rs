use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, RwLock, RwLockReadGuard, RwLockWriteGuard};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use specta::Type;

use crate::core::audit::{AuditEntry, AuditLog};
use crate::core::config::ModulesConfig;
use crate::core::error::{AppError, ErrorCode};
use crate::core::event_bus::{CoreEvent, EventBus};

/// Workers stop within milliseconds, so a longer stop at quit is worth a line in the log.
const SLOW_STOP: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum ModuleId {
    Monitor,
    Power,
    Processes,
    Hygiene,
}

impl ModuleId {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Monitor => "monitor",
            Self::Power => "power",
            Self::Processes => "processes",
            Self::Hygiene => "hygiene",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Monitor => "Monitor",
            Self::Power => "Power",
            Self::Processes => "Processes",
            Self::Hygiene => "Hygiene",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum ModuleHealth {
    Disabled,
    Running,
    Degraded { reason: String },
    Error { code: ErrorCode, message: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ModuleStatus {
    pub id: ModuleId,
    pub name: String,
    pub enabled: bool,
    pub health: ModuleHealth,
}

#[derive(Clone)]
pub struct ModuleContext {
    pub event_bus: EventBus,
    pub audit_log: Arc<AuditLog>,
}

impl std::fmt::Debug for ModuleContext {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ModuleContext").finish_non_exhaustive()
    }
}

impl ModuleContext {
    pub fn record_audit(&self, entry: AuditEntry) {
        let _ = self.record_audit_returning(entry);
    }

    pub fn record_audit_returning(&self, entry: AuditEntry) -> AuditEntry {
        let module = entry.module.clone();
        let action = entry.action.clone();
        match self.audit_log.record(entry.clone()) {
            Ok(saved) => {
                self.event_bus.publish(CoreEvent::AuditEntryRecorded {
                    entry: Box::new(saved.clone()),
                });
                saved
            }
            Err(err) => {
                tracing::warn!(
                    module = %module,
                    action = %action,
                    error = %err,
                    "Failed to persist audit log entry"
                );
                entry
            }
        }
    }
}

/// Shared single source of truth for a module's active state and [`ModuleContext`].
#[derive(Default)]
pub struct ModuleLifecycle {
    context: RwLock<Option<ModuleContext>>,
}

impl ModuleLifecycle {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn start(&self, ctx: &ModuleContext) {
        let mut guard = self.context.write().unwrap_or_else(|poisoned| {
            tracing::error!("ModuleLifecycle write lock poisoned; recovering");
            poisoned.into_inner()
        });
        *guard = Some(ctx.clone());
    }

    pub fn stop(&self) {
        let mut guard = self.context.write().unwrap_or_else(|poisoned| {
            tracing::error!("ModuleLifecycle write lock poisoned; recovering");
            poisoned.into_inner()
        });
        *guard = None;
    }

    pub fn is_active(&self) -> bool {
        self.context
            .read()
            .unwrap_or_else(|poisoned| {
                tracing::error!("ModuleLifecycle read lock poisoned; recovering");
                poisoned.into_inner()
            })
            .is_some()
    }

    pub fn context(&self) -> Option<ModuleContext> {
        self.context
            .read()
            .unwrap_or_else(|poisoned| {
                tracing::error!("ModuleLifecycle read lock poisoned; recovering");
                poisoned.into_inner()
            })
            .clone()
    }

    pub fn ensure_active(&self, display_name: &str) -> Result<ModuleContext, AppError> {
        self.context()
            .ok_or_else(|| AppError::module_disabled(display_name))
    }
}

pub trait Module: Send + Sync {
    fn id(&self) -> ModuleId;

    fn display_name(&self) -> &'static str {
        self.id().display_name()
    }

    fn start(&self, ctx: &ModuleContext) -> Result<(), AppError>;
    fn stop(&self) -> Result<(), AppError>;
    fn health(&self) -> ModuleHealth;
}

#[derive(Debug, Clone)]
struct ModuleRuntimeState {
    enabled: bool,
    active: bool,
    last_error: Option<(ErrorCode, String)>,
}

pub struct ModuleRegistry {
    order: Vec<ModuleId>,
    modules: HashMap<ModuleId, Arc<dyn Module>>,
    states: RwLock<HashMap<ModuleId, ModuleRuntimeState>>,
    transition_lock: Mutex<()>,
    shutting_down: AtomicBool,
}

impl ModuleRegistry {
    pub fn new() -> Self {
        Self {
            order: Vec::new(),
            modules: HashMap::new(),
            states: RwLock::new(HashMap::new()),
            transition_lock: Mutex::new(()),
            shutting_down: AtomicBool::new(false),
        }
    }

    pub fn register(&mut self, module: Arc<dyn Module>) {
        let id = module.id();
        if !self.modules.contains_key(&id) {
            self.order.push(id);
        }
        self.modules.insert(id, module);
        self.write_states().insert(
            id,
            ModuleRuntimeState {
                enabled: false,
                active: false,
                last_error: None,
            },
        );
    }

    pub fn sync_with_config(&self, cfg: &ModulesConfig, ctx: &ModuleContext) -> Vec<ModuleStatus> {
        let guard = self.lock_transitions();
        let mut results = Vec::with_capacity(self.order.len());
        for &id in &self.order {
            let desired = cfg.is_enabled(id);
            match self.set_enabled_locked(&guard, id, desired, ctx) {
                Ok(status) => results.push(status),
                Err(err) => {
                    tracing::error!(
                        module = id.as_str(),
                        error = %err,
                        "Module failed during startup sync"
                    );
                    if let Some(status) = self.status_for(id) {
                        results.push(status);
                    }
                }
            }
        }
        results
    }

    pub fn set_enabled(
        &self,
        id: ModuleId,
        enabled: bool,
        ctx: &ModuleContext,
    ) -> Result<ModuleStatus, AppError> {
        let guard = self.lock_transitions();
        self.set_enabled_locked(&guard, id, enabled, ctx)
    }

    fn set_enabled_locked(
        &self,
        _guard: &MutexGuard<'_, ()>,
        id: ModuleId,
        enabled: bool,
        ctx: &ModuleContext,
    ) -> Result<ModuleStatus, AppError> {
        if enabled && self.shutting_down.load(Ordering::Acquire) {
            return Err(AppError::unavailable(
                "Application is shutting down; modules cannot be enabled.",
            ));
        }

        let module = self.modules.get(&id).cloned().ok_or_else(|| {
            AppError::user(
                ErrorCode::ModuleNotFound,
                format!("Module '{}' is not registered", id.as_str()),
            )
        })?;

        let currently_active = self.read_states().get(&id).is_some_and(|s| s.active);

        if enabled && !currently_active {
            match module.start(ctx) {
                Ok(()) => {
                    self.update_state(id, true, true, None);
                }
                Err(err) => {
                    self.update_state(id, true, false, Some((err.code, err.message.clone())));
                    let health = ModuleHealth::Error {
                        code: err.code,
                        message: err.message.clone(),
                    };
                    ctx.event_bus
                        .publish(CoreEvent::ModuleHealthChanged { module: id, health });
                    return Err(err);
                }
            }
        } else if !enabled && currently_active {
            match module.stop() {
                Ok(()) => {
                    self.update_state(id, false, false, None);
                }
                Err(err) => {
                    self.update_state(id, false, true, Some((err.code, err.message.clone())));
                    let health = ModuleHealth::Error {
                        code: err.code,
                        message: err.message.clone(),
                    };
                    ctx.event_bus
                        .publish(CoreEvent::ModuleHealthChanged { module: id, health });
                    return Err(err);
                }
            }
        } else if enabled {
            // Already active (including recovery after a failed stop()):
            // clear any stale error and restore enabled = true without double-starting.
            self.update_state(id, true, true, None);
        } else {
            self.update_state(id, false, false, None);
        }

        let status = self.status_for(id).ok_or_else(|| {
            AppError::internal(ErrorCode::ModuleNotFound, "Module status missing")
        })?;
        ctx.event_bus.publish(CoreEvent::ModuleHealthChanged {
            module: id,
            health: status.health.clone(),
        });

        Ok(status)
    }

    pub fn statuses(&self) -> Vec<ModuleStatus> {
        let snapshot: Vec<(ModuleId, ModuleRuntimeState)> = {
            let states = self.read_states();
            self.order
                .iter()
                .filter_map(|&id| states.get(&id).cloned().map(|state| (id, state)))
                .collect()
        };

        snapshot
            .into_iter()
            .filter_map(|(id, state)| {
                let module = self.modules.get(&id)?;
                Some(build_module_status(id, module.as_ref(), &state))
            })
            .collect()
    }

    pub fn stop_all_reverse(&self) {
        let _guard = self.lock_transitions();
        self.shutting_down.store(true, Ordering::Release);

        for &id in self.order.iter().rev() {
            let is_active = self.read_states().get(&id).is_some_and(|st| st.active);
            if !is_active {
                continue;
            }

            if let Some(module) = self.modules.get(&id) {
                let started = Instant::now();
                if let Err(err) = module.stop() {
                    tracing::error!(
                        module = id.as_str(),
                        error = %err,
                        "Failed to stop module during shutdown"
                    );
                }
                let elapsed = started.elapsed();
                if elapsed >= SLOW_STOP {
                    tracing::warn!(
                        module = id.as_str(),
                        elapsed_ms = elapsed.as_millis(),
                        "Module was slow to stop during shutdown"
                    );
                }
                self.update_state(id, false, false, None);
            }
        }
    }

    fn status_for(&self, id: ModuleId) -> Option<ModuleStatus> {
        let module = self.modules.get(&id)?;
        let state = self.read_states().get(&id)?.clone();
        Some(build_module_status(id, module.as_ref(), &state))
    }

    fn update_state(
        &self,
        id: ModuleId,
        enabled: bool,
        active: bool,
        last_error: Option<(ErrorCode, String)>,
    ) {
        self.write_states().insert(
            id,
            ModuleRuntimeState {
                enabled,
                active,
                last_error,
            },
        );
    }

    fn read_states(&self) -> RwLockReadGuard<'_, HashMap<ModuleId, ModuleRuntimeState>> {
        self.states.read().unwrap_or_else(|poisoned| {
            tracing::error!("ModuleRegistry states read lock poisoned; recovering");
            poisoned.into_inner()
        })
    }

    fn write_states(&self) -> RwLockWriteGuard<'_, HashMap<ModuleId, ModuleRuntimeState>> {
        self.states.write().unwrap_or_else(|poisoned| {
            tracing::error!("ModuleRegistry states write lock poisoned; recovering");
            poisoned.into_inner()
        })
    }

    fn lock_transitions(&self) -> MutexGuard<'_, ()> {
        self.transition_lock.lock().unwrap_or_else(|poisoned| {
            tracing::error!("ModuleRegistry transition lock poisoned; recovering");
            poisoned.into_inner()
        })
    }
}

fn build_module_status(
    id: ModuleId,
    module: &dyn Module,
    state: &ModuleRuntimeState,
) -> ModuleStatus {
    let health = if let Some((code, message)) = &state.last_error {
        ModuleHealth::Error {
            code: *code,
            message: message.clone(),
        }
    } else if !state.enabled {
        ModuleHealth::Disabled
    } else {
        module.health()
    };

    ModuleStatus {
        id,
        name: module.display_name().to_string(),
        enabled: state.enabled,
        health,
    }
}

impl Default for ModuleRegistry {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    use tempfile::TempDir;

    use crate::core::audit::AuditOutcome;

    use super::*;

    struct TestModule {
        id: ModuleId,
        fail_start: bool,
        fail_stop: AtomicBool,
        running: AtomicBool,
        starts: AtomicUsize,
        stops: AtomicUsize,
        stop_log: Arc<Mutex<Vec<ModuleId>>>,
    }

    impl TestModule {
        fn new(id: ModuleId, fail_start: bool, stop_log: Arc<Mutex<Vec<ModuleId>>>) -> Self {
            Self {
                id,
                fail_start,
                fail_stop: AtomicBool::new(false),
                running: AtomicBool::new(false),
                starts: AtomicUsize::new(0),
                stops: AtomicUsize::new(0),
                stop_log,
            }
        }
    }

    impl Module for TestModule {
        fn id(&self) -> ModuleId {
            self.id
        }

        fn start(&self, _ctx: &ModuleContext) -> Result<(), AppError> {
            self.starts.fetch_add(1, Ordering::SeqCst);
            if self.fail_start {
                return Err(AppError::internal(
                    ErrorCode::ModuleStartFailed,
                    "simulated failure",
                ));
            }
            self.running.store(true, Ordering::SeqCst);
            Ok(())
        }

        fn stop(&self) -> Result<(), AppError> {
            self.stops.fetch_add(1, Ordering::SeqCst);
            if self.fail_stop.load(Ordering::SeqCst) {
                return Err(AppError::internal(
                    ErrorCode::ModuleStopFailed,
                    "simulated stop failure",
                ));
            }
            self.running.store(false, Ordering::SeqCst);
            self.stop_log.lock().unwrap().push(self.id);
            Ok(())
        }

        fn health(&self) -> ModuleHealth {
            if self.running.load(Ordering::SeqCst) {
                ModuleHealth::Running
            } else {
                ModuleHealth::Disabled
            }
        }
    }

    fn test_context(dir: &TempDir) -> ModuleContext {
        ModuleContext {
            event_bus: EventBus::default(),
            audit_log: Arc::new(AuditLog::new(dir.path().join("audit.jsonl"))),
        }
    }

    #[test]
    fn disabled_module_never_starts_and_toggles_are_idempotent() {
        let dir = TempDir::new().unwrap();
        let ctx = test_context(&dir);
        let stop_log = Arc::new(Mutex::new(Vec::new()));

        let power = Arc::new(TestModule::new(ModuleId::Power, false, stop_log));
        let mut registry = ModuleRegistry::new();
        registry.register(power.clone());

        let cfg = ModulesConfig {
            power: false,
            ..Default::default()
        };
        let statuses = registry.sync_with_config(&cfg, &ctx);
        assert_eq!(statuses[0].health, ModuleHealth::Disabled);
        assert_eq!(power.starts.load(Ordering::SeqCst), 0);

        // Disabling again is a no-op
        registry.set_enabled(ModuleId::Power, false, &ctx).unwrap();
        assert_eq!(power.stops.load(Ordering::SeqCst), 0);

        // Enabling twice only starts once
        registry.set_enabled(ModuleId::Power, true, &ctx).unwrap();
        registry.set_enabled(ModuleId::Power, true, &ctx).unwrap();
        assert_eq!(power.starts.load(Ordering::SeqCst), 1);

        // Disabling stops cleanly once
        registry.set_enabled(ModuleId::Power, false, &ctx).unwrap();
        assert_eq!(power.stops.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn failing_module_start_is_isolated_and_stop_all_runs_in_reverse_order() {
        let dir = TempDir::new().unwrap();
        let ctx = test_context(&dir);
        let stop_log = Arc::new(Mutex::new(Vec::new()));

        let monitor = Arc::new(TestModule::new(ModuleId::Monitor, false, stop_log.clone()));
        let power = Arc::new(TestModule::new(ModuleId::Power, true, stop_log.clone()));
        let hygiene = Arc::new(TestModule::new(ModuleId::Hygiene, false, stop_log.clone()));

        let mut registry = ModuleRegistry::new();
        registry.register(monitor);
        registry.register(power);
        registry.register(hygiene);

        let statuses = registry.sync_with_config(&ModulesConfig::default(), &ctx);
        assert_eq!(statuses[0].health, ModuleHealth::Running);
        assert!(matches!(
            statuses[1].health,
            ModuleHealth::Error {
                code: ErrorCode::ModuleStartFailed,
                ..
            }
        ));
        assert_eq!(statuses[2].health, ModuleHealth::Running);

        registry.stop_all_reverse();
        assert_eq!(
            *stop_log.lock().unwrap(),
            vec![ModuleId::Hygiene, ModuleId::Monitor]
        );
    }

    #[test]
    fn failed_stop_keeps_module_active_surfaces_error_health_and_allows_reenable() {
        let dir = TempDir::new().unwrap();
        let ctx = test_context(&dir);
        let stop_log = Arc::new(Mutex::new(Vec::new()));

        let power = Arc::new(TestModule::new(ModuleId::Power, false, stop_log.clone()));
        power.fail_stop.store(true, Ordering::SeqCst);

        let mut registry = ModuleRegistry::new();
        registry.register(power.clone());

        let started = registry.set_enabled(ModuleId::Power, true, &ctx).unwrap();
        assert!(started.enabled);
        assert_eq!(started.health, ModuleHealth::Running);
        assert_eq!(power.starts.load(Ordering::SeqCst), 1);

        // Failing stop returns Err, preserves active state, and surfaces ModuleHealth::Error.
        let stop_err = registry
            .set_enabled(ModuleId::Power, false, &ctx)
            .unwrap_err();
        assert_eq!(stop_err.code, ErrorCode::ModuleStopFailed);
        assert_eq!(power.stops.load(Ordering::SeqCst), 1);

        let errored = registry.status_for(ModuleId::Power).unwrap();
        assert!(!errored.enabled);
        assert!(matches!(
            errored.health,
            ModuleHealth::Error {
                code: ErrorCode::ModuleStopFailed,
                ..
            }
        ));

        // Re-enabling an already-active module clears the stale stop error without double-starting.
        let recovered = registry.set_enabled(ModuleId::Power, true, &ctx).unwrap();
        assert!(recovered.enabled);
        assert_eq!(recovered.health, ModuleHealth::Running);
        assert_eq!(power.starts.load(Ordering::SeqCst), 1);

        // Fail stop once more, then verify stop_all_reverse retries stop() because active stayed true.
        assert!(registry.set_enabled(ModuleId::Power, false, &ctx).is_err());
        assert_eq!(power.stops.load(Ordering::SeqCst), 2);
        power.fail_stop.store(false, Ordering::SeqCst);

        registry.stop_all_reverse();
        assert_eq!(power.stops.load(Ordering::SeqCst), 3);
        assert!(!power.running.load(Ordering::SeqCst));
        assert_eq!(*stop_log.lock().unwrap(), vec![ModuleId::Power]);
    }

    #[test]
    fn concurrent_start_and_stop_all_reverse_never_leave_active_module_after_shutdown() {
        use std::sync::{Condvar, mpsc};
        use std::thread;
        use std::time::Duration;

        struct BlockingStartModule {
            entered_tx: Mutex<Option<mpsc::Sender<()>>>,
            release: (Mutex<bool>, Condvar),
            running: AtomicBool,
            starts: AtomicUsize,
            stops: AtomicUsize,
        }

        impl Module for BlockingStartModule {
            fn id(&self) -> ModuleId {
                ModuleId::Monitor
            }

            fn start(&self, _ctx: &ModuleContext) -> Result<(), AppError> {
                self.starts.fetch_add(1, Ordering::SeqCst);
                if let Some(tx) = self.entered_tx.lock().unwrap().take() {
                    let _ = tx.send(());
                }
                let (lock, cvar) = &self.release;
                let mut released = lock.lock().unwrap();
                while !*released {
                    released = cvar.wait(released).unwrap();
                }
                self.running.store(true, Ordering::SeqCst);
                Ok(())
            }

            fn stop(&self) -> Result<(), AppError> {
                self.stops.fetch_add(1, Ordering::SeqCst);
                self.running.store(false, Ordering::SeqCst);
                Ok(())
            }

            fn health(&self) -> ModuleHealth {
                if self.running.load(Ordering::SeqCst) {
                    ModuleHealth::Running
                } else {
                    ModuleHealth::Disabled
                }
            }
        }

        let dir = TempDir::new().unwrap();
        let ctx = test_context(&dir);
        let (entered_tx, entered_rx) = mpsc::channel();

        let monitor = Arc::new(BlockingStartModule {
            entered_tx: Mutex::new(Some(entered_tx)),
            release: (Mutex::new(false), Condvar::new()),
            running: AtomicBool::new(false),
            starts: AtomicUsize::new(0),
            stops: AtomicUsize::new(0),
        });

        let mut registry = ModuleRegistry::new();
        registry.register(monitor.clone());
        let registry = Arc::new(registry);

        let reg_start = Arc::clone(&registry);
        let ctx_start = ctx.clone();
        let start_handle =
            thread::spawn(move || reg_start.set_enabled(ModuleId::Monitor, true, &ctx_start));

        entered_rx.recv_timeout(Duration::from_secs(2)).unwrap();

        let shutdown_finished = Arc::new(AtomicBool::new(false));
        let reg_stop = Arc::clone(&registry);
        let shutdown_flag = Arc::clone(&shutdown_finished);
        let stop_handle = thread::spawn(move || {
            reg_stop.stop_all_reverse();
            shutdown_flag.store(true, Ordering::SeqCst);
        });

        // Shutdown must wait for the in-flight start() transition to finish.
        thread::sleep(Duration::from_millis(40));
        assert!(
            !shutdown_finished.load(Ordering::SeqCst),
            "stop_all_reverse must serialize behind an in-flight start()"
        );

        // Release start() and wait for both transitions to complete.
        {
            let (lock, cvar) = &monitor.release;
            *lock.lock().unwrap() = true;
            cvar.notify_all();
        }

        let start_result = start_handle.join().unwrap();
        assert!(start_result.is_ok());
        stop_handle.join().unwrap();
        assert!(shutdown_finished.load(Ordering::SeqCst));

        assert_eq!(monitor.starts.load(Ordering::SeqCst), 1);
        assert_eq!(monitor.stops.load(Ordering::SeqCst), 1);
        assert!(!monitor.running.load(Ordering::SeqCst));

        // Any post-shutdown attempt to enable a module must be rejected.
        let post_shutdown = registry.set_enabled(ModuleId::Monitor, true, &ctx);
        assert!(post_shutdown.is_err());
        assert_eq!(monitor.starts.load(Ordering::SeqCst), 1);
        assert!(!monitor.running.load(Ordering::SeqCst));
    }

    #[test]
    fn module_lifecycle_tracks_active_state_and_context() {
        let dir = TempDir::new().unwrap();
        let ctx = test_context(&dir);
        let lifecycle = ModuleLifecycle::new();

        assert!(!lifecycle.is_active());
        assert!(lifecycle.context().is_none());
        let disabled_err = lifecycle.ensure_active("Power").unwrap_err();
        assert_eq!(disabled_err.code, ErrorCode::ModuleDisabled);

        lifecycle.start(&ctx);
        assert!(lifecycle.is_active());
        assert!(lifecycle.context().is_some());
        let active_ctx = lifecycle.ensure_active("Power").unwrap();
        assert!(active_ctx.audit_log.recent(1).unwrap().is_empty());

        lifecycle.stop();
        assert!(!lifecycle.is_active());
        assert!(lifecycle.context().is_none());
        assert_eq!(
            lifecycle.ensure_active("Power").unwrap_err().code,
            ErrorCode::ModuleDisabled
        );
    }

    #[test]
    fn module_context_record_audit_publishes_event_and_survives_io_failure() {
        let dir = TempDir::new().unwrap();
        let ctx = test_context(&dir);
        let mut rx = ctx.event_bus.subscribe();

        ctx.record_audit(AuditEntry::new(
            "power",
            "keep_awake.start",
            "15m",
            false,
            AuditOutcome::Success,
        ));

        let received = rx.try_recv().unwrap();
        assert!(matches!(
            received,
            CoreEvent::AuditEntryRecorded { ref entry } if entry.target == "15m"
        ));
        assert_eq!(ctx.audit_log.recent(5).unwrap().len(), 1);

        // Pointing AuditLog at a directory forces an AuditIo failure; record_audit must not panic
        // or publish a spurious event.
        let broken_ctx = ModuleContext {
            event_bus: EventBus::default(),
            audit_log: Arc::new(AuditLog::new(dir.path().to_path_buf())),
        };
        let mut broken_rx = broken_ctx.event_bus.subscribe();
        broken_ctx.record_audit(AuditEntry::new(
            "power",
            "keep_awake.start",
            "fail",
            false,
            AuditOutcome::Failed,
        ));
        assert!(broken_rx.try_recv().is_err());
    }
}
