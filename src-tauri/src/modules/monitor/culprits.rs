//! Pure, deterministic process-tree rollup and top-consumer ranking for `Monitor`.
//!
//! Mirrors `src/modules/processes/processTree.ts` using the canonical 7 Windows
//! OS host launchers so `Monitor`'s `Top Active` chips and `Processes`'s tree
//! view always agree on process grouping and totals.

use std::collections::{BTreeMap, HashMap};

use crate::core::platform::monitor::{RawProcessUsage, RawProcessUsageBatch};
use crate::modules::monitor::types::{MonitorTopConsumers, TopConsumerEntry};

pub const MAX_TOP_CONSUMERS: usize = 3;

/// Canonical Windows session, service, and DCOM host launchers whose direct
/// different-name children are detached into independent process-tree roots.
///
/// Must stay identical to `OS_HOST_LAUNCHERS` in `src/modules/processes/processTree.ts`.
pub const OS_HOST_LAUNCHERS: [&str; 7] = [
    "explorer.exe",
    "wininit.exe",
    "services.exe",
    "svchost.exe",
    "winlogon.exe",
    "sihost.exe",
    "userinit.exe",
];

fn is_detached_os_host_child(proc_name: &str, parent_name: &str) -> bool {
    let parent_trimmed = parent_name.trim();
    if !OS_HOST_LAUNCHERS
        .iter()
        .any(|&launcher| parent_trimmed.eq_ignore_ascii_case(launcher))
    {
        return false;
    }
    !proc_name.trim().eq_ignore_ascii_case(parent_trimmed)
}

#[derive(Debug)]
struct RolledRoot {
    pid: u32,
    name: String,
    name_lower: String,
    process_count: u32,
    clamped_cpu_tenths: u32,
    sum_memory_kb: u64,
}

impl RolledRoot {
    fn to_entry(&self) -> TopConsumerEntry {
        TopConsumerEntry {
            pid: self.pid,
            name: self.name.clone(),
            process_count: self.process_count,
            cpu_usage_percent: (self.clamped_cpu_tenths as f32) / 10.0,
            memory_bytes: (self.sum_memory_kb.saturating_mul(1024)) as f64,
        }
    }
}

