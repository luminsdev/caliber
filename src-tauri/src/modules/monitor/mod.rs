pub(crate) mod collector;
pub(crate) mod culprits;
pub(crate) mod flight_recorder;
pub(crate) mod fps;
pub(crate) mod prometheus;
pub(crate) mod sensors;
pub mod types;

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, RwLock, RwLockReadGuard, RwLockWriteGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::core::atomic_io::atomic_write_str;
use crate::core::audit::{AuditEntry, AuditOutcome};
use crate::core::config::MonitorConfig;
use crate::core::error::{AppError, ErrorCode};
use crate::core::event_bus::{CoreEvent, EventBus};
use crate::core::module::{Module, ModuleContext, ModuleHealth, ModuleId, ModuleLifecycle};
use crate::core::platform::file_dialog::{default_report_filename, pick_save_path_dialog};
use crate::core::platform::monitor::{ProcessUsageReader, Win32ProcessUsageReader};
use crate::core::stoppable_thread::{StopSignal, StoppableThread};
use crate::modules::monitor::collector::HardwareCollector;
use crate::modules::monitor::culprits::rollup_top_consumers;
use crate::modules::monitor::flight_recorder::{
    EvaluationAction, FlightRecorder, render_incidents_json, render_incidents_markdown,
};
use crate::modules::monitor::fps::FpsEngine;
use crate::modules::monitor::prometheus::{PrometheusCache, PrometheusServer};
use crate::modules::monitor::sensors::{SensorChain, apply_sensor_bundle};
use crate::modules::monitor::types::{
    FlightIncident, FpsSnapshot, FpsState, GpuSource, IncidentExportFormat, MonitorSnapshot,
    MonitorTelemetryTick, MonitorTopConsumers, PrometheusStatus, SensorStatus, SystemHardwareInfo,
    TelemetryHistoryPoint,
};

const SAMPLER_THREAD_NAME: &str = "caliber-monitor-sampler";
const CPU_PRIME_DELAY: Duration = Duration::from_millis(200);
const TRAY_IDLE_BACKOFF_MS: u64 = 5_000;
const TELEMETRY_HISTORY_CAPACITY: usize = 120;

fn push_history_point(
    history: &RwLock<VecDeque<TelemetryHistoryPoint>>,
    point: TelemetryHistoryPoint,
) {
    let mut guard = history.write().unwrap_or_else(|p| p.into_inner());
    while guard.len() >= TELEMETRY_HISTORY_CAPACITY {
        guard.pop_front();
    }
    guard.push_back(point);
}

fn now_unix_ms() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64() * 1000.0)
        .unwrap_or(0.0)
}

/// Evaluates one telemetry tick against the Flight Recorder state machine while
/// executing all `ProcessUsageReader` I/O strictly outside the `FlightRecorder` mutex.
pub(crate) fn process_flight_recorder_tick(
    recorder: &Mutex<FlightRecorder>,
    flight_usage_reader: &dyn ProcessUsageReader,
    tick: &MonitorTelemetryTick,
    fps: &FpsSnapshot,
) -> bool {
    let action = {
        let mut guard = recorder.lock().unwrap_or_else(|p| p.into_inner());
        guard.evaluate_tick(tick, fps)
    };

    match action {
        EvaluationAction::None => false,
        EvaluationAction::PrimeCulprits => {
            let _ = flight_usage_reader.sample_usage();
            false
        }
        EvaluationAction::ResetCulpritBaseline => {
            flight_usage_reader.reset();
            false
        }
        EvaluationAction::Record {
            triggers,
            reset_baseline_after,
        } => {
            let consumers = flight_usage_reader
                .sample_usage()
                .ok()
                .map(|batch| rollup_top_consumers(&batch, tick.timestamp_ms));
            if reset_baseline_after {
                flight_usage_reader.reset();
            }
            let mut guard = recorder.lock().unwrap_or_else(|p| p.into_inner());
            guard.record_confirmed(tick, fps, triggers, consumers.as_ref())
        }
    }
}

/// Computes `ModuleHealth` for Monitor following the Spec 5.4.8 priority order:
/// Stopped -> Disabled
/// Active + PrometheusStatus::Error -> Degraded
/// Active + FpsState::{PermissionRequired, Unavailable, Error} -> Degraded
/// Active + SensorStatus::Error -> Degraded
/// Otherwise (including SensorStatus::Degraded and missing GPU) -> Running.
pub(crate) fn compute_monitor_health(
    active: bool,
    prometheus: &PrometheusStatus,
    fps: &FpsState,
    sensor: &SensorStatus,
) -> ModuleHealth {
    if !active {
        return ModuleHealth::Disabled;
    }

    if let PrometheusStatus::Error { message, .. } = prometheus {
        return ModuleHealth::Degraded {
            reason: message.clone(),
        };
    }

    match fps {
        FpsState::PermissionRequired { reason } | FpsState::Unavailable { reason } => {
            return ModuleHealth::Degraded {
                reason: reason.clone(),
            };
        }
        FpsState::Error { message } => {
            return ModuleHealth::Degraded {
                reason: message.clone(),
            };
        }
        FpsState::Disabled
        | FpsState::WaitingForGame
        | FpsState::Running
        | FpsState::IdlePaused { .. } => {}
    }

    if let SensorStatus::Error { message } = sensor {
        return ModuleHealth::Degraded {
            reason: message.clone(),
        };
    }

    ModuleHealth::Running
}

struct SamplerWakeState {
    stopped: bool,
    generation: u64,
}

struct SamplerWake {
    state: Mutex<SamplerWakeState>,
    cvar: Condvar,
}

impl SamplerWake {
    fn new() -> Self {
        Self {
            state: Mutex::new(SamplerWakeState {
                stopped: false,
                generation: 0,
            }),
            cvar: Condvar::new(),
        }
    }

    fn current_generation(&self) -> u64 {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .generation
    }

    fn is_stopped(&self) -> bool {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .stopped
    }

    fn notify(&self) {
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.generation = guard.generation.wrapping_add(1);
        self.cvar.notify_all();
    }

    fn stop(&self) {
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.stopped = true;
        self.cvar.notify_all();
    }

    fn wait_timeout(&self, stop_signal: &StopSignal, last_gen: u64, dur: Duration) -> (bool, u64) {
        let Some(deadline) = Instant::now().checked_add(dur) else {
            let guard = self
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            return (guard.stopped || stop_signal.is_stopped(), guard.generation);
        };

        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        loop {
            if guard.stopped || stop_signal.is_stopped() {
                return (true, guard.generation);
            }
            if guard.generation != last_gen {
                return (false, guard.generation);
            }
            let now = Instant::now();
            if now >= deadline {
                return (false, guard.generation);
            }
            let remaining = deadline.saturating_duration_since(now);
            let (next_guard, _) = self
                .cvar
                .wait_timeout(guard, remaining)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            guard = next_guard;
        }
    }
}

struct SamplerActiveGuard {
    flag: Arc<AtomicBool>,
}

impl Drop for SamplerActiveGuard {
    fn drop(&mut self) {
        self.flag.store(false, Ordering::SeqCst);
    }
}

struct HealthTracker {
    active_flag: Arc<AtomicBool>,
    prometheus_status: Arc<RwLock<PrometheusStatus>>,
    cached_tick: Arc<RwLock<Option<MonitorTelemetryTick>>>,
    last_health: Arc<Mutex<ModuleHealth>>,
}

impl HealthTracker {
    fn update_and_emit(&self, fps_state: &FpsState, event_bus: &EventBus) {
        if !self.active_flag.load(Ordering::Acquire) {
            return;
        }
        let prom = self
            .prometheus_status
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone();
        let sensor = self
            .cached_tick
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .as_ref()
            .map(|t| t.sensor_status.clone())
            .unwrap_or(SensorStatus::Disabled);
        let next = compute_monitor_health(true, &prom, fps_state, &sensor);

        let changed = {
            let mut last = self.last_health.lock().unwrap_or_else(|p| p.into_inner());
            if *last != next {
                *last = next.clone();
                true
            } else {
                false
            }
        };

        if changed {
            event_bus.publish(CoreEvent::ModuleHealthChanged {
                module: ModuleId::Monitor,
                health: next,
            });
        }
    }
}

enum FpsToggleOutcome {
    Updated {
        ctx: ModuleContext,
        snapshot: FpsSnapshot,
        changed_health: Option<ModuleHealth>,
    },
    DisabledAfterPersist(AppError),
    Failed {
        err: AppError,
    },
}

