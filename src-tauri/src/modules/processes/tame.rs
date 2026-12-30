//! Pure-Rust Efficiency Mode taming ledger and single/subtree/name orchestration.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Mutex;

use crate::core::audit::{AuditEntry, AuditOutcome, PinnedProcessTarget, UndoAction};
use crate::core::error::{AppError, ErrorCategory, ErrorCode};
use crate::core::platform::cpu_tracker::ProcessCacheKey;
use crate::core::platform::processes::{
    ProcessesPlatform, RawProcessInfo, UntameOutcome, UntameRestoreSpec,
};
use crate::core::process_tree::{ProcessNode, build_effective_parents, collect_subtree_pids};
use crate::modules::processes::guard::{
    assess_protection, check_static_mutation_guards, compute_self_descendants,
    validate_mutation_target,
};
use crate::modules::processes::types::{ProcessPriority, TameResult};

pub const MEMORY_PRIORITY_NORMAL_VALUE: u32 = 5;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TamedProcessRecord {
    pub previous_priority: Option<ProcessPriority>,
    pub previous_memory_priority: Option<u32>,
    pub memory_priority_applied: bool,
}

#[derive(Debug, Default)]
pub struct TameLedger {
    entries: Mutex<HashMap<ProcessCacheKey, TamedProcessRecord>>,
}

impl TameLedger {
    pub fn new() -> Self {
        Self::default()
    }

    fn key_for(pid: u32, creation_time: Option<&str>) -> Option<ProcessCacheKey> {
        let ct = creation_time?.trim().parse::<u64>().ok()?;
        Some(ProcessCacheKey {
            pid,
            creation_time: ct,
        })
    }

    /// Records a newly tamed process. Preserves the original pre-tame baseline
    /// if the same `(pid, creation_time)` is already tracked so repeated taming
    /// never overwrites `previous_priority` with `Idle`.
    pub fn record_tamed(&self, pid: u32, creation_time: Option<&str>, record: TamedProcessRecord) {
        let Some(key) = Self::key_for(pid, creation_time) else {
            return;
        };
        let mut map = self
            .entries
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        map.entry(key).or_insert(record);
    }

    pub fn peek(&self, pid: u32, creation_time: Option<&str>) -> Option<TamedProcessRecord> {
        let key = Self::key_for(pid, creation_time)?;
        let map = self
            .entries
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        map.get(&key).cloned()
    }

    pub fn take_for_untame(
        &self,
        pid: u32,
        creation_time: Option<&str>,
    ) -> Option<TamedProcessRecord> {
        let key = Self::key_for(pid, creation_time)?;
        let mut map = self
            .entries
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        map.remove(&key)
    }

    pub fn is_tamed(&self, pid: u32, creation_time: Option<&str>) -> bool {
        let Some(key) = Self::key_for(pid, creation_time) else {
            return false;
        };
        let map = self
            .entries
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        map.contains_key(&key)
    }

    pub fn remove_pid(&self, pid: u32) {
        let mut map = self
            .entries
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        map.retain(|k, _| k.pid != pid);
    }

    pub fn prune(&self, live_keys: &HashSet<ProcessCacheKey>) {
        let mut map = self
            .entries
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        map.retain(|k, _| live_keys.contains(k));
    }

    pub fn clear(&self) {
        let mut map = self
            .entries
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        map.clear();
        map.shrink_to_fit();
    }
}

fn normalize_process_stem(raw: &str) -> String {
    let lower = raw.trim().to_ascii_lowercase();
    lower
        .strip_suffix(".exe")
        .unwrap_or(lower.as_str())
        .to_string()
}

