use std::cell::OnceCell;
use std::time::{Duration, Instant};

use nvml_wrapper::Nvml;
use nvml_wrapper::enum_wrappers::device::{Clock, TemperatureSensor};
use sysinfo::{CpuRefreshKind, MemoryRefreshKind, RefreshKind, System};

use crate::core::platform::monitor::{
    CpuFrequencyReader, CpuPowerReader, DevicePowerReader, DisplayAdapter, MemoryPerformanceReader,
    PdhCpuFrequencyReader, PdhCpuPowerReader, RawSystemMemoryPerformance,
    Win32MemoryPerformanceReader,
};
use crate::modules::monitor::types::{
    CommitMemoryTelemetry, CpuTelemetry, GpuSource, GpuTelemetry, RamTelemetry, SystemHardwareInfo,
    TemperatureSource,
};

/// Computes effective CPU frequency in MHz by scaling `base_mhz` with the Windows
/// `% Processor Performance` counter (which exceeds 100% under turbo boost and drops
/// below 100% during idle downclocking). Falls back to `base_mhz` on missing or invalid
/// performance readings.
pub fn effective_cpu_frequency_mhz(base_mhz: u64, performance_percent: Option<f64>) -> u32 {
    if base_mhz == 0 {
        return 0;
    }

    let base_clamped = u32::try_from(base_mhz).unwrap_or(u32::MAX);
    let Some(percent) = performance_percent.filter(|p| p.is_finite() && *p > 0.0) else {
        return base_clamped;
    };

    let scaled = (base_mhz as f64 * (percent / 100.0)).round();
    if scaled.is_finite() && scaled >= 1.0 {
        scaled.min(f64::from(u32::MAX)) as u32
    } else {
        base_clamped
    }
}

/// Converts NVML power usage in milliwatts to watts, treating missing or zero values as `None`.
pub fn nvml_power_watts(milliwatts: Option<u32>) -> Option<f32> {
    let mw = milliwatts.filter(|&value| value > 0)?;
    let watts = mw as f32 / 1000.0;
    watts.is_finite().then_some(watts)
}

/// Converts processor package power in milliwatts to watts. A running processor never draws
/// zero, so zero means that the meter has no value.
pub fn package_power_watts(milliwatts: Option<f64>) -> Option<f32> {
    let watts = (milliwatts? / 1000.0) as f32;
    (watts.is_finite() && watts > 0.0).then_some(watts)
}

/// Validates an NVML clock frequency in MHz, treating missing or zero values as `None`.
pub fn nvml_clock_mhz(clock: Option<u32>) -> Option<u32> {
    clock.filter(|&mhz| mhz > 0)
}

/// Converts raw page-based Windows performance counters into byte-denominated
/// [`CommitMemoryTelemetry`], using `u128` saturating arithmetic to avoid overflow.
pub fn commit_telemetry_from_raw(raw: RawSystemMemoryPerformance) -> Option<CommitMemoryTelemetry> {
    if raw.page_size_bytes == 0 || raw.commit_limit_pages == 0 {
        return None;
    }

    let page_size = u128::from(raw.page_size_bytes);
    let used_bytes = u128::from(raw.commit_total_pages).saturating_mul(page_size) as f64;
    let limit_bytes = u128::from(raw.commit_limit_pages).saturating_mul(page_size) as f64;
    let peak_bytes = u128::from(raw.commit_peak_pages).saturating_mul(page_size) as f64;
    let system_cache_bytes = u128::from(raw.system_cache_pages).saturating_mul(page_size) as f64;

    if !used_bytes.is_finite()
        || !limit_bytes.is_finite()
        || !peak_bytes.is_finite()
        || !system_cache_bytes.is_finite()
    {
        return None;
    }

    let ratio = raw.commit_total_pages as f64 / raw.commit_limit_pages as f64;
    let usage_percent = if ratio.is_finite() {
        (ratio * 100.0).clamp(0.0, 100.0) as f32
    } else {
        0.0
    };

    Some(CommitMemoryTelemetry {
        used_bytes,
        limit_bytes,
        peak_bytes,
        system_cache_bytes,
        usage_percent,
    })
}

