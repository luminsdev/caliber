//! Per-process Read+Write I/O throughput delta tracker with stale-baseline protection.
//!
//! Pure Rust (zero `unsafe`) mirroring `core/platform/cpu_tracker.rs`.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use crate::core::platform::cpu_tracker::{ProcessCacheKey, STALE_BASELINE_TIMEOUT};

/// Minimum interval between consecutive I/O delta ticks to avoid spiky division
/// by near-zero durations when two polls arrive back-to-back.
pub const MIN_IO_DELTA_INTERVAL: Duration = Duration::from_millis(50);

#[derive(Debug, Clone, Copy)]
struct IoBaseline {
    last_total_bytes: u64,
    last_bytes_per_sec: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IoTickContext {
    Initial,
    ZeroDelta,
    Delta(Duration),
}

#[derive(Debug, Default)]
pub struct IoDeltaTracker {
    last_tick_at: Option<Instant>,
    has_computed_delta: bool,
    per_process: HashMap<ProcessCacheKey, IoBaseline>,
}

impl IoDeltaTracker {
    pub fn begin_tick(&mut self) -> IoTickContext {
        self.begin_tick_at(Instant::now())
    }

    pub fn begin_tick_at(&mut self, now: Instant) -> IoTickContext {
        if self
            .last_tick_at
            .is_some_and(|prev| now.saturating_duration_since(prev) > STALE_BASELINE_TIMEOUT)
        {
            self.clear();
        }

        match self.last_tick_at {
            None => {
                self.last_tick_at = Some(now);
                IoTickContext::Initial
            }
            Some(prev) => {
                let elapsed = now.saturating_duration_since(prev);
                if elapsed < MIN_IO_DELTA_INTERVAL {
                    IoTickContext::ZeroDelta
                } else {
                    self.last_tick_at = Some(now);
                    self.has_computed_delta = true;
                    IoTickContext::Delta(elapsed)
                }
            }
        }
    }

    pub fn is_io_ready(&self) -> bool {
        self.has_computed_delta
    }

    pub fn sample_process(
        &mut self,
        tick: &IoTickContext,
        key: ProcessCacheKey,
        current_total_bytes: u64,
    ) -> f64 {
        match *tick {
            IoTickContext::Initial => {
                self.per_process.insert(
                    key,
                    IoBaseline {
                        last_total_bytes: current_total_bytes,
                        last_bytes_per_sec: 0.0,
                    },
                );
                0.0
            }
            IoTickContext::ZeroDelta => match self.per_process.get(&key) {
                Some(existing) => existing.last_bytes_per_sec,
                None => {
                    self.per_process.insert(
                        key,
                        IoBaseline {
                            last_total_bytes: current_total_bytes,
                            last_bytes_per_sec: 0.0,
                        },
                    );
                    0.0
                }
            },
            IoTickContext::Delta(elapsed) => match self.per_process.get_mut(&key) {
                Some(existing) => {
                    let delta_bytes = current_total_bytes.saturating_sub(existing.last_total_bytes);
                    let secs = elapsed.as_secs_f64();
                    let raw_rate = if secs > 0.0 {
                        (delta_bytes as f64) / secs
                    } else {
                        0.0
                    };
                    let rate = if raw_rate.is_finite() && raw_rate > 0.0 {
                        raw_rate
                    } else {
                        0.0
                    };
                    existing.last_total_bytes = current_total_bytes;
                    existing.last_bytes_per_sec = rate;
                    rate
                }
                None => {
                    self.per_process.insert(
                        key,
                        IoBaseline {
                            last_total_bytes: current_total_bytes,
                            last_bytes_per_sec: 0.0,
                        },
                    );
                    0.0
                }
            },
        }
    }

    pub fn prune(&mut self, live_keys: &HashSet<ProcessCacheKey>) {
        self.per_process.retain(|k, _| live_keys.contains(k));
    }