pub(crate) fn resolve_name_match_roots(
    processes: &[RawProcessInfo],
    query: &str,
) -> Result<(String, Vec<u32>), AppError> {
    let needle = normalize_process_stem(query);
    if needle.is_empty() {
        return Err(AppError::user(
            ErrorCode::InvalidInput,
            "Enter a process name to tame or untame.",
        ));
    }

    // Pass 1: exact stem match (case-insensitive, with or without `.exe`).
    let mut exact_pids: Vec<u32> = Vec::new();
    let mut exact_name: Option<String> = None;
    for proc in processes {
        if proc.pid == 0 || proc.pid == 4 {
            continue;
        }
        if normalize_process_stem(&proc.name) == needle {
            exact_pids.push(proc.pid);
            if exact_name.is_none() {
                exact_name = Some(proc.name.clone());
            }
        }
    }
    if !exact_pids.is_empty() {
        exact_pids.sort_unstable();
        exact_pids.dedup();
        return Ok((
            exact_name.unwrap_or_else(|| query.trim().to_string()),
            exact_pids,
        ));
    }

    // Pass 2: unambiguous stem prefix match.
    let mut by_lower_name: BTreeMap<String, (String, Vec<u32>)> = BTreeMap::new();
    for proc in processes {
        if proc.pid == 0 || proc.pid == 4 {
            continue;
        }
        if normalize_process_stem(&proc.name).starts_with(&needle) {
            let key = proc.name.trim().to_ascii_lowercase();
            let entry = by_lower_name
                .entry(key)
                .or_insert_with(|| (proc.name.clone(), Vec::new()));
            entry.1.push(proc.pid);
        }
    }

    if by_lower_name.is_empty() {
        return Err(AppError::user(
            ErrorCode::ProcessNotFound,
            format!("No running process matched '{}'.", query.trim()),
        ));
    }

    if by_lower_name.len() > 1 {
        let sample_names: Vec<String> = by_lower_name
            .values()
            .take(4)
            .map(|(display, _)| display.clone())
            .collect();
        return Err(AppError::user(
            ErrorCode::InvalidInput,
            format!(
                "Ambiguous process name '{}' matches {}. Enter a more specific name.",
                query.trim(),
                sample_names.join(", ")
            ),
        ));
    }

    let Some((_, (display_name, mut pids))) = by_lower_name.into_iter().next() else {
        return Err(AppError::user(
            ErrorCode::ProcessNotFound,
            format!("No running process matched '{}'.", query.trim()),
        ));
    };
    pids.sort_unstable();
    pids.dedup();
    Ok((display_name, pids))
}

fn default_untame_restore_spec() -> UntameRestoreSpec {
    UntameRestoreSpec {
        previous_priority: Some(ProcessPriority::Normal),
        previous_memory_priority: Some(MEMORY_PRIORITY_NORMAL_VALUE),
        restore_memory_priority: true,
    }
}

fn restore_spec_from_record(record: Option<&TamedProcessRecord>) -> UntameRestoreSpec {
    match record {
        Some(rec) => UntameRestoreSpec {
            previous_priority: rec.previous_priority.or(Some(ProcessPriority::Normal)),
            previous_memory_priority: rec
                .previous_memory_priority
                .or(Some(MEMORY_PRIORITY_NORMAL_VALUE)),
            restore_memory_priority: rec.memory_priority_applied,
        },
        None => default_untame_restore_spec(),
    }
}

fn audit_action(tamed: bool) -> &'static str {
    if tamed {
        "process.tame"
    } else {
        "process.untame"
    }
}

pub(crate) struct TameContext<'a> {
    pub platform: &'a dyn ProcessesPlatform,
    pub ledger: &'a TameLedger,
    pub self_pid: u32,
}

pub(crate) struct TameExecution {
    pub result: Result<TameResult, AppError>,
    pub audit_entry: Option<AuditEntry>,
    pub affected_targets: Vec<PinnedProcessTarget>,
}

impl TameExecution {
    fn ok(
        result: TameResult,
        audit_entry: AuditEntry,
        affected_targets: Vec<PinnedProcessTarget>,
    ) -> Self {
        Self {
            result: Ok(result),
            audit_entry: Some(audit_entry),
            affected_targets,
        }
    }

    fn err(err: AppError, audit_entry: Option<AuditEntry>) -> Self {
        Self {
            result: Err(err),
            audit_entry,
            affected_targets: Vec::new(),
        }
    }
}

struct GroupTameRequest<'a> {
    raw_processes: &'a [RawProcessInfo],
    self_descendants: &'a HashSet<u32>,
    target_name: &'a str,
    root_pid: Option<u32>,
    candidate_pids: &'a [u32],
    tamed: bool,
}

#[derive(Default)]
struct TameTally {
    applied: u32,
    skipped_protected: u32,
    skipped_access_denied: u32,
    skipped_already_in_state: u32,
    failed: u32,
}