/// Core hardware collector for CPU (`sysinfo` + PDH boost frequency), RAM (`sysinfo` + Commit Charge),
/// optional NVIDIA GPU (`NVML`), and static system identity.
///
/// Strictly avoids scanning OS processes so Monitor's polling footprint stays minimal.
pub struct HardwareCollector {
    system: System,
    freq_reader: Option<Box<dyn CpuFrequencyReader>>,
    power_reader: Option<Box<dyn CpuPowerReader>>,
    memory_perf_reader: Option<Box<dyn MemoryPerformanceReader>>,
    /// Loaded by the first GPU reading, because loading it wakes a sleeping GPU and takes about
    /// 23 MB until the app exits. Holds `None` when there is no NVIDIA driver.
    nvml: OnceCell<Option<Nvml>>,
    gpu_gate: GpuReadGate,
    cached_cpu_name: String,
    cached_physical_cores: u32,
    cached_logical_cores: u32,
    gpu_identity: Option<GpuIdentity>,
}

/// What stays the same for the NVIDIA GPU, read once when Monitor starts.
#[derive(Debug, Clone, PartialEq)]
struct GpuIdentity {
    name: String,
    memory_total_bytes: Option<f64>,
}

/// How long an idle GPU is left alone between two readings, so that Windows can power it down.
const IDLE_GPU_READ_GAP: Duration = Duration::from_secs(2);

/// How long a GPU that slept must be awake before it is read. An app that only looks for GPUs
/// wakes it for a second or two, and a reading would make that longer.
const GPU_WAKE_SETTLE: Duration = Duration::from_secs(3);

#[derive(Debug, Default, Clone, Copy)]
enum GpuRest {
    #[default]
    Awake,
    Asleep,
    /// Seen awake since this time, after it slept.
    Waking(Instant),
}

/// Decides whether the GPU may be read now. Every NVML reading wakes a sleeping GPU and restarts
/// its idle timer, so one reading a second would keep a laptop GPU powered for nothing.
#[derive(Default)]
struct GpuReadGate {
    power: Option<Box<dyn DevicePowerReader>>,
    rest: GpuRest,
    last: Option<(Instant, GpuTelemetry)>,
}

impl GpuReadGate {
    /// Returns `asleep` for a GPU that sleeps or has only just woken, the previous reading while an
    /// idle GPU is left alone, and the result of `read` otherwise.
    fn sample(
        &mut self,
        now: Instant,
        asleep: impl FnOnce() -> GpuTelemetry,
        read: impl FnOnce() -> Option<GpuTelemetry>,
    ) -> Option<GpuTelemetry> {
        if let Some(power) = &self.power {
            let asleep_now = power.is_asleep() == Some(true);
            self.rest = match self.rest {
                _ if asleep_now => GpuRest::Asleep,
                GpuRest::Asleep => GpuRest::Waking(now),
                GpuRest::Waking(since)
                    if now.saturating_duration_since(since) >= GPU_WAKE_SETTLE =>
                {
                    GpuRest::Awake
                }
                rest => rest,
            };
            if !matches!(self.rest, GpuRest::Awake) {
                self.last = None;
                return Some(asleep());
            }
            if let Some((read_at, telemetry)) = &self.last
                && telemetry.usage_percent.is_none_or(|load| load <= 0.0)
                && now.saturating_duration_since(*read_at) < IDLE_GPU_READ_GAP
            {
                return Some(telemetry.clone());
            }
        }
        let telemetry = read()?;
        self.last = Some((now, telemetry.clone()));
        Some(telemetry)
    }
}

impl HardwareCollector {
    /// Creates a live hardware collector, initializing PDH CPU performance scaling and
    /// NVML lazily so a disabled Monitor module holds zero OS or GPU driver handles.
    pub fn new_live() -> Self {
        let freq_reader = PdhCpuFrequencyReader::new()
            .map(|reader| Box::new(reader) as Box<dyn CpuFrequencyReader>);
        let memory_perf_reader: Option<Box<dyn MemoryPerformanceReader>> =
            Some(Box::new(Win32MemoryPerformanceReader));
        Self {
            power_reader: PdhCpuPowerReader::new()
                .map(|reader| Box::new(reader) as Box<dyn CpuPowerReader>),
            ..Self::with_readers_and_memory_perf(freq_reader, memory_perf_reader, true)
        }
    }

