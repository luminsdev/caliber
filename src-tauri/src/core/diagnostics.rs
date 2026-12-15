use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::thread;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use specta::Type;
use sysinfo::{
    CpuRefreshKind, MINIMUM_CPU_UPDATE_INTERVAL, Pid, ProcessRefreshKind, ProcessesToUpdate,
    RefreshKind, System,
};

/// Caliber's target Rust host working set budget (50 MiB).
pub const RUST_WORKING_SET_BUDGET_BYTES: f64 = 50.0 * 1024.0 * 1024.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum DiagnosticProcessRole {
    CaliberHost,
    WebView,
    PresentMon,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticProcessEntry {
    pub pid: u32,
    pub name: String,
    pub role: DiagnosticProcessRole,
    pub memory_bytes: f64,
    pub cpu_usage_percent: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SelfDiagnosticsSnapshot {
    pub processes: Vec<DiagnosticProcessEntry>,
    pub host_memory_bytes: f64,
    pub webview_memory_bytes: f64,
    pub child_memory_bytes: f64,
    pub total_memory_bytes: f64,
    pub rust_budget_bytes: f64,
    pub captured_at: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProcessSample {
    pub pid: u32,
    pub parent_pid: Option<u32>,
    pub name: String,
    pub memory_bytes: u64,
    pub raw_cpu_usage: f32,
}

/// Classifies a process executable name into a tracked Caliber self-footprint role.
pub fn classify_process(name: &str) -> Option<DiagnosticProcessRole> {
    let lower = name.to_ascii_lowercase();
    if lower == "caliber.exe" || lower == "caliber" {
        Some(DiagnosticProcessRole::CaliberHost)
    } else if lower == "msedgewebview2.exe" || lower == "msedgewebview2" {
        Some(DiagnosticProcessRole::WebView)
    } else if lower.contains("presentmon") {
        Some(DiagnosticProcessRole::PresentMon)
    } else {
        None
    }
}

/// Builds a [`SelfDiagnosticsSnapshot`] strictly scoped to `root_pid` and its descendants.
pub fn build_self_diagnostics(
    samples: Vec<ProcessSample>,
    root_pid: u32,
    logical_cpus: usize,
    captured_at: String,
) -> SelfDiagnosticsSnapshot {
    let parents: HashMap<u32, Option<u32>> = samples
        .iter()
        .map(|sample| (sample.pid, sample.parent_pid))
        .collect();

    let mut host_memory_bytes = 0.0_f64;
    let mut webview_memory_bytes = 0.0_f64;
    let mut child_memory_bytes = 0.0_f64;

    let mut processes: Vec<DiagnosticProcessEntry> = samples
        .into_iter()
        .filter_map(|sample| {
            if !is_in_process_tree(sample.pid, root_pid, &parents) {
                return None;
            }

            let role = if sample.pid == root_pid {
                DiagnosticProcessRole::CaliberHost
            } else {
                classify_process(&sample.name)?
            };

            let memory_bytes = sample.memory_bytes as f64;
            match role {
                DiagnosticProcessRole::CaliberHost => host_memory_bytes += memory_bytes,
                DiagnosticProcessRole::WebView => webview_memory_bytes += memory_bytes,
                DiagnosticProcessRole::PresentMon => child_memory_bytes += memory_bytes,
            }

            Some(DiagnosticProcessEntry {
                pid: sample.pid,
                name: sample.name,
                role,
                memory_bytes,
                cpu_usage_percent: normalize_cpu_usage(sample.raw_cpu_usage, logical_cpus),
            })
        })
        .collect();

    processes.sort_by(|a, b| {
        b.memory_bytes
            .total_cmp(&a.memory_bytes)
            .then_with(|| a.pid.cmp(&b.pid))
    });

    let total_memory_bytes = host_memory_bytes + webview_memory_bytes + child_memory_bytes;

    SelfDiagnosticsSnapshot {
        processes,
        host_memory_bytes,
        webview_memory_bytes,
        child_memory_bytes,
        total_memory_bytes,
        rust_budget_bytes: RUST_WORKING_SET_BUDGET_BYTES,
        captured_at,
    }
}

static SELF_DIAGNOSTICS_LOCK: Mutex<()> = Mutex::new(());

fn run_single_flight<T, F>(lock: &Mutex<()>, work: F) -> T
where
    F: FnOnce() -> T,
{
    let _guard = lock.lock().unwrap_or_else(|poisoned| {
        tracing::error!("Self-diagnostics lock poisoned; recovering");
        poisoned.into_inner()
    });
    work()
}

/// Collects an on-demand self-footprint snapshot of Caliber's process tree with zero
/// persistent background threads or retained `sysinfo::System` state.
///
/// Serialized single-flight so concurrent callers cannot pile up full-table refreshes
/// and `MINIMUM_CPU_UPDATE_INTERVAL` sleeps.
pub fn collect_self_diagnostics() -> SelfDiagnosticsSnapshot {
    run_single_flight(&SELF_DIAGNOSTICS_LOCK, || {
        let mut system =
            System::new_with_specifics(RefreshKind::nothing().with_cpu(CpuRefreshKind::nothing()));
        let logical_cpus = system.cpus().len().max(1);
        let process_refresh = ProcessRefreshKind::nothing().with_memory().with_cpu();

        system.refresh_processes_specifics(ProcessesToUpdate::All, true, process_refresh);
        thread::sleep(MINIMUM_CPU_UPDATE_INTERVAL);
        system.refresh_processes_specifics(ProcessesToUpdate::All, true, process_refresh);

        let samples: Vec<ProcessSample> = system
            .processes()
            .iter()
            .map(|(pid, process)| ProcessSample {
                pid: pid.as_u32(),
                parent_pid: process.parent().map(Pid::as_u32),
                name: process.name().to_string_lossy().into_owned(),
                memory_bytes: process.memory(),
                raw_cpu_usage: process.cpu_usage(),
            })
            .collect();

        build_self_diagnostics(
            samples,
            std::process::id(),
            logical_cpus,
            Timestamp::now().to_string(),
        )
    })
}

fn is_in_process_tree(pid: u32, root_pid: u32, parents: &HashMap<u32, Option<u32>>) -> bool {
    if pid == root_pid {
        return true;
    }

    let mut current = pid;
    let mut visited = HashSet::new();

    while visited.insert(current) {
        let Some(Some(parent_pid)) = parents.get(&current) else {
            return false;
        };

        if *parent_pid == root_pid {
            return true;
        }

        current = *parent_pid;
    }

    false
}

fn normalize_cpu_usage(raw_cpu_usage: f32, logical_cpus: usize) -> f32 {
    if !raw_cpu_usage.is_finite() || raw_cpu_usage <= 0.0 {
        return 0.0;
    }

    let divisor = logical_cpus.max(1) as f32;
    (raw_cpu_usage / divisor).clamp(0.0, 100.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_caliber_process_tree_roles() {
        assert_eq!(
            classify_process("caliber.exe"),
            Some(DiagnosticProcessRole::CaliberHost)
        );
        assert_eq!(
            classify_process("Caliber.EXE"),
            Some(DiagnosticProcessRole::CaliberHost)
        );
        assert_eq!(
            classify_process("msedgewebview2.exe"),
            Some(DiagnosticProcessRole::WebView)
        );
        assert_eq!(
            classify_process("PresentMon-2.4.1-x64.exe"),
            Some(DiagnosticProcessRole::PresentMon)
        );
        assert_eq!(
            classify_process("presentmon.exe"),
            Some(DiagnosticProcessRole::PresentMon)
        );
        assert_eq!(classify_process("notepad.exe"), None);
    }

    #[test]
    fn builds_snapshot_strictly_within_root_process_tree_with_role_totals() {
        let samples = vec![
            ProcessSample {
                pid: 100,
                parent_pid: Some(4),
                name: "caliber-dev.exe".to_string(),
                memory_bytes: 20_000_000,
                raw_cpu_usage: 16.0,
            },
            ProcessSample {
                pid: 101,
                parent_pid: Some(100),
                name: "msedgewebview2.exe".to_string(),
                memory_bytes: 60_000_000,
                raw_cpu_usage: 40.0,
            },
            ProcessSample {
                pid: 102,
                parent_pid: Some(101),
                name: "msedgewebview2.exe".to_string(),
                memory_bytes: 35_000_000,
                raw_cpu_usage: 24.0,
            },
            ProcessSample {
                pid: 103,
                parent_pid: Some(100),
                name: "PresentMon-2.4.1-x64.exe".to_string(),
                memory_bytes: 12_000_000,
                raw_cpu_usage: 8.0,
            },
            ProcessSample {
                pid: 104,
                parent_pid: Some(100),
                name: "notepad.exe".to_string(),
                memory_bytes: 5_000_000,
                raw_cpu_usage: 4.0,
            },
            ProcessSample {
                pid: 201,
                parent_pid: Some(999),
                name: "msedgewebview2.exe".to_string(),
                memory_bytes: 250_000_000,
                raw_cpu_usage: 80.0,
            },
            ProcessSample {
                pid: 202,
                parent_pid: Some(999),
                name: "presentmon.exe".to_string(),
                memory_bytes: 150_000_000,
                raw_cpu_usage: 50.0,
            },
        ];

        let snapshot =
            build_self_diagnostics(samples, 100, 8, "2026-12-09T07:30:00+00:00".to_string());

        let pids: Vec<u32> = snapshot.processes.iter().map(|entry| entry.pid).collect();
        assert_eq!(pids, vec![101, 102, 100, 103]);

        assert_eq!(snapshot.processes[0].role, DiagnosticProcessRole::WebView);
        assert_eq!(snapshot.processes[0].cpu_usage_percent, 5.0);
        assert_eq!(snapshot.processes[1].role, DiagnosticProcessRole::WebView);
        assert_eq!(snapshot.processes[1].cpu_usage_percent, 3.0);
        assert_eq!(
            snapshot.processes[2].role,
            DiagnosticProcessRole::CaliberHost
        );
        assert_eq!(snapshot.processes[2].cpu_usage_percent, 2.0);
        assert_eq!(
            snapshot.processes[3].role,
            DiagnosticProcessRole::PresentMon
        );
        assert_eq!(snapshot.processes[3].cpu_usage_percent, 1.0);

        assert_eq!(snapshot.host_memory_bytes, 20_000_000.0);
        assert_eq!(snapshot.webview_memory_bytes, 95_000_000.0);
        assert_eq!(snapshot.child_memory_bytes, 12_000_000.0);
        assert_eq!(snapshot.total_memory_bytes, 127_000_000.0);
        assert_eq!(snapshot.rust_budget_bytes, RUST_WORKING_SET_BUDGET_BYTES);
        assert_eq!(snapshot.captured_at, "2026-12-09T07:30:00+00:00");
    }

    #[test]
    fn handles_cyclic_parent_pid_graphs_without_infinite_loop() {
        let samples = vec![
            ProcessSample {
                pid: 100,
                parent_pid: Some(1),
                name: "caliber.exe".to_string(),
                memory_bytes: 15_000_000,
                raw_cpu_usage: 8.0,
            },
            ProcessSample {
                pid: 500,
                parent_pid: Some(501),
                name: "msedgewebview2.exe".to_string(),
                memory_bytes: 40_000_000,
                raw_cpu_usage: 16.0,
            },
            ProcessSample {
                pid: 501,
                parent_pid: Some(500),
                name: "PresentMon-2.4.1-x64.exe".to_string(),
                memory_bytes: 10_000_000,
                raw_cpu_usage: 8.0,
            },
            ProcessSample {
                pid: 600,
                parent_pid: Some(600),
                name: "msedgewebview2.exe".to_string(),
                memory_bytes: 20_000_000,
                raw_cpu_usage: 4.0,
            },
        ];

        let snapshot =
            build_self_diagnostics(samples, 100, 4, "2026-12-09T07:31:00+00:00".to_string());

        let pids: Vec<u32> = snapshot.processes.iter().map(|entry| entry.pid).collect();
        assert_eq!(pids, vec![100]);
        assert_eq!(snapshot.host_memory_bytes, 15_000_000.0);
        assert_eq!(snapshot.webview_memory_bytes, 0.0);
        assert_eq!(snapshot.child_memory_bytes, 0.0);
        assert_eq!(snapshot.total_memory_bytes, 15_000_000.0);
    }

    #[test]
    fn normalizes_and_clamps_cpu_usage_across_edge_cases() {
        assert_eq!(normalize_cpu_usage(f32::NAN, 8), 0.0);
        assert_eq!(normalize_cpu_usage(f32::INFINITY, 8), 0.0);
        assert_eq!(normalize_cpu_usage(-5.0, 8), 0.0);
        assert_eq!(normalize_cpu_usage(50.0, 0), 50.0);
        assert_eq!(normalize_cpu_usage(1200.0, 8), 100.0);
    }

    #[test]
    fn snapshot_serializes_with_symmetric_camel_and_snake_case_contract() {
        let snapshot = build_self_diagnostics(
            vec![ProcessSample {
                pid: 42,
                parent_pid: None,
                name: "caliber.exe".to_string(),
                memory_bytes: 10_485_760,
                raw_cpu_usage: 20.0,
            }],
            42,
            4,
            "2026-12-09T07:32:00+00:00".to_string(),
        );

        let json = serde_json::to_value(&snapshot).unwrap();
        assert_eq!(json["processes"][0]["role"], "caliber_host");
        assert_eq!(json["processes"][0]["memoryBytes"], 10_485_760.0);
        assert_eq!(json["processes"][0]["cpuUsagePercent"], 5.0);
        assert_eq!(json["hostMemoryBytes"], 10_485_760.0);
        assert_eq!(json["webviewMemoryBytes"], 0.0);
        assert_eq!(json["childMemoryBytes"], 0.0);
        assert_eq!(json["totalMemoryBytes"], 10_485_760.0);
        assert_eq!(json["rustBudgetBytes"], RUST_WORKING_SET_BUDGET_BYTES);
        assert_eq!(json["capturedAt"], "2026-12-09T07:32:00+00:00");

        let round_tripped: SelfDiagnosticsSnapshot = serde_json::from_value(json).unwrap();
        assert_eq!(round_tripped, snapshot);
    }

    #[test]
    fn collects_live_current_process_as_caliber_host() {
        let snapshot = collect_self_diagnostics();
        let current_pid = std::process::id();

        let host = snapshot
            .processes
            .iter()
            .find(|entry| entry.pid == current_pid)
            .expect("current test process should appear in self-diagnostics snapshot");

        assert_eq!(host.role, DiagnosticProcessRole::CaliberHost);
        assert!(host.memory_bytes > 0.0);
        assert!((0.0..=100.0).contains(&host.cpu_usage_percent));
        assert!(snapshot.host_memory_bytes >= host.memory_bytes);
        assert!(snapshot.total_memory_bytes >= snapshot.host_memory_bytes);
        assert_eq!(snapshot.rust_budget_bytes, RUST_WORKING_SET_BUDGET_BYTES);
        assert!(snapshot.captured_at.parse::<Timestamp>().is_ok());
    }

    #[test]
    fn single_flight_serializes_concurrent_diagnostic_collectors() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::{Arc, Barrier};
        use std::time::Duration;

        let lock = Arc::new(Mutex::new(()));
        let active = Arc::new(AtomicUsize::new(0));
        let peak = Arc::new(AtomicUsize::new(0));
        let barrier = Arc::new(Barrier::new(4));

        let handles: Vec<_> = (0..4)
            .map(|_| {
                let lock = Arc::clone(&lock);
                let active = Arc::clone(&active);
                let peak = Arc::clone(&peak);
                let barrier = Arc::clone(&barrier);
                thread::spawn(move || {
                    barrier.wait();
                    run_single_flight(&lock, || {
                        let current = active.fetch_add(1, Ordering::SeqCst) + 1;
                        peak.fetch_max(current, Ordering::SeqCst);
                        thread::sleep(Duration::from_millis(20));
                        active.fetch_sub(1, Ordering::SeqCst);
                    });
                })
            })
            .collect();

        for handle in handles {
            handle.join().unwrap();
        }

        assert_eq!(peak.load(Ordering::SeqCst), 1);
    }
}
