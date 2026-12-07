use std::collections::HashMap;
use std::sync::{Arc, RwLock};

use serde::{Deserialize, Serialize};
use specta::Type;

use crate::core::audit::AuditLog;
use crate::core::config::ModulesConfig;
use crate::core::error::{AppError, ErrorCode};
use crate::core::event_bus::{CoreEvent, EventBus};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum ModuleId {
    Monitor,
    Power,
    Processes,
    Hygiene,
}

impl ModuleId {
    pub const ALL: [Self; 4] = [Self::Monitor, Self::Power, Self::Processes, Self::Hygiene];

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
}

impl ModuleRegistry {
    pub fn new() -> Self {
        Self {
            order: Vec::new(),
            modules: HashMap::new(),
            states: RwLock::new(HashMap::new()),
        }
    }

    pub fn register(&mut self, module: Arc<dyn Module>) {
        let id = module.id();
        if !self.modules.contains_key(&id) {
            self.order.push(id);
        }
        self.modules.insert(id, module);
        if let Ok(mut states) = self.states.write() {
            states.insert(
                id,
                ModuleRuntimeState {
                    enabled: false,
                    active: false,
                    last_error: None,
                },
            );
        }
    }

    pub fn sync_with_config(&self, cfg: &ModulesConfig, ctx: &ModuleContext) -> Vec<ModuleStatus> {
        let mut results = Vec::with_capacity(self.order.len());
        for &id in &self.order {
            let desired = cfg.is_enabled(id);
            match self.set_enabled(id, desired, ctx) {
                Ok(status) => results.push(status),
                Err(err) => {
                    tracing::error!(module = id.as_str(), error = %err, "Module failed during startup sync");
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
        let module = self.modules.get(&id).cloned().ok_or_else(|| {
            AppError::user(
                ErrorCode::ModuleNotFound,
                format!("Module '{}' is not registered", id.as_str()),
            )
        })?;

        let currently_active = {
            let states = self.states.read().map_err(|_| {
                AppError::internal(ErrorCode::Internal, "Module registry lock poisoned")
            })?;
            states.get(&id).is_some_and(|s| s.active)
        };

        if enabled && !currently_active {
            match module.start(ctx) {
                Ok(()) => {
                    self.update_state(id, true, true, None)?;
                }
                Err(err) => {
                    self.update_state(id, true, false, Some((err.code, err.message.clone())))?;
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
                    self.update_state(id, false, false, None)?;
                }
                Err(err) => {
                    self.update_state(id, false, false, Some((err.code, err.message.clone())))?;
                    let health = ModuleHealth::Error {
                        code: err.code,
                        message: err.message.clone(),
                    };
                    ctx.event_bus
                        .publish(CoreEvent::ModuleHealthChanged { module: id, health });
                    return Err(err);
                }
            }
        } else if !enabled {
            self.update_state(id, false, false, None)?;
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
        self.order
            .iter()
            .filter_map(|&id| self.status_for(id))
            .collect()
    }

    pub fn stop_all_reverse(&self) {
        for &id in self.order.iter().rev() {
            let is_active = self
                .states
                .read()
                .ok()
                .and_then(|s| s.get(&id).map(|st| st.active))
                .unwrap_or(false);

            if !is_active {
                continue;
            }

            if let Some(module) = self.modules.get(&id) {
                if let Err(err) = module.stop() {
                    tracing::error!(module = id.as_str(), error = %err, "Failed to stop module during shutdown");
                }
                let _ = self.update_state(id, false, false, None);
            }
        }
    }

    fn status_for(&self, id: ModuleId) -> Option<ModuleStatus> {
        let module = self.modules.get(&id)?;
        let state = self.states.read().ok()?.get(&id)?.clone();

        let health = if !state.enabled {
            ModuleHealth::Disabled
        } else if let Some((code, message)) = state.last_error {
            ModuleHealth::Error { code, message }
        } else {
            module.health()
        };

        Some(ModuleStatus {
            id,
            name: module.display_name().to_string(),
            enabled: state.enabled,
            health,
        })
    }

    fn update_state(
        &self,
        id: ModuleId,
        enabled: bool,
        active: bool,
        last_error: Option<(ErrorCode, String)>,
    ) -> Result<(), AppError> {
        let mut states = self.states.write().map_err(|_| {
            AppError::internal(ErrorCode::Internal, "Module registry lock poisoned")
        })?;
        states.insert(
            id,
            ModuleRuntimeState {
                enabled,
                active,
                last_error,
            },
        );
        Ok(())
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

    use super::*;

    struct TestModule {
        id: ModuleId,
        fail_start: bool,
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
}