impl TameTally {
    fn record_error(&mut self, code: ErrorCode) {
        match code {
            ErrorCode::ProtectedProcess => {
                self.skipped_protected = self.skipped_protected.saturating_add(1);
            }
            ErrorCode::PermissionDenied => {
                self.skipped_access_denied = self.skipped_access_denied.saturating_add(1);
            }
            ErrorCode::ProcessNotFound => {
                // Exited or PID reused mid-loop; ignore cleanly without failing the group.
            }
            _ => {
                self.failed = self.failed.saturating_add(1);
            }
        }
    }

    fn empty_group_error(&self, target_name: &str, for_undo: bool) -> AppError {
        if self.skipped_access_denied > 0 {
            let msg = if for_undo {
                format!("Access denied while restoring Efficiency mode for '{target_name}'.")
            } else {
                format!(
                    "Access denied for all eligible '{target_name}' processes. They may require administrator privileges."
                )
            };
            AppError::permission(msg)
        } else if self.skipped_protected > 0 {
            AppError::new(
                ErrorCode::ProtectedProcess,
                ErrorCategory::Permission,
                format!("Refused to modify protected process group '{target_name}'."),
                true,
            )
        } else if self.failed > 0 {
            let msg = if for_undo {
                format!("Failed to restore Efficiency mode for '{target_name}'.")
            } else {
                format!("Failed to update Efficiency mode for '{target_name}'.")
            };
            AppError::internal(ErrorCode::Internal, msg)
        } else {
            let msg = if for_undo {
                format!(
                    "None of the original '{target_name}' processes are still running to restore."
                )
            } else {
                format!("No running processes remain for '{target_name}'.")
            };
            AppError::user(ErrorCode::ProcessNotFound, msg)
        }
    }

    fn into_result(self, target_name: &str, tamed: bool) -> TameResult {
        TameResult {
            target_name: target_name.to_string(),
            tamed,
            applied_count: self.applied,
            skipped_protected_count: self.skipped_protected,
            skipped_access_denied_count: self.skipped_access_denied,
            skipped_already_in_state_count: self.skipped_already_in_state,
            failed_count: self.failed,
        }
    }
}

