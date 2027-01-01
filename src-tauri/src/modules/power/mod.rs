pub mod keep_awake;
pub mod smart_idle;
pub mod telemetry;
pub mod types;

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, RwLock, RwLockReadGuard, RwLockWriteGuard};
use std::time::{Duration, Instant};

use crate::core::audit::{AuditEntry, AuditOutcome, UndoAction};
use crate::core::config::{PowerConfig, SmartIdleAction, SmartIdleConfig};
use crate::core::error::AppError;
use crate::core::event_bus::CoreEvent;
use crate::core::module::{Module, ModuleContext, ModuleHealth, ModuleId, ModuleLifecycle};
use crate::core::platform::power::{
    PowerPlatform, RawExecutionState, SystemPowerPlatform, normalize_guid,
};
use crate::modules::power::keep_awake::KeepAwakeController;
use crate::modules::power::smart_idle::SmartIdleController;
use crate::modules::power::telemetry::{build_battery_telemetry, resolve_sleep_lock_status};
use crate::modules::power::types::{
    BatteryTelemetry, KeepAwakeState, PowerPlan, PowerSnapshot, PowerTelemetry,
    SmartIdleDryRunResult,
};

const TELEMETRY_CACHE_TTL: Duration = Duration::from_millis(800);

#[derive(Debug, Clone)]
struct RawTelemetryCache {
    battery: BatteryTelemetry,
    exec_state: Result<RawExecutionState, String>,
}

struct TelemetryCache {
    entry: Mutex<Option<(Instant, RawTelemetryCache)>>,
    generation: AtomicU64,
}

impl TelemetryCache {
    fn new() -> Self {
        Self {
            entry: Mutex::new(None),
            generation: AtomicU64::new(0),
        }
    }

    fn lock_entry(&self) -> MutexGuard<'_, Option<(Instant, RawTelemetryCache)>> {
        self.entry.lock().unwrap_or_else(|poisoned| {
            tracing::error!("PowerModule telemetry_cache lock poisoned; recovering");
            poisoned.into_inner()
        })
    }

    fn generation(&self) -> u64 {
        self.generation.load(Ordering::SeqCst)
    }

    fn invalidate(&self) {
        self.generation.fetch_add(1, Ordering::SeqCst);
        *self.lock_entry() = None;
    }

    fn get_fresh(&self) -> Option<RawTelemetryCache> {
        let guard = self.lock_entry();
        guard
            .as_ref()
            .filter(|(captured_at, _)| captured_at.elapsed() < TELEMETRY_CACHE_TTL)
            .map(|(_, entry)| entry.clone())
    }

    fn store_if_current(&self, expected_generation: u64, value: RawTelemetryCache) {
        let mut guard = self.lock_entry();
        if self.generation.load(Ordering::SeqCst) == expected_generation {
            *guard = Some((Instant::now(), value));
        }
    }
}

fn guids_match(left: &str, right: &str) -> bool {
    match (normalize_guid(left), normalize_guid(right)) {
        (Ok(a), Ok(b)) => a == b,
        _ => left.trim().eq_ignore_ascii_case(right.trim()),
    }
}

enum SmartIdleUpdateOutcome {
    Updated(ModuleContext, Box<PowerSnapshot>),
    DisabledAfterPersist(AppError),
    Failed(ModuleContext, AppError),
}

/// Power management module (`Keep Awake`, `Power Plan`, and `Smart Idle`).
///
/// Lock hierarchy (strictly acyclic with `AppRuntime` and `ModuleRegistry`):
/// `config_write_lock` -> `transition_lock` / `smart_idle_update_lock` -> `op_gate`
/// -> `{keep_awake, smart_idle, lifecycle, previous_plan, cached_snapshot, degraded_reason, telemetry_cache}`
/// -> `AuditLog` / `EventBus`.
///
/// Invariants:
/// - `PowerModule::stop()` never acquires `smart_idle_update_lock` (only `op_gate.write()`).
/// - `update_smart_idle_with_hooks()` never holds `op_gate` across `persist(...)`.
/// - `cached_snapshot()` stays strictly free of `op_gate` so the `EventBus` bridge never stalls.
/// - `telemetry_cache` is strictly a leaf lock and is NEVER held across `platform.*` I/O calls.
pub struct PowerModule {
    platform: Arc<dyn PowerPlatform>,
    lifecycle: ModuleLifecycle,
    op_gate: RwLock<()>,
    smart_idle_update_lock: Mutex<()>,
    keep_awake: Arc<KeepAwakeController>,
    smart_idle: Arc<SmartIdleController>,
    previous_plan: RwLock<Option<(String, String)>>,
    cached_snapshot: Arc<RwLock<Option<PowerSnapshot>>>,
    degraded_reason: RwLock<Option<String>>,
    telemetry_cache: Arc<TelemetryCache>,
}

impl PowerModule {
    pub fn new() -> Self {
        Self::with_platform_and_config(Arc::new(SystemPowerPlatform::new()), PowerConfig::default())
    }

    pub fn with_config(config: PowerConfig) -> Self {
        Self::with_platform_and_config(Arc::new(SystemPowerPlatform::new()), config)
    }

    pub fn with_platform_and_config(platform: Arc<dyn PowerPlatform>, config: PowerConfig) -> Self {
        let keep_awake = Arc::new(KeepAwakeController::new(
            Arc::clone(&platform),
            config.keep_display_on,
        ));
        let smart_idle = Arc::new(SmartIdleController::new(
            Arc::clone(&platform),
            config.smart_idle,
        ));

        Self {
            platform,
            lifecycle: ModuleLifecycle::new(),
            op_gate: RwLock::new(()),
            smart_idle_update_lock: Mutex::new(()),
            keep_awake,
            smart_idle,
            previous_plan: RwLock::new(None),
            cached_snapshot: Arc::new(RwLock::new(None)),
            degraded_reason: RwLock::new(None),
            telemetry_cache: Arc::new(TelemetryCache::new()),
        }
    }

