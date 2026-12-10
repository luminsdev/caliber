//! Shared per-process CPU delta tracker with stale-baseline protection.
//!
//! Pure Rust (zero `unsafe`) so both `Win32ProcessesPlatform` and
//! `Win32ProcessUsageReader` share identical interval percentage math while
//! keeping separate runtime tracker instances.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

/// Maximum elapsed time between consecutive CPU baseline ticks before cached
/// baselines are considered stale and discarded in favor of a fresh initial tick.
pub const STALE_BASELINE_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ProcessCacheKey {
    pub pid: u32,
    pub creation_time: u64,
}

#[derive(Debug, Clone, Copy)]
struct CpuBaseline {
    last_proc_100ns: u64,
    last_cpu_tenths: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CpuTickContext {
    Initial,
    ZeroDelta,
    Delta(u64),
}

#[derive(Debug, Default)]
pub struct CpuDeltaTracker {
    last_sys_100ns: Option<u64>,
    last_tick_at: Option<Instant>,
    has_computed_delta: bool,
    per_process: HashMap<ProcessCacheKey, CpuBaseline>,
}

impl CpuDeltaTracker {
    pub fn begin_tick(&mut self, current_sys_100ns: u64) -> CpuTickContext {
        self.begin_tick_at(current_sys_100ns, Instant::now())
    }

    pub fn begin_tick_at(&mut self, current_sys_100ns: u64, now: Instant) -> CpuTickContext {
        if self
            .last_tick_at
            .is_some_and(|prev| now.saturating_duration_since(prev) > STALE_BASELINE_TIMEOUT)
        {
            self.clear();
        }

        match self.last_sys_100ns {
            None => {
                self.last_sys_100ns = Some(current_sys_100ns);
                self.last_tick_at = Some(now);
                CpuTickContext::Initial
            }
            Some(prev_sys) => {
                let delta_sys = current_sys_100ns.saturating_sub(prev_sys);
                if delta_sys == 0 {
                    // Two polls fell within the same 15.625ms Windows timer tick:
                    // preserve baselines and readiness state so the next non-zero tick
                    // computes an accurate interval.
                    CpuTickContext::ZeroDelta
                } else {
                    self.last_sys_100ns = Some(current_sys_100ns);
                    self.last_tick_at = Some(now);
                    self.has_computed_delta = true;
                    CpuTickContext::Delta(delta_sys)
                }
            }
        }
    }

    pub fn is_cpu_ready(&self) -> bool {
        self.has_computed_delta
    }

    pub fn sample_process(
        &mut self,
        tick: &CpuTickContext,
        key: ProcessCacheKey,
        current_proc_100ns: u64,
    ) -> u16 {
        match *tick {
            CpuTickContext::Initial => {
                self.per_process.insert(
                    key,
                    CpuBaseline {
                        last_proc_100ns: current_proc_100ns,
                        last_cpu_tenths: 0,
                    },
                );
                0
            }
            CpuTickContext::ZeroDelta => match self.per_process.get(&key) {
                Some(existing) => existing.last_cpu_tenths,
                None => {
                    self.per_process.insert(
                        key,
                        CpuBaseline {
                            last_proc_100ns: current_proc_100ns,
                            last_cpu_tenths: 0,
                        },
                    );
                    0
                }
            },
            CpuTickContext::Delta(delta_sys) => match self.per_process.get_mut(&key) {
                Some(existing) => {
                    let delta_proc = current_proc_100ns.saturating_sub(existing.last_proc_100ns);
                    let pct = ((delta_proc as f64 / delta_sys as f64) * 100.0).clamp(0.0, 100.0);
                    let tenths = (pct * 10.0).round() as u16;
                    existing.last_proc_100ns = current_proc_100ns;
                    existing.last_cpu_tenths = tenths;
                    tenths
                }
                None => {
                    self.per_process.insert(
                        key,
                        CpuBaseline {
                            last_proc_100ns: current_proc_100ns,
                            last_cpu_tenths: 0,
                        },
                    );
                    0
                }
            },
        }
    }

    pub fn prune(&mut self, live_keys: &HashSet<ProcessCacheKey>) {
        self.per_process.retain(|k, _| live_keys.contains(k));
    }

