//! Shared, cycle-safe process tree detachment and subtree collection helpers.
//!
//! Used by both `monitor` (top-consumer rollups) and `processes` (collapsed
//! subtree Efficiency mode taming) so both modules agree on process hierarchy
//! boundaries without importing across sibling modules.

use std::collections::{BTreeMap, HashMap, VecDeque};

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

/// Returns `true` when `parent_name` is one of the 7 canonical Windows OS host
/// launchers and `proc_name` is a different executable (case-insensitive), so
/// user applications launched by Explorer/svchost/services detach into their
/// own top-level roots.
pub fn is_detached_os_host_child(proc_name: &str, parent_name: &str) -> bool {
    let parent_trimmed = parent_name.trim();
    if !OS_HOST_LAUNCHERS
        .iter()
        .any(|&launcher| parent_trimmed.eq_ignore_ascii_case(launcher))
    {
        return false;
    }
    !proc_name.trim().eq_ignore_ascii_case(parent_trimmed)
}

/// One process as the tree builder sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProcessNode<'a> {
    pub pid: u32,
    pub parent_pid: Option<u32>,
    pub name: &'a str,
    /// `FILETIME` ticks, or `None` when Windows does not reveal the start time.
    pub creation_time: Option<u64>,
}

/// Returns `false` when the recorded parent started after its child.
///
/// Windows reuses PIDs, so a recorded parent PID can belong to a newer, unrelated
/// process. A real parent never starts after its child. Unknown times pass.
///
/// Must stay identical to `startedBefore` in `src/modules/processes/processTree.ts`.
pub fn started_before(parent: Option<u64>, child: Option<u64>) -> bool {
    match (parent, child) {
        (Some(parent), Some(child)) => parent <= child,
        _ => true,
    }
}

