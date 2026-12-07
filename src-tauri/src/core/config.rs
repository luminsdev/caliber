use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};

use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use specta::Type;

use crate::core::error::{AppError, ErrorCode};
use crate::core::module::ModuleId;

pub const CONFIG_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type, Default)]
#[serde(rename_all = "snake_case")]
pub enum ThemeMode {
    #[default]
    Dark,
    Light,
    System,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ModulesConfig {
    pub monitor: bool,
    pub power: bool,
    pub processes: bool,
    pub hygiene: bool,
}

impl Default for ModulesConfig {
    fn default() -> Self {
        Self {
            monitor: true,
            power: true,
            processes: true,
            hygiene: true,
        }
    }
}

impl ModulesConfig {
    pub fn is_enabled(&self, id: ModuleId) -> bool {
        match id {
            ModuleId::Monitor => self.monitor,
            ModuleId::Power => self.power,
            ModuleId::Processes => self.processes,
            ModuleId::Hygiene => self.hygiene,
        }
    }

    pub fn set_enabled(&mut self, id: ModuleId, enabled: bool) {
        match id {
            ModuleId::Monitor => self.monitor = enabled,
            ModuleId::Power => self.power = enabled,
            ModuleId::Processes => self.processes = enabled,
            ModuleId::Hygiene => self.hygiene = enabled,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AppConfig {
    pub schema_version: u32,
    pub theme: ThemeMode,
    pub start_minimized: bool,
    pub modules: ModulesConfig,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            schema_version: CONFIG_SCHEMA_VERSION,
            theme: ThemeMode::Dark,
            start_minimized: false,
            modules: ModulesConfig::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ConfigNotice {
    pub code: ErrorCode,
    pub message: String,
    pub backup_path: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigLoadResult {
    pub config: AppConfig,
    pub notice: Option<ConfigNotice>,
}

pub struct ConfigStore {
    path: PathBuf,
}

impl ConfigStore {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn load_or_init(&self) -> Result<ConfigLoadResult, AppError> {
        if !self.path.exists() {
            let defaults = AppConfig::default();
            self.save(&defaults)?;
            return Ok(ConfigLoadResult {
                config: defaults,
                notice: None,
            });
        }

        let raw = fs::read_to_string(&self.path).map_err(|err| {
            AppError::internal(ErrorCode::ConfigIo, "Failed to read config.json")
                .with_detail(err.to_string())
        })?;

        let value: Value = match serde_json::from_str(&raw) {
            Ok(v) => v,
            Err(err) => {
                tracing::warn!(error = %err, path = %self.path.display(), "Corrupt config.json detected; preserving backup and restoring defaults");
                return self.recover_corrupt_config(&err.to_string());
            }
        };

        let version = match value
            .get("schemaVersion")
            .and_then(Value::as_u64)
            .and_then(|v| u32::try_from(v).ok())
        {
            Some(v) => v,
            None => {
                tracing::warn!(path = %self.path.display(), "config.json missing valid schemaVersion; preserving backup and restoring defaults");
                return self.recover_corrupt_config("Missing or invalid schemaVersion field");
            }
        };

        if version > CONFIG_SCHEMA_VERSION {
            return Err(AppError::user(
                ErrorCode::ConfigUnsupportedVersion,
                format!(
                    "config.json uses newer schema version {version} (this build supports up to {CONFIG_SCHEMA_VERSION})"
                ),
            )
            .with_detail(format!("path={}", self.path.display())));
        }

        let migrated_value = migrate_value(value, version)?;

        match serde_json::from_value::<AppConfig>(migrated_value) {
            Ok(mut config) => {
                config.schema_version = CONFIG_SCHEMA_VERSION;
                if version < CONFIG_SCHEMA_VERSION {
                    self.save(&config)?;
                }
                Ok(ConfigLoadResult {
                    config,
                    notice: None,
                })
            }
            Err(err) => {
                tracing::warn!(error = %err, path = %self.path.display(), "Invalid config.json structure; preserving backup and restoring defaults");
                self.recover_corrupt_config(&err.to_string())
            }
        }
    }

    pub fn save(&self, config: &AppConfig) -> Result<(), AppError> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent).map_err(|err| {
                AppError::internal(ErrorCode::ConfigIo, "Failed to create config directory")
                    .with_detail(err.to_string())
            })?;
        }

        let payload = serde_json::to_string_pretty(config).map_err(|err| {
            AppError::internal(ErrorCode::ConfigIo, "Failed to serialize config.json")
                .with_detail(err.to_string())
        })?;

        let tmp_path = temp_config_path(&self.path);
        {
            let mut file = File::create(&tmp_path).map_err(|err| {
                AppError::internal(
                    ErrorCode::ConfigIo,
                    "Failed to create temporary config file",
                )
                .with_detail(err.to_string())
            })?;

            file.write_all(payload.as_bytes()).map_err(|err| {
                AppError::internal(ErrorCode::ConfigIo, "Failed to write temporary config file")
                    .with_detail(err.to_string())
            })?;

            file.sync_all().map_err(|err| {
                AppError::internal(ErrorCode::ConfigIo, "Failed to flush temporary config file")
                    .with_detail(err.to_string())
            })?;
        }

        if let Err(err) = fs::rename(&tmp_path, &self.path) {
            let _ = fs::remove_file(&tmp_path);
            return Err(AppError::internal(
                ErrorCode::ConfigIo,
                "Failed to atomically replace config.json",
            )
            .with_detail(err.to_string()));
        }

        Ok(())
    }

    fn recover_corrupt_config(&self, reason: &str) -> Result<ConfigLoadResult, AppError> {
        let stamp = Utc::now().format("%Y%m%dT%H%M%SZ");
        let backup_name = format!("config.json.corrupt.{stamp}");
        let backup_path = self.path.with_file_name(backup_name);

        fs::rename(&self.path, &backup_path).map_err(|err| {
            AppError::internal(
                ErrorCode::ConfigIo,
                "Failed to preserve corrupt config.json",
            )
            .with_detail(err.to_string())
        })?;

        let defaults = AppConfig::default();
        self.save(&defaults)?;

        Ok(ConfigLoadResult {
            config: defaults,
            notice: Some(ConfigNotice {
                code: ErrorCode::ConfigCorrupt,
                message: format!(
                    "Previous configuration could not be loaded ({reason}). Safe defaults were restored."
                ),
                backup_path: Some(backup_path.to_string_lossy().into_owned()),
            }),
        })
    }
}

fn temp_config_path(path: &Path) -> PathBuf {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("config.json");
    path.with_file_name(format!("{name}.tmp"))
}

fn migrate_value(value: Value, from_version: u32) -> Result<Value, AppError> {
    match from_version {
        CONFIG_SCHEMA_VERSION => Ok(value),
        other => Err(AppError::user(
            ErrorCode::ConfigUnsupportedVersion,
            format!("Unsupported configuration schema version {other}"),
        )),
    }
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;

    #[test]
    fn initializes_defaults_when_missing_without_leftover_tmp() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config.json");
        let store = ConfigStore::new(path.clone());

        let loaded = store.load_or_init().unwrap();
        assert_eq!(loaded.config, AppConfig::default());
        assert!(loaded.notice.is_none());
        assert!(path.exists());
        assert!(!dir.path().join("config.json.tmp").exists());
    }

    #[test]
    fn saves_and_reloads_atomically() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config.json");
        let store = ConfigStore::new(path.clone());

        let cfg = AppConfig {
            theme: ThemeMode::Light,
            start_minimized: true,
            modules: ModulesConfig {
                hygiene: false,
                ..Default::default()
            },
            ..Default::default()
        };

        store.save(&cfg).unwrap();
        assert!(!dir.path().join("config.json.tmp").exists());

        let loaded = store.load_or_init().unwrap();
        assert_eq!(loaded.config, cfg);
        assert!(loaded.notice.is_none());
    }