fn pinned_creation_time(applied_ct: Option<&str>, fallback_ct: Option<&str>) -> Option<String> {
    applied_ct
        .or(fallback_ct)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn failed_audit(action: &str, target: impl Into<String>, code: ErrorCode) -> AuditEntry {
    AuditEntry::new("processes", action, target, false, AuditOutcome::Failed).with_error_code(code)
}

/// Peeks the ledger after pinning the process handle so failed untames never drop
/// restore metadata, then removes the ledger entry only after the OS call succeeds.
fn untame_process_and_update_ledger(
    tame_ctx: &TameContext<'_>,
    pid: u32,
    expected_name: &str,
    expected_creation_time: Option<&str>,
    mut observed_name: Option<&mut Option<String>>,
) -> Result<UntameOutcome, AppError> {
    let untamed = tame_ctx
        .platform
        .untame_process_verified(pid, &mut |identity| {
            if let Some(slot) = observed_name.as_deref_mut() {
                *slot = Some(identity.name.clone());
            }
            validate_mutation_target(
                identity,
                expected_name,
                expected_creation_time,
                tame_ctx.self_pid,
            )?;
            let saved_record = tame_ctx.ledger.peek(
                pid,
                identity.creation_time.as_deref().or(expected_creation_time),
            );
            Ok(restore_spec_from_record(saved_record.as_ref()))
        })?;
    let _ = tame_ctx.ledger.take_for_untame(
        pid,
        untamed.creation_time.as_deref().or(expected_creation_time),
    );
    Ok(untamed)
}

pub(crate) fn set_process_tamed_impl(
    tame_ctx: &TameContext<'_>,
    pid: u32,
    expected_name: &str,
    expected_creation_time: Option<&str>,
    tamed: bool,
    include_children: bool,
) -> TameExecution {
    let action = audit_action(tamed);
    let trimmed_expected = expected_name.trim();
    if let Err(err) = check_static_mutation_guards(pid, trimmed_expected, tame_ctx.self_pid) {
        let target = if trimmed_expected.is_empty() {
            format!("PID {pid}")
        } else {
            format!("{trimmed_expected} (PID {pid})")
        };
        let entry = failed_audit(action, target, err.code);
        return TameExecution::err(err, Some(entry));
    }

    if !include_children {
        return apply_single_tame(
            tame_ctx,
            pid,
            trimmed_expected,
            expected_creation_time,
            tamed,
        );
    }

    let raw_batch = match tame_ctx.platform.list_processes() {
        Ok(batch) => batch,
        Err(err) => return TameExecution::err(err, None),
    };
    let raw_processes = raw_batch.processes;
    let self_descendants = compute_self_descendants(&raw_processes, tame_ctx.self_pid);

    let Some(root_proc) = raw_processes.iter().find(|p| p.pid == pid) else {
        let err = AppError::user(
            ErrorCode::ProcessNotFound,
            format!("Process '{trimmed_expected}' (PID {pid}) is no longer running."),
        );
        let entry = failed_audit(action, format!("{trimmed_expected} (PID {pid})"), err.code);
        return TameExecution::err(err, Some(entry));
    };

    let root_identity = crate::core::platform::processes::PinnedProcessIdentity {
        pid: root_proc.pid,
        name: root_proc.name.clone(),
        exe_path: root_proc.exe_path.clone(),
        creation_time: root_proc.creation_time.clone(),
        is_self_descendant: self_descendants.contains(&root_proc.pid),
    };
    if let Err(err) = validate_mutation_target(
        &root_identity,
        trimmed_expected,
        expected_creation_time,
        tame_ctx.self_pid,
    ) {
        let entry = failed_audit(action, format!("{} (PID {pid})", root_proc.name), err.code);
        return TameExecution::err(err, Some(entry));
    }

    let effective_parents = build_effective_parents(&process_nodes(&raw_processes));
    let candidate_pids = collect_subtree_pids(&effective_parents, pid);

    apply_group_tame(
        tame_ctx,
        &GroupTameRequest {
            raw_processes: &raw_processes,
            self_descendants: &self_descendants,
            target_name: &root_proc.name,
            root_pid: Some(pid),
            candidate_pids: &candidate_pids,
            tamed,
        },
    )
}

fn process_nodes(processes: &[RawProcessInfo]) -> Vec<ProcessNode<'_>> {
    processes
        .iter()
        .map(|p| ProcessNode {
            pid: p.pid,
            parent_pid: p.parent_pid,
            name: &p.name,
            creation_time: p.creation_time.as_deref().and_then(|ct| ct.parse().ok()),
        })
        .collect()
}

pub(crate) fn tame_processes_by_name_impl(
    tame_ctx: &TameContext<'_>,
    query: &str,
    tamed: bool,
) -> TameExecution {
    let action = audit_action(tamed);
    let raw_batch = match tame_ctx.platform.list_processes() {
        Ok(batch) => batch,
        Err(err) => return TameExecution::err(err, None),
    };
    let raw_processes = raw_batch.processes;
    let (target_name, root_pids) = match resolve_name_match_roots(&raw_processes, query) {
        Ok(found) => found,
        Err(err) => {
            let entry = failed_audit(action, query.trim().to_string(), err.code);
            return TameExecution::err(err, Some(entry));
        }
    };

    let self_descendants = compute_self_descendants(&raw_processes, tame_ctx.self_pid);
    let effective_parents = build_effective_parents(&process_nodes(&raw_processes));

    let mut unique_pids = BTreeSet::new();
    for root_pid in root_pids {
        for sub_pid in collect_subtree_pids(&effective_parents, root_pid) {
            unique_pids.insert(sub_pid);
        }
    }
    let candidate_pids: Vec<u32> = unique_pids.into_iter().collect();

    apply_group_tame(
        tame_ctx,
        &GroupTameRequest {
            raw_processes: &raw_processes,
            self_descendants: &self_descendants,
            target_name: &target_name,
            root_pid: None,
            candidate_pids: &candidate_pids,
            tamed,
        },
    )
}

