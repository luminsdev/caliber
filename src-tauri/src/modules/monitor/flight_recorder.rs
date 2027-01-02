//! Pure-Rust bounded in-memory Flight Recorder for `Monitor`.
//!
//! Captures up to `MAX_INCIDENTS` anomaly capsules strictly in RAM (zero background disk writes)
//! using 2-tick hysteresis arming and per-kind cooldowns.

use std::collections::VecDeque;
use std::fmt::Write as _;
use std::time::{Duration, Instant};

use jiff::Timestamp;
use serde::Serialize;

use crate::core::error::{AppError, ErrorCode};
use crate::modules::monitor::types::{
    FlightIncident, FlightIncidentKind, FlightIncidentMetrics, FlightIncidentSeverity, FpsSnapshot,
    FpsState, MonitorTelemetryTick, MonitorTopConsumers, SystemHardwareInfo, TemperatureSource,
    TopConsumerEntry,
};

pub const MAX_INCIDENTS: usize = 16;
pub const INCIDENT_COOLDOWN: Duration = Duration::from_secs(30);
/// Maximum monotonic elapsed time between Tick 1 (arming) and Tick 2 (confirmation).
/// Covers 5 s tray idle backoff plus scheduling jitter while expiring stale arming
/// across PC sleep/hibernate gaps.
pub const ARMING_MAX_GAP: Duration = Duration::from_secs(15);
const MAX_CULPRITS_PER_LIST: usize = 3;

const COMMIT_WARN_PERCENT: f32 = 90.0;
const COMMIT_CRIT_PERCENT: f32 = 95.0;
const CPU_WARN_PERCENT: f32 = 92.0;
const CPU_CRIT_PERCENT: f32 = 97.0;
const CPU_THERMAL_WARN_C: f32 = 92.0;
const CPU_THERMAL_CRIT_C: f32 = 97.0;
const GPU_THERMAL_WARN_C: f32 = 88.0;
const GPU_THERMAL_CRIT_C: f32 = 93.0;
const FPS_COLLAPSE_MIN_AVG: f32 = 20.0;
const FPS_COLLAPSE_MAX_1PCT_LOW: f32 = 45.0;
const FPS_COLLAPSE_CRIT_1PCT_LOW: f32 = 25.0;
const FPS_COLLAPSE_RATIO_THRESHOLD: f32 = 0.50;

const BYTES_PER_GIB: f64 = 1_073_741_824.0;
const BYTES_PER_MIB: f64 = 1_048_576.0;

const ALL_KINDS: [FlightIncidentKind; 4] = [
    FlightIncidentKind::CommitPressure,
    FlightIncidentKind::CpuSpike,
    FlightIncidentKind::ThermalThrottle,
    FlightIncidentKind::FpsCollapse,
];