    /// Creates a hardware collector with an explicit frequency reader and optional NVML init.
    #[cfg(test)]
    pub fn with_readers(
        freq_reader: Option<Box<dyn CpuFrequencyReader>>,
        enable_nvml: bool,
    ) -> Self {
        Self::with_readers_and_memory_perf(freq_reader, None, enable_nvml)
    }

    /// Creates a hardware collector with explicit frequency and memory performance readers.
    pub fn with_readers_and_memory_perf(
        freq_reader: Option<Box<dyn CpuFrequencyReader>>,
        memory_perf_reader: Option<Box<dyn MemoryPerformanceReader>>,
        enable_nvml: bool,
    ) -> Self {
        let system = System::new_with_specifics(
            RefreshKind::nothing()
                .with_cpu(CpuRefreshKind::everything())
                .with_memory(MemoryRefreshKind::everything()),
        );
        let cpus = system.cpus();
        let cached_cpu_name = cpu_brand_name(cpus);
        let cached_physical_cores =
            u32::try_from(System::physical_core_count().unwrap_or(0)).unwrap_or(u32::MAX);
        let cached_logical_cores = u32::try_from(cpus.len()).unwrap_or(u32::MAX);
        let nvml = if enable_nvml {
            OnceCell::new()
        } else {
            OnceCell::from(None)
        };
        let (gpu_identity, gpu_adapter) = find_nvidia_gpu(&nvml);

        Self {
            system,
            freq_reader,
            power_reader: None,
            memory_perf_reader,
            nvml,
            gpu_gate: GpuReadGate {
                power: gpu_adapter.map(|adapter| Box::new(adapter) as Box<dyn DevicePowerReader>),
                ..GpuReadGate::default()
            },
            cached_cpu_name,
            cached_physical_cores,
            cached_logical_cores,
            gpu_identity,
        }
    }

    /// Refreshes CPU, RAM, optional NVML GPU telemetry, and system uptime (seconds).
    pub fn refresh_tick(&mut self) -> (CpuTelemetry, RamTelemetry, Option<GpuTelemetry>, f64) {
        self.system.refresh_cpu_all();
        self.system.refresh_memory();

        let performance_percent = self
            .freq_reader
            .as_mut()
            .and_then(|reader| reader.refresh_performance_percent());

        let package_milliwatts = self
            .power_reader
            .as_mut()
            .and_then(|reader| reader.read_package_milliwatts());

        let mut cpu = self.collect_cpu(performance_percent);
        cpu.power_watts = package_power_watts(package_milliwatts);
        let ram = self.collect_ram();
        let gpu = self.collect_gpu();
        let uptime_seconds = System::uptime() as f64;

        (cpu, ram, gpu, uptime_seconds)
    }

    /// Returns static system hardware identity combined with current uptime.
    pub fn system_info(&self) -> SystemHardwareInfo {
        let cpu_name = self.cached_cpu_name.clone();
        let cpu_cores = self.cached_physical_cores;
        let cpu_threads = self.cached_logical_cores;
        let ram_total_bytes = self.system.total_memory() as f64;

        let gpu = self.gpu_identity.as_ref();
        let gpu_name = gpu.map(|gpu| gpu.name.clone());
        let gpu_vram_total_bytes = gpu.and_then(|gpu| gpu.memory_total_bytes);

        let os_name = System::name().unwrap_or_else(|| "Unknown".to_string());
        let os_version = System::os_version().unwrap_or_default();
        let hostname = System::host_name().unwrap_or_default();
        let uptime_seconds = System::uptime() as f64;

        SystemHardwareInfo {
            cpu_name,
            cpu_cores,
            cpu_threads,
            ram_total_bytes,
            gpu_name,
            gpu_vram_total_bytes,
            os_name,
            os_version,
            hostname,
            uptime_seconds,
        }
    }

