use std::path::Path;
use std::sync::{Arc, RwLock};

use serde::{Deserialize, Serialize};
use specta::Type;

use crate::core::audit::{AuditEntry, AuditLog, AuditOutcome};
use crate::core::config::{
    AppConfig, ConfigNotice, ConfigStore, HygieneConfig, SmartIdleConfig, ThemeMode,
};
use crate::core::error::{AppError, ErrorCode};
use crate::core::event_bus::{CoreEvent, EventBus};
use crate::core::module::{ModuleContext, ModuleId, ModuleRegistry, ModuleStatus};
use crate::modules::hygiene::HygieneModule;
use crate::modules::power::PowerModule;
use crate::modules::power::types::PowerSnapshot;
use crate::modules::processes::ProcessesModule;
use crate::modules::register_default_modules;
use crate::runtime::hotkeys::HotkeyStatus;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AppBootstrap {
    pub app_version: String,
    pub config: AppConfig,
    pub config_notice: Option<ConfigNotice>,
    pub modules: Vec<ModuleStatus>,
    pub hotkey_status: HotkeyStatus,
}

pub struct AppRuntime {
    config_store: ConfigStore,
    config: RwLock<AppConfig>,
    config_notice: Option<ConfigNotice>,
    hotkey_status: RwLock<HotkeyStatus>,
    registry: ModuleRegistry,
    power: Arc<PowerModule>,
    processes: Arc<ProcessesModule>,
    hygiene: Arc<HygieneModule>,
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
        let registered = register_default_modules(
            &mut registry,
            loaded.config.power.clone(),
            loaded.config.hygiene.clone(),
            data_dir.to_path_buf(),
        );
        let _ = registry.sync_with_config(&loaded.config.modules, &context);