fn apply_single_tame(
    tame_ctx: &TameContext<'_>,
    pid: u32,
    trimmed_expected: &str,
    expected_creation_time: Option<&str>,
    tamed: bool,
) -> TameExecution {
    let action = audit_action(tamed);
    let mut observed_name: Option<String> = None;

    if tamed {
        let outcome = tame_ctx
            .platform
            .tame_process_verified(pid, &mut |identity| {
                observed_name = Some(identity.name.clone());
                validate_mutation_target(
                    identity,
                    trimmed_expected,
                    expected_creation_time,
                    tame_ctx.self_pid,
                )
            });
        match outcome {
            Ok(applied) => {
                let pinned_ct =
                    pinned_creation_time(applied.creation_time.as_deref(), expected_creation_time);
                tame_ctx.ledger.record_tamed(
                    pid,
                    pinned_ct.as_deref(),
                    TamedProcessRecord {
                        previous_priority: applied.previous_priority,
                        previous_memory_priority: applied.previous_memory_priority,
                        memory_priority_applied: applied.memory_priority_applied,
                    },
                );
                let target = format!("{} (PID {pid})", applied.process_name);
                let mut entry =
                    AuditEntry::new("processes", action, target, false, AuditOutcome::Success)
                        .with_undo_hint(format!("Untame {} (PID {pid})", applied.process_name));
                let mut affected_targets = Vec::new();
                if let Some(creation_time) = pinned_ct {
                    let target_pin = PinnedProcessTarget {
                        pid,
                        process_name: applied.process_name.clone(),
                        creation_time,
                    };
                    affected_targets.push(target_pin.clone());
                    entry = entry.with_undo_action(UndoAction::UntameProcesses {
                        target_name: applied.process_name.clone(),
                        targets: vec![target_pin],
                    });
                }
                TameExecution::ok(
                    TameResult {
                        target_name: applied.process_name,
                        tamed: true,
                        applied_count: 1,
                        skipped_protected_count: 0,
                        skipped_access_denied_count: 0,
                        skipped_already_in_state_count: 0,
                        failed_count: 0,
                    },
                    entry,
                    affected_targets,
                )
            }
            Err(err) => {
                let target_name = observed_name.unwrap_or_else(|| trimmed_expected.to_string());
                let entry = failed_audit(action, format!("{target_name} (PID {pid})"), err.code);
                TameExecution::err(err, Some(entry))
            }
        }
    } else {
        match untame_process_and_update_ledger(
            tame_ctx,
            pid,
            trimmed_expected,
            expected_creation_time,
            Some(&mut observed_name),
        ) {
            Ok(untamed) => {
                let pinned_ct =
                    pinned_creation_time(untamed.creation_time.as_deref(), expected_creation_time);
                let affected_targets = vec![PinnedProcessTarget {
                    pid,
                    process_name: untamed.process_name.clone(),
                    creation_time: pinned_ct.unwrap_or_default(),
                }];
                let target = format!("{} (PID {pid})", untamed.process_name);
                let entry =
                    AuditEntry::new("processes", action, target, false, AuditOutcome::Success);
                TameExecution::ok(
                    TameResult {
                        target_name: untamed.process_name,
                        tamed: false,
                        applied_count: 1,
                        skipped_protected_count: 0,
                        skipped_access_denied_count: 0,
                        skipped_already_in_state_count: 0,
                        failed_count: 0,
                    },
                    entry,
                    affected_targets,
                )
            }
            Err(err) => {
                let target_name = observed_name.unwrap_or_else(|| trimmed_expected.to_string());
                let entry = failed_audit(action, format!("{target_name} (PID {pid})"), err.code);
                TameExecution::err(err, Some(entry))
            }
        }
    }
}