    pub fn clear(&mut self) {
        self.last_tick_at = None;
        self.has_computed_delta = false;
        self.per_process.clear();
        self.per_process.shrink_to_fit();
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::time::{Duration, Instant};

    use super::*;

    #[test]
    fn io_delta_computes_bytes_per_sec_and_preserves_rate_on_sub_50ms_zero_delta() {
        let mut tracker = IoDeltaTracker::default();
        let key = ProcessCacheKey {
            pid: 1200,
            creation_time: 100_200,
        };
        let t0 = Instant::now();

        let tick1 = tracker.begin_tick_at(t0);
        assert_eq!(tick1, IoTickContext::Initial);
        assert!(!tracker.is_io_ready());
        assert_eq!(tracker.sample_process(&tick1, key, 10_000), 0.0);

        let tick2 = tracker.begin_tick_at(t0 + Duration::from_secs(2));
        assert_eq!(tick2, IoTickContext::Delta(Duration::from_secs(2)));
        assert!(tracker.is_io_ready());
        let rate2 = tracker.sample_process(&tick2, key, 2_010_000);
        assert!((rate2 - 1_000_000.0).abs() < 1e-6);

        let tick3 = tracker.begin_tick_at(t0 + Duration::from_millis(2020));
        assert_eq!(tick3, IoTickContext::ZeroDelta);
        assert!(tracker.is_io_ready());
        let rate3 = tracker.sample_process(&tick3, key, 2_050_000);
        assert!((rate3 - 1_000_000.0).abs() < 1e-6);

        let tick4 = tracker.begin_tick_at(t0 + Duration::from_secs(3));
        assert_eq!(tick4, IoTickContext::Delta(Duration::from_secs(1)));
        let rate4 = tracker.sample_process(&tick4, key, 2_510_000);
        assert!((rate4 - 500_000.0).abs() < 1e-6);
    }

    #[test]
    fn zero_delta_immediately_after_initial_keeps_io_ready_false() {
        let mut tracker = IoDeltaTracker::default();
        let key = ProcessCacheKey {
            pid: 4242,
            creation_time: 77_000,
        };
        let t0 = Instant::now();

        let tick1 = tracker.begin_tick_at(t0);
        assert_eq!(tick1, IoTickContext::Initial);
        assert_eq!(tracker.sample_process(&tick1, key, 1_000), 0.0);

        let tick2 = tracker.begin_tick_at(t0 + Duration::from_millis(10));
        assert_eq!(tick2, IoTickContext::ZeroDelta);
        assert_eq!(tracker.sample_process(&tick2, key, 5_000), 0.0);
        assert!(!tracker.is_io_ready());
    }

    #[test]
    fn stale_gap_over_10s_clears_baselines_and_resets_ready_flag() {
        let mut tracker = IoDeltaTracker::default();
        let key = ProcessCacheKey {
            pid: 8820,
            creation_time: 55_000,
        };
        let t0 = Instant::now();

        let tick1 = tracker.begin_tick_at(t0);
        assert_eq!(tracker.sample_process(&tick1, key, 1_000), 0.0);

        let t1 = t0 + Duration::from_secs(1);
        let tick2 = tracker.begin_tick_at(t1);
        assert!((tracker.sample_process(&tick2, key, 2_000) - 1_000.0).abs() < 1e-6);
        assert!(tracker.is_io_ready());

        // Exactly 10s elapsed is NOT stale.
        let t_exact = t1 + STALE_BASELINE_TIMEOUT;
        let tick3 = tracker.begin_tick_at(t_exact);
        assert_eq!(tick3, IoTickContext::Delta(STALE_BASELINE_TIMEOUT));
        assert!(tracker.is_io_ready());
        assert!((tracker.sample_process(&tick3, key, 12_000) - 1_000.0).abs() < 1e-6);

        // 10s + 1ms IS stale -> resets to Initial and io_ready == false.
        let t_stale = t_exact + STALE_BASELINE_TIMEOUT + Duration::from_millis(1);
        let tick4 = tracker.begin_tick_at(t_stale);
        assert_eq!(tick4, IoTickContext::Initial);
        assert!(!tracker.is_io_ready());
        assert_eq!(tracker.sample_process(&tick4, key, 99_000), 0.0);
    }

    #[test]
    fn pid_reuse_with_different_creation_time_starts_fresh_baseline_at_zero() {
        let mut tracker = IoDeltaTracker::default();
        let old_key = ProcessCacheKey {
            pid: 5000,
            creation_time: 100,
        };
        let reused_key = ProcessCacheKey {
            pid: 5000,
            creation_time: 200,
        };
        let t0 = Instant::now();

        let tick1 = tracker.begin_tick_at(t0);
        tracker.sample_process(&tick1, old_key, 10_000);

        let tick2 = tracker.begin_tick_at(t0 + Duration::from_secs(1));
        assert_eq!(tracker.sample_process(&tick2, reused_key, 50_000), 0.0);

        let tick3 = tracker.begin_tick_at(t0 + Duration::from_secs(2));
        assert!((tracker.sample_process(&tick3, reused_key, 52_000) - 2_000.0).abs() < 1e-6);
    }

    #[test]
    fn counter_regression_clamps_to_zero_and_clear_releases_capacity() {
        let mut tracker = IoDeltaTracker::default();
        let key1 = ProcessCacheKey {
            pid: 100,
            creation_time: 1,
        };
        let key2 = ProcessCacheKey {
            pid: 200,
            creation_time: 2,
        };
        let t0 = Instant::now();

        let tick1 = tracker.begin_tick_at(t0);
        tracker.sample_process(&tick1, key1, 5_000);
        tracker.sample_process(&tick1, key2, 2_000);

        let tick2 = tracker.begin_tick_at(t0 + Duration::from_secs(1));
        assert_eq!(tracker.sample_process(&tick2, key1, 3_000), 0.0);
        tracker.prune(&HashSet::from([key1]));
        assert_eq!(tracker.per_process.len(), 1);

        tracker.clear();
        assert!(!tracker.is_io_ready());
        assert!(tracker.per_process.is_empty());
        assert_eq!(tracker.per_process.capacity(), 0);
    }
}