pub fn rollup_top_consumers(
    batch: &RawProcessUsageBatch,
    captured_at_ms: f64,
) -> MonitorTopConsumers {
    // 1. Deduplicate by PID (excluding System Idle Process PID 0) in deterministic PID order.
    let mut by_pid: BTreeMap<u32, &RawProcessUsage> = BTreeMap::new();
    for proc_row in &batch.processes {
        if proc_row.pid == 0 {
            continue;
        }
        by_pid.insert(proc_row.pid, proc_row);
    }

    // 2. Compute raw effective parents with OS host launcher detachment.
    let mut effective_parent: BTreeMap<u32, Option<u32>> = BTreeMap::new();
    for (&pid, &proc_row) in &by_pid {
        let parent = match proc_row.parent_pid {
            Some(ppid) if ppid != pid => match by_pid.get(&ppid) {
                Some(&parent_row)
                    if !is_detached_os_host_child(&proc_row.name, &parent_row.name) =>
                {
                    Some(ppid)
                }
                _ => None,
            },
            _ => None,
        };
        effective_parent.insert(pid, parent);
    }

    // 3. Iterative 3-color cycle break: detach minimum PID in any functional-graph cycle.
    //    0 = unvisited, 1 = visiting, 2 = done.
    let mut color: HashMap<u32, u8> = HashMap::with_capacity(by_pid.len());
    let mut path: Vec<u32> = Vec::new();
    for &start_pid in by_pid.keys() {
        if color.get(&start_pid).copied().unwrap_or(0) != 0 {
            continue;
        }
        path.clear();
        let mut cursor = Some(start_pid);
        while let Some(pid) = cursor {
            let state = color.get(&pid).copied().unwrap_or(0);
            if state == 2 {
                break;
            }
            if state == 1 {
                if let Some(cycle_start) = path.iter().position(|&p| p == pid)
                    && let Some(&min_pid) = path[cycle_start..].iter().min()
                {
                    effective_parent.insert(min_pid, None);
                }
                break;
            }
            color.insert(pid, 1);
            path.push(pid);
            cursor = effective_parent.get(&pid).copied().flatten();
        }
        for &visited_pid in &path {
            color.insert(visited_pid, 2);
        }
    }

    // 4. Build adjacency lists and collect forest roots.
    let mut children_by_parent: HashMap<u32, Vec<u32>> = HashMap::new();
    let mut roots: Vec<u32> = Vec::new();
    for (&pid, &parent) in &effective_parent {
        match parent {
            Some(ppid) => children_by_parent.entry(ppid).or_default().push(pid),
            None => roots.push(pid),
        }
    }

    // 5. Iteratively aggregate metrics across each root's subtree.
    let mut rolled: Vec<RolledRoot> = Vec::with_capacity(roots.len());
    let mut stack: Vec<u32> = Vec::new();
    for root_pid in roots {
        let Some(&root_row) = by_pid.get(&root_pid) else {
            continue;
        };
        let mut process_count: u32 = 0;
        let mut sum_cpu_tenths: u32 = 0;
        let mut sum_memory_kb: u64 = 0;

        stack.clear();
        stack.push(root_pid);
        while let Some(pid) = stack.pop() {
            if let Some(&row) = by_pid.get(&pid) {
                process_count = process_count.saturating_add(1);
                sum_cpu_tenths = sum_cpu_tenths.saturating_add(u32::from(row.cpu_tenths));
                sum_memory_kb = sum_memory_kb.saturating_add(u64::from(row.memory_kb));
            }
            if let Some(children) = children_by_parent.get(&pid) {
                stack.extend(children.iter().copied());
            }
        }

        rolled.push(RolledRoot {
            pid: root_row.pid,
            name: root_row.name.clone(),
            name_lower: root_row.name.to_ascii_lowercase(),
            process_count,
            clamped_cpu_tenths: sum_cpu_tenths.min(1_000),
            sum_memory_kb,
        });
    }

    // 6. Rank top-3 CPU consumers (empty while cold baseline cpu_ready == false).
    let top_cpu = if batch.cpu_ready {
        let mut cpu_candidates: Vec<&RolledRoot> = rolled
            .iter()
            .filter(|root| root.clamped_cpu_tenths > 0)
            .collect();
        cpu_candidates.sort_by(|a, b| {
            b.clamped_cpu_tenths
                .cmp(&a.clamped_cpu_tenths)
                .then_with(|| b.sum_memory_kb.cmp(&a.sum_memory_kb))
                .then_with(|| a.name_lower.cmp(&b.name_lower))
                .then_with(|| a.pid.cmp(&b.pid))
        });
        cpu_candidates
            .into_iter()
            .take(MAX_TOP_CONSUMERS)
            .map(RolledRoot::to_entry)
            .collect()
    } else {
        Vec::new()
    };

    // 7. Rank top-3 Memory consumers.
    let mut mem_candidates: Vec<&RolledRoot> = rolled
        .iter()
        .filter(|root| root.sum_memory_kb > 0)
        .collect();
    mem_candidates.sort_by(|a, b| {
        b.sum_memory_kb
            .cmp(&a.sum_memory_kb)
            .then_with(|| b.clamped_cpu_tenths.cmp(&a.clamped_cpu_tenths))
            .then_with(|| a.name_lower.cmp(&b.name_lower))
            .then_with(|| a.pid.cmp(&b.pid))
    });
    let top_memory = mem_candidates
        .into_iter()
        .take(MAX_TOP_CONSUMERS)
        .map(RolledRoot::to_entry)
        .collect();

    MonitorTopConsumers {
        cpu_ready: batch.cpu_ready,
        top_cpu,
        top_memory,
        captured_at_ms,
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::core::platform::monitor::{RawProcessUsage, RawProcessUsageBatch};

    fn proc_row(
        pid: u32,
        parent_pid: Option<u32>,
        name: &str,
        cpu_tenths: u16,
        memory_kb: u32,
    ) -> RawProcessUsage {
        RawProcessUsage {
            pid,
            parent_pid,
            name: name.to_string(),
            cpu_tenths,
            memory_kb,
        }
    }

    #[test]
    fn detaches_all_seven_os_host_launchers_while_keeping_same_name_children_and_app_subtrees() {
        assert_eq!(OS_HOST_LAUNCHERS.len(), 7);
        let batch = RawProcessUsageBatch {
            cpu_ready: true,
            processes: vec![
                proc_row(500, None, "wininit.exe", 1, 100),
                proc_row(600, Some(500), "services.exe", 2, 200),
                proc_row(700, Some(600), "svchost.exe", 3, 300),
                // DCOM-launched app subtree under svchost.exe -> must detach into independent root.
                proc_row(800, Some(700), "WindowsTerminal.exe", 50, 10_000),
                proc_row(801, Some(800), "pwsh.exe", 100, 20_000),
                proc_row(802, Some(801), "cargo.exe", 250, 30_000),
                // Service under services.exe -> must detach into independent root.
                proc_row(900, Some(600), "MsMpEng.exe", 120, 40_000),
                // Same-name child under Explorer.EXE -> must stay grouped under Explorer.EXE.
                proc_row(1000, Some(420), "Explorer.EXE", 20, 50_000),
                proc_row(1001, Some(1000), "explorer.exe", 15, 25_000),
                // Different-name app launched by Explorer.EXE -> must detach and roll up its own child.
                proc_row(1100, Some(1000), "Code.exe", 80, 100_000),
                proc_row(1101, Some(1100), "node.exe", 70, 80_000),
                // Session launcher chain: winlogon -> userinit -> sihost -> ShellExperienceHost
                proc_row(400, None, "winlogon.exe", 1, 100),
                proc_row(410, Some(400), "userinit.exe", 1, 100),
                proc_row(420, Some(410), "sihost.exe", 1, 100),
            ],
        };

        let result = rollup_top_consumers(&batch, 1_765_000_000_000.0);
        assert!(result.cpu_ready);
        assert_eq!(result.captured_at_ms, 1_765_000_000_000.0);

        // Top 3 CPU: WindowsTerminal (400 tenths, 3 procs), Code (150 tenths, 2 procs), MsMpEng (120 tenths, 1 proc)
        assert_eq!(result.top_cpu.len(), 3);
        assert_eq!(result.top_cpu[0].pid, 800);
        assert_eq!(result.top_cpu[0].name, "WindowsTerminal.exe");
        assert_eq!(result.top_cpu[0].process_count, 3);
        assert!((result.top_cpu[0].cpu_usage_percent - 40.0).abs() < f32::EPSILON);
        assert_eq!(result.top_cpu[0].memory_bytes, 60_000.0 * 1024.0);

        assert_eq!(result.top_cpu[1].pid, 1100);
        assert_eq!(result.top_cpu[1].name, "Code.exe");
        assert_eq!(result.top_cpu[1].process_count, 2);
        assert!((result.top_cpu[1].cpu_usage_percent - 15.0).abs() < f32::EPSILON);

        assert_eq!(result.top_cpu[2].pid, 900);
        assert_eq!(result.top_cpu[2].name, "MsMpEng.exe");
        assert_eq!(result.top_cpu[2].process_count, 1);

        // Top 3 Memory: Code (180_000 KB, 2 procs), Explorer.EXE (75_000 KB, 2 procs), WindowsTerminal (60_000 KB, 3 procs)
        assert_eq!(result.top_memory.len(), 3);
        assert_eq!(result.top_memory[0].pid, 1100);
        assert_eq!(result.top_memory[0].memory_bytes, 180_000.0 * 1024.0);
        assert_eq!(result.top_memory[1].pid, 1000);
        assert_eq!(result.top_memory[1].process_count, 2);
        assert_eq!(result.top_memory[1].memory_bytes, 75_000.0 * 1024.0);
        assert_eq!(result.top_memory[2].pid, 800);
        assert_eq!(result.top_memory[2].memory_bytes, 60_000.0 * 1024.0);
    }

    #[test]
    fn excludes_pid_zero_clamps_cpu_at_100_and_breaks_ties_deterministically() {
        let batch = RawProcessUsageBatch {
            cpu_ready: true,
            processes: vec![
                // PID 0 must always be excluded even with massive numbers.
                proc_row(0, None, "System Idle Process", 999, 9_999_999),
                // Multi-child rollup summing to 1400 tenths -> clamped to 100.0%.
                proc_row(10, None, "compiler.exe", 700, 1_000),
                proc_row(11, Some(10), "worker.exe", 700, 1_000),
                // Ties on CPU (50 tenths): tie-break by memory desc, then name ASCII CI asc, then pid asc.
                proc_row(30, None, "beta.exe", 50, 5_000),
                proc_row(20, None, "Alpha.exe", 50, 5_000),
                proc_row(25, None, "alpha.exe", 50, 5_000),
                proc_row(40, None, "zero-cpu.exe", 0, 10_000),
                proc_row(50, None, "zero-mem.exe", 10, 0),
            ],
        };

        let result = rollup_top_consumers(&batch, 1234.0);
        assert_eq!(result.top_cpu.len(), MAX_TOP_CONSUMERS);
        assert_eq!(result.top_cpu[0].pid, 10);
        assert!((result.top_cpu[0].cpu_usage_percent - 100.0).abs() < f32::EPSILON);
        // Tie break between Alpha.exe (20), alpha.exe (25), beta.exe (30): 20 -> 25 -> (30 cut at top 3).
        assert_eq!(result.top_cpu[1].pid, 20);
        assert_eq!(result.top_cpu[2].pid, 25);

        // Zero-CPU excluded from top_cpu; zero-mem excluded from top_memory.
        assert!(result.top_cpu.iter().all(|e| e.pid != 40 && e.pid != 0));
        assert!(result.top_memory.iter().all(|e| e.pid != 50 && e.pid != 0));
        assert_eq!(result.top_memory[0].pid, 40);
    }

    #[test]
    fn cold_cpu_tick_returns_empty_top_cpu_with_populated_top_memory() {
        let batch = RawProcessUsageBatch {
            cpu_ready: false,
            processes: vec![
                proc_row(100, None, "Code.exe", 250, 500_000),
                proc_row(200, None, "firefox.exe", 150, 300_000),
            ],
        };

        let result = rollup_top_consumers(&batch, 999.0);
        assert!(!result.cpu_ready);
        assert!(result.top_cpu.is_empty());
        assert_eq!(result.top_memory.len(), 2);
        assert_eq!(result.top_memory[0].pid, 100);
        assert_eq!(result.top_memory[1].pid, 200);
    }

    fn process_name_strategy() -> impl Strategy<Value = String> {
        prop_oneof![
            Just("explorer.exe".to_string()),
            Just("wininit.exe".to_string()),
            Just("services.exe".to_string()),
            Just("svchost.exe".to_string()),
            Just("winlogon.exe".to_string()),
            Just("sihost.exe".to_string()),
            Just("userinit.exe".to_string()),
            Just("Code.exe".to_string()),
            Just("node.exe".to_string()),
            Just("cargo.exe".to_string()),
            Just("WindowsTerminal.exe".to_string()),
            Just("chrome.exe".to_string()),
        ]
    }

    proptest! {
        #[test]
        fn rollup_is_shuffle_invariant_cycle_safe_and_bounded(
            raw_specs in prop::collection::vec(
                (1u32..=60u32, prop::option::of(0u32..=65u32), process_name_strategy(), 0u16..=1000u16, 0u32..=100_000u32),
                0..40,
            ),
            cpu_ready in any::<bool>(),
        ) {
            // Ensure unique PIDs so shuffling tests pure order invariance (not duplicate-PID tie overwrite).
            let mut seen = std::collections::HashSet::new();
            let mut processes: Vec<RawProcessUsage> = Vec::new();
            for (pid, parent_pid, name, cpu_tenths, memory_kb) in raw_specs {
                if seen.insert(pid) {
                    processes.push(RawProcessUsage {
                        pid,
                        parent_pid,
                        name,
                        cpu_tenths,
                        memory_kb,
                    });
                }
            }

            let forward = RawProcessUsageBatch {
                cpu_ready,
                processes: processes.clone(),
            };
            let mut reversed_procs = processes;
            reversed_procs.reverse();
            let reversed = RawProcessUsageBatch {
                cpu_ready,
                processes: reversed_procs,
            };

            let out_fwd = rollup_top_consumers(&forward, 1000.0);
            let out_rev = rollup_top_consumers(&reversed, 1000.0);

            prop_assert_eq!(&out_fwd, &out_rev);
            prop_assert!(out_fwd.top_cpu.len() <= MAX_TOP_CONSUMERS);
            prop_assert!(out_fwd.top_memory.len() <= MAX_TOP_CONSUMERS);
            if !cpu_ready {
                prop_assert!(out_fwd.top_cpu.is_empty());
            }
            for entry in out_fwd.top_cpu.iter().chain(out_fwd.top_memory.iter()) {
                prop_assert!(entry.pid > 0);
                prop_assert!(entry.process_count >= 1);
                prop_assert!((0.0..=100.0).contains(&entry.cpu_usage_percent));
                prop_assert!(entry.memory_bytes >= 0.0);
            }
        }
    }
}