    fn collect_cpu(&self, performance_percent: Option<f64>) -> CpuTelemetry {
        let cpus = self.system.cpus();
        let name = self.cached_cpu_name.clone();
        let per_core_usage: Vec<f32> = cpus
            .iter()
            .map(|cpu| sanitize_percent(cpu.cpu_usage()))
            .collect();

        let usage_percent = if per_core_usage.is_empty() {
            0.0
        } else {
            let sum: f32 = per_core_usage.iter().copied().sum();
            sanitize_percent(sum / per_core_usage.len() as f32)
        };

        let base_mhz = cpus.first().map(sysinfo::Cpu::frequency).unwrap_or(0);
        let frequency_mhz = effective_cpu_frequency_mhz(base_mhz, performance_percent);
        let physical_cores = self.cached_physical_cores;
        let logical_cores = self.cached_logical_cores;

        CpuTelemetry {
            name,
            usage_percent,
            frequency_mhz,
            physical_cores,
            logical_cores,
            per_core_usage,
            temperature_c: None,
            temperature_source: TemperatureSource::None,
            core_temperatures_c: Vec::new(),
            power_watts: None,
        }
    }

    fn collect_ram(&self) -> RamTelemetry {
        let total = self.system.total_memory();
        let used = self.system.used_memory();
        let available = self.system.available_memory();

        let usage_percent = if total > 0 {
            ((used as f64 / total as f64) * 100.0).clamp(0.0, 100.0) as f32
        } else {
            0.0
        };

        let commit = self
            .memory_perf_reader
            .as_ref()
            .and_then(|reader| reader.read_memory_performance())
            .and_then(commit_telemetry_from_raw);

        RamTelemetry {
            total_bytes: total as f64,
            used_bytes: used as f64,
            available_bytes: available as f64,
            usage_percent,
            commit,
        }
    }

    fn collect_gpu(&mut self) -> Option<GpuTelemetry> {
        let identity = self.gpu_identity.as_ref();
        self.gpu_gate.sample(
            Instant::now(),
            || sleeping_gpu(identity),
            || read_nvidia_gpu(load_nvml(&self.nvml)?, identity),
        )
    }
}

fn load_nvml(nvml: &OnceCell<Option<Nvml>>) -> Option<&Nvml> {
    nvml.get_or_init(|| Nvml::init().ok()).as_ref()
}

/// Asks Windows for the only NVIDIA GPU. NVML is asked when there are several, because it decides
/// which of them is the first.
fn find_nvidia_gpu(nvml: &OnceCell<Option<Nvml>>) -> (Option<GpuIdentity>, Option<DisplayAdapter>) {
    if nvml.get().is_none()
        && let Some(adapter) = DisplayAdapter::only_nvidia()
        && let Some(name) = adapter.name()
    {
        let identity = GpuIdentity {
            name,
            memory_total_bytes: adapter.memory_total_bytes().map(|bytes| bytes as f64),
        };
        return (Some(identity), Some(adapter));
    }

    let Some(device) = load_nvml(nvml).and_then(|nvml| nvml.device_by_index(0).ok()) else {
        return (None, None);
    };
    let identity = GpuIdentity {
        name: device
            .name()
            .ok()
            .map(|name| name.trim().to_string())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| FALLBACK_GPU_NAME.to_string()),
        memory_total_bytes: device.memory_info().ok().map(|memory| memory.total as f64),
    };
    let adapter = device
        .pci_info()
        .ok()
        .and_then(|pci| DisplayAdapter::at_pci_address(pci.bus, pci.device));
    (Some(identity), adapter)
}

const FALLBACK_GPU_NAME: &str = "NVIDIA GPU";

fn sleeping_gpu(identity: Option<&GpuIdentity>) -> GpuTelemetry {
    GpuTelemetry {
        name: identity.map_or_else(|| FALLBACK_GPU_NAME.to_string(), |gpu| gpu.name.clone()),
        source: GpuSource::Nvml,
        asleep: true,
        // Without power it does no work, so its load is zero rather than unknown.
        usage_percent: Some(0.0),
        memory_total_bytes: identity.and_then(|gpu| gpu.memory_total_bytes),
        memory_used_bytes: None,
        temperature_c: None,
        hotspot_temperature_c: None,
        fan_speed_percent: None,
        power_watts: None,
        core_clock_mhz: None,
        memory_clock_mhz: None,
    }
}

