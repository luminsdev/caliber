use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::core::error::{AppError, ErrorCode};

/// Longest single wait inside [`StopSignal::wait_timeout`]. Windows does not count the time the PC
/// sleeps toward a wait, but `Instant` does, so a long wait has to look at the clock in between.
const MAX_WAIT_SLICE: Duration = Duration::from_secs(30);

/// Cooperative stop signal shared between a [`StoppableThread`] owner and its worker.
#[derive(Clone, Debug)]
pub struct StopSignal {
    inner: Arc<(Mutex<bool>, Condvar)>,
}

impl StopSignal {
    pub fn new() -> Self {
        Self {
            inner: Arc::new((Mutex::new(false), Condvar::new())),
        }
    }

    pub fn is_stopped(&self) -> bool {
        let (lock, _) = &*self.inner;
        *lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn signal(&self) {
        let (lock, cvar) = &*self.inner;
        let mut stopped = lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        *stopped = true;
        cvar.notify_all();
    }

    /// Blocks the calling thread until [`Self::signal`] is called.
    pub fn wait(&self) {
        let (lock, cvar) = &*self.inner;
        let mut stopped = lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        while !*stopped {
            stopped = cvar
                .wait_while(stopped, |flag| !*flag)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
        }
    }

    /// Blocks until [`Self::signal`] is called or `dur` elapses.
    ///
    /// Returns `true` if stop was signaled, or `false` if the timeout elapsed first.
    /// Loops against a monotonic deadline so spurious wakeups cannot end the wait early. Time the PC
    /// spends asleep counts: a deadline that passed meanwhile ends the wait within
    /// [`MAX_WAIT_SLICE`] after it wakes up.
    pub fn wait_timeout(&self, dur: Duration) -> bool {
        self.wait_timeout_with_clock(dur, MAX_WAIT_SLICE, Instant::now)
    }

    fn wait_timeout_with_clock(
        &self,
        dur: Duration,
        max_slice: Duration,
        clock: impl Fn() -> Instant,
    ) -> bool {
        let (lock, cvar) = &*self.inner;
        let mut stopped = lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if *stopped {
            return true;
        }

        let Some(deadline) = clock().checked_add(dur) else {
            while !*stopped {
                stopped = cvar
                    .wait_while(stopped, |flag| !*flag)
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
            }
            return true;
        };

        loop {
            if *stopped {
                return true;
            }
            let remaining = deadline.saturating_duration_since(clock());
            if remaining.is_zero() {
                return false;
            }
            let (guard, _) = cvar
                .wait_timeout_while(stopped, remaining.min(max_slice), |flag| !*flag)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            stopped = guard;
        }
    }
}

impl Default for StopSignal {
    fn default() -> Self {
        Self::new()
    }
}

/// RAII owner for a single named background worker thread.
///
/// Guarantees at most one live worker at a time and automatically signals and joins
/// the worker on [`Self::replace`], [`Self::stop`], and [`Drop`].
#[derive(Default)]
pub struct StoppableThread {
    slot: Mutex<Option<(StopSignal, JoinHandle<()>)>>,
}

impl StoppableThread {
    pub fn new() -> Self {
        Self::default()
    }

    /// Stops and joins any existing worker, then spawns a new named worker thread.
    pub fn replace(
        &self,
        name: &str,
        f: impl FnOnce(StopSignal) + Send + 'static,
    ) -> Result<(), AppError> {
        let mut slot = self
            .slot
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());

        Self::stop_slot(&mut slot);

        let signal = StopSignal::new();
        let worker_signal = signal.clone();
        let handle = thread::Builder::new()
            .name(name.to_string())
            .spawn(move || f(worker_signal))
            .map_err(|err| {
                AppError::internal(
                    ErrorCode::Internal,
                    format!("Failed to spawn background thread '{name}'"),
                )
                .with_detail(err.to_string())
            })?;

        *slot = Some((signal, handle));
        Ok(())
    }

    /// Signals the active worker (if any) and joins it unless invoked from the worker itself.
    pub fn stop(&self) {
        let mut slot = self
            .slot
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        Self::stop_slot(&mut slot);
    }

    #[cfg(test)]
    pub fn is_running(&self) -> bool {
        self.slot
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .is_some()
    }

