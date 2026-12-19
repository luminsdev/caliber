use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock, mpsc};
use std::time::{Duration, Instant};

use jiff::{SignedDuration, Timestamp};

use crate::core::error::{AppError, ErrorCode};
use crate::core::platform::power::PowerPlatform;
use crate::core::stoppable_thread::StoppableThread;
use crate::modules::power::types::{KeepAwakeMode, KeepAwakeState};

pub const MIN_AWAKE_MINUTES: u32 = 1;
pub const MAX_AWAKE_MINUTES: u32 = 24 * 60;

/// Stack-owned RAII guard ensuring `SetThreadExecutionState(ES_CONTINUOUS)` is always restored
/// on the exact worker thread that acquired it, including during stack unwind.
struct ExecutionStateGuard {
    platform: Arc<dyn PowerPlatform>,
}

impl ExecutionStateGuard {
    fn acquire(platform: Arc<dyn PowerPlatform>, keep_display_on: bool) -> Result<Self, AppError> {
        platform.set_thread_execution_state(true, keep_display_on)?;
        Ok(Self { platform })
    }
}

impl Drop for ExecutionStateGuard {
    fn drop(&mut self) {
        if let Err(err) = self.platform.set_thread_execution_state(false, false) {
            tracing::warn!(error = %err, "Failed to restore Windows thread execution state");
        }
    }
}

struct KeepAwakeInner {
    session_id: u64,
    state: KeepAwakeState,
    deadline: Option<Instant>,
}

struct StartParams {
    duration: Option<Duration>,
    duration_minutes: Option<u32>,
    keep_display_on: bool,
    preserve_started_at: Option<String>,
    preserve_expires_at: Option<String>,
    preserve_deadline: Option<Instant>,
}

/// Manages a single dedicated OS thread for `SetThreadExecutionState`.
///
/// Windows tracks `ES_CONTINUOUS` flags per thread. Keeping one dedicated
/// thread strictly while Keep Awake is active ensures:
/// 1. Zero threads exist when Keep Awake is inactive or the `power` module is disabled.
/// 2. The exact same thread that sets `ES_SYSTEM_REQUIRED` / `ES_DISPLAY_REQUIRED`
///    always clears it with `ES_CONTINUOUS` on manual stop, timer expiry, unwind, or shutdown.
///
/// Lock hierarchy (deadlock-free DAG):
/// `op_lock` -> `worker` (`StoppableThread`) -> `state`.
/// The worker thread **never** acquires `op_lock` or `worker`, and never holds `state` across
/// `on_expired()`. External callers never hold `state` across `worker.stop()` / `worker.replace()`.
pub struct KeepAwakeController {
    platform: Arc<dyn PowerPlatform>,
    op_lock: Mutex<()>,
    next_session_id: AtomicU64,
    state: Arc<RwLock<KeepAwakeInner>>,
    worker: StoppableThread,
}

impl KeepAwakeController {
    pub fn new(platform: Arc<dyn PowerPlatform>, default_keep_display_on: bool) -> Self {
        Self {
            platform,
            op_lock: Mutex::new(()),
            next_session_id: AtomicU64::new(1),
            state: Arc::new(RwLock::new(KeepAwakeInner {
                session_id: 0,
                state: KeepAwakeState {
                    keep_display_on: default_keep_display_on,
                    ..KeepAwakeState::default()
                },
                deadline: None,
            })),
            worker: StoppableThread::new(),
        }
    }

    pub fn state(&self) -> KeepAwakeState {
        self.state
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .state
            .clone()
    }

    pub fn is_active(&self) -> bool {
        self.state
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .state
            .active
    }

    #[cfg(test)]
    pub(crate) fn is_worker_running(&self) -> bool {
        self.worker.is_running()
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
        let _op = self
            .op_lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        self.start_locked(
            StartParams {
                duration,
                duration_minutes,
                keep_display_on,
                preserve_started_at: None,
                preserve_expires_at: None,
                preserve_deadline: None,
            },
            on_expired,
        )
    }

    /// Updates `keep_display_on` without resetting an active timed Keep Awake countdown.
    ///
    /// While inactive, updates the stored flag in-place with zero threads spawned.
    pub fn update_keep_display_on(
        &self,
        keep_display_on: bool,
        on_expired: impl FnOnce() + Send + 'static,
    ) -> Result<KeepAwakeState, AppError> {
        let _op = self
            .op_lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());

