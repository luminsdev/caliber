//! Pure-Rust normalization for laptop battery telemetry and external sleep-lock status.

use crate::core::platform::power::{RawBatterySnapshot, RawExecutionState, RawSystemPowerStatus};
use crate::modules::power::types::{
    BatteryAvailability, BatteryChargeState, BatteryTelemetry, KeepAwakeState, PowerSource,
    SleepLockState, SleepLockStatus,
};

const BATTERY_POWER_ON_LINE: u32 = 0x0000_0001;
const BATTERY_DISCHARGING: u32 = 0x0000_0002;
const BATTERY_CHARGING: u32 = 0x0000_0004;
const BATTERY_CRITICAL: u32 = 0x0000_0008;
const BATTERY_CAPACITY_RELATIVE: u32 = 0x4000_0000;

const BATTERY_UNKNOWN_CAPACITY: u32 = u32::MAX;
const BATTERY_UNKNOWN_VOLTAGE: u32 = u32::MAX;
const BATTERY_UNKNOWN_TIME: u32 = u32::MAX;
const BATTERY_UNKNOWN_RATE: i32 = i32::MIN;

const SPS_FLAG_CRITICAL: u8 = 0x04;
const SPS_FLAG_CHARGING: u8 = 0x08;
const SPS_FLAG_NO_SYSTEM_BATTERY: u8 = 0x80;
const SPS_UNKNOWN_BYTE: u8 = 0xFF;

const DEGRADED_BATTERY_REASON: &str = "Detailed battery wattage and wear sensors are unavailable on this device; showing basic Windows charge status.";

fn power_source_from_sps(sps: Option<RawSystemPowerStatus>) -> PowerSource {
    match sps.map(|s| s.ac_line_status) {
        Some(0) => PowerSource::Battery,
        Some(1) => PowerSource::Ac,
        _ => PowerSource::Unknown,
    }
}

fn sps_charge_percent(sps: Option<RawSystemPowerStatus>) -> Option<u8> {
    sps.and_then(|s| (s.battery_life_percent <= 100).then_some(s.battery_life_percent))
}

fn sps_runtime_seconds(sps: Option<RawSystemPowerStatus>) -> Option<u32> {
    sps.and_then(|s| {
        (s.battery_life_time_secs != BATTERY_UNKNOWN_TIME && s.battery_life_time_secs > 0)
            .then_some(s.battery_life_time_secs)
    })
}

fn rounded_percent(numerator: u64, denominator: u64) -> Option<u8> {
    if denominator == 0 {
        return None;
    }
    let pct = numerator
        .saturating_mul(100)
        .saturating_add(denominator / 2)
        / denominator;
    Some(u8::try_from(pct.min(100)).unwrap_or(100))
}

