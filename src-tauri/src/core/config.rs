use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use specta::Type;

use crate::core::atomic_io::atomic_write_json;
use crate::core::error::{AppError, ErrorCode};
use crate::core::module::ModuleId;

pub const CONFIG_SCHEMA_VERSION: u32 = 7;
pub const DEFAULT_PALETTE_SHORTCUT: &str = "Alt+Space";
pub const DEFAULT_HYGIENE_STALE_DAYS: u32 = 14;
pub const MAX_PROJECT_SCAN_ROOTS: usize = 20;
pub const DEFAULT_TEMP_MIN_AGE_HOURS: u32 = 24;
pub const DEFAULT_RADAR_THRESHOLD_MB: u32 = 250;
pub const MAX_RADAR_EXTRA_ROOTS: usize = 10;
pub const DEFAULT_MONITOR_INTERVAL_MS: u32 = 1_000;
pub const MIN_MONITOR_INTERVAL_MS: u32 = 500;
pub const MAX_MONITOR_INTERVAL_MS: u32 = 5_000;
pub const DEFAULT_PROMETHEUS_PORT: u16 = 9464;
pub const MIN_PROMETHEUS_PORT: u16 = 1024;
pub const MAX_SESSION_TAME_APPS: usize = 16;
pub const MAX_SESSION_TAME_APP_LEN: usize = 128;

static CORRUPT_BACKUP_SEQUENCE: AtomicU64 = AtomicU64::new(1);
const MAX_BACKUP_CREATE_ATTEMPTS: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type, Default)]
#[serde(rename_all = "snake_case")]
pub enum ThemeMode {
    #[default]
    Dark,
    Light,
    System,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type, Default)]
#[serde(rename_all = "snake_case")]
pub enum SmartIdleAction {
    #[default]
    DisplayOff,
    Sleep,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SmartIdleConfig {
    pub enabled: bool,
    pub idle_minutes: u32,
    pub max_cpu_percent: u8,
    pub max_net_kbps: u32,
    pub action: SmartIdleAction,
}

impl Default for SmartIdleConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            idle_minutes: 15,
            max_cpu_percent: 10,
            max_net_kbps: 50,
            action: SmartIdleAction::DisplayOff,
        }
    }
}