    fn read_op_gate(&self) -> RwLockReadGuard<'_, ()> {
        self.op_gate.read().unwrap_or_else(|poisoned| {
            tracing::error!("PowerModule op_gate read lock poisoned; recovering");
            poisoned.into_inner()
        })
    }

    fn write_op_gate(&self) -> RwLockWriteGuard<'_, ()> {
        self.op_gate.write().unwrap_or_else(|poisoned| {
            tracing::error!("PowerModule op_gate write lock poisoned; recovering");
            poisoned.into_inner()
        })
    }

    fn lock_smart_idle_update(&self) -> MutexGuard<'_, ()> {
        self.smart_idle_update_lock
            .lock()
            .unwrap_or_else(|poisoned| {
                tracing::error!("PowerModule smart_idle_update_lock poisoned; recovering");
                poisoned.into_inner()
            })
    }

    fn invalidate_telemetry_cache(&self) {
        self.telemetry_cache.invalidate();
    }

    fn read_telemetry_with_cache(&self, force_refresh: bool) -> PowerTelemetry {
        let cached_raw = if force_refresh {
            None
        } else {
            self.telemetry_cache.get_fresh()
        };

        let raw = if let Some(entry) = cached_raw {
            entry
        } else {
            let expected_gen = self.telemetry_cache.generation();
            // Never hold `telemetry_cache` across Win32 platform I/O calls.
            let battery = build_battery_telemetry(&self.platform.read_battery_snapshot());
            let exec_state = self
                .platform
                .read_system_execution_state()
                .map_err(|err| err.message);
            let fresh = RawTelemetryCache {
                battery,
                exec_state,
            };
            self.telemetry_cache
                .store_if_current(expected_gen, fresh.clone());
            fresh
        };

        let keep_awake = self.keep_awake.state();
        let sleep_lock = resolve_sleep_lock_status(
            raw.exec_state.as_ref().copied().map_err(String::as_str),
            &keep_awake,
        );

        PowerTelemetry {
            battery: raw.battery,
            sleep_lock,
        }
    }

    #[cfg(test)]
    pub(crate) fn has_active_workers(&self) -> bool {
        self.keep_awake.is_worker_running() || self.smart_idle.is_watcher_running()
    }

    #[cfg(test)]
    pub(crate) fn is_smart_idle_watcher_running(&self) -> bool {
        self.smart_idle.is_watcher_running()
    }

    pub fn snapshot(&self) -> Result<PowerSnapshot, AppError> {
        let _op = self.read_op_gate();
        self.lifecycle.ensure_active("Power")?;
        Ok(self.refresh_snapshot())
    }

    pub fn telemetry(&self) -> Result<PowerTelemetry, AppError> {
        let _op = self.read_op_gate();
        self.lifecycle.ensure_active("Power")?;
        let telemetry = self.read_telemetry_with_cache(false);
        if let Ok(mut cache) = self.cached_snapshot.write()
            && let Some(cached) = cache.as_mut()
        {
            cached.battery = telemetry.battery.clone();
            cached.sleep_lock = telemetry.sleep_lock.clone();
        }
        Ok(telemetry)
    }

    pub fn cached_snapshot(&self) -> Option<PowerSnapshot> {
        if !self.lifecycle.is_active() {
            return None;
        }
        let mut snap = self.cached_snapshot.read().ok().and_then(|g| g.clone())?;
        snap.keep_awake = self.keep_awake.state();
        snap.smart_idle = self.smart_idle.status();
        if let Some(raw) = self.telemetry_cache.get_fresh() {
            snap.battery = raw.battery;
            snap.sleep_lock = resolve_sleep_lock_status(
                raw.exec_state.as_ref().copied().map_err(String::as_str),
                &snap.keep_awake,
            );
        }
        Some(snap)
    }

    pub fn keep_awake_state(&self) -> Option<KeepAwakeState> {
        if !self.lifecycle.is_active() {
            return None;
        }
        Some(self.keep_awake.state())
    }

    pub fn start_keep_awake(
        &self,
        duration_minutes: Option<u32>,
        keep_display_on: bool,
    ) -> Result<PowerSnapshot, AppError> {
        self.start_keep_awake_inner(None, duration_minutes, keep_display_on, true)
    }

    pub fn start_keep_awake_for_undo(
        &self,
        duration_minutes: Option<u32>,
        keep_display_on: bool,
    ) -> Result<PowerSnapshot, AppError> {
        self.start_keep_awake_inner(None, duration_minutes, keep_display_on, false)
    }

    #[cfg(test)]
    pub(crate) fn start_keep_awake_with_duration(
        &self,
        duration: Option<Duration>,
        duration_minutes: Option<u32>,
        keep_display_on: bool,
    ) -> Result<PowerSnapshot, AppError> {
        self.start_keep_awake_inner(duration, duration_minutes, keep_display_on, true)
    }

    fn build_keep_awake_expiry_callback(
        &self,
        ctx_for_expiry: ModuleContext,
    ) -> impl FnOnce() + Send + 'static {
        let platform_for_expiry = Arc::clone(&self.platform);
        let keep_awake_for_expiry = Arc::clone(&self.keep_awake);
        let telemetry_cache_for_expiry = Arc::clone(&self.telemetry_cache);
        let cached_snapshot_for_expiry = Arc::clone(&self.cached_snapshot);

        move || {
            // Invalidate stale pre-expiry execution-state cache and refresh `sleep_lock`
            // strictly using leaf locks (never `op_gate`, so `PowerModule::stop()` remains
            // deadlock-free when joining the Keep Awake worker).
            telemetry_cache_for_expiry.invalidate();
            let exec_state = platform_for_expiry
                .read_system_execution_state()
                .map_err(|err| err.message);
            let live_keep_awake = keep_awake_for_expiry.state();
            let fresh_sleep_lock = resolve_sleep_lock_status(
                exec_state.as_ref().copied().map_err(String::as_str),
                &live_keep_awake,
            );
            if let Ok(mut snap_guard) = cached_snapshot_for_expiry.write()
                && let Some(snap) = snap_guard.as_mut()
            {
                snap.keep_awake = live_keep_awake;
                snap.sleep_lock = fresh_sleep_lock;
            }

            ctx_for_expiry.record_audit(AuditEntry::new(
                "power",
                "keep_awake.stop",
                "expired",
                false,
                AuditOutcome::Success,
            ));
            ctx_for_expiry
                .event_bus
                .publish(CoreEvent::PowerStateChanged);
        }
    }

    pub fn set_keep_awake_display(&self, keep_display_on: bool) -> Result<PowerSnapshot, AppError> {
        let target_label = format!("display={keep_display_on}");

        let (ctx, result) = {
            let _op = self.read_op_gate();
            let ctx = self.lifecycle.ensure_active("Power")?;
            let on_expired = self.build_keep_awake_expiry_callback(ctx.clone());
            let outcome = self
                .keep_awake
                .update_keep_display_on(keep_display_on, on_expired)
                .map(|_| {
                    self.invalidate_telemetry_cache();
                    self.snapshot_with_cached_plans()
                });
            (ctx, outcome)
        };

        match result {
            Ok(snapshot) => {
                ctx.record_audit(AuditEntry::new(
                    "power",
                    "keep_awake.display",
                    target_label,
                    false,
                    AuditOutcome::Success,
                ));
                ctx.event_bus.publish(CoreEvent::PowerStateChanged);
                Ok(snapshot)
            }
            Err(err) => {
                ctx.record_audit(
                    AuditEntry::new(
                        "power",
                        "keep_awake.display",
                        target_label,
                        false,
                        AuditOutcome::Failed,
                    )
                    .with_error_code(err.code),
                );
                Err(err)
            }
        }
    }

    fn start_keep_awake_inner(
        &self,
        custom_duration: Option<Duration>,
        duration_minutes: Option<u32>,
        keep_display_on: bool,
        record_audit: bool,
    ) -> Result<PowerSnapshot, AppError> {
        let target_label = match duration_minutes {
            Some(mins) => format!("{mins}m (display={keep_display_on})"),
            None => format!("indefinite (display={keep_display_on})"),
        };

        let (ctx, result) = {
            let _op = self.read_op_gate();
            let ctx = self.lifecycle.ensure_active("Power")?;
            let on_expired = self.build_keep_awake_expiry_callback(ctx.clone());

            let start_result = match custom_duration {
                Some(dur) => self.keep_awake.start_with_duration(
                    Some(dur),
                    duration_minutes,
                    keep_display_on,
                    on_expired,
                ),
                None => self
                    .keep_awake
                    .start(duration_minutes, keep_display_on, on_expired),
            };

            let outcome = start_result.map(|_| {
                self.invalidate_telemetry_cache();
                self.snapshot_with_cached_plans()
            });
            (ctx, outcome)
        };

        match result {
            Ok(snapshot) => {
                if record_audit {
                    ctx.record_audit(
                        AuditEntry::new(
                            "power",
                            "keep_awake.start",
                            target_label,
                            false,
                            AuditOutcome::Success,
                        )
                        .with_undo_hint("Stop Keep Awake in Power or run 'awake off'")
                        .with_undo_action(UndoAction::StopKeepAwake),
                    );
                }
                ctx.event_bus.publish(CoreEvent::PowerStateChanged);
                Ok(snapshot)
            }
            Err(err) => {
                if record_audit {
                    ctx.record_audit(
                        AuditEntry::new(
                            "power",
                            "keep_awake.start",
                            target_label,
                            false,
                            AuditOutcome::Failed,
                        )
                        .with_error_code(err.code),
                    );
                }
                Err(err)
            }
        }
    }

    pub fn stop_keep_awake(&self) -> Result<PowerSnapshot, AppError> {
        let (_, snapshot) = self.stop_keep_awake_inner(true)?;
        Ok(snapshot)
    }

    pub fn stop_keep_awake_for_undo(&self) -> Result<bool, AppError> {
        let (was_active, _) = self.stop_keep_awake_inner(false)?;
        Ok(was_active)
    }

    fn stop_keep_awake_inner(&self, record_audit: bool) -> Result<(bool, PowerSnapshot), AppError> {
        let (ctx, was_active, snapshot) = {
            let _op = self.read_op_gate();
            let ctx = self.lifecycle.ensure_active("Power")?;
            let was_active = self.keep_awake.stop();
            self.invalidate_telemetry_cache();
            let snapshot = self.snapshot_with_cached_plans();
            (ctx, was_active, snapshot)
        };

        if record_audit && was_active {
            ctx.record_audit(AuditEntry::new(
                "power",
                "keep_awake.stop",
                "manual",
                false,
                AuditOutcome::Success,
            ));
        }
        ctx.event_bus.publish(CoreEvent::PowerStateChanged);
        Ok((was_active, snapshot))
    }

    pub fn switch_power_plan(&self, plan_guid: &str) -> Result<PowerSnapshot, AppError> {
        self.switch_power_plan_inner(plan_guid, true)
    }

    pub fn switch_power_plan_for_undo(&self, plan_guid: &str) -> Result<PowerSnapshot, AppError> {
        self.switch_power_plan_inner(plan_guid, false)
    }

    fn switch_power_plan_inner(
        &self,
        plan_guid: &str,
        record_audit: bool,
    ) -> Result<PowerSnapshot, AppError> {
        let normalized_target = normalize_guid(plan_guid).ok();
        let effective_guid = normalized_target.as_deref().unwrap_or(plan_guid);

        let (ctx, target_name, outcome) = {
            let _op = self.read_op_gate();
            let ctx = self.lifecycle.ensure_active("Power")?;

            // Windows or another program may have changed the plan since the last snapshot, and
            // Undo must return to the plan that is active now.
            let plans = self.platform.list_power_plans().unwrap_or_default();
            let prev_active = plans
                .iter()
                .find(|p| p.is_active)
                .map(|p| (p.guid.clone(), p.name.clone()));
            let target_name = plans
                .iter()
                .find(|p| guids_match(&p.guid, effective_guid))
                .map_or_else(|| effective_guid.to_string(), |p| p.name.clone());

            match self.platform.set_active_power_plan(effective_guid) {
                Ok(()) => {
                    let changed_plan = prev_active
                        .as_ref()
                        .is_some_and(|(prev_guid, _)| !guids_match(prev_guid, effective_guid));
                    if changed_plan
                        && let Some((prev_guid, prev_name)) = &prev_active
                        && let Ok(mut slot) = self.previous_plan.write()
                    {
                        *slot = Some((prev_guid.clone(), prev_name.clone()));
                    }
                    let undo_prev = if changed_plan { prev_active } else { None };
                    let snapshot = self.refresh_snapshot();
                    (ctx, target_name, Ok((snapshot, undo_prev)))
                }
                Err(err) => (ctx, target_name, Err(err)),
            }
        };

        match outcome {
            Ok((snapshot, undo_prev)) => {
                if record_audit {
                    let mut entry = AuditEntry::new(
                        "power",
                        "plan.switch",
                        format!("{target_name} ({effective_guid})"),
                        false,
                        AuditOutcome::Success,
                    );
                    if let Some((prev_guid, prev_name)) = undo_prev {
                        entry = entry
                            .with_undo_hint(format!("Switch back to {prev_name}"))
                            .with_undo_action(UndoAction::SwitchPowerPlan {
                                plan_guid: prev_guid,
                                plan_name: prev_name,
                            });
                    }
                    ctx.record_audit(entry);
                }
                ctx.event_bus.publish(CoreEvent::PowerStateChanged);
                Ok(snapshot)
            }
            Err(err) => {
                if record_audit {
                    ctx.record_audit(
                        AuditEntry::new(
                            "power",
                            "plan.switch",
                            format!("{target_name} ({effective_guid})"),
                            false,
                            AuditOutcome::Failed,
                        )
                        .with_error_code(err.code),
                    );
                }
                Err(err)
            }
        }
    }

    pub fn update_smart_idle(&self, config: SmartIdleConfig) -> Result<PowerSnapshot, AppError> {
        self.update_smart_idle_with_persist(config, |_| Ok(()))
    }

    pub fn update_smart_idle_with_persist<F>(
        &self,
        config: SmartIdleConfig,
        persist: F,
    ) -> Result<PowerSnapshot, AppError>
    where
        F: FnMut(SmartIdleConfig) -> Result<(), AppError>,
    {
        self.update_smart_idle_with_hooks(config, persist, |ctx, enabled| {
            if enabled {
                self.start_smart_idle_watcher(ctx)
            } else {
                self.smart_idle.stop_watcher();
                Ok(())
            }
        })
    }

    fn update_smart_idle_with_hooks<FPersist, FWatcher>(
        &self,
        config: SmartIdleConfig,
        mut persist: FPersist,
        mut sync_watcher: FWatcher,
    ) -> Result<PowerSnapshot, AppError>
    where
        FPersist: FnMut(SmartIdleConfig) -> Result<(), AppError>,
        FWatcher: FnMut(&ModuleContext, bool) -> Result<(), AppError>,
    {
        let sanitized = config.sanitized();
        let target = format!(
            "enabled={}, idle={}m, cpu<={}%, net<={}KB/s, action={:?}",
            sanitized.enabled,
            sanitized.idle_minutes,
            sanitized.max_cpu_percent,
            sanitized.max_net_kbps,
            sanitized.action
        );

        let outcome = {
            let _update_guard = self.lock_smart_idle_update();

            // Pre-check active state and read previous config under a brief `op_gate.read()`
            // that drops BEFORE `persist(...)` so `op_gate` is never held across persistence.
            let (initial_ctx, previous) = {
                let _op = self.read_op_gate();
                let ctx = self.lifecycle.ensure_active("Power")?;
                let previous = self.smart_idle.status().config;
                (ctx, previous)
            };

            if let Err(persist_err) = persist(sanitized.clone()) {
                SmartIdleUpdateOutcome::Failed(initial_ctx, persist_err)
            } else {
                // Re-acquire `op_gate.read()` and re-verify active state against concurrent
                // `stop()`/`shutdown()` before mutating live Smart Idle state or spawning threads.
                let apply_result = {
                    let _op = self.read_op_gate();
                    match self.lifecycle.ensure_active("Power") {
                        Ok(ctx) => {
                            let _status = self.smart_idle.update_config(sanitized.clone());
                            match sync_watcher(&ctx, sanitized.enabled) {
                                Ok(()) => {
                                    let snapshot = self.snapshot_with_cached_plans();
                                    SmartIdleUpdateOutcome::Updated(ctx, Box::new(snapshot))
                                }
                                Err(watcher_err) => {
                                    self.smart_idle.update_config(previous.clone());
                                    let _ = sync_watcher(&ctx, previous.enabled);
                                    SmartIdleUpdateOutcome::Failed(ctx, watcher_err)
                                }
                            }
                        }
                        Err(disabled_err) => {
                            SmartIdleUpdateOutcome::DisabledAfterPersist(disabled_err)
                        }
                    }
                };

                // `op_gate.read()` is dropped before any rollback `persist(previous)`.
                match &apply_result {
                    SmartIdleUpdateOutcome::Updated(_, _) => apply_result,
                    SmartIdleUpdateOutcome::DisabledAfterPersist(_)
                    | SmartIdleUpdateOutcome::Failed(_, _) => {
                        if let Err(rollback_err) = persist(previous) {
                            tracing::error!(
                                error = %rollback_err,
                                "Failed to roll back Smart Idle config after update failure"
                            );
                        }
                        apply_result
                    }
                }
            }
        };

        match outcome {
            SmartIdleUpdateOutcome::Updated(ctx, snapshot) => {
                ctx.record_audit(AuditEntry::new(
                    "power",
                    "smart_idle.update",
                    target,
                    false,
                    AuditOutcome::Success,
                ));
                ctx.event_bus.publish(CoreEvent::PowerStateChanged);
                Ok(*snapshot)
            }
            SmartIdleUpdateOutcome::Failed(ctx, err) => {
                ctx.record_audit(
                    AuditEntry::new(
                        "power",
                        "smart_idle.update",
                        target,
                        false,
                        AuditOutcome::Failed,
                    )
                    .with_error_code(err.code),
                );
                Err(err)
            }
            SmartIdleUpdateOutcome::DisabledAfterPersist(err) => Err(err),
        }
    }

    pub fn cancel_smart_idle_countdown(&self) -> Result<PowerSnapshot, AppError> {
        let (ctx, cancelled, snapshot) = {
            let _op = self.read_op_gate();
            let ctx = self.lifecycle.ensure_active("Power")?;
            let cancelled = self.smart_idle.cancel_countdown();
            let snapshot = self.snapshot_with_cached_plans();
            (ctx, cancelled, snapshot)
        };

        if cancelled {
            ctx.record_audit(AuditEntry::new(
                "power",
                "smart_idle.cancel",
                "countdown",
                false,
                AuditOutcome::Success,
            ));
        }
        ctx.event_bus.publish(CoreEvent::PowerStateChanged);
        Ok(snapshot)
    }

    pub fn run_smart_idle_dry_run(&self) -> Result<SmartIdleDryRunResult, AppError> {
        let (ctx, result) = {
            let _op = self.read_op_gate();
            let ctx = self.lifecycle.ensure_active("Power")?;
            let result = self.smart_idle.dry_run(self.keep_awake.is_active())?;
            (ctx, result)
        };
        ctx.record_audit(AuditEntry::new(
            "power",
            "smart_idle.dry_run",
            format!("{:?}: {}", result.action, result.summary),
            true,
            AuditOutcome::DryRun,
        ));
        Ok(result)
    }

    fn start_smart_idle_watcher(&self, ctx: &ModuleContext) -> Result<(), AppError> {
        let keep_awake = Arc::clone(&self.keep_awake);
        let ctx_state = ctx.clone();
        let ctx_trigger = ctx.clone();

        self.smart_idle.start_watcher(
            move || keep_awake.is_active(),
            move || {
                ctx_state.event_bus.publish(CoreEvent::PowerStateChanged);
            },
            move |action: SmartIdleAction, result: Result<(), AppError>| {
                let entry = match result {
                    Ok(()) => AuditEntry::new(
                        "power",
                        "smart_idle.trigger",
                        format!("{action:?}"),
                        false,
                        AuditOutcome::Success,
                    ),
                    Err(err) => AuditEntry::new(
                        "power",
                        "smart_idle.trigger",
                        format!("{action:?}"),
                        false,
                        AuditOutcome::Failed,
                    )
                    .with_error_code(err.code),
                };
                ctx_trigger.record_audit(entry);
            },
        )
    }

    fn snapshot_with_cached_plans(&self) -> PowerSnapshot {
        let keep_awake = self.keep_awake.state();
        let smart_idle = self.smart_idle.status();
        let telemetry = self.read_telemetry_with_cache(false);

        if let Ok(mut cache) = self.cached_snapshot.write()
            && let Some(cached) = cache.as_mut()
        {
            cached.keep_awake = keep_awake;
            cached.smart_idle = smart_idle;
            cached.battery = telemetry.battery;
            cached.sleep_lock = telemetry.sleep_lock;
            return cached.clone();
        }

        self.refresh_snapshot()
    }

    fn refresh_snapshot(&self) -> PowerSnapshot {
        let (plans, plans_error) = match self.platform.list_power_plans() {
            Ok(raw) => {
                if let Ok(mut degraded) = self.degraded_reason.write() {
                    *degraded = None;
                }
                let mapped: Vec<PowerPlan> = raw.into_iter().map(PowerPlan::from).collect();
                (mapped, None)
            }
            Err(err) => {
                let msg = err.message.clone();
                if let Ok(mut degraded) = self.degraded_reason.write() {
                    *degraded = Some(msg.clone());
                }
                (Vec::new(), Some(msg))
            }
        };

        let active_plan_guid = plans.iter().find(|p| p.is_active).map(|p| p.guid.clone());
        let modern_standby_limited = plans_error.is_none() && plans.len() <= 1;
        let (previous_plan_guid, previous_plan_name) = self
            .previous_plan
            .read()
            .ok()
            .and_then(|g| g.clone())
            .map_or((None, None), |(g, n)| (Some(g), Some(n)));

        let telemetry = self.read_telemetry_with_cache(false);

        let snapshot = PowerSnapshot {
            keep_awake: self.keep_awake.state(),
            plans,
            active_plan_guid,
            previous_plan_guid,
            previous_plan_name,
            modern_standby_limited,
            plans_error,
            smart_idle: self.smart_idle.status(),
            battery: telemetry.battery,
            sleep_lock: telemetry.sleep_lock,
        };

        if let Ok(mut cache) = self.cached_snapshot.write() {
            *cache = Some(snapshot.clone());
        }

        snapshot
    }
}