fn apply_group_tame(tame_ctx: &TameContext<'_>, request: &GroupTameRequest<'_>) -> TameExecution {
    let action = audit_action(request.tamed);
    let by_pid: HashMap<u32, &RawProcessInfo> =
        request.raw_processes.iter().map(|p| (p.pid, p)).collect();

    let mut tally = TameTally::default();
    let mut applied_targets: Vec<PinnedProcessTarget> = Vec::new();

    for &candidate_pid in request.candidate_pids {
        let Some(&proc) = by_pid.get(&candidate_pid) else {
            continue;
        };
        let assessment = assess_protection(
            proc.pid,
            &proc.name,
            proc.exe_path.as_deref(),
            tame_ctx.self_pid,
            request.self_descendants.contains(&proc.pid),
        );
        if assessment.protected {
            tally.skipped_protected = tally.skipped_protected.saturating_add(1);
            continue;
        }
        if proc.access_limited {
            tally.skipped_access_denied = tally.skipped_access_denied.saturating_add(1);
            continue;
        }

        let is_tracked_tamed = tame_ctx
            .ledger
            .is_tamed(proc.pid, proc.creation_time.as_deref());
        if request.tamed {
            if is_tracked_tamed {
                tally.skipped_already_in_state = tally.skipped_already_in_state.saturating_add(1);
                continue;
            }
            let outcome = tame_ctx
                .platform
                .tame_process_verified(proc.pid, &mut |identity| {
                    validate_mutation_target(
                        identity,
                        &proc.name,
                        proc.creation_time.as_deref(),
                        tame_ctx.self_pid,
                    )
                });
            match outcome {
                Ok(applied) => {
                    let pinned_ct = pinned_creation_time(
                        applied.creation_time.as_deref(),
                        proc.creation_time.as_deref(),
                    );
                    tame_ctx.ledger.record_tamed(
                        proc.pid,
                        pinned_ct.as_deref(),
                        TamedProcessRecord {
                            previous_priority: applied.previous_priority,
                            previous_memory_priority: applied.previous_memory_priority,
                            memory_priority_applied: applied.memory_priority_applied,
                        },
                    );
                    if let Some(creation_time) = pinned_ct {
                        applied_targets.push(PinnedProcessTarget {
                            pid: proc.pid,
                            process_name: applied.process_name,
                            creation_time,
                        });
                    }
                    tally.applied = tally.applied.saturating_add(1);
                }
                Err(err) => tally.record_error(err.code),
            }
        } else {
            // Untame eligible processes: either tracked in TameLedger or externally at Idle priority.
            if !is_tracked_tamed && proc.priority != Some(ProcessPriority::Idle) {
                tally.skipped_already_in_state = tally.skipped_already_in_state.saturating_add(1);
                continue;
            }
            match untame_process_and_update_ledger(
                tame_ctx,
                proc.pid,
                &proc.name,
                proc.creation_time.as_deref(),
                None,
            ) {
                Ok(untamed) => {
                    let pinned_ct = pinned_creation_time(
                        untamed.creation_time.as_deref(),
                        proc.creation_time.as_deref(),
                    );
                    applied_targets.push(PinnedProcessTarget {
                        pid: proc.pid,
                        process_name: untamed.process_name,
                        creation_time: pinned_ct.unwrap_or_default(),
                    });
                    tally.applied = tally.applied.saturating_add(1);
                }
                Err(err) => tally.record_error(err.code),
            }
        }
    }

    let total_candidates = u32::try_from(request.candidate_pids.len()).unwrap_or(u32::MAX);
    let target_label = match request.root_pid {
        Some(pid) => {
            format!(
                "{} (PID {pid}, {}/{total_candidates} processes)",
                request.target_name, tally.applied
            )
        }
        None => format!(
            "{} ({}/{total_candidates} processes)",
            request.target_name, tally.applied
        ),
    };

    if tally.applied == 0 && tally.skipped_already_in_state == 0 {
        let err = tally.empty_group_error(request.target_name, false);
        let entry = failed_audit(action, target_label, err.code);
        return TameExecution::err(err, Some(entry));
    }

    let mut entry = AuditEntry::new(
        "processes",
        action,
        target_label,
        false,
        AuditOutcome::Success,
    );
    if request.tamed && tally.applied > 0 {
        entry = entry.with_undo_hint(format!("Untame {} group", request.target_name));
        if !applied_targets.is_empty() {
            entry = entry.with_undo_action(UndoAction::UntameProcesses {
                target_name: request.target_name.to_string(),
                targets: applied_targets.clone(),
            });
        }
    }

    TameExecution::ok(
        tally.into_result(request.target_name, request.tamed),
        entry,
        applied_targets,
    )
}

