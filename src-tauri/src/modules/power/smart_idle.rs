use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use crate::core::config::{SmartIdleAction, SmartIdleConfig};
use crate::core::error::AppError;
use crate::core::platform::power::{IdleMetricsSample, PowerPlatform, RawExecutionState};
use crate::core::stoppable_thread::StoppableThread;
use crate::modules::power::types::{SmartIdleDryRunResult, SmartIdlePhase, SmartIdleStatus};

pub const SMART_IDLE_POLL_SECONDS: u64 = 5;
pub const SMART_IDLE_GRACE_SECONDS: u32 = 30;
pub const REQUIRED_CONSECUTIVE_IDLE_SAMPLES: u8 = 2;
/// A gap this long between two polls means that the PC was asleep. It has to stay below the grace
/// countdown, so that a sleep can never use up the countdown in one tick.
const RESUME_GAP: Duration = Duration::from_secs(SMART_IDLE_POLL_SECONDS * 3);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SmartIdleDecision {
    None,
    StateChanged,
    Trigger(SmartIdleAction),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ThresholdEvaluation {
    required_idle_seconds: u64,
    user_idle_ok: bool,
    cpu_ok: bool,
    net_ok: bool,
}

impl ThresholdEvaluation {
    fn meets_all(self) -> bool {
        self.user_idle_ok && self.cpu_ok && self.net_ok
    }
}

fn evaluate_thresholds(config: &SmartIdleConfig, sample: IdleMetricsSample) -> ThresholdEvaluation {
    let required_idle_seconds = u64::from(config.idle_minutes).saturating_mul(60);
    let user_idle_ok = sample.user_idle_seconds >= required_idle_seconds;
    let cpu_ok = sample
        .cpu_percent
        .is_some_and(|cpu| cpu <= config.max_cpu_percent);
    let net_ok = sample
        .net_kbps
        .is_some_and(|net| net <= config.max_net_kbps);

    ThresholdEvaluation {
        required_idle_seconds,
        user_idle_ok,
        cpu_ok,
        net_ok,
    }
}

/// What currently forbids Smart Idle from acting, regardless of thresholds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Inhibitor {
    KeepAwake,
    ExternalLock,
    UnknownLock,
}

impl Inhibitor {
    /// `sleep_locks` is `None` when Windows did not report them. Caliber holds no lock of its
    /// own while Keep Awake is off, so any flag seen past that check belongs to another app.
    fn resolve(
        action: SmartIdleAction,
        keep_awake_active: bool,
        sleep_locks: Option<RawExecutionState>,
    ) -> Option<Self> {
        if keep_awake_active {
            return Some(Self::KeepAwake);
        }
        let Some(locks) = sleep_locks else {
            return Some(Self::UnknownLock);
        };
        let blocked = match action {
            SmartIdleAction::Sleep => {
                locks.system_required || locks.display_required || locks.away_mode_required
            }
            // Background audio holds only a system lock and keeps playing with the display off.
            SmartIdleAction::DisplayOff => locks.display_required,
        };
        blocked.then_some(Self::ExternalLock)
    }

    fn phase(self) -> SmartIdlePhase {
        match self {
            Self::KeepAwake => SmartIdlePhase::PausedByKeepAwake,
            Self::ExternalLock => SmartIdlePhase::PausedByExternalLock,
            Self::UnknownLock => SmartIdlePhase::PausedByUnknownLock,
        }
    }

    fn summary(self, action: SmartIdleAction) -> &'static str {
        match (self, action) {
            (Self::KeepAwake, _) => {
                "Inhibited: Keep Awake is currently active and overrides Smart Idle."
            }
            (Self::ExternalLock, SmartIdleAction::Sleep) => {
                "Inhibited: another app is keeping this PC or its display awake."
            }
            (Self::ExternalLock, SmartIdleAction::DisplayOff) => {
                "Inhibited: another app is keeping the display on."
            }
            (Self::UnknownLock, _) => {
                "Inhibited: Windows did not report sleep locks, so another app may need this PC awake."
            }
        }
    }
}

fn read_sleep_locks(platform: &dyn PowerPlatform) -> Option<RawExecutionState> {
    platform
        .read_system_execution_state()
        .inspect_err(|err| tracing::debug!(error = %err, "Smart Idle sleep-lock read failed"))
        .ok()
}

/// Pure, clock-independent Smart Idle hysteresis & countdown state machine.
pub struct SmartIdleEngine {
    config: SmartIdleConfig,
    phase: SmartIdlePhase,
    consecutive_idle_samples: u8,
    triggered_until_input: bool,
    hold_from_idle_secs: Option<u64>,
    last_idle_seconds_u64: Option<u64>,
    last_idle_seconds: Option<u32>,
    last_cpu_percent: Option<u8>,
    last_net_kbps: Option<u32>,
}

impl SmartIdleEngine {
    pub fn new(config: SmartIdleConfig) -> Self {
        let sanitized = config.sanitized();
        let phase = if sanitized.enabled {
            SmartIdlePhase::Monitoring
        } else {
            SmartIdlePhase::Disabled
        };
        Self {
            config: sanitized,
            phase,
            consecutive_idle_samples: 0,
            triggered_until_input: false,
            hold_from_idle_secs: None,
            last_idle_seconds_u64: None,
            last_idle_seconds: None,
            last_cpu_percent: None,
            last_net_kbps: None,
        }
    }

    pub fn update_config(&mut self, config: SmartIdleConfig) {
        self.config = config.sanitized();
        self.consecutive_idle_samples = 0;
        self.triggered_until_input = false;
        self.hold_from_idle_secs = None;
        self.phase = if self.config.enabled {
            SmartIdlePhase::Monitoring
        } else {
            SmartIdlePhase::Disabled
        };
    }

    pub fn reset_runtime_state(&mut self) {
        self.phase = if self.config.enabled {
            SmartIdlePhase::Monitoring
        } else {
            SmartIdlePhase::Disabled
        };
        self.consecutive_idle_samples = 0;
        self.triggered_until_input = false;
        self.hold_from_idle_secs = None;
        self.last_idle_seconds_u64 = None;
        self.last_idle_seconds = None;
        self.last_cpu_percent = None;
        self.last_net_kbps = None;
    }

    pub fn cancel_countdown(&mut self) -> bool {
        if matches!(self.phase, SmartIdlePhase::CountingDown { .. }) {
            self.consecutive_idle_samples = 0;
            self.hold_from_idle_secs = self.last_idle_seconds_u64;
            self.phase = if self.config.enabled {
                SmartIdlePhase::Monitoring
            } else {
                SmartIdlePhase::Disabled
            };
            return true;
        }
        false
    }