impl Default for PowerModule {
    fn default() -> Self {
        Self::new()
    }
}

impl Module for PowerModule {
    fn id(&self) -> ModuleId {
        ModuleId::Power
    }

    fn start(&self, ctx: &ModuleContext) -> Result<(), AppError> {
        let _op = self.write_op_gate();
        if self.smart_idle.status().config.enabled {
            self.start_smart_idle_watcher(ctx)?;
        }
        let _ = self.refresh_snapshot();
        self.lifecycle.start(ctx);
        Ok(())
    }

    fn stop(&self) -> Result<(), AppError> {
        // Intentionally acquires only `op_gate.write()` (never `smart_idle_update_lock`)
        // so the lock hierarchy remains strictly acyclic even when `shutdown()` races with
        // `AppRuntime::update_smart_idle()`.
        let (ctx, was_awake) = {
            let _op = self.write_op_gate();
            let ctx = self.lifecycle.context();
            self.smart_idle.stop_watcher();
            self.smart_idle.reset_runtime_state();
            let was_awake = self.keep_awake.stop();
            self.platform.reset_baselines();
            self.invalidate_telemetry_cache();
            self.lifecycle.stop();
            if let Ok(mut cache) = self.cached_snapshot.write() {
                *cache = None;
            }
            if let Ok(mut degraded) = self.degraded_reason.write() {
                *degraded = None;
            }
            (ctx, was_awake)
        };
        if was_awake && let Some(ctx) = ctx {
            ctx.record_audit(AuditEntry::new(
                "power",
                "keep_awake.stop",
                "module_stop",
                false,
                AuditOutcome::Success,
            ));
        }
        Ok(())
    }