    fn stop_slot(slot: &mut Option<(StopSignal, JoinHandle<()>)>) {
        if let Some((signal, handle)) = slot.take() {
            signal.signal();
            if handle.thread().id() != thread::current().id() {
                if let Err(payload) = handle.join() {
                    let message = payload
                        .downcast_ref::<&str>()
                        .copied()
                        .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
                        .unwrap_or("non-string panic payload");
                    tracing::error!(
                        panic = message,
                        "StoppableThread worker panicked before exit"
                    );
                }
            } else {
                tracing::warn!(
                    "StoppableThread::stop called from within its own worker thread; skipping self-join"
                );
            }
        }
    }
}

impl Drop for StoppableThread {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    use super::*;

    #[test]
    fn drop_and_replace_join_previous_thread_before_returning() {
        let active_workers = Arc::new(AtomicUsize::new(0));
        let first_exited = Arc::new(AtomicUsize::new(0));
        let second_saw_first_exited = Arc::new(AtomicBool::new(false));
        let worker = StoppableThread::default();

        let (w1_started_tx, w1_started_rx) = mpsc::channel();
        {
            let active = Arc::clone(&active_workers);
            let exited = Arc::clone(&first_exited);
            worker
                .replace("test-worker-1", move |signal| {
                    active.fetch_add(1, Ordering::SeqCst);
                    let _ = w1_started_tx.send(());
                    signal.wait();
                    assert!(signal.is_stopped());
                    exited.fetch_add(1, Ordering::SeqCst);
                    active.fetch_sub(1, Ordering::SeqCst);
                })
                .unwrap();
        }

        w1_started_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!(active_workers.load(Ordering::SeqCst), 1);

        let (w2_ready_tx, w2_ready_rx) = mpsc::channel();
        {
            let active = Arc::clone(&active_workers);
            let exited = Arc::clone(&first_exited);
            let saw_exited = Arc::clone(&second_saw_first_exited);
            worker
                .replace("test-worker-2", move |signal| {
                    saw_exited.store(exited.load(Ordering::SeqCst) == 1, Ordering::SeqCst);
                    active.fetch_add(1, Ordering::SeqCst);
                    assert!(!signal.wait_timeout(Duration::from_millis(15)));
                    let _ = w2_ready_tx.send(());
                    assert!(signal.wait_timeout(Duration::from_secs(30)));
                    assert!(signal.is_stopped());
                    active.fetch_sub(1, Ordering::SeqCst);
                })
                .unwrap();
        }

        w2_ready_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!(first_exited.load(Ordering::SeqCst), 1);
        assert!(second_saw_first_exited.load(Ordering::SeqCst));
        assert_eq!(active_workers.load(Ordering::SeqCst), 1);

        drop(worker);
        assert_eq!(active_workers.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn stop_signal_wait_timeout_handles_zero_expiry_and_pre_signaled_state() {
        let signal = StopSignal::default();
        assert!(!signal.is_stopped());
        assert!(!signal.wait_timeout(Duration::ZERO));

        let start = Instant::now();
        assert!(!signal.wait_timeout(Duration::from_millis(20)));
        assert!(start.elapsed() >= Duration::from_millis(18));

        signal.signal();
        assert!(signal.is_stopped());
        assert!(signal.wait_timeout(Duration::ZERO));
        assert!(signal.wait_timeout(Duration::from_secs(10)));
        signal.wait();
    }

    #[test]
    fn wait_timeout_ends_soon_after_the_clock_jumps_past_the_deadline() {
        let signal = StopSignal::new();
        let start = Instant::now();
        // The clock moves on by eight hours while the thread waits, as it does when the PC sleeps.
        let clock = || {
            let real = Instant::now();
            if real.duration_since(start) < Duration::from_millis(30) {
                real
            } else {
                real + Duration::from_secs(8 * 60 * 60)
            }
        };

        assert!(!signal.wait_timeout_with_clock(
            Duration::from_secs(2 * 60 * 60),
            Duration::from_millis(10),
            clock,
        ));
        assert!(start.elapsed() >= Duration::from_millis(30));

        // Several slices in a row still last for the whole time.
        let start = Instant::now();
        assert!(!signal.wait_timeout_with_clock(
            Duration::from_millis(40),
            Duration::from_millis(5),
            Instant::now,
        ));
        assert!(start.elapsed() >= Duration::from_millis(40));
    }

    #[test]
    fn stop_called_from_worker_thread_skips_self_join_without_deadlocking() {
        let worker = Arc::new(StoppableThread::new());
        let (done_tx, done_rx) = mpsc::channel();

        let worker_ref = Arc::clone(&worker);
        worker
            .replace("self-stopping-worker", move |signal| {
                worker_ref.stop();
                assert!(signal.is_stopped());
                let _ = done_tx.send(());
            })
            .unwrap();

        done_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        worker.stop();
    }
}