fn read_nvidia_gpu(nvml: &Nvml, identity: Option<&GpuIdentity>) -> Option<GpuTelemetry> {
    let device = nvml.device_by_index(0).ok()?;

    let usage_percent = device
        .utilization_rates()
        .ok()
        .map(|rates| sanitize_percent(rates.gpu as f32));

    let memory = device.memory_info().ok();
    let memory_total_bytes = memory.as_ref().map(|mem| mem.total as f64);
    let memory_used_bytes = memory.as_ref().map(|mem| mem.used as f64);

    let temperature_c = device
        .temperature(TemperatureSensor::Gpu)
        .ok()
        .map(|temp| temp as f32);

    let fan_speed_percent = device
        .fan_speed(0)
        .ok()
        .map(|fan| sanitize_percent(fan as f32));

    let power_watts = nvml_power_watts(device.power_usage().ok());
    let core_clock_mhz = nvml_clock_mhz(device.clock_info(Clock::Graphics).ok());
    let memory_clock_mhz = nvml_clock_mhz(device.clock_info(Clock::Memory).ok());

    Some(GpuTelemetry {
        name: identity.map_or_else(|| FALLBACK_GPU_NAME.to_string(), |gpu| gpu.name.clone()),
        source: GpuSource::Nvml,
        asleep: false,
        usage_percent,
        memory_total_bytes,
        memory_used_bytes,
        temperature_c,
        hotspot_temperature_c: None,
        fan_speed_percent,
        power_watts,
        core_clock_mhz,
        memory_clock_mhz,
    })
}

fn cpu_brand_name(cpus: &[sysinfo::Cpu]) -> String {
    cpus.first()
        .map(|cpu| cpu.brand().trim().to_string())
        .filter(|brand| !brand.is_empty())
        .unwrap_or_else(|| "Unknown CPU".to_string())
}

