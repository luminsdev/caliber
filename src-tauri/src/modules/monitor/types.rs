use serde::{Deserialize, Serialize};
use specta::Type;

use crate::core::config::MonitorConfig;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type, Default)]
#[serde(rename_all = "snake_case")]
pub enum TemperatureSource {
    #[default]
    None,
    Hwinfo,
    AcpiThermalZone,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CpuTelemetry {
    pub name: String,
    pub usage_percent: f32,
    pub frequency_mhz: u32,
    pub physical_cores: u32,
    pub logical_cores: u32,
    pub per_core_usage: Vec<f32>,
    pub temperature_c: Option<f32>,
    pub temperature_source: TemperatureSource,
    pub core_temperatures_c: Vec<f32>,
    pub power_watts: Option<f32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CommitMemoryTelemetry {
    pub used_bytes: f64,
    pub limit_bytes: f64,
    pub peak_bytes: f64,
    pub system_cache_bytes: f64,
    pub usage_percent: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct RamTelemetry {
    pub total_bytes: f64,
    pub used_bytes: f64,
    pub available_bytes: f64,
    pub usage_percent: f32,
    pub commit: Option<CommitMemoryTelemetry>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum GpuSource {
    Nvml,
    HwinfoOnly,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct GpuTelemetry {
    pub name: String,
    pub source: GpuSource,
    /// Windows powered the GPU down: its load is zero and its sensors are not read, because a
    /// reading would wake it.
    pub asleep: bool,
    pub usage_percent: Option<f32>,
    pub memory_total_bytes: Option<f64>,
    pub memory_used_bytes: Option<f64>,
    pub temperature_c: Option<f32>,
    pub hotspot_temperature_c: Option<f32>,
    pub fan_speed_percent: Option<f32>,
    pub power_watts: Option<f32>,
    pub core_clock_mhz: Option<u32>,
    pub memory_clock_mhz: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SystemHardwareInfo {
    pub cpu_name: String,
    pub cpu_cores: u32,
    pub cpu_threads: u32,
    pub ram_total_bytes: f64,
    pub gpu_name: Option<String>,
    pub gpu_vram_total_bytes: Option<f64>,
    pub os_name: String,
    pub os_version: String,
    pub hostname: String,
    pub uptime_seconds: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type, Default)]
#[serde(rename_all = "snake_case")]
pub enum SensorProviderKind {
    #[default]
    None,
    Hwinfo,
    AcpiThermalZone,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type, Default)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum SensorStatus {
    #[default]
    Disabled,
    Running {
        provider: SensorProviderKind,
        detail: String,
    },
    Degraded {
        reason: String,
    },
    Error {
        message: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type, Default)]
#[serde(rename_all = "snake_case")]
pub enum FpsProviderKind {
    #[default]
    None,
    Rtss,
    Presentmon,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type, Default)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum FpsState {
    #[default]
    Disabled,
    WaitingForGame,
    Running,
    IdlePaused {
        #[serde(rename = "idleSeconds")]
        idle_seconds: u32,
    },
    Unavailable {
        reason: String,
    },
    PermissionRequired {
        reason: String,
    },
    Error {
        message: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct FpsSample {
    pub process_name: String,
    pub process_id: u32,
    pub fps: f32,
    pub frame_time_ms: f32,
    pub fps_1_percent_low: Option<f32>,
    pub fps_01_percent_low: Option<f32>,
    pub timestamp_ms: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct FpsSnapshot {
    pub enabled: bool,
    pub status: FpsState,
    pub provider: FpsProviderKind,
    pub presentmon_available: bool,
    pub sample: Option<FpsSample>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type, Default)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum PrometheusStatus {
    #[default]
    Disabled,
    Listening {
        url: String,
        port: u16,
    },
    Error {
        message: String,
        port: u16,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct MonitorTelemetryTick {
    pub cpu: CpuTelemetry,
    pub ram: RamTelemetry,
    pub gpu: Option<GpuTelemetry>,
    pub sensor_status: SensorStatus,
    pub uptime_seconds: f64,
    pub timestamp_ms: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TelemetryHistoryPoint {
    pub timestamp_ms: f64,
    pub cpu_usage_percent: f32,
    pub cpu_temperature_c: Option<f32>,
    pub cpu_power_watts: Option<f32>,
    pub ram_usage_percent: f32,
    pub ram_used_bytes: f64,
    pub commit_usage_percent: Option<f32>,
    pub gpu_usage_percent: Option<f32>,
    pub gpu_temperature_c: Option<f32>,
    pub gpu_vram_used_bytes: Option<f64>,
    pub fps: Option<f32>,
    pub frame_time_ms: Option<f32>,
    pub fps_1_percent_low: Option<f32>,
}

impl TelemetryHistoryPoint {
    pub fn from_tick_and_fps(tick: &MonitorTelemetryTick, fps: Option<&FpsSnapshot>) -> Self {
        let active_fps = fps
            .filter(|snap| snap.enabled && matches!(snap.status, FpsState::Running))
            .and_then(|snap| snap.sample.as_ref());

        Self {
            timestamp_ms: tick.timestamp_ms,
            cpu_usage_percent: tick.cpu.usage_percent,
            cpu_temperature_c: tick.cpu.temperature_c,
            cpu_power_watts: tick.cpu.power_watts,
            ram_usage_percent: tick.ram.usage_percent,
            ram_used_bytes: tick.ram.used_bytes,
            commit_usage_percent: tick
                .ram
                .commit
                .as_ref()
                .map(|c| c.usage_percent)
                .filter(|v| v.is_finite()),
            gpu_usage_percent: tick.gpu.as_ref().and_then(|g| g.usage_percent),
            gpu_temperature_c: tick.gpu.as_ref().and_then(|g| g.temperature_c),
            gpu_vram_used_bytes: tick.gpu.as_ref().and_then(|g| g.memory_used_bytes),
            fps: active_fps.map(|s| s.fps).filter(|v| v.is_finite()),
            frame_time_ms: active_fps
                .map(|s| s.frame_time_ms)
                .filter(|v| v.is_finite()),
            fps_1_percent_low: active_fps
                .and_then(|s| s.fps_1_percent_low)
                .filter(|v| v.is_finite()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct MonitorSnapshot {
    pub tick: MonitorTelemetryTick,
    pub history: Vec<TelemetryHistoryPoint>,
    pub system_info: SystemHardwareInfo,
    pub fps: FpsSnapshot,
    pub prometheus: PrometheusStatus,
    pub config: MonitorConfig,
    pub incidents: Vec<FlightIncident>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum FlightIncidentKind {
    CommitPressure,
    CpuSpike,
    ThermalThrottle,
    FpsCollapse,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum FlightIncidentSeverity {
    Warning,
    Critical,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct FlightIncidentMetrics {
    pub cpu_usage_percent: f32,
    pub cpu_temperature_c: Option<f32>,
    pub ram_usage_percent: f32,
    pub ram_used_bytes: f64,
    pub commit_usage_percent: Option<f32>,
    pub commit_used_bytes: Option<f64>,
    pub commit_limit_bytes: Option<f64>,
    pub gpu_usage_percent: Option<f32>,
    pub gpu_temperature_c: Option<f32>,
    pub fps: Option<f32>,
    pub fps_1_percent_low: Option<f32>,
    pub frame_time_ms: Option<f32>,
    pub fps_process_name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct FlightIncident {
    pub id: u32,
    pub kind: FlightIncidentKind,
    pub severity: FlightIncidentSeverity,
    pub timestamp_ms: f64,
    pub title: String,
    pub summary: String,
    pub trigger_value_label: String,
    pub metrics: FlightIncidentMetrics,
    pub top_cpu: Vec<TopConsumerEntry>,
    pub top_memory: Vec<TopConsumerEntry>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum IncidentExportFormat {
    Markdown,
    Json,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TopConsumerEntry {
    pub pid: u32,
    pub name: String,
    pub process_count: u32,
    pub cpu_usage_percent: f32,
    pub memory_bytes: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct MonitorTopConsumers {
    pub cpu_ready: bool,
    pub top_cpu: Vec<TopConsumerEntry>,
    pub top_memory: Vec<TopConsumerEntry>,
    pub captured_at_ms: f64,
}

#[cfg(test)]
mod tests {
    use std::fs;

    use serde_json::json;
    use specta_typescript::Typescript;
    use tauri_specta::Builder;
    use tempfile::TempDir;

    use super::*;
    use crate::core::config::MonitorConfig;

    #[test]
    fn monitor_ipc_types_round_trip_serde_json() {
        let snapshot = MonitorSnapshot {
            tick: MonitorTelemetryTick {
                cpu: CpuTelemetry {
                    name: "AMD Ryzen 9 7950X".to_string(),
                    usage_percent: 24.5,
                    frequency_mhz: 4850,
                    physical_cores: 16,
                    logical_cores: 32,
                    per_core_usage: vec![12.5, 36.5],
                    temperature_c: Some(61.2),
                    temperature_source: TemperatureSource::Hwinfo,
                    core_temperatures_c: vec![59.0, 62.0],
                    power_watts: Some(48.3),
                },
                ram: RamTelemetry {
                    total_bytes: 34_359_738_368.0,
                    used_bytes: 15_032_385_536.0,
                    available_bytes: 19_327_352_832.0,
                    usage_percent: 43.75,
                    commit: Some(CommitMemoryTelemetry {
                        used_bytes: 21_474_836_480.0,
                        limit_bytes: 42_949_672_960.0,
                        peak_bytes: 25_769_803_776.0,
                        system_cache_bytes: 4_294_967_296.0,
                        usage_percent: 50.0,
                    }),
                },
                gpu: Some(GpuTelemetry {
                    name: "NVIDIA GeForce RTX 4080".to_string(),
                    source: GpuSource::Nvml,
                    asleep: false,
                    usage_percent: Some(32.0),
                    memory_total_bytes: Some(17_179_869_184.0),
                    memory_used_bytes: Some(4_294_967_296.0),
                    temperature_c: Some(54.0),
                    hotspot_temperature_c: Some(65.5),
                    fan_speed_percent: Some(40.0),
                    power_watts: Some(115.5),
                    core_clock_mhz: Some(2505),
                    memory_clock_mhz: Some(11200),
                }),
                sensor_status: SensorStatus::Running {
                    provider: SensorProviderKind::Hwinfo,
                    detail: "Connected to HWiNFO64 shared memory".to_string(),
                },
                uptime_seconds: 12_345.0,
                timestamp_ms: 1_765_267_477_000.0,
            },
            system_info: SystemHardwareInfo {
                cpu_name: "AMD Ryzen 9 7950X".to_string(),
                cpu_cores: 16,
                cpu_threads: 32,
                ram_total_bytes: 34_359_738_368.0,
                gpu_name: Some("NVIDIA GeForce RTX 4080".to_string()),
                gpu_vram_total_bytes: Some(17_179_869_184.0),
                os_name: "Windows".to_string(),
                os_version: "11".to_string(),
                hostname: "WORKSTATION".to_string(),
                uptime_seconds: 12_345.0,
            },
            history: vec![TelemetryHistoryPoint {
                timestamp_ms: 1_765_267_477_000.0,
                cpu_usage_percent: 24.5,
                cpu_temperature_c: Some(61.2),
                cpu_power_watts: Some(48.3),
                ram_usage_percent: 43.75,
                ram_used_bytes: 15_032_385_536.0,
                commit_usage_percent: Some(50.0),
                gpu_usage_percent: Some(32.0),
                gpu_temperature_c: Some(54.0),
                gpu_vram_used_bytes: Some(4_294_967_296.0),
                fps: Some(118.4),
                frame_time_ms: Some(8.45),
                fps_1_percent_low: Some(94.2),
            }],
            fps: FpsSnapshot {
                enabled: true,
                status: FpsState::IdlePaused { idle_seconds: 120 },
                provider: FpsProviderKind::Presentmon,
                presentmon_available: true,
                sample: Some(FpsSample {
                    process_name: "cyberpunk2077.exe".to_string(),
                    process_id: 4242,
                    fps: 118.4,
                    frame_time_ms: 8.45,
                    fps_1_percent_low: Some(94.2),
                    fps_01_percent_low: Some(81.0),
                    timestamp_ms: 1_765_267_477_000.0,
                }),
            },
            prometheus: PrometheusStatus::Listening {
                url: "http://127.0.0.1:9464/metrics".to_string(),
                port: 9464,
            },
            config: MonitorConfig::default(),
            incidents: vec![FlightIncident {
                id: 1,
                kind: FlightIncidentKind::CommitPressure,
                severity: FlightIncidentSeverity::Critical,
                timestamp_ms: 1_765_267_477_000.0,
                title: "Committed memory saturated".to_string(),
                summary: "Committed memory reached 96% (41.2 GB / 42.9 GB) while physical RAM was at 44%.".to_string(),
                trigger_value_label: "Commit 96%".to_string(),
                metrics: FlightIncidentMetrics {
                    cpu_usage_percent: 24.5,
                    cpu_temperature_c: Some(61.2),
                    ram_usage_percent: 43.75,
                    ram_used_bytes: 15_032_385_536.0,
                    commit_usage_percent: Some(96.0),
                    commit_used_bytes: Some(41_231_686_041.0),
                    commit_limit_bytes: Some(42_949_672_960.0),
                    gpu_usage_percent: Some(32.0),
                    gpu_temperature_c: Some(54.0),
                    fps: Some(118.4),
                    fps_1_percent_low: Some(94.2),
                    frame_time_ms: Some(8.45),
                    fps_process_name: Some("cyberpunk2077.exe".to_string()),
                },
                top_cpu: vec![TopConsumerEntry {
                    pid: 8820,
                    name: "rustc.exe".to_string(),
                    process_count: 2,
                    cpu_usage_percent: 41.2,
                    memory_bytes: 1_073_741_824.0,
                }],
                top_memory: vec![TopConsumerEntry {
                    pid: 4100,
                    name: "Code.exe".to_string(),
                    process_count: 14,
                    cpu_usage_percent: 4.5,
                    memory_bytes: 4_294_967_296.0,
                }],
            }],
        };

        let value = serde_json::to_value(&snapshot).unwrap();

        assert_eq!(value["tick"]["cpu"]["usagePercent"], json!(24.5));
        assert_eq!(value["tick"]["cpu"]["frequencyMhz"], json!(4850));
        assert_eq!(value["tick"]["cpu"]["physicalCores"], json!(16));
        assert_eq!(value["tick"]["cpu"]["logicalCores"], json!(32));
        assert_eq!(value["tick"]["cpu"]["temperatureSource"], json!("hwinfo"));
        assert_eq!(value["tick"]["ram"]["totalBytes"], json!(34_359_738_368.0));
        assert_eq!(
            value["tick"]["ram"]["commit"]["usedBytes"],
            json!(21_474_836_480.0)
        );
        assert_eq!(
            value["tick"]["ram"]["commit"]["limitBytes"],
            json!(42_949_672_960.0)
        );
        assert_eq!(
            value["tick"]["ram"]["commit"]["peakBytes"],
            json!(25_769_803_776.0)
        );
        assert_eq!(
            value["tick"]["ram"]["commit"]["systemCacheBytes"],
            json!(4_294_967_296.0)
        );
        assert_eq!(value["tick"]["ram"]["commit"]["usagePercent"], json!(50.0));
        assert_eq!(value["tick"]["gpu"]["source"], json!("nvml"));
        assert_eq!(value["tick"]["gpu"]["hotspotTemperatureC"], json!(65.5));
        assert_eq!(
            value["tick"]["sensorStatus"],
            json!({
                "state": "running",
                "provider": "hwinfo",
                "detail": "Connected to HWiNFO64 shared memory"
            })
        );
        assert_eq!(value["tick"]["uptimeSeconds"], json!(12_345.0));
        assert_eq!(value["tick"]["timestampMs"], json!(1_765_267_477_000.0));
        assert_eq!(value["history"][0]["cpuUsagePercent"], json!(24.5));
        assert_eq!(value["history"][0]["ramUsedBytes"], json!(15_032_385_536.0));
        assert_eq!(value["history"][0]["commitUsagePercent"], json!(50.0));
        assert_eq!(value["history"][0]["fps1PercentLow"], json!(94.2_f32));

        assert_eq!(
            value["fps"]["status"],
            json!({ "state": "idle_paused", "idleSeconds": 120 })
        );
        assert_eq!(value["fps"]["provider"], json!("presentmon"));
        assert_eq!(value["fps"]["presentmonAvailable"], json!(true));
        assert_eq!(
            value["fps"]["sample"]["processName"],
            json!("cyberpunk2077.exe")
        );
        assert_eq!(value["fps"]["sample"]["processId"], json!(4242));
        assert_eq!(value["fps"]["sample"]["fps1PercentLow"], json!(94.2_f32));
        assert_eq!(value["fps"]["sample"]["fps01PercentLow"], json!(81.0_f32));

        assert_eq!(
            value["prometheus"],
            json!({
                "state": "listening",
                "url": "http://127.0.0.1:9464/metrics",
                "port": 9464
            })
        );
        assert_eq!(value["incidents"][0]["id"], json!(1));
        assert_eq!(value["incidents"][0]["kind"], json!("commit_pressure"));
        assert_eq!(value["incidents"][0]["severity"], json!("critical"));
        assert_eq!(
            value["incidents"][0]["triggerValueLabel"],
            json!("Commit 96%")
        );
        assert_eq!(
            value["incidents"][0]["metrics"]["commitUsagePercent"],
            json!(96.0)
        );
        assert_eq!(
            value["incidents"][0]["metrics"]["fps1PercentLow"],
            json!(94.2_f32)
        );
        assert_eq!(
            serde_json::to_value(IncidentExportFormat::Markdown).unwrap(),
            json!("markdown")
        );
        assert_eq!(
            serde_json::to_value(IncidentExportFormat::Json).unwrap(),
            json!("json")
        );

        let round_tripped: MonitorSnapshot = serde_json::from_value(value).unwrap();
        assert_eq!(round_tripped, snapshot);

        // Verify all additional enum variants serialize to exact snake_case tags.
        assert_eq!(
            serde_json::to_value(TemperatureSource::AcpiThermalZone).unwrap(),
            json!("acpi_thermal_zone")
        );
        assert_eq!(
            serde_json::to_value(GpuSource::HwinfoOnly).unwrap(),
            json!("hwinfo_only")
        );
        assert_eq!(
            serde_json::to_value(SensorStatus::Degraded {
                reason: "offline".to_string()
            })
            .unwrap(),
            json!({ "state": "degraded", "reason": "offline" })
        );
        assert_eq!(
            serde_json::to_value(FpsState::WaitingForGame).unwrap(),
            json!({ "state": "waiting_for_game" })
        );
        assert_eq!(
            serde_json::to_value(FpsState::PermissionRequired {
                reason: "access denied".to_string()
            })
            .unwrap(),
            json!({ "state": "permission_required", "reason": "access denied" })
        );
        assert_eq!(
            serde_json::to_value(PrometheusStatus::Error {
                message: "port in use".to_string(),
                port: 9464
            })
            .unwrap(),
            json!({ "state": "error", "message": "port in use", "port": 9464 })
        );

        let top_consumers = MonitorTopConsumers {
            cpu_ready: true,
            top_cpu: vec![TopConsumerEntry {
                pid: 8820,
                name: "cargo.exe".to_string(),
                process_count: 3,
                cpu_usage_percent: 41.2,
                memory_bytes: 512_000_000.0,
            }],
            top_memory: vec![TopConsumerEntry {
                pid: 4100,
                name: "Code.exe".to_string(),
                process_count: 14,
                cpu_usage_percent: 4.5,
                memory_bytes: 2_147_483_648.0,
            }],
            captured_at_ms: 1_765_267_477_000.0,
        };
        let top_value = serde_json::to_value(&top_consumers).unwrap();
        assert_eq!(top_value["cpuReady"], json!(true));
        assert_eq!(top_value["capturedAtMs"], json!(1_765_267_477_000.0));
        assert_eq!(top_value["topCpu"][0]["pid"], json!(8820));
        assert_eq!(top_value["topCpu"][0]["processCount"], json!(3));
        assert_eq!(top_value["topCpu"][0]["cpuUsagePercent"], json!(41.2_f32));
        assert_eq!(
            top_value["topMemory"][0]["memoryBytes"],
            json!(2_147_483_648.0)
        );
        let top_round_tripped: MonitorTopConsumers = serde_json::from_value(top_value).unwrap();
        assert_eq!(top_round_tripped, top_consumers);
    }

    #[test]
    fn monitor_ipc_types_export_clean_specta_typescript() {
        let dir = TempDir::new().unwrap();
        let output_path = dir.path().join("monitor-types.ts");

        Builder::<tauri::Wry>::new()
            .disable_serde_phases()
            .typ::<MonitorSnapshot>()
            .typ::<MonitorTopConsumers>()
            .typ::<IncidentExportFormat>()
            .export(Typescript::default(), &output_path)
            .expect("all monitor types must export cleanly without BigInt errors");

        let exported = fs::read_to_string(&output_path).unwrap();
        assert!(
            !exported.contains("_Serialize") && !exported.contains("_Deserialize"),
            "Monitor types must remain serde-symmetric without phase suffixes:\n{exported}"
        );
        assert!(exported.contains("export type MonitorSnapshot ="));
        assert!(exported.contains("export type MonitorTelemetryTick ="));
        assert!(exported.contains("export type CommitMemoryTelemetry ="));
        assert!(exported.contains("commitUsagePercent: number | null"));
        assert!(exported.contains("export type TelemetryHistoryPoint ="));
        assert!(exported.contains("export type TopConsumerEntry ="));
        assert!(exported.contains("export type MonitorTopConsumers ="));
        assert!(exported.contains("export type FlightIncident ="));
        assert!(exported.contains("export type FlightIncidentKind ="));
        assert!(exported.contains("export type FlightIncidentSeverity ="));
        assert!(exported.contains("export type FlightIncidentMetrics ="));
        assert!(exported.contains("export type IncidentExportFormat ="));
        assert!(exported.contains("idleSeconds: number"));
        assert!(exported.contains("cpuReady: boolean"));
        assert!(exported.contains("processCount: number"));
        assert!(exported.contains("memoryBytes: number"));
    }
}
