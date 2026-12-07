use std::path::Path;
use std::sync::{Arc, RwLock};

use serde::{Deserialize, Serialize};
use specta::Type;

use crate::core::audit::{AuditEntry, AuditLog, AuditOutcome};
use crate::core::config::{AppConfig, ConfigNotice, ConfigStore, ThemeMode};
use crate::core::error::{AppError, ErrorCode};
use crate::core::event_bus::{CoreEvent, EventBus};
use crate::core::module::{ModuleContext, ModuleId, ModuleRegistry, ModuleStatus};
use crate::modules::register_default_modules;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AppBootstrap {
    pub app_version: String,
    pub config: AppConfig,
    pub config_notice: Option<ConfigNotice>,
    pub modules: Vec<ModuleStatus>,
}

pub struct AppRuntime {
    config_store: ConfigStore,
    config: RwLock<AppConfig>,
    config_notice: Option<ConfigNotice>,
    registry: ModuleRegistry,
    context: ModuleContext,
}

impl AppRuntime {
    pub fn initialize(data_dir: &Path) -> Result<Self, AppError> {
        let config_store = ConfigStore::new(data_dir.join("config.json"));
        let loaded = config_store.load_or_init()?;
        let audit_log = Arc::new(AuditLog::new(data_dir.join("audit.jsonl")));
        let event_bus = EventBus::default();
        let context = ModuleContext {
            event_bus,
            audit_log,
        };

        let mut registry = ModuleRegistry::new();
        register_default_modules(&mut registry);
        let _ = registry.sync_with_config(&loaded.config.modules, &context);

        Ok(Self {
            config_store,
            config: RwLock::new(loaded.config),
            config_notice: loaded.notice,
            registry,
            context,
        })
    }

    pub fn event_bus(&self) -> EventBus {
        self.context.event_bus.clone()
    }

    pub fn bootstrap(&self) -> Result<AppBootstrap, AppError> {
        let config = self
            .config
            .read()
            .map_err(|_| AppError::internal(ErrorCode::Internal, "Config lock poisoned"))?
            .clone();

        Ok(AppBootstrap {
            app_version: env!("CARGO_PKG_VERSION").to_string(),
            config,
            config_notice: self.config_notice.clone(),
            modules: self.registry.statuses(),
        })
    }

    pub fn set_module_enabled(
        &self,
        module: ModuleId,
        enabled: bool,
    ) -> Result<ModuleStatus, AppError> {
        let status = match self.registry.set_enabled(module, enabled, &self.context) {
            Ok(status) => status,
            Err(err) => {
                let entry = AuditEntry::new(
                    "shell",
                    if enabled {
                        "module.enable"
                    } else {
                        "module.disable"
                    },
                    module.as_str(),
                    false,
                    AuditOutcome::Failed,
                )
                .with_error_code(err.code);
                if let Ok(saved) = self.context.audit_log.record(entry) {
                    self.context
                        .event_bus
                        .publish(CoreEvent::AuditEntryRecorded { entry: saved });
                }
                return Err(err);
            }
        };

        let updated_config = {
            let mut next = self
                .config
                .read()
                .map_err(|_| AppError::internal(ErrorCode::Internal, "Config lock poisoned"))?
                .clone();
            next.modules.set_enabled(module, enabled);
            next
        };

        self.config_store.save(&updated_config)?;

        {
            let mut guard = self
                .config
                .write()
                .map_err(|_| AppError::internal(ErrorCode::Internal, "Config lock poisoned"))?;
            *guard = updated_config;
        }
        self.context.event_bus.publish(CoreEvent::ConfigUpdated);

        let entry = AuditEntry::new(
            "shell",
            if enabled {
                "module.enable"
            } else {
                "module.disable"
            },
            module.as_str(),
            false,
            AuditOutcome::Success,
        )
        .with_undo_hint(format!(
            "{} '{}' in Settings",
            if enabled { "Disable" } else { "Enable" },
            module.display_name()
        ));

        if let Ok(saved) = self.context.audit_log.record(entry) {
            self.context
                .event_bus
                .publish(CoreEvent::AuditEntryRecorded { entry: saved });
        }

        Ok(status)
    }

    pub fn update_shell_settings(
        &self,
        theme: ThemeMode,
        start_minimized: bool,
    ) -> Result<AppConfig, AppError> {
        let updated_config = {
            let mut next = self
                .config
                .read()
                .map_err(|_| AppError::internal(ErrorCode::Internal, "Config lock poisoned"))?
                .clone();
            next.theme = theme;
            next.start_minimized = start_minimized;
            next
        };

        self.config_store.save(&updated_config)?;

        {
            let mut guard = self
                .config
                .write()
                .map_err(|_| AppError::internal(ErrorCode::Internal, "Config lock poisoned"))?;
            *guard = updated_config.clone();
        }
        self.context.event_bus.publish(CoreEvent::ConfigUpdated);

        let entry = AuditEntry::new(
            "shell",
            "settings.update",
            format!("theme={theme:?}, start_minimized={start_minimized}"),
            false,
            AuditOutcome::Success,
        );
        if let Ok(saved) = self.context.audit_log.record(entry) {
            self.context
                .event_bus
                .publish(CoreEvent::AuditEntryRecorded { entry: saved });
        }

        Ok(updated_config)
    }

    pub fn list_audit_entries(&self, limit: usize) -> Result<Vec<AuditEntry>, AppError> {
        self.context.audit_log.recent(limit)
    }

    pub fn should_start_minimized(&self) -> bool {
        self.config
            .read()
            .map(|cfg| cfg.start_minimized)
            .unwrap_or(false)
    }

    pub fn shutdown(&self) {
        self.registry.stop_all_reverse();
    }
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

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
    fn runtime_updates_shell_settings_and_logs_audit() {
        let dir = TempDir::new().unwrap();
        let runtime = AppRuntime::initialize(dir.path()).unwrap();

        let updated = runtime
            .update_shell_settings(ThemeMode::Light, true)
            .unwrap();
        assert_eq!(updated.theme, ThemeMode::Light);
        assert!(updated.start_minimized);

        let entries = runtime.list_audit_entries(5).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].action, "settings.update");
    }
}