fn sanitize_percent(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 100.0)
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::core::platform::monitor::{
        CpuFrequencyReader, MemoryPerformanceReader, RawSystemMemoryPerformance,
    };
    use crate::modules::monitor::types::{CommitMemoryTelemetry, TemperatureSource};

    struct MockCpuFrequencyReader {
        percent: Option<f64>,
    }

    impl CpuFrequencyReader for MockCpuFrequencyReader {
        fn refresh_performance_percent(&mut self) -> Option<f64> {
            self.percent
        }
    }

    struct MockCpuPowerReader(Option<f64>);

    impl CpuPowerReader for MockCpuPowerReader {
        fn read_package_milliwatts(&mut self) -> Option<f64> {
            self.0
        }
    }

    #[test]
    fn package_power_comes_from_the_windows_energy_meter() {
        let mut collector = HardwareCollector::with_readers(None, false);
        assert_eq!(collector.refresh_tick().0.power_watts, None);
        for (milliwatts, watts) in [
            (Some(19_342.0), Some(19.342)),
            (Some(0.0), None),
            (Some(-5.0), None),
            (Some(f64::NAN), None),
            (None, None),
        ] {
            collector.power_reader = Some(Box::new(MockCpuPowerReader(milliwatts)));
            assert_eq!(collector.refresh_tick().0.power_watts, watts);
        }
    }

    struct MockMemoryPerformanceReader {
        reading: Option<RawSystemMemoryPerformance>,
    }

    impl MemoryPerformanceReader for MockMemoryPerformanceReader {
        fn read_memory_performance(&self) -> Option<RawSystemMemoryPerformance> {
            self.reading
        }
    }

    #[test]
    fn commit_telemetry_handles_normal_overflow_and_zero_limit_inputs() {
        let normal = commit_telemetry_from_raw(RawSystemMemoryPerformance {
            page_size_bytes: 4096,
            commit_total_pages: 2_000_000,
            commit_limit_pages: 4_000_000,
            commit_peak_pages: 3_000_000,
            system_cache_pages: 500_000,
        })
        .expect("normal reading should convert to CommitMemoryTelemetry");
        assert_eq!(
            normal,
            CommitMemoryTelemetry {
                used_bytes: 8_192_000_000.0,
                limit_bytes: 16_384_000_000.0,
                peak_bytes: 12_288_000_000.0,
                system_cache_bytes: 2_048_000_000.0,
                usage_percent: 50.0,
            }
        );

        let clamped = commit_telemetry_from_raw(RawSystemMemoryPerformance {
            page_size_bytes: 4096,
            commit_total_pages: 5_000_000,
            commit_limit_pages: 4_000_000,
            commit_peak_pages: 5_500_000,
            system_cache_pages: 100_000,
        })
        .expect("over-limit reading should clamp usage_percent to 100");
        assert_eq!(clamped.usage_percent, 100.0);

        assert!(
            commit_telemetry_from_raw(RawSystemMemoryPerformance {
                page_size_bytes: 0,
                commit_total_pages: 100,
                commit_limit_pages: 200,
                commit_peak_pages: 150,
                system_cache_pages: 10,
            })
            .is_none()
        );
        assert!(
            commit_telemetry_from_raw(RawSystemMemoryPerformance {
                page_size_bytes: 4096,
                commit_total_pages: 100,
                commit_limit_pages: 0,
                commit_peak_pages: 150,
                system_cache_pages: 10,
            })
            .is_none()
        );

        let huge = commit_telemetry_from_raw(RawSystemMemoryPerformance {
            page_size_bytes: u64::MAX,
            commit_total_pages: u64::MAX,
            commit_limit_pages: u64::MAX,
            commit_peak_pages: u64::MAX,
            system_cache_pages: u64::MAX,
        })
        .expect("near-u64::MAX values must stay finite without overflow panic");
        assert!(huge.used_bytes.is_finite());
        assert!(huge.limit_bytes.is_finite());
        assert!(huge.peak_bytes.is_finite());
        assert!(huge.system_cache_bytes.is_finite());
        assert_eq!(huge.usage_percent, 100.0);
    }

    #[test]
    fn collector_populates_commit_from_mock_reader_and_degrades_when_none() {
        let mut with_commit = HardwareCollector::with_readers_and_memory_perf(
            None,
            Some(Box::new(MockMemoryPerformanceReader {
                reading: Some(RawSystemMemoryPerformance {
                    page_size_bytes: 4096,
                    commit_total_pages: 1_500_000,
                    commit_limit_pages: 3_000_000,
                    commit_peak_pages: 2_000_000,
                    system_cache_pages: 250_000,
                }),
            })),
            false,
        );
        let (_, ram, _, _) = with_commit.refresh_tick();
        let commit = ram
            .commit
            .expect("mock memory performance reader should populate ram.commit");
        assert_eq!(commit.usage_percent, 50.0);
        assert_eq!(commit.used_bytes, 6_144_000_000.0);
        assert_eq!(commit.limit_bytes, 12_288_000_000.0);
        assert_eq!(commit.peak_bytes, 8_192_000_000.0);
        assert_eq!(commit.system_cache_bytes, 1_024_000_000.0);

        let mut degraded = HardwareCollector::with_readers_and_memory_perf(
            None,
            Some(Box::new(MockMemoryPerformanceReader { reading: None })),
            false,
        );
        let (_, degraded_ram, _, _) = degraded.refresh_tick();
        assert!(degraded_ram.commit.is_none());
    }

    #[test]
    fn effective_cpu_frequency_scales_turbo_idle_and_falls_back_on_invalid() {
        assert_eq!(effective_cpu_frequency_mhz(3600, Some(135.0)), 4860);
        assert_eq!(effective_cpu_frequency_mhz(3600, Some(50.0)), 1800);
        assert_eq!(effective_cpu_frequency_mhz(3600, None), 3600);
        assert_eq!(effective_cpu_frequency_mhz(3600, Some(0.0)), 3600);
        assert_eq!(effective_cpu_frequency_mhz(3600, Some(f64::NAN)), 3600);
        assert_eq!(effective_cpu_frequency_mhz(3600, Some(f64::INFINITY)), 3600);
        assert_eq!(effective_cpu_frequency_mhz(3600, Some(-25.0)), 3600);
        assert_eq!(effective_cpu_frequency_mhz(0, Some(120.0)), 0);
    }

    #[test]
    fn nvml_unit_conversions_handle_zero_and_missing_values() {
        assert_eq!(nvml_power_watts(Some(115_500)), Some(115.5));
        assert_eq!(nvml_power_watts(Some(0)), None);
        assert_eq!(nvml_power_watts(None), None);
        assert_eq!(nvml_clock_mhz(Some(0)), None);
        assert_eq!(nvml_clock_mhz(None), None);
        assert_eq!(nvml_clock_mhz(Some(2100)), Some(2100));
    }

    struct FakeGpuPower(Arc<Mutex<Option<bool>>>);

    impl DevicePowerReader for FakeGpuPower {
        fn is_asleep(&self) -> Option<bool> {
            *self.0.lock().unwrap()
        }
    }

    fn gpu_with_load(usage_percent: Option<f32>) -> GpuTelemetry {
        GpuTelemetry {
            asleep: false,
            usage_percent,
            temperature_c: Some(45.0),
            ..sleeping_gpu(None)
        }
    }

    /// Samples the gate at `second` and reports the telemetry and whether the GPU was read.
    fn sample_gate(
        gate: &mut GpuReadGate,
        start: Instant,
        second: f64,
        load: Option<f32>,
    ) -> (GpuTelemetry, bool) {
        let mut was_read = false;
        let telemetry = gate
            .sample(
                start + Duration::from_secs_f64(second),
                || sleeping_gpu(None),
                || {
                    was_read = true;
                    Some(gpu_with_load(load))
                },
            )
            .unwrap();
        (telemetry, was_read)
    }

    #[test]
    fn a_sleeping_gpu_is_never_read_and_is_read_again_once_it_stays_awake() {
        let asleep = Arc::new(Mutex::new(Some(true)));
        let mut gate = GpuReadGate {
            power: Some(Box::new(FakeGpuPower(Arc::clone(&asleep)))),
            ..GpuReadGate::default()
        };
        let start = Instant::now();

        for second in 0..5 {
            let (gpu, was_read) = sample_gate(&mut gate, start, f64::from(second), Some(0.0));
            assert!(gpu.asleep && !was_read, "second {second}");
            assert_eq!(gpu.temperature_c, None);
        }

        // Another app wakes it for two seconds only.
        for (second, state) in [(5.0, false), (6.0, false), (7.0, true)] {
            *asleep.lock().unwrap() = Some(state);
            let (gpu, was_read) = sample_gate(&mut gate, start, second, Some(0.0));
            assert!(gpu.asleep && !was_read, "second {second}");
        }

        *asleep.lock().unwrap() = Some(false);
        for second in [8.0, 9.0, 10.0] {
            assert!(!sample_gate(&mut gate, start, second, Some(60.0)).1);
        }
        let (gpu, was_read) = sample_gate(&mut gate, start, 11.0, Some(60.0));
        assert!(!gpu.asleep && was_read);
        assert_eq!(gpu.usage_percent, Some(60.0));
    }

    #[test]
    fn nvml_is_loaded_only_once_the_gpu_is_awake() {
        let asleep = Arc::new(Mutex::new(Some(true)));
        let mut collector = HardwareCollector::with_readers(None, false);
        collector.nvml = OnceCell::new();
        collector.gpu_gate.power = Some(Box::new(FakeGpuPower(Arc::clone(&asleep))));

        let (_, _, gpu, _) = collector.refresh_tick();
        assert!(gpu.expect("a sleeping GPU is still shown").asleep);
        assert!(collector.nvml.get().is_none());

        *asleep.lock().unwrap() = Some(false);
        collector.gpu_gate.rest = GpuRest::Awake;
        collector.refresh_tick();
        assert!(collector.nvml.get().is_some());
    }

    #[test]
    fn an_idle_gpu_is_left_alone_long_enough_to_fall_asleep() {
        let asleep = Arc::new(Mutex::new(Some(false)));
        let mut gate = GpuReadGate {
            power: Some(Box::new(FakeGpuPower(Arc::clone(&asleep)))),
            ..GpuReadGate::default()
        };
        let start = Instant::now();

        for idle_load in [Some(0.0), None] {
            gate.last = None;
            let reads: Vec<bool> = [0.0, 0.5, 1.0, 1.5, 2.0, 2.5]
                .map(|second| sample_gate(&mut gate, start, second, idle_load).1)
                .to_vec();
            assert_eq!(reads, [true, false, false, false, true, false]);
        }
        let (kept, _) = sample_gate(&mut gate, start, 3.0, None);
        assert_eq!(kept.temperature_c, Some(45.0));

        // It fell asleep in the gap: the kept reading must not be shown as live.
        *asleep.lock().unwrap() = Some(true);
        assert!(sample_gate(&mut gate, start, 3.5, None).0.asleep);
    }

    #[test]
    fn a_busy_gpu_and_one_without_a_power_state_are_read_every_time() {
        let start = Instant::now();
        let unknown = FakeGpuPower(Arc::new(Mutex::new(None)));
        let awake = FakeGpuPower(Arc::new(Mutex::new(Some(false))));
        for (power, load) in [
            (None, Some(0.0)),
            (Some(unknown), Some(35.0)),
            (Some(awake), Some(35.0)),
        ] {
            let mut gate = GpuReadGate {
                power: power.map(|reader| Box::new(reader) as Box<dyn DevicePowerReader>),
                ..GpuReadGate::default()
            };
            for second in [0.0, 0.5, 1.0] {
                assert!(sample_gate(&mut gate, start, second, load).1, "{load:?}");
            }
        }
    }

    #[test]
    fn a_failed_gpu_reading_reports_no_gpu() {
        let mut gate = GpuReadGate::default();
        assert!(
            gate.sample(Instant::now(), || sleeping_gpu(None), || None)
                .is_none()
        );
    }

    #[test]
    fn a_sleeping_gpu_keeps_its_name_and_memory_size() {
        let identity = GpuIdentity {
            name: "NVIDIA GeForce RTX 3050 6GB Laptop GPU".to_string(),
            memory_total_bytes: Some(6_442_450_944.0),
        };
        let gpu = sleeping_gpu(Some(&identity));
        assert_eq!(gpu.name, identity.name);
        assert_eq!(gpu.memory_total_bytes, identity.memory_total_bytes);
        assert_eq!((gpu.usage_percent, gpu.power_watts), (Some(0.0), None));
    }

    #[test]
    fn collector_runs_without_gpu_and_populates_valid_cpu_ram_telemetry() {
        let mut baseline_collector = HardwareCollector::with_readers(None, false);
        let (baseline_cpu, _, baseline_gpu, _) = baseline_collector.refresh_tick();
        assert!(baseline_gpu.is_none());

        let mock_freq = Box::new(MockCpuFrequencyReader {
            percent: Some(125.0),
        });
        let mut collector = HardwareCollector::with_readers(Some(mock_freq), false);
        let (cpu, ram, gpu, uptime_seconds) = collector.refresh_tick();

        assert!(cpu.logical_cores > 0);
        assert_eq!(cpu.per_core_usage.len(), cpu.logical_cores as usize);
        assert!((0.0..=100.0).contains(&cpu.usage_percent));
        assert_eq!(cpu.temperature_c, None);
        assert_eq!(cpu.temperature_source, TemperatureSource::None);
        assert!(cpu.core_temperatures_c.is_empty());
        assert_eq!(cpu.power_watts, None);

        // When sysinfo reports a positive base frequency, verify mock scaling took effect.
        if baseline_cpu.frequency_mhz > 0 {
            let expected =
                effective_cpu_frequency_mhz(u64::from(baseline_cpu.frequency_mhz), Some(125.0));
            assert_eq!(cpu.frequency_mhz, expected);
        }

        assert!(ram.total_bytes > 0.0);
        assert!(ram.used_bytes >= 0.0);
        assert!(ram.available_bytes >= 0.0);
        assert!((0.0..=100.0).contains(&ram.usage_percent));
        assert!(gpu.is_none());
        assert!(uptime_seconds >= 0.0);

        let info = collector.system_info();
        assert_eq!(info.cpu_threads, cpu.logical_cores);
        assert_eq!(info.ram_total_bytes, ram.total_bytes);
        assert!(info.gpu_name.is_none());
        assert!(info.gpu_vram_total_bytes.is_none());
        assert!(!info.os_name.is_empty());
    }

    #[test]
    fn new_live_collector_smoke_refreshes_and_drops_cleanly() {
        let mut collector = HardwareCollector::new_live();
        let (cpu, ram, gpu, uptime_seconds) = collector.refresh_tick();
        assert!(cpu.logical_cores > 0);
        assert!(ram.total_bytes > 0.0);
        #[cfg(windows)]
        {
            let commit = ram
                .commit
                .expect("live collector on Windows must populate Commit Charge telemetry");
            assert!(commit.limit_bytes > 0.0);
            assert!((0.0..=100.0).contains(&commit.usage_percent));
        }
        assert!(uptime_seconds >= 0.0);
        if let Some(gpu) = gpu {
            assert_eq!(gpu.source, GpuSource::Nvml);
            assert!(!gpu.name.is_empty());
        }
        let info = collector.system_info();
        assert_eq!(info.cpu_threads, cpu.logical_cores);
    }
}