    #[test]
    fn recovers_corrupt_config_by_backing_up_and_loading_defaults() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config.json");
        fs::write(&path, "{ invalid json").unwrap();

        let store = ConfigStore::new(path.clone());
        let loaded = store.load_or_init().unwrap();

        assert_eq!(loaded.config, AppConfig::default());
        let notice = loaded.notice.expect("expected corrupt recovery notice");
        assert_eq!(notice.code, ErrorCode::ConfigCorrupt);
        let backup = PathBuf::from(notice.backup_path.expect("expected backup path"));
        assert!(backup.exists());
        assert_eq!(fs::read_to_string(&backup).unwrap(), "{ invalid json");

        // Subsequent load succeeds cleanly with no notice
        let second_load = store.load_or_init().unwrap();
        assert!(second_load.notice.is_none());
    }

    #[test]
    fn refuses_unknown_future_schema_version_without_overwriting_file() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config.json");
        let future_json = r#"{"schemaVersion":99,"theme":"dark","startMinimized":false,"modules":{"monitor":true,"power":true,"processes":true,"hygiene":true}}"#;
        fs::write(&path, future_json).unwrap();

        let store = ConfigStore::new(path.clone());
        let err = store.load_or_init().unwrap_err();

        assert_eq!(err.code, ErrorCode::ConfigUnsupportedVersion);
        assert_eq!(fs::read_to_string(&path).unwrap(), future_json);
    }
}