/// Hardware telemetry, read-only sensors, native FPS tracking, and localhost Prometheus exporter.
///
/// Lock hierarchy (strictly acyclic with `AppRuntime` and `ModuleRegistry`):
/// `hotkey_update_lock` -> `config_write_lock` -> `ModuleRegistry.transition_lock`
/// -> `MonitorModule.config_update_lock` -> `MonitorModule.op_gate`
/// -> `{inner RwLocks/Mutexes}` -> `AuditLog` / `EventBus`.
///
/// Invariants:
/// - `MonitorModule::stop()` acquires `op_gate.write()` ONLY (never `config_update_lock`).
/// - Background workers (sampler, FPS engine, Prometheus server) ONLY acquire leaf locks
///   and publish to `EventBus` — never `op_gate` or `config_update_lock`.
/// - No lock is ever held across OS polling, SHM reads, process spawns, HTTP I/O, or sleeps.
pub struct MonitorModule {
    lifecycle: ModuleLifecycle,
    active_flag: Arc<AtomicBool>,
    config_update_lock: Mutex<()>,
    op_gate: RwLock<()>,
    config: Arc<RwLock<MonitorConfig>>,
    ui_consumers_visible: Arc<AtomicBool>,
    sampler_wake: RwLock<Option<Arc<SamplerWake>>>,
    sampler_thread: StoppableThread,
    sampler_active: Arc<AtomicBool>,
    cached_tick: Arc<RwLock<Option<MonitorTelemetryTick>>>,
    history: Arc<RwLock<VecDeque<TelemetryHistoryPoint>>>,
    system_info: Arc<RwLock<Option<SystemHardwareInfo>>>,
    prometheus_cache: Arc<PrometheusCache>,
    prometheus_server: Mutex<Option<PrometheusServer>>,
    prometheus_status: Arc<RwLock<PrometheusStatus>>,
    fps_engine: Arc<FpsEngine>,
    usage_reader: Arc<dyn ProcessUsageReader>,
    flight_recorder: Arc<Mutex<FlightRecorder>>,
    flight_usage_reader: Arc<dyn ProcessUsageReader>,
    last_health: Arc<Mutex<ModuleHealth>>,
}

impl MonitorModule {
    pub fn new() -> Self {
        Self::with_config(MonitorConfig::default())
    }

    pub fn with_config(config: MonitorConfig) -> Self {
        Self::with_config_and_fps_engine(config, Arc::new(FpsEngine::new()))
    }

    fn with_config_and_fps_engine(config: MonitorConfig, fps_engine: Arc<FpsEngine>) -> Self {
        Self::with_config_fps_and_usage_readers(
            config,
            fps_engine,
            Arc::new(Win32ProcessUsageReader::new()),
            Arc::new(Win32ProcessUsageReader::new()),
        )
    }

    #[cfg(test)]
    fn with_config_fps_and_usage_reader(
        config: MonitorConfig,
        fps_engine: Arc<FpsEngine>,
        usage_reader: Arc<dyn ProcessUsageReader>,
    ) -> Self {
        Self::with_config_fps_and_usage_readers(
            config,
            fps_engine,
            usage_reader,
            Arc::new(Win32ProcessUsageReader::new()),
        )
    }

    fn with_config_fps_and_usage_readers(
        config: MonitorConfig,
        fps_engine: Arc<FpsEngine>,
        usage_reader: Arc<dyn ProcessUsageReader>,
        flight_usage_reader: Arc<dyn ProcessUsageReader>,
    ) -> Self {
        let sanitized = config.sanitized();
        Self {
            lifecycle: ModuleLifecycle::new(),
            active_flag: Arc::new(AtomicBool::new(false)),
            config_update_lock: Mutex::new(()),
            op_gate: RwLock::new(()),
            config: Arc::new(RwLock::new(sanitized)),
            ui_consumers_visible: Arc::new(AtomicBool::new(false)),
            sampler_wake: RwLock::new(None),
            sampler_thread: StoppableThread::new(),
            sampler_active: Arc::new(AtomicBool::new(false)),
            cached_tick: Arc::new(RwLock::new(None)),
            history: Arc::new(RwLock::new(VecDeque::with_capacity(
                TELEMETRY_HISTORY_CAPACITY,
            ))),
            system_info: Arc::new(RwLock::new(None)),
            prometheus_cache: Arc::new(PrometheusCache::new()),
            prometheus_server: Mutex::new(None),
            prometheus_status: Arc::new(RwLock::new(PrometheusStatus::Disabled)),
            fps_engine,
            usage_reader,
            flight_recorder: Arc::new(Mutex::new(FlightRecorder::new())),
            flight_usage_reader,
            last_health: Arc::new(Mutex::new(ModuleHealth::Disabled)),
        }
    }