        let (current_state, current_deadline) = {
            let guard = self
                .state
                .read()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            (guard.state.clone(), guard.deadline)
        };

        if !current_state.active {
            let mut guard = self
                .state
                .write()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            guard.state.keep_display_on = keep_display_on;
            return Ok(guard.state.clone());
        }

        if current_state.keep_display_on == keep_display_on {
            return Ok(current_state);
        }

        match current_state.mode {
            KeepAwakeMode::Timed => {
                let remaining = current_deadline
                    .map(|d| d.saturating_duration_since(Instant::now()))
                    .unwrap_or(Duration::ZERO);
                if remaining.is_zero() {
                    self.stop_locked();
                    let mut guard = self
                        .state
                        .write()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    guard.state.keep_display_on = keep_display_on;
                    return Ok(guard.state.clone());
                }
                self.start_locked(
                    StartParams {
                        duration: Some(remaining),
                        duration_minutes: current_state.duration_minutes,
                        keep_display_on,
                        preserve_started_at: current_state.started_at,
                        preserve_expires_at: current_state.expires_at,
                        preserve_deadline: current_deadline,
                    },
                    on_expired,
                )
            }
            KeepAwakeMode::Indefinite => self.start_locked(
                StartParams {
                    duration: None,
                    duration_minutes: None,
                    keep_display_on,
                    preserve_started_at: current_state.started_at,
                    preserve_expires_at: None,
                    preserve_deadline: None,
                },
                on_expired,
            ),
            KeepAwakeMode::Off => {
                let mut guard = self
                    .state
                    .write()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                guard.state.keep_display_on = keep_display_on;
                Ok(guard.state.clone())
            }
        }
    }

    fn start_locked(
        &self,
        params: StartParams,
        on_expired: impl FnOnce() + Send + 'static,
    ) -> Result<KeepAwakeState, AppError> {
        let StartParams {
            duration,
            duration_minutes,
            keep_display_on,
            preserve_started_at,
            preserve_expires_at,
            preserve_deadline,
        } = params;

        // Always cleanly stop any prior session so its owning thread clears ES_CONTINUOUS.
        self.stop_locked();

        let my_id = self.next_session_id.fetch_add(1, Ordering::Relaxed);
        let platform_clone = Arc::clone(&self.platform);
        let state_clone = Arc::clone(&self.state);
        let (init_tx, init_rx) = mpsc::channel::<Result<(), AppError>>();

        let now = Timestamp::now();
        let deadline =
            preserve_deadline.or_else(|| duration.and_then(|dur| Instant::now().checked_add(dur)));
        let started_at = preserve_started_at.unwrap_or_else(|| now.to_string());
        let expires_at = preserve_expires_at.or_else(|| {
            duration.map(|dur| {
                let signed = SignedDuration::try_from(dur).unwrap_or(SignedDuration::MAX);
                now.checked_add(signed)
                    .unwrap_or(Timestamp::MAX)
                    .to_string()
            })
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
            started_at: Some(started_at),
            expires_at,
        };
        let worker_active_state = active_state.clone();

        self.worker.replace("caliber-keep-awake", move |signal| {
            let exec_guard = match ExecutionStateGuard::acquire(platform_clone, keep_display_on) {
                Ok(guard) => guard,
                Err(err) => {
                    let _ = init_tx.send(Err(err));
                    return;
                }
            };

            // Publish active state before notifying caller so a fast timed expiry can never
            // race with the caller overwriting state back to active.
            {
                let mut guard = state_clone
                    .write()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                *guard = KeepAwakeInner {
                    session_id: my_id,
                    state: worker_active_state,
                    deadline,
                };
            }

            let _ = init_tx.send(Ok(()));

            let expired = match duration {
                None => {
                    signal.wait();
                    false
                }
                Some(total) => {
                    let rem = deadline
                        .map(|d| d.saturating_duration_since(Instant::now()))
                        .unwrap_or(total);
                    !signal.wait_timeout(rem)
                }
            };

            // Release execution state on the EXACT SAME thread that acquired it before notifying.
            drop(exec_guard);

            if expired {
                {
                    let mut guard = state_clone
                        .write()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    if guard.session_id == my_id {
                        guard.state = KeepAwakeState {
                            keep_display_on,
                            ..KeepAwakeState::default()
                        };
                        guard.deadline = None;
                    }
                }
                on_expired();
            }
        })?;

        match init_rx.recv() {
            Ok(Ok(())) => Ok(active_state),
            Ok(Err(err)) => {
                self.worker.stop();
                Err(err)
            }
            Err(_) => {
                self.stop_locked();
                Err(AppError::internal(
                    ErrorCode::PowerApiFailed,
                    "Keep Awake worker exited unexpectedly during initialization",
                ))
            }
        }
    }

    /// Stops Keep Awake if active and blocks briefly until the owning thread clears `ES_CONTINUOUS`.
    /// Returns `true` if an active session was stopped by this call.
    pub fn stop(&self) -> bool {
        let _op = self
            .op_lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        self.stop_locked()
    }

    fn stop_locked(&self) -> bool {
        // Stop and join worker WITHOUT holding `state` so an expiring worker can never deadlock.
        self.worker.stop();

        let mut guard = self
            .state
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let was_active = guard.state.active;
        let keep_display = guard.state.keep_display_on;
        guard.state = KeepAwakeState {
            keep_display_on: keep_display,
            ..KeepAwakeState::default()
        };
        guard.deadline = None;
        was_active
    }
}