/// Builds a cycle-free map from `pid -> effective_parent_pid` using recycled-PID
/// rejection, OS host launcher detachment, and minimum-PID cycle breaking.
pub fn build_effective_parents(nodes: &[ProcessNode<'_>]) -> BTreeMap<u32, Option<u32>> {
    let by_pid: BTreeMap<u32, ProcessNode<'_>> =
        nodes.iter().map(|&node| (node.pid, node)).collect();

    let mut effective_parent: BTreeMap<u32, Option<u32>> = BTreeMap::new();
    for (&pid, node) in &by_pid {
        let parent = node
            .parent_pid
            .filter(|&ppid| ppid != pid)
            .and_then(|ppid| by_pid.get(&ppid))
            .filter(|parent| started_before(parent.creation_time, node.creation_time))
            .filter(|parent| !is_detached_os_host_child(node.name, parent.name))
            .map(|parent| parent.pid);
        effective_parent.insert(pid, parent);
    }

    // Iterative 3-color cycle break: detach minimum PID in any functional-graph cycle.
    // 0 = unvisited, 1 = visiting, 2 = done.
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

    effective_parent
}

/// Collects `root_pid` and all of its descendants in deterministic BFS order
/// (with children ordered by ascending PID). Returns an empty `Vec` if `root_pid`
/// is not present in `effective_parents`.
pub fn collect_subtree_pids(
    effective_parents: &BTreeMap<u32, Option<u32>>,
    root_pid: u32,
) -> Vec<u32> {
    if !effective_parents.contains_key(&root_pid) {
        return Vec::new();
    }

    let mut children_by_parent: HashMap<u32, Vec<u32>> = HashMap::new();
    for (&pid, &parent) in effective_parents {
        if let Some(ppid) = parent {
            children_by_parent.entry(ppid).or_default().push(pid);
        }
    }

    let mut ordered = Vec::new();
    let mut queue = VecDeque::new();
    queue.push_back(root_pid);

    while let Some(pid) = queue.pop_front() {
        ordered.push(pid);
        if let Some(children) = children_by_parent.get(&pid) {
            for &child in children {
                queue.push_back(child);
            }
        }
    }

    ordered
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use proptest::prelude::*;

    use super::*;

    fn node(pid: u32, parent_pid: Option<u32>, name: &str) -> ProcessNode<'_> {
        ProcessNode {
            pid,
            parent_pid,
            name,
            creation_time: None,
        }
    }

    #[test]
    fn rejects_a_newer_process_that_reused_the_parent_pid() {
        let at = |mut node: ProcessNode<'static>, creation_time| {
            node.creation_time = creation_time;
            node
        };
        let parents = build_effective_parents(&[
            at(node(10, None, "chrome.exe"), Some(1000)),
            at(node(11, Some(10), "node.exe"), Some(99)),
            at(node(12, Some(10), "chrome.exe"), Some(1001)),
            at(node(13, Some(10), "chrome.exe"), Some(1000)),
            at(node(14, Some(10), "elevated.exe"), None),
        ]);
        assert_eq!(parents.get(&11), Some(&None));
        assert_eq!(parents.get(&12), Some(&Some(10)));
        assert_eq!(parents.get(&13), Some(&Some(10)));
        assert_eq!(parents.get(&14), Some(&Some(10)));
        assert_eq!(collect_subtree_pids(&parents, 10), vec![10, 12, 13, 14]);
    }

    #[test]
    fn detaches_different_name_children_of_all_seven_os_host_launchers() {
        assert_eq!(OS_HOST_LAUNCHERS.len(), 7);
        for launcher in OS_HOST_LAUNCHERS {
            assert!(is_detached_os_host_child("Code.exe", launcher));
            assert!(is_detached_os_host_child(
                "Code.exe",
                &launcher.to_ascii_uppercase()
            ));
            assert!(!is_detached_os_host_child(launcher, launcher));
            assert!(!is_detached_os_host_child(
                &launcher.to_ascii_uppercase(),
                launcher
            ));
        }
        assert!(!is_detached_os_host_child("node.exe", "Code.exe"));
    }

    #[test]
    fn breaks_cycles_at_minimum_pid_and_collects_subtree_deterministically() {
        let nodes = [
            node(30, Some(20), "a.exe"),
            node(20, Some(30), "b.exe"),
            node(40, Some(30), "c.exe"),
            node(50, Some(40), "d.exe"),
            node(10, None, "explorer.exe"),
            node(60, Some(10), "chrome.exe"),
            node(61, Some(60), "chrome.exe"),
        ];
        let parents = build_effective_parents(&nodes);
        assert_eq!(parents.get(&20), Some(&None));
        assert_eq!(parents.get(&30), Some(&Some(20)));
        assert_eq!(parents.get(&60), Some(&None));
        assert_eq!(parents.get(&61), Some(&Some(60)));
        assert_eq!(collect_subtree_pids(&parents, 20), vec![20, 30, 40, 50]);
        assert_eq!(collect_subtree_pids(&parents, 60), vec![60, 61]);
        assert_eq!(collect_subtree_pids(&parents, 999), Vec::<u32>::new());
    }

    fn name_strategy() -> impl Strategy<Value = &'static str> {
        prop_oneof![
            Just("explorer.exe"),
            Just("wininit.exe"),
            Just("services.exe"),
            Just("svchost.exe"),
            Just("winlogon.exe"),
            Just("sihost.exe"),
            Just("userinit.exe"),
            Just("Code.exe"),
            Just("node.exe"),
            Just("chrome.exe"),
        ]
    }

    proptest! {
        #[test]
        fn build_effective_parents_is_shuffle_invariant_and_acyclic(
            raw_specs in prop::collection::vec(
                (
                    1u32..=60u32,
                    prop::option::of(0u32..=65u32),
                    name_strategy(),
                    prop::option::of(1u64..=20u64),
                ),
                0..40,
            ),
        ) {
            let mut seen = HashSet::new();
            let mut forward = Vec::new();
            for (pid, parent_pid, name, creation_time) in raw_specs {
                if seen.insert(pid) {
                    forward.push(ProcessNode {
                        pid,
                        parent_pid,
                        name,
                        creation_time,
                    });
                }
            }
            let mut reversed = forward.clone();
            reversed.reverse();

            let parents_fwd = build_effective_parents(&forward);
            let parents_rev = build_effective_parents(&reversed);
            prop_assert_eq!(parents_fwd.len(), forward.len());
            prop_assert_eq!(&parents_fwd, &parents_rev);

            // Every node must terminate cleanly without cycles.
            for &pid in parents_fwd.keys() {
                let mut visited = HashSet::new();
                let mut cursor = Some(pid);
                while let Some(curr) = cursor {
                    prop_assert!(visited.insert(curr), "cycle detected at PID {curr}");
                    cursor = parents_fwd.get(&curr).copied().flatten();
                }

                let subtree = collect_subtree_pids(&parents_fwd, pid);
                prop_assert_eq!(subtree.first().copied(), Some(pid));
                let unique: HashSet<u32> = subtree.iter().copied().collect();
                prop_assert_eq!(unique.len(), subtree.len());
            }
        }
    }
}