/// Normalizes raw Windows power status and per-pack battery IOCTL reads into UI-ready telemetry.
pub fn build_battery_telemetry(raw: &RawBatterySnapshot) -> BatteryTelemetry {
    let sps = raw.system_power;
    let sps_source = power_source_from_sps(sps);
    let sps_pct = sps_charge_percent(sps);
    let sps_runtime = sps_runtime_seconds(sps);

    let sps_has_battery = sps.is_some_and(|s| {
        s.battery_flag != SPS_UNKNOWN_BYTE && (s.battery_flag & SPS_FLAG_NO_SYSTEM_BATTERY) == 0
    });

    if raw.devices.is_empty() {
        if (raw.device_interfaces_found == 0 || raw.ioctl_error.is_none()) && !sps_has_battery {
            return BatteryTelemetry {
                availability: BatteryAvailability::NotPresent,
                power_source: sps_source,
                charge_state: BatteryChargeState::Unknown,
                battery_count: 0,
                ..BatteryTelemetry::default()
            };
        }

        let sps_flag = sps.map_or(SPS_UNKNOWN_BYTE, |s| s.battery_flag);
        let sps_critical = sps_flag != SPS_UNKNOWN_BYTE && (sps_flag & SPS_FLAG_CRITICAL) != 0;
        let sps_charging = sps_flag != SPS_UNKNOWN_BYTE && (sps_flag & SPS_FLAG_CHARGING) != 0;

        let charge_state = if sps_critical {
            BatteryChargeState::Critical
        } else if sps_charging {
            BatteryChargeState::Charging
        } else if sps_source == PowerSource::Battery {
            BatteryChargeState::Discharging
        } else if sps_source == PowerSource::Ac && sps_pct.is_some_and(|pct| pct >= 99) {
            BatteryChargeState::Full
        } else if sps_source == PowerSource::Ac {
            BatteryChargeState::PluggedInNotCharging
        } else {
            BatteryChargeState::Unknown
        };

        let estimated_runtime_seconds = if matches!(
            charge_state,
            BatteryChargeState::Discharging | BatteryChargeState::Critical
        ) {
            sps_runtime
        } else {
            None
        };

        return BatteryTelemetry {
            availability: BatteryAvailability::Degraded,
            power_source: sps_source,
            charge_state,
            charge_percent: sps_pct,
            estimated_runtime_seconds,
            battery_count: raw.device_interfaces_found,
            degraded_reason: Some(DEGRADED_BATTERY_REASON.to_string()),
            ..BatteryTelemetry::default()
        };
    }

    let device_count = raw.devices.len();
    let battery_count = u8::try_from(device_count).unwrap_or(u8::MAX);
    let capacity_relative = raw
        .devices
        .iter()
        .any(|d| (d.capabilities & BATTERY_CAPACITY_RELATIVE) != 0);

    let mut sum_designed: u64 = 0;
    let mut designed_count: usize = 0;
    let mut sum_full: u64 = 0;
    let mut full_count: usize = 0;
    let mut sum_current: u64 = 0;
    let mut current_count: usize = 0;
    let mut paired_charge_current: u64 = 0;
    let mut paired_charge_full: u64 = 0;
    let mut paired_charge_count: usize = 0;
    let mut paired_health_full: u64 = 0;
    let mut paired_health_designed: u64 = 0;
    let mut paired_health_count: usize = 0;
    let mut sum_rate: i64 = 0;
    let mut rate_count: usize = 0;
    let mut sum_voltage: u64 = 0;
    let mut voltage_count: u64 = 0;
    let mut max_cycle_count: Option<u32> = None;

    let mut any_on_line = false;
    let mut any_critical = false;
    let mut any_charging = false;
    let mut any_discharging = false;

    for device in &raw.devices {
        let designed = (device.designed_capacity != BATTERY_UNKNOWN_CAPACITY
            && device.designed_capacity > 0)
            .then_some(u64::from(device.designed_capacity));
        let full = (device.full_charged_capacity != BATTERY_UNKNOWN_CAPACITY
            && device.full_charged_capacity > 0)
            .then_some(u64::from(device.full_charged_capacity));
        let current = (device.current_capacity != BATTERY_UNKNOWN_CAPACITY)
            .then_some(u64::from(device.current_capacity));

        if let Some(design_cap) = designed {
            sum_designed = sum_designed.saturating_add(design_cap);
            designed_count = designed_count.saturating_add(1);
        }
        if let Some(full_cap) = full {
            sum_full = sum_full.saturating_add(full_cap);
            full_count = full_count.saturating_add(1);
        }
        if let Some(curr_cap) = current {
            sum_current = sum_current.saturating_add(curr_cap);
            current_count = current_count.saturating_add(1);
        }
        if let (Some(curr_cap), Some(full_cap)) = (current, full) {
            paired_charge_current = paired_charge_current.saturating_add(curr_cap);
            paired_charge_full = paired_charge_full.saturating_add(full_cap);
            paired_charge_count = paired_charge_count.saturating_add(1);
        }
        if let (Some(full_cap), Some(design_cap)) = (full, designed) {
            paired_health_full = paired_health_full.saturating_add(full_cap);
            paired_health_designed = paired_health_designed.saturating_add(design_cap);
            paired_health_count = paired_health_count.saturating_add(1);
        }
        if device.rate_mw != BATTERY_UNKNOWN_RATE {
            sum_rate = sum_rate.saturating_add(i64::from(device.rate_mw));
            rate_count = rate_count.saturating_add(1);
        }
        if device.voltage_mv != BATTERY_UNKNOWN_VOLTAGE && device.voltage_mv > 0 {
            sum_voltage = sum_voltage.saturating_add(u64::from(device.voltage_mv));
            voltage_count = voltage_count.saturating_add(1);
        }
        if device.cycle_count > 0 {
            max_cycle_count = Some(
                max_cycle_count.map_or(device.cycle_count, |prev| prev.max(device.cycle_count)),
            );
        }

        if (device.power_state & BATTERY_POWER_ON_LINE) != 0 {
            any_on_line = true;
        }
        if (device.power_state & BATTERY_CRITICAL) != 0 {
            any_critical = true;
        }
        if (device.power_state & BATTERY_CHARGING) != 0 {
            any_charging = true;
        }
        if (device.power_state & BATTERY_DISCHARGING) != 0 {
            any_discharging = true;
        }
    }

    let power_source = match sps_source {
        PowerSource::Ac | PowerSource::Battery => sps_source,
        PowerSource::Unknown => {
            if any_on_line {
                PowerSource::Ac
            } else if any_discharging {
                PowerSource::Battery
            } else {
                PowerSource::Unknown
            }
        }
    };

    let all_designed_known = designed_count == device_count;
    let all_full_known = full_count == device_count;
    let all_current_known = current_count == device_count;
    let all_rates_known = rate_count == device_count;

    let charge_percent = if paired_charge_count == device_count && paired_charge_full > 0 {
        rounded_percent(paired_charge_current, paired_charge_full)
    } else {
        sps_pct.or_else(|| {
            (paired_charge_count > 0 && paired_charge_full > 0)
                .then(|| rounded_percent(paired_charge_current, paired_charge_full))
                .flatten()
        })
    };

    let (health_percent, wear_percent) = if paired_health_count > 0 && paired_health_designed > 0 {
        match rounded_percent(paired_health_full, paired_health_designed) {
            Some(health) => (Some(health), Some(100 - health)),
            None => (None, None),
        }
    } else {
        (None, None)
    };

    let power_mw = if !capacity_relative && all_rates_known {
        let clamped = sum_rate.clamp(i64::from(i32::MIN + 1), i64::from(i32::MAX));
        i32::try_from(clamped).ok()
    } else {
        None
    };

    let designed_capacity_mwh = if !capacity_relative && all_designed_known {
        Some(u32::try_from(sum_designed).unwrap_or(u32::MAX))
    } else {
        None
    };
    let full_charged_capacity_mwh = if !capacity_relative && all_full_known {
        Some(u32::try_from(sum_full).unwrap_or(u32::MAX))
    } else {
        None
    };
    let current_capacity_mwh = if !capacity_relative && all_current_known {
        Some(u32::try_from(sum_current).unwrap_or(u32::MAX))
    } else {
        None
    };

    let voltage_mv = sum_voltage
        .checked_div(voltage_count)
        .and_then(|avg| u32::try_from(avg).ok());

    let charge_state = if any_critical {
        BatteryChargeState::Critical
    } else if any_charging || (power_source == PowerSource::Ac && power_mw.is_some_and(|w| w > 0)) {
        BatteryChargeState::Charging
    } else if any_discharging
        || (power_source == PowerSource::Battery && power_mw.is_some_and(|w| w < 0))
    {
        BatteryChargeState::Discharging
    } else if power_source == PowerSource::Ac
        && (charge_percent.is_some_and(|pct| pct >= 99)
            || (power_mw == Some(0) && charge_percent.is_some_and(|pct| pct >= 95)))
    {
        BatteryChargeState::Full
    } else if power_source == PowerSource::Ac {
        BatteryChargeState::PluggedInNotCharging
    } else if power_source == PowerSource::Battery {
        BatteryChargeState::Discharging
    } else {
        BatteryChargeState::Unknown
    };

    let estimated_runtime_seconds = if matches!(
        charge_state,
        BatteryChargeState::Discharging | BatteryChargeState::Critical
    ) {
        let computed_fallback =
            if !capacity_relative && all_current_known && all_rates_known && sum_current > 0 {
                power_mw.and_then(|rate| {
                    if rate < 0 {
                        let secs = sum_current.saturating_mul(3600)
                            / u64::from(rate.unsigned_abs()).max(1);
                        if secs > 0 {
                            Some(u32::try_from(secs).unwrap_or(u32::MAX))
                        } else {
                            None
                        }
                    } else {
                        None
                    }
                })
            } else {
                None
            };

        if raw.devices.len() == 1 {
            let device_est_time = raw.devices[0]
                .estimated_time_secs
                .filter(|&t| t != BATTERY_UNKNOWN_TIME && t > 0);
            device_est_time.or(sps_runtime).or(computed_fallback)
        } else {
            // Multiple battery packs may discharge in parallel, so summing per-pack
            // `estimated_time_secs` can double-count runtime; rely on Windows aggregate
            // `GetSystemPowerStatus` runtime or the summed-capacity / summed-rate ratio.
            sps_runtime.or(computed_fallback)
        }
    } else {
        None
    };

    BatteryTelemetry {
        availability: BatteryAvailability::Ready,
        power_source,
        charge_state,
        charge_percent,
        power_mw,
        estimated_runtime_seconds,
        designed_capacity_mwh,
        full_charged_capacity_mwh,
        current_capacity_mwh,
        health_percent,
        wear_percent,
        cycle_count: max_cycle_count,
        voltage_mv,
        battery_count,
        capacity_relative,
        degraded_reason: None,
    }
}