        Ok(Self {
            config_store,
            config: RwLock::new(loaded.config),
            config_notice: loaded.notice,
            hotkey_status: RwLock::new(HotkeyStatus::Disabled),
            registry,
            power: registered.power,
            processes: registered.processes,
            hygiene: registered.hygiene,
            context,
        })
    }

    pub fn event_bus(&self) -> EventBus {
        self.context.event_bus.clone()
    }

    pub fn power(&self) -> Arc<PowerModule> {
        Arc::clone(&self.power)
    }

    pub fn processes(&self) -> Arc<ProcessesModule> {
        Arc::clone(&self.processes)
    }

    pub fn hygiene(&self) -> Arc<HygieneModule> {
        Arc::clone(&self.hygiene)
    }

    pub fn cached_power_snapshot(&self) -> Option<PowerSnapshot> {
        self.power.cached_snapshot()
    }

    pub fn palette_shortcut(&self) -> String {
        self.config
            .read()
            .map(|cfg| cfg.palette_shortcut.clone())
            .unwrap_or_default()
    }

    pub fn set_hotkey_status(&self, status: HotkeyStatus) {
        if let Ok(mut guard) = self.hotkey_status.write() {
            *guard = status;
        }
    }

    pub fn bootstrap(&self) -> Result<AppBootstrap, AppError> {
        let config = self
            .config
            .read()
            .map_err(|_| AppError::internal(ErrorCode::Internal, "Config lock poisoned"))?
            .clone();

        let hotkey_status = self
            .hotkey_status
            .read()
            .map_err(|_| AppError::internal(ErrorCode::Internal, "Hotkey status lock poisoned"))?
            .clone();

        Ok(AppBootstrap {
            app_version: env!("CARGO_PKG_VERSION").to_string(),
            config,
            config_notice: self.config_notice.clone(),
            modules: self.registry.statuses(),
            hotkey_status,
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
                self.record_audit(entry);
                return Err(err);
            }
        };

        let updated_config = self.mutate_config(|cfg| {
            cfg.modules.set_enabled(module, enabled);
        })?;

        self.context.event_bus.publish(CoreEvent::ConfigUpdated {
            config: updated_config,
        });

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
        self.record_audit(entry);

        Ok(status)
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

        self.context.event_bus.publish(CoreEvent::ConfigUpdated {
            config: updated_config.clone(),
        });

        self.record_audit(AuditEntry::new(
            "shell",
            "settings.update",
            format!("theme={theme:?}, start_minimized={start_minimized}"),
            false,
            AuditOutcome::Success,
        ));

        Ok(updated_config)
    }

    pub fn persist_keep_display_preference(&self, keep_display_on: bool) -> Result<(), AppError> {
        let changed = self
            .config
            .read()
            .map(|cfg| cfg.power.keep_display_on != keep_display_on)
            .unwrap_or(false);
        if !changed {
            return Ok(());
        }

        let updated_config = self.mutate_config(|cfg| {
            cfg.power.keep_display_on = keep_display_on;
        })?;

        self.context.event_bus.publish(CoreEvent::ConfigUpdated {
            config: updated_config,
        });
        Ok(())
    }

    pub fn persist_smart_idle_config(
        &self,
        smart_idle: SmartIdleConfig,
    ) -> Result<AppConfig, AppError> {
        let sanitized = smart_idle.sanitized();
        let updated_config = self.mutate_config(|cfg| {
            cfg.power.smart_idle = sanitized.clone();
        })?;

        self.context.event_bus.publish(CoreEvent::ConfigUpdated {
            config: updated_config.clone(),
        });
        Ok(updated_config)
    }

    pub fn persist_hygiene_config(
        &self,
        hygiene_config: HygieneConfig,
    ) -> Result<AppConfig, AppError> {
        let sanitized = self.hygiene.update_config(hygiene_config);
        let updated_config = self.mutate_config(|cfg| {
            cfg.hygiene = sanitized.clone();
        })?;

        self.context.event_bus.publish(CoreEvent::ConfigUpdated {
            config: updated_config.clone(),
        });
        self.record_audit(AuditEntry::new(
            "hygiene",
            "settings.update",
            format!(
                "roots={}, stale_days={}",
                sanitized.project_scan_roots.len(),
                sanitized.stale_days
            ),
            false,
            AuditOutcome::Success,
        ));
        Ok(updated_config)
    }

    pub fn persist_palette_shortcut(
        &self,
        previous_shortcut: &str,
        next_shortcut: String,
        status: HotkeyStatus,
    ) -> Result<HotkeyStatus, AppError> {
        let updated_config = self.mutate_config(|cfg| {
            cfg.palette_shortcut = next_shortcut.clone();
        })?;

        self.set_hotkey_status(status.clone());
        self.context.event_bus.publish(CoreEvent::ConfigUpdated {
            config: updated_config,
        });

        let target = if next_shortcut.is_empty() {
            "disabled".to_string()
        } else {
            next_shortcut
        };
        let mut entry = AuditEntry::new(
            "shell",
            "hotkey.update",
            target,
            false,
            AuditOutcome::Success,
        );
        if !previous_shortcut.is_empty() {
            entry = entry.with_undo_hint(format!("Restore '{previous_shortcut}' in Settings"));
        }
        self.record_audit(entry);

        Ok(status)
    }

    pub fn record_hotkey_failure(&self, target: &str, code: ErrorCode) {
        self.record_audit(
            AuditEntry::new(
                "shell",
                "hotkey.update",
                target,
                false,
                AuditOutcome::Failed,
            )
            .with_error_code(code),
        );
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

    fn mutate_config(&self, apply: impl FnOnce(&mut AppConfig)) -> Result<AppConfig, AppError> {
        let updated = {
            let mut next = self
                .config
                .read()
                .map_err(|_| AppError::internal(ErrorCode::Internal, "Config lock poisoned"))?
                .clone();
            apply(&mut next);
            next
        };

        self.config_store.save(&updated)?;

        {
            let mut guard = self
                .config
                .write()
                .map_err(|_| AppError::internal(ErrorCode::Internal, "Config lock poisoned"))?;
            *guard = updated.clone();
        }

        Ok(updated)
    }

    fn record_audit(&self, entry: AuditEntry) {
        if let Ok(saved) = self.context.audit_log.record(entry) {
            self.context
                .event_bus
                .publish(CoreEvent::AuditEntryRecorded { entry: saved });
        }
    }
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use crate::core::config::SmartIdleAction;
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

        let cfg = runtime
            .persist_smart_idle_config(SmartIdleConfig {
                enabled: true,
                idle_minutes: 20,
                max_cpu_percent: 12,
                max_net_kbps: 75,
                action: SmartIdleAction::DisplayOff,
            })
            .unwrap();
        assert!(cfg.power.smart_idle.enabled);
        assert_eq!(cfg.power.smart_idle.idle_minutes, 20);

        let entries = runtime.list_audit_entries(5).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].action, "settings.update");
    }
}