impl SmartIdleConfig {
    pub fn sanitized(&self) -> Self {
        Self {
            enabled: self.enabled,
            idle_minutes: self.idle_minutes.clamp(1, 240),
            max_cpu_percent: self.max_cpu_percent.clamp(1, 90),
            max_net_kbps: self.max_net_kbps.min(100_000),
            action: self.action,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PowerConfig {
    pub keep_display_on: bool,
    pub smart_idle: SmartIdleConfig,
}

impl Default for PowerConfig {
    fn default() -> Self {
        Self {
            keep_display_on: true,
            smart_idle: SmartIdleConfig::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct HygieneConfig {
    pub project_scan_roots: Vec<String>,
    pub stale_days: u32,
    pub temp_min_age_hours: u32,
    pub radar_threshold_mb: u32,
    pub radar_extra_roots: Vec<String>,
}

impl Default for HygieneConfig {
    fn default() -> Self {
        Self {
            project_scan_roots: Vec::new(),
            stale_days: DEFAULT_HYGIENE_STALE_DAYS,
            temp_min_age_hours: DEFAULT_TEMP_MIN_AGE_HOURS,
            radar_threshold_mb: DEFAULT_RADAR_THRESHOLD_MB,
            radar_extra_roots: Vec::new(),
        }
    }
}

fn sanitize_root_list(raw_roots: &[String], max_len: usize) -> Vec<String> {
    if max_len == 0 {
        return Vec::new();
    }
    let mut seen = std::collections::HashSet::new();
    let mut roots = Vec::new();
    for raw in raw_roots {
        let trimmed = raw.trim().trim_end_matches(['\\', '/']);
        if trimmed.is_empty() {
            continue;
        }
        let normalized_key = trimmed.replace('/', "\\").to_ascii_lowercase();
        if seen.insert(normalized_key) {
            roots.push(trimmed.to_string());
            if roots.len() >= max_len {
                break;
            }
        }
    }
    roots
}

impl HygieneConfig {
    pub fn sanitized(&self) -> Self {
        Self {
            project_scan_roots: sanitize_root_list(
                &self.project_scan_roots,
                MAX_PROJECT_SCAN_ROOTS,
            ),
            stale_days: self.stale_days.clamp(1, 365),
            temp_min_age_hours: self.temp_min_age_hours.min(168),
            radar_threshold_mb: self.radar_threshold_mb.clamp(50, 10_000),
            radar_extra_roots: sanitize_root_list(&self.radar_extra_roots, MAX_RADAR_EXTRA_ROOTS),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct MonitorConfig {
    pub sample_interval_ms: u32,
    pub sensors_enabled: bool,
    pub acpi_thermal_fallback: bool,
    pub fps_enabled: bool,
    pub prometheus_enabled: bool,
    pub prometheus_port: u16,
}

impl Default for MonitorConfig {
    fn default() -> Self {
        Self {
            sample_interval_ms: DEFAULT_MONITOR_INTERVAL_MS,
            sensors_enabled: true,
            acpi_thermal_fallback: true,
            fps_enabled: false,
            prometheus_enabled: false,
            prometheus_port: DEFAULT_PROMETHEUS_PORT,
        }
    }
}

impl MonitorConfig {
    pub fn sanitized(&self) -> Self {
        Self {
            sample_interval_ms: self
                .sample_interval_ms
                .clamp(MIN_MONITOR_INTERVAL_MS, MAX_MONITOR_INTERVAL_MS),
            sensors_enabled: self.sensors_enabled,
            acpi_thermal_fallback: self.acpi_thermal_fallback,
            fps_enabled: self.fps_enabled,
            prometheus_enabled: self.prometheus_enabled,
            prometheus_port: self.prometheus_port.max(MIN_PROMETHEUS_PORT),
        }
    }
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type, Default)]
#[serde(rename_all = "camelCase")]
pub struct SessionModeProfileConfig {
    pub tame_apps: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type, Default)]
#[serde(rename_all = "camelCase")]
pub struct SessionProfilesConfig {
    pub focus: SessionModeProfileConfig,
    pub game: SessionModeProfileConfig,
    pub battery: SessionModeProfileConfig,
    pub present: SessionModeProfileConfig,
}

pub(crate) fn normalize_tame_app_key(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.chars().count() > MAX_SESSION_TAME_APP_LEN
        || trimmed.contains(['\\', '/'])
        || trimmed.chars().any(char::is_control)
    {
        return None;
    }
    let lowered = trimmed.to_ascii_lowercase();
    let stem = lowered.strip_suffix(".exe").unwrap_or(&lowered);
    if stem.is_empty() {
        return None;
    }
    Some(stem.to_string())
}

fn sanitize_tame_app_list(raw_apps: &[String]) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let mut apps = Vec::new();
    for raw in raw_apps {
        let Some(key) = normalize_tame_app_key(raw) else {
            continue;
        };
        if seen.insert(key) {
            apps.push(raw.trim().to_string());
            if apps.len() >= MAX_SESSION_TAME_APPS {
                break;
            }
        }
    }
    apps
}

impl SessionModeProfileConfig {
    pub fn sanitized(&self) -> Self {
        Self {
            tame_apps: sanitize_tame_app_list(&self.tame_apps),
        }
    }
}

impl SessionProfilesConfig {
    pub fn sanitized(&self) -> Self {
        Self {
            focus: self.focus.sanitized(),
            game: self.game.sanitized(),
            battery: self.battery.sanitized(),
            present: self.present.sanitized(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type, Default)]
#[serde(rename_all = "camelCase")]
pub struct CalibrationConfig {
    pub dismissed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AppConfig {
    pub schema_version: u32,
    pub theme: ThemeMode,
    pub start_minimized: bool,
    pub palette_shortcut: String,
    pub modules: ModulesConfig,
    pub power: PowerConfig,
    pub hygiene: HygieneConfig,
    pub monitor: MonitorConfig,
    pub sessions: SessionProfilesConfig,
    pub calibration: CalibrationConfig,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            schema_version: CONFIG_SCHEMA_VERSION,
            theme: ThemeMode::Dark,
            start_minimized: false,
            palette_shortcut: DEFAULT_PALETTE_SHORTCUT.to_string(),
            modules: ModulesConfig::default(),
            power: PowerConfig::default(),
            hygiene: HygieneConfig::default(),
            monitor: MonitorConfig::default(),
            sessions: SessionProfilesConfig::default(),
            calibration: CalibrationConfig::default(),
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

    pub fn load_or_init(&self) -> Result<ConfigLoadResult, AppError> {
        if !self.path.exists() {
            let defaults = AppConfig::default();
            self.save(&defaults)?;
            return Ok(ConfigLoadResult {
                config: defaults,
                notice: None,
            });
        }

        let raw_bytes = fs::read(&self.path).map_err(|err| {
            AppError::internal(ErrorCode::ConfigIo, "Failed to read config.json")
                .with_detail(err.to_string())
        })?;

        let raw = match std::str::from_utf8(&raw_bytes) {
            Ok(text) => text,
            Err(err) => {
                tracing::warn!(
                    error = %err,
                    path = %self.path.display(),
                    "Non-UTF-8 config.json detected; preserving backup and restoring defaults"
                );
                return self.recover_corrupt_config(&raw_bytes, &err.to_string());
            }
        };

        let value: Value = match serde_json::from_str(raw) {
            Ok(v) => v,
            Err(err) => {
                tracing::warn!(error = %err, path = %self.path.display(), "Corrupt config.json detected; preserving backup and restoring defaults");
                return self.recover_corrupt_config(&raw_bytes, &err.to_string());
            }
        };

        let version = match value
            .get("schemaVersion")
            .and_then(Value::as_u64)
            .and_then(|v| u32::try_from(v).ok())
            .filter(|&v| v > 0)
        {
            Some(v) => v,
            None => {
                tracing::warn!(path = %self.path.display(), "config.json missing valid schemaVersion; preserving backup and restoring defaults");
                return self
                    .recover_corrupt_config(&raw_bytes, "Missing or invalid schemaVersion field");
            }
        };

        if version > CONFIG_SCHEMA_VERSION {
            return Err(AppError::user(
                ErrorCode::ConfigUnsupportedVersion,
                format!(
                    "config.json was saved by a newer version of Caliber (schema {version}, this version supports up to {CONFIG_SCHEMA_VERSION}). Install the newest version, or move config.json to another folder to start with the default settings."
                ),
            ));
        }

        let migrated_value = migrate_value(value, version)?;

        match serde_json::from_value::<AppConfig>(migrated_value) {
            Ok(mut config) => {
                config.schema_version = CONFIG_SCHEMA_VERSION;
                sanitize_app_config(&mut config);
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
                self.recover_corrupt_config(&raw_bytes, &err.to_string())
            }
        }
    }

    pub fn save(&self, config: &AppConfig) -> Result<(), AppError> {
        atomic_write_json(&self.path, config, ErrorCode::ConfigIo)
    }

    fn recover_corrupt_config(
        &self,
        raw_bytes: &[u8],
        reason: &str,
    ) -> Result<ConfigLoadResult, AppError> {
        let backup_path = write_corrupt_backup(&self.path, raw_bytes)?;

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

fn sanitize_app_config(config: &mut AppConfig) {
    config.power.smart_idle = config.power.smart_idle.sanitized();
    config.hygiene = config.hygiene.sanitized();
    config.monitor = config.monitor.sanitized();
    config.sessions = config.sessions.sanitized();
}

fn write_corrupt_backup(config_path: &Path, raw_bytes: &[u8]) -> Result<PathBuf, AppError> {
    let dt = jiff::tz::TimeZone::UTC.to_datetime(Timestamp::now());
    let stamp = format!(
        "{:04}{:02}{:02}T{:02}{:02}{:02}{:03}Z",
        dt.year(),
        dt.month(),
        dt.day(),
        dt.hour(),
        dt.minute(),
        dt.second(),
        dt.millisecond(),
    );

    for _ in 0..MAX_BACKUP_CREATE_ATTEMPTS {
        let seq = CORRUPT_BACKUP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let backup_name = format!("config.json.corrupt.{stamp}-{seq}");
        let backup_path = config_path.with_file_name(backup_name);

        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&backup_path)
        {
            Ok(mut file) => {
                let write_result = file.write_all(raw_bytes).and_then(|()| file.sync_all());
                drop(file);
                if let Err(err) = write_result {
                    let _ = fs::remove_file(&backup_path);
                    return Err(AppError::internal(
                        ErrorCode::ConfigIo,
                        "Failed to write corrupt config.json backup",
                    )
                    .with_detail(err.to_string()));
                }
                return Ok(backup_path);
            }
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(err) => {
                return Err(AppError::internal(
                    ErrorCode::ConfigIo,
                    "Failed to preserve corrupt config.json",
                )
                .with_detail(err.to_string()));
            }
        }
    }

    Err(AppError::internal(
        ErrorCode::ConfigIo,
        "Failed to allocate unique backup path for corrupt config.json",
    ))
}

fn migrate_value(mut value: Value, from_version: u32) -> Result<Value, AppError> {
    let mut current = from_version;

    while current < CONFIG_SCHEMA_VERSION {
        match current {
            1 => {
                if let Some(obj) = value.as_object_mut() {
                    if obj.get("paletteShortcut").is_none_or(Value::is_null) {
                        obj.insert(
                            "paletteShortcut".to_string(),
                            Value::String(DEFAULT_PALETTE_SHORTCUT.to_string()),
                        );
                    }
                    if obj.get("power").is_none_or(Value::is_null) {
                        let default_power =
                            serde_json::to_value(PowerConfig::default()).map_err(|err| {
                                AppError::internal(
                                    ErrorCode::ConfigIo,
                                    "Failed to serialize default power config during migration",
                                )
                                .with_detail(err.to_string())
                            })?;
                        obj.insert("power".to_string(), default_power);
                    }
                    obj.insert("schemaVersion".to_string(), Value::from(2_u32));
                }
                current = 2;
            }
            2 => {
                if let Some(obj) = value.as_object_mut() {
                    if obj.get("hygiene").is_none_or(Value::is_null) {
                        let default_hygiene = serde_json::to_value(HygieneConfig::default())
                            .map_err(|err| {
                                AppError::internal(
                                    ErrorCode::ConfigIo,
                                    "Failed to serialize default hygiene config during migration",
                                )
                                .with_detail(err.to_string())
                            })?;
                        obj.insert("hygiene".to_string(), default_hygiene);
                    }
                    obj.insert("schemaVersion".to_string(), Value::from(3_u32));
                }
                current = 3;
            }
            3 => {
                if let Some(obj) = value.as_object_mut() {
                    let migrated = if let Some(hygiene_obj) =
                        obj.get_mut("hygiene").and_then(Value::as_object_mut)
                    {
                        if hygiene_obj
                            .get("tempMinAgeHours")
                            .is_none_or(Value::is_null)
                        {
                            hygiene_obj.insert(
                                "tempMinAgeHours".to_string(),
                                Value::from(DEFAULT_TEMP_MIN_AGE_HOURS),
                            );
                        }
                        if hygiene_obj
                            .get("radarThresholdMb")
                            .is_none_or(Value::is_null)
                        {
                            hygiene_obj.insert(
                                "radarThresholdMb".to_string(),
                                Value::from(DEFAULT_RADAR_THRESHOLD_MB),
                            );
                        }
                        if hygiene_obj
                            .get("radarExtraRoots")
                            .is_none_or(Value::is_null)
                        {
                            hygiene_obj
                                .insert("radarExtraRoots".to_string(), Value::Array(Vec::new()));
                        }
                        true
                    } else {
                        false
                    };
                    if migrated {
                        obj.insert("schemaVersion".to_string(), Value::from(4_u32));
                    }
                }
                current = 4;
            }
            4 => {
                if let Some(obj) = value.as_object_mut() {
                    if obj.get("monitor").is_none_or(Value::is_null) {
                        let default_monitor = serde_json::to_value(MonitorConfig::default())
                            .map_err(|err| {
                                AppError::internal(
                                    ErrorCode::ConfigIo,
                                    "Failed to serialize default monitor config during migration",
                                )
                                .with_detail(err.to_string())
                            })?;
                        obj.insert("monitor".to_string(), default_monitor);
                    }
                    obj.insert("schemaVersion".to_string(), Value::from(5_u32));
                }
                current = 5;
            }
            5 => {
                if let Some(obj) = value.as_object_mut() {
                    if obj.get("sessions").is_none_or(Value::is_null) {
                        let default_sessions = serde_json::to_value(
                            SessionProfilesConfig::default(),
                        )
                        .map_err(|err| {
                            AppError::internal(
                                ErrorCode::ConfigIo,
                                "Failed to serialize default session profiles during migration",
                            )
                            .with_detail(err.to_string())
                        })?;
                        obj.insert("sessions".to_string(), default_sessions);
                    }
                    obj.insert("schemaVersion".to_string(), Value::from(6_u32));
                }
                current = 6;
            }
            6 => {
                if let Some(obj) = value.as_object_mut() {
                    if obj.get("calibration").is_none_or(Value::is_null) {
                        let migrated_calibration =
                            serde_json::to_value(CalibrationConfig { dismissed: true }).map_err(
                                |err| {
                                    AppError::internal(
                                        ErrorCode::ConfigIo,
                                        "Failed to serialize calibration config during migration",
                                    )
                                    .with_detail(err.to_string())
                                },
                            )?;
                        obj.insert("calibration".to_string(), migrated_calibration);
                    }
                    obj.insert("schemaVersion".to_string(), Value::from(7_u32));
                }
                current = 7;
            }
            other => {
                return Err(AppError::user(
                    ErrorCode::ConfigUnsupportedVersion,
                    format!("Unsupported configuration schema version {other}"),
                ));
            }
        }
    }

    Ok(value)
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

    #[test]
    fn migrates_v1_config_fixture_to_v2_preserving_user_values() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config.json");
        let v1_json = r#"{
            "schemaVersion": 1,
            "theme": "light",
            "startMinimized": true,
            "modules": {
                "monitor": false,
                "power": true,
                "processes": true,
                "hygiene": false
            }
        }"#;
        fs::write(&path, v1_json).unwrap();

        let store = ConfigStore::new(path.clone());
        let loaded = store.load_or_init().unwrap();

        assert!(loaded.notice.is_none());
        assert_eq!(loaded.config.schema_version, CONFIG_SCHEMA_VERSION);
        assert_eq!(loaded.config.theme, ThemeMode::Light);
        assert!(loaded.config.start_minimized);
        assert_eq!(loaded.config.palette_shortcut, DEFAULT_PALETTE_SHORTCUT);
        assert!(!loaded.config.modules.monitor);
        assert!(loaded.config.modules.power);
        assert!(!loaded.config.modules.hygiene);
        assert_eq!(loaded.config.power, PowerConfig::default());

        // Persisted file is now at CONFIG_SCHEMA_VERSION
        let reloaded = store.load_or_init().unwrap();
        assert_eq!(reloaded.config, loaded.config);
        assert_eq!(loaded.config.hygiene, HygieneConfig::default());
        assert_eq!(loaded.config.monitor, MonitorConfig::default());
    }

    #[test]
    fn smart_idle_config_sanitizes_out_of_range_bounds() {
        let clamped = SmartIdleConfig {
            enabled: true,
            idle_minutes: 0,
            max_cpu_percent: 120,
            max_net_kbps: 999_999,
            action: SmartIdleAction::Sleep,
        }
        .sanitized();

        assert_eq!(clamped.idle_minutes, 1);
        assert_eq!(clamped.max_cpu_percent, 90);
        assert_eq!(clamped.max_net_kbps, 100_000);
        assert_eq!(clamped.action, SmartIdleAction::Sleep);
    }

    #[test]
    fn migrates_v2_config_fixture_to_v3_preserving_user_values() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config.json");
        let v2_json = r#"{
            "schemaVersion": 2,
            "theme": "system",
            "startMinimized": false,
            "paletteShortcut": "Ctrl+Alt+Space",
            "modules": {
                "monitor": true,
                "power": true,
                "processes": true,
                "hygiene": true
            },
            "power": {
                "keepDisplayOn": false,
                "smartIdle": {
                    "enabled": true,
                    "idleMinutes": 25,
                    "maxCpuPercent": 15,
                    "maxNetKbps": 80,
                    "action": "display_off"
                }
            }
        }"#;
        fs::write(&path, v2_json).unwrap();

        let store = ConfigStore::new(path);
        let loaded = store.load_or_init().unwrap();

        assert!(loaded.notice.is_none());
        assert_eq!(loaded.config.schema_version, CONFIG_SCHEMA_VERSION);
        assert_eq!(loaded.config.theme, ThemeMode::System);
        assert_eq!(loaded.config.palette_shortcut, "Ctrl+Alt+Space");
        assert!(!loaded.config.power.keep_display_on);
        assert_eq!(loaded.config.power.smart_idle.idle_minutes, 25);
        assert_eq!(loaded.config.hygiene, HygieneConfig::default());
    }

    #[test]
    fn hygiene_config_sanitizes_bounds_and_deduplicates_roots() {
        let cleaned = HygieneConfig {
            project_scan_roots: vec![
                "  C:\\Dev\\ ".to_string(),
                "c:\\dev".to_string(),
                "".to_string(),
                "D:\\Work/".to_string(),
            ],
            stale_days: 0,
            ..HygieneConfig::default()
        }
        .sanitized();

        assert_eq!(
            cleaned.project_scan_roots,
            vec!["C:\\Dev".to_string(), "D:\\Work".to_string()]
        );
        assert_eq!(cleaned.stale_days, 1);

        let clamped_max = HygieneConfig {
            project_scan_roots: vec![],
            stale_days: 999,
            ..HygieneConfig::default()
        }
        .sanitized();
        assert_eq!(clamped_max.stale_days, 365);
    }

    #[test]
    fn hygiene_config_deduplicates_forward_and_backslash_roots() {
        let cleaned = HygieneConfig {
            project_scan_roots: vec![
                "C:/Dev".to_string(),
                "C:\\Dev".to_string(),
                "c:/dev/".to_string(),
                "D:\\Work/Sub".to_string(),
                "d:/work\\sub/".to_string(),
            ],
            stale_days: 14,
            ..HygieneConfig::default()
        }
        .sanitized();

        assert_eq!(
            cleaned.project_scan_roots,
            vec!["C:/Dev".to_string(), "D:\\Work/Sub".to_string()]
        );
    }

    #[test]
    fn migrates_v3_config_to_v4_preserving_existing_hygiene_fields_and_adding_defaults() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config.json");
        let v3_json = r#"{
            "schemaVersion": 3,
            "theme": "dark",
            "startMinimized": false,
            "paletteShortcut": "Alt+Space",
            "modules": {
                "monitor": true,
                "power": true,
                "processes": true,
                "hygiene": true
            },
            "power": {
                "keepDisplayOn": true,
                "smartIdle": {
                    "enabled": false,
                    "idleMinutes": 15,
                    "maxCpuPercent": 10,
                    "maxNetKbps": 50,
                    "action": "display_off"
                }
            },
            "hygiene": {
                "projectScanRoots": ["C:\\Dev"],
                "staleDays": 21
            }
        }"#;
        fs::write(&path, v3_json).unwrap();

        let store = ConfigStore::new(path);
        let loaded = store.load_or_init().unwrap();

        assert!(loaded.notice.is_none());
        assert_eq!(loaded.config.schema_version, CONFIG_SCHEMA_VERSION);
        assert_eq!(
            loaded.config.hygiene.project_scan_roots,
            vec!["C:\\Dev".to_string()]
        );
        assert_eq!(loaded.config.hygiene.stale_days, 21);
        assert_eq!(
            loaded.config.hygiene.temp_min_age_hours,
            DEFAULT_TEMP_MIN_AGE_HOURS
        );
        assert_eq!(loaded.config.hygiene.temp_min_age_hours, 24);
        assert_eq!(
            loaded.config.hygiene.radar_threshold_mb,
            DEFAULT_RADAR_THRESHOLD_MB
        );
        assert_eq!(loaded.config.hygiene.radar_threshold_mb, 250);
        assert!(loaded.config.hygiene.radar_extra_roots.is_empty());

        let reloaded = store.load_or_init().unwrap();
        assert!(reloaded.notice.is_none());
        assert_eq!(reloaded.config, loaded.config);
    }

    #[test]
    fn hygiene_config_sanitized_clamps_v4_fields_and_deduplicates_radar_extra_roots() {
        let mut extra_roots = vec!["C:\\tmp".to_string(), " c:/tmp/ ".to_string()];
        for i in 1..=13 {
            extra_roots.push(format!("D:\\Radar{i:02}"));
        }
        assert_eq!(extra_roots.len(), 15);

        let cleaned = HygieneConfig {
            project_scan_roots: Vec::new(),
            stale_days: 0,
            temp_min_age_hours: 999,
            radar_threshold_mb: 10,
            radar_extra_roots: extra_roots,
        }
        .sanitized();

        assert_eq!(cleaned.stale_days, 1);
        assert_eq!(cleaned.temp_min_age_hours, 168);
        assert_eq!(cleaned.radar_threshold_mb, 50);
        assert_eq!(cleaned.radar_extra_roots.len(), MAX_RADAR_EXTRA_ROOTS);
        assert_eq!(cleaned.radar_extra_roots[0], "C:\\tmp");

        let upper_and_zero = HygieneConfig {
            project_scan_roots: Vec::new(),
            stale_days: 14,
            temp_min_age_hours: 0,
            radar_threshold_mb: 50_000,
            radar_extra_roots: vec!["   ".to_string(), "///".to_string()],
        }
        .sanitized();

        assert_eq!(upper_and_zero.temp_min_age_hours, 0);
        assert_eq!(upper_and_zero.radar_threshold_mb, 10_000);
        assert!(upper_and_zero.radar_extra_roots.is_empty());
    }

    #[test]
    fn v3_config_with_null_or_non_object_hygiene_recovers_as_corrupt() {
        for raw_hygiene in ["null", r#""not-an-object""#, "42", "[]"] {
            let dir = TempDir::new().unwrap();
            let path = dir.path().join("config.json");
            let v3_corrupt = format!(
                r#"{{
                    "schemaVersion": 3,
                    "theme": "dark",
                    "startMinimized": false,
                    "paletteShortcut": "Alt+Space",
                    "modules": {{
                        "monitor": true,
                        "power": true,
                        "processes": true,
                        "hygiene": true
                    }},
                    "power": {{
                        "keepDisplayOn": true,
                        "smartIdle": {{
                            "enabled": false,
                            "idleMinutes": 15,
                            "maxCpuPercent": 10,
                            "maxNetKbps": 50,
                            "action": "display_off"
                        }}
                    }},
                    "hygiene": {raw_hygiene}
                }}"#
            );
            fs::write(&path, &v3_corrupt).unwrap();

            let store = ConfigStore::new(path);
            let loaded = store.load_or_init().unwrap();

            assert_eq!(loaded.config, AppConfig::default());
            let notice = loaded
                .notice
                .expect("corrupt v3 hygiene must trigger ConfigCorrupt recovery");
            assert_eq!(notice.code, ErrorCode::ConfigCorrupt);
            let backup = PathBuf::from(notice.backup_path.expect("expected backup path"));
            assert!(backup.exists());
            assert_eq!(fs::read_to_string(&backup).unwrap(), v3_corrupt);
        }
    }

    #[test]
    fn schema_version_zero_recovers_as_corrupt_instead_of_failing_startup() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config.json");
        let raw = br#"{"schemaVersion": 0}"#;
        fs::write(&path, raw).unwrap();

        let store = ConfigStore::new(path);
        let loaded = store.load_or_init().unwrap();

        assert_eq!(loaded.config, AppConfig::default());
        let notice = loaded.notice.expect("expected corrupt recovery notice");
        assert_eq!(notice.code, ErrorCode::ConfigCorrupt);
        let backup = PathBuf::from(notice.backup_path.expect("expected backup path"));
        assert!(backup.exists());
        assert_eq!(fs::read(&backup).unwrap(), raw);
    }

    #[test]
    fn non_utf8_bytes_recover_as_corrupt_preserving_exact_bytes() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config.json");
        let raw_bytes: [u8; 4] = [0xFF, 0xFE, 0x00, 0x80];
        fs::write(&path, raw_bytes).unwrap();

        let store = ConfigStore::new(path);
        let loaded = store.load_or_init().unwrap();

        assert_eq!(loaded.config, AppConfig::default());
        let notice = loaded.notice.expect("expected corrupt recovery notice");
        assert_eq!(notice.code, ErrorCode::ConfigCorrupt);
        let backup = PathBuf::from(notice.backup_path.expect("expected backup path"));
        assert!(backup.exists());
        assert_eq!(fs::read(&backup).unwrap(), raw_bytes);

        let second_load = store.load_or_init().unwrap();
        assert!(second_load.notice.is_none());
        assert_eq!(second_load.config, AppConfig::default());
    }