    /// Call before [`Self::evaluate`] for the first sample after the PC was asleep.
    ///
    /// Windows counts the sleep as idle time. Without this, a PC that was just woken up without a
    /// key press would qualify at once, and a countdown that was running would end in one tick.
    pub fn hold_after_resume(&mut self, user_idle_seconds: u64) {
        self.hold_from_idle_secs = Some(user_idle_seconds);
    }

    pub fn status(&self) -> SmartIdleStatus {
        SmartIdleStatus {
            config: self.config.clone(),
            phase: self.phase.clone(),
            last_idle_seconds: self.last_idle_seconds,
            last_cpu_percent: self.last_cpu_percent,
            last_net_kbps: self.last_net_kbps,
        }
    }

    pub fn evaluate(
        &mut self,
        sample: IdleMetricsSample,
        keep_awake_active: bool,
        sleep_locks: Option<RawExecutionState>,
        tick_seconds: u32,
    ) -> SmartIdleDecision {
        let idle_secs = sample.user_idle_seconds;
        self.last_idle_seconds_u64 = Some(idle_secs);
        self.last_idle_seconds = Some(u32::try_from(idle_secs).unwrap_or(u32::MAX));
        self.last_cpu_percent = sample.cpu_percent;
        self.last_net_kbps = sample.net_kbps;

        if !self.config.enabled {
            let changed = self.phase != SmartIdlePhase::Disabled;
            self.phase = SmartIdlePhase::Disabled;
            self.consecutive_idle_samples = 0;
            self.triggered_until_input = false;
            self.hold_from_idle_secs = None;
            return if changed {
                SmartIdleDecision::StateChanged
            } else {
                SmartIdleDecision::None
            };
        }

        let eval = evaluate_thresholds(&self.config, sample);

        // Once triggered, remain latched until actual user input drops idle time below
        // required_idle_seconds (or update_config resets the engine).
        if self.triggered_until_input && !eval.user_idle_ok {
            self.triggered_until_input = false;
        }

        // After a canceled countdown or a resume, require either user input or a full additional
        // required_idle_seconds interval before arming again.
        if let Some(hold_from) = self.hold_from_idle_secs
            && (idle_secs < hold_from
                || idle_secs >= hold_from.saturating_add(eval.required_idle_seconds))
        {
            self.hold_from_idle_secs = None;
        }

        if let Some(inhibitor) =
            Inhibitor::resolve(self.config.action, keep_awake_active, sleep_locks)
        {
            let paused = inhibitor.phase();
            let changed = self.phase != paused;
            self.phase = paused;
            self.consecutive_idle_samples = 0;
            return if changed {
                SmartIdleDecision::StateChanged
            } else {
                SmartIdleDecision::None
            };
        }

        if self.triggered_until_input {
            let changed = self.phase != SmartIdlePhase::Triggered;
            self.phase = SmartIdlePhase::Triggered;
            self.consecutive_idle_samples = 0;
            return if changed {
                SmartIdleDecision::StateChanged
            } else {
                SmartIdleDecision::None
            };
        }

        if self.hold_from_idle_secs.is_some() || !eval.meets_all() {
            let changed = self.phase != SmartIdlePhase::Monitoring;
            self.consecutive_idle_samples = 0;
            self.phase = SmartIdlePhase::Monitoring;
            return if changed {
                SmartIdleDecision::StateChanged
            } else {
                SmartIdleDecision::None
            };
        }

        match self.phase {
            SmartIdlePhase::Triggered => {
                // Defensive guard: Triggered never re-fires without passing through Monitoring.
                SmartIdleDecision::None
            }
            SmartIdlePhase::CountingDown { seconds_remaining } => {
                if tick_seconds == 0 {
                    return SmartIdleDecision::None;
                }
                let next = seconds_remaining.saturating_sub(tick_seconds);
                if next == 0 {
                    self.phase = SmartIdlePhase::Triggered;
                    self.triggered_until_input = true;
                    self.consecutive_idle_samples = 0;
                    SmartIdleDecision::Trigger(self.config.action)
                } else {
                    self.phase = SmartIdlePhase::CountingDown {
                        seconds_remaining: next,
                    };
                    SmartIdleDecision::StateChanged
                }
            }
            SmartIdlePhase::Disabled
            | SmartIdlePhase::Monitoring
            | SmartIdlePhase::PausedByKeepAwake
            | SmartIdlePhase::PausedByExternalLock
            | SmartIdlePhase::PausedByUnknownLock => {
                self.consecutive_idle_samples = self.consecutive_idle_samples.saturating_add(1);
                if self.consecutive_idle_samples >= REQUIRED_CONSECUTIVE_IDLE_SAMPLES {
                    self.phase = SmartIdlePhase::CountingDown {
                        seconds_remaining: SMART_IDLE_GRACE_SECONDS,
                    };
                    SmartIdleDecision::StateChanged
                } else {
                    let changed = self.phase != SmartIdlePhase::Monitoring;
                    self.phase = SmartIdlePhase::Monitoring;
                    if changed {
                        SmartIdleDecision::StateChanged
                    } else {
                        SmartIdleDecision::None
                    }
                }
            }
        }
    }
}