    fn read_op_gate(&self) -> RwLockReadGuard<'_, ()> {
        self.op_gate.read().unwrap_or_else(|poisoned| {
            tracing::error!("MonitorModule op_gate read lock poisoned; recovering");
            poisoned.into_inner()
        })
    }

    fn write_op_gate(&self) -> RwLockWriteGuard<'_, ()> {
        self.op_gate.write().unwrap_or_else(|poisoned| {
            tracing::error!("MonitorModule op_gate write lock poisoned; recovering");
            poisoned.into_inner()
        })
    }

    fn lock_config_update(&self) -> MutexGuard<'_, ()> {
        self.config_update_lock.lock().unwrap_or_else(|poisoned| {
            tracing::error!("MonitorModule config_update_lock poisoned; recovering");
            poisoned.into_inner()
        })
    }

    pub fn set_resource_dir(&self, dir: Option<PathBuf>) {
        let _op = self.read_op_gate();
        self.fps_engine.set_resource_dir(dir);
    }

    pub fn set_ui_consumers_visible(&self, visible: bool) {
        let prev = self.ui_consumers_visible.swap(visible, Ordering::AcqRel);
        if visible && !prev {
            self.wake_sampler();
        } else if !visible {
            // Release cached per-process CPU baselines immediately when Caliber hides to tray.
            self.usage_reader.reset();
        }
    }

    pub fn top_consumers(&self) -> Result<MonitorTopConsumers, AppError> {
        let _op = self.read_op_gate();
        let _ctx = self.lifecycle.ensure_active("Monitor")?;
        let batch = self.usage_reader.sample_usage()?;
        Ok(rollup_top_consumers(&batch, now_unix_ms()))
    }

    pub fn cached_tick(&self) -> Option<MonitorTelemetryTick> {
        if !self.active_flag.load(Ordering::Acquire) {
            return None;
        }
        self.cached_tick
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    pub fn cached_fps(&self) -> FpsSnapshot {
        self.fps_engine.snapshot()
    }

    pub fn has_nvml_gpu(&self) -> bool {
        self.cached_tick().is_some_and(|tick| {
            tick.gpu
                .as_ref()
                .is_some_and(|gpu| gpu.source == GpuSource::Nvml)
        })
    }

    pub fn is_presentmon_available(&self) -> bool {
        self.fps_engine.is_presentmon_available()
    }

    pub fn cached_incidents(&self) -> Vec<FlightIncident> {
        if !self.active_flag.load(Ordering::Acquire) {
            return Vec::new();
        }
        self.flight_recorder
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .incidents()
    }

    pub fn clear_incidents(&self) -> Result<(), AppError> {
        let (ctx, cleared) = {
            let _op = self.read_op_gate();
            let ctx = self.lifecycle.ensure_active("Monitor")?;
            let cleared = self
                .flight_recorder
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .clear_incidents();
            (ctx, cleared)
        };
        if cleared {
            ctx.event_bus.publish(CoreEvent::MonitorIncidentsUpdated);
        }
        Ok(())
    }

    pub fn render_incidents_report(
        &self,
        incident_id: Option<u32>,
        format: IncidentExportFormat,
    ) -> Result<String, AppError> {
        let (incidents, system_info) = {
            let _op = self.read_op_gate();
            let _ctx = self.lifecycle.ensure_active("Monitor")?;
            let incidents = self
                .flight_recorder
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .select_incidents(incident_id)?;
            let system_info = self
                .system_info
                .read()
                .unwrap_or_else(|p| p.into_inner())
                .clone();
            (incidents, system_info)
        };

        match format {
            IncidentExportFormat::Markdown => {
                Ok(render_incidents_markdown(&incidents, system_info.as_ref()))
            }
            IncidentExportFormat::Json => render_incidents_json(&incidents, system_info.as_ref()),
        }
    }

    pub fn save_incidents_report(
        &self,
        incident_id: Option<u32>,
        format: IncidentExportFormat,
        parent_hwnd: Option<isize>,
    ) -> Result<Option<String>, AppError> {
        self.save_incidents_report_with_picker(
            incident_id,
            format,
            |default_name, filter_label, filter_pattern, default_ext| {
                pick_save_path_dialog(
                    default_name,
                    filter_label,
                    filter_pattern,
                    default_ext,
                    parent_hwnd,
                )
            },
        )
    }

    pub(crate) fn save_incidents_report_with_picker<F>(
        &self,
        incident_id: Option<u32>,
        format: IncidentExportFormat,
        pick_path: F,
    ) -> Result<Option<String>, AppError>
    where
        F: FnOnce(&str, &str, &str, &str) -> Result<Option<String>, AppError>,
    {
        let (ctx, incidents, system_info) = {
            let _op = self.read_op_gate();
            let ctx = self.lifecycle.ensure_active("Monitor")?;
            let incidents = self
                .flight_recorder
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .select_incidents(incident_id)?;
            let system_info = self
                .system_info
                .read()
                .unwrap_or_else(|p| p.into_inner())
                .clone();
            (ctx, incidents, system_info)
        };

        let (report_text, filter_label, filter_pattern, default_ext) = match format {
            IncidentExportFormat::Markdown => (
                render_incidents_markdown(&incidents, system_info.as_ref()),
                "Markdown Report (*.md)",
                "*.md",
                "md",
            ),
            IncidentExportFormat::Json => (
                render_incidents_json(&incidents, system_info.as_ref())?,
                "JSON Report (*.json)",
                "*.json",
                "json",
            ),
        };

        let default_name = default_report_filename(incident_id, default_ext);
        let Some(dest_path) = pick_path(&default_name, filter_label, filter_pattern, default_ext)?
        else {
            return Ok(None);
        };

        atomic_write_str(Path::new(&dest_path), &report_text, ErrorCode::Internal)?;
        ctx.record_audit(AuditEntry::new(
            "monitor",
            "flight_recorder.export",
            dest_path.clone(),
            false,
            AuditOutcome::Success,
        ));

        Ok(Some(dest_path))
    }

    pub fn has_active_workers(&self) -> bool {
        let prometheus_running = self
            .prometheus_server
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .as_ref()
            .is_some_and(PrometheusServer::is_running);
        self.sampler_active.load(Ordering::SeqCst)
            || self.fps_engine.is_running()
            || prometheus_running
    }

    pub fn snapshot(&self) -> Result<MonitorSnapshot, AppError> {
        // Fast path: return cached snapshot if populated.
        let cfg = {
            let _op = self.read_op_gate();
            let _ctx = self.lifecycle.ensure_active("Monitor")?;
            let cfg = self
                .config
                .read()
                .unwrap_or_else(|p| p.into_inner())
                .clone();
            let cached_tick = self
                .cached_tick
                .read()
                .unwrap_or_else(|p| p.into_inner())
                .clone();
            let cached_info = self
                .system_info
                .read()
                .unwrap_or_else(|p| p.into_inner())
                .clone();

            if let (Some(tick), Some(system_info)) = (cached_tick, cached_info) {
                let history = self
                    .history
                    .read()
                    .unwrap_or_else(|p| p.into_inner())
                    .iter()
                    .cloned()
                    .collect();
                return Ok(MonitorSnapshot {
                    tick,
                    history,
                    system_info,
                    fps: self.fps_engine.snapshot(),
                    prometheus: self.current_prometheus_status(),
                    config: cfg,
                    incidents: self.cached_incidents(),
                });
            }
            cfg
        };

        // Cache is still warming up: wake the sampler and perform one immediate collection
        // strictly outside all locks.
        self.wake_sampler();
        let (tick, system_info) = collect_single_sample(&cfg);

        // Re-verify active state before populating cache or returning.
        let _op = self.read_op_gate();
        let _ctx = self.lifecycle.ensure_active("Monitor")?;
        let latest_cfg = self
            .config
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone();

        let fps_snapshot = self.fps_engine.snapshot();
        {
            let mut tick_guard = self.cached_tick.write().unwrap_or_else(|p| p.into_inner());
            if tick_guard.is_none() {
                *tick_guard = Some(tick.clone());
                if latest_cfg.prometheus_enabled {
                    self.prometheus_cache
                        .update_telemetry(tick.clone(), latest_cfg.sample_interval_ms);
                }
                let mut history_guard = self.history.write().unwrap_or_else(|p| p.into_inner());
                if history_guard.is_empty() {
                    history_guard.push_back(TelemetryHistoryPoint::from_tick_and_fps(
                        &tick,
                        Some(&fps_snapshot),
                    ));
                }
            }
        }
        {
            let mut info_guard = self.system_info.write().unwrap_or_else(|p| p.into_inner());
            if info_guard.is_none() {
                *info_guard = Some(system_info.clone());
            }
        }

        let final_tick = self
            .cached_tick
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
            .unwrap_or(tick);
        let final_info = self
            .system_info
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
            .unwrap_or(system_info);
        let history = self
            .history
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .cloned()
            .collect();

        Ok(MonitorSnapshot {
            tick: final_tick,
            history,
            system_info: final_info,
            fps: fps_snapshot,
            prometheus: self.current_prometheus_status(),
            config: latest_cfg,
            incidents: self.cached_incidents(),
        })
    }

    pub fn update_config(&self, config: MonitorConfig) -> Result<(), AppError> {
        self.update_config_with_persist(config, |_| Ok(()))
    }

    pub fn update_config_with_persist<F, T>(
        &self,
        config: MonitorConfig,
        mut persist: F,
    ) -> Result<T, AppError>
    where
        F: FnMut(&MonitorConfig) -> Result<T, AppError>,
    {
        let sanitized = config.sanitized();

        let (persisted, post_events) = {
            let _update_guard = self.lock_config_update();

            // Persist BEFORE mutating live module state or workers, strictly outside `op_gate`.
            let persisted = persist(&sanitized)?;

            let post_events = {
                let _op = self.read_op_gate();
                *self.config.write().unwrap_or_else(|p| p.into_inner()) = sanitized.clone();

                if let Some(ctx) = self.lifecycle.context() {
                    let mut fps_changed = false;
                    if sanitized.fps_enabled {
                        if !self.fps_engine.snapshot().enabled {
                            if let Err(err) = self.fps_engine.start(self.build_fps_callback(&ctx)) {
                                tracing::warn!(
                                    error = %err,
                                    "Failed to start FPS worker during Monitor config update"
                                );
                            } else {
                                fps_changed = true;
                            }
                        }
                    } else if self.fps_engine.snapshot().enabled || self.fps_engine.is_running() {
                        self.fps_engine.stop();
                        self.prometheus_cache.update_fps(self.fps_engine.snapshot());
                        fps_changed = true;
                    }

                    self.sync_prometheus_server(&sanitized, &ctx);
                    self.wake_sampler();
                    let changed_health = self.sync_health_transition();
                    Some((ctx, fps_changed, changed_health))
                } else {
                    // Monitor is disabled: config is saved and stored, zero workers spawned.
                    None
                }
            };

            (persisted, post_events)
        };

        if let Some((ctx, fps_changed, changed_health)) = post_events {
            if fps_changed {
                ctx.event_bus.publish(CoreEvent::MonitorFpsUpdated);
            }
            if let Some(health) = changed_health {
                ctx.event_bus.publish(CoreEvent::ModuleHealthChanged {
                    module: ModuleId::Monitor,
                    health,
                });
            }
        }

        Ok(persisted)
    }

    pub fn set_fps_tracking(&self, enabled: bool) -> Result<FpsSnapshot, AppError> {
        self.set_fps_tracking_with_persist(enabled, |_| Ok(()))
    }

    pub fn set_fps_tracking_with_persist<F>(
        &self,
        enabled: bool,
        mut persist: F,
    ) -> Result<FpsSnapshot, AppError>
    where
        F: FnMut(bool) -> Result<(), AppError>,
    {
        let outcome = {
            let _update_guard = self.lock_config_update();

            // Pre-check active state under a brief `op_gate.read()` BEFORE touching disk.
            let previous_enabled = {
                let _op = self.read_op_gate();
                let _ctx = self.lifecycle.ensure_active("Monitor")?;
                self.config
                    .read()
                    .unwrap_or_else(|p| p.into_inner())
                    .fps_enabled
            };

            // Persist strictly outside `op_gate`.
            if let Err(err) = persist(enabled) {
                FpsToggleOutcome::Failed { err }
            } else {
                let apply_outcome = {
                    let _op = self.read_op_gate();
                    match self.lifecycle.ensure_active("Monitor") {
                        Ok(ctx) => {
                            self.config
                                .write()
                                .unwrap_or_else(|p| p.into_inner())
                                .fps_enabled = enabled;

                            let start_result = if enabled {
                                if !self.fps_engine.snapshot().enabled {
                                    self.fps_engine.start(self.build_fps_callback(&ctx))
                                } else {
                                    Ok(())
                                }
                            } else {
                                self.fps_engine.stop();
                                Ok(())
                            };

                            match start_result {
                                Ok(()) => {
                                    let snap = self.fps_engine.snapshot();
                                    self.prometheus_cache.update_fps(snap.clone());
                                    let changed_health = self.sync_health_transition();
                                    FpsToggleOutcome::Updated {
                                        ctx,
                                        snapshot: snap,
                                        changed_health,
                                    }
                                }
                                Err(err) => {
                                    self.config
                                        .write()
                                        .unwrap_or_else(|p| p.into_inner())
                                        .fps_enabled = previous_enabled;
                                    FpsToggleOutcome::Failed { err }
                                }
                            }
                        }
                        Err(disabled_err) => FpsToggleOutcome::DisabledAfterPersist(disabled_err),
                    }
                };

                // Roll back disk persistence outside `op_gate` if apply failed or module stopped.
                match &apply_outcome {
                    FpsToggleOutcome::Updated { .. } => apply_outcome,
                    FpsToggleOutcome::DisabledAfterPersist(_) | FpsToggleOutcome::Failed { .. } => {
                        if let Err(rollback_err) = persist(previous_enabled) {
                            tracing::error!(
                                error = %rollback_err,
                                "Failed to roll back monitor.fps_enabled after toggle failure"
                            );
                        }
                        apply_outcome
                    }
                }
            }
        };

        match outcome {
            FpsToggleOutcome::Updated {
                ctx,
                snapshot,
                changed_health,
            } => {
                ctx.event_bus.publish(CoreEvent::MonitorFpsUpdated);
                if let Some(health) = changed_health {
                    ctx.event_bus.publish(CoreEvent::ModuleHealthChanged {
                        module: ModuleId::Monitor,
                        health,
                    });
                }
                Ok(snapshot)
            }
            FpsToggleOutcome::DisabledAfterPersist(err) | FpsToggleOutcome::Failed { err } => {
                Err(err)
            }
        }
    }

    pub fn resume_fps_tracking(&self) -> Result<FpsSnapshot, AppError> {
        let (ctx, snapshot, changed_health) = {
            let _op = self.read_op_gate();
            let ctx = self.lifecycle.ensure_active("Monitor")?;
            let snapshot = self.fps_engine.resume()?;
            self.prometheus_cache.update_fps(snapshot.clone());
            let changed_health = self.sync_health_transition();
            (ctx, snapshot, changed_health)
        };

        ctx.event_bus.publish(CoreEvent::MonitorFpsUpdated);
        if let Some(health) = changed_health {
            ctx.event_bus.publish(CoreEvent::ModuleHealthChanged {
                module: ModuleId::Monitor,
                health,
            });
        }
        Ok(snapshot)
    }

    fn wake_sampler(&self) {
        let wake = self
            .sampler_wake
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone();
        if let Some(wake) = wake {
            wake.notify();
        }
    }

    fn current_prometheus_status(&self) -> PrometheusStatus {
        // Read strictly from `prometheus_status` RwLock without acquiring `prometheus_server`
        // so UI-thread `get_app_bootstrap` / `health()` never blocks behind server stop/start.
        self.prometheus_status
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    fn sync_prometheus_server(&self, cfg: &MonitorConfig, ctx: &ModuleContext) {
        if !cfg.prometheus_enabled {
            let previous = self
                .prometheus_server
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .take();
            if let Some(server) = previous {
                server.stop();
            }
            *self
                .prometheus_status
                .write()
                .unwrap_or_else(|p| p.into_inner()) = PrometheusStatus::Disabled;
            self.prometheus_cache.clear();
            return;
        }

        // Seed the Prometheus cache from the latest cached tick and FPS snapshot before
        // accepting scrapes so toggling Prometheus on never serves an empty first scrape.
        if let Some(tick) = self
            .cached_tick
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
        {
            self.prometheus_cache
                .update_telemetry(tick, cfg.sample_interval_ms);
        }
        self.prometheus_cache.update_fps(self.fps_engine.snapshot());

        let previous = {
            let mut slot = self
                .prometheus_server
                .lock()
                .unwrap_or_else(|p| p.into_inner());
            let already_listening = slot.as_ref().is_some_and(|server| {
                server.is_running()
                    && server.port() == cfg.prometheus_port
                    && matches!(server.status(), PrometheusStatus::Listening { .. })
            });
            if already_listening {
                return;
            }
            slot.take()
        };

        // Stop previous server and start replacement strictly outside `prometheus_server` lock.
        if let Some(server) = previous {
            server.stop();
        }

        let status_slot = Arc::clone(&self.prometheus_status);
        let tracker = self.build_health_tracker();
        let fps_engine = Arc::clone(&self.fps_engine);
        let event_bus = ctx.event_bus.clone();
        let on_error = Arc::new(move |err_status: PrometheusStatus| {
            *status_slot.write().unwrap_or_else(|p| p.into_inner()) = err_status;
            let fps_state = fps_engine.snapshot().status;
            tracker.update_and_emit(&fps_state, &event_bus);
        });

        match PrometheusServer::start_with_on_error(
            cfg.prometheus_port,
            Arc::clone(&self.prometheus_cache),
            Some(on_error),
        ) {
            Ok(server) => {
                // Acquire `prometheus_status` write lock before reading `server.status()`
                // so a concurrent fatal `on_error` callback cannot be overwritten by a stale
                // initial `Listening` status.
                {
                    let mut status_guard = self
                        .prometheus_status
                        .write()
                        .unwrap_or_else(|p| p.into_inner());
                    *status_guard = server.status();
                }
                *self
                    .prometheus_server
                    .lock()
                    .unwrap_or_else(|p| p.into_inner()) = Some(server);
            }
            Err(err) => {
                *self
                    .prometheus_status
                    .write()
                    .unwrap_or_else(|p| p.into_inner()) = PrometheusStatus::Error {
                    message: err.message,
                    port: cfg.prometheus_port,
                };
            }
        }
    }

    fn build_health_tracker(&self) -> HealthTracker {
        HealthTracker {
            active_flag: Arc::clone(&self.active_flag),
            prometheus_status: Arc::clone(&self.prometheus_status),
            cached_tick: Arc::clone(&self.cached_tick),
            last_health: Arc::clone(&self.last_health),
        }
    }

    fn build_fps_callback(&self, ctx: &ModuleContext) -> Arc<dyn Fn(FpsSnapshot) + Send + Sync> {
        let prometheus_cache = Arc::clone(&self.prometheus_cache);
        let event_bus = ctx.event_bus.clone();
        let active_flag = Arc::clone(&self.active_flag);
        let tracker = self.build_health_tracker();

        Arc::new(move |fps_snapshot: FpsSnapshot| {
            prometheus_cache.update_fps(fps_snapshot.clone());
            if !active_flag.load(Ordering::Acquire) {
                return;
            }
            event_bus.publish(CoreEvent::MonitorFpsUpdated);
            tracker.update_and_emit(&fps_snapshot.status, &event_bus);
        })
    }

    fn compute_current_health(&self) -> ModuleHealth {
        let active = self.active_flag.load(Ordering::Acquire);
        if !active {
            return ModuleHealth::Disabled;
        }
        let prometheus = self.current_prometheus_status();
        let fps = self.fps_engine.snapshot().status;
        let sensor = self
            .cached_tick
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .as_ref()
            .map(|t| t.sensor_status.clone())
            .unwrap_or(SensorStatus::Disabled);
        compute_monitor_health(true, &prometheus, &fps, &sensor)
    }

    fn sync_health_transition(&self) -> Option<ModuleHealth> {
        let next = self.compute_current_health();
        let mut last = self.last_health.lock().unwrap_or_else(|p| p.into_inner());
        if *last != next {
            *last = next.clone();
            Some(next)
        } else {
            None
        }
    }

    fn spawn_sampler(&self, ctx: &ModuleContext, wake: Arc<SamplerWake>) -> Result<(), AppError> {
        let config = Arc::clone(&self.config);
        let ui_consumers_visible = Arc::clone(&self.ui_consumers_visible);
        let cached_tick = Arc::clone(&self.cached_tick);
        let history = Arc::clone(&self.history);
        let system_info_slot = Arc::clone(&self.system_info);
        let prometheus_cache = Arc::clone(&self.prometheus_cache);
        let fps_engine = Arc::clone(&self.fps_engine);
        let flight_recorder = Arc::clone(&self.flight_recorder);
        let flight_usage_reader = Arc::clone(&self.flight_usage_reader);
        let sampler_active = Arc::clone(&self.sampler_active);
        let event_bus = ctx.event_bus.clone();
        let tracker = self.build_health_tracker();

        sampler_active.store(true, Ordering::SeqCst);
        let result = self
            .sampler_thread
            .replace(SAMPLER_THREAD_NAME, move |stop_signal| {
                let _active_guard = SamplerActiveGuard {
                    flag: sampler_active,
                };
                let mut collector = HardwareCollector::new_live();
                let mut sensor_chain = SensorChain::new_live();

                // Prime CPU baseline so the first emitted tick does not report a 0% spike.
                let _ = collector.refresh_tick();
                let mut last_gen = wake.current_generation();
                let (stopped, next_gen) =
                    wake.wait_timeout(&stop_signal, last_gen, CPU_PRIME_DELAY);
                last_gen = next_gen;
                if stopped || stop_signal.is_stopped() {
                    return;
                }

                let mut sys_info_initialized = false;

                while !stop_signal.is_stopped() && !wake.is_stopped() {
                    let cfg = config.read().unwrap_or_else(|p| p.into_inner()).clone();
                    let (mut cpu, ram, mut gpu, uptime_seconds) = collector.refresh_tick();
                    let (bundle, sensor_status) = sensor_chain.poll(
                        cfg.sensors_enabled,
                        cfg.acpi_thermal_fallback,
                        cpu.usage_percent,
                    );
                    if let Some(bundle) = bundle {
                        apply_sensor_bundle(&mut cpu, &mut gpu, &bundle);
                    }

                    let tick = MonitorTelemetryTick {
                        cpu,
                        ram,
                        gpu,
                        sensor_status,
                        uptime_seconds,
                        timestamp_ms: now_unix_ms(),
                    };

                    if !sys_info_initialized {
                        let mut info = collector.system_info();
                        info.uptime_seconds = uptime_seconds;
                        if info.gpu_name.is_none()
                            && let Some(ref g) = tick.gpu
                        {
                            info.gpu_name = Some(g.name.clone());
                            info.gpu_vram_total_bytes = g.memory_total_bytes;
                        }
                        *system_info_slot.write().unwrap_or_else(|p| p.into_inner()) = Some(info);
                        sys_info_initialized = true;
                    } else {
                        let mut slot = system_info_slot.write().unwrap_or_else(|p| p.into_inner());
                        if let Some(info) = slot.as_mut() {
                            info.uptime_seconds = uptime_seconds;
                            if info.gpu_name.is_none()
                                && let Some(ref g) = tick.gpu
                            {
                                info.gpu_name = Some(g.name.clone());
                                info.gpu_vram_total_bytes = g.memory_total_bytes;
                            }
                        }
                    }

                    let fps_snapshot = fps_engine.snapshot();
                    let history_point =
                        TelemetryHistoryPoint::from_tick_and_fps(&tick, Some(&fps_snapshot));

                    let incident_recorded = process_flight_recorder_tick(
                        &flight_recorder,
                        flight_usage_reader.as_ref(),
                        &tick,
                        &fps_snapshot,
                    );

                    push_history_point(&history, history_point);
                    if cfg.prometheus_enabled {
                        prometheus_cache.update_telemetry(tick.clone(), cfg.sample_interval_ms);
                    }
                    *cached_tick.write().unwrap_or_else(|p| p.into_inner()) = Some(tick);

                    event_bus.publish(CoreEvent::MonitorTelemetryUpdated);

                    if incident_recorded {
                        event_bus.publish(CoreEvent::MonitorIncidentsUpdated);
                    }

                    tracker.update_and_emit(&fps_snapshot.status, &event_bus);

                    let cfg_after = config.read().unwrap_or_else(|p| p.into_inner()).clone();
                    let has_active_consumer = ui_consumers_visible.load(Ordering::Acquire)
                        || cfg_after.prometheus_enabled;
                    let sleep_ms = if has_active_consumer {
                        u64::from(cfg_after.sample_interval_ms)
                    } else {
                        TRAY_IDLE_BACKOFF_MS
                    };

                    let (stopped, next_gen) =
                        wake.wait_timeout(&stop_signal, last_gen, Duration::from_millis(sleep_ms));
                    last_gen = next_gen;
                    if stopped {
                        break;
                    }
                }
            });

        if result.is_err() {
            self.sampler_active.store(false, Ordering::SeqCst);
        }
        result
    }
}

fn collect_single_sample(cfg: &MonitorConfig) -> (MonitorTelemetryTick, SystemHardwareInfo) {
    let mut collector = HardwareCollector::new_live();
    let mut sensor_chain = SensorChain::new_live();
    let (mut cpu, ram, mut gpu, uptime_seconds) = collector.refresh_tick();
    let (bundle, sensor_status) = sensor_chain.poll(
        cfg.sensors_enabled,
        cfg.acpi_thermal_fallback,
        cpu.usage_percent,
    );
    if let Some(bundle) = bundle {
        apply_sensor_bundle(&mut cpu, &mut gpu, &bundle);
    }

    let mut sys_info = collector.system_info();
    sys_info.uptime_seconds = uptime_seconds;
    if sys_info.gpu_name.is_none()
        && let Some(ref g) = gpu
    {
        sys_info.gpu_name = Some(g.name.clone());
        sys_info.gpu_vram_total_bytes = g.memory_total_bytes;
    }

    let tick = MonitorTelemetryTick {
        cpu,
        ram,
        gpu,
        sensor_status,
        uptime_seconds,
        timestamp_ms: now_unix_ms(),
    };
    (tick, sys_info)
}

impl Default for MonitorModule {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for MonitorModule {
    fn drop(&mut self) {
        self.active_flag.store(false, Ordering::SeqCst);
        if let Some(wake) = self
            .sampler_wake
            .write()
            .unwrap_or_else(|p| p.into_inner())
            .take()
        {
            wake.stop();
        }
        self.sampler_thread.stop();
        self.fps_engine.stop();
        self.usage_reader.reset();
        self.flight_usage_reader.reset();
        self.flight_recorder
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .reset_all();
        if let Some(server) = self
            .prometheus_server
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .take()
        {
            server.stop();
        }
    }
}

impl Module for MonitorModule {
    fn id(&self) -> ModuleId {
        ModuleId::Monitor
    }

    fn start(&self, ctx: &ModuleContext) -> Result<(), AppError> {
        let _op = self.write_op_gate();
        let cfg = self
            .config
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone();

        self.lifecycle.start(ctx);
        self.active_flag.store(true, Ordering::SeqCst);

        // Start Prometheus server (bind failures surface as PrometheusStatus::Error without failing start).
        self.sync_prometheus_server(&cfg, ctx);

        // Start FPS worker if configured.
        if cfg.fps_enabled
            && let Err(err) = self.fps_engine.start(self.build_fps_callback(ctx))
        {
            self.active_flag.store(false, Ordering::SeqCst);
            self.lifecycle.stop();
            if let Some(server) = self
                .prometheus_server
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .take()
            {
                server.stop();
            }
            *self
                .prometheus_status
                .write()
                .unwrap_or_else(|p| p.into_inner()) = PrometheusStatus::Disabled;
            return Err(err);
        }

        let wake = Arc::new(SamplerWake::new());
        if let Some(prev_wake) = self
            .sampler_wake
            .write()
            .unwrap_or_else(|p| p.into_inner())
            .replace(Arc::clone(&wake))
        {
            prev_wake.stop();
        }

        if let Err(err) = self.spawn_sampler(ctx, wake) {
            self.active_flag.store(false, Ordering::SeqCst);
            self.lifecycle.stop();
            self.sampler_wake
                .write()
                .unwrap_or_else(|p| p.into_inner())
                .take();
            self.fps_engine.stop();
            if let Some(server) = self
                .prometheus_server
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .take()
            {
                server.stop();
            }
            *self
                .prometheus_status
                .write()
                .unwrap_or_else(|p| p.into_inner()) = PrometheusStatus::Disabled;
            return Err(err);
        }

        let initial_health = self.compute_current_health();
        *self.last_health.lock().unwrap_or_else(|p| p.into_inner()) = initial_health;
        Ok(())
    }

    fn stop(&self) -> Result<(), AppError> {
        // Intentionally acquires only `op_gate.write()` (never `config_update_lock`)
        // to keep shutdown strictly acyclic with `persist_monitor_config` / `set_fps_tracking`.
        let _op = self.write_op_gate();

        self.active_flag.store(false, Ordering::SeqCst);
        self.lifecycle.stop();

        if let Some(wake) = self
            .sampler_wake
            .write()
            .unwrap_or_else(|p| p.into_inner())
            .take()
        {
            wake.stop();
        }
        self.sampler_thread.stop();
        self.sampler_active.store(false, Ordering::SeqCst);

        self.fps_engine.stop();
        self.usage_reader.reset();
        self.flight_usage_reader.reset();
        self.flight_recorder
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .reset_all();

        if let Some(server) = self
            .prometheus_server
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .take()
        {
            server.stop();
        }
        *self
            .prometheus_status
            .write()
            .unwrap_or_else(|p| p.into_inner()) = PrometheusStatus::Disabled;
        self.prometheus_cache.clear();

        *self.cached_tick.write().unwrap_or_else(|p| p.into_inner()) = None;
        self.history
            .write()
            .unwrap_or_else(|p| p.into_inner())
            .clear();
        *self.system_info.write().unwrap_or_else(|p| p.into_inner()) = None;
        *self.last_health.lock().unwrap_or_else(|p| p.into_inner()) = ModuleHealth::Disabled;

        Ok(())
    }

    fn health(&self) -> ModuleHealth {
        self.compute_current_health()
    }
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;
    use std::sync::Arc;

    use tempfile::TempDir;

    use crate::core::audit::AuditLog;
    use crate::core::config::MonitorConfig;
    use crate::core::error::ErrorCode;
    use crate::core::event_bus::EventBus;
    use crate::core::module::{Module, ModuleContext, ModuleHealth};
    use crate::modules::monitor::types::{
        FpsState, PrometheusStatus, SensorProviderKind, SensorStatus,
    };

    use super::*;

    fn test_ctx(dir: &TempDir) -> ModuleContext {
        ModuleContext {
            event_bus: EventBus::default(),
            audit_log: Arc::new(AuditLog::new(dir.path().join("audit.jsonl"))),
        }
    }

    #[test]
    fn monitor_health_stays_running_when_hwinfo_offline_and_degrades_on_active_feature_fault() {
        // Disabled overrides everything
        assert_eq!(
            compute_monitor_health(
                false,
                &PrometheusStatus::Error {
                    message: "port busy".into(),
                    port: 9464,
                },
                &FpsState::Error {
                    message: "fps fault".into(),
                },
                &SensorStatus::Error {
                    message: "sensor fault".into(),
                },
            ),
            ModuleHealth::Disabled
        );

        // HWiNFO offline (SensorStatus::Degraded) + no GPU still reports Running
        assert_eq!(
            compute_monitor_health(
                true,
                &PrometheusStatus::Disabled,
                &FpsState::Disabled,
                &SensorStatus::Degraded {
                    reason: "HWiNFO64 offline".into(),
                },
            ),
            ModuleHealth::Running
        );

        // Active feature faults degrade health with strict priority: Prometheus > FPS > Sensor
        assert_eq!(
            compute_monitor_health(
                true,
                &PrometheusStatus::Error {
                    message: "port in use".into(),
                    port: 9464,
                },
                &FpsState::PermissionRequired {
                    reason: "admin needed".into(),
                },
                &SensorStatus::Error {
                    message: "corrupt shm".into(),
                },
            ),
            ModuleHealth::Degraded {
                reason: "port in use".into(),
            }
        );

        assert_eq!(
            compute_monitor_health(
                true,
                &PrometheusStatus::Listening {
                    url: "http://127.0.0.1:9464/metrics".into(),
                    port: 9464,
                },
                &FpsState::PermissionRequired {
                    reason: "PresentMon requires elevation".into(),
                },
                &SensorStatus::Error {
                    message: "corrupt shm".into(),
                },
            ),
            ModuleHealth::Degraded {
                reason: "PresentMon requires elevation".into(),
            }
        );

        assert_eq!(
            compute_monitor_health(
                true,
                &PrometheusStatus::Disabled,
                &FpsState::Running,
                &SensorStatus::Error {
                    message: "corrupt shm".into(),
                },
            ),
            ModuleHealth::Degraded {
                reason: "corrupt shm".into(),
            }
        );

        // Normal running sensors, FPS, and Prometheus -> Running
        assert_eq!(
            compute_monitor_health(
                true,
                &PrometheusStatus::Listening {
                    url: "http://127.0.0.1:9464/metrics".into(),
                    port: 9464,
                },
                &FpsState::Running,
                &SensorStatus::Running {
                    provider: SensorProviderKind::Hwinfo,
                    detail: "Connected".into(),
                },
            ),
            ModuleHealth::Running
        );
    }

    #[test]
    fn monitor_stop_joins_all_workers_cleanly() {
        let dir = TempDir::new().unwrap();
        let ctx = test_ctx(&dir);

        // Allocate a free local port >= 1024 for Prometheus
        let probe = TcpListener::bind("127.0.0.1:0").unwrap();
        let free_port = probe.local_addr().unwrap().port();
        drop(probe);

        let module = MonitorModule::with_config(MonitorConfig {
            prometheus_enabled: true,
            prometheus_port: free_port,
            ..MonitorConfig::default()
        });
        assert!(!module.has_active_workers());

        module.start(&ctx).unwrap();
        assert!(module.has_active_workers());

        let snap = module.snapshot().unwrap();
        assert!(matches!(
            snap.prometheus,
            PrometheusStatus::Listening { port, .. } if port == free_port
        ));

        module.stop().unwrap();
        assert!(!module.has_active_workers());
        assert_eq!(module.health(), ModuleHealth::Disabled);
        assert_eq!(
            module.snapshot().unwrap_err().code,
            ErrorCode::ModuleDisabled
        );
    }

    #[test]
    fn prometheus_bind_conflict_degrades_health_without_failing_start() {
        let dir = TempDir::new().unwrap();
        let ctx = test_ctx(&dir);

        let occupied = TcpListener::bind("127.0.0.1:0").unwrap();
        let busy_port = occupied.local_addr().unwrap().port();

        let module = MonitorModule::with_config(MonitorConfig {
            prometheus_enabled: true,
            prometheus_port: busy_port,
            ..MonitorConfig::default()
        });

        module.start(&ctx).unwrap();
        assert!(matches!(module.health(), ModuleHealth::Degraded { .. }));
        let snap = module.snapshot().unwrap();
        assert!(matches!(
            snap.prometheus,
            PrometheusStatus::Error { port, .. } if port == busy_port
        ));

        module.stop().unwrap();
        drop(occupied);
        assert!(!module.has_active_workers());
    }

    #[test]
    fn set_resource_dir_recovers_active_monitor_module_health_when_fps_started_before_setup() {
        use std::io::{self, Read};
        use std::path::Path;
        use std::sync::mpsc;

        use crate::core::platform::monitor::{
            EtwSessionController, SharedMemoryError, SharedMemoryReader,
        };
        use crate::modules::monitor::fps::FpsTimingConfig;
        use crate::modules::monitor::fps::presentmon::{
            ManagedPresentMonChild, PresentMonLauncher,
        };

        struct EmptyShm;
        impl SharedMemoryReader for EmptyShm {
            fn read_bounded(
                &self,
                _name: &str,
                _header_len: usize,
                _compute_len: &dyn Fn(&[u8]) -> Result<usize, SharedMemoryError>,
            ) -> Result<Vec<u8>, SharedMemoryError> {
                Err(SharedMemoryError::NotFound)
            }
        }

        struct NoopEtw;
        impl EtwSessionController for NoopEtw {
            fn stop_session(&self, _session_name: &str) -> Result<(), AppError> {
                Ok(())
            }
        }

        struct ChannelReader {
            rx: mpsc::Receiver<Vec<u8>>,
            buf: Vec<u8>,
            pos: usize,
        }
        impl Read for ChannelReader {
            fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
                while self.pos >= self.buf.len() {
                    match self.rx.recv() {
                        Ok(chunk) => {
                            self.buf = chunk;
                            self.pos = 0;
                        }
                        Err(_) => return Ok(0),
                    }
                }
                let avail = &self.buf[self.pos..];
                let n = avail.len().min(out.len());
                out[..n].copy_from_slice(&avail[..n]);
                self.pos += n;
                Ok(n)
            }
        }

        struct MockChild {
            stdout: Option<Box<dyn Read + Send>>,
            stderr: Option<Box<dyn Read + Send>>,
            stdout_tx: Mutex<Option<mpsc::Sender<Vec<u8>>>>,
            stderr_tx: Mutex<Option<mpsc::Sender<Vec<u8>>>>,
            exited: AtomicBool,
        }
        impl ManagedPresentMonChild for MockChild {
            fn take_stdout(&mut self) -> Option<Box<dyn Read + Send>> {
                self.stdout.take()
            }
            fn take_stderr(&mut self) -> Option<Box<dyn Read + Send>> {
                self.stderr.take()
            }
            fn try_wait(&mut self) -> io::Result<Option<i32>> {
                Ok(self.exited.load(Ordering::SeqCst).then_some(0))
            }
            fn terminate_and_wait(&mut self) {
                self.exited.store(true, Ordering::SeqCst);
                self.stdout_tx.lock().unwrap().take();
                self.stderr_tx.lock().unwrap().take();
            }
            fn drop_job_and_reap(&mut self) {
                self.terminate_and_wait();
            }
        }

        struct PackagedLauncher {
            expected_dir: PathBuf,
        }
        impl PresentMonLauncher for PackagedLauncher {
            fn find_executable(&self, resource_dir: Option<&Path>) -> Option<PathBuf> {
                resource_dir
                    .filter(|d| *d == self.expected_dir.as_path())
                    .map(|d| d.join("vendor/presentmon/PresentMon-2.4.1-x64.exe"))
            }
            fn spawn(&self, _exe: &Path) -> Result<Box<dyn ManagedPresentMonChild>, AppError> {
                let (out_tx, out_rx) = mpsc::channel();
                let (err_tx, err_rx) = mpsc::channel();
                for line in [
                    "Application,ProcessID,MsBetweenPresents\n",
                    "caliber_game.exe,9001,10.0\n",
                    "caliber_game.exe,9001,10.0\n",
                ] {
                    let _ = out_tx.send(line.as_bytes().to_vec());
                }
                Ok(Box::new(MockChild {
                    stdout: Some(Box::new(ChannelReader {
                        rx: out_rx,
                        buf: Vec::new(),
                        pos: 0,
                    })),
                    stderr: Some(Box::new(ChannelReader {
                        rx: err_rx,
                        buf: Vec::new(),
                        pos: 0,
                    })),
                    stdout_tx: Mutex::new(Some(out_tx)),
                    stderr_tx: Mutex::new(Some(err_tx)),
                    exited: AtomicBool::new(false),
                }))
            }
        }

        let dir = TempDir::new().unwrap();
        let ctx = test_ctx(&dir);
        let mut rx = ctx.event_bus.subscribe();
        let expected_res_dir = PathBuf::from(r"C:\Installed\Caliber\resources");

        let fps_engine = Arc::new(FpsEngine::with_dependencies(
            Arc::new(EmptyShm),
            Arc::new(NoopEtw),
            Arc::new(PackagedLauncher {
                expected_dir: expected_res_dir.clone(),
            }),
            Arc::new(|| 1_000),
            FpsTimingConfig {
                rtss_poll_interval: Duration::from_millis(20),
                presentmon_flush_interval: Duration::from_millis(40),
                no_game_revert_timeout: Duration::from_secs(30),
                no_game_idle_timeout: Duration::from_secs(30),
                reported_idle_seconds: 30,
                pipe_poll_interval: Duration::from_millis(10),
                backoff_delays: [
                    Duration::from_millis(20),
                    Duration::from_millis(20),
                    Duration::from_millis(20),
                    Duration::from_millis(20),
                ],
            },
        ));

        let module = MonitorModule::with_config_and_fps_engine(
            MonitorConfig {
                fps_enabled: true,
                ..MonitorConfig::default()
            },
            fps_engine,
        );

        // Start BEFORE resource_dir is supplied (simulating AppRuntime::initialize before .setup()).
        module.start(&ctx).unwrap();

        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            if matches!(module.cached_fps().status, FpsState::Unavailable { .. })
                && matches!(module.health(), ModuleHealth::Degraded { .. })
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        assert!(
            matches!(module.cached_fps().status, FpsState::Unavailable { .. }),
            "expected initial Unavailable state before set_resource_dir, got {:?}",
            module.cached_fps().status
        );
        assert!(matches!(module.health(), ModuleHealth::Degraded { .. }));

        // Drain earlier events before calling set_resource_dir.
        while rx.try_recv().is_ok() {}

        // Now Tauri .setup() supplies resource_dir.
        module.set_resource_dir(Some(expected_res_dir));

        let recover_deadline = Instant::now() + Duration::from_secs(3);
        let mut saw_running_health_event = false;
        while Instant::now() < recover_deadline {
            while let Ok(evt) = rx.try_recv() {
                if evt
                    == (CoreEvent::ModuleHealthChanged {
                        module: ModuleId::Monitor,
                        health: ModuleHealth::Running,
                    })
                {
                    saw_running_health_event = true;
                }
            }
            if module.cached_fps().status == FpsState::Running
                && module.health() == ModuleHealth::Running
                && saw_running_health_event
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(15));
        }

        assert_eq!(module.cached_fps().status, FpsState::Running);
        assert!(module.cached_fps().presentmon_available);
        assert_eq!(module.health(), ModuleHealth::Running);
        assert!(
            saw_running_health_event,
            "expected ModuleHealthChanged(Running) after set_resource_dir recovery"
        );

        module.stop().unwrap();
        assert!(!module.has_active_workers());
    }

    #[test]
    fn history_ring_buffer_caps_at_capacity_and_clears_on_stop() {
        let buffer = RwLock::new(VecDeque::with_capacity(TELEMETRY_HISTORY_CAPACITY));
        for i in 0..(TELEMETRY_HISTORY_CAPACITY + 25) {
            push_history_point(
                &buffer,
                TelemetryHistoryPoint {
                    timestamp_ms: i as f64 * 1000.0,
                    cpu_usage_percent: (i % 100) as f32,
                    cpu_temperature_c: Some(55.0),
                    cpu_power_watts: Some(42.0),
                    ram_usage_percent: 45.0,
                    ram_used_bytes: 16_000_000_000.0,
                    commit_usage_percent: Some(52.0),
                    gpu_usage_percent: Some(30.0),
                    gpu_temperature_c: Some(50.0),
                    gpu_vram_used_bytes: Some(4_000_000_000.0),
                    fps: None,
                    frame_time_ms: None,
                    fps_1_percent_low: None,
                },
            );
        }

        let guard = buffer.read().unwrap();
        assert_eq!(guard.len(), TELEMETRY_HISTORY_CAPACITY);
        assert_eq!(guard.front().unwrap().timestamp_ms, 25_000.0);
        assert_eq!(
            guard.back().unwrap().timestamp_ms,
            (TELEMETRY_HISTORY_CAPACITY + 24) as f64 * 1000.0
        );
        drop(guard);

        let dir = TempDir::new().unwrap();
        let ctx = test_ctx(&dir);
        let module = MonitorModule::new();
        module.start(&ctx).unwrap();
        let snap = module.snapshot().unwrap();
        assert!(!snap.history.is_empty());
        assert!(snap.history.len() <= TELEMETRY_HISTORY_CAPACITY);

        module.stop().unwrap();
        assert!(module.history.read().unwrap().is_empty());
    }

    #[test]
    fn top_consumers_requires_active_module_and_resets_usage_reader_on_stop_and_hide() {
        use std::sync::atomic::AtomicUsize;

        use crate::core::platform::monitor::{
            ProcessUsageReader, RawProcessUsage, RawProcessUsageBatch,
        };

        struct FakeUsageReader {
            sample_calls: AtomicUsize,
            reset_calls: AtomicUsize,
        }

        impl ProcessUsageReader for FakeUsageReader {
            fn sample_usage(&self) -> Result<RawProcessUsageBatch, AppError> {
                self.sample_calls.fetch_add(1, Ordering::SeqCst);
                Ok(RawProcessUsageBatch {
                    cpu_ready: true,
                    processes: vec![
                        RawProcessUsage {
                            pid: 1000,
                            parent_pid: None,
                            name: "Code.exe".to_string(),
                            creation_time: None,
                            cpu_tenths: 120,
                            memory_kb: 200_000,
                        },
                        RawProcessUsage {
                            pid: 1001,
                            parent_pid: Some(1000),
                            name: "node.exe".to_string(),
                            creation_time: None,
                            cpu_tenths: 80,
                            memory_kb: 100_000,
                        },
                    ],
                })
            }

            fn reset(&self) {
                self.reset_calls.fetch_add(1, Ordering::SeqCst);
            }
        }

        let reader = Arc::new(FakeUsageReader {
            sample_calls: AtomicUsize::new(0),
            reset_calls: AtomicUsize::new(0),
        });
        let module = MonitorModule::with_config_fps_and_usage_reader(
            MonitorConfig::default(),
            Arc::new(FpsEngine::new()),
            reader.clone(),
        );

        // Stopped module rejects top_consumers with ModuleDisabled without calling reader.
        let err = module.top_consumers().unwrap_err();
        assert_eq!(err.code, ErrorCode::ModuleDisabled);
        assert_eq!(reader.sample_calls.load(Ordering::SeqCst), 0);

        let dir = TempDir::new().unwrap();
        let ctx = test_ctx(&dir);
        module.start(&ctx).unwrap();

        let top = module.top_consumers().unwrap();
        assert_eq!(reader.sample_calls.load(Ordering::SeqCst), 1);
        assert!(top.cpu_ready);
        assert_eq!(top.top_cpu.len(), 1);
        assert_eq!(top.top_cpu[0].pid, 1000);
        assert_eq!(top.top_cpu[0].process_count, 2);
        assert!((top.top_cpu[0].cpu_usage_percent - 20.0).abs() < f32::EPSILON);

        // Hiding UI consumers resets cached CPU delta baselines immediately.
        module.set_ui_consumers_visible(true);
        assert_eq!(reader.reset_calls.load(Ordering::SeqCst), 0);
        module.set_ui_consumers_visible(false);
        assert_eq!(reader.reset_calls.load(Ordering::SeqCst), 1);

        // Stopping Monitor also resets usage reader.
        module.stop().unwrap();
        assert_eq!(reader.reset_calls.load(Ordering::SeqCst), 2);

        // Stopped again rejects cleanly.
        assert_eq!(
            module.top_consumers().unwrap_err().code,
            ErrorCode::ModuleDisabled
        );
    }

    #[test]
    fn sampler_flight_recorder_primes_and_records_incident_with_culprits_and_clears_on_stop() {
        use std::sync::atomic::AtomicUsize;

        use crate::core::audit::AuditOutcome;
        use crate::core::platform::monitor::{
            ProcessUsageReader, RawProcessUsage, RawProcessUsageBatch,
        };
        use crate::modules::monitor::types::{
            CommitMemoryTelemetry, CpuTelemetry, FpsProviderKind, IncidentExportFormat,
            RamTelemetry, TemperatureSource,
        };

        struct CountingFlightUsageReader {
            sample_calls: AtomicUsize,
            reset_calls: AtomicUsize,
        }

        impl ProcessUsageReader for CountingFlightUsageReader {
            fn sample_usage(&self) -> Result<RawProcessUsageBatch, AppError> {
                let call = self.sample_calls.fetch_add(1, Ordering::SeqCst);
                Ok(RawProcessUsageBatch {
                    cpu_ready: call >= 1,
                    processes: vec![RawProcessUsage {
                        pid: 4242,
                        parent_pid: None,
                        name: "rustc.exe".to_string(),
                        creation_time: None,
                        cpu_tenths: 640,
                        memory_kb: 2_097_152,
                    }],
                })
            }

            fn reset(&self) {
                self.reset_calls.fetch_add(1, Ordering::SeqCst);
            }
        }

        let flight_reader = Arc::new(CountingFlightUsageReader {
            sample_calls: AtomicUsize::new(0),
            reset_calls: AtomicUsize::new(0),
        });
        let module = MonitorModule::with_config_fps_and_usage_readers(
            MonitorConfig::default(),
            Arc::new(FpsEngine::new()),
            Arc::new(Win32ProcessUsageReader::new()),
            flight_reader.clone(),
        );

        let dir = TempDir::new().unwrap();
        let ctx = test_ctx(&dir);
        module.start(&ctx).unwrap();

        let make_spike_tick = |timestamp_ms: f64, commit_pct: f32| MonitorTelemetryTick {
            cpu: CpuTelemetry {
                name: "Test CPU".to_string(),
                usage_percent: 30.0,
                frequency_mhz: 4000,
                physical_cores: 8,
                logical_cores: 16,
                per_core_usage: vec![30.0; 16],
                temperature_c: Some(55.0),
                temperature_source: TemperatureSource::Hwinfo,
                core_temperatures_c: vec![55.0; 8],
                power_watts: Some(40.0),
            },
            ram: RamTelemetry {
                total_bytes: 34_359_738_368.0,
                used_bytes: 17_179_869_184.0,
                available_bytes: 17_179_869_184.0,
                usage_percent: 50.0,
                commit: Some(CommitMemoryTelemetry {
                    used_bytes: 38_654_705_664.0,
                    limit_bytes: 42_949_672_960.0,
                    peak_bytes: 39_000_000_000.0,
                    system_cache_bytes: 2_147_483_648.0,
                    usage_percent: commit_pct,
                }),
            },
            gpu: None,
            sensor_status: SensorStatus::Running {
                provider: SensorProviderKind::Hwinfo,
                detail: "Connected".to_string(),
            },
            uptime_seconds: 1200.0,
            timestamp_ms,
        };
        let fps = FpsSnapshot {
            enabled: false,
            status: FpsState::Disabled,
            provider: FpsProviderKind::None,
            presentmon_available: true,
            sample: None,
        };

        // Calm tick incurs zero process sampling.
        assert!(!process_flight_recorder_tick(
            &module.flight_recorder,
            flight_reader.as_ref(),
            &make_spike_tick(1_765_200_000_000.0, 50.0),
            &fps,
        ));
        assert_eq!(flight_reader.sample_calls.load(Ordering::SeqCst), 0);

        // Tick 1 spike primes baseline once; no incident recorded yet.
        assert!(!process_flight_recorder_tick(
            &module.flight_recorder,
            flight_reader.as_ref(),
            &make_spike_tick(1_765_200_001_000.0, 95.5),
            &fps,
        ));
        assert_eq!(flight_reader.sample_calls.load(Ordering::SeqCst), 1);
        assert!(module.cached_incidents().is_empty());

        // Tick 2 spike confirms, captures culprits, and resets baseline immediately.
        assert!(process_flight_recorder_tick(
            &module.flight_recorder,
            flight_reader.as_ref(),
            &make_spike_tick(1_765_200_002_000.0, 96.0),
            &fps,
        ));
        assert_eq!(flight_reader.sample_calls.load(Ordering::SeqCst), 2);
        assert_eq!(flight_reader.reset_calls.load(Ordering::SeqCst), 1);

        let incidents = module.cached_incidents();
        assert_eq!(incidents.len(), 1);
        assert_eq!(incidents[0].top_cpu[0].name, "rustc.exe");
        assert_eq!(incidents[0].top_memory[0].name, "rustc.exe");

        // Render report in memory without disk writes.
        let md = module
            .render_incidents_report(Some(incidents[0].id), IncidentExportFormat::Markdown)
            .unwrap();
        assert!(md.contains("rustc.exe"));

        // Save dialog cancel -> Ok(None), zero disk writes, zero audit entries.
        let cancelled = module
            .save_incidents_report_with_picker(
                Some(incidents[0].id),
                IncidentExportFormat::Markdown,
                |_, _, _, _| Ok(None),
            )
            .unwrap();
        assert!(cancelled.is_none());
        assert!(ctx.audit_log.recent(10).unwrap().is_empty());

        // Save dialog confirm -> writes file and logs AuditEntry.
        let out_file = dir.path().join("exported-incident.json");
        let out_str = out_file.to_string_lossy().into_owned();
        let saved = module
            .save_incidents_report_with_picker(
                None,
                IncidentExportFormat::Json,
                move |default_name, _, _, ext| {
                    assert_eq!(default_name, "caliber-incidents-session.json");
                    assert_eq!(ext, "json");
                    Ok(Some(out_str.clone()))
                },
            )
            .unwrap();
        assert_eq!(saved.as_deref(), Some(out_file.to_string_lossy().as_ref()));
        let saved_json: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&out_file).unwrap()).unwrap();
        assert_eq!(saved_json["schemaVersion"], serde_json::json!(1));

        let audits = ctx.audit_log.recent(10).unwrap();
        assert_eq!(audits.len(), 1);
        assert_eq!(audits[0].module, "monitor");
        assert_eq!(audits[0].action, "flight_recorder.export");
        assert_eq!(audits[0].outcome, AuditOutcome::Success);

        // Clear empties incidents while keeping cooldown intact.
        module.clear_incidents().unwrap();
        assert!(module.cached_incidents().is_empty());
        assert!(!process_flight_recorder_tick(
            &module.flight_recorder,
            flight_reader.as_ref(),
            &make_spike_tick(1_765_200_005_000.0, 96.0),
            &fps,
        ));
        assert_eq!(flight_reader.sample_calls.load(Ordering::SeqCst), 2);

        // Stop wipes everything and resets flight_usage_reader.
        let resets_before_stop = flight_reader.reset_calls.load(Ordering::SeqCst);
        module.stop().unwrap();
        assert!(module.cached_incidents().is_empty());
        assert!(flight_reader.reset_calls.load(Ordering::SeqCst) > resets_before_stop);
    }

    #[test]
    fn health_does_not_block_while_stopping_prometheus_with_slow_client() {
        use std::io::Write as _;
        use std::net::TcpStream;
        use std::time::{Duration, Instant};

        let listener = TcpListener::bind("127.0.0.1:0").expect("bind free port");
        let port = listener.local_addr().expect("local_addr").port();
        drop(listener);

        let dir = TempDir::new().unwrap();
        let ctx = ModuleContext {
            event_bus: EventBus::new(16),
            audit_log: Arc::new(AuditLog::new(dir.path().join("audit.jsonl"))),
        };
        let cfg = MonitorConfig {
            prometheus_enabled: true,
            prometheus_port: port,
            fps_enabled: false,
            sensors_enabled: false,
            acpi_thermal_fallback: false,
            ..MonitorConfig::default()
        };
        let module = Arc::new(MonitorModule::with_config(cfg.clone()));
        module.start(&ctx).unwrap();
        assert!(module.has_active_workers());

        // Hold a partial HTTP request open so PrometheusServer::stop() waits on IO_TIMEOUT_SLICE.
        let mut slow_client = TcpStream::connect(("127.0.0.1", port)).expect("connect slow client");
        slow_client.write_all(b"GET /met").expect("write partial");
        std::thread::sleep(Duration::from_millis(60));

        let module_for_disable = Arc::clone(&module);
        let mut next_cfg = cfg;
        next_cfg.prometheus_enabled = false;
        let disable_handle = std::thread::spawn(move || module_for_disable.update_config(next_cfg));

        std::thread::sleep(Duration::from_millis(30));
        let health_t0 = Instant::now();
        let _health = module.health();
        let health_elapsed = health_t0.elapsed();

        disable_handle.join().unwrap().unwrap();
        drop(slow_client);

        assert!(
            health_elapsed < Duration::from_millis(25),
            "MonitorModule::health() blocked for {:?} while stopping Prometheus",
            health_elapsed
        );
        module.stop().unwrap();
        assert!(!module.has_active_workers());
    }
}