/// Resolves system-wide execution state flags against Caliber's live Keep Awake state.
pub fn resolve_sleep_lock_status(
    raw: Result<RawExecutionState, &str>,
    keep_awake: &KeepAwakeState,
) -> SleepLockStatus {
    let state = match raw {
        Ok(state) => state,
        Err(reason) => {
            return SleepLockStatus {
                available: false,
                system_lock: SleepLockState::Clear,
                display_lock: SleepLockState::Clear,
                away_mode_external: false,
                has_external_lock: false,
                unavailable_reason: Some(if reason.trim().is_empty() {
                    "Windows did not report system sleep-lock state.".to_string()
                } else {
                    reason.to_string()
                }),
            };
        }
    };

    let caliber_system = keep_awake.active;
    let caliber_display = keep_awake.active && keep_awake.keep_display_on;

    let system_lock = if !state.system_required {
        SleepLockState::Clear
    } else if caliber_system {
        SleepLockState::MaskedByCaliber
    } else {
        SleepLockState::ExternalActive
    };

    let display_lock = if !state.display_required {
        SleepLockState::Clear
    } else if caliber_display {
        SleepLockState::MaskedByCaliber
    } else {
        SleepLockState::ExternalActive
    };

    let away_mode_external = state.away_mode_required;
    let has_external_lock = system_lock == SleepLockState::ExternalActive
        || display_lock == SleepLockState::ExternalActive
        || away_mode_external;

    SleepLockStatus {
        available: true,
        system_lock,
        display_lock,
        away_mode_external,
        has_external_lock,
        unavailable_reason: None,
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::core::platform::power::{RawBatteryDeviceSample, RawSystemPowerStatus};
    use crate::modules::power::types::{
        BatteryAvailability, BatteryChargeState, KeepAwakeMode, PowerSource, SleepLockState,
    };

    const SYSTEM_BATTERY: u32 = 0x8000_0000;
    const CAPACITY_RELATIVE: u32 = 0x4000_0000;
    const POWER_ON_LINE: u32 = 0x0000_0001;
    const DISCHARGING: u32 = 0x0000_0002;
    const CHARGING: u32 = 0x0000_0004;

    fn keep_awake_off() -> KeepAwakeState {
        KeepAwakeState::default()
    }

    fn keep_awake_active(keep_display_on: bool) -> KeepAwakeState {
        KeepAwakeState {
            active: true,
            mode: KeepAwakeMode::Indefinite,
            keep_display_on,
            duration_minutes: None,
            started_at: None,
            expires_at: None,
        }
    }

    #[test]
    fn desktop_without_battery_returns_not_present() {
        let raw = RawBatterySnapshot {
            system_power: Some(RawSystemPowerStatus {
                ac_line_status: 1,
                battery_flag: 128,
                battery_life_percent: 255,
                battery_life_time_secs: u32::MAX,
            }),
            devices: Vec::new(),
            device_interfaces_found: 0,
            ioctl_error: None,
        };

        let result = build_battery_telemetry(&raw);
        assert_eq!(result.availability, BatteryAvailability::NotPresent);
        assert_eq!(result.battery_count, 0);
        assert_eq!(result.degraded_reason, None);
        assert_eq!(result.power_source, PowerSource::Ac);
    }

    #[test]
    fn desktop_with_non_system_ups_interface_and_no_ioctl_error_returns_not_present() {
        let raw = RawBatterySnapshot {
            system_power: Some(RawSystemPowerStatus {
                ac_line_status: 1,
                battery_flag: 128,
                battery_life_percent: 255,
                battery_life_time_secs: u32::MAX,
            }),
            devices: Vec::new(),
            // E.g. USB HID UPS or empty battery bay skipped cleanly with Ok(None) and zero IOCTL errors.
            device_interfaces_found: 1,
            ioctl_error: None,
        };

        let result = build_battery_telemetry(&raw);
        assert_eq!(result.availability, BatteryAvailability::NotPresent);
        assert_eq!(result.battery_count, 0);
        assert_eq!(result.degraded_reason, None);
    }

    #[test]
    fn discharging_laptop_computes_watts_health_wear_and_runtime() {
        let raw = RawBatterySnapshot {
            system_power: Some(RawSystemPowerStatus {
                ac_line_status: 0,
                battery_flag: 1,
                battery_life_percent: 78,
                battery_life_time_secs: 11_880,
            }),
            devices: vec![RawBatteryDeviceSample {
                capabilities: SYSTEM_BATTERY,
                designed_capacity: 54_000,
                full_charged_capacity: 48_200,
                cycle_count: 142,
                power_state: DISCHARGING,
                current_capacity: 37_596,
                voltage_mv: 15_400,
                rate_mw: -11_400,
                estimated_time_secs: Some(11_880),
            }],
            device_interfaces_found: 1,
            ioctl_error: None,
        };

        let result = build_battery_telemetry(&raw);
        assert_eq!(result.availability, BatteryAvailability::Ready);
        assert_eq!(result.power_source, PowerSource::Battery);
        assert_eq!(result.charge_state, BatteryChargeState::Discharging);
        assert_eq!(result.charge_percent, Some(78));
        assert_eq!(result.power_mw, Some(-11_400));
        assert_eq!(result.designed_capacity_mwh, Some(54_000));
        assert_eq!(result.full_charged_capacity_mwh, Some(48_200));
        assert_eq!(result.current_capacity_mwh, Some(37_596));
        assert_eq!(result.health_percent, Some(89));
        assert_eq!(result.wear_percent, Some(11));
        assert_eq!(result.cycle_count, Some(142));
        assert_eq!(result.voltage_mv, Some(15_400));
        assert_eq!(result.estimated_runtime_seconds, Some(11_880));
        assert_eq!(result.battery_count, 1);
        assert!(!result.capacity_relative);
    }

    #[test]
    fn plugged_in_conservation_mode_classifies_as_plugged_in_not_charging() {
        let raw = RawBatterySnapshot {
            system_power: Some(RawSystemPowerStatus {
                ac_line_status: 1,
                battery_flag: 1,
                battery_life_percent: 80,
                battery_life_time_secs: u32::MAX,
            }),
            devices: vec![RawBatteryDeviceSample {
                capabilities: SYSTEM_BATTERY,
                designed_capacity: 54_000,
                full_charged_capacity: 50_000,
                cycle_count: 40,
                power_state: POWER_ON_LINE,
                current_capacity: 40_000,
                voltage_mv: 16_200,
                rate_mw: 0,
                estimated_time_secs: Some(7_200),
            }],
            device_interfaces_found: 1,
            ioctl_error: None,
        };

        let result = build_battery_telemetry(&raw);
        assert_eq!(result.availability, BatteryAvailability::Ready);
        assert_eq!(result.power_source, PowerSource::Ac);
        assert_eq!(
            result.charge_state,
            BatteryChargeState::PluggedInNotCharging
        );
        assert_eq!(result.charge_percent, Some(80));
        assert_eq!(result.power_mw, Some(0));
        assert_eq!(result.estimated_runtime_seconds, None);
    }

    #[test]
    fn fresh_battery_full_above_designed_clamps_health_to_100_and_wear_to_0() {
        let raw = RawBatterySnapshot {
            system_power: Some(RawSystemPowerStatus {
                ac_line_status: 1,
                battery_flag: 1,
                battery_life_percent: 100,
                battery_life_time_secs: u32::MAX,
            }),
            devices: vec![RawBatteryDeviceSample {
                capabilities: SYSTEM_BATTERY,
                designed_capacity: 54_000,
                full_charged_capacity: 55_200,
                cycle_count: 3,
                power_state: POWER_ON_LINE,
                current_capacity: 55_200,
                voltage_mv: 17_200,
                rate_mw: 0,
                estimated_time_secs: None,
            }],
            device_interfaces_found: 1,
            ioctl_error: None,
        };

        let result = build_battery_telemetry(&raw);
        assert_eq!(result.health_percent, Some(100));
        assert_eq!(result.wear_percent, Some(0));
        assert_eq!(result.designed_capacity_mwh, Some(54_000));
        assert_eq!(result.full_charged_capacity_mwh, Some(55_200));
        assert_eq!(result.charge_state, BatteryChargeState::Full);
    }

    #[test]
    fn relative_capacity_suppresses_mw_and_mwh_but_keeps_percentages() {
        let raw = RawBatterySnapshot {
            system_power: Some(RawSystemPowerStatus {
                ac_line_status: 0,
                battery_flag: 1,
                battery_life_percent: 80,
                battery_life_time_secs: 9_000,
            }),
            devices: vec![RawBatteryDeviceSample {
                capabilities: SYSTEM_BATTERY | CAPACITY_RELATIVE,
                designed_capacity: 100,
                full_charged_capacity: 85,
                cycle_count: 25,
                power_state: DISCHARGING,
                current_capacity: 68,
                voltage_mv: 12_000,
                rate_mw: -10,
                estimated_time_secs: Some(9_000),
            }],
            device_interfaces_found: 1,
            ioctl_error: None,
        };

        let result = build_battery_telemetry(&raw);
        assert_eq!(result.availability, BatteryAvailability::Ready);
        assert!(result.capacity_relative);
        assert_eq!(result.power_mw, None);
        assert_eq!(result.designed_capacity_mwh, None);
        assert_eq!(result.full_charged_capacity_mwh, None);
        assert_eq!(result.current_capacity_mwh, None);
        assert_eq!(result.charge_percent, Some(80));
        assert_eq!(result.health_percent, Some(85));
        assert_eq!(result.wear_percent, Some(15));
        assert_eq!(result.estimated_runtime_seconds, Some(9_000));
    }

    #[test]
    fn sentinel_values_and_zero_cycles_map_to_none() {
        let raw = RawBatterySnapshot {
            system_power: Some(RawSystemPowerStatus {
                ac_line_status: 1,
                battery_flag: 8,
                battery_life_percent: 55,
                battery_life_time_secs: u32::MAX,
            }),
            devices: vec![RawBatteryDeviceSample {
                capabilities: SYSTEM_BATTERY,
                designed_capacity: u32::MAX,
                full_charged_capacity: u32::MAX,
                cycle_count: 0,
                power_state: POWER_ON_LINE | CHARGING,
                current_capacity: u32::MAX,
                voltage_mv: u32::MAX,
                rate_mw: i32::MIN,
                estimated_time_secs: Some(u32::MAX),
            }],
            device_interfaces_found: 1,
            ioctl_error: None,
        };

        let result = build_battery_telemetry(&raw);
        assert_eq!(result.availability, BatteryAvailability::Ready);
        assert_eq!(result.charge_state, BatteryChargeState::Charging);
        assert_eq!(result.charge_percent, Some(55));
        assert_eq!(result.power_mw, None);
        assert_eq!(result.designed_capacity_mwh, None);
        assert_eq!(result.full_charged_capacity_mwh, None);
        assert_eq!(result.current_capacity_mwh, None);
        assert_eq!(result.health_percent, None);
        assert_eq!(result.wear_percent, None);
        assert_eq!(result.cycle_count, None);
        assert_eq!(result.voltage_mv, None);
        assert_eq!(result.estimated_runtime_seconds, None);
    }

    #[test]
    fn multi_battery_aggregates_capacities_rates_and_max_cycle_count() {
        let raw = RawBatterySnapshot {
            system_power: Some(RawSystemPowerStatus {
                ac_line_status: 0,
                battery_flag: 1,
                battery_life_percent: 67,
                battery_life_time_secs: u32::MAX,
            }),
            devices: vec![
                RawBatteryDeviceSample {
                    capabilities: SYSTEM_BATTERY,
                    designed_capacity: 24_000,
                    full_charged_capacity: 20_000,
                    cycle_count: 80,
                    power_state: DISCHARGING,
                    current_capacity: 10_000,
                    voltage_mv: 11_400,
                    rate_mw: -5_000,
                    estimated_time_secs: Some(u32::MAX),
                },
                RawBatteryDeviceSample {
                    capabilities: SYSTEM_BATTERY,
                    designed_capacity: 48_000,
                    full_charged_capacity: 40_000,
                    cycle_count: 150,
                    power_state: DISCHARGING,
                    current_capacity: 30_000,
                    voltage_mv: 11_600,
                    rate_mw: -7_000,
                    estimated_time_secs: Some(u32::MAX),
                },
            ],
            device_interfaces_found: 2,
            ioctl_error: None,
        };

        let result = build_battery_telemetry(&raw);
        assert_eq!(result.availability, BatteryAvailability::Ready);
        assert_eq!(result.battery_count, 2);
        assert_eq!(result.designed_capacity_mwh, Some(72_000));
        assert_eq!(result.full_charged_capacity_mwh, Some(60_000));
        assert_eq!(result.current_capacity_mwh, Some(40_000));
        assert_eq!(result.power_mw, Some(-12_000));
        assert_eq!(result.charge_percent, Some(67));
        assert_eq!(result.health_percent, Some(83));
        assert_eq!(result.wear_percent, Some(17));
        assert_eq!(result.cycle_count, Some(150));
        // Fallback estimated runtime: 40_000 * 3600 / 12_000 = 12_000 seconds.
        assert_eq!(result.estimated_runtime_seconds, Some(12_000));
    }

    #[test]
    fn multi_battery_unknown_current_prefers_sps_or_paired_pack_and_skips_mismatched_fallback() {
        let devices = vec![
            RawBatteryDeviceSample {
                capabilities: SYSTEM_BATTERY,
                designed_capacity: 24_000,
                full_charged_capacity: 20_000,
                cycle_count: 80,
                power_state: DISCHARGING,
                current_capacity: u32::MAX,
                voltage_mv: 11_400,
                rate_mw: -5_000,
                estimated_time_secs: None,
            },
            RawBatteryDeviceSample {
                capabilities: SYSTEM_BATTERY,
                designed_capacity: 48_000,
                full_charged_capacity: 40_000,
                cycle_count: 150,
                power_state: DISCHARGING,
                current_capacity: 30_000,
                voltage_mv: 11_600,
                rate_mw: -7_000,
                estimated_time_secs: None,
            },
        ];

        // When Windows GetSystemPowerStatus has an aggregate percentage, prefer it over a single
        // pack's partial ratio, and never divide Pack 2's current by Pack 1+2's full (50%).
        let with_sps = build_battery_telemetry(&RawBatterySnapshot {
            system_power: Some(RawSystemPowerStatus {
                ac_line_status: 0,
                battery_flag: 1,
                battery_life_percent: 60,
                battery_life_time_secs: u32::MAX,
            }),
            devices: devices.clone(),
            device_interfaces_found: 2,
            ioctl_error: None,
        });
        assert_eq!(with_sps.charge_percent, Some(60));
        assert_eq!(with_sps.health_percent, Some(83));
        assert_eq!(with_sps.wear_percent, Some(17));
        assert_eq!(with_sps.designed_capacity_mwh, Some(72_000));
        assert_eq!(with_sps.full_charged_capacity_mwh, Some(60_000));
        assert_eq!(with_sps.current_capacity_mwh, None);
        assert_eq!(with_sps.estimated_runtime_seconds, None);

        // When GetSystemPowerStatus percentage is unknown, fall back to the paired pack (30k/40k = 75%).
        let without_sps = build_battery_telemetry(&RawBatterySnapshot {
            system_power: Some(RawSystemPowerStatus {
                ac_line_status: 0,
                battery_flag: 1,
                battery_life_percent: 255,
                battery_life_time_secs: u32::MAX,
            }),
            devices,
            device_interfaces_found: 2,
            ioctl_error: None,
        });
        assert_eq!(without_sps.charge_percent, Some(75));
        assert_eq!(without_sps.estimated_runtime_seconds, None);
    }

    #[test]
    fn multi_battery_unknown_full_or_designed_pairs_health_per_pack_and_hides_partial_totals() {
        // Pack 1 lacks full_charged_capacity; Pack 2 has 40k/48k (83% health) and 30k/40k (75% charge).
        let missing_full = build_battery_telemetry(&RawBatterySnapshot {
            system_power: Some(RawSystemPowerStatus {
                ac_line_status: 0,
                battery_flag: 1,
                battery_life_percent: 255,
                battery_life_time_secs: u32::MAX,
            }),
            devices: vec![
                RawBatteryDeviceSample {
                    capabilities: SYSTEM_BATTERY,
                    designed_capacity: 24_000,
                    full_charged_capacity: u32::MAX,
                    cycle_count: 50,
                    power_state: DISCHARGING,
                    current_capacity: 12_000,
                    voltage_mv: 11_400,
                    rate_mw: -4_000,
                    estimated_time_secs: None,
                },
                RawBatteryDeviceSample {
                    capabilities: SYSTEM_BATTERY,
                    designed_capacity: 48_000,
                    full_charged_capacity: 40_000,
                    cycle_count: 90,
                    power_state: DISCHARGING,
                    current_capacity: 30_000,
                    voltage_mv: 11_600,
                    rate_mw: -6_000,
                    estimated_time_secs: None,
                },
            ],
            device_interfaces_found: 2,
            ioctl_error: None,
        });
        assert_eq!(missing_full.health_percent, Some(83));
        assert_eq!(missing_full.wear_percent, Some(17));
        assert_eq!(missing_full.charge_percent, Some(75));
        assert_eq!(missing_full.designed_capacity_mwh, Some(72_000));
        assert_eq!(missing_full.full_charged_capacity_mwh, None);
        assert_eq!(missing_full.current_capacity_mwh, Some(42_000));

        // Pack 1 lacks designed_capacity; Pack 2 has 36k/48k (75% health), while both packs have charge pairs.
        let missing_designed = build_battery_telemetry(&RawBatterySnapshot {
            system_power: Some(RawSystemPowerStatus {
                ac_line_status: 0,
                battery_flag: 1,
                battery_life_percent: 255,
                battery_life_time_secs: u32::MAX,
            }),
            devices: vec![
                RawBatteryDeviceSample {
                    capabilities: SYSTEM_BATTERY,
                    designed_capacity: u32::MAX,
                    full_charged_capacity: 20_000,
                    cycle_count: 50,
                    power_state: DISCHARGING,
                    current_capacity: 10_000,
                    voltage_mv: 11_400,
                    rate_mw: -4_000,
                    estimated_time_secs: None,
                },
                RawBatteryDeviceSample {
                    capabilities: SYSTEM_BATTERY,
                    designed_capacity: 48_000,
                    full_charged_capacity: 36_000,
                    cycle_count: 90,
                    power_state: DISCHARGING,
                    current_capacity: 27_000,
                    voltage_mv: 11_600,
                    rate_mw: -6_000,
                    estimated_time_secs: None,
                },
            ],
            device_interfaces_found: 2,
            ioctl_error: None,
        });
        assert_eq!(missing_designed.health_percent, Some(75));
        assert_eq!(missing_designed.wear_percent, Some(25));
        assert_eq!(missing_designed.charge_percent, Some(66));
        assert_eq!(missing_designed.designed_capacity_mwh, None);
        assert_eq!(missing_designed.full_charged_capacity_mwh, Some(56_000));
        assert_eq!(missing_designed.current_capacity_mwh, Some(37_000));
    }

    #[test]
    fn multi_battery_disjoint_unknown_capacities_never_cross_pair_packs() {
        let result = build_battery_telemetry(&RawBatterySnapshot {
            system_power: Some(RawSystemPowerStatus {
                ac_line_status: 0,
                battery_flag: 1,
                battery_life_percent: 255,
                battery_life_time_secs: u32::MAX,
            }),
            devices: vec![
                RawBatteryDeviceSample {
                    capabilities: SYSTEM_BATTERY,
                    designed_capacity: 24_000,
                    full_charged_capacity: u32::MAX,
                    cycle_count: 10,
                    power_state: DISCHARGING,
                    current_capacity: 10_000,
                    voltage_mv: 11_400,
                    rate_mw: -4_000,
                    estimated_time_secs: None,
                },
                RawBatteryDeviceSample {
                    capabilities: SYSTEM_BATTERY,
                    designed_capacity: u32::MAX,
                    full_charged_capacity: 40_000,
                    cycle_count: 20,
                    power_state: DISCHARGING,
                    current_capacity: u32::MAX,
                    voltage_mv: 11_600,
                    rate_mw: -6_000,
                    estimated_time_secs: None,
                },
            ],
            device_interfaces_found: 2,
            ioctl_error: None,
        });

        assert_eq!(result.charge_percent, None);
        assert_eq!(result.health_percent, None);
        assert_eq!(result.wear_percent, None);
        assert_eq!(result.designed_capacity_mwh, None);
        assert_eq!(result.full_charged_capacity_mwh, None);
        assert_eq!(result.current_capacity_mwh, None);
    }

    #[test]
    fn multi_battery_unknown_rate_on_one_pack_skips_mismatched_runtime_fallback() {
        let result = build_battery_telemetry(&RawBatterySnapshot {
            system_power: Some(RawSystemPowerStatus {
                ac_line_status: 0,
                battery_flag: 1,
                battery_life_percent: 67,
                battery_life_time_secs: u32::MAX,
            }),
            devices: vec![
                RawBatteryDeviceSample {
                    capabilities: SYSTEM_BATTERY,
                    designed_capacity: 24_000,
                    full_charged_capacity: 20_000,
                    cycle_count: 80,
                    power_state: DISCHARGING,
                    current_capacity: 10_000,
                    voltage_mv: 11_400,
                    rate_mw: i32::MIN,
                    estimated_time_secs: None,
                },
                RawBatteryDeviceSample {
                    capabilities: SYSTEM_BATTERY,
                    designed_capacity: 48_000,
                    full_charged_capacity: 40_000,
                    cycle_count: 150,
                    power_state: DISCHARGING,
                    current_capacity: 30_000,
                    voltage_mv: 11_600,
                    rate_mw: -6_000,
                    estimated_time_secs: None,
                },
            ],
            device_interfaces_found: 2,
            ioctl_error: None,
        });

        assert_eq!(result.power_mw, None);
        assert_eq!(result.estimated_runtime_seconds, None);
    }

    #[test]
    fn multi_battery_partial_unknown_rate_with_idle_pack_reports_none_not_zero_watts() {
        let result = build_battery_telemetry(&RawBatterySnapshot {
            system_power: Some(RawSystemPowerStatus {
                ac_line_status: 0,
                battery_flag: 1,
                battery_life_percent: 50,
                battery_life_time_secs: u32::MAX,
            }),
            devices: vec![
                RawBatteryDeviceSample {
                    capabilities: SYSTEM_BATTERY,
                    designed_capacity: 24_000,
                    full_charged_capacity: 20_000,
                    cycle_count: 80,
                    power_state: DISCHARGING,
                    current_capacity: 10_000,
                    voltage_mv: 11_400,
                    rate_mw: i32::MIN,
                    estimated_time_secs: None,
                },
                RawBatteryDeviceSample {
                    capabilities: SYSTEM_BATTERY,
                    designed_capacity: 24_000,
                    full_charged_capacity: 20_000,
                    cycle_count: 80,
                    power_state: 0,
                    current_capacity: 10_000,
                    voltage_mv: 11_600,
                    rate_mw: 0,
                    estimated_time_secs: None,
                },
            ],
            device_interfaces_found: 2,
            ioctl_error: None,
        });

        assert_eq!(result.power_mw, None);
        assert_eq!(result.estimated_runtime_seconds, None);
    }

    #[test]
    fn multi_battery_parallel_discharge_prefers_sps_or_computed_runtime_over_summing_packs() {
        let parallel_devices = vec![
            RawBatteryDeviceSample {
                capabilities: SYSTEM_BATTERY,
                designed_capacity: 20_000,
                full_charged_capacity: 20_000,
                cycle_count: 20,
                power_state: DISCHARGING,
                current_capacity: 10_000,
                voltage_mv: 11_400,
                rate_mw: -5_000,
                estimated_time_secs: Some(7_200),
            },
            RawBatteryDeviceSample {
                capabilities: SYSTEM_BATTERY,
                designed_capacity: 20_000,
                full_charged_capacity: 20_000,
                cycle_count: 30,
                power_state: DISCHARGING,
                current_capacity: 10_000,
                voltage_mv: 11_400,
                rate_mw: -5_000,
                estimated_time_secs: Some(7_200),
            },
        ];

        // With Windows aggregate SPS runtime: must report 7_200s, never 14_400s.
        let with_sps = build_battery_telemetry(&RawBatterySnapshot {
            system_power: Some(RawSystemPowerStatus {
                ac_line_status: 0,
                battery_flag: 1,
                battery_life_percent: 50,
                battery_life_time_secs: 7_200,
            }),
            devices: parallel_devices.clone(),
            device_interfaces_found: 2,
            ioctl_error: None,
        });
        assert_eq!(with_sps.estimated_runtime_seconds, Some(7_200));

        // Without Windows aggregate SPS runtime: must compute sum_current * 3600 / |sum_rate| = 7_200s.
        let without_sps = build_battery_telemetry(&RawBatterySnapshot {
            system_power: Some(RawSystemPowerStatus {
                ac_line_status: 0,
                battery_flag: 1,
                battery_life_percent: 50,
                battery_life_time_secs: u32::MAX,
            }),
            devices: parallel_devices,
            device_interfaces_found: 2,
            ioctl_error: None,
        });
        assert_eq!(without_sps.estimated_runtime_seconds, Some(7_200));
    }

    #[test]
    fn ioctl_failure_with_system_power_status_falls_back_to_degraded() {
        let raw = RawBatterySnapshot {
            system_power: Some(RawSystemPowerStatus {
                ac_line_status: 0,
                battery_flag: 1,
                battery_life_percent: 64,
                battery_life_time_secs: 7_200,
            }),
            devices: Vec::new(),
            device_interfaces_found: 1,
            ioctl_error: Some("Access denied".to_string()),
        };

        let result = build_battery_telemetry(&raw);
        assert_eq!(result.availability, BatteryAvailability::Degraded);
        assert_eq!(result.power_source, PowerSource::Battery);
        assert_eq!(result.charge_state, BatteryChargeState::Discharging);
        assert_eq!(result.charge_percent, Some(64));
        assert_eq!(result.estimated_runtime_seconds, Some(7_200));
        let reason = result.degraded_reason.as_deref().unwrap_or("");
        assert!(!reason.is_empty());
        assert!(!reason.contains("IOCTL"));
    }

    #[test]
    fn sleep_lock_resolution_covers_full_truth_table() {
        // Keep Awake off + OS clear -> all Clear
        let clear = resolve_sleep_lock_status(
            Ok(RawExecutionState {
                system_required: false,
                display_required: false,
                away_mode_required: false,
            }),
            &keep_awake_off(),
        );
        assert!(clear.available);
        assert_eq!(clear.system_lock, SleepLockState::Clear);
        assert_eq!(clear.display_lock, SleepLockState::Clear);
        assert!(!clear.away_mode_external);
        assert!(!clear.has_external_lock);

        // Keep Awake off + OS system required -> ExternalActive
        let ext_sys = resolve_sleep_lock_status(
            Ok(RawExecutionState {
                system_required: true,
                display_required: false,
                away_mode_required: false,
            }),
            &keep_awake_off(),
        );
        assert_eq!(ext_sys.system_lock, SleepLockState::ExternalActive);
        assert_eq!(ext_sys.display_lock, SleepLockState::Clear);
        assert!(ext_sys.has_external_lock);

        // Keep Awake system-only + OS system & display -> system masked, display external
        let hybrid = resolve_sleep_lock_status(
            Ok(RawExecutionState {
                system_required: true,
                display_required: true,
                away_mode_required: false,
            }),
            &keep_awake_active(false),
        );
        assert_eq!(hybrid.system_lock, SleepLockState::MaskedByCaliber);
        assert_eq!(hybrid.display_lock, SleepLockState::ExternalActive);
        assert!(hybrid.has_external_lock);

        // Keep Awake system+display + OS system & display -> both masked, no external lock
        let masked = resolve_sleep_lock_status(
            Ok(RawExecutionState {
                system_required: true,
                display_required: true,
                away_mode_required: false,
            }),
            &keep_awake_active(true),
        );
        assert_eq!(masked.system_lock, SleepLockState::MaskedByCaliber);
        assert_eq!(masked.display_lock, SleepLockState::MaskedByCaliber);
        assert!(!masked.away_mode_external);
        assert!(!masked.has_external_lock);

        // Keep Awake system+display + OS away mode -> away_mode_external triggers has_external_lock
        let away = resolve_sleep_lock_status(
            Ok(RawExecutionState {
                system_required: true,
                display_required: true,
                away_mode_required: true,
            }),
            &keep_awake_active(true),
        );
        assert!(away.away_mode_external);
        assert!(away.has_external_lock);

        // OS error -> unavailable
        let unavail = resolve_sleep_lock_status(Err("failed"), &keep_awake_off());
        assert!(!unavail.available);
        assert!(!unavail.has_external_lock);
        assert!(unavail.unavailable_reason.is_some());
    }

    fn device_strategy() -> impl Strategy<Value = RawBatteryDeviceSample> {
        (
            any::<bool>(),
            prop_oneof![Just(0u32), Just(u32::MAX), 1u32..200_000],
            prop_oneof![Just(0u32), Just(u32::MAX), 1u32..200_000],
            prop_oneof![Just(0u32), 1u32..5_000],
            0u32..16,
            prop_oneof![Just(0u32), Just(u32::MAX), 1u32..200_000],
            prop_oneof![Just(0u32), Just(u32::MAX), 3_000u32..25_000],
            prop_oneof![Just(i32::MIN), -150_000i32..150_000],
            prop::option::of(prop_oneof![Just(0u32), Just(u32::MAX), 1u32..100_000]),
        )
            .prop_map(
                |(
                    relative,
                    designed,
                    full,
                    cycles,
                    power_state,
                    current,
                    voltage,
                    rate,
                    est_time,
                )| {
                    RawBatteryDeviceSample {
                        capabilities: if relative {
                            SYSTEM_BATTERY | CAPACITY_RELATIVE
                        } else {
                            SYSTEM_BATTERY
                        },
                        designed_capacity: designed,
                        full_charged_capacity: full,
                        cycle_count: cycles,
                        power_state,
                        current_capacity: current,
                        voltage_mv: voltage,
                        rate_mw: rate,
                        estimated_time_secs: est_time,
                    }
                },
            )
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            cases: 256,
            ..ProptestConfig::default()
        })]

        #[test]
        fn prop_battery_percentages_always_bounded_and_relative_never_leaks_watts(
            devices in prop::collection::vec(device_strategy(), 0..=4),
            ac_line in prop_oneof![Just(0u8), Just(1u8), Just(255u8)],
            battery_flag in prop_oneof![Just(0u8), Just(1u8), Just(8u8), Just(128u8), Just(255u8)],
            life_pct in prop_oneof![0u8..=100, Just(255u8)],
        ) {
            let raw = RawBatterySnapshot {
                system_power: Some(RawSystemPowerStatus {
                    ac_line_status: ac_line,
                    battery_flag,
                    battery_life_percent: life_pct,
                    battery_life_time_secs: u32::MAX,
                }),
                device_interfaces_found: u8::try_from(devices.len()).unwrap_or(u8::MAX),
                devices,
                ioctl_error: None,
            };

            let result = build_battery_telemetry(&raw);

            if let Some(pct) = result.charge_percent {
                prop_assert!(pct <= 100);
            }
            if let Some(health) = result.health_percent {
                prop_assert!(health <= 100);
                prop_assert_eq!(result.wear_percent, Some(100 - health));
            } else {
                prop_assert_eq!(result.wear_percent, None);
            }
            if let Some(cycles) = result.cycle_count {
                prop_assert!(cycles > 0);
            }
            if result.capacity_relative {
                prop_assert_eq!(result.power_mw, None);
                prop_assert_eq!(result.designed_capacity_mwh, None);
                prop_assert_eq!(result.full_charged_capacity_mwh, None);
                prop_assert_eq!(result.current_capacity_mwh, None);
            }
            if raw.devices.iter().any(|d| d.rate_mw == BATTERY_UNKNOWN_RATE) {
                prop_assert_eq!(result.power_mw, None);
            }
            let has_paired_health = raw.devices.iter().any(|d| {
                d.designed_capacity != BATTERY_UNKNOWN_CAPACITY
                    && d.designed_capacity > 0
                    && d.full_charged_capacity != BATTERY_UNKNOWN_CAPACITY
                    && d.full_charged_capacity > 0
            });
            if !has_paired_health {
                prop_assert_eq!(result.health_percent, None);
                prop_assert_eq!(result.wear_percent, None);
            }
            if let (Some(full), Some(designed)) =
                (result.full_charged_capacity_mwh, result.designed_capacity_mwh)
            {
                prop_assert_eq!(
                    result.health_percent,
                    rounded_percent(u64::from(full), u64::from(designed))
                );
            }
            if !raw.devices.is_empty() {
                let has_paired_charge = raw.devices.iter().any(|d| {
                    d.current_capacity != BATTERY_UNKNOWN_CAPACITY
                        && d.full_charged_capacity != BATTERY_UNKNOWN_CAPACITY
                        && d.full_charged_capacity > 0
                });
                if !has_paired_charge {
                    prop_assert_eq!(result.charge_percent, sps_charge_percent(raw.system_power));
                }
            }
            if result.charge_state != BatteryChargeState::Discharging
                && result.charge_state != BatteryChargeState::Critical
            {
                prop_assert_eq!(result.estimated_runtime_seconds, None);
            }
        }
    }
}
