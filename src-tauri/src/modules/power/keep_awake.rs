use std::sync::{Arc, Condvar, Mutex, RwLock, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use chrono::{Duration as ChronoDuration, Utc};

use crate::core::error::{AppError, ErrorCode};
use crate::core::platform::power::PowerPlatform;
use crate::modules::power::types::{KeepAwakeMode, KeepAwakeState};

pub const MIN_AWAKE_MINUTES: u32 = 1;
pub const MAX_AWAKE_MINUTES: u32 = 24 * 60;

struct ActiveSession {
    stop_signal: Arc<(Mutex<bool>, Condvar)>,
    handle: Option<JoinHandle<()>>,
}

/// Manages a single dedicated OS thread for `SetThreadExecutionState`.
///
/// Windows tracks `ES_CONTINUOUS` flags per thread. Keeping one dedicated
/// thread strictly while Keep Awake is active ensures:
/// 1. Zero threads exist when Keep Awake is inactive or the `power` module is disabled.
/// 2. The exact same thread that sets `ES_SYSTEM_REQUIRED` / `ES_DISPLAY_REQUIRED`
///    always clears it with `ES_CONTINUOUS` on manual stop, timer expiry, or shutdown.
pub struct KeepAwakeController {
    platform: Arc<dyn PowerPlatform>,
    state: Arc<RwLock<KeepAwakeState>>,
    session: Mutex<Option<ActiveSession>>,
}

impl KeepAwakeController {
    pub fn new(platform: Arc<dyn PowerPlatform>, default_keep_display_on: bool) -> Self {
        Self {
            platform,
            state: Arc::new(RwLock::new(KeepAwakeState {
                keep_display_on: default_keep_display_on,
                ..KeepAwakeState::default()
            })),
            session: Mutex::new(None),
        }
    }

    pub fn state(&self) -> KeepAwakeState {
        self.state.read().map(|g| g.clone()).unwrap_or_default()
    }

    pub fn is_active(&self) -> bool {
        self.state.read().map(|g| g.active).unwrap_or(false)
    }

    pub fn start(
        &self,
        duration_minutes: Option<u32>,
        keep_display_on: bool,
        on_expired: impl FnOnce() + Send + 'static,
    ) -> Result<KeepAwakeState, AppError> {
        if let Some(mins) = duration_minutes
            && !(MIN_AWAKE_MINUTES..=MAX_AWAKE_MINUTES).contains(&mins)
        {
            return Err(AppError::user(
                ErrorCode::InvalidInput,
                format!(
                    "Keep Awake duration must be between {MIN_AWAKE_MINUTES} and {MAX_AWAKE_MINUTES} minutes"
                ),
            ));
        }

        let duration = duration_minutes.map(|m| Duration::from_secs(u64::from(m) * 60));
        self.start_with_duration(duration, duration_minutes, keep_display_on, on_expired)
    }

    pub(crate) fn start_with_duration(
        &self,
        duration: Option<Duration>,
        duration_minutes: Option<u32>,
        keep_display_on: bool,
        on_expired: impl FnOnce() + Send + 'static,
    ) -> Result<KeepAwakeState, AppError> {
        // Always cleanly stop any prior session so its owning thread clears ES_CONTINUOUS.
        self.stop_inner();

        let stop_signal = Arc::new((Mutex::new(false), Condvar::new()));
        let signal_clone = Arc::clone(&stop_signal);
        let platform_clone = Arc::clone(&self.platform);
        let state_clone = Arc::clone(&self.state);
        let (init_tx, init_rx) = mpsc::channel::<Result<(), AppError>>();

        let now = Utc::now();
        let expires_at = duration.map(|dur| {
            let millis = i64::try_from(dur.as_millis()).unwrap_or(i64::MAX);
            (now + ChronoDuration::milliseconds(millis)).to_rfc3339()
        });

        let active_state = KeepAwakeState {
            active: true,
            mode: if duration.is_some() {
                KeepAwakeMode::Timed
            } else {
                KeepAwakeMode::Indefinite
            },
            keep_display_on,
            duration_minutes,
            started_at: Some(now.to_rfc3339()),
            expires_at,
        };

        let handle = thread::Builder::new()
            .name("caliber-keep-awake".into())
            .spawn(move || {
                if let Err(err) = platform_clone.set_thread_execution_state(true, keep_display_on) {
                    let _ = init_tx.send(Err(err));
                    return;
                }
                let _ = init_tx.send(Ok(()));

                let (lock, cvar) = &*signal_clone;
                let expired = match duration {
                    None => {
                        if let Ok(mut stopped) = lock.lock() {
                            while !*stopped {
                                match cvar.wait(stopped) {
                                    Ok(guard) => stopped = guard,
                                    Err(_) => break,
                                }
                            }
                        }
                        false
                    }
                    Some(total) => {
                        let deadline = Instant::now() + total;
                        let mut timed_out = false;
                        if let Ok(mut stopped) = lock.lock() {
                            while !*stopped {
                                let now_inst = Instant::now();
                                if now_inst >= deadline {
                                    timed_out = true;
                                    break;
                                }
                                let remaining = deadline.saturating_duration_since(now_inst);
                                match cvar.wait_timeout(stopped, remaining) {
                                    Ok((guard, result)) => {
                                        stopped = guard;
                                        if result.timed_out() && !*stopped {
                                            timed_out = true;
                                            break;
                                        }
                                    }
                                    Err(_) => break,
                                }
                            }
                        }
                        timed_out
                    }
                };

                // Release execution state on the EXACT SAME thread that acquired it.
                if let Err(err) = platform_clone.set_thread_execution_state(false, false) {
                    tracing::warn!(error = %err, "Failed to restore Windows thread execution state");
                }

                if expired {
                    if let Ok(mut guard) = state_clone.write() {
                        *guard = KeepAwakeState {
                            keep_display_on,
                            ..KeepAwakeState::default()
                        };
                    }
                    on_expired();
                }
            })
            .map_err(|err| {
                AppError::internal(ErrorCode::Internal, "Failed to spawn Keep Awake thread")
                    .with_detail(err.to_string())
            })?;

        match init_rx.recv() {
            Ok(Ok(())) => {}
            Ok(Err(err)) => {
                let _ = handle.join();
                return Err(err);
            }
            Err(_) => {
                let _ = handle.join();
                return Err(AppError::internal(
                    ErrorCode::PowerApiFailed,
                    "Keep Awake worker exited unexpectedly during initialization",
                ));
            }
        }

        if let Ok(mut guard) = self.state.write() {
            *guard = active_state.clone();
        }
        if let Ok(mut session) = self.session.lock() {
            *session = Some(ActiveSession {
                stop_signal,
                handle: Some(handle),
            });
        }

        Ok(active_state)
    }

    /// Stops Keep Awake if active and blocks briefly until the owning thread clears `ES_CONTINUOUS`.
    /// Returns `true` if an active session was stopped.
    pub fn stop(&self) -> bool {
        let was_active = self.is_active();
        self.stop_inner();
        was_active
    }

    fn stop_inner(&self) {
        let existing = self.session.lock().ok().and_then(|mut guard| guard.take());
        if let Some(mut session) = existing {
            let (lock, cvar) = &*session.stop_signal;
            if let Ok(mut stopped) = lock.lock() {
                *stopped = true;
                cvar.notify_all();
            }
            if let Some(handle) = session.handle.take() {
                let _ = handle.join();
            }
        }

        if let Ok(mut guard) = self.state.write() {
            let keep_display = guard.keep_display_on;
            *guard = KeepAwakeState {
                keep_display_on: keep_display,
                ..KeepAwakeState::default()
            };
        }
    }
}

impl Drop for KeepAwakeController {
    fn drop(&mut self) {
        self.stop_inner();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::thread::ThreadId;

    use crate::core::config::SmartIdleAction;
    use crate::core::platform::power::{IdleMetricsSample, RawPowerPlan};

    use super::*;

    struct RecordingPlatform {
        calls: Mutex<Vec<(ThreadId, bool, bool)>>,
        fail_set: AtomicBool,
    }

    impl RecordingPlatform {
        fn new() -> Self {
            Self {
                calls: Mutex::new(Vec::new()),
                fail_set: AtomicBool::new(false),
            }
        }
    }

    impl PowerPlatform for RecordingPlatform {
        fn set_thread_execution_state(
            &self,
            keep_system: bool,
            keep_display: bool,
        ) -> Result<(), AppError> {
            if keep_system && self.fail_set.load(Ordering::SeqCst) {
                return Err(AppError::unavailable("simulated execution state failure"));
            }
            self.calls
                .lock()
                .unwrap()
                .push((thread::current().id(), keep_system, keep_display));
            Ok(())
        }

        fn list_power_plans(&self) -> Result<Vec<RawPowerPlan>, AppError> {
            Ok(Vec::new())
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

    #[test]
    fn acquires_and_releases_execution_state_on_exact_same_thread() {
        let platform = Arc::new(RecordingPlatform::new());
        let controller = KeepAwakeController::new(platform.clone(), true);

        let started = controller.start(None, true, || {}).unwrap();
        assert!(started.active);
        assert_eq!(started.mode, KeepAwakeMode::Indefinite);
        assert!(controller.is_active());

        assert!(controller.stop());
        assert!(!controller.is_active());
        assert!(!controller.stop()); // idempotent

        let calls = platform.calls.lock().unwrap();
        assert_eq!(calls.len(), 2);
        assert!(calls[0].1);
        assert!(calls[0].2);
        assert!(!calls[1].1);
        assert!(!calls[1].2);
        // Crucial Windows invariant: set and clear MUST happen on the exact same thread.
        assert_eq!(calls[0].0, calls[1].0);
    }

    #[test]
    fn timed_session_expires_and_invokes_callback_while_clearing_state() {
        let platform = Arc::new(RecordingPlatform::new());
        let controller = KeepAwakeController::new(platform.clone(), false);

        let expired_signal = Arc::new((Mutex::new(false), Condvar::new()));
        let signal_clone = Arc::clone(&expired_signal);

        let state = controller
            .start_with_duration(Some(Duration::from_millis(60)), Some(1), false, move || {
                let (lock, cvar) = &*signal_clone;
                if let Ok(mut done) = lock.lock() {
                    *done = true;
                    cvar.notify_all();
                }
            })
            .unwrap();
        assert!(state.active);
        assert_eq!(state.mode, KeepAwakeMode::Timed);

        let (lock, cvar) = &*expired_signal;
        let guard = lock.lock().unwrap();
        let (guard, _) = cvar
            .wait_timeout_while(guard, Duration::from_secs(2), |done| !*done)
            .unwrap();
        assert!(*guard, "Expected timed Keep Awake session to expire");
        assert!(!controller.is_active());

        let calls = platform.calls.lock().unwrap();
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].0, calls[1].0);
        assert!(!calls[1].1);
    }

    #[test]
    fn rejects_invalid_duration_and_propagates_platform_error() {
        let platform = Arc::new(RecordingPlatform::new());
        let controller = KeepAwakeController::new(platform.clone(), true);

        let err = controller.start(Some(0), true, || {}).unwrap_err();
        assert_eq!(err.code, ErrorCode::InvalidInput);

        platform.fail_set.store(true, Ordering::SeqCst);
        let err = controller.start(Some(30), true, || {}).unwrap_err();
        assert_eq!(err.code, ErrorCode::Unavailable);
        assert!(!controller.is_active());
    }
}