pub fn evaluate_dry_run(
    config: &SmartIdleConfig,
    sample: IdleMetricsSample,
    keep_awake_active: bool,
    sleep_locks: Option<RawExecutionState>,
) -> SmartIdleDryRunResult {
    let sanitized = config.sanitized();
    let eval = evaluate_thresholds(&sanitized, sample);
    let user_idle_seconds = u32::try_from(sample.user_idle_seconds).unwrap_or(u32::MAX);
    let required_idle_seconds = u32::try_from(eval.required_idle_seconds).unwrap_or(u32::MAX);
    let inhibitor = Inhibitor::resolve(sanitized.action, keep_awake_active, sleep_locks);
    let would_trigger = inhibitor.is_none() && eval.meets_all();

    let summary = if let Some(inhibitor) = inhibitor {
        inhibitor.summary(sanitized.action).to_string()
    } else if sample.cpu_percent.is_none() || sample.net_kbps.is_none() {
        "Baseline captured: run Dry Run again after a second to compare CPU & network deltas."
            .to_string()
    } else if would_trigger {
        format!(
            "Would enter 30s countdown toward {:?} (idle {}s >= {}s, CPU {}% <= {}%, net {} KB/s <= {} KB/s).",
            sanitized.action,
            user_idle_seconds,
            required_idle_seconds,
            sample.cpu_percent.unwrap_or(0),
            sanitized.max_cpu_percent,
            sample.net_kbps.unwrap_or(0),
            sanitized.max_net_kbps,
        )
    } else {
        let mut blockers = Vec::new();
        if !eval.user_idle_ok {
            blockers.push(format!(
                "user idle {user_idle_seconds}s < {required_idle_seconds}s"
            ));
        }
        if !eval.cpu_ok {
            blockers.push(format!(
                "CPU {}% > {}%",
                sample.cpu_percent.unwrap_or(0),
                sanitized.max_cpu_percent
            ));
        }
        if !eval.net_ok {
            blockers.push(format!(
                "network {} KB/s > {} KB/s",
                sample.net_kbps.unwrap_or(0),
                sanitized.max_net_kbps
            ));
        }
        format!("Would not trigger: {}.", blockers.join(", "))
    };

    SmartIdleDryRunResult {
        would_trigger,
        keep_awake_inhibiting: keep_awake_active,
        user_idle_seconds,
        required_idle_seconds,
        cpu_percent: sample.cpu_percent,
        max_cpu_percent: sanitized.max_cpu_percent,
        net_kbps: sample.net_kbps,
        max_net_kbps: sanitized.max_net_kbps,
        action: sanitized.action,
        summary,
    }
}

/// Owns the optional Smart Idle background watcher thread.
///
/// Invariant: **zero threads exist** when `config.enabled == false` or when the `power` module is stopped.
pub struct SmartIdleController {
    platform: Arc<dyn PowerPlatform>,
    engine: Arc<RwLock<SmartIdleEngine>>,
    watcher: StoppableThread,
}

impl SmartIdleController {
    pub fn new(platform: Arc<dyn PowerPlatform>, config: SmartIdleConfig) -> Self {
        Self {
            platform,
            engine: Arc::new(RwLock::new(SmartIdleEngine::new(config))),
            watcher: StoppableThread::new(),
        }
    }

    pub fn status(&self) -> SmartIdleStatus {
        self.engine
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .status()
    }

    pub fn update_config(&self, config: SmartIdleConfig) -> SmartIdleStatus {
        let mut engine = self
            .engine
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        engine.update_config(config);
        engine.status()
    }

    pub fn cancel_countdown(&self) -> bool {
        self.engine
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .cancel_countdown()
    }

    pub fn dry_run(&self, keep_awake_active: bool) -> Result<SmartIdleDryRunResult, AppError> {
        let sample = self.platform.sample_idle_metrics_dry_run()?;
        let sleep_locks = read_sleep_locks(self.platform.as_ref());
        let config = self
            .engine
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .status()
            .config;
        Ok(evaluate_dry_run(
            &config,
            sample,
            keep_awake_active,
            sleep_locks,
        ))
    }

    pub fn start_watcher(
        &self,
        is_keep_awake_active: impl Fn() -> bool + Send + 'static,
        on_state_change: impl Fn() + Send + 'static,
        on_triggered: impl Fn(SmartIdleAction, Result<(), AppError>) + Send + 'static,
    ) -> Result<(), AppError> {
        let enabled = self
            .engine
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .status()
            .config
            .enabled;
        if !enabled {
            self.watcher.stop();
            return Ok(());
        }

        let platform_clone = Arc::clone(&self.platform);
        let engine_clone = Arc::clone(&self.engine);

        self.watcher.replace("caliber-smart-idle", move |signal| {
            // Take one baseline sample immediately so CPU/network deltas are ready on the first tick.
            let _ = platform_clone.sample_idle_metrics();

            let interval = Duration::from_secs(SMART_IDLE_POLL_SECONDS);
            let mut last_tick = Instant::now();
            let mut subsec_remainder = Duration::ZERO;

            loop {
                if signal.wait_timeout(interval) {
                    break;
                }

                let sample = match platform_clone.sample_idle_metrics() {
                    Ok(sample) => sample,
                    Err(err) => {
                        tracing::warn!(error = %err, "Smart Idle metric sample failed");
                        continue;
                    }
                };

                let now = Instant::now();
                let elapsed = now
                    .saturating_duration_since(last_tick)
                    .saturating_add(subsec_remainder);
                last_tick = now;

                let whole_secs = elapsed.as_secs();
                subsec_remainder = elapsed.saturating_sub(Duration::from_secs(whole_secs));
                let tick_secs = u32::try_from(whole_secs).unwrap_or(u32::MAX);

                // Read after Keep Awake: if it starts in between, its own lock only causes a pause.
                let keep_awake = is_keep_awake_active();
                let sleep_locks = read_sleep_locks(platform_clone.as_ref());
                let decision = {
                    let mut eng = engine_clone
                        .write()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    if elapsed >= RESUME_GAP {
                        eng.hold_after_resume(sample.user_idle_seconds);
                    }
                    eng.evaluate(sample, keep_awake, sleep_locks, tick_secs)
                };

                match decision {
                    SmartIdleDecision::None => {}
                    SmartIdleDecision::StateChanged => {
                        on_state_change();
                    }
                    SmartIdleDecision::Trigger(action) => {
                        let result = platform_clone.execute_idle_action(action);
                        on_triggered(action, result);
                        on_state_change();
                    }
                }
            }
        })
    }

    pub fn stop_watcher(&self) {
        self.watcher.stop();
    }

    pub fn reset_runtime_state(&self) {
        self.engine
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .reset_runtime_state();
    }

    #[cfg(test)]
    pub(crate) fn evaluate_for_test(
        &self,
        sample: IdleMetricsSample,
        keep_awake_active: bool,
        sleep_locks: Option<RawExecutionState>,
        tick_seconds: u32,
    ) -> SmartIdleDecision {
        self.engine
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .evaluate(sample, keep_awake_active, sleep_locks, tick_seconds)
    }

    #[cfg(test)]
    pub(crate) fn is_watcher_running(&self) -> bool {
        self.watcher.is_running()
    }
}