    #[test]
    fn migration_replaces_explicit_null_fields_with_defaults() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config.json");
        let v1_with_nulls = r#"{
            "schemaVersion": 1,
            "theme": "light",
            "startMinimized": true,
            "paletteShortcut": null,
            "modules": {
                "monitor": true,
                "power": false,
                "processes": true,
                "hygiene": true
            },
            "power": null,
            "hygiene": null,
            "monitor": null
        }"#;
        fs::write(&path, v1_with_nulls).unwrap();

        let store = ConfigStore::new(path);
        let loaded = store.load_or_init().unwrap();

        assert!(loaded.notice.is_none());
        assert_eq!(loaded.config.schema_version, CONFIG_SCHEMA_VERSION);
        assert_eq!(loaded.config.theme, ThemeMode::Light);
        assert!(loaded.config.start_minimized);
        assert!(!loaded.config.modules.power);
        assert_eq!(loaded.config.palette_shortcut, DEFAULT_PALETTE_SHORTCUT);
        assert_eq!(loaded.config.power, PowerConfig::default());
        assert_eq!(loaded.config.hygiene, HygieneConfig::default());
        assert_eq!(loaded.config.monitor, MonitorConfig::default());
    }

    #[test]
    fn loaded_config_is_sanitized_before_returning() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config.json");
        let roots: Vec<String> = (0..25).map(|i| format!("C:\\Root{i:02}")).collect();
        let v3_unsanitized = serde_json::json!({
            "schemaVersion": 3,
            "theme": "dark",
            "startMinimized": false,
            "paletteShortcut": "Alt+Space",
            "modules": {
                "monitor": true,
                "power": true,
                "processes": true,
                "hygiene": true
            },
            "power": {
                "keepDisplayOn": true,
                "smartIdle": {
                    "enabled": true,
                    "idleMinutes": 0,
                    "maxCpuPercent": 200,
                    "maxNetKbps": 500000,
                    "action": "display_off"
                }
            },
            "hygiene": {
                "projectScanRoots": roots,
                "staleDays": 9999
            }
        });
        fs::write(
            &path,
            serde_json::to_string_pretty(&v3_unsanitized).unwrap(),
        )
        .unwrap();

        let store = ConfigStore::new(path);
        let loaded = store.load_or_init().unwrap();

        assert!(loaded.notice.is_none());
        assert_eq!(loaded.config.power.smart_idle.idle_minutes, 1);
        assert_eq!(loaded.config.power.smart_idle.max_cpu_percent, 90);
        assert_eq!(loaded.config.power.smart_idle.max_net_kbps, 100_000);
        assert_eq!(loaded.config.hygiene.stale_days, 365);
        assert_eq!(loaded.config.hygiene.project_scan_roots.len(), 20);
    }

    #[test]
    fn consecutive_corrupt_recoveries_within_same_second_produce_distinct_backups() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config.json");
        let store = ConfigStore::new(path.clone());

        fs::write(&path, b"{ corrupt first").unwrap();
        let first = store.load_or_init().unwrap();
        let backup1 = PathBuf::from(
            first
                .notice
                .expect("expected first corrupt notice")
                .backup_path
                .expect("expected first backup path"),
        );

        fs::write(&path, b"{ corrupt second").unwrap();
        let second = store.load_or_init().unwrap();
        let backup2 = PathBuf::from(
            second
                .notice
                .expect("expected second corrupt notice")
                .backup_path
                .expect("expected second backup path"),
        );

        assert_ne!(backup1, backup2);
        assert!(backup1.exists());
        assert!(backup2.exists());
        assert_eq!(fs::read(&backup1).unwrap(), b"{ corrupt first");
        assert_eq!(fs::read(&backup2).unwrap(), b"{ corrupt second");
    }

    #[test]
    fn migrates_v4_config_to_v5_adding_default_monitor_config() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config.json");
        let v4_json = r#"{
            "schemaVersion": 4,
            "theme": "light",
            "startMinimized": true,
            "paletteShortcut": "Ctrl+Alt+Space",
            "modules": {
                "monitor": true,
                "power": false,
                "processes": true,
                "hygiene": false
            },
            "power": {
                "keepDisplayOn": false,
                "smartIdle": {
                    "enabled": true,
                    "idleMinutes": 20,
                    "maxCpuPercent": 12,
                    "maxNetKbps": 75,
                    "action": "sleep"
                }
            },
            "hygiene": {
                "projectScanRoots": ["C:\\Dev"],
                "staleDays": 21,
                "tempMinAgeHours": 48,
                "radarThresholdMb": 500,
                "radarExtraRoots": ["D:\\Archive"]
            }
        }"#;
        fs::write(&path, v4_json).unwrap();

        let store = ConfigStore::new(path);
        let loaded = store.load_or_init().unwrap();

        assert!(loaded.notice.is_none());
        assert_eq!(loaded.config.schema_version, CONFIG_SCHEMA_VERSION);
        assert_eq!(loaded.config.theme, ThemeMode::Light);
        assert!(loaded.config.start_minimized);
        assert_eq!(loaded.config.palette_shortcut, "Ctrl+Alt+Space");
        assert!(loaded.config.modules.monitor);
        assert!(!loaded.config.modules.power);
        assert!(loaded.config.modules.processes);
        assert!(!loaded.config.modules.hygiene);
        assert!(!loaded.config.power.keep_display_on);
        assert_eq!(loaded.config.power.smart_idle.idle_minutes, 20);
        assert_eq!(
            loaded.config.power.smart_idle.action,
            SmartIdleAction::Sleep
        );
        assert_eq!(
            loaded.config.hygiene.project_scan_roots,
            vec!["C:\\Dev".to_string()]
        );
        assert_eq!(loaded.config.hygiene.stale_days, 21);
        assert_eq!(loaded.config.hygiene.temp_min_age_hours, 48);
        assert_eq!(loaded.config.hygiene.radar_threshold_mb, 500);
        assert_eq!(
            loaded.config.hygiene.radar_extra_roots,
            vec!["D:\\Archive".to_string()]
        );

        assert_eq!(loaded.config.monitor, MonitorConfig::default());
        assert_eq!(loaded.config.monitor.sample_interval_ms, 1_000);
        assert!(loaded.config.monitor.sensors_enabled);
        assert!(loaded.config.monitor.acpi_thermal_fallback);
        assert!(!loaded.config.monitor.fps_enabled);
        assert!(!loaded.config.monitor.prometheus_enabled);
        assert_eq!(loaded.config.monitor.prometheus_port, 9464);

        let reloaded = store.load_or_init().unwrap();
        assert!(reloaded.notice.is_none());
        assert_eq!(reloaded.config, loaded.config);
    }

    #[test]
    fn monitor_config_sanitized_clamps_interval_and_port() {
        let low = MonitorConfig {
            sample_interval_ms: 0,
            sensors_enabled: false,
            acpi_thermal_fallback: false,
            fps_enabled: true,
            prometheus_enabled: true,
            prometheus_port: 80,
        }
        .sanitized();

        assert_eq!(low.sample_interval_ms, 500);
        assert!(!low.sensors_enabled);
        assert!(!low.acpi_thermal_fallback);
        assert!(low.fps_enabled);
        assert!(low.prometheus_enabled);
        assert_eq!(low.prometheus_port, 1024);

        let zero_port = MonitorConfig {
            sample_interval_ms: 99_999,
            prometheus_port: 0,
            ..MonitorConfig::default()
        }
        .sanitized();

        assert_eq!(zero_port.sample_interval_ms, 5_000);
        assert_eq!(zero_port.prometheus_port, 1024);

        let max_port = MonitorConfig {
            sample_interval_ms: 1_500,
            prometheus_port: 65_535,
            ..MonitorConfig::default()
        }
        .sanitized();

        assert_eq!(max_port.sample_interval_ms, 1_500);
        assert_eq!(max_port.prometheus_port, 65_535);
    }

    #[test]
    fn migrates_v5_config_to_v6_with_empty_session_profiles() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config.json");
        let v5_json = r#"{
            "schemaVersion": 5,
            "theme": "system",
            "startMinimized": true,
            "paletteShortcut": "Ctrl+Shift+Space",
            "modules": {
                "monitor": true,
                "power": true,
                "processes": false,
                "hygiene": true
            },
            "power": {
                "keepDisplayOn": false,
                "smartIdle": {
                    "enabled": true,
                    "idleMinutes": 30,
                    "maxCpuPercent": 15,
                    "maxNetKbps": 90,
                    "action": "sleep"
                }
            },
            "hygiene": {
                "projectScanRoots": ["C:\\Dev"],
                "staleDays": 10,
                "tempMinAgeHours": 12,
                "radarThresholdMb": 300,
                "radarExtraRoots": ["D:\\Logs"]
            },
            "monitor": {
                "sampleIntervalMs": 1500,
                "sensorsEnabled": false,
                "acpiThermalFallback": false,
                "fpsEnabled": true,
                "prometheusEnabled": true,
                "prometheusPort": 9500
            }
        }"#;
        fs::write(&path, v5_json).unwrap();

        let store = ConfigStore::new(path);
        let loaded = store.load_or_init().unwrap();

        assert!(loaded.notice.is_none());
        assert_eq!(loaded.config.schema_version, CONFIG_SCHEMA_VERSION);
        assert!(loaded.config.calibration.dismissed);
        assert_eq!(loaded.config.theme, ThemeMode::System);
        assert!(loaded.config.start_minimized);
        assert_eq!(loaded.config.palette_shortcut, "Ctrl+Shift+Space");
        assert!(!loaded.config.modules.processes);
        assert!(!loaded.config.power.keep_display_on);
        assert_eq!(loaded.config.monitor.sample_interval_ms, 1500);
        assert!(loaded.config.monitor.fps_enabled);
        assert_eq!(loaded.config.sessions, SessionProfilesConfig::default());
        assert!(loaded.config.sessions.focus.tame_apps.is_empty());
        assert!(loaded.config.sessions.game.tame_apps.is_empty());
        assert!(loaded.config.sessions.battery.tame_apps.is_empty());
        assert!(loaded.config.sessions.present.tame_apps.is_empty());

        let reloaded = store.load_or_init().unwrap();
        assert!(reloaded.notice.is_none());
        assert_eq!(reloaded.config, loaded.config);
    }

    #[test]
    fn session_profiles_sanitized_dedups_case_and_exe_rejects_paths_and_caps_at_16() {
        let too_long = "a".repeat(129);
        let mut focus_apps = vec![
            "  Discord  ".to_string(),
            "discord.exe".to_string(),
            "DISCORD.EXE".to_string(),
            "".to_string(),
            "   ".to_string(),
            "C:\\evil\\app.exe".to_string(),
            "foo/bar".to_string(),
            ".exe".to_string(),
            too_long,
            "Slack.exe".to_string(),
            "slack".to_string(),
        ];
        for i in 1..=20 {
            focus_apps.push(format!("bgapp{i:02}"));
        }

        let sanitized = SessionProfilesConfig {
            focus: SessionModeProfileConfig {
                tame_apps: focus_apps,
            },
            game: SessionModeProfileConfig {
                tame_apps: vec!["  Teams.exe ".to_string(), "teams".to_string()],
            },
            battery: SessionModeProfileConfig::default(),
            present: SessionModeProfileConfig {
                tame_apps: vec!["Spotify".to_string()],
            },
        }
        .sanitized();

        assert_eq!(sanitized.focus.tame_apps.len(), MAX_SESSION_TAME_APPS);
        assert_eq!(sanitized.focus.tame_apps[0], "Discord");
        assert_eq!(sanitized.focus.tame_apps[1], "Slack.exe");
        assert_eq!(sanitized.focus.tame_apps[2], "bgapp01");
        assert_eq!(sanitized.game.tame_apps, vec!["Teams.exe".to_string()]);
        assert!(sanitized.battery.tame_apps.is_empty());
        assert_eq!(sanitized.present.tame_apps, vec!["Spotify".to_string()]);
    }

    #[test]
    fn fresh_install_defaults_calibration_to_not_dismissed() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config.json");
        let store = ConfigStore::new(path);

        let loaded = store.load_or_init().unwrap();
        assert!(loaded.notice.is_none());
        assert_eq!(loaded.config.schema_version, 7);
        assert_eq!(
            loaded.config.calibration,
            CalibrationConfig { dismissed: false }
        );
    }

    #[test]
    fn migrates_v6_config_to_v7_with_calibration_dismissed_true() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config.json");
        let v6_json = r#"{
            "schemaVersion": 6,
            "theme": "light",
            "startMinimized": true,
            "paletteShortcut": "Ctrl+Alt+Space",
            "modules": {
                "monitor": true,
                "power": false,
                "processes": true,
                "hygiene": true
            },
            "power": {
                "keepDisplayOn": false,
                "smartIdle": {
                    "enabled": true,
                    "idleMinutes": 25,
                    "maxCpuPercent": 12,
                    "maxNetKbps": 80,
                    "action": "sleep"
                }
            },
            "hygiene": {
                "projectScanRoots": ["D:\\Projects"],
                "staleDays": 21,
                "tempMinAgeHours": 48,
                "radarThresholdMb": 500,
                "radarExtraRoots": ["E:\\Cache"]
            },
            "monitor": {
                "sampleIntervalMs": 2000,
                "sensorsEnabled": true,
                "acpiThermalFallback": false,
                "fpsEnabled": true,
                "prometheusEnabled": false,
                "prometheusPort": 9464
            },
            "sessions": {
                "focus": { "tameApps": ["Discord"] },
                "game": { "tameApps": ["Slack"] },
                "battery": { "tameApps": [] },
                "present": { "tameApps": ["Spotify"] }
            }
        }"#;
        fs::write(&path, v6_json).unwrap();

        let store = ConfigStore::new(path);
        let loaded = store.load_or_init().unwrap();

        assert!(loaded.notice.is_none());
        assert_eq!(loaded.config.schema_version, 7);
        assert_eq!(loaded.config.schema_version, CONFIG_SCHEMA_VERSION);
        assert_eq!(
            loaded.config.calibration,
            CalibrationConfig { dismissed: true }
        );
        assert_eq!(loaded.config.theme, ThemeMode::Light);
        assert!(loaded.config.start_minimized);
        assert_eq!(loaded.config.palette_shortcut, "Ctrl+Alt+Space");
        assert!(!loaded.config.modules.power);
        assert_eq!(
            loaded.config.hygiene.project_scan_roots,
            vec!["D:\\Projects"]
        );
        assert_eq!(loaded.config.monitor.sample_interval_ms, 2000);
        assert_eq!(loaded.config.sessions.focus.tame_apps, vec!["Discord"]);

        let reloaded = store.load_or_init().unwrap();
        assert!(reloaded.notice.is_none());
        assert_eq!(reloaded.config, loaded.config);
    }

    #[test]
    fn rejects_future_v8_schema_version_without_overwriting() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config.json");
        let v8_json = r#"{"schemaVersion":8,"theme":"dark","startMinimized":false,"modules":{"monitor":true,"power":true,"processes":true,"hygiene":true}}"#;
        fs::write(&path, v8_json).unwrap();

        let store = ConfigStore::new(path.clone());
        let err = store.load_or_init().unwrap_err();
        assert_eq!(err.code, ErrorCode::ConfigUnsupportedVersion);
        assert_eq!(fs::read_to_string(&path).unwrap(), v8_json);
    }

    mod prop_tests {
        use std::collections::HashSet;

        use proptest::prelude::*;
        use serde_json::{Map, json};

        use super::*;

        #[derive(Debug, Clone)]
        enum ConfigCase {
            RawBytes(Vec<u8>),
            GuaranteedInvalidUtf8(Vec<u8>),
            JsonObject(Value),
        }

        fn schema_version_value_strategy() -> impl Strategy<Value = Value> {
            prop_oneof![
                2 => Just(json!(0)),
                2 => Just(json!(1)),
                2 => Just(json!(2)),
                2 => Just(json!(3)),
                2 => Just(json!(4)),
                2 => Just(json!(5)),
                2 => Just(json!(6)),
                3 => Just(json!(7)),
                2 => (8_u32..=100).prop_map(|v| json!(v)),
                1 => Just(Value::Null),
                1 => Just(json!("7")),
                1 => Just(json!(-1)),
            ]
        }

        fn scan_root_entry_strategy() -> impl Strategy<Value = String> {
            prop_oneof![
                2 => Just("".to_string()),
                2 => Just("   ".to_string()),
                2 => Just("///\\\\".to_string()),
                3 => prop::sample::select(vec![
                    "C:\\Dev".to_string(),
                    "c:/dev/".to_string(),
                    "  C:\\Dev\\  ".to_string(),
                    "D:/Work/Sub".to_string(),
                    "d:\\work\\sub\\".to_string(),
                ]),
                4 => (0_u32..35, any::<bool>(), any::<bool>()).prop_map(|(i, fwd, pad)| {
                    let sep = if fwd { "/" } else { "\\" };
                    let trail = if pad { sep } else { "" };
                    format!("C:{sep}Root{i:02}{trail}")
                }),
            ]
        }

        fn json_config_strategy() -> BoxedStrategy<Value> {
            let theme_strat = prop_oneof![
                3 => Just(json!("dark")),
                3 => Just(json!("light")),
                3 => Just(json!("system")),
                1 => Just(json!("invalid_theme")),
            ]
            .boxed();
            let shortcut_strat = prop_oneof![
                3 => Just(Some(json!("Alt+Space"))),
                1 => Just(Some(Value::Null)),
                1 => Just(None),
            ]
            .boxed();
            let power_strat = prop_oneof![
                4 => (
                    any::<bool>(),
                    any::<bool>(),
                    prop_oneof![Just(0_u32), Just(1), Just(240), Just(241), Just(u32::MAX), 0_u32..=500],
                    prop_oneof![Just(0_u8), Just(1), Just(90), Just(91), Just(255), 0_u8..=255],
                    prop_oneof![Just(0_u32), Just(100_000), Just(100_001), Just(u32::MAX), 0_u32..=250_000],
                    prop_oneof![Just("display_off"), Just("sleep")],
                )
                    .prop_map(|(keep_display, enabled, idle_min, max_cpu, max_net, action)| {
                        Some(json!({
                            "keepDisplayOn": keep_display,
                            "smartIdle": {
                                "enabled": enabled,
                                "idleMinutes": idle_min,
                                "maxCpuPercent": max_cpu,
                                "maxNetKbps": max_net,
                                "action": action,
                            }
                        }))
                    }),
                1 => Just(Some(Value::Null)),
                1 => Just(None),
            ]
            .boxed();
            let temp_age_strat = prop_oneof![
                Just(json!(0_u32)),
                Just(json!(24_u32)),
                Just(json!(168_u32)),
                Just(json!(169_u32)),
                Just(json!(u32::MAX)),
                (0_u32..=500).prop_map(|v| json!(v)),
                Just(Value::Null),
            ]
            .boxed();
            let radar_threshold_strat = prop_oneof![
                Just(json!(0_u32)),
                Just(json!(49_u32)),
                Just(json!(50_u32)),
                Just(json!(250_u32)),
                Just(json!(10_000_u32)),
                Just(json!(10_001_u32)),
                Just(json!(u32::MAX)),
                (0_u32..=20_000).prop_map(|v| json!(v)),
                Just(Value::Null),
            ]
            .boxed();
            let radar_roots_strat = prop_oneof![
                4 => prop::collection::vec(scan_root_entry_strategy(), 0..=20).prop_map(|v| json!(v)),
                1 => Just(Value::Null),
            ]
            .boxed();
            let hygiene_strat = prop_oneof![
                3 => (
                    prop::collection::vec(scan_root_entry_strategy(), 0..=35),
                    prop_oneof![Just(0_u32), Just(1), Just(365), Just(366), Just(u32::MAX), 0_u32..=1000],
                )
                    .prop_map(|(roots, stale_days)| {
                        Some(json!({
                            "projectScanRoots": roots,
                            "staleDays": stale_days,
                        }))
                    }),
                4 => (
                    prop::collection::vec(scan_root_entry_strategy(), 0..=35),
                    prop_oneof![Just(0_u32), Just(1), Just(365), Just(366), Just(u32::MAX), 0_u32..=1000],
                    temp_age_strat,
                    radar_threshold_strat,
                    radar_roots_strat,
                )
                    .prop_map(|(roots, stale_days, temp_age, radar_mb, radar_roots)| {
                        Some(json!({
                            "projectScanRoots": roots,
                            "staleDays": stale_days,
                            "tempMinAgeHours": temp_age,
                            "radarThresholdMb": radar_mb,
                            "radarExtraRoots": radar_roots,
                        }))
                    }),
                1 => Just(Some(Value::Null)),
                1 => Just(None),
            ]
            .boxed();

            let monitor_strat = prop_oneof![
                4 => (
                    prop_oneof![
                        Just(0_u32),
                        Just(499),
                        Just(500),
                        Just(1_000),
                        Just(5_000),
                        Just(5_001),
                        Just(u32::MAX),
                        0_u32..=10_000,
                    ],
                    any::<bool>(),
                    any::<bool>(),
                    any::<bool>(),
                    any::<bool>(),
                    prop_oneof![
                        Just(0_u16),
                        Just(80),
                        Just(1023),
                        Just(1024),
                        Just(9464),
                        Just(65_535),
                        0_u16..=65_535,
                    ],
                )
                    .prop_map(
                        |(
                            sample_interval_ms,
                            sensors_enabled,
                            acpi_thermal_fallback,
                            fps_enabled,
                            prometheus_enabled,
                            prometheus_port,
                        )| {
                            Some(json!({
                                "sampleIntervalMs": sample_interval_ms,
                                "sensorsEnabled": sensors_enabled,
                                "acpiThermalFallback": acpi_thermal_fallback,
                                "fpsEnabled": fps_enabled,
                                "prometheusEnabled": prometheus_enabled,
                                "prometheusPort": prometheus_port,
                            }))
                        },
                    ),
                1 => Just(Some(Value::Null)),
                1 => Just(None),
            ]
            .boxed();

            let session_app_entry_strat = prop_oneof![
                2 => Just("".to_string()),
                2 => Just("  Discord  ".to_string()),
                2 => Just("discord.exe".to_string()),
                2 => Just("C:\\bad\\app.exe".to_string()),
                2 => Just("foo/bar".to_string()),
                4 => (0_u32..25).prop_map(|i| format!("app{i:02}")),
            ]
            .boxed();
            let sessions_strat = prop_oneof![
                4 => (
                    prop::collection::vec(session_app_entry_strat.clone(), 0..=20),
                    prop::collection::vec(session_app_entry_strat.clone(), 0..=6),
                    prop::collection::vec(session_app_entry_strat.clone(), 0..=6),
                    prop::collection::vec(session_app_entry_strat, 0..=6),
                )
                    .prop_map(|(focus, game, battery, present)| {
                        Some(json!({
                            "focus": { "tameApps": focus },
                            "game": { "tameApps": game },
                            "battery": { "tameApps": battery },
                            "present": { "tameApps": present },
                        }))
                    }),
                1 => Just(Some(Value::Null)),
                1 => Just(None),
            ]
            .boxed();

            let calibration_strat = prop_oneof![
                4 => any::<bool>().prop_map(|dismissed| Some(json!({ "dismissed": dismissed }))),
                1 => Just(Some(Value::Null)),
                1 => Just(None),
            ]
            .boxed();

            (
                schema_version_value_strategy(),
                theme_strat,
                any::<bool>(),
                shortcut_strat,
                (
                    any::<bool>(),
                    any::<bool>(),
                    any::<bool>(),
                    any::<bool>(),
                    prop::bool::weighted(0.9),
                ),
                power_strat,
                hygiene_strat,
                monitor_strat,
                sessions_strat,
                calibration_strat,
            )
                .prop_map(
                    |(
                        schema_version,
                        theme,
                        start_min,
                        shortcut,
                        modules,
                        power,
                        hygiene,
                        monitor,
                        sessions,
                        calibration,
                    )| {
                        let mut obj = Map::new();
                        obj.insert("schemaVersion".to_string(), schema_version);
                        obj.insert("theme".to_string(), theme);
                        obj.insert("startMinimized".to_string(), json!(start_min));
                        if let Some(sc) = shortcut {
                            obj.insert("paletteShortcut".to_string(), sc);
                        }
                        if modules.4 {
                            obj.insert(
                                "modules".to_string(),
                                json!({
                                    "monitor": modules.0,
                                    "power": modules.1,
                                    "processes": modules.2,
                                    "hygiene": modules.3,
                                }),
                            );
                        }
                        if let Some(p) = power {
                            obj.insert("power".to_string(), p);
                        }
                        if let Some(h) = hygiene {
                            obj.insert("hygiene".to_string(), h);
                        }
                        if let Some(m) = monitor {
                            obj.insert("monitor".to_string(), m);
                        }
                        if let Some(s) = sessions {
                            obj.insert("sessions".to_string(), s);
                        }
                        if let Some(c) = calibration {
                            obj.insert("calibration".to_string(), c);
                        }
                        Value::Object(obj)
                    },
                )
                .boxed()
        }

        fn config_case_strategy() -> impl Strategy<Value = ConfigCase> {
            prop_oneof![
                2 => prop::collection::vec(any::<u8>(), 0..=256).prop_map(ConfigCase::RawBytes),
                2 => (
                    prop::collection::vec(any::<u8>(), 0..=32),
                    prop::collection::vec(any::<u8>(), 0..=32),
                )
                    .prop_map(|(mut prefix, suffix)| {
                        prefix.extend_from_slice(&[0xFF, 0xFE, 0x80]);
                        prefix.extend_from_slice(&suffix);
                        ConfigCase::GuaranteedInvalidUtf8(prefix)
                    }),
                6 => json_config_strategy().prop_map(ConfigCase::JsonObject),
            ]
        }

        struct ExpectedValidFields {
            theme: ThemeMode,
            start_minimized: bool,
            palette_shortcut: String,
            modules: ModulesConfig,
            expect_default_power: bool,
            expect_default_hygiene: bool,
            expect_default_monitor: bool,
            expect_default_sessions: bool,
            expect_migrated_calibration: bool,
        }

        fn is_valid_power_json(val: &Value) -> bool {
            let Some(obj) = val.as_object() else {
                return false;
            };
            if !obj.get("keepDisplayOn").is_some_and(Value::is_boolean) {
                return false;
            }
            let Some(idle) = obj.get("smartIdle").and_then(Value::as_object) else {
                return false;
            };
            idle.get("enabled").is_some_and(Value::is_boolean)
                && idle
                    .get("idleMinutes")
                    .and_then(Value::as_u64)
                    .is_some_and(|n| u32::try_from(n).is_ok())
                && idle
                    .get("maxCpuPercent")
                    .and_then(Value::as_u64)
                    .is_some_and(|n| u8::try_from(n).is_ok())
                && idle
                    .get("maxNetKbps")
                    .and_then(Value::as_u64)
                    .is_some_and(|n| u32::try_from(n).is_ok())
                && idle
                    .get("action")
                    .and_then(Value::as_str)
                    .is_some_and(|a| matches!(a, "display_off" | "sleep"))
        }

        fn is_valid_u32_json(val: &Value) -> bool {
            val.as_u64().is_some_and(|n| u32::try_from(n).is_ok())
        }

        fn is_valid_string_array_json(val: &Value) -> bool {
            val.as_array()
                .is_some_and(|arr| arr.iter().all(Value::is_string))
        }

        fn is_valid_hygiene_json(val: &Value, ver: u32) -> bool {
            let Some(obj) = val.as_object() else {
                return false;
            };
            let base_valid = obj
                .get("projectScanRoots")
                .is_some_and(is_valid_string_array_json)
                && obj.get("staleDays").is_some_and(is_valid_u32_json);
            if !base_valid {
                return false;
            }
            let check_u32_field = |key: &str| match obj.get(key) {
                None | Some(Value::Null) => ver <= 3,
                Some(v) => is_valid_u32_json(v),
            };
            let check_roots_field = |key: &str| match obj.get(key) {
                None | Some(Value::Null) => ver <= 3,
                Some(v) => is_valid_string_array_json(v),
            };
            check_u32_field("tempMinAgeHours")
                && check_u32_field("radarThresholdMb")
                && check_roots_field("radarExtraRoots")
        }

        fn is_valid_u16_json(val: &Value) -> bool {
            val.as_u64().is_some_and(|n| u16::try_from(n).is_ok())
        }

        fn is_valid_monitor_json(val: &Value) -> bool {
            let Some(obj) = val.as_object() else {
                return false;
            };
            obj.get("sampleIntervalMs").is_some_and(is_valid_u32_json)
                && obj.get("sensorsEnabled").is_some_and(Value::is_boolean)
                && obj
                    .get("acpiThermalFallback")
                    .is_some_and(Value::is_boolean)
                && obj.get("fpsEnabled").is_some_and(Value::is_boolean)
                && obj.get("prometheusEnabled").is_some_and(Value::is_boolean)
                && obj.get("prometheusPort").is_some_and(is_valid_u16_json)
        }

        fn is_valid_session_profile_json(val: &Value) -> bool {
            val.as_object()
                .and_then(|obj| obj.get("tameApps"))
                .is_some_and(is_valid_string_array_json)
        }

        fn is_valid_sessions_json(val: &Value) -> bool {
            let Some(obj) = val.as_object() else {
                return false;
            };
            ["focus", "game", "battery", "present"]
                .iter()
                .all(|key| obj.get(*key).is_some_and(is_valid_session_profile_json))
        }

        fn is_valid_calibration_json(val: &Value) -> bool {
            val.as_object()
                .and_then(|obj| obj.get("dismissed"))
                .is_some_and(Value::is_boolean)
        }

        fn expected_valid_config_fields(value: &Value, ver: u32) -> Option<ExpectedValidFields> {
            let obj = value.as_object()?;

            let theme = match obj.get("theme").and_then(Value::as_str)? {
                "dark" => ThemeMode::Dark,
                "light" => ThemeMode::Light,
                "system" => ThemeMode::System,
                _ => return None,
            };
            let start_minimized = obj.get("startMinimized").and_then(Value::as_bool)?;

            let modules_obj = obj.get("modules").and_then(Value::as_object)?;
            let modules = ModulesConfig {
                monitor: modules_obj.get("monitor").and_then(Value::as_bool)?,
                power: modules_obj.get("power").and_then(Value::as_bool)?,
                processes: modules_obj.get("processes").and_then(Value::as_bool)?,
                hygiene: modules_obj.get("hygiene").and_then(Value::as_bool)?,
            };

            let palette_shortcut = match obj.get("paletteShortcut") {
                None | Some(Value::Null) if ver == 1 => DEFAULT_PALETTE_SHORTCUT.to_string(),
                Some(Value::String(s)) => s.clone(),
                _ => return None,
            };

            let expect_default_power = match obj.get("power") {
                None | Some(Value::Null) if ver == 1 => true,
                Some(p) if is_valid_power_json(p) => false,
                _ => return None,
            };

            let expect_default_hygiene = match obj.get("hygiene") {
                None | Some(Value::Null) if ver <= 2 => true,
                Some(h) if is_valid_hygiene_json(h, ver) => false,
                _ => return None,
            };

            let expect_default_monitor = match obj.get("monitor") {
                None | Some(Value::Null) if ver <= 4 => true,
                Some(m) if is_valid_monitor_json(m) => false,
                _ => return None,
            };

            let expect_default_sessions = match obj.get("sessions") {
                None | Some(Value::Null) if ver <= 5 => true,
                Some(s) if is_valid_sessions_json(s) => false,
                _ => return None,
            };

            let expect_migrated_calibration = match obj.get("calibration") {
                None | Some(Value::Null) if ver <= 6 => true,
                Some(c) if is_valid_calibration_json(c) => false,
                _ => return None,
            };

            Some(ExpectedValidFields {
                theme,
                start_minimized,
                palette_shortcut,
                modules,
                expect_default_power,
                expect_default_hygiene,
                expect_default_monitor,
                expect_default_sessions,
                expect_migrated_calibration,
            })
        }

        fn assert_tame_apps_sanitized(apps: &[String]) -> Result<(), TestCaseError> {
            prop_assert!(apps.len() <= MAX_SESSION_TAME_APPS);
            let mut seen = HashSet::new();
            for app in apps {
                prop_assert_eq!(app.trim(), app.as_str());
                let key = normalize_tame_app_key(app);
                prop_assert!(key.is_some());
                prop_assert!(
                    seen.insert(key.unwrap()),
                    "duplicate tame app survived sanitization"
                );
            }
            Ok(())
        }

        fn assert_roots_sanitized(
            roots: &[String],
            max_len: usize,
            label: &str,
        ) -> Result<(), TestCaseError> {
            prop_assert!(roots.len() <= max_len);
            let mut seen = HashSet::new();
            for root in roots {
                prop_assert!(!root.is_empty());
                prop_assert_eq!(root.trim().trim_end_matches(['\\', '/']), root.as_str());
                let key = root.replace('/', "\\").to_ascii_lowercase();
                prop_assert!(seen.insert(key), "duplicate {label} survived sanitization");
            }
            Ok(())
        }

        fn assert_config_sanitized(config: &AppConfig) -> Result<(), TestCaseError> {
            prop_assert_eq!(config.schema_version, CONFIG_SCHEMA_VERSION);
            prop_assert!((1..=240).contains(&config.power.smart_idle.idle_minutes));
            prop_assert!((1..=90).contains(&config.power.smart_idle.max_cpu_percent));
            prop_assert!(config.power.smart_idle.max_net_kbps <= 100_000);
            prop_assert!((1..=365).contains(&config.hygiene.stale_days));
            prop_assert!(config.hygiene.temp_min_age_hours <= 168);
            prop_assert!((50..=10_000).contains(&config.hygiene.radar_threshold_mb));
            assert_roots_sanitized(
                &config.hygiene.project_scan_roots,
                MAX_PROJECT_SCAN_ROOTS,
                "project scan root",
            )?;
            assert_roots_sanitized(
                &config.hygiene.radar_extra_roots,
                MAX_RADAR_EXTRA_ROOTS,
                "radar extra root",
            )?;
            prop_assert!(
                (MIN_MONITOR_INTERVAL_MS..=MAX_MONITOR_INTERVAL_MS)
                    .contains(&config.monitor.sample_interval_ms)
            );
            prop_assert!(config.monitor.prometheus_port >= MIN_PROMETHEUS_PORT);
            assert_tame_apps_sanitized(&config.sessions.focus.tame_apps)?;
            assert_tame_apps_sanitized(&config.sessions.game.tame_apps)?;
            assert_tame_apps_sanitized(&config.sessions.battery.tame_apps)?;
            assert_tame_apps_sanitized(&config.sessions.present.tame_apps)?;
            Ok(())
        }

        proptest! {
            #![proptest_config(ProptestConfig {
                failure_persistence: None,
                cases: 48,
                ..ProptestConfig::default()
            })]

            #[test]
            fn prop_config_load_never_panics_and_always_sanitizes(case in config_case_strategy()) {
                let dir = TempDir::new().unwrap();
                let path = dir.path().join("config.json");
                let raw_bytes: Vec<u8> = match &case {
                    ConfigCase::RawBytes(bytes) | ConfigCase::GuaranteedInvalidUtf8(bytes) => {
                        bytes.clone()
                    }
                    ConfigCase::JsonObject(val) => serde_json::to_vec(val).unwrap(),
                };
                fs::write(&path, &raw_bytes).unwrap();

                let store = ConfigStore::new(path.clone());
                let result = store.load_or_init();

                let utf8_ok = std::str::from_utf8(&raw_bytes).ok();
                let parsed_json = utf8_ok.and_then(|s| serde_json::from_str::<Value>(s).ok());
                let parsed_version = parsed_json.as_ref().and_then(|v| {
                    v.get("schemaVersion")
                        .and_then(Value::as_u64)
                        .and_then(|n| u32::try_from(n).ok())
                });

                if utf8_ok.is_none() || parsed_json.is_none() || matches!(parsed_version, None | Some(0)) {
                    let loaded = result.expect("invalid UTF-8, bad JSON, or schemaVersion == 0 must recover cleanly");
                    let notice = loaded
                        .notice
                        .expect("corrupt config recovery must emit a ConfigNotice");
                    prop_assert_eq!(notice.code, ErrorCode::ConfigCorrupt);
                    let backup_path = PathBuf::from(
                        notice
                            .backup_path
                            .expect("corrupt config recovery must report backup_path"),
                    );
                    prop_assert!(backup_path.exists());
                    prop_assert_eq!(fs::read(&backup_path).unwrap(), raw_bytes);
                    prop_assert_eq!(&loaded.config, &AppConfig::default());
                    assert_config_sanitized(&loaded.config)?;
                } else if let Some(ver) = parsed_version
                    && ver > CONFIG_SCHEMA_VERSION
                {
                    let err = result.expect_err("future schemaVersion must fail without overwriting");
                    prop_assert_eq!(err.code, ErrorCode::ConfigUnsupportedVersion);
                    prop_assert_eq!(fs::read(&path).unwrap(), raw_bytes);
                } else {
                    let ver = parsed_version
                        .expect("non-corrupt, non-future branch must have schemaVersion in 1..=5");
                    let loaded = result.expect("supported schemaVersion must either load or recover as corrupt");
                    let json_val = parsed_json
                        .as_ref()
                        .expect("supported schemaVersion requires parsed JSON value");
                    if let Some(expected) = expected_valid_config_fields(json_val, ver) {
                        prop_assert!(
                            loaded.notice.is_none(),
                            "structurally valid v{ver} config must load without ConfigCorrupt notice; got {:?}",
                            loaded.notice
                        );
                        prop_assert_eq!(loaded.config.theme, expected.theme);
                        prop_assert_eq!(loaded.config.start_minimized, expected.start_minimized);
                        prop_assert_eq!(
                            loaded.config.palette_shortcut.as_str(),
                            expected.palette_shortcut.as_str()
                        );
                        prop_assert_eq!(&loaded.config.modules, &expected.modules);
                        if expected.expect_default_power {
                            prop_assert_eq!(&loaded.config.power, &PowerConfig::default());
                        }
                        if expected.expect_default_hygiene {
                            prop_assert_eq!(&loaded.config.hygiene, &HygieneConfig::default());
                        }
                        if expected.expect_default_monitor {
                            prop_assert_eq!(&loaded.config.monitor, &MonitorConfig::default());
                        }
                        if expected.expect_default_sessions {
                            prop_assert_eq!(
                                &loaded.config.sessions,
                                &SessionProfilesConfig::default()
                            );
                        }
                        if expected.expect_migrated_calibration {
                            prop_assert_eq!(
                                &loaded.config.calibration,
                                &CalibrationConfig { dismissed: true }
                            );
                        }
                    } else {
                        prop_assert!(
                            loaded
                                .notice
                                .as_ref()
                                .is_some_and(|n| n.code == ErrorCode::ConfigCorrupt),
                            "structurally invalid v{ver} config must emit ConfigCorrupt notice"
                        );
                        let notice = loaded.notice.expect("checked Some above");
                        let backup_path = PathBuf::from(
                            notice
                                .backup_path
                                .expect("corrupt recovery must report backup_path"),
                        );
                        prop_assert!(backup_path.exists());
                        prop_assert_eq!(fs::read(&backup_path).unwrap(), raw_bytes);
                        prop_assert_eq!(&loaded.config, &AppConfig::default());
                    }
                    assert_config_sanitized(&loaded.config)?;
                }

                // Zero leftover .tmp files in config directory.
                let leftover_tmp = fs::read_dir(dir.path())
                    .unwrap()
                    .filter_map(Result::ok)
                    .any(|e| {
                        e.path()
                            .extension()
                            .and_then(|ext| ext.to_str())
                            .is_some_and(|ext| ext.eq_ignore_ascii_case("tmp"))
                    });
                prop_assert!(!leftover_tmp, "no leftover .tmp files allowed after load_or_init");
            }

            #[test]
            fn prop_monitor_config_sanitized_round_trips_through_json(
                sample_interval_ms in any::<u32>(),
                sensors_enabled in any::<bool>(),
                acpi_thermal_fallback in any::<bool>(),
                fps_enabled in any::<bool>(),
                prometheus_enabled in any::<bool>(),
                prometheus_port in any::<u16>(),
            ) {
                let raw = MonitorConfig {
                    sample_interval_ms,
                    sensors_enabled,
                    acpi_thermal_fallback,
                    fps_enabled,
                    prometheus_enabled,
                    prometheus_port,
                };
                let sanitized = raw.sanitized();

                prop_assert!(
                    (MIN_MONITOR_INTERVAL_MS..=MAX_MONITOR_INTERVAL_MS)
                        .contains(&sanitized.sample_interval_ms)
                );
                prop_assert!(sanitized.prometheus_port >= MIN_PROMETHEUS_PORT);
                prop_assert_eq!(sanitized.sensors_enabled, raw.sensors_enabled);
                prop_assert_eq!(sanitized.acpi_thermal_fallback, raw.acpi_thermal_fallback);
                prop_assert_eq!(sanitized.fps_enabled, raw.fps_enabled);
                prop_assert_eq!(sanitized.prometheus_enabled, raw.prometheus_enabled);
                prop_assert_eq!(&sanitized.sanitized(), &sanitized);

                let encoded = serde_json::to_string(&sanitized).unwrap();
                let decoded: MonitorConfig = serde_json::from_str(&encoded).unwrap();
                prop_assert_eq!(decoded, sanitized);
            }
        }
    }
}