fn kind_index(kind: FlightIncidentKind) -> usize {
    match kind {
        FlightIncidentKind::CommitPressure => 0,
        FlightIncidentKind::CpuSpike => 1,
        FlightIncidentKind::ThermalThrottle => 2,
        FlightIncidentKind::FpsCollapse => 3,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct TriggeredAnomaly {
    pub kind: FlightIncidentKind,
    pub severity: FlightIncidentSeverity,
    pub thermal_component: Option<ThermalComponent>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThermalComponent {
    Cpu,
    Gpu,
}

#[derive(Debug, Clone, PartialEq)]
pub enum EvaluationAction {
    None,
    PrimeCulprits,
    Record {
        triggers: Vec<TriggeredAnomaly>,
        reset_baseline_after: bool,
    },
    ResetCulpritBaseline,
}

#[derive(Debug, Clone, Copy, Default)]
struct KindEvaluatorState {
    armed_at: Option<Instant>,
    last_recorded_at: Option<Instant>,
}

/// Bounded in-memory anomaly recorder with 2-tick hysteresis arming and per-kind cooldowns.
#[derive(Debug)]
pub struct FlightRecorder {
    next_id: u32,
    incidents: VecDeque<FlightIncident>,
    kind_states: [KindEvaluatorState; 4],
    culprit_baseline_primed: bool,
}

impl Default for FlightRecorder {
    fn default() -> Self {
        Self::new()
    }
}

impl FlightRecorder {
    pub fn new() -> Self {
        Self {
            next_id: 1,
            incidents: VecDeque::with_capacity(MAX_INCIDENTS),
            kind_states: [KindEvaluatorState::default(); 4],
            culprit_baseline_primed: false,
        }
    }

    /// Evaluates a single telemetry tick + FPS snapshot against the 2-tick hysteresis rules.
    ///
    /// Returns an [`EvaluationAction`] telling the sampler whether to stay idle, prime its
    /// dedicated `ProcessUsageReader` on Tick 1, sample & record confirmed incidents on Tick 2,
    /// or reset the reader after a transient spike recovers.
    pub fn evaluate_tick(
        &mut self,
        tick: &MonitorTelemetryTick,
        fps: &FpsSnapshot,
    ) -> EvaluationAction {
        self.evaluate_tick_at(tick, fps, Instant::now())
    }

    /// Evaluates one telemetry tick using an explicit monotonic `now` timestamp.
    ///
    /// Cooldowns and 2-tick arming expiry rely strictly on monotonic time so NTP wall-clock
    /// jumps cannot bypass or shorten cooldowns, and PC sleep gaps expire stale arming and
    /// culprit baselines instead of pairing pre-sleep spikes with post-wake transients.
    pub fn evaluate_tick_at(
        &mut self,
        tick: &MonitorTelemetryTick,
        fps: &FpsSnapshot,
        now: Instant,
    ) -> EvaluationAction {
        let mut had_armed_before = false;
        let mut any_valid_armed_before = false;
        for state in &mut self.kind_states {
            if let Some(armed_at) = state.armed_at {
                had_armed_before = true;
                if now.saturating_duration_since(armed_at) > ARMING_MAX_GAP {
                    state.armed_at = None;
                } else {
                    any_valid_armed_before = true;
                }
            }
        }
        let baseline_stale = had_armed_before && !any_valid_armed_before;

        let mut confirmed: Vec<TriggeredAnomaly> = Vec::new();
        let mut newly_armed = false;

        for kind in ALL_KINDS {
            let idx = kind_index(kind);
            let state = &mut self.kind_states[idx];
            let in_cooldown = state
                .last_recorded_at
                .is_some_and(|last| now.saturating_duration_since(last) < INCIDENT_COOLDOWN);

            if in_cooldown {
                state.armed_at = None;
                continue;
            }

            let detected = detect_anomaly(kind, tick, fps);
            match detected {
                Some(trigger) => {
                    if state.armed_at.is_some() {
                        state.armed_at = None;
                        state.last_recorded_at = Some(now);
                        confirmed.push(trigger);
                    } else {
                        state.armed_at = Some(now);
                        newly_armed = true;
                    }
                }
                None => {
                    state.armed_at = None;
                }
            }
        }

        let any_armed = self.kind_states.iter().any(|s| s.armed_at.is_some());

        if !confirmed.is_empty() {
            let reset_baseline_after = !any_armed;
            self.culprit_baseline_primed = any_armed;
            return EvaluationAction::Record {
                triggers: confirmed,
                reset_baseline_after,
            };
        }

        if newly_armed && (!self.culprit_baseline_primed || baseline_stale) {
            self.culprit_baseline_primed = true;
            return EvaluationAction::PrimeCulprits;
        }

        if !any_armed && self.culprit_baseline_primed {
            self.culprit_baseline_primed = false;
            return EvaluationAction::ResetCulpritBaseline;
        }

        EvaluationAction::None
    }

    /// Freezes confirmed anomalies into bounded in-memory capsules (newest-first, max 16).
    /// Returns `true` if at least one incident was added.
    pub fn record_confirmed(
        &mut self,
        tick: &MonitorTelemetryTick,
        fps: &FpsSnapshot,
        triggers: Vec<TriggeredAnomaly>,
        consumers: Option<&MonitorTopConsumers>,
    ) -> bool {
        if triggers.is_empty() {
            return false;
        }

        let metrics = build_incident_metrics(tick, fps);
        let top_cpu: Vec<TopConsumerEntry> = consumers
            .map(|c| {
                c.top_cpu
                    .iter()
                    .take(MAX_CULPRITS_PER_LIST)
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        let top_memory: Vec<TopConsumerEntry> = consumers
            .map(|c| {
                c.top_memory
                    .iter()
                    .take(MAX_CULPRITS_PER_LIST)
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();

        for trigger in triggers {
            let id = self.next_id;
            self.next_id = self.next_id.saturating_add(1);
            let (title, summary, trigger_value_label) = describe_incident(&trigger, &metrics, tick);

            let capsule = FlightIncident {
                id,
                kind: trigger.kind,
                severity: trigger.severity,
                timestamp_ms: tick.timestamp_ms,
                title,
                summary,
                trigger_value_label,
                metrics: metrics.clone(),
                top_cpu: top_cpu.clone(),
                top_memory: top_memory.clone(),
            };

            while self.incidents.len() >= MAX_INCIDENTS {
                self.incidents.pop_back();
            }
            self.incidents.push_front(capsule);
        }

        true
    }

    /// Returns all recorded incidents ordered newest-first.
    pub fn incidents(&self) -> Vec<FlightIncident> {
        self.incidents.iter().cloned().collect()
    }

    /// Selects either a single incident by ID or the full newest-first session list for export.
    pub fn select_incidents(
        &self,
        incident_id: Option<u32>,
    ) -> Result<Vec<FlightIncident>, AppError> {
        match incident_id {
            Some(id) => self
                .incidents
                .iter()
                .find(|inc| inc.id == id)
                .cloned()
                .map(|inc| vec![inc])
                .ok_or_else(|| {
                    AppError::user(
                        ErrorCode::InvalidInput,
                        format!("Flight Recorder incident #{id} was not found"),
                    )
                }),
            None => {
                if self.incidents.is_empty() {
                    return Err(AppError::user(
                        ErrorCode::InvalidInput,
                        "No Flight Recorder incidents are available to export",
                    ));
                }
                Ok(self.incidents())
            }
        }
    }

    /// Empties the in-memory incident ring buffer while keeping per-kind cooldowns intact
    /// so an ongoing spike does not immediately re-record on the next second.
    /// Returns `true` if any incidents were cleared.
    pub fn clear_incidents(&mut self) -> bool {
        if self.incidents.is_empty() {
            return false;
        }
        self.incidents.clear();
        true
    }

    /// Clears incidents, arming flags, cooldowns, and baseline tracking for `MonitorModule::stop()`.
    pub fn reset_all(&mut self) {
        self.incidents.clear();
        self.kind_states = [KindEvaluatorState::default(); 4];
        self.culprit_baseline_primed = false;
    }
}

fn detect_anomaly(
    kind: FlightIncidentKind,
    tick: &MonitorTelemetryTick,
    fps: &FpsSnapshot,
) -> Option<TriggeredAnomaly> {
    match kind {
        FlightIncidentKind::CommitPressure => {
            let pct = tick.ram.commit.as_ref()?.usage_percent;
            if !pct.is_finite() || pct < COMMIT_WARN_PERCENT {
                return None;
            }
            let severity = if pct >= COMMIT_CRIT_PERCENT {
                FlightIncidentSeverity::Critical
            } else {
                FlightIncidentSeverity::Warning
            };
            Some(TriggeredAnomaly {
                kind,
                severity,
                thermal_component: None,
            })
        }
        FlightIncidentKind::CpuSpike => {
            let pct = tick.cpu.usage_percent;
            if !pct.is_finite() || pct < CPU_WARN_PERCENT {
                return None;
            }
            let severity = if pct >= CPU_CRIT_PERCENT {
                FlightIncidentSeverity::Critical
            } else {
                FlightIncidentSeverity::Warning
            };
            Some(TriggeredAnomaly {
                kind,
                severity,
                thermal_component: None,
            })
        }
        FlightIncidentKind::ThermalThrottle => {
            let cpu_temp = if tick.cpu.temperature_source != TemperatureSource::None {
                tick.cpu.temperature_c.filter(|t| t.is_finite())
            } else {
                None
            };
            let gpu_temp = tick
                .gpu
                .as_ref()
                .and_then(|g| g.temperature_c)
                .filter(|t| t.is_finite());

            let cpu_severity = cpu_temp.and_then(|t| {
                if t >= CPU_THERMAL_CRIT_C {
                    Some(FlightIncidentSeverity::Critical)
                } else if t >= CPU_THERMAL_WARN_C {
                    Some(FlightIncidentSeverity::Warning)
                } else {
                    None
                }
            });
            let gpu_severity = gpu_temp.and_then(|t| {
                if t >= GPU_THERMAL_CRIT_C {
                    Some(FlightIncidentSeverity::Critical)
                } else if t >= GPU_THERMAL_WARN_C {
                    Some(FlightIncidentSeverity::Warning)
                } else {
                    None
                }
            });

            match (cpu_severity, gpu_severity) {
                (None, None) => None,
                (Some(sev), None) => Some(TriggeredAnomaly {
                    kind,
                    severity: sev,
                    thermal_component: Some(ThermalComponent::Cpu),
                }),
                (None, Some(sev)) => Some(TriggeredAnomaly {
                    kind,
                    severity: sev,
                    thermal_component: Some(ThermalComponent::Gpu),
                }),
                (Some(cpu_sev), Some(gpu_sev)) => {
                    let (severity, component) = if cpu_sev == FlightIncidentSeverity::Critical
                        && gpu_sev != FlightIncidentSeverity::Critical
                    {
                        (cpu_sev, ThermalComponent::Cpu)
                    } else if gpu_sev == FlightIncidentSeverity::Critical
                        && cpu_sev != FlightIncidentSeverity::Critical
                    {
                        (gpu_sev, ThermalComponent::Gpu)
                    } else if cpu_temp.unwrap_or(0.0) >= gpu_temp.unwrap_or(0.0) {
                        (cpu_sev, ThermalComponent::Cpu)
                    } else {
                        (gpu_sev, ThermalComponent::Gpu)
                    };
                    Some(TriggeredAnomaly {
                        kind,
                        severity,
                        thermal_component: Some(component),
                    })
                }
            }
        }
        FlightIncidentKind::FpsCollapse => {
            if !fps.enabled || !matches!(fps.status, FpsState::Running) {
                return None;
            }
            let sample = fps.sample.as_ref()?;
            let avg = sample.fps;
            let low_1pct = sample.fps_1_percent_low?;
            if !avg.is_finite()
                || !low_1pct.is_finite()
                || avg < FPS_COLLAPSE_MIN_AVG
                || low_1pct >= avg * FPS_COLLAPSE_RATIO_THRESHOLD
                || low_1pct >= FPS_COLLAPSE_MAX_1PCT_LOW
            {
                return None;
            }
            let severity = if low_1pct < FPS_COLLAPSE_CRIT_1PCT_LOW {
                FlightIncidentSeverity::Critical
            } else {
                FlightIncidentSeverity::Warning
            };
            Some(TriggeredAnomaly {
                kind,
                severity,
                thermal_component: None,
            })
        }
    }
}

fn build_incident_metrics(tick: &MonitorTelemetryTick, fps: &FpsSnapshot) -> FlightIncidentMetrics {
    let active_fps = (fps.enabled && matches!(fps.status, FpsState::Running))
        .then_some(fps.sample.as_ref())
        .flatten();
    let commit = tick.ram.commit.as_ref();

    FlightIncidentMetrics {
        cpu_usage_percent: tick.cpu.usage_percent,
        cpu_temperature_c: if tick.cpu.temperature_source != TemperatureSource::None {
            tick.cpu.temperature_c.filter(|v| v.is_finite())
        } else {
            None
        },
        ram_usage_percent: tick.ram.usage_percent,
        ram_used_bytes: tick.ram.used_bytes,
        commit_usage_percent: commit.map(|c| c.usage_percent).filter(|v| v.is_finite()),
        commit_used_bytes: commit.map(|c| c.used_bytes).filter(|v| v.is_finite()),
        commit_limit_bytes: commit.map(|c| c.limit_bytes).filter(|v| v.is_finite()),
        gpu_usage_percent: tick
            .gpu
            .as_ref()
            .and_then(|g| g.usage_percent)
            .filter(|v| v.is_finite()),
        gpu_temperature_c: tick
            .gpu
            .as_ref()
            .and_then(|g| g.temperature_c)
            .filter(|v| v.is_finite()),
        fps: active_fps.map(|s| s.fps).filter(|v| v.is_finite()),
        fps_1_percent_low: active_fps
            .and_then(|s| s.fps_1_percent_low)
            .filter(|v| v.is_finite()),
        frame_time_ms: active_fps
            .map(|s| s.frame_time_ms)
            .filter(|v| v.is_finite()),
        fps_process_name: active_fps.map(|s| s.process_name.clone()),
    }
}

fn describe_incident(
    trigger: &TriggeredAnomaly,
    metrics: &FlightIncidentMetrics,
    tick: &MonitorTelemetryTick,
) -> (String, String, String) {
    match trigger.kind {
        FlightIncidentKind::CommitPressure => {
            let commit_pct = metrics.commit_usage_percent.unwrap_or(0.0).round() as u32;
            let ram_pct = metrics.ram_usage_percent.round() as u32;
            let title = if trigger.severity == FlightIncidentSeverity::Critical {
                "Committed memory saturated".to_string()
            } else {
                "Committed memory pressure".to_string()
            };
            let trigger_label = format!("Commit {commit_pct}%");
            let summary = match (metrics.commit_used_bytes, metrics.commit_limit_bytes) {
                (Some(used), Some(limit)) => format!(
                    "Committed memory reached {commit_pct}% ({} / {}) while physical RAM was at {ram_pct}%.",
                    format_gb(used),
                    format_gb(limit),
                ),
                _ => format!(
                    "Committed memory reached {commit_pct}% while physical RAM was at {ram_pct}%."
                ),
            };
            (title, summary, trigger_label)
        }
        FlightIncidentKind::CpuSpike => {
            let cpu_pct = metrics.cpu_usage_percent.round() as u32;
            let title = if trigger.severity == FlightIncidentSeverity::Critical {
                "Sustained CPU saturation".to_string()
            } else {
                "Sustained CPU spike".to_string()
            };
            let trigger_label = format!("CPU {cpu_pct}%");
            let summary = if tick.cpu.frequency_mhz > 0 {
                format!(
                    "CPU utilization stayed at {cpu_pct}% at {:.2} GHz across {} logical threads.",
                    f64::from(tick.cpu.frequency_mhz) / 1000.0,
                    tick.cpu.logical_cores
                )
            } else {
                format!("CPU utilization stayed elevated at {cpu_pct}%.")
            };
            (title, summary, trigger_label)
        }
        FlightIncidentKind::ThermalThrottle => {
            let (component_label, temp_c) = match trigger.thermal_component {
                Some(ThermalComponent::Gpu) => ("GPU", metrics.gpu_temperature_c.unwrap_or(0.0)),
                _ => ("CPU", metrics.cpu_temperature_c.unwrap_or(0.0)),
            };
            let rounded_temp = temp_c.round() as i32;
            let title = if trigger.severity == FlightIncidentSeverity::Critical {
                format!("Critical {component_label} temperature")
            } else {
                format!("High {component_label} temperature")
            };
            let trigger_label = format!("{component_label} {rounded_temp}°C");
            let summary = format!(
                "{component_label} temperature reached {rounded_temp}°C, risking thermal throttling."
            );
            (title, summary, trigger_label)
        }
        FlightIncidentKind::FpsCollapse => {
            let avg = metrics.fps.unwrap_or(0.0).round() as u32;
            let low = metrics.fps_1_percent_low.unwrap_or(0.0).round() as u32;
            let process_label = metrics.fps_process_name.as_deref().unwrap_or("active game");
            let title = if trigger.severity == FlightIncidentSeverity::Critical {
                "Severe frame-pacing collapse".to_string()
            } else {
                "Frame-pacing drop".to_string()
            };
            let trigger_label = format!("1% Low {low} FPS");
            let summary =
                format!("{process_label} dropped to {low} FPS 1% low against {avg} FPS average.");
            (title, summary, trigger_label)
        }
    }
}

fn format_gb(bytes: f64) -> String {
    if !bytes.is_finite() || bytes < 0.0 {
        return "—".to_string();
    }
    format!("{:.1} GB", bytes / BYTES_PER_GIB)
}

fn format_bytes_human(bytes: f64) -> String {
    if !bytes.is_finite() || bytes < 0.0 {
        return "—".to_string();
    }
    if bytes >= BYTES_PER_GIB {
        format!("{:.2} GB", bytes / BYTES_PER_GIB)
    } else {
        format!("{:.0} MB", bytes / BYTES_PER_MIB)
    }
}

fn format_utc_timestamp(timestamp_ms: f64) -> String {
    if !timestamp_ms.is_finite() {
        return "Unknown".to_string();
    }
    let millis = timestamp_ms.round() as i64;
    Timestamp::from_millisecond(millis)
        .map(|ts| ts.to_string())
        .unwrap_or_else(|_| format!("{millis} ms"))
}

fn sanitize_markdown_cell(input: &str) -> String {
    input
        .replace('|', "\\|")
        .replace(['\r', '\n'], " ")
        .trim()
        .to_string()
}

fn severity_label(severity: FlightIncidentSeverity) -> &'static str {
    match severity {
        FlightIncidentSeverity::Warning => "Warning",
        FlightIncidentSeverity::Critical => "Critical",
    }
}

/// Renders one or more Flight Recorder incidents into clean, deterministic GitHub-flavored Markdown.
pub fn render_incidents_markdown(
    incidents: &[FlightIncident],
    system_info: Option<&SystemHardwareInfo>,
) -> String {
    let mut out = String::with_capacity(1024 + incidents.len() * 512);
    let _ = writeln!(out, "# Caliber Flight Recorder Report\n");

    if let Some(info) = system_info {
        let _ = writeln!(out, "## System Hardware");
        if !info.hostname.is_empty() {
            let _ = writeln!(out, "- **Host:** {}", info.hostname);
        }
        let os_line = [info.os_name.as_str(), info.os_version.as_str()]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        if !os_line.is_empty() {
            let _ = writeln!(out, "- **OS:** {os_line}");
        }
        let _ = writeln!(
            out,
            "- **CPU:** {} ({} cores / {} threads)",
            info.cpu_name, info.cpu_cores, info.cpu_threads
        );
        let _ = writeln!(
            out,
            "- **Physical RAM:** {}",
            format_gb(info.ram_total_bytes)
        );
        if let Some(gpu_name) = &info.gpu_name {
            match info.gpu_vram_total_bytes {
                Some(vram) => {
                    let _ = writeln!(out, "- **GPU:** {gpu_name} ({} VRAM)", format_gb(vram));
                }
                None => {
                    let _ = writeln!(out, "- **GPU:** {gpu_name}");
                }
            }
        }
        out.push('\n');
    }

    let _ = writeln!(out, "## Captured Incidents ({})\n", incidents.len());

    for incident in incidents {
        let _ = writeln!(
            out,
            "### #{} — {} ({})",
            incident.id,
            incident.title,
            severity_label(incident.severity)
        );
        let _ = writeln!(
            out,
            "- **Captured (UTC):** {}",
            format_utc_timestamp(incident.timestamp_ms)
        );
        let _ = writeln!(out, "- **Trigger:** {}", incident.trigger_value_label);
        let _ = writeln!(out, "- **Summary:** {}", incident.summary);

        let m = &incident.metrics;
        let mut telemetry_parts = vec![
            match m.cpu_temperature_c {
                Some(temp) => format!("CPU {:.0}% ({:.0}°C)", m.cpu_usage_percent, temp),
                None => format!("CPU {:.0}%", m.cpu_usage_percent),
            },
            format!(
                "RAM {:.0}% ({})",
                m.ram_usage_percent,
                format_gb(m.ram_used_bytes)
            ),
        ];
        if let Some(commit_pct) = m.commit_usage_percent {
            match (m.commit_used_bytes, m.commit_limit_bytes) {
                (Some(used), Some(limit)) => telemetry_parts.push(format!(
                    "Commit {:.0}% ({} / {})",
                    commit_pct,
                    format_gb(used),
                    format_gb(limit)
                )),
                _ => telemetry_parts.push(format!("Commit {:.0}%", commit_pct)),
            }
        }
        if let Some(gpu_pct) = m.gpu_usage_percent {
            match m.gpu_temperature_c {
                Some(temp) => telemetry_parts.push(format!("GPU {:.0}% ({:.0}°C)", gpu_pct, temp)),
                None => telemetry_parts.push(format!("GPU {:.0}%", gpu_pct)),
            }
        }
        if let Some(fps_val) = m.fps {
            let low_part = m
                .fps_1_percent_low
                .map(|low| format!(", 1% Low {:.0} FPS", low))
                .unwrap_or_default();
            telemetry_parts.push(format!("FPS {:.0}{low_part}", fps_val));
        }
        let _ = writeln!(out, "- **Telemetry:** {}", telemetry_parts.join(" · "));

        if !incident.top_cpu.is_empty() {
            let _ = writeln!(out, "\n#### Top CPU Processes");
            let _ = writeln!(out, "| Process | PID | Instances | CPU | Memory |");
            let _ = writeln!(out, "| :--- | ---: | ---: | ---: | ---: |");
            for entry in &incident.top_cpu {
                let _ = writeln!(
                    out,
                    "| {} | {} | {} | {:.1}% | {} |",
                    sanitize_markdown_cell(&entry.name),
                    entry.pid,
                    entry.process_count,
                    entry.cpu_usage_percent,
                    format_bytes_human(entry.memory_bytes),
                );
            }
        }

        if !incident.top_memory.is_empty() {
            let _ = writeln!(out, "\n#### Top Memory Processes");
            let _ = writeln!(out, "| Process | PID | Instances | Memory | CPU |");
            let _ = writeln!(out, "| :--- | ---: | ---: | ---: | ---: |");
            for entry in &incident.top_memory {
                let _ = writeln!(
                    out,
                    "| {} | {} | {} | {} | {:.1}% |",
                    sanitize_markdown_cell(&entry.name),
                    entry.pid,
                    entry.process_count,
                    format_bytes_human(entry.memory_bytes),
                    entry.cpu_usage_percent,
                );
            }
        }

        out.push('\n');
    }

    out
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct IncidentExportBundle<'a> {
    schema_version: u32,
    exported_at: String,
    system_info: Option<&'a SystemHardwareInfo>,
    incidents: &'a [FlightIncident],
}

/// Renders one or more Flight Recorder incidents into a structured JSON bundle (`schemaVersion: 1`).
pub fn render_incidents_json(
    incidents: &[FlightIncident],
    system_info: Option<&SystemHardwareInfo>,
) -> Result<String, AppError> {
    let bundle = IncidentExportBundle {
        schema_version: 1,
        exported_at: Timestamp::now().to_string(),
        system_info,
        incidents,
    };
    serde_json::to_string_pretty(&bundle).map_err(|err| {
        AppError::internal(
            ErrorCode::Internal,
            "Failed to serialize Flight Recorder report as JSON",
        )
        .with_detail(err.to_string())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::error::ErrorCode;
    use crate::modules::monitor::types::{
        CommitMemoryTelemetry, CpuTelemetry, FlightIncidentKind, FlightIncidentSeverity,
        FpsProviderKind, FpsSample, FpsSnapshot, FpsState, GpuSource, GpuTelemetry,
        MonitorTelemetryTick, MonitorTopConsumers, RamTelemetry, SensorProviderKind, SensorStatus,
        SystemHardwareInfo, TemperatureSource, TopConsumerEntry,
    };

    fn calm_tick(timestamp_ms: f64) -> MonitorTelemetryTick {
        MonitorTelemetryTick {
            cpu: CpuTelemetry {
                name: "AMD Ryzen 7 7800X3D".to_string(),
                usage_percent: 22.0,
                frequency_mhz: 4500,
                physical_cores: 8,
                logical_cores: 16,
                per_core_usage: vec![20.0; 16],
                temperature_c: Some(58.0),
                temperature_source: TemperatureSource::Hwinfo,
                core_temperatures_c: vec![56.0; 8],
                power_watts: Some(45.0),
            },
            ram: RamTelemetry {
                total_bytes: 34_359_738_368.0,
                used_bytes: 15_032_385_536.0,
                available_bytes: 19_327_352_832.0,
                usage_percent: 43.8,
                commit: Some(CommitMemoryTelemetry {
                    used_bytes: 17_179_869_184.0,
                    limit_bytes: 42_949_672_960.0,
                    peak_bytes: 21_474_836_480.0,
                    system_cache_bytes: 3_221_225_472.0,
                    usage_percent: 40.0,
                }),
            },
            gpu: Some(GpuTelemetry {
                name: "NVIDIA GeForce RTX 4080".to_string(),
                source: GpuSource::Nvml,
                asleep: false,
                usage_percent: 30.0.into(),
                memory_total_bytes: Some(17_179_869_184.0),
                memory_used_bytes: Some(4_294_967_296.0),
                temperature_c: Some(54.0),
                hotspot_temperature_c: Some(64.0),
                fan_speed_percent: Some(38.0),
                power_watts: Some(110.0),
                core_clock_mhz: Some(2500),
                memory_clock_mhz: Some(11200),
            }),
            sensor_status: SensorStatus::Running {
                provider: SensorProviderKind::Hwinfo,
                detail: "Connected".to_string(),
            },
            uptime_seconds: 3600.0,
            timestamp_ms,
        }
    }

    fn disabled_fps() -> FpsSnapshot {
        FpsSnapshot {
            enabled: false,
            status: FpsState::Disabled,
            provider: FpsProviderKind::None,
            presentmon_available: true,
            sample: None,
        }
    }

    fn running_fps(fps: f32, low_1pct: Option<f32>, timestamp_ms: f64) -> FpsSnapshot {
        FpsSnapshot {
            enabled: true,
            status: FpsState::Running,
            provider: FpsProviderKind::Presentmon,
            presentmon_available: true,
            sample: Some(FpsSample {
                process_name: "game.exe".to_string(),
                process_id: 4242,
                fps,
                frame_time_ms: if fps > 0.0 { 1000.0 / fps } else { 0.0 },
                fps_1_percent_low: low_1pct,
                fps_01_percent_low: low_1pct.map(|v| (v * 0.8).max(1.0)),
                timestamp_ms,
            }),
        }
    }

    fn sample_consumers(captured_at_ms: f64) -> MonitorTopConsumers {
        MonitorTopConsumers {
            cpu_ready: true,
            top_cpu: vec![
                TopConsumerEntry {
                    pid: 1001,
                    name: "rustc.exe".to_string(),
                    process_count: 4,
                    cpu_usage_percent: 62.5,
                    memory_bytes: 2_147_483_648.0,
                },
                TopConsumerEntry {
                    pid: 1002,
                    name: "link.exe".to_string(),
                    process_count: 1,
                    cpu_usage_percent: 24.0,
                    memory_bytes: 1_073_741_824.0,
                },
                TopConsumerEntry {
                    pid: 1003,
                    name: "Code.exe".to_string(),
                    process_count: 12,
                    cpu_usage_percent: 5.5,
                    memory_bytes: 3_221_225_472.0,
                },
            ],
            top_memory: vec![
                TopConsumerEntry {
                    pid: 2001,
                    name: "vmmemWSL".to_string(),
                    process_count: 1,
                    cpu_usage_percent: 8.0,
                    memory_bytes: 12_884_901_888.0,
                },
                TopConsumerEntry {
                    pid: 1003,
                    name: "Code.exe".to_string(),
                    process_count: 12,
                    cpu_usage_percent: 5.5,
                    memory_bytes: 3_221_225_472.0,
                },
                TopConsumerEntry {
                    pid: 1001,
                    name: "rustc.exe".to_string(),
                    process_count: 4,
                    cpu_usage_percent: 62.5,
                    memory_bytes: 2_147_483_648.0,
                },
            ],
            captured_at_ms,
        }
    }

    fn sample_system_info() -> SystemHardwareInfo {
        SystemHardwareInfo {
            cpu_name: "AMD Ryzen 7 7800X3D".to_string(),
            cpu_cores: 8,
            cpu_threads: 16,
            ram_total_bytes: 34_359_738_368.0,
            gpu_name: Some("NVIDIA GeForce RTX 4080".to_string()),
            gpu_vram_total_bytes: Some(17_179_869_184.0),
            os_name: "Windows 11".to_string(),
            os_version: "24H2".to_string(),
            hostname: "WORKSTATION".to_string(),
            uptime_seconds: 3600.0,
        }
    }

    #[test]
    fn calm_ticks_never_arm_or_request_culprit_sampling() {
        let mut recorder = FlightRecorder::new();
        let fps = disabled_fps();
        for i in 0..5 {
            let tick = calm_tick(1_765_200_000_000.0 + i as f64 * 1000.0);
            assert_eq!(recorder.evaluate_tick(&tick, &fps), EvaluationAction::None);
        }
        assert!(recorder.incidents().is_empty());
    }

    #[test]
    fn two_tick_hysteresis_arms_on_tick_one_and_confirms_on_tick_two() {
        let mut recorder = FlightRecorder::new();
        let fps = disabled_fps();
        let base_ts = 1_765_200_000_000.0;
        let t0 = Instant::now();

        let mut tick1 = calm_tick(base_ts);
        tick1.ram.commit.as_mut().unwrap().usage_percent = 91.0;
        assert_eq!(
            recorder.evaluate_tick_at(&tick1, &fps, t0),
            EvaluationAction::PrimeCulprits
        );
        assert!(recorder.incidents().is_empty());

        let mut tick2 = calm_tick(base_ts + 1000.0);
        tick2.ram.commit.as_mut().unwrap().usage_percent = 91.5;
        let action2 = recorder.evaluate_tick_at(&tick2, &fps, t0 + Duration::from_secs(1));
        let EvaluationAction::Record {
            triggers,
            reset_baseline_after,
        } = action2
        else {
            panic!("expected Record on tick 2, got {action2:?}");
        };
        assert!(reset_baseline_after);
        assert_eq!(triggers.len(), 1);
        assert_eq!(triggers[0].kind, FlightIncidentKind::CommitPressure);
        assert_eq!(triggers[0].severity, FlightIncidentSeverity::Warning);

        let consumers = sample_consumers(base_ts + 1000.0);
        assert!(recorder.record_confirmed(&tick2, &fps, triggers, Some(&consumers)));
        assert_eq!(recorder.incidents().len(), 1);
        assert_eq!(recorder.incidents()[0].top_memory.len(), 3);

        // Tick 3 within 30 s cooldown must not re-arm or re-record.
        let mut tick3 = calm_tick(base_ts + 15_000.0);
        tick3.ram.commit.as_mut().unwrap().usage_percent = 96.0;
        assert_eq!(
            recorder.evaluate_tick_at(&tick3, &fps, t0 + Duration::from_secs(15)),
            EvaluationAction::None
        );

        // After 30 s cooldown expires monotonically, it can arm again.
        let mut tick4 =
            calm_tick(base_ts + 1000.0 + INCIDENT_COOLDOWN.as_secs_f64() * 1000.0 + 1.0);
        tick4.ram.commit.as_mut().unwrap().usage_percent = 96.0;
        assert_eq!(
            recorder.evaluate_tick_at(
                &tick4,
                &fps,
                t0 + Duration::from_secs(1) + INCIDENT_COOLDOWN + Duration::from_millis(1)
            ),
            EvaluationAction::PrimeCulprits
        );
    }

    #[test]
    fn cooldown_uses_monotonic_clock_and_ignores_wall_clock_jumps() {
        let mut recorder = FlightRecorder::new();
        let fps = disabled_fps();
        let base_ts = 1_765_200_000_000.0;
        let t0 = Instant::now();

        let mut t1 = calm_tick(base_ts);
        t1.cpu.usage_percent = 96.0;
        assert_eq!(
            recorder.evaluate_tick_at(&t1, &fps, t0),
            EvaluationAction::PrimeCulprits
        );

        let mut t2 = calm_tick(base_ts + 1000.0);
        t2.cpu.usage_percent = 96.5;
        let EvaluationAction::Record { triggers, .. } =
            recorder.evaluate_tick_at(&t2, &fps, t0 + Duration::from_secs(1))
        else {
            panic!("expected Record on tick 2");
        };
        assert!(recorder.record_confirmed(&t2, &fps, triggers, None));

        // NTP wall-clock jump backward by 1 hour must NOT bypass cooldown.
        let mut backward = calm_tick(base_ts - 3_600_000.0);
        backward.cpu.usage_percent = 98.0;
        assert_eq!(
            recorder.evaluate_tick_at(&backward, &fps, t0 + Duration::from_secs(5)),
            EvaluationAction::None
        );

        // NTP wall-clock jump forward by 1 hour must NOT shorten cooldown.
        let mut forward = calm_tick(base_ts + 3_600_000.0);
        forward.cpu.usage_percent = 98.0;
        assert_eq!(
            recorder.evaluate_tick_at(&forward, &fps, t0 + Duration::from_secs(10)),
            EvaluationAction::None
        );

        // Once monotonic cooldown elapses, arming works even if wall-clock stays behind.
        let mut after_cooldown = calm_tick(base_ts - 3_600_000.0);
        after_cooldown.cpu.usage_percent = 98.0;
        assert_eq!(
            recorder.evaluate_tick_at(
                &after_cooldown,
                &fps,
                t0 + Duration::from_secs(1) + INCIDENT_COOLDOWN
            ),
            EvaluationAction::PrimeCulprits
        );
    }

    #[test]
    fn arming_expires_across_sleep_gap_and_refreshes_culprit_baseline() {
        let fps = disabled_fps();
        let base_ts = 1_765_200_000_000.0;
        let t0 = Instant::now();

        // 1. Pre-sleep spike followed by post-wake spike (> ARMING_MAX_GAP) must NOT confirm;
        //    it must expire the stale arming and re-prime culprits before confirming on Tick 3.
        {
            let mut recorder = FlightRecorder::new();
            let mut pre_sleep = calm_tick(base_ts);
            pre_sleep.cpu.usage_percent = 95.0;
            assert_eq!(
                recorder.evaluate_tick_at(&pre_sleep, &fps, t0),
                EvaluationAction::PrimeCulprits
            );

            let wake_time = t0 + ARMING_MAX_GAP + Duration::from_millis(1);
            let mut post_wake = calm_tick(base_ts + 7_200_000.0);
            post_wake.cpu.usage_percent = 96.0;
            assert_eq!(
                recorder.evaluate_tick_at(&post_wake, &fps, wake_time),
                EvaluationAction::PrimeCulprits
            );

            let mut follow_up = calm_tick(base_ts + 7_201_000.0);
            follow_up.cpu.usage_percent = 96.5;
            assert!(matches!(
                recorder.evaluate_tick_at(&follow_up, &fps, wake_time + Duration::from_secs(1)),
                EvaluationAction::Record { .. }
            ));
        }

        // 2. Pre-sleep spike followed by calm post-wake tick resets the stale culprit baseline.
        {
            let mut recorder = FlightRecorder::new();
            let mut pre_sleep = calm_tick(base_ts);
            pre_sleep.cpu.usage_percent = 95.0;
            assert_eq!(
                recorder.evaluate_tick_at(&pre_sleep, &fps, t0),
                EvaluationAction::PrimeCulprits
            );

            let wake_time = t0 + Duration::from_secs(3_600);
            assert_eq!(
                recorder.evaluate_tick_at(&calm_tick(base_ts + 3_600_000.0), &fps, wake_time),
                EvaluationAction::ResetCulpritBaseline
            );
            assert_eq!(
                recorder.evaluate_tick_at(
                    &calm_tick(base_ts + 3_601_000.0),
                    &fps,
                    wake_time + Duration::from_secs(1)
                ),
                EvaluationAction::None
            );
        }

        // 3. Pre-sleep spike on kind A followed by post-wake spike on kind B must also re-prime.
        {
            let mut recorder = FlightRecorder::new();
            let mut pre_sleep = calm_tick(base_ts);
            pre_sleep.cpu.usage_percent = 95.0;
            assert_eq!(
                recorder.evaluate_tick_at(&pre_sleep, &fps, t0),
                EvaluationAction::PrimeCulprits
            );

            let wake_time = t0 + Duration::from_secs(3_600);
            let mut other_kind = calm_tick(base_ts + 3_600_000.0);
            other_kind.ram.commit.as_mut().unwrap().usage_percent = 93.0;
            assert_eq!(
                recorder.evaluate_tick_at(&other_kind, &fps, wake_time),
                EvaluationAction::PrimeCulprits
            );
        }

        // 4. Tray backoff ticks within ARMING_MAX_GAP (including exact boundary) still confirm.
        {
            let mut recorder = FlightRecorder::new();
            let mut t1 = calm_tick(base_ts);
            t1.cpu.usage_percent = 95.0;
            assert_eq!(
                recorder.evaluate_tick_at(&t1, &fps, t0),
                EvaluationAction::PrimeCulprits
            );

            let mut t2 = calm_tick(base_ts + 15_000.0);
            t2.cpu.usage_percent = 95.5;
            assert!(matches!(
                recorder.evaluate_tick_at(&t2, &fps, t0 + ARMING_MAX_GAP),
                EvaluationAction::Record { .. }
            ));
        }
    }

    #[test]
    fn single_spike_tick_that_recovers_resets_culprit_baseline() {
        let mut recorder = FlightRecorder::new();
        let fps = disabled_fps();
        let base_ts = 1_765_200_000_000.0;

        let mut spike = calm_tick(base_ts);
        spike.cpu.usage_percent = 94.0;
        assert_eq!(
            recorder.evaluate_tick(&spike, &fps),
            EvaluationAction::PrimeCulprits
        );

        let recovered = calm_tick(base_ts + 1000.0);
        assert_eq!(
            recorder.evaluate_tick(&recovered, &fps),
            EvaluationAction::ResetCulpritBaseline
        );
        assert!(recorder.incidents().is_empty());

        // Subsequent calm tick is a no-op.
        let calm2 = calm_tick(base_ts + 2000.0);
        assert_eq!(recorder.evaluate_tick(&calm2, &fps), EvaluationAction::None);
    }

    #[test]
    fn evaluates_all_four_trigger_thresholds_and_severity_splits() {
        let fps_off = disabled_fps();
        let base_ts = 1_765_200_000_000.0;

        // 1. CommitPressure: 90..95 Warning, >= 95 Critical
        {
            let mut r = FlightRecorder::new();
            let mut t1 = calm_tick(base_ts);
            t1.ram.commit.as_mut().unwrap().usage_percent = 95.0;
            assert_eq!(
                r.evaluate_tick(&t1, &fps_off),
                EvaluationAction::PrimeCulprits
            );
            let mut t2 = calm_tick(base_ts + 1000.0);
            t2.ram.commit.as_mut().unwrap().usage_percent = 95.2;
            match r.evaluate_tick(&t2, &fps_off) {
                EvaluationAction::Record { triggers, .. } => {
                    assert_eq!(triggers[0].kind, FlightIncidentKind::CommitPressure);
                    assert_eq!(triggers[0].severity, FlightIncidentSeverity::Critical);
                }
                other => panic!("expected CommitPressure Critical, got {other:?}"),
            }
        }

        // 2. CpuSpike: 92..97 Warning, >= 97 Critical
        {
            let mut r = FlightRecorder::new();
            let mut t1 = calm_tick(base_ts);
            t1.cpu.usage_percent = 92.0;
            assert_eq!(
                r.evaluate_tick(&t1, &fps_off),
                EvaluationAction::PrimeCulprits
            );
            let mut t2 = calm_tick(base_ts + 1000.0);
            t2.cpu.usage_percent = 97.5;
            match r.evaluate_tick(&t2, &fps_off) {
                EvaluationAction::Record { triggers, .. } => {
                    assert_eq!(triggers[0].kind, FlightIncidentKind::CpuSpike);
                    assert_eq!(triggers[0].severity, FlightIncidentSeverity::Critical);
                }
                other => panic!("expected CpuSpike Critical, got {other:?}"),
            }
        }

        // 3. ThermalThrottle: ignores CPU temp when temperature_source == None; triggers on CPU >= 92 or GPU >= 88
        {
            let mut r = FlightRecorder::new();
            let mut ignored = calm_tick(base_ts);
            ignored.cpu.temperature_c = Some(99.0);
            ignored.cpu.temperature_source = TemperatureSource::None;
            assert_eq!(r.evaluate_tick(&ignored, &fps_off), EvaluationAction::None);

            let mut gpu_warm1 = calm_tick(base_ts + 1000.0);
            gpu_warm1.gpu.as_mut().unwrap().temperature_c = Some(88.5);
            assert_eq!(
                r.evaluate_tick(&gpu_warm1, &fps_off),
                EvaluationAction::PrimeCulprits
            );
            let mut gpu_warm2 = calm_tick(base_ts + 2000.0);
            gpu_warm2.gpu.as_mut().unwrap().temperature_c = Some(93.5);
            match r.evaluate_tick(&gpu_warm2, &fps_off) {
                EvaluationAction::Record { triggers, .. } => {
                    assert_eq!(triggers[0].kind, FlightIncidentKind::ThermalThrottle);
                    assert_eq!(triggers[0].severity, FlightIncidentSeverity::Critical);
                }
                other => panic!("expected ThermalThrottle Critical, got {other:?}"),
            }
        }

        // 4. FpsCollapse: fps >= 20, 1% Low < 0.5 * fps, 1% Low < 45; Warning >= 25, Critical < 25
        {
            let mut r = FlightRecorder::new();
            // Smooth high FPS (120 / 50 -> 50 >= 45) must NOT trigger.
            let t0 = calm_tick(base_ts);
            let smooth = running_fps(120.0, Some(50.0), base_ts);
            assert_eq!(r.evaluate_tick(&t0, &smooth), EvaluationAction::None);

            // Too-low avg FPS (18 / 8) must NOT trigger (< 20 FPS).
            let low_fps = running_fps(18.0, Some(8.0), base_ts + 1000.0);
            assert_eq!(
                r.evaluate_tick(&calm_tick(base_ts + 1000.0), &low_fps),
                EvaluationAction::None
            );

            // Stutter Warning: 90 FPS with 30 FPS 1% Low (< 45 and < 45).
            let warn_fps = running_fps(90.0, Some(30.0), base_ts + 2000.0);
            assert_eq!(
                r.evaluate_tick(&calm_tick(base_ts + 2000.0), &warn_fps),
                EvaluationAction::PrimeCulprits
            );
            // Escalates to Critical on tick 2: 90 FPS with 22 FPS 1% Low (< 25).
            let crit_fps = running_fps(90.0, Some(22.0), base_ts + 3000.0);
            match r.evaluate_tick(&calm_tick(base_ts + 3000.0), &crit_fps) {
                EvaluationAction::Record { triggers, .. } => {
                    assert_eq!(triggers[0].kind, FlightIncidentKind::FpsCollapse);
                    assert_eq!(triggers[0].severity, FlightIncidentSeverity::Critical);
                }
                other => panic!("expected FpsCollapse Critical, got {other:?}"),
            }
        }
    }

    #[test]
    fn multiple_triggers_confirm_together_and_survive_missing_culprits() {
        let mut recorder = FlightRecorder::new();
        let fps = disabled_fps();
        let base_ts = 1_765_200_000_000.0;

        let mut t1 = calm_tick(base_ts);
        t1.ram.commit.as_mut().unwrap().usage_percent = 92.0;
        t1.cpu.usage_percent = 95.0;
        assert_eq!(
            recorder.evaluate_tick(&t1, &fps),
            EvaluationAction::PrimeCulprits
        );

        let mut t2 = calm_tick(base_ts + 1000.0);
        t2.ram.commit.as_mut().unwrap().usage_percent = 93.0;
        t2.cpu.usage_percent = 96.0;
        let EvaluationAction::Record { triggers, .. } = recorder.evaluate_tick(&t2, &fps) else {
            panic!("expected simultaneous Record for CommitPressure + CpuSpike");
        };
        assert_eq!(triggers.len(), 2);

        // Even when process usage sampling fails (None), both capsules must be recorded cleanly.
        assert!(recorder.record_confirmed(&t2, &fps, triggers, None));
        let recorded = recorder.incidents();
        assert_eq!(recorded.len(), 2);
        assert!(recorded.iter().all(|inc| inc.top_cpu.is_empty()));
        assert!(recorded.iter().all(|inc| inc.top_memory.is_empty()));
    }

    #[test]
    fn ring_buffer_caps_at_16_newest_first_and_stays_under_256kb() {
        let mut recorder = FlightRecorder::new();
        let fps = disabled_fps();
        let mut ts = 1_765_200_000_000.0;
        let mut now = Instant::now();

        for _ in 0..25 {
            let mut t1 = calm_tick(ts);
            t1.cpu.usage_percent = 98.0;
            assert_eq!(
                recorder.evaluate_tick_at(&t1, &fps, now),
                EvaluationAction::PrimeCulprits
            );
            ts += 1000.0;
            now += Duration::from_secs(1);

            let mut t2 = calm_tick(ts);
            t2.cpu.usage_percent = 98.5;
            let EvaluationAction::Record { triggers, .. } =
                recorder.evaluate_tick_at(&t2, &fps, now)
            else {
                panic!("expected Record");
            };
            let consumers = sample_consumers(ts);
            assert!(recorder.record_confirmed(&t2, &fps, triggers, Some(&consumers)));
            ts += INCIDENT_COOLDOWN.as_secs_f64() * 1000.0 + 1000.0;
            now += INCIDENT_COOLDOWN + Duration::from_secs(1);
        }

        let incidents = recorder.incidents();
        assert_eq!(incidents.len(), MAX_INCIDENTS);
        // Strictly descending IDs (newest-first): 25, 24, ..., 10.
        assert_eq!(incidents.first().unwrap().id, 25);
        assert_eq!(incidents.last().unwrap().id, 10);
        for pair in incidents.windows(2) {
            assert!(pair[0].id > pair[1].id);
        }

        let serialized = serde_json::to_vec(&incidents).unwrap();
        assert!(
            serialized.len() < 262_144,
            "16 incidents must stay strictly under 256 KB, got {} bytes",
            serialized.len()
        );
    }

    #[test]
    fn clear_preserves_cooldowns_while_reset_all_clears_everything() {
        let mut recorder = FlightRecorder::new();
        let fps = disabled_fps();
        let base_ts = 1_765_200_000_000.0;

        let mut t1 = calm_tick(base_ts);
        t1.cpu.usage_percent = 95.0;
        assert_eq!(
            recorder.evaluate_tick(&t1, &fps),
            EvaluationAction::PrimeCulprits
        );
        let mut t2 = calm_tick(base_ts + 1000.0);
        t2.cpu.usage_percent = 96.0;
        let EvaluationAction::Record { triggers, .. } = recorder.evaluate_tick(&t2, &fps) else {
            panic!("expected Record");
        };
        assert!(recorder.record_confirmed(&t2, &fps, triggers, None));
        assert_eq!(recorder.incidents().len(), 1);

        // Clear empties ring buffer but preserves cooldown within 30s.
        assert!(recorder.clear_incidents());
        assert!(!recorder.clear_incidents());
        assert!(recorder.incidents().is_empty());

        let mut t3 = calm_tick(base_ts + 5000.0);
        t3.cpu.usage_percent = 96.0;
        assert_eq!(recorder.evaluate_tick(&t3, &fps), EvaluationAction::None);

        // reset_all wipes cooldowns so a spike can arm immediately after restart.
        recorder.reset_all();
        assert_eq!(
            recorder.evaluate_tick(&t3, &fps),
            EvaluationAction::PrimeCulprits
        );
    }

    #[test]
    fn select_incidents_handles_single_session_and_missing_errors() {
        let mut recorder = FlightRecorder::new();
        let fps = disabled_fps();

        let empty_err = recorder.select_incidents(None).unwrap_err();
        assert_eq!(empty_err.code, ErrorCode::InvalidInput);

        let base_ts = 1_765_200_000_000.0;
        let mut t1 = calm_tick(base_ts);
        t1.cpu.usage_percent = 95.0;
        let _ = recorder.evaluate_tick(&t1, &fps);
        let mut t2 = calm_tick(base_ts + 1000.0);
        t2.cpu.usage_percent = 95.0;
        let EvaluationAction::Record { triggers, .. } = recorder.evaluate_tick(&t2, &fps) else {
            panic!("expected Record");
        };
        recorder.record_confirmed(&t2, &fps, triggers, None);

        let all = recorder.select_incidents(None).unwrap();
        assert_eq!(all.len(), 1);
        let one = recorder.select_incidents(Some(all[0].id)).unwrap();
        assert_eq!(one, all);
        let missing = recorder.select_incidents(Some(999)).unwrap_err();
        assert_eq!(missing.code, ErrorCode::InvalidInput);
    }

    #[test]
    fn render_markdown_and_json_are_deterministic_and_jargon_free() {
        let mut recorder = FlightRecorder::new();
        let fps = disabled_fps();
        let base_ts = 1_765_200_000_000.0;

        let mut t1 = calm_tick(base_ts);
        t1.ram.commit.as_mut().unwrap().usage_percent = 96.2;
        let _ = recorder.evaluate_tick(&t1, &fps);
        let mut t2 = calm_tick(base_ts + 1000.0);
        t2.ram.commit.as_mut().unwrap().usage_percent = 96.4;
        let EvaluationAction::Record { triggers, .. } = recorder.evaluate_tick(&t2, &fps) else {
            panic!("expected Record");
        };
        let consumers = sample_consumers(base_ts + 1000.0);
        recorder.record_confirmed(&t2, &fps, triggers, Some(&consumers));

        let incidents = recorder.incidents();
        let sys_info = sample_system_info();

        let md1 = render_incidents_markdown(&incidents, Some(&sys_info));
        let md2 = render_incidents_markdown(&incidents, Some(&sys_info));
        assert_eq!(md1, md2);

        let md_lines: Vec<&str> = md1.lines().collect();
        for expected_line in [
            "# Caliber Flight Recorder Report",
            "## System Hardware",
            "- **Host:** WORKSTATION",
            "- **OS:** Windows 11 24H2",
            "- **CPU:** AMD Ryzen 7 7800X3D (8 cores / 16 threads)",
            "- **Physical RAM:** 32.0 GB",
            "- **GPU:** NVIDIA GeForce RTX 4080 (16.0 GB VRAM)",
            "## Captured Incidents (1)",
            "- **Trigger:** Commit 96%",
            "#### Top CPU Processes",
            "| Process | PID | Instances | CPU | Memory |",
            "| rustc.exe | 1001 | 4 | 62.5% | 2.00 GB |",
            "#### Top Memory Processes",
            "| Process | PID | Instances | Memory | CPU |",
            "| vmmemWSL | 2001 | 1 | 12.00 GB | 8.0% |",
        ] {
            assert!(
                md_lines.contains(&expected_line),
                "expected exact Markdown line `{expected_line}` in:\n{md1}"
            );
        }
        assert!(
            md_lines
                .iter()
                .any(|line| line.starts_with("### #1 — ") && line.ends_with(" (Critical)")),
            "expected critical incident #1 heading in:\n{md1}"
        );
        for forbidden in [
            "K32GetPerformanceInfo",
            "PERFORMANCE_INFORMATION",
            "SetProcessInformation",
            "IFileSaveDialog",
            "CommitTotal",
        ] {
            assert!(
                !md1.contains(forbidden),
                "Markdown report must not contain Win32 jargon {forbidden}:\n{md1}"
            );
        }

        let json_str = render_incidents_json(&incidents, Some(&sys_info)).unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&json_str).unwrap();
        assert_eq!(parsed["schemaVersion"], serde_json::json!(1));
        assert!(
            parsed["exportedAt"]
                .as_str()
                .is_some_and(|ts| ts.parse::<Timestamp>().is_ok())
        );
        assert_eq!(
            parsed["systemInfo"],
            serde_json::json!({
                "cpuName": "AMD Ryzen 7 7800X3D",
                "cpuCores": 8,
                "cpuThreads": 16,
                "ramTotalBytes": 34_359_738_368.0,
                "gpuName": "NVIDIA GeForce RTX 4080",
                "gpuVramTotalBytes": 17_179_869_184.0,
                "osName": "Windows 11",
                "osVersion": "24H2",
                "hostname": "WORKSTATION",
                "uptimeSeconds": 3600.0,
            })
        );
        let incident_arr = parsed["incidents"].as_array().unwrap();
        assert_eq!(incident_arr.len(), 1);
        assert_eq!(incident_arr[0]["id"], serde_json::json!(1));
        assert_eq!(
            incident_arr[0]["kind"],
            serde_json::json!("commit_pressure")
        );
        assert_eq!(incident_arr[0]["severity"], serde_json::json!("critical"));
        assert_eq!(
            incident_arr[0]["triggerValueLabel"],
            serde_json::json!("Commit 96%")
        );
        assert_eq!(
            incident_arr[0]["topCpu"][0]["name"],
            serde_json::json!("rustc.exe")
        );
        assert_eq!(
            incident_arr[0]["topMemory"][0]["name"],
            serde_json::json!("vmmemWSL")
        );
    }
}