    pub fn clear(&mut self) {
        self.last_sys_100ns = None;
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
    fn cpu_delta_computes_exact_interval_percentage_and_preserves_baseline_on_zero_sys_delta() {
        let mut tracker = CpuDeltaTracker::default();
        let key = ProcessCacheKey {
            pid: 1200,
            creation_time: 100_200,
        };
        let t0 = Instant::now();

        // Tick 1: records baseline and emits 0; cpu_ready remains false.
        let tick1 = tracker.begin_tick_at(10_000_000, t0);
        assert_eq!(tick1, CpuTickContext::Initial);
        assert!(!tracker.is_cpu_ready());
        assert_eq!(tracker.sample_process(&tick1, key, 5_000_000), 0);

        // Tick 2: 100ms proc / 1000ms sys = 10.0% (100 tenths); cpu_ready flips true.
        let tick2 = tracker.begin_tick_at(20_000_000, t0 + Duration::from_secs(1));
        assert_eq!(tick2, CpuTickContext::Delta(10_000_000));
        assert!(tracker.is_cpu_ready());
        assert_eq!(tracker.sample_process(&tick2, key, 6_000_000), 100);

        // Tick 3: zero delta_sys preserves previous 100 tenths, baselines, and cpu_ready == true.
        let tick3 = tracker.begin_tick_at(20_000_000, t0 + Duration::from_millis(1005));
        assert_eq!(tick3, CpuTickContext::ZeroDelta);
        assert!(tracker.is_cpu_ready());
        assert_eq!(tracker.sample_process(&tick3, key, 6_000_000), 100);

        // Tick 4: subsequent 250ms proc / 1000ms sys proves baseline was preserved across ZeroDelta.
        let tick4 = tracker.begin_tick_at(30_000_000, t0 + Duration::from_secs(2));
        assert_eq!(tick4, CpuTickContext::Delta(10_000_000));
        assert!(tracker.is_cpu_ready());
        assert_eq!(tracker.sample_process(&tick4, key, 8_500_000), 250);
    }

    #[test]
    fn zero_delta_immediately_after_initial_keeps_cpu_ready_false() {
        let mut tracker = CpuDeltaTracker::default();
        let key = ProcessCacheKey {
            pid: 4242,
            creation_time: 77_000,
        };
        let t0 = Instant::now();

        let tick1 = tracker.begin_tick_at(10_000_000, t0);
        assert_eq!(tick1, CpuTickContext::Initial);
        assert!(!tracker.is_cpu_ready());
        assert_eq!(tracker.sample_process(&tick1, key, 1_000_000), 0);

        // Second call within the same 15.625ms Windows timer tick: no real CPU delta computed yet.
        let tick2 = tracker.begin_tick_at(10_000_000, t0 + Duration::from_millis(5));
        assert_eq!(tick2, CpuTickContext::ZeroDelta);
        assert_eq!(tracker.sample_process(&tick2, key, 1_000_000), 0);
        assert!(
            !tracker.is_cpu_ready(),
            "ZeroDelta before the first Delta must keep is_cpu_ready() false"
        );

        // Real Delta tick completes -> cpu_ready becomes true.
        let tick3 = tracker.begin_tick_at(20_000_000, t0 + Duration::from_millis(400));
        assert_eq!(tick3, CpuTickContext::Delta(10_000_000));
        assert!(tracker.is_cpu_ready());
        assert_eq!(tracker.sample_process(&tick3, key, 3_500_000), 250);
    }

    #[test]
    fn stale_gap_over_10s_clears_baselines_and_primes_fresh_initial_tick() {
        let mut tracker = CpuDeltaTracker::default();
        let key = ProcessCacheKey {
            pid: 8820,
            creation_time: 55_000,
        };
        let t0 = Instant::now();

        let tick1 = tracker.begin_tick_at(10_000_000, t0);
        assert_eq!(tracker.sample_process(&tick1, key, 5_000_000), 0);

        let tick2 = tracker.begin_tick_at(20_000_000, t0 + Duration::from_secs(1));
        assert_eq!(tracker.sample_process(&tick2, key, 6_000_000), 100);
        assert!(tracker.is_cpu_ready());

        // Exactly 10s elapsed is NOT stale.
        let t_exact = t0 + Duration::from_secs(1) + STALE_BASELINE_TIMEOUT;
        let tick3 = tracker.begin_tick_at(30_000_000, t_exact);
        assert_eq!(tick3, CpuTickContext::Delta(10_000_000));
        assert!(tracker.is_cpu_ready());
        assert_eq!(tracker.sample_process(&tick3, key, 7_000_000), 100);

        // 10s + 1ms elapsed IS stale -> clears baselines and returns Initial.
        let t_stale = t_exact + STALE_BASELINE_TIMEOUT + Duration::from_millis(1);
        let tick4 = tracker.begin_tick_at(130_000_000, t_stale);
        assert_eq!(tick4, CpuTickContext::Initial);
        assert!(!tracker.is_cpu_ready());
        assert_eq!(tracker.sample_process(&tick4, key, 50_000_000), 0);
    }

    #[test]
    fn clear_resets_ready_flag_and_releases_capacity() {
        let mut tracker = CpuDeltaTracker::default();
        let key1 = ProcessCacheKey {
            pid: 100,
            creation_time: 1,
        };
        let key2 = ProcessCacheKey {
            pid: 200,
            creation_time: 2,
        };
        let t0 = Instant::now();

        let tick1 = tracker.begin_tick_at(10_000_000, t0);
        tracker.sample_process(&tick1, key1, 100);
        tracker.sample_process(&tick1, key2, 200);

        let tick2 = tracker.begin_tick_at(20_000_000, t0 + Duration::from_secs(1));
        tracker.sample_process(&tick2, key1, 1_100);
        tracker.prune(&HashSet::from([key1]));
        assert!(tracker.is_cpu_ready());
        assert_eq!(tracker.per_process.len(), 1);

        tracker.clear();
        assert!(!tracker.is_cpu_ready());
        assert!(tracker.per_process.is_empty());
        assert_eq!(tracker.per_process.capacity(), 0);
    }
}
