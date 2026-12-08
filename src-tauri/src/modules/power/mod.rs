pub mod keep_awake;
pub mod smart_idle;
pub mod types;

use std::sync::{Arc, RwLock};

use crate::core::audit::{AuditEntry, AuditOutcome};
use crate::core::config::{PowerConfig, SmartIdleAction, SmartIdleConfig};
use crate::core::error::AppError;
use crate::core::event_bus::CoreEvent;
use crate::core::module::{Module, ModuleContext, ModuleHealth, ModuleId, ModuleLifecycle};
use crate::core::platform::power::{PowerPlatform, SystemPowerPlatform, normalize_guid};
use crate::modules::power::keep_awake::KeepAwakeController;
use crate::modules::power::smart_idle::SmartIdleController;
use crate::modules::power::types::{PowerPlan, PowerSnapshot, SmartIdleDryRunResult};

fn guids_match(left: &str, right: &str) -> bool {
    match (normalize_guid(left), normalize_guid(right)) {
        (Ok(a), Ok(b)) => a == b,
        _ => left.trim().eq_ignore_ascii_case(right.trim()),
    }
}

pub struct PowerModule {
    platform: Arc<dyn PowerPlatform>,
    lifecycle: ModuleLifecycle,
    keep_awake: Arc<KeepAwakeController>,
    smart_idle: Arc<SmartIdleController>,
    previous_plan: RwLock<Option<(String, String)>>,
    cached_snapshot: RwLock<Option<PowerSnapshot>>,
    degraded_reason: RwLock<Option<String>>,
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
            keep_awake,
            smart_idle,
            previous_plan: RwLock::new(None),
            cached_snapshot: RwLock::new(None),
            degraded_reason: RwLock::new(None),
        }
    }

    pub fn snapshot(&self) -> Result<PowerSnapshot, AppError> {
        self.lifecycle.ensure_active("Power")?;
        Ok(self.refresh_snapshot())
    }

    pub fn cached_snapshot(&self) -> Option<PowerSnapshot> {
        if !self.lifecycle.is_active() {
            return None;
        }
        let mut snap = self.cached_snapshot.read().ok().and_then(|g| g.clone())?;
        snap.keep_awake = self.keep_awake.state();
        snap.smart_idle = self.smart_idle.status();
        Some(snap)
    }

    pub fn start_keep_awake(
        &self,
        duration_minutes: Option<u32>,
        keep_display_on: bool,
    ) -> Result<PowerSnapshot, AppError> {
        let ctx = self.lifecycle.ensure_active("Power")?;

        let target_label = match duration_minutes {
            Some(mins) => format!("{mins}m (display={keep_display_on})"),
            None => format!("indefinite (display={keep_display_on})"),
        };

        let ctx_for_expiry = ctx.clone();
        let start_result = self
            .keep_awake
            .start(duration_minutes, keep_display_on, move || {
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
            });

        match start_result {
            Ok(_) => {
                ctx.record_audit(
                    AuditEntry::new(
                        "power",
                        "keep_awake.start",
                        target_label,
                        false,
                        AuditOutcome::Success,
                    )
                    .with_undo_hint("Stop Keep Awake in Power or run 'awake off'"),
                );
                let snapshot = self.snapshot_with_cached_plans();
                ctx.event_bus.publish(CoreEvent::PowerStateChanged);
                Ok(snapshot)
            }
            Err(err) => {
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
                Err(err)
            }
        }
    }

    pub fn stop_keep_awake(&self) -> Result<PowerSnapshot, AppError> {
        let ctx = self.lifecycle.ensure_active("Power")?;
        let was_active = self.keep_awake.stop();
        if was_active {
            ctx.record_audit(AuditEntry::new(
                "power",
                "keep_awake.stop",
                "manual",
                false,
                AuditOutcome::Success,
            ));
        }
        let snapshot = self.snapshot_with_cached_plans();
        ctx.event_bus.publish(CoreEvent::PowerStateChanged);
        Ok(snapshot)
    }

    pub fn switch_power_plan(&self, plan_guid: &str) -> Result<PowerSnapshot, AppError> {
        let ctx = self.lifecycle.ensure_active("Power")?;

        let normalized_target = normalize_guid(plan_guid).ok();
        let effective_guid = normalized_target.as_deref().unwrap_or(plan_guid);

        let cached_plans = self
            .cached_snapshot
            .read()
            .ok()
            .and_then(|g| g.as_ref().map(|s| s.plans.clone()))
            .filter(|plans| !plans.is_empty());

        let (prev_active, target_name) = if let Some(plans) = cached_plans {
            let prev = plans
                .iter()
                .find(|p| p.is_active)
                .map(|p| (p.guid.clone(), p.name.clone()));
            let target = plans
                .iter()
                .find(|p| guids_match(&p.guid, effective_guid))
                .map(|p| p.name.clone())
                .unwrap_or_else(|| effective_guid.to_string());
            (prev, target)
        } else {
            let before_plans = self.platform.list_power_plans().unwrap_or_default();
            let prev = before_plans
                .iter()
                .find(|p| p.is_active)
                .map(|p| (p.guid.clone(), p.name.clone()));
            let target = before_plans
                .iter()
                .find(|p| guids_match(&p.guid, effective_guid))
                .map(|p| p.name.clone())
                .unwrap_or_else(|| effective_guid.to_string());
            (prev, target)
        };

        if let Err(err) = self.platform.set_active_power_plan(effective_guid) {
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
            return Err(err);
        }

        let changed_plan = prev_active
            .as_ref()
            .is_some_and(|(prev_guid, _)| !guids_match(prev_guid, effective_guid));
        if changed_plan
            && let Some((prev_guid, prev_name)) = &prev_active
            && let Ok(mut slot) = self.previous_plan.write()
        {
            *slot = Some((prev_guid.clone(), prev_name.clone()));
        }

        let mut entry = AuditEntry::new(
            "power",
            "plan.switch",
            format!("{target_name} ({effective_guid})"),
            false,
            AuditOutcome::Success,
        );
        if changed_plan && let Some((_, prev_name)) = prev_active {
            entry = entry.with_undo_hint(format!("Switch back to {prev_name}"));
        }
        ctx.record_audit(entry);

        let snapshot = self.refresh_snapshot();
        ctx.event_bus.publish(CoreEvent::PowerStateChanged);
        Ok(snapshot)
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
        let ctx = self.lifecycle.ensure_active("Power")?;

        let sanitized = config.sanitized();
        let previous = self.smart_idle.status().config;
        let target = format!(
            "enabled={}, idle={}m, cpu<={}%, net<={}KB/s, action={:?}",
            sanitized.enabled,
            sanitized.idle_minutes,
            sanitized.max_cpu_percent,
            sanitized.max_net_kbps,
            sanitized.action
        );

        if let Err(persist_err) = persist(sanitized.clone()) {
            ctx.record_audit(
                AuditEntry::new(
                    "power",
                    "smart_idle.update",
                    target,
                    false,
                    AuditOutcome::Failed,
                )
                .with_error_code(persist_err.code),
            );
            return Err(persist_err);
        }

        let _status = self.smart_idle.update_config(sanitized.clone());

        if let Err(watcher_err) = sync_watcher(&ctx, sanitized.enabled) {
            self.smart_idle.update_config(previous.clone());
            let _ = sync_watcher(&ctx, previous.enabled);
            if let Err(rollback_err) = persist(previous) {
                tracing::error!(
                    error = %rollback_err,
                    "Failed to roll back Smart Idle config after watcher startup error"
                );
            }
            ctx.record_audit(
                AuditEntry::new(
                    "power",
                    "smart_idle.update",
                    target,
                    false,
                    AuditOutcome::Failed,
                )
                .with_error_code(watcher_err.code),
            );
            return Err(watcher_err);
        }

        ctx.record_audit(AuditEntry::new(
            "power",
            "smart_idle.update",
            target,
            false,
            AuditOutcome::Success,
        ));

        let snapshot = self.snapshot_with_cached_plans();
        ctx.event_bus.publish(CoreEvent::PowerStateChanged);
        Ok(snapshot)
    }

    pub fn cancel_smart_idle_countdown(&self) -> Result<PowerSnapshot, AppError> {
        let ctx = self.lifecycle.ensure_active("Power")?;
        let cancelled = self.smart_idle.cancel_countdown();
        if cancelled {
            ctx.record_audit(AuditEntry::new(
                "power",
                "smart_idle.cancel",
                "countdown",
                false,
                AuditOutcome::Success,
            ));
        }
        let snapshot = self.snapshot_with_cached_plans();
        ctx.event_bus.publish(CoreEvent::PowerStateChanged);
        Ok(snapshot)
    }

    pub fn run_smart_idle_dry_run(&self) -> Result<SmartIdleDryRunResult, AppError> {
        let ctx = self.lifecycle.ensure_active("Power")?;
        let result = self.smart_idle.dry_run(self.keep_awake.is_active())?;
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

        if let Ok(mut cache) = self.cached_snapshot.write()
            && let Some(cached) = cache.as_mut()
        {
            cached.keep_awake = keep_awake;
            cached.smart_idle = smart_idle;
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

        let snapshot = PowerSnapshot {
            keep_awake: self.keep_awake.state(),
            plans,
            active_plan_guid,
            previous_plan_guid,
            previous_plan_name,
            modern_standby_limited,
            plans_error,
            smart_idle: self.smart_idle.status(),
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
        if self.smart_idle.status().config.enabled {
            self.start_smart_idle_watcher(ctx)?;
        }
        let _ = self.refresh_snapshot();
        self.lifecycle.start(ctx);
        Ok(())
    }

    fn stop(&self) -> Result<(), AppError> {
        let ctx = self.lifecycle.context();
        self.smart_idle.stop_watcher();
        let was_awake = self.keep_awake.stop();
        if was_awake && let Some(ctx) = ctx {
            ctx.record_audit(AuditEntry::new(
                "power",
                "keep_awake.stop",
                "module_stop",
                false,
                AuditOutcome::Success,
            ));
        }
        self.platform.reset_baselines();
        self.lifecycle.stop();
        if let Ok(mut cache) = self.cached_snapshot.write() {
            *cache = None;
        }
        if let Ok(mut degraded) = self.degraded_reason.write() {
            *degraded = None;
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
    use crate::core::platform::power::{IdleMetricsSample, RawPowerPlan};
    use crate::modules::power::types::{GUID_BALANCED, GUID_HIGH_PERFORMANCE, PowerPlanKind};

    use super::*;

    struct MockPowerPlatform {
        plans: Mutex<Vec<RawPowerPlan>>,
        deny_switch: AtomicBool,
        fail_list: AtomicBool,
        list_calls: AtomicUsize,
        dry_run_calls: AtomicUsize,
        reset_calls: AtomicUsize,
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
            }
        }
    }

    impl PowerPlatform for MockPowerPlatform {
        fn set_thread_execution_state(&self, _: bool, _: bool) -> Result<(), AppError> {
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
    fn switch_power_plan_uses_cached_plans_and_normalizes_braced_guids() {
        let dir = TempDir::new().unwrap();
        let ctx = make_ctx(&dir);
        let platform = Arc::new(MockPowerPlatform::new_two_plans());
        let module =
            PowerModule::with_platform_and_config(platform.clone(), PowerConfig::default());
        module.start(&ctx).unwrap();
        assert_eq!(platform.list_calls.load(Ordering::SeqCst), 1);

        // Switching to the already-active plan using braced uppercase GUID must not set previous_plan
        // to itself and must only refresh plans once (after switching), not twice.
        let braced_balanced = format!("{{{}}}", GUID_BALANCED.to_uppercase());
        let snap = module.switch_power_plan(&braced_balanced).unwrap();
        assert_eq!(snap.previous_plan_guid, None);
        assert_eq!(
            platform.list_calls.load(Ordering::SeqCst),
            2,
            "switch_power_plan should read prev_active/target_name from cache before calling set_active_power_plan"
        );

        // Switching to High Performance via braced uppercase GUID resolves friendly name from cache.
        let braced_hp = format!("{{{}}}", GUID_HIGH_PERFORMANCE.to_uppercase());
        let snap = module.switch_power_plan(&braced_hp).unwrap();
        assert_eq!(
            snap.active_plan_guid.as_deref(),
            Some(GUID_HIGH_PERFORMANCE)
        );
        assert_eq!(snap.previous_plan_guid.as_deref(), Some(GUID_BALANCED));
        assert_eq!(platform.list_calls.load(Ordering::SeqCst), 3);

        let audit = ctx.audit_log.recent(5).unwrap();
        assert!(
            audit[0].target.starts_with("High performance "),
            "Expected friendly plan name resolved from cache, got: {}",
            audit[0].target
        );
    }
}