pub(crate) fn untame_pinned_targets_for_undo_impl(
    tame_ctx: &TameContext<'_>,
    target_name: &str,
    targets: &[PinnedProcessTarget],
) -> Result<TameResult, AppError> {
    if targets.is_empty() {
        return Err(AppError::user(
            ErrorCode::InvalidInput,
            "No process targets recorded for this Efficiency mode undo action.",
        ));
    }

    let single_target = targets.len() == 1;
    let mut tally = TameTally::default();

    for target in targets {
        let trimmed_name = target.process_name.trim();
        let trimmed_ct = target.creation_time.trim();
        if trimmed_ct.is_empty() {
            let err = AppError::user(
                ErrorCode::InvalidInput,
                "Process start timestamp is required to safely verify identity before undo.",
            );
            if single_target {
                return Err(err);
            }
            tally.failed = tally.failed.saturating_add(1);
            continue;
        }
        if let Err(err) = check_static_mutation_guards(target.pid, trimmed_name, tame_ctx.self_pid)
        {
            if single_target {
                return Err(err);
            }
            tally.record_error(err.code);
            continue;
        }

        match untame_process_and_update_ledger(
            tame_ctx,
            target.pid,
            trimmed_name,
            Some(trimmed_ct),
            None,
        ) {
            Ok(_) => {
                tally.applied = tally.applied.saturating_add(1);
            }
            Err(err) => {
                if single_target {
                    return Err(err);
                }
                tally.record_error(err.code);
            }
        }
    }

    if tally.applied == 0 {
        return Err(tally.empty_group_error(target_name, true));
    }

    Ok(tally.into_result(target_name, false))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw_proc(pid: u32, name: &str) -> RawProcessInfo {
        RawProcessInfo {
            pid,
            parent_pid: None,
            name: name.to_string(),
            exe_path: None,
            command_line: None,
            creation_time: Some((1000 + u64::from(pid)).to_string()),
            cpu_tenths: 0,
            memory_kb: 10_000,
            io_bytes_per_sec: 0.0,
            priority: Some(ProcessPriority::Normal),
            access_limited: false,
        }
    }

    #[test]
    fn tame_ledger_preserves_first_baseline_on_repeated_tame() {
        let ledger = TameLedger::new();
        ledger.record_tamed(
            3120,
            Some("100200"),
            TamedProcessRecord {
                previous_priority: Some(ProcessPriority::Normal),
                previous_memory_priority: Some(5),
                memory_priority_applied: true,
            },
        );
        ledger.record_tamed(
            3120,
            Some("100200"),
            TamedProcessRecord {
                previous_priority: Some(ProcessPriority::Idle),
                previous_memory_priority: Some(1),
                memory_priority_applied: true,
            },
        );

        assert!(ledger.is_tamed(3120, Some("100200")));
        assert!(!ledger.is_tamed(3120, Some("999999")));
        let restored = ledger.take_for_untame(3120, Some("100200")).unwrap();
        assert_eq!(restored.previous_priority, Some(ProcessPriority::Normal));
        assert_eq!(restored.previous_memory_priority, Some(5));
        assert!(!ledger.is_tamed(3120, Some("100200")));
    }

    #[test]
    fn resolve_name_match_roots_handles_exact_prefix_ambiguous_and_not_found() {
        let procs = vec![
            raw_proc(100, "chrome.exe"),
            raw_proc(101, "CHROME.EXE"),
            raw_proc(102, "chromedriver.exe"),
            raw_proc(200, "choco.exe"),
            raw_proc(300, "firefox.exe"),
        ];

        let (name, pids) = resolve_name_match_roots(&procs, "chrome").unwrap();
        assert_eq!(name.to_ascii_lowercase(), "chrome.exe");
        assert_eq!(pids, vec![100, 101]);

        let (_, pids_exe) = resolve_name_match_roots(&procs, "CHROME.EXE").unwrap();
        assert_eq!(pids_exe, vec![100, 101]);

        let (fire_name, fire_pids) = resolve_name_match_roots(&procs, "fire").unwrap();
        assert_eq!(fire_name, "firefox.exe");
        assert_eq!(fire_pids, vec![300]);

        let amb = resolve_name_match_roots(&procs, "ch").unwrap_err();
        assert_eq!(amb.code, ErrorCode::InvalidInput);
        assert!(amb.message.contains("chrome.exe"));
        assert!(amb.message.contains("choco.exe"));

        let missing = resolve_name_match_roots(&procs, "nonexistent").unwrap_err();
        assert_eq!(missing.code, ErrorCode::ProcessNotFound);

        let blank = resolve_name_match_roots(&procs, "   ").unwrap_err();
        assert_eq!(blank.code, ErrorCode::InvalidInput);
    }
}