impl Drop for SmartIdleController {
    fn drop(&mut self) {
        self.stop_watcher();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NO_LOCKS: Option<RawExecutionState> = Some(RawExecutionState {
        system_required: false,
        display_required: false,
        away_mode_required: false,
    });

    fn idle_sample(idle_secs: u64, cpu: Option<u8>, net: Option<u32>) -> IdleMetricsSample {
        IdleMetricsSample {
            user_idle_seconds: idle_secs,
            cpu_percent: cpu,
            net_kbps: net,
        }
    }

    #[test]
    fn requires_hysteresis_then_counts_down_before_triggering() {
        let cfg = SmartIdleConfig {
            enabled: true,
            idle_minutes: 5,
            max_cpu_percent: 15,
            max_net_kbps: 100,
            action: SmartIdleAction::DisplayOff,
        };
        let mut engine = SmartIdleEngine::new(cfg);

        // First qualifying tick arms hysteresis but does not start countdown yet
        assert_eq!(
            engine.evaluate(idle_sample(300, Some(5), Some(20)), false, NO_LOCKS, 5),
            SmartIdleDecision::None
        );
        assert_eq!(engine.status().phase, SmartIdlePhase::Monitoring);

        // Second consecutive qualifying tick starts the 30s grace countdown
        assert_eq!(
            engine.evaluate(idle_sample(305, Some(4), Some(10)), false, NO_LOCKS, 5),
            SmartIdleDecision::StateChanged
        );
        assert_eq!(
            engine.status().phase,
            SmartIdlePhase::CountingDown {
                seconds_remaining: 30
            }
        );

        // Advance countdown until trigger
        for expected_rem in [25, 20, 15, 10, 5] {
            assert_eq!(
                engine.evaluate(idle_sample(320, Some(3), Some(5)), false, NO_LOCKS, 5),
                SmartIdleDecision::StateChanged
            );
            assert_eq!(
                engine.status().phase,
                SmartIdlePhase::CountingDown {
                    seconds_remaining: expected_rem
                }
            );
        }

        // Final tick triggers action
        assert_eq!(
            engine.evaluate(idle_sample(335, Some(2), Some(5)), false, NO_LOCKS, 5),
            SmartIdleDecision::Trigger(SmartIdleAction::DisplayOff)
        );
        assert_eq!(engine.status().phase, SmartIdlePhase::Triggered);

        // Staying idle after trigger does not repeatedly fire
        assert_eq!(
            engine.evaluate(idle_sample(340, Some(2), Some(5)), false, NO_LOCKS, 5),
            SmartIdleDecision::None
        );
    }

    #[test]
    fn keep_awake_and_user_activity_inhibit_and_cancel_countdown() {
        let cfg = SmartIdleConfig {
            enabled: true,
            idle_minutes: 1,
            max_cpu_percent: 10,
            max_net_kbps: 50,
            action: SmartIdleAction::Sleep,
        };
        let mut engine = SmartIdleEngine::new(cfg);

        engine.evaluate(idle_sample(60, Some(2), Some(0)), false, NO_LOCKS, 5);
        engine.evaluate(idle_sample(65, Some(2), Some(0)), false, NO_LOCKS, 5);
        assert!(matches!(
            engine.status().phase,
            SmartIdlePhase::CountingDown { .. }
        ));

        // Keep Awake overrides immediately
        assert_eq!(
            engine.evaluate(idle_sample(70, Some(2), Some(0)), true, NO_LOCKS, 5),
            SmartIdleDecision::StateChanged
        );
        assert_eq!(engine.status().phase, SmartIdlePhase::PausedByKeepAwake);

        // Re-enter countdown and cancel manually
        engine.evaluate(idle_sample(75, Some(2), Some(0)), false, NO_LOCKS, 5);
        engine.evaluate(idle_sample(80, Some(2), Some(0)), false, NO_LOCKS, 5);
        assert!(engine.cancel_countdown());
        assert_eq!(engine.status().phase, SmartIdlePhase::Monitoring);
    }

    #[test]
    fn external_sleep_locks_stop_a_running_countdown_until_released() {
        let system_only = Some(RawExecutionState {
            system_required: true,
            ..RawExecutionState::default()
        });
        let display_only = Some(RawExecutionState {
            display_required: true,
            ..RawExecutionState::default()
        });
        let away_only = Some(RawExecutionState {
            away_mode_required: true,
            ..RawExecutionState::default()
        });
        let external = SmartIdlePhase::PausedByExternalLock;
        let unknown = SmartIdlePhase::PausedByUnknownLock;

        let cases = [
            (SmartIdleAction::Sleep, system_only, Some(external.clone())),
            (SmartIdleAction::Sleep, display_only, Some(external.clone())),
            (SmartIdleAction::Sleep, away_only, Some(external.clone())),
            (SmartIdleAction::Sleep, None, Some(unknown.clone())),
            (SmartIdleAction::DisplayOff, display_only, Some(external)),
            (SmartIdleAction::DisplayOff, None, Some(unknown)),
            (SmartIdleAction::DisplayOff, system_only, None),
            (SmartIdleAction::DisplayOff, away_only, None),
        ];

        for (action, locks, paused_phase) in cases {
            let mut engine = SmartIdleEngine::new(SmartIdleConfig {
                enabled: true,
                idle_minutes: 1,
                max_cpu_percent: 10,
                max_net_kbps: 50,
                action,
            });
            let sample = idle_sample(600, Some(2), Some(0));
            engine.evaluate(sample, false, NO_LOCKS, 5);
            engine.evaluate(sample, false, NO_LOCKS, 5);
            assert!(matches!(
                engine.status().phase,
                SmartIdlePhase::CountingDown { .. }
            ));

            let Some(paused_phase) = paused_phase else {
                assert_eq!(
                    engine.evaluate(sample, false, locks, 30),
                    SmartIdleDecision::Trigger(action),
                    "action={action:?} locks={locks:?}"
                );
                continue;
            };

            // Even a tick long enough to finish the countdown must pause instead of acting.
            assert_eq!(
                engine.evaluate(sample, false, locks, 30),
                SmartIdleDecision::StateChanged,
                "action={action:?} locks={locks:?}"
            );
            assert_eq!(engine.status().phase, paused_phase);
            assert_eq!(
                engine.evaluate(sample, false, locks, 30),
                SmartIdleDecision::None
            );

            // Releasing the lock restarts hysteresis and the full grace countdown.
            engine.evaluate(sample, false, NO_LOCKS, 5);
            assert_eq!(engine.status().phase, SmartIdlePhase::Monitoring);
            engine.evaluate(sample, false, NO_LOCKS, 5);
            assert_eq!(
                engine.status().phase,
                SmartIdlePhase::CountingDown {
                    seconds_remaining: SMART_IDLE_GRACE_SECONDS
                }
            );
        }
    }

    #[test]
    fn dry_run_explains_blockers_and_keep_awake_inhibition() {
        let cfg = SmartIdleConfig {
            enabled: true,
            idle_minutes: 10,
            max_cpu_percent: 10,
            max_net_kbps: 50,
            action: SmartIdleAction::DisplayOff,
        };

        let blocked =
            evaluate_dry_run(&cfg, idle_sample(120, Some(35), Some(200)), false, NO_LOCKS);
        assert!(!blocked.would_trigger);
        assert!(blocked.summary.contains("user idle"));
        assert!(blocked.summary.contains("CPU 35%"));
        assert!(blocked.summary.contains("network 200 KB/s"));

        let inhibited = evaluate_dry_run(&cfg, idle_sample(900, Some(2), Some(0)), true, NO_LOCKS);
        assert!(!inhibited.would_trigger);
        assert!(inhibited.keep_awake_inhibiting);

        let ready = evaluate_dry_run(&cfg, idle_sample(900, Some(2), Some(0)), false, NO_LOCKS);
        assert!(ready.would_trigger);
    }

    #[test]
    fn triggered_phase_does_not_retrigger_after_background_cpu_or_net_spike_without_user_input() {
        let cfg = SmartIdleConfig {
            enabled: true,
            idle_minutes: 1,
            max_cpu_percent: 10,
            max_net_kbps: 50,
            action: SmartIdleAction::DisplayOff,
        };
        let mut engine = SmartIdleEngine::new(cfg);

        // Arm hysteresis (2 ticks) and count down 30s to Triggered.
        assert_eq!(
            engine.evaluate(idle_sample(60, Some(2), Some(5)), false, NO_LOCKS, 5),
            SmartIdleDecision::None
        );
        assert_eq!(
            engine.evaluate(idle_sample(65, Some(2), Some(5)), false, NO_LOCKS, 5),
            SmartIdleDecision::StateChanged
        );
        for step in 0..5 {
            assert_eq!(
                engine.evaluate(
                    idle_sample(70 + step * 5, Some(2), Some(5)),
                    false,
                    NO_LOCKS,
                    5
                ),
                SmartIdleDecision::StateChanged
            );
        }
        assert_eq!(
            engine.evaluate(idle_sample(100, Some(2), Some(5)), false, NO_LOCKS, 5),
            SmartIdleDecision::Trigger(SmartIdleAction::DisplayOff)
        );
        assert_eq!(engine.status().phase, SmartIdlePhase::Triggered);

        // Background CPU spike while user is still idle must keep phase Triggered.
        assert_eq!(
            engine.evaluate(idle_sample(105, Some(85), Some(5)), false, NO_LOCKS, 5),
            SmartIdleDecision::None
        );
        assert_eq!(engine.status().phase, SmartIdlePhase::Triggered);

        // Background network spike while user is still idle must also keep phase Triggered.
        assert_eq!(
            engine.evaluate(idle_sample(110, Some(2), Some(500)), false, NO_LOCKS, 5),
            SmartIdleDecision::None
        );
        assert_eq!(engine.status().phase, SmartIdlePhase::Triggered);

        // Dropping CPU/network low again for 60s must never fire a second Trigger.
        for step in 0..12 {
            let decision = engine.evaluate(
                idle_sample(115 + step * 5, Some(2), Some(5)),
                false,
                NO_LOCKS,
                5,
            );
            assert_eq!(decision, SmartIdleDecision::None);
            assert_eq!(engine.status().phase, SmartIdlePhase::Triggered);
        }

        // Keep Awake toggling false -> true -> false without user input must not re-arm or trigger.
        assert_eq!(
            engine.evaluate(idle_sample(180, Some(2), Some(5)), true, NO_LOCKS, 5),
            SmartIdleDecision::StateChanged
        );
        assert_eq!(engine.status().phase, SmartIdlePhase::PausedByKeepAwake);
        assert_eq!(
            engine.evaluate(idle_sample(185, Some(2), Some(5)), false, NO_LOCKS, 5),
            SmartIdleDecision::StateChanged
        );
        assert_eq!(engine.status().phase, SmartIdlePhase::Triggered);
        for step in 0..8 {
            assert_eq!(
                engine.evaluate(
                    idle_sample(190 + step * 5, Some(2), Some(5)),
                    false,
                    NO_LOCKS,
                    5
                ),
                SmartIdleDecision::None
            );
            assert_eq!(engine.status().phase, SmartIdlePhase::Triggered);
        }

        // Actual user input (idle_seconds = 0 < required) returns phase to Monitoring.
        assert_eq!(
            engine.evaluate(idle_sample(0, Some(2), Some(5)), false, NO_LOCKS, 5),
            SmartIdleDecision::StateChanged
        );
        assert_eq!(engine.status().phase, SmartIdlePhase::Monitoring);
    }

    #[test]
    fn cancel_countdown_does_not_immediately_rearm_without_user_input() {
        let cfg = SmartIdleConfig {
            enabled: true,
            idle_minutes: 1,
            max_cpu_percent: 10,
            max_net_kbps: 50,
            action: SmartIdleAction::Sleep,
        };
        let mut engine = SmartIdleEngine::new(cfg.clone());

        // Enter CountingDown at user_idle_seconds = 65.
        engine.evaluate(idle_sample(60, Some(2), Some(0)), false, NO_LOCKS, 5);
        engine.evaluate(idle_sample(65, Some(2), Some(0)), false, NO_LOCKS, 5);
        assert!(matches!(
            engine.status().phase,
            SmartIdlePhase::CountingDown { .. }
        ));

        assert!(engine.cancel_countdown());
        assert_eq!(engine.status().phase, SmartIdlePhase::Monitoring);

        // Subsequent idle samples before hold_from + required_idle (65 + 60 = 125) must not re-arm.
        for idle_secs in [70, 75, 80, 100, 120] {
            assert_eq!(
                engine.evaluate(idle_sample(idle_secs, Some(2), Some(0)), false, NO_LOCKS, 5),
                SmartIdleDecision::None
            );
            assert_eq!(engine.status().phase, SmartIdlePhase::Monitoring);
        }

        // Reaching a full reset interval (125 = 65 + 60) clears the cooldown and allows re-arming.
        assert_eq!(
            engine.evaluate(idle_sample(125, Some(2), Some(0)), false, NO_LOCKS, 5),
            SmartIdleDecision::None
        );
        assert_eq!(
            engine.evaluate(idle_sample(130, Some(2), Some(0)), false, NO_LOCKS, 5),
            SmartIdleDecision::StateChanged
        );
        assert!(matches!(
            engine.status().phase,
            SmartIdlePhase::CountingDown { .. }
        ));

        // Cancel again and verify user input clears the watermark.
        assert!(engine.cancel_countdown());
        assert_eq!(
            engine.evaluate(idle_sample(135, Some(2), Some(0)), false, NO_LOCKS, 5),
            SmartIdleDecision::None
        );
        assert_eq!(engine.status().phase, SmartIdlePhase::Monitoring);

        // User input resets idle time (< 130).
        assert_eq!(
            engine.evaluate(idle_sample(0, Some(2), Some(0)), false, NO_LOCKS, 5),
            SmartIdleDecision::None
        );
        assert_eq!(
            engine.evaluate(idle_sample(60, Some(2), Some(0)), false, NO_LOCKS, 5),
            SmartIdleDecision::None
        );
        assert_eq!(
            engine.evaluate(idle_sample(65, Some(2), Some(0)), false, NO_LOCKS, 5),
            SmartIdleDecision::StateChanged
        );
        assert!(matches!(
            engine.status().phase,
            SmartIdlePhase::CountingDown { .. }
        ));

        // Cancel again and verify update_config clears the cancel watermark immediately.
        assert!(engine.cancel_countdown());
        assert_eq!(
            engine.evaluate(idle_sample(70, Some(2), Some(0)), false, NO_LOCKS, 5),
            SmartIdleDecision::None
        );
        assert_eq!(engine.status().phase, SmartIdlePhase::Monitoring);

        engine.update_config(cfg);
        assert_eq!(
            engine.evaluate(idle_sample(75, Some(2), Some(0)), false, NO_LOCKS, 5),
            SmartIdleDecision::None
        );
        assert_eq!(
            engine.evaluate(idle_sample(80, Some(2), Some(0)), false, NO_LOCKS, 5),
            SmartIdleDecision::StateChanged
        );
        assert!(matches!(
            engine.status().phase,
            SmartIdlePhase::CountingDown { .. }
        ));
    }

    #[test]
    fn time_asleep_neither_ends_a_countdown_nor_counts_as_idle() {
        const NIGHT: u32 = 8 * 60 * 60;
        assert!(RESUME_GAP < Duration::from_secs(u64::from(SMART_IDLE_GRACE_SECONDS)));

        for action in [SmartIdleAction::Sleep, SmartIdleAction::DisplayOff] {
            let cfg = SmartIdleConfig {
                enabled: true,
                idle_minutes: 1,
                max_cpu_percent: 10,
                max_net_kbps: 50,
                action,
            };
            let idle = |secs: u64| idle_sample(secs, Some(2), Some(0));

            // The PC goes to sleep in the middle of a countdown.
            let mut engine = SmartIdleEngine::new(cfg.clone());
            engine.evaluate(idle(60), false, NO_LOCKS, 5);
            engine.evaluate(idle(65), false, NO_LOCKS, 5);
            assert!(matches!(
                engine.status().phase,
                SmartIdlePhase::CountingDown { .. }
            ));

            let woke_at = 65 + u64::from(NIGHT);
            engine.hold_after_resume(woke_at);
            assert_eq!(
                engine.evaluate(idle(woke_at), false, NO_LOCKS, NIGHT),
                SmartIdleDecision::StateChanged
            );
            assert_eq!(engine.status().phase, SmartIdlePhase::Monitoring);

            // Nothing happens until the PC has been idle for the full time since it woke up.
            for since_wake in (5..60).step_by(5) {
                assert_eq!(
                    engine.evaluate(idle(woke_at + since_wake), false, NO_LOCKS, 5),
                    SmartIdleDecision::None
                );
            }
            engine.evaluate(idle(woke_at + 60), false, NO_LOCKS, 5);
            engine.evaluate(idle(woke_at + 65), false, NO_LOCKS, 5);
            assert_eq!(
                engine.status().phase,
                SmartIdlePhase::CountingDown {
                    seconds_remaining: SMART_IDLE_GRACE_SECONDS
                }
            );

            // An action that already ran stays latched until there is input.
            let mut engine = SmartIdleEngine::new(cfg);
            engine.evaluate(idle(60), false, NO_LOCKS, 5);
            engine.evaluate(idle(65), false, NO_LOCKS, 5);
            assert_eq!(
                engine.evaluate(idle(95), false, NO_LOCKS, 30),
                SmartIdleDecision::Trigger(action)
            );
            engine.hold_after_resume(woke_at);
            assert_eq!(
                engine.evaluate(idle(woke_at), false, NO_LOCKS, NIGHT),
                SmartIdleDecision::None
            );
            assert_eq!(engine.status().phase, SmartIdlePhase::Triggered);
            engine.evaluate(idle(0), false, NO_LOCKS, 5);
            assert_eq!(engine.status().phase, SmartIdlePhase::Monitoring);
        }
    }

    #[test]
    fn zero_tick_seconds_does_not_decrement_countdown() {
        let cfg = SmartIdleConfig {
            enabled: true,
            idle_minutes: 1,
            max_cpu_percent: 10,
            max_net_kbps: 50,
            action: SmartIdleAction::DisplayOff,
        };
        let mut engine = SmartIdleEngine::new(cfg);

        engine.evaluate(idle_sample(60, Some(2), Some(0)), false, NO_LOCKS, 5);
        engine.evaluate(idle_sample(65, Some(2), Some(0)), false, NO_LOCKS, 5);
        assert_eq!(
            engine.status().phase,
            SmartIdlePhase::CountingDown {
                seconds_remaining: SMART_IDLE_GRACE_SECONDS
            }
        );

        assert_eq!(
            engine.evaluate(idle_sample(65, Some(2), Some(0)), false, NO_LOCKS, 0),
            SmartIdleDecision::None
        );
        assert_eq!(
            engine.status().phase,
            SmartIdlePhase::CountingDown {
                seconds_remaining: SMART_IDLE_GRACE_SECONDS
            }
        );
    }

    mod prop_tests {
        use proptest::prelude::*;

        use super::*;

        #[derive(Debug, Clone)]
        struct EvalStep {
            sample: IdleMetricsSample,
            keep_awake_active: bool,
            sleep_locks: Option<RawExecutionState>,
            tick_secs: u32,
            cancel_before_eval: bool,
            resumed_before_eval: bool,
        }

        fn config_strategy() -> impl Strategy<Value = SmartIdleConfig> {
            (
                prop::bool::weighted(0.9),
                prop_oneof![
                    Just(0_u32),
                    Just(1),
                    Just(5),
                    Just(240),
                    Just(300),
                    0_u32..=300
                ],
                prop_oneof![
                    Just(0_u8),
                    Just(1),
                    Just(15),
                    Just(90),
                    Just(120),
                    0_u8..=120
                ],
                prop_oneof![
                    Just(0_u32),
                    Just(50),
                    Just(100_000),
                    Just(200_000),
                    0_u32..=150_000
                ],
                prop_oneof![
                    Just(SmartIdleAction::DisplayOff),
                    Just(SmartIdleAction::Sleep)
                ],
            )
                .prop_map(
                    |(enabled, idle_minutes, max_cpu_percent, max_net_kbps, action)| {
                        SmartIdleConfig {
                            enabled,
                            idle_minutes,
                            max_cpu_percent,
                            max_net_kbps,
                            action,
                        }
                    },
                )
        }

        fn step_strategy(sanitized: &SmartIdleConfig) -> impl Strategy<Value = EvalStep> + use<> {
            let req_idle = u64::from(sanitized.idle_minutes).saturating_mul(60);
            let max_cpu = sanitized.max_cpu_percent;
            let max_net = sanitized.max_net_kbps;

            let idle_strat = prop_oneof![
                2 => 0_u64..req_idle.max(1),
                5 => req_idle..=req_idle.saturating_add(180),
                2 => req_idle.saturating_mul(2)..=req_idle.saturating_mul(2).saturating_add(120),
                1 => any::<u64>(),
            ];
            let cpu_strat = prop_oneof![
                1 => Just(None),
                7 => (0_u8..=max_cpu).prop_map(Some),
                1 => (max_cpu.saturating_add(1)..=100_u8).prop_map(Some),
            ];
            let net_strat = prop_oneof![
                1 => Just(None),
                7 => (0_u32..=max_net).prop_map(Some),
                1 => (max_net.saturating_add(1)..=max_net.saturating_add(5_000)).prop_map(Some),
            ];
            let locks_strat = prop_oneof![
                16 => Just(NO_LOCKS),
                1 => Just(None),
                3 => any::<(bool, bool, bool)>().prop_map(|(system, display, away)| {
                    Some(RawExecutionState {
                        system_required: system,
                        display_required: display,
                        away_mode_required: away,
                    })
                }),
            ];
            let tick_strat = prop_oneof![
                1 => Just(0_u32),
                3 => Just(5_u32),
                2 => Just(15_u32),
                2 => Just(30_u32),
                2 => 1_u32..=45_u32,
            ];

            (
                idle_strat,
                cpu_strat,
                net_strat,
                prop::bool::weighted(0.12),
                locks_strat,
                tick_strat,
                prop::bool::weighted(0.10),
                prop::bool::weighted(0.05),
            )
                .prop_map(
                    |(
                        user_idle_seconds,
                        cpu_percent,
                        net_kbps,
                        keep_awake_active,
                        sleep_locks,
                        tick_secs,
                        cancel_before_eval,
                        resumed_before_eval,
                    )| EvalStep {
                        sample: IdleMetricsSample {
                            user_idle_seconds,
                            cpu_percent,
                            net_kbps,
                        },
                        keep_awake_active,
                        sleep_locks,
                        tick_secs,
                        cancel_before_eval,
                        resumed_before_eval,
                    },
                )
        }

        fn scenario_strategy() -> impl Strategy<Value = (SmartIdleConfig, Vec<EvalStep>)> {
            config_strategy().prop_flat_map(|cfg| {
                let sanitized = cfg.sanitized();
                (
                    Just(cfg),
                    prop::collection::vec(step_strategy(&sanitized), 1..=60),
                )
            })
        }

        proptest! {
            #![proptest_config(ProptestConfig {
                failure_persistence: None,
                cases: 256,
                ..ProptestConfig::default()
            })]

