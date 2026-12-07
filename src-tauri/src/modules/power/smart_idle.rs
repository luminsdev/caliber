use std::sync::{Arc, Condvar, Mutex, RwLock};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crate::core::config::{SmartIdleAction, SmartIdleConfig};
use crate::core::error::{AppError, ErrorCode};
use crate::core::platform::power::{IdleMetricsSample, PowerPlatform};
use crate::modules::power::types::{SmartIdleDryRunResult, SmartIdlePhase, SmartIdleStatus};

pub const SMART_IDLE_POLL_SECONDS: u64 = 5;
pub const SMART_IDLE_GRACE_SECONDS: u32 = 30;
pub const REQUIRED_CONSECUTIVE_IDLE_SAMPLES: u8 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SmartIdleDecision {
    None,
    StateChanged,
    Trigger(SmartIdleAction),
}

/// Pure, clock-independent Smart Idle hysteresis & countdown state machine.
pub struct SmartIdleEngine {
    config: SmartIdleConfig,
    phase: SmartIdlePhase,
    consecutive_idle_samples: u8,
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
            last_idle_seconds: None,
            last_cpu_percent: None,
            last_net_kbps: None,
        }
    }

    pub fn update_config(&mut self, config: SmartIdleConfig) {
        self.config = config.sanitized();
        self.consecutive_idle_samples = 0;
        self.phase = if self.config.enabled {
            SmartIdlePhase::Monitoring
        } else {
            SmartIdlePhase::Disabled
        };
    }

    pub fn cancel_countdown(&mut self) -> bool {
        if matches!(self.phase, SmartIdlePhase::CountingDown { .. }) {
            self.consecutive_idle_samples = 0;
            self.phase = if self.config.enabled {
                SmartIdlePhase::Monitoring
            } else {
                SmartIdlePhase::Disabled
            };
            return true;
        }
        false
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
        tick_seconds: u32,
    ) -> SmartIdleDecision {
        let idle_secs = u32::try_from(sample.user_idle_seconds).unwrap_or(u32::MAX);
        self.last_idle_seconds = Some(idle_secs);
        self.last_cpu_percent = sample.cpu_percent;
        self.last_net_kbps = sample.net_kbps;

        if !self.config.enabled {
            let changed = self.phase != SmartIdlePhase::Disabled;
            self.phase = SmartIdlePhase::Disabled;
            self.consecutive_idle_samples = 0;
            return if changed {
                SmartIdleDecision::StateChanged
            } else {
                SmartIdleDecision::None
            };
        }

        if keep_awake_active {
            let changed = self.phase != SmartIdlePhase::PausedByKeepAwake;
            self.phase = SmartIdlePhase::PausedByKeepAwake;
            self.consecutive_idle_samples = 0;
            return if changed {
                SmartIdleDecision::StateChanged
            } else {
                SmartIdleDecision::None
            };
        }

        let required_idle = self.config.idle_minutes.saturating_mul(60);
        let user_idle_ok = idle_secs >= required_idle;
        let cpu_ok = sample
            .cpu_percent
            .is_some_and(|cpu| cpu <= self.config.max_cpu_percent);
        let net_ok = sample
            .net_kbps
            .is_some_and(|net| net <= self.config.max_net_kbps);

        let meets_all = user_idle_ok && cpu_ok && net_ok;

        if !meets_all {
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
                // Wait until user input resets idle time before arming again.
                SmartIdleDecision::None
            }
            SmartIdlePhase::CountingDown { seconds_remaining } => {
                let next = seconds_remaining.saturating_sub(tick_seconds.max(1));
                if next == 0 {
                    self.phase = SmartIdlePhase::Triggered;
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
            | SmartIdlePhase::PausedByKeepAwake => {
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
) -> SmartIdleDryRunResult {
    let sanitized = config.sanitized();
    let user_idle_seconds = u32::try_from(sample.user_idle_seconds).unwrap_or(u32::MAX);
    let required_idle_seconds = sanitized.idle_minutes.saturating_mul(60);

    let idle_ok = user_idle_seconds >= required_idle_seconds;
    let cpu_ok = sample
        .cpu_percent
        .is_some_and(|cpu| cpu <= sanitized.max_cpu_percent);
    let net_ok = sample
        .net_kbps
        .is_some_and(|net| net <= sanitized.max_net_kbps);
    let would_trigger = !keep_awake_active && idle_ok && cpu_ok && net_ok;

    let summary = if keep_awake_active {
        "Inhibited: Keep Awake is currently active and overrides Smart Idle.".to_string()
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
        if !idle_ok {
            blockers.push(format!(
                "user idle {user_idle_seconds}s < {required_idle_seconds}s"
            ));
        }
        if !cpu_ok {
            blockers.push(format!(
                "CPU {}% > {}%",
                sample.cpu_percent.unwrap_or(0),
                sanitized.max_cpu_percent
            ));
        }
        if !net_ok {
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

struct ActiveWatcher {
    stop_signal: Arc<(Mutex<bool>, Condvar)>,
    handle: Option<JoinHandle<()>>,
}

/// Owns the optional Smart Idle background watcher thread.
///
/// Invariant: **zero threads exist** when `config.enabled == false` or when the `power` module is stopped.
pub struct SmartIdleController {
    platform: Arc<dyn PowerPlatform>,
    engine: Arc<RwLock<SmartIdleEngine>>,
    watcher: Mutex<Option<ActiveWatcher>>,
}

impl SmartIdleController {
    pub fn new(platform: Arc<dyn PowerPlatform>, config: SmartIdleConfig) -> Self {
        Self {
            platform,
            engine: Arc::new(RwLock::new(SmartIdleEngine::new(config))),
            watcher: Mutex::new(None),
        }
    }

    pub fn status(&self) -> SmartIdleStatus {
        self.engine.read().map(|e| e.status()).unwrap_or_default()
    }

    pub fn update_config(&self, config: SmartIdleConfig) -> SmartIdleStatus {
        if let Ok(mut engine) = self.engine.write() {
            engine.update_config(config);
            engine.status()
        } else {
            SmartIdleStatus::default()
        }
    }

    pub fn cancel_countdown(&self) -> bool {
        self.engine
            .write()
            .map(|mut e| e.cancel_countdown())
            .unwrap_or(false)
    }

    pub fn dry_run(&self, keep_awake_active: bool) -> Result<SmartIdleDryRunResult, AppError> {
        let sample = self.platform.sample_idle_metrics()?;
        let config = self
            .engine
            .read()
            .map(|e| e.status().config)
            .unwrap_or_default();
        Ok(evaluate_dry_run(&config, sample, keep_awake_active))
    }

    pub fn start_watcher(
        &self,
        is_keep_awake_active: impl Fn() -> bool + Send + 'static,
        on_state_change: impl Fn() + Send + 'static,
        on_triggered: impl Fn(SmartIdleAction, Result<(), AppError>) + Send + 'static,
    ) -> Result<(), AppError> {
        self.stop_watcher();

        let enabled = self
            .engine
            .read()
            .map(|e| e.status().config.enabled)
            .unwrap_or(false);
        if !enabled {
            return Ok(());
        }

        let stop_signal = Arc::new((Mutex::new(false), Condvar::new()));
        let signal_clone = Arc::clone(&stop_signal);
        let platform_clone = Arc::clone(&self.platform);
        let engine_clone = Arc::clone(&self.engine);

        let handle = thread::Builder::new()
            .name("caliber-smart-idle".into())
            .spawn(move || {
                // Take one baseline sample immediately so CPU/network deltas are ready on the first tick.
                let _ = platform_clone.sample_idle_metrics();

                let (lock, cvar) = &*signal_clone;
                let interval = Duration::from_secs(SMART_IDLE_POLL_SECONDS);
                let tick_secs = u32::try_from(SMART_IDLE_POLL_SECONDS).unwrap_or(5);

                loop {
                    {
                        let Ok(stopped) = lock.lock() else {
                            break;
                        };
                        if *stopped {
                            break;
                        }
                        match cvar.wait_timeout(stopped, interval) {
                            Ok((guard, _)) => {
                                if *guard {
                                    break;
                                }
                            }
                            Err(_) => break,
                        }
                    }

                    let sample = match platform_clone.sample_idle_metrics() {
                        Ok(sample) => sample,
                        Err(err) => {
                            tracing::warn!(error = %err, "Smart Idle metric sample failed");
                            continue;
                        }
                    };

                    let keep_awake = is_keep_awake_active();
                    let decision = match engine_clone.write() {
                        Ok(mut eng) => eng.evaluate(sample, keep_awake, tick_secs),
                        Err(_) => break,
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
            .map_err(|err| {
                AppError::internal(ErrorCode::Internal, "Failed to spawn Smart Idle thread")
                    .with_detail(err.to_string())
            })?;

        if let Ok(mut guard) = self.watcher.lock() {
            *guard = Some(ActiveWatcher {
                stop_signal,
                handle: Some(handle),
            });
        }

        Ok(())
    }

    pub fn stop_watcher(&self) {
        let existing = self.watcher.lock().ok().and_then(|mut g| g.take());
        if let Some(mut watcher) = existing {
            let (lock, cvar) = &*watcher.stop_signal;
            if let Ok(mut stopped) = lock.lock() {
                *stopped = true;
                cvar.notify_all();
            }
            if let Some(handle) = watcher.handle.take() {
                let _ = handle.join();
            }
        }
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
            engine.evaluate(idle_sample(300, Some(5), Some(20)), false, 5),
            SmartIdleDecision::None
        );
        assert_eq!(engine.status().phase, SmartIdlePhase::Monitoring);

        // Second consecutive qualifying tick starts the 30s grace countdown
        assert_eq!(
            engine.evaluate(idle_sample(305, Some(4), Some(10)), false, 5),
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
                engine.evaluate(idle_sample(320, Some(3), Some(5)), false, 5),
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
            engine.evaluate(idle_sample(335, Some(2), Some(5)), false, 5),
            SmartIdleDecision::Trigger(SmartIdleAction::DisplayOff)
        );
        assert_eq!(engine.status().phase, SmartIdlePhase::Triggered);

        // Staying idle after trigger does not repeatedly fire
        assert_eq!(
            engine.evaluate(idle_sample(340, Some(2), Some(5)), false, 5),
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

        engine.evaluate(idle_sample(60, Some(2), Some(0)), false, 5);
        engine.evaluate(idle_sample(65, Some(2), Some(0)), false, 5);
        assert!(matches!(
            engine.status().phase,
            SmartIdlePhase::CountingDown { .. }
        ));

        // Keep Awake overrides immediately
        assert_eq!(
            engine.evaluate(idle_sample(70, Some(2), Some(0)), true, 5),
            SmartIdleDecision::StateChanged
        );
        assert_eq!(engine.status().phase, SmartIdlePhase::PausedByKeepAwake);

        // Re-enter countdown and cancel manually
        engine.evaluate(idle_sample(75, Some(2), Some(0)), false, 5);
        engine.evaluate(idle_sample(80, Some(2), Some(0)), false, 5);
        assert!(engine.cancel_countdown());
        assert_eq!(engine.status().phase, SmartIdlePhase::Monitoring);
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

        let blocked = evaluate_dry_run(&cfg, idle_sample(120, Some(35), Some(200)), false);
        assert!(!blocked.would_trigger);
        assert!(blocked.summary.contains("user idle"));
        assert!(blocked.summary.contains("CPU 35%"));
        assert!(blocked.summary.contains("network 200 KB/s"));

        let inhibited = evaluate_dry_run(&cfg, idle_sample(900, Some(2), Some(0)), true);
        assert!(!inhibited.would_trigger);
        assert!(inhibited.keep_awake_inhibiting);

        let ready = evaluate_dry_run(&cfg, idle_sample(900, Some(2), Some(0)), false);
        assert!(ready.would_trigger);
    }
}
