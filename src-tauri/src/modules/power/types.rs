use serde::{Deserialize, Serialize};
use specta::Type;

use crate::core::config::{SmartIdleAction, SmartIdleConfig};
use crate::core::platform::power::RawPowerPlan;

pub const GUID_BALANCED: &str = "381b4222-f694-41f0-9685-ff5bb260df2e";
pub const GUID_HIGH_PERFORMANCE: &str = "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c";
pub const GUID_POWER_SAVER: &str = "a1841308-3541-4fab-bc81-f71556f20b4a";
pub const GUID_ULTIMATE_PERFORMANCE: &str = "e9a42b02-d5df-448d-aa00-03f14749eb61";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum PowerPlanKind {
    Balanced,
    HighPerformance,
    PowerSaver,
    UltimatePerformance,
    Custom,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PowerPlan {
    pub guid: String,
    pub name: String,
    pub kind: PowerPlanKind,
    pub is_active: bool,
}

impl From<RawPowerPlan> for PowerPlan {
    fn from(raw: RawPowerPlan) -> Self {
        let kind = classify_power_plan(&raw.guid, &raw.name);
        Self {
            guid: raw.guid,
            name: raw.name,
            kind,
            is_active: raw.is_active,
        }
    }
}

pub fn classify_power_plan(guid: &str, name: &str) -> PowerPlanKind {
    let normalized = guid
        .trim()
        .trim_start_matches('{')
        .trim_end_matches('}')
        .to_ascii_lowercase();

    match normalized.as_str() {
        GUID_BALANCED => PowerPlanKind::Balanced,
        GUID_HIGH_PERFORMANCE => PowerPlanKind::HighPerformance,
        GUID_POWER_SAVER => PowerPlanKind::PowerSaver,
        GUID_ULTIMATE_PERFORMANCE => PowerPlanKind::UltimatePerformance,
        _ => {
            let lower = name.to_ascii_lowercase();
            if lower.contains("ultimate") {
                PowerPlanKind::UltimatePerformance
            } else if lower.contains("high performance") {
                PowerPlanKind::HighPerformance
            } else if lower.contains("power saver") {
                PowerPlanKind::PowerSaver
            } else if lower.contains("balanced") {
                PowerPlanKind::Balanced
            } else {
                PowerPlanKind::Custom
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type, Default)]
#[serde(rename_all = "snake_case")]
pub enum KeepAwakeMode {
    #[default]
    Off,
    Indefinite,
    Timed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type, Default)]
#[serde(rename_all = "camelCase")]
pub struct KeepAwakeState {
    pub active: bool,
    pub mode: KeepAwakeMode,
    pub keep_display_on: bool,
    pub duration_minutes: Option<u32>,
    pub started_at: Option<String>,
    pub expires_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type, Default)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum SmartIdlePhase {
    #[default]
    Disabled,
    Monitoring,
    PausedByKeepAwake,
    // Another app holds a sleep lock that conflicts with the configured action.
    PausedByExternalLock,
    // Windows did not report sleep locks, so acting could override another app.
    PausedByUnknownLock,
    CountingDown {
        #[serde(rename = "secondsRemaining")]
        seconds_remaining: u32,
    },
    Triggered,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type, Default)]
#[serde(rename_all = "camelCase")]
pub struct SmartIdleStatus {
    pub config: SmartIdleConfig,
    pub phase: SmartIdlePhase,
    pub last_idle_seconds: Option<u32>,
    pub last_cpu_percent: Option<u8>,
    pub last_net_kbps: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SmartIdleDryRunResult {
    pub would_trigger: bool,
    pub keep_awake_inhibiting: bool,
    pub user_idle_seconds: u32,
    pub required_idle_seconds: u32,
    pub cpu_percent: Option<u8>,
    pub max_cpu_percent: u8,
    pub net_kbps: Option<u32>,
    pub max_net_kbps: u32,
    pub action: SmartIdleAction,
    pub summary: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type, Default)]
#[serde(rename_all = "snake_case")]
pub enum BatteryAvailability {
    #[default]
    NotPresent,
    Ready,
    Degraded,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type, Default)]
#[serde(rename_all = "snake_case")]
pub enum PowerSource {
    Ac,
    Battery,
    #[default]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type, Default)]
#[serde(rename_all = "snake_case")]
pub enum BatteryChargeState {
    Charging,
    Discharging,
    Full,
    PluggedInNotCharging,
    Critical,
    #[default]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type, Default)]
#[serde(rename_all = "camelCase")]
pub struct BatteryTelemetry {
    pub availability: BatteryAvailability,
    pub power_source: PowerSource,
    pub charge_state: BatteryChargeState,
    pub charge_percent: Option<u8>,
    /// Signed power rate in milliwatts (negative = discharging, positive = charging, 0 = idle).
    pub power_mw: Option<i32>,
    /// Estimated remaining discharge runtime in seconds (only populated while discharging).
    pub estimated_runtime_seconds: Option<u32>,
    pub designed_capacity_mwh: Option<u32>,
    pub full_charged_capacity_mwh: Option<u32>,
    pub current_capacity_mwh: Option<u32>,
    /// Battery health percentage (`0..=100`, clamped at 100 when full > designed).
    pub health_percent: Option<u8>,
    /// Battery wear percentage (`0..=100`, equal to `100 - health_percent`).
    pub wear_percent: Option<u8>,
    /// Reported charge cycle count (maximum non-zero count across packs when multi-battery).
    pub cycle_count: Option<u32>,
    pub voltage_mv: Option<u32>,
    pub battery_count: u8,
    pub capacity_relative: bool,
    pub degraded_reason: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type, Default)]
#[serde(rename_all = "snake_case")]
pub enum SleepLockState {
    #[default]
    Clear,
    ExternalActive,
    MaskedByCaliber,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type, Default)]
#[serde(rename_all = "camelCase")]
pub struct SleepLockStatus {
    pub available: bool,
    pub system_lock: SleepLockState,
    pub display_lock: SleepLockState,
    pub away_mode_external: bool,
    pub has_external_lock: bool,
    pub unavailable_reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type, Default)]
#[serde(rename_all = "camelCase")]
pub struct PowerTelemetry {
    pub battery: BatteryTelemetry,
    pub sleep_lock: SleepLockStatus,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PowerSnapshot {
    pub keep_awake: KeepAwakeState,
    pub plans: Vec<PowerPlan>,
    pub active_plan_guid: Option<String>,
    pub previous_plan_guid: Option<String>,
    pub previous_plan_name: Option<String>,
    pub modern_standby_limited: bool,
    pub plans_error: Option<String>,
    pub smart_idle: SmartIdleStatus,
    pub battery: BatteryTelemetry,
    pub sleep_lock: SleepLockStatus,
}