impl Drop for KeepAwakeController {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Barrier, Condvar};
    use std::thread::{self, ThreadId};

    use crate::core::config::SmartIdleAction;
    use crate::core::platform::power::{IdleMetricsSample, RawPowerPlan};

    use super::*;

    struct RecordingPlatform {
        calls: Mutex<Vec<(ThreadId, bool, bool)>>,
        active_threads: AtomicUsize,
        acquire_delay: Duration,
        fail_set: AtomicBool,
    }

    impl RecordingPlatform {
        fn new() -> Self {
            Self::with_delay(Duration::ZERO)
        }

        fn with_delay(acquire_delay: Duration) -> Self {
            Self {
                calls: Mutex::new(Vec::new()),
                active_threads: AtomicUsize::new(0),
                acquire_delay,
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
            if keep_system && !self.acquire_delay.is_zero() {
                thread::sleep(self.acquire_delay);
            }
            if keep_system {
                self.active_threads.fetch_add(1, Ordering::SeqCst);
            } else {
                self.active_threads.fetch_sub(1, Ordering::SeqCst);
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

    #[test]
    fn execution_state_guard_restores_state_on_stack_unwind() {
        let platform = Arc::new(RecordingPlatform::new());
        let p = platform.clone();

        let panicked = catch_unwind(AssertUnwindSafe(move || {
            let _guard = ExecutionStateGuard::acquire(p, true).unwrap();
            panic!("simulated worker panic");
        }));
        assert!(panicked.is_err());
        assert_eq!(platform.active_threads.load(Ordering::SeqCst), 0);

        let calls = platform.calls.lock().unwrap();
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].0, calls[1].0);
        assert!(calls[0].1);
        assert!(!calls[1].1);
    }

    #[test]
    fn concurrent_start_calls_never_orphan_execution_state_thread() {
        let platform = Arc::new(RecordingPlatform::with_delay(Duration::from_millis(20)));
        let controller = Arc::new(KeepAwakeController::new(platform.clone(), true));
        let barrier = Arc::new(Barrier::new(4));

        let mut handles = Vec::new();
        for idx in 0..4 {
            let ctrl = Arc::clone(&controller);
            let bar = Arc::clone(&barrier);
            handles.push(thread::spawn(move || {
                bar.wait();
                ctrl.start(Some(10 + idx), idx % 2 == 0, || {}).unwrap();
            }));
        }

        for handle in handles {
            handle.join().unwrap();
        }

        assert!(controller.stop());
        assert!(!controller.is_active());
        assert_eq!(
            platform.active_threads.load(Ordering::SeqCst),
            0,
            "Every execution-state thread must have released ES_CONTINUOUS"
        );

        let calls = platform.calls.lock().unwrap();
        let mut counts_by_thread: HashMap<ThreadId, (usize, usize)> = HashMap::new();
        for &(tid, keep_system, _) in calls.iter() {
            let entry = counts_by_thread.entry(tid).or_insert((0, 0));
            if keep_system {
                entry.0 += 1;
            } else {
                entry.1 += 1;
            }
        }
        assert!(
            !counts_by_thread.is_empty(),
            "Expected at least one Keep Awake worker thread"
        );
        for (tid, (acquires, releases)) in counts_by_thread {
            assert_eq!(
                acquires, releases,
                "Thread {tid:?} acquired execution state {acquires} time(s) but released {releases} time(s)"
            );
        }
    }

    #[test]
    fn timed_expiry_racing_with_stop_never_deadlocks() {
        let (done_tx, done_rx) = mpsc::channel();
        let runner = thread::spawn(move || {
            let platform = Arc::new(RecordingPlatform::new());
            let controller = Arc::new(KeepAwakeController::new(platform.clone(), false));

            for _ in 0..20 {
                let ctrl_for_cb = Arc::clone(&controller);
                controller
                    .start_with_duration(
                        Some(Duration::from_millis(8)),
                        Some(1),
                        false,
                        move || {
                            let _ = ctrl_for_cb.state();
                            let _ = ctrl_for_cb.is_active();
                        },
                    )
                    .unwrap();

                let ctrl_for_stop = Arc::clone(&controller);
                let stop_handle = thread::spawn(move || {
                    thread::sleep(Duration::from_millis(8));
                    let _ = ctrl_for_stop.stop();
                });

                stop_handle.join().unwrap();
                let _ = controller.stop();
                assert!(!controller.is_active());
            }

            assert_eq!(platform.active_threads.load(Ordering::SeqCst), 0);
            let _ = done_tx.send(());
        });

        done_rx
            .recv_timeout(Duration::from_secs(10))
            .expect("timed expiry racing with stop deadlocked");
        runner.join().unwrap();
    }

    #[test]
    fn update_keep_display_on_preserves_remaining_deadline_and_metadata_while_timed() {
        let platform = Arc::new(RecordingPlatform::new());
        let controller = KeepAwakeController::new(platform.clone(), true);

        let started = controller
            .start_with_duration(Some(Duration::from_millis(600)), Some(120), true, || {})
            .unwrap();
        let started_deadline = controller.state.read().unwrap().deadline.unwrap();
        assert!(started.active);
        assert_eq!(started.mode, KeepAwakeMode::Timed);
        assert!(started.keep_display_on);

        thread::sleep(Duration::from_millis(80));

        let updated = controller.update_keep_display_on(false, || {}).unwrap();
        let updated_deadline = controller.state.read().unwrap().deadline.unwrap();
        assert!(updated.active);
        assert_eq!(updated.mode, KeepAwakeMode::Timed);
        assert!(!updated.keep_display_on);
        assert_eq!(updated.duration_minutes, started.duration_minutes);
        assert_eq!(updated.started_at, started.started_at);
        assert_eq!(updated.expires_at, started.expires_at);
        assert_eq!(updated_deadline, started_deadline);

        // No-op when unchanged: must not spawn or restart the worker thread.
        let calls_before = platform.calls.lock().unwrap().len();
        let unchanged = controller.update_keep_display_on(false, || {}).unwrap();
        assert_eq!(unchanged, updated);
        assert_eq!(platform.calls.lock().unwrap().len(), calls_before);

        assert!(controller.stop());
        assert_eq!(platform.active_threads.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn update_keep_display_on_while_inactive_updates_flag_without_spawning_worker() {
        let platform = Arc::new(RecordingPlatform::new());
        let controller = KeepAwakeController::new(platform.clone(), true);

        let updated = controller.update_keep_display_on(false, || {}).unwrap();
        assert!(!updated.active);
        assert!(!updated.keep_display_on);
        assert!(!controller.is_worker_running());
        assert!(platform.calls.lock().unwrap().is_empty());
    }

    mod prop_tests {
        use proptest::prelude::*;

        use super::*;

        #[derive(Debug, Clone)]
        enum KeepAwakeOp {
            StartIndefinite { keep_display: bool },
            StartTimed { millis: u64, keep_display: bool },
            StartInvalidZero { keep_display: bool },
            StartPlatformFail { keep_display: bool },
            Stop,
            WaitBrief { millis: u64 },
        }

        fn op_strategy() -> impl Strategy<Value = KeepAwakeOp> {
            prop_oneof![
                3 => any::<bool>().prop_map(|keep_display| KeepAwakeOp::StartIndefinite { keep_display }),
                3 => (2_u64..=12, any::<bool>()).prop_map(|(millis, keep_display)| {
                    KeepAwakeOp::StartTimed {
                        millis,
                        keep_display,
                    }
                }),
                1 => any::<bool>().prop_map(|keep_display| KeepAwakeOp::StartInvalidZero { keep_display }),
                1 => any::<bool>().prop_map(|keep_display| KeepAwakeOp::StartPlatformFail { keep_display }),
                2 => Just(KeepAwakeOp::Stop),
                1 => (1_u64..=8).prop_map(|millis| KeepAwakeOp::WaitBrief { millis }),
            ]
        }

        proptest! {
            #![proptest_config(ProptestConfig {
                failure_persistence: None,
                cases: 24,
                ..ProptestConfig::default()
            })]

            #[test]
            fn prop_keep_awake_thread_affinity_and_zero_leak(
                default_display in any::<bool>(),
                ops in prop::collection::vec(op_strategy(), 1..=7),
                explicit_stop_before_drop in any::<bool>(),
            ) {
                let platform = Arc::new(RecordingPlatform::new());
                let controller = KeepAwakeController::new(platform.clone(), default_display);

                for op in ops {
                    match op {
                        KeepAwakeOp::StartIndefinite { keep_display } => {
                            let state = controller.start(None, keep_display, || {}).unwrap();
                            prop_assert!(state.active);
                            prop_assert_eq!(state.mode, KeepAwakeMode::Indefinite);
                            prop_assert!(controller.is_active());
                            prop_assert!(controller.is_worker_running());
                        }
                        KeepAwakeOp::StartTimed {
                            millis,
                            keep_display,
                        } => {
                            let state = controller
                                .start_with_duration(
                                    Some(Duration::from_millis(millis)),
                                    Some(1),
                                    keep_display,
                                    || {},
                                )
                                .unwrap();
                            prop_assert!(state.active);
                            prop_assert_eq!(state.mode, KeepAwakeMode::Timed);
                        }
                        KeepAwakeOp::StartInvalidZero { keep_display } => {
                            let err = controller.start(Some(0), keep_display, || {}).unwrap_err();
                            prop_assert_eq!(err.code, ErrorCode::InvalidInput);
                        }
                        KeepAwakeOp::StartPlatformFail { keep_display } => {
                            platform.fail_set.store(true, Ordering::SeqCst);
                            let err = controller.start(None, keep_display, || {}).unwrap_err();
                            platform.fail_set.store(false, Ordering::SeqCst);
                            prop_assert_eq!(err.code, ErrorCode::Unavailable);
                            prop_assert!(!controller.is_active());
                            prop_assert!(!controller.is_worker_running());
                            prop_assert_eq!(platform.active_threads.load(Ordering::SeqCst), 0);
                        }
                        KeepAwakeOp::Stop => {
                            let _ = controller.stop();
                            prop_assert!(!controller.is_active());
                            prop_assert!(!controller.is_worker_running());
                            prop_assert_eq!(platform.active_threads.load(Ordering::SeqCst), 0);
                        }
                        KeepAwakeOp::WaitBrief { millis } => {
                            thread::sleep(Duration::from_millis(millis));
                        }
                    }
                }

                if explicit_stop_before_drop {
                    let _ = controller.stop();
                    prop_assert!(!controller.is_active());
                    prop_assert!(!controller.is_worker_running());
                    prop_assert_eq!(platform.active_threads.load(Ordering::SeqCst), 0);
                }

                drop(controller);

                prop_assert_eq!(
                    platform.active_threads.load(Ordering::SeqCst),
                    0,
                    "active Keep Awake execution-state thread count must balance to 0 after stop/Drop"
                );

                let calls = platform.calls.lock().unwrap();
                let mut per_thread: HashMap<ThreadId, Vec<bool>> = HashMap::new();
                for &(tid, keep_system, _keep_display) in calls.iter() {
                    per_thread.entry(tid).or_default().push(keep_system);
                }

                for (tid, seq) in per_thread {
                    prop_assert_eq!(
                        seq.len() % 2,
                        0,
                        "Thread {:?} had unbalanced set_thread_execution_state calls: {:?}",
                        tid,
                        seq
                    );
                    for pair in seq.as_chunks::<2>().0 {
                        prop_assert!(
                            pair[0] && !pair[1],
                            "Thread {:?} did not strictly pair set(true) -> set(false): {:?}",
                            tid,
                            seq
                        );
                    }
                }
            }
        }
    }
}