    fn health(&self) -> ModuleHealth {
        if !self.lifecycle.is_active() {
            return ModuleHealth::Disabled;
        }
        if let Ok(degraded) = self.degraded_reason.read()
            && let Some(reason) = degraded.clone()
        {
            return ModuleHealth::Degraded { reason };
        }
        ModuleHealth::Running
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    use tempfile::TempDir;

    use crate::core::audit::AuditLog;
    use crate::core::error::ErrorCode;
    use crate::core::event_bus::EventBus;
    use crate::core::platform::power::{
        IdleMetricsSample, RawBatterySnapshot, RawExecutionState, RawPowerPlan,
        RawSystemPowerStatus,
    };
    use crate::modules::power::types::{
        BatteryAvailability, GUID_BALANCED, GUID_HIGH_PERFORMANCE, GUID_POWER_SAVER, KeepAwakeMode,
        PowerPlanKind, SleepLockState,
    };

    use super::*;

    struct MockPowerPlatform {
        plans: Mutex<Vec<RawPowerPlan>>,
        deny_switch: AtomicBool,
        fail_list: AtomicBool,
        list_calls: AtomicUsize,
        dry_run_calls: AtomicUsize,
        reset_calls: AtomicUsize,
        battery_snapshot: Mutex<RawBatterySnapshot>,
        exec_state: Mutex<Result<RawExecutionState, String>>,
        battery_read_calls: AtomicUsize,
        exec_state_calls: AtomicUsize,
        mirror_exec_state: AtomicBool,
        release_gate: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
    }

    impl MockPowerPlatform {
        fn new_two_plans() -> Self {
            Self {
                plans: Mutex::new(vec![
                    RawPowerPlan {
                        guid: GUID_BALANCED.into(),
                        name: "Balanced".into(),
                        is_active: true,
                    },
                    RawPowerPlan {
                        guid: GUID_HIGH_PERFORMANCE.into(),
                        name: "High performance".into(),
                        is_active: false,
                    },
                ]),
                deny_switch: AtomicBool::new(false),
                fail_list: AtomicBool::new(false),
                list_calls: AtomicUsize::new(0),
                dry_run_calls: AtomicUsize::new(0),
                reset_calls: AtomicUsize::new(0),
                battery_snapshot: Mutex::new(RawBatterySnapshot {
                    system_power: Some(RawSystemPowerStatus {
                        ac_line_status: 1,
                        battery_flag: 128,
                        battery_life_percent: 255,
                        battery_life_time_secs: u32::MAX,
                    }),
                    devices: Vec::new(),
                    device_interfaces_found: 0,
                    ioctl_error: None,
                }),
                exec_state: Mutex::new(Ok(RawExecutionState::default())),
                battery_read_calls: AtomicUsize::new(0),
                exec_state_calls: AtomicUsize::new(0),
                mirror_exec_state: AtomicBool::new(false),
                release_gate: Mutex::new(None),
            }
        }

        fn new_modern_standby_single_plan() -> Self {
            Self {
                plans: Mutex::new(vec![RawPowerPlan {
                    guid: GUID_BALANCED.into(),
                    name: "Balanced".into(),
                    is_active: true,
                }]),
                deny_switch: AtomicBool::new(false),
                fail_list: AtomicBool::new(false),
                list_calls: AtomicUsize::new(0),
                dry_run_calls: AtomicUsize::new(0),
                reset_calls: AtomicUsize::new(0),
                battery_snapshot: Mutex::new(RawBatterySnapshot::default()),
                exec_state: Mutex::new(Ok(RawExecutionState::default())),
                battery_read_calls: AtomicUsize::new(0),
                exec_state_calls: AtomicUsize::new(0),
                mirror_exec_state: AtomicBool::new(false),
                release_gate: Mutex::new(None),
            }
        }
    }

    impl PowerPlatform for MockPowerPlatform {
        fn set_thread_execution_state(
            &self,
            keep_system: bool,
            keep_display: bool,
        ) -> Result<(), AppError> {
            if !keep_system && let Some(rx) = self.release_gate.lock().unwrap().take() {
                let _ = rx.recv_timeout(Duration::from_secs(5));
            }
            if self.mirror_exec_state.load(Ordering::SeqCst) {
                *self.exec_state.lock().unwrap() = Ok(RawExecutionState {
                    system_required: keep_system,
                    display_required: keep_display,
                    away_mode_required: false,
                });
            }
            Ok(())
        }

        fn list_power_plans(&self) -> Result<Vec<RawPowerPlan>, AppError> {
            self.list_calls.fetch_add(1, Ordering::SeqCst);
            if self.fail_list.load(Ordering::SeqCst) {
                return Err(AppError::unavailable("PowerEnumerate unavailable"));
            }
            Ok(self.plans.lock().unwrap().clone())
        }

        fn set_active_power_plan(&self, guid: &str) -> Result<(), AppError> {
            if self.deny_switch.load(Ordering::SeqCst) {
                return Err(AppError::permission("Group Policy denied plan change"));
            }
            let mut plans = self.plans.lock().unwrap();
            for plan in plans.iter_mut() {
                plan.is_active = plan.guid.eq_ignore_ascii_case(guid);
            }
            Ok(())
        }

        fn sample_idle_metrics(&self) -> Result<IdleMetricsSample, AppError> {
            Ok(IdleMetricsSample {
                user_idle_seconds: 1200,
                cpu_percent: Some(3),
                net_kbps: Some(12),
            })
        }

        fn sample_idle_metrics_dry_run(&self) -> Result<IdleMetricsSample, AppError> {
            self.dry_run_calls.fetch_add(1, Ordering::SeqCst);
            Ok(IdleMetricsSample {
                user_idle_seconds: 1200,
                cpu_percent: Some(3),
                net_kbps: Some(12),
            })
        }

        fn reset_baselines(&self) {
            self.reset_calls.fetch_add(1, Ordering::SeqCst);
        }

        fn execute_idle_action(&self, _: SmartIdleAction) -> Result<(), AppError> {
            Ok(())
        }

        fn read_battery_snapshot(&self) -> RawBatterySnapshot {
            self.battery_read_calls.fetch_add(1, Ordering::SeqCst);
            self.battery_snapshot.lock().unwrap().clone()
        }

        fn read_system_execution_state(&self) -> Result<RawExecutionState, AppError> {
            self.exec_state_calls.fetch_add(1, Ordering::SeqCst);
            match self.exec_state.lock().unwrap().clone() {
                Ok(state) => Ok(state),
                Err(msg) => Err(AppError::unavailable(msg)),
            }
        }
    }

    fn make_ctx(dir: &TempDir) -> ModuleContext {
        ModuleContext {
            event_bus: EventBus::default(),
            audit_log: Arc::new(AuditLog::new(dir.path().join("audit.jsonl"))),
        }
    }

    #[test]
    fn disabled_power_module_refuses_commands_with_module_disabled_error() {
        let platform = Arc::new(MockPowerPlatform::new_two_plans());
        let module = PowerModule::with_platform_and_config(platform, PowerConfig::default());

        assert_eq!(module.health(), ModuleHealth::Disabled);
        let err = module.snapshot().unwrap_err();
        assert_eq!(err.code, ErrorCode::ModuleDisabled);
    }

    #[test]
    fn switch_plan_records_previous_plan_undo_and_audit_entry() {
        let dir = TempDir::new().unwrap();
        let ctx = make_ctx(&dir);
        let platform = Arc::new(MockPowerPlatform::new_two_plans());
        let module = PowerModule::with_platform_and_config(platform, PowerConfig::default());
        module.start(&ctx).unwrap();

        let snap = module.switch_power_plan(GUID_HIGH_PERFORMANCE).unwrap();
        assert_eq!(
            snap.active_plan_guid.as_deref(),
            Some(GUID_HIGH_PERFORMANCE)
        );
        assert_eq!(snap.previous_plan_guid.as_deref(), Some(GUID_BALANCED));
        assert_eq!(snap.previous_plan_name.as_deref(), Some("Balanced"));
        assert!(!snap.modern_standby_limited);
        assert_eq!(snap.plans[1].kind, PowerPlanKind::HighPerformance);

        let audit = ctx.audit_log.recent(5).unwrap();
        assert_eq!(audit.len(), 1);
        assert_eq!(audit[0].action, "plan.switch");
        assert_eq!(audit[0].outcome, AuditOutcome::Success);
        assert_eq!(
            audit[0].undo_hint.as_deref(),
            Some("Switch back to Balanced")
        );
    }

    #[test]
    fn undo_returns_to_a_plan_that_was_activated_outside_caliber() {
        let dir = TempDir::new().unwrap();
        let ctx = make_ctx(&dir);
        let platform = Arc::new(MockPowerPlatform::new_two_plans());
        platform.plans.lock().unwrap().push(RawPowerPlan {
            guid: GUID_POWER_SAVER.into(),
            name: "Power saver".into(),
            is_active: false,
        });
        let module =
            PowerModule::with_platform_and_config(platform.clone(), PowerConfig::default());
        module.start(&ctx).unwrap();

        // The user, or a tool of the PC maker, changes the plan while Caliber runs.
        platform
            .set_active_power_plan(GUID_HIGH_PERFORMANCE)
            .unwrap();

        let snap = module.switch_power_plan(GUID_POWER_SAVER).unwrap();
        assert_eq!(
            snap.previous_plan_guid.as_deref(),
            Some(GUID_HIGH_PERFORMANCE)
        );
        let audit = ctx.audit_log.recent(1).unwrap();
        assert_eq!(
            audit[0].undo_action,
            Some(UndoAction::SwitchPowerPlan {
                plan_guid: GUID_HIGH_PERFORMANCE.into(),
                plan_name: "High performance".into(),
            })
        );
    }

    #[test]
    fn permission_denied_on_plan_switch_records_failed_audit_and_propagates_error() {
        let dir = TempDir::new().unwrap();
        let ctx = make_ctx(&dir);
        let platform = Arc::new(MockPowerPlatform::new_two_plans());
        platform.deny_switch.store(true, Ordering::SeqCst);

        let module = PowerModule::with_platform_and_config(platform, PowerConfig::default());
        module.start(&ctx).unwrap();

        let err = module.switch_power_plan(GUID_HIGH_PERFORMANCE).unwrap_err();
        assert_eq!(err.code, ErrorCode::PermissionDenied);

        let audit = ctx.audit_log.recent(5).unwrap();
        assert_eq!(audit.len(), 1);
        assert_eq!(audit[0].outcome, AuditOutcome::Failed);
        assert_eq!(audit[0].error_code, Some(ErrorCode::PermissionDenied));
    }

    #[test]
    fn detects_modern_standby_and_degraded_plan_enumeration() {
        let dir = TempDir::new().unwrap();
        let ctx = make_ctx(&dir);

        let s0ix = Arc::new(MockPowerPlatform::new_modern_standby_single_plan());
        let mod_s0ix = PowerModule::with_platform_and_config(s0ix, PowerConfig::default());
        mod_s0ix.start(&ctx).unwrap();
        let snap = mod_s0ix.snapshot().unwrap();
        assert!(snap.modern_standby_limited);
        assert_eq!(mod_s0ix.health(), ModuleHealth::Running);

        let broken = Arc::new(MockPowerPlatform::new_two_plans());
        broken.fail_list.store(true, Ordering::SeqCst);
        let mod_broken = PowerModule::with_platform_and_config(broken, PowerConfig::default());
        mod_broken.start(&ctx).unwrap();
        assert!(matches!(mod_broken.health(), ModuleHealth::Degraded { .. }));
    }

    #[test]
    fn stop_releases_active_keep_awake_resets_baselines_and_logs_audit() {
        let dir = TempDir::new().unwrap();
        let ctx = make_ctx(&dir);
        let platform = Arc::new(MockPowerPlatform::new_two_plans());
        let module =
            PowerModule::with_platform_and_config(platform.clone(), PowerConfig::default());
        module.start(&ctx).unwrap();

        let snap = module.start_keep_awake(Some(60), true).unwrap();
        assert!(snap.keep_awake.active);

        module.stop().unwrap();
        assert_eq!(module.health(), ModuleHealth::Disabled);
        assert_eq!(platform.reset_calls.load(Ordering::SeqCst), 1);

        let entries = ctx.audit_log.recent(5).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].action, "keep_awake.stop");
        assert_eq!(entries[0].target, "module_stop");
    }

    #[test]
    fn dry_run_uses_isolated_dry_run_metrics_sampler() {
        let dir = TempDir::new().unwrap();
        let ctx = make_ctx(&dir);
        let platform = Arc::new(MockPowerPlatform::new_two_plans());
        let module =
            PowerModule::with_platform_and_config(platform.clone(), PowerConfig::default());
        module.start(&ctx).unwrap();

        let result = module.run_smart_idle_dry_run().unwrap();
        assert!(result.would_trigger);
        assert_eq!(platform.dry_run_calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn dry_run_honors_sleep_locks_held_by_other_apps() {
        const SYSTEM: RawExecutionState = RawExecutionState {
            system_required: true,
            display_required: false,
            away_mode_required: false,
        };
        const DISPLAY: RawExecutionState = RawExecutionState {
            system_required: false,
            display_required: true,
            away_mode_required: false,
        };
        const AWAY: RawExecutionState = RawExecutionState {
            system_required: false,
            display_required: false,
            away_mode_required: true,
        };
        let unreadable = || Err("ntstatus=0xc0000001".to_string());

        let cases = [
            (SmartIdleAction::Sleep, Ok(SYSTEM), false),
            (SmartIdleAction::Sleep, Ok(DISPLAY), false),
            (SmartIdleAction::Sleep, Ok(AWAY), false),
            (SmartIdleAction::Sleep, unreadable(), false),
            (
                SmartIdleAction::Sleep,
                Ok(RawExecutionState::default()),
                true,
            ),
            // Background audio holds only a system lock, so blanking the display is still fine.
            (SmartIdleAction::DisplayOff, Ok(SYSTEM), true),
            (SmartIdleAction::DisplayOff, Ok(AWAY), true),
            (SmartIdleAction::DisplayOff, Ok(DISPLAY), false),
            (SmartIdleAction::DisplayOff, unreadable(), false),
        ];

        for (action, exec_state, expected) in cases {
            let dir = TempDir::new().unwrap();
            let ctx = make_ctx(&dir);
            let platform = Arc::new(MockPowerPlatform::new_two_plans());
            *platform.exec_state.lock().unwrap() = exec_state.clone();
            let config = PowerConfig {
                smart_idle: SmartIdleConfig {
                    action,
                    ..SmartIdleConfig::default()
                },
                ..PowerConfig::default()
            };
            let module = PowerModule::with_platform_and_config(platform, config);
            module.start(&ctx).unwrap();

            let result = module.run_smart_idle_dry_run().unwrap();
            assert_eq!(
                result.would_trigger, expected,
                "action={action:?} exec_state={exec_state:?} summary={}",
                result.summary
            );
        }
    }

    #[test]
    fn update_smart_idle_with_persist_rejects_when_disabled_without_calling_persist() {
        let dir = TempDir::new().unwrap();
        let ctx = make_ctx(&dir);
        let platform = Arc::new(MockPowerPlatform::new_two_plans());
        let module = PowerModule::with_platform_and_config(platform, PowerConfig::default());

        let mut persist_calls = 0_u32;
        let err = module
            .update_smart_idle_with_persist(
                SmartIdleConfig {
                    enabled: true,
                    idle_minutes: 25,
                    max_cpu_percent: 15,
                    max_net_kbps: 100,
                    action: SmartIdleAction::Sleep,
                },
                |_| {
                    persist_calls += 1;
                    Ok(())
                },
            )
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::ModuleDisabled);
        assert_eq!(persist_calls, 0);
        assert!(ctx.audit_log.recent(5).unwrap().is_empty());
    }

    #[test]
    fn update_smart_idle_with_persist_does_not_mutate_engine_when_persist_fails() {
        let dir = TempDir::new().unwrap();
        let ctx = make_ctx(&dir);
        let platform = Arc::new(MockPowerPlatform::new_two_plans());
        let initial = PowerConfig::default();
        let module = PowerModule::with_platform_and_config(platform, initial.clone());
        module.start(&ctx).unwrap();

        let err = module
            .update_smart_idle_with_persist(
                SmartIdleConfig {
                    enabled: true,
                    idle_minutes: 30,
                    max_cpu_percent: 20,
                    max_net_kbps: 80,
                    action: SmartIdleAction::Sleep,
                },
                |_| {
                    Err(AppError::internal(
                        ErrorCode::ConfigIo,
                        "simulated disk full",
                    ))
                },
            )
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::ConfigIo);
        assert_eq!(
            module.snapshot().unwrap().smart_idle.config,
            initial.smart_idle
        );

        let audit = ctx.audit_log.recent(5).unwrap();
        assert_eq!(audit.len(), 1);
        assert_eq!(audit[0].action, "smart_idle.update");
        assert_eq!(audit[0].outcome, AuditOutcome::Failed);
        assert_eq!(audit[0].error_code, Some(ErrorCode::ConfigIo));
    }

    #[test]
    fn update_smart_idle_with_hooks_rolls_back_config_and_engine_on_watcher_failure() {
        let dir = TempDir::new().unwrap();
        let ctx = make_ctx(&dir);
        let platform = Arc::new(MockPowerPlatform::new_two_plans());
        let initial = PowerConfig::default();
        let module = PowerModule::with_platform_and_config(platform, initial.clone());
        module.start(&ctx).unwrap();

        let mut persisted_history: Vec<SmartIdleConfig> = Vec::new();
        let next_cfg = SmartIdleConfig {
            enabled: true,
            idle_minutes: 9999,
            max_cpu_percent: 200,
            max_net_kbps: 50,
            action: SmartIdleAction::Sleep,
        };
        let expected_sanitized = next_cfg.clone().sanitized();

        let err = module
            .update_smart_idle_with_hooks(
                next_cfg,
                |cfg| {
                    persisted_history.push(cfg);
                    Ok(())
                },
                |_ctx, enabled| {
                    if enabled {
                        Err(AppError::internal(
                            ErrorCode::Internal,
                            "simulated thread spawn failure",
                        ))
                    } else {
                        Ok(())
                    }
                },
            )
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::Internal);

        // First persisted the sanitized config, then rolled back to previous config.
        assert_eq!(
            persisted_history,
            vec![expected_sanitized, initial.smart_idle.clone()]
        );
        assert_eq!(
            module.snapshot().unwrap().smart_idle.config,
            initial.smart_idle
        );

        let audit = ctx.audit_log.recent(5).unwrap();
        assert_eq!(audit.len(), 1);
        assert_eq!(audit[0].action, "smart_idle.update");
        assert_eq!(audit[0].outcome, AuditOutcome::Failed);
    }

    #[test]
    fn keep_awake_and_smart_idle_actions_do_not_reenumerate_power_plans() {
        let dir = TempDir::new().unwrap();
        let ctx = make_ctx(&dir);
        let platform = Arc::new(MockPowerPlatform::new_two_plans());
        let module =
            PowerModule::with_platform_and_config(platform.clone(), PowerConfig::default());
        module.start(&ctx).unwrap();

        // start() enumerated plans once to populate cached_snapshot.
        assert_eq!(platform.list_calls.load(Ordering::SeqCst), 1);

        let snap = module.start_keep_awake(Some(15), true).unwrap();
        assert!(snap.keep_awake.active);
        let snap = module.stop_keep_awake().unwrap();
        assert!(!snap.keep_awake.active);
        let snap = module
            .update_smart_idle(SmartIdleConfig {
                enabled: false,
                idle_minutes: 20,
                max_cpu_percent: 15,
                max_net_kbps: 75,
                action: SmartIdleAction::DisplayOff,
            })
            .unwrap();
        assert_eq!(snap.smart_idle.config.idle_minutes, 20);
        let _ = module.cancel_smart_idle_countdown().unwrap();

        assert_eq!(
            platform.list_calls.load(Ordering::SeqCst),
            1,
            "Keep Awake and Smart Idle actions must use cached power plans without calling list_power_plans()"
        );
    }

    #[test]
    fn switch_power_plan_normalizes_braced_guids() {
        let dir = TempDir::new().unwrap();
        let ctx = make_ctx(&dir);
        let platform = Arc::new(MockPowerPlatform::new_two_plans());
        let module = PowerModule::with_platform_and_config(platform, PowerConfig::default());
        module.start(&ctx).unwrap();

        // Switching to the already-active plan using braced uppercase GUID must not set previous_plan
        // to itself.
        let braced_balanced = format!("{{{}}}", GUID_BALANCED.to_uppercase());
        let snap = module.switch_power_plan(&braced_balanced).unwrap();
        assert_eq!(snap.previous_plan_guid, None);

        // Switching to High Performance via braced uppercase GUID resolves its friendly name.
        let braced_hp = format!("{{{}}}", GUID_HIGH_PERFORMANCE.to_uppercase());
        let snap = module.switch_power_plan(&braced_hp).unwrap();
        assert_eq!(
            snap.active_plan_guid.as_deref(),
            Some(GUID_HIGH_PERFORMANCE)
        );
        assert_eq!(snap.previous_plan_guid.as_deref(), Some(GUID_BALANCED));

        let audit = ctx.audit_log.recent(5).unwrap();
        assert!(
            audit[0].target.starts_with("High performance "),
            "Expected friendly plan name, got: {}",
            audit[0].target
        );
    }

    #[test]
    fn stop_serializes_with_in_flight_start_keep_awake_leaving_zero_workers_and_empty_cache() {
        use std::sync::mpsc;
        use std::thread;
        use std::time::Duration;

        struct BlockingKeepAwakePlatform {
            entered_tx: Mutex<Option<mpsc::Sender<()>>>,
            release_rx: Mutex<Option<mpsc::Receiver<()>>>,
            active_exec_states: AtomicUsize,
        }

        impl PowerPlatform for BlockingKeepAwakePlatform {
            fn set_thread_execution_state(
                &self,
                keep_system: bool,
                _keep_display: bool,
            ) -> Result<(), AppError> {
                if keep_system {
                    if let Some(tx) = self.entered_tx.lock().unwrap().take() {
                        let _ = tx.send(());
                    }
                    if let Some(rx) = self.release_rx.lock().unwrap().take() {
                        let _ = rx.recv_timeout(Duration::from_secs(5));
                    }
                    self.active_exec_states.fetch_add(1, Ordering::SeqCst);
                } else {
                    self.active_exec_states.fetch_sub(1, Ordering::SeqCst);
                }
                Ok(())
            }

            fn list_power_plans(&self) -> Result<Vec<RawPowerPlan>, AppError> {
                Ok(vec![RawPowerPlan {
                    guid: GUID_BALANCED.into(),
                    name: "Balanced".into(),
                    is_active: true,
                }])
            }

            fn set_active_power_plan(&self, _guid: &str) -> Result<(), AppError> {
                Ok(())
            }

            fn sample_idle_metrics(&self) -> Result<IdleMetricsSample, AppError> {
                Ok(IdleMetricsSample {
                    user_idle_seconds: 0,
                    cpu_percent: Some(0),
                    net_kbps: Some(0),
                })
            }

            fn execute_idle_action(&self, _action: SmartIdleAction) -> Result<(), AppError> {
                Ok(())
            }
        }

        let dir = TempDir::new().unwrap();
        let ctx = make_ctx(&dir);
        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let platform = Arc::new(BlockingKeepAwakePlatform {
            entered_tx: Mutex::new(Some(entered_tx)),
            release_rx: Mutex::new(Some(release_rx)),
            active_exec_states: AtomicUsize::new(0),
        });
        let module = Arc::new(PowerModule::with_platform_and_config(
            Arc::clone(&platform) as Arc<dyn PowerPlatform>,
            PowerConfig::default(),
        ));
        module.start(&ctx).unwrap();

        // Start Keep Awake in a background thread; pause it inside `set_thread_execution_state`
        // while `start_keep_awake` holds `op_gate.read()`.
        let mod_start = Arc::clone(&module);
        let start_handle = thread::spawn(move || mod_start.start_keep_awake(Some(30), true));
        entered_rx.recv_timeout(Duration::from_secs(2)).unwrap();

        // Race `stop()` while `start_keep_awake` is in flight: `stop()` must block on
        // `op_gate.write()` until `start_keep_awake` finishes, then tear down its worker thread.
        let (stop_done_tx, stop_done_rx) = mpsc::channel();
        let mod_stop = Arc::clone(&module);
        let stop_handle = thread::spawn(move || {
            mod_stop.stop().unwrap();
            let _ = stop_done_tx.send(());
        });

        assert!(
            stop_done_rx
                .recv_timeout(Duration::from_millis(40))
                .is_err(),
            "PowerModule::stop() must wait for in-flight start_keep_awake holding op_gate.read()"
        );

        // Unblock `start_keep_awake` and let both complete.
        release_tx.send(()).unwrap();
        let started_snap = start_handle.join().unwrap().unwrap();
        assert!(started_snap.keep_awake.active);

        stop_done_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        stop_handle.join().unwrap();

        assert_eq!(module.health(), ModuleHealth::Disabled);
        assert!(
            !module.has_active_workers(),
            "zero keep-awake or smart-idle threads may remain running after stop()"
        );
        assert!(!module.keep_awake.is_active());
        assert_eq!(platform.active_exec_states.load(Ordering::SeqCst), 0);
        assert!(
            module.cached_snapshot().is_none(),
            "cached_snapshot must remain cleared after stop()"
        );

        // Post-stop commands must be rejected with ModuleDisabled without spawning workers.
        assert_eq!(
            module.start_keep_awake(Some(15), true).unwrap_err().code,
            ErrorCode::ModuleDisabled
        );
        assert!(!module.has_active_workers());
    }

    #[test]
    fn update_smart_idle_rolls_back_persist_when_stop_races_during_persist() {
        let dir = TempDir::new().unwrap();
        let ctx = make_ctx(&dir);
        let platform = Arc::new(MockPowerPlatform::new_two_plans());
        let initial = PowerConfig::default();
        let module = PowerModule::with_platform_and_config(platform, initial.clone());
        module.start(&ctx).unwrap();

        let next_cfg = SmartIdleConfig {
            enabled: true,
            idle_minutes: 15,
            max_cpu_percent: 10,
            max_net_kbps: 50,
            action: SmartIdleAction::Sleep,
        };
        let expected_sanitized = next_cfg.clone().sanitized();
        let mut persisted_history = Vec::new();
        let mut stopped_once = false;

        let err = module
            .update_smart_idle_with_persist(next_cfg, |cfg| {
                persisted_history.push(cfg);
                // Simulate concurrent `shutdown()` stopping `PowerModule` while `persist` runs.
                // Because `op_gate` is NEVER held across `persist(...)`, calling `stop()` here
                // must succeed without deadlocking!
                if !stopped_once {
                    stopped_once = true;
                    module.stop().unwrap();
                }
                Ok(())
            })
            .unwrap_err();

        assert_eq!(err.code, ErrorCode::ModuleDisabled);
        assert_eq!(
            persisted_history,
            vec![expected_sanitized, initial.smart_idle.clone()],
            "persisted config must be rolled back to previous when PowerModule stops mid-persist"
        );
        assert!(
            !module.has_active_workers(),
            "Smart Idle watcher thread must NOT be spawned after stop()"
        );
        assert_eq!(module.smart_idle.status().config, initial.smart_idle);
        assert!(module.cached_snapshot().is_none());
    }

    #[test]
    fn telemetry_refuses_when_power_module_disabled() {
        let platform = Arc::new(MockPowerPlatform::new_two_plans());
        let module = PowerModule::with_platform_and_config(platform, PowerConfig::default());

        let err = module.telemetry().unwrap_err();
        assert_eq!(err.code, ErrorCode::ModuleDisabled);
    }

    #[test]
    fn telemetry_coalesces_platform_reads_within_ttl_and_spawns_zero_threads() {
        let dir = TempDir::new().unwrap();
        let ctx = make_ctx(&dir);
        let platform = Arc::new(MockPowerPlatform::new_two_plans());
        let module =
            PowerModule::with_platform_and_config(platform.clone(), PowerConfig::default());
        module.start(&ctx).unwrap();

        // Reset counters after start() initial snapshot so we strictly measure telemetry() calls.
        platform.battery_read_calls.store(0, Ordering::SeqCst);
        platform.exec_state_calls.store(0, Ordering::SeqCst);
        module.stop().unwrap();
        module.start(&ctx).unwrap();
        // start() populates the initial snapshot and fills the 800ms coalescing cache (1 read).
        assert_eq!(platform.battery_read_calls.load(Ordering::SeqCst), 1);
        assert_eq!(platform.exec_state_calls.load(Ordering::SeqCst), 1);

        let first = module.telemetry().unwrap();
        let second = module.telemetry().unwrap();
        assert_eq!(first, second);
        assert_eq!(platform.battery_read_calls.load(Ordering::SeqCst), 1);
        assert_eq!(platform.exec_state_calls.load(Ordering::SeqCst), 1);
        assert!(!module.has_active_workers());
    }

    #[test]
    fn keep_awake_toggle_immediately_updates_sleep_lock_without_waiting_for_cache_ttl() {
        let dir = TempDir::new().unwrap();
        let ctx = make_ctx(&dir);
        let platform = Arc::new(MockPowerPlatform::new_two_plans());
        *platform.exec_state.lock().unwrap() = Ok(RawExecutionState {
            system_required: true,
            display_required: false,
            away_mode_required: false,
        });

        let module =
            PowerModule::with_platform_and_config(platform.clone(), PowerConfig::default());
        module.start(&ctx).unwrap();

        let before = module.telemetry().unwrap();
        assert_eq!(
            before.sleep_lock.system_lock,
            SleepLockState::ExternalActive
        );
        assert!(before.sleep_lock.has_external_lock);

        let started = module.start_keep_awake(None, false).unwrap();
        assert_eq!(
            started.sleep_lock.system_lock,
            SleepLockState::MaskedByCaliber
        );
        assert!(!started.sleep_lock.has_external_lock);

        let while_active = module.telemetry().unwrap();
        assert_eq!(
            while_active.sleep_lock.system_lock,
            SleepLockState::MaskedByCaliber
        );

        let stopped = module.stop_keep_awake().unwrap();
        assert_eq!(
            stopped.sleep_lock.system_lock,
            SleepLockState::ExternalActive
        );
        assert!(stopped.sleep_lock.has_external_lock);
    }

    #[test]
    fn module_stop_clears_telemetry_cache_and_desktop_not_present_keeps_health_running() {
        let dir = TempDir::new().unwrap();
        let ctx = make_ctx(&dir);
        let platform = Arc::new(MockPowerPlatform::new_two_plans());
        let module =
            PowerModule::with_platform_and_config(platform.clone(), PowerConfig::default());
        module.start(&ctx).unwrap();

        let telemetry = module.telemetry().unwrap();
        assert_eq!(
            telemetry.battery.availability,
            BatteryAvailability::NotPresent
        );
        assert_eq!(module.health(), ModuleHealth::Running);
        let reads_before_stop = platform.battery_read_calls.load(Ordering::SeqCst);

        module.stop().unwrap();
        assert_eq!(module.health(), ModuleHealth::Disabled);
        assert_eq!(
            module.telemetry().unwrap_err().code,
            ErrorCode::ModuleDisabled
        );

        module.start(&ctx).unwrap();
        let _ = module.telemetry().unwrap();
        assert!(
            platform.battery_read_calls.load(Ordering::SeqCst) > reads_before_stop,
            "stop() must invalidate telemetry_cache so restart performs a fresh platform read"
        );
    }

    #[test]
    fn timed_keep_awake_expiry_refreshes_sleep_lock_and_does_not_report_false_external_lock() {
        use std::sync::mpsc;
        use std::time::Duration;

        let dir = TempDir::new().unwrap();
        let ctx = make_ctx(&dir);
        let platform = Arc::new(MockPowerPlatform::new_two_plans());
        // Mirror Windows execution state directly from Keep Awake's SetThreadExecutionState
        // acquire/release calls so the mock transitions atomically with the worker thread.
        platform.mirror_exec_state.store(true, Ordering::SeqCst);

        let module =
            PowerModule::with_platform_and_config(platform.clone(), PowerConfig::default());
        module.start(&ctx).unwrap();

        // Declared after `module` so any panic unwind drops `release_tx` before `module.drop()`
        // joins the Keep Awake worker, avoiding a drop-order wait.
        let (release_tx, release_rx) = mpsc::channel();
        *platform.release_gate.lock().unwrap() = Some(release_rx);

        let (evt_tx, evt_rx) = mpsc::channel();
        let mut sub = ctx.event_bus.subscribe();
        std::thread::spawn(move || {
            while let Ok(evt) = sub.blocking_recv() {
                if matches!(evt, CoreEvent::PowerStateChanged) {
                    let _ = evt_tx.send(());
                }
            }
        });

        let started = module
            .start_keep_awake_with_duration(Some(Duration::from_millis(20)), Some(1), false)
            .unwrap();
        assert_eq!(
            started.sleep_lock.system_lock,
            SleepLockState::MaskedByCaliber
        );

        // Drain the start event. Even if the timer fires before this thread resumes, the worker
        // holds `release_gate` inside `ExecutionStateGuard::drop` so Keep Awake remains active
        // until we finish populating `telemetry_cache`.
        evt_rx.recv_timeout(Duration::from_secs(2)).unwrap();

        // Populate telemetry_cache while Keep Awake is deterministically active (caches system_required=true).
        let active_telemetry = module.telemetry().unwrap();
        assert_eq!(
            active_telemetry.sleep_lock.system_lock,
            SleepLockState::MaskedByCaliber
        );
        assert!(
            module.telemetry_cache.get_fresh().is_some(),
            "telemetry() must populate telemetry_cache before expiry"
        );
        let gen_before_expiry = module.telemetry_cache.generation();
        let exec_calls_before_expiry = platform.exec_state_calls.load(Ordering::SeqCst);

        // Allow the expiring worker to release ES_SYSTEM_REQUIRED and run `on_expired()`.
        release_tx.send(()).unwrap();

        // Wait for the expiry PowerStateChanged event.
        evt_rx.recv_timeout(Duration::from_secs(2)).unwrap();

        assert!(
            module.telemetry_cache.generation() > gen_before_expiry,
            "expiry callback must invalidate telemetry_cache"
        );
        assert!(
            platform.exec_state_calls.load(Ordering::SeqCst) > exec_calls_before_expiry,
            "expiry callback must refresh execution state from platform"
        );

        // cached_snapshot() used by EventBus bridge MUST report Clear, never false ExternalActive!
        let expired_cached = module.cached_snapshot().unwrap();
        assert!(!expired_cached.keep_awake.active);
        assert_eq!(expired_cached.sleep_lock.system_lock, SleepLockState::Clear);
        assert!(!expired_cached.sleep_lock.has_external_lock);

        // Immediate telemetry() within the 800ms TTL window MUST ALSO report Clear!
        let after_telemetry = module.telemetry().unwrap();
        assert_eq!(
            after_telemetry.sleep_lock.system_lock,
            SleepLockState::Clear
        );
        assert!(!after_telemetry.sleep_lock.has_external_lock);
    }

    #[test]
    fn keep_awake_state_reflects_lifecycle_and_live_state_without_prior_snapshot() {
        let dir = TempDir::new().unwrap();
        let ctx = make_ctx(&dir);
        let platform = Arc::new(MockPowerPlatform::new_two_plans());
        let module = PowerModule::with_platform_and_config(platform, PowerConfig::default());

        assert!(module.keep_awake_state().is_none());

        module.start(&ctx).unwrap();
        let initial = module.keep_awake_state().unwrap();
        assert!(!initial.active);
        assert_eq!(initial.mode, KeepAwakeMode::Off);

        module.start_keep_awake(Some(30), true).unwrap();
        let active = module.keep_awake_state().unwrap();
        assert!(active.active);
        assert_eq!(active.mode, KeepAwakeMode::Timed);
        assert!(active.keep_display_on);
        assert!(active.expires_at.is_some());

        module.stop().unwrap();
        assert!(module.keep_awake_state().is_none());
    }

    #[test]
    fn module_stop_resets_smart_idle_runtime_state_before_restart() {
        use crate::core::platform::power::{IdleMetricsSample, RawExecutionState};
        use crate::modules::power::smart_idle::SmartIdleDecision;
        use crate::modules::power::types::SmartIdlePhase;

        let dir = TempDir::new().unwrap();
        let ctx = make_ctx(&dir);
        let platform = Arc::new(MockPowerPlatform::new_two_plans());
        let cfg = PowerConfig {
            smart_idle: SmartIdleConfig {
                enabled: true,
                idle_minutes: 5,
                max_cpu_percent: 15,
                max_net_kbps: 100,
                action: SmartIdleAction::DisplayOff,
            },
            ..PowerConfig::default()
        };
        let module = PowerModule::with_platform_and_config(platform, cfg);
        module.start(&ctx).unwrap();

        let no_locks = Some(RawExecutionState {
            system_required: false,
            display_required: false,
            away_mode_required: false,
        });
        let qualifying = IdleMetricsSample {
            user_idle_seconds: 300,
            cpu_percent: Some(3),
            net_kbps: Some(10),
        };

        // Drive the engine into CountingDown (2 qualifying samples + 1 countdown tick).
        assert_eq!(
            module
                .smart_idle
                .evaluate_for_test(qualifying, false, no_locks, 5),
            SmartIdleDecision::None
        );
        assert_eq!(
            module
                .smart_idle
                .evaluate_for_test(qualifying, false, no_locks, 5),
            SmartIdleDecision::StateChanged
        );
        assert_eq!(
            module
                .smart_idle
                .evaluate_for_test(qualifying, false, no_locks, 5),
            SmartIdleDecision::StateChanged
        );
        assert_eq!(
            module.smart_idle.status().phase,
            SmartIdlePhase::CountingDown {
                seconds_remaining: 25
            }
        );

        // Stopping the module must reset Smart Idle runtime state while keeping config intact.
        module.stop().unwrap();
        let after_stop = module.smart_idle.status();
        assert!(after_stop.config.enabled);
        assert_eq!(after_stop.phase, SmartIdlePhase::Monitoring);
        assert_eq!(after_stop.last_idle_seconds, None);
        assert_eq!(after_stop.last_cpu_percent, None);
        assert_eq!(after_stop.last_net_kbps, None);

        // Restarting must start from clean hysteresis (1 qualifying sample stays Monitoring).
        module.start(&ctx).unwrap();
        assert_eq!(
            module
                .smart_idle
                .evaluate_for_test(qualifying, false, no_locks, 5),
            SmartIdleDecision::None
        );
        assert_eq!(module.smart_idle.status().phase, SmartIdlePhase::Monitoring);

        module.stop().unwrap();
    }
}