            #[test]
            fn prop_smart_idle_trigger_safety_and_single_fire(
                (raw_cfg, steps) in scenario_strategy(),
            ) {
                let mut engine = SmartIdleEngine::new(raw_cfg);
                let cfg = engine.status().config;
                let required_idle_secs = u64::from(cfg.idle_minutes).saturating_mul(60);

                prop_assert!((1..=240).contains(&cfg.idle_minutes));
                prop_assert!((1..=90).contains(&cfg.max_cpu_percent));
                prop_assert!(cfg.max_net_kbps <= 100_000);

                let mut oracle_latched = false;
                let mut oracle_consec: u8 = 0;
                let mut oracle_countdown: Option<u32> = None;
                let mut oracle_hold_from: Option<u64> = None;
                let mut oracle_last_idle: Option<u64> = None;

                for step in steps {
                    if step.cancel_before_eval {
                        let was_counting_down =
                            matches!(engine.status().phase, SmartIdlePhase::CountingDown { .. });
                        let canceled = engine.cancel_countdown();
                        prop_assert_eq!(canceled, was_counting_down);
                        if canceled {
                            oracle_consec = 0;
                            oracle_countdown = None;
                            oracle_hold_from = oracle_last_idle;
                        }
                    }

                    if step.resumed_before_eval {
                        engine.hold_after_resume(step.sample.user_idle_seconds);
                        oracle_hold_from = Some(step.sample.user_idle_seconds);
                    }

                    let decision =
                        engine.evaluate(step.sample, step.keep_awake_active, step.sleep_locks, step.tick_secs);
                    let phase = engine.status().phase;
                    oracle_last_idle = Some(step.sample.user_idle_seconds);

                    if !cfg.enabled {
                        prop_assert!(!matches!(decision, SmartIdleDecision::Trigger(_)));
                        prop_assert_eq!(phase, SmartIdlePhase::Disabled);
                        oracle_latched = false;
                        oracle_consec = 0;
                        oracle_countdown = None;
                        oracle_hold_from = None;
                        continue;
                    }

                    let user_idle_ok = step.sample.user_idle_seconds >= required_idle_secs;
                    let cpu_ok = step
                        .sample
                        .cpu_percent
                        .is_some_and(|cpu| cpu <= cfg.max_cpu_percent);
                    let net_ok = step
                        .sample
                        .net_kbps
                        .is_some_and(|net| net <= cfg.max_net_kbps);
                    let qualifies = user_idle_ok && cpu_ok && net_ok;

                    if oracle_latched && !user_idle_ok {
                        oracle_latched = false;
                    }

                    if let Some(hold_from) = oracle_hold_from
                        && (step.sample.user_idle_seconds < hold_from
                            || step.sample.user_idle_seconds
                                >= hold_from.saturating_add(required_idle_secs))
                    {
                        oracle_hold_from = None;
                    }

                    if step.keep_awake_active {
                        prop_assert!(
                            !matches!(decision, SmartIdleDecision::Trigger(_)),
                            "Smart Idle must never trigger while Keep Awake is active"
                        );
                        prop_assert_eq!(phase, SmartIdlePhase::PausedByKeepAwake);
                        oracle_consec = 0;
                        oracle_countdown = None;
                        continue;
                    }

                    let lock_pause = match (step.sleep_locks, cfg.action) {
                        (None, _) => Some(SmartIdlePhase::PausedByUnknownLock),
                        (Some(locks), SmartIdleAction::DisplayOff) if !locks.display_required => {
                            None
                        }
                        (locks, _) if locks == NO_LOCKS => None,
                        _ => Some(SmartIdlePhase::PausedByExternalLock),
                    };
                    if let Some(expected) = lock_pause {
                        prop_assert!(
                            !matches!(decision, SmartIdleDecision::Trigger(_)),
                            "Smart Idle must never override or guess about another app's sleep lock"
                        );
                        prop_assert_eq!(phase, expected);
                        oracle_consec = 0;
                        oracle_countdown = None;
                        continue;
                    }

                    if oracle_latched {
                        prop_assert!(
                            !matches!(decision, SmartIdleDecision::Trigger(_)),
                            "Smart Idle must never trigger a second time before user_idle_seconds < required_idle_seconds"
                        );
                        prop_assert_eq!(phase, SmartIdlePhase::Triggered);
                        oracle_consec = 0;
                        oracle_countdown = None;
                        continue;
                    }

                    if oracle_hold_from.is_some() || !qualifies {
                        prop_assert!(!matches!(decision, SmartIdleDecision::Trigger(_)));
                        prop_assert_eq!(phase, SmartIdlePhase::Monitoring);
                        oracle_consec = 0;
                        oracle_countdown = None;
                        continue;
                    }

                    if let Some(rem) = oracle_countdown {
                        if step.tick_secs == 0 {
                            prop_assert_eq!(decision, SmartIdleDecision::None);
                            prop_assert_eq!(
                                phase,
                                SmartIdlePhase::CountingDown {
                                    seconds_remaining: rem
                                }
                            );
                        } else {
                            let next = rem.saturating_sub(step.tick_secs);
                            if next == 0 {
                                prop_assert_eq!(decision, SmartIdleDecision::Trigger(cfg.action));
                                prop_assert_eq!(phase, SmartIdlePhase::Triggered);
                                oracle_latched = true;
                                oracle_countdown = None;
                                oracle_consec = 0;
                            } else {
                                prop_assert_eq!(decision, SmartIdleDecision::StateChanged);
                                prop_assert_eq!(
                                    phase,
                                    SmartIdlePhase::CountingDown {
                                        seconds_remaining: next
                                    }
                                );
                                oracle_countdown = Some(next);
                            }
                        }
                    } else {
                        oracle_consec = oracle_consec.saturating_add(1);
                        prop_assert!(
                            !matches!(decision, SmartIdleDecision::Trigger(_)),
                            "Smart Idle must satisfy hysteresis and grace countdown before triggering"
                        );
                        if oracle_consec >= REQUIRED_CONSECUTIVE_IDLE_SAMPLES {
                            prop_assert_eq!(
                                phase,
                                SmartIdlePhase::CountingDown {
                                    seconds_remaining: SMART_IDLE_GRACE_SECONDS
                                }
                            );
                            oracle_countdown = Some(SMART_IDLE_GRACE_SECONDS);
                        } else {
                            prop_assert_eq!(phase, SmartIdlePhase::Monitoring);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn reset_runtime_state_clears_phase_countdown_latch_and_samples_while_preserving_config() {
        let cfg = SmartIdleConfig {
            enabled: true,
            idle_minutes: 5,
            max_cpu_percent: 15,
            max_net_kbps: 100,
            action: SmartIdleAction::DisplayOff,
        };
        let mut engine = SmartIdleEngine::new(cfg.clone());

        // Drive into Triggered (latched) with populated telemetry samples.
        assert_eq!(
            engine.evaluate(idle_sample(300, Some(5), Some(20)), false, NO_LOCKS, 5),
            SmartIdleDecision::None
        );
        assert_eq!(
            engine.evaluate(idle_sample(305, Some(5), Some(20)), false, NO_LOCKS, 5),
            SmartIdleDecision::StateChanged
        );
        assert_eq!(
            engine.evaluate(idle_sample(335, Some(4), Some(10)), false, NO_LOCKS, 30),
            SmartIdleDecision::Trigger(SmartIdleAction::DisplayOff)
        );
        assert_eq!(engine.status().phase, SmartIdlePhase::Triggered);
        assert_eq!(engine.status().last_idle_seconds, Some(335));
        assert_eq!(engine.status().last_cpu_percent, Some(4));
        assert_eq!(engine.status().last_net_kbps, Some(10));

        engine.hold_after_resume(335);
        engine.reset_runtime_state();

        let status = engine.status();
        assert_eq!(status.config, cfg.sanitized());
        assert_eq!(status.phase, SmartIdlePhase::Monitoring);
        assert_eq!(status.last_idle_seconds, None);
        assert_eq!(status.last_cpu_percent, None);
        assert_eq!(status.last_net_kbps, None);

        // After reset, neither Triggered latch nor resume hold persists; 2 fresh samples arm countdown.
        assert_eq!(
            engine.evaluate(idle_sample(340, Some(3), Some(5)), false, NO_LOCKS, 5),
            SmartIdleDecision::None
        );
        assert_eq!(engine.status().phase, SmartIdlePhase::Monitoring);
        assert_eq!(
            engine.evaluate(idle_sample(345, Some(3), Some(5)), false, NO_LOCKS, 5),
            SmartIdleDecision::StateChanged
        );
        assert_eq!(
            engine.status().phase,
            SmartIdlePhase::CountingDown {
                seconds_remaining: SMART_IDLE_GRACE_SECONDS
            }
        );

        // Disabled config resets cleanly to Disabled.
        let mut disabled_engine = SmartIdleEngine::new(SmartIdleConfig {
            enabled: false,
            ..cfg
        });
        let _ = disabled_engine.evaluate(idle_sample(300, Some(5), Some(10)), false, NO_LOCKS, 5);
        disabled_engine.reset_runtime_state();
        assert_eq!(disabled_engine.status().phase, SmartIdlePhase::Disabled);
        assert_eq!(disabled_engine.status().last_idle_seconds, None);
    }
}
