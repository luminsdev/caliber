//! Pure-Rust Efficiency Mode taming ledger and single/subtree/name orchestration.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Mutex;

use crate::core::audit::{AuditEntry, AuditOutcome, PinnedProcessTarget, UndoAction};
use crate::core::error::{AppError, ErrorCategory, ErrorCode};
use crate::core::module::ModuleContext;
use crate::core::platform::cpu_tracker::ProcessCacheKey;
use crate::core::platform::processes::{ProcessesPlatform, RawProcessInfo, UntameRestoreSpec};
use crate::core::process_tree::{build_effective_parents, collect_subtree_pids};
use crate::modules::processes::guard::{assess_protection, validate_mutation_target};
use crate::modules::processes::types::{ProcessPriority, TameResult};
use crate::modules::processes::{check_static_mutation_guards, compute_self_descendants};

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

#[allow(
    clippy::too_many_arguments,
    reason = "Internal orchestration helper sharing ProcessesModule fields cleanly"
)]
pub(crate) fn set_process_tamed_impl(
    platform: &dyn ProcessesPlatform,
    tame_ledger: &TameLedger,
    ctx: &ModuleContext,
    self_pid: u32,
    pid: u32,
    expected_name: &str,
    expected_creation_time: Option<&str>,
    tamed: bool,
    include_children: bool,
) -> Result<TameResult, AppError> {
    let action = audit_action(tamed);
    let trimmed_expected = expected_name.trim();
    if let Err(err) = check_static_mutation_guards(pid, trimmed_expected, self_pid) {
        let target = if trimmed_expected.is_empty() {
            format!("PID {pid}")
        } else {
            format!("{trimmed_expected} (PID {pid})")
        };
        ctx.record_audit(
            AuditEntry::new("processes", action, target, false, AuditOutcome::Failed)
                .with_error_code(err.code),
        );
        return Err(err);
    }

    if !include_children {
        return apply_single_tame(
            platform,
            tame_ledger,
            ctx,
            self_pid,
            pid,
            trimmed_expected,
            expected_creation_time,
            tamed,
        );
    }

    let raw_batch = platform.list_processes()?;
    let raw_processes = raw_batch.processes;
    let self_descendants = compute_self_descendants(&raw_processes, self_pid);

    let Some(root_proc) = raw_processes.iter().find(|p| p.pid == pid) else {
        let err = AppError::user(
            ErrorCode::ProcessNotFound,
            format!("Process '{trimmed_expected}' (PID {pid}) is no longer running."),
        );
        ctx.record_audit(
            AuditEntry::new(
                "processes",
                action,
                format!("{trimmed_expected} (PID {pid})"),
                false,
                AuditOutcome::Failed,
            )
            .with_error_code(err.code),
        );
        return Err(err);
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
        self_pid,
    ) {
        ctx.record_audit(
            AuditEntry::new(
                "processes",
                action,
                format!("{} (PID {pid})", root_proc.name),
                false,
                AuditOutcome::Failed,
            )
            .with_error_code(err.code),
        );
        return Err(err);
    }

    let node_specs: Vec<(u32, Option<u32>, &str)> = raw_processes
        .iter()
        .map(|p| (p.pid, p.parent_pid, p.name.as_str()))
        .collect();
    let effective_parents = build_effective_parents(&node_specs);
    let candidate_pids = collect_subtree_pids(&effective_parents, pid);

    apply_group_tame(
        platform,
        tame_ledger,
        ctx,
        self_pid,
        &raw_processes,
        &self_descendants,
        &root_proc.name,
        Some(pid),
        &candidate_pids,
        tamed,
    )
}

pub(crate) fn tame_processes_by_name_impl(
    platform: &dyn ProcessesPlatform,
    tame_ledger: &TameLedger,
    ctx: &ModuleContext,
    self_pid: u32,
    query: &str,
    tamed: bool,
) -> Result<TameResult, AppError> {
    let action = audit_action(tamed);
    let raw_batch = platform.list_processes()?;
    let raw_processes = raw_batch.processes;
    let (target_name, root_pids) = match resolve_name_match_roots(&raw_processes, query) {
        Ok(found) => found,
        Err(err) => {
            ctx.record_audit(
                AuditEntry::new(
                    "processes",
                    action,
                    query.trim().to_string(),
                    false,
                    AuditOutcome::Failed,
                )
                .with_error_code(err.code),
            );
            return Err(err);
        }
    };

    let self_descendants = compute_self_descendants(&raw_processes, self_pid);
    let node_specs: Vec<(u32, Option<u32>, &str)> = raw_processes
        .iter()
        .map(|p| (p.pid, p.parent_pid, p.name.as_str()))
        .collect();
    let effective_parents = build_effective_parents(&node_specs);

    let mut unique_pids = BTreeSet::new();
    for root_pid in root_pids {
        for sub_pid in collect_subtree_pids(&effective_parents, root_pid) {
            unique_pids.insert(sub_pid);
        }
    }
    let candidate_pids: Vec<u32> = unique_pids.into_iter().collect();

    apply_group_tame(
        platform,
        tame_ledger,
        ctx,
        self_pid,
        &raw_processes,
        &self_descendants,
        &target_name,
        None,
        &candidate_pids,
        tamed,
    )
}

#[allow(
    clippy::too_many_arguments,
    reason = "Single-PID tame helper sharing ProcessesModule context"
)]
fn apply_single_tame(
    platform: &dyn ProcessesPlatform,
    tame_ledger: &TameLedger,
    ctx: &ModuleContext,
    self_pid: u32,
    pid: u32,
    trimmed_expected: &str,
    expected_creation_time: Option<&str>,
    tamed: bool,
) -> Result<TameResult, AppError> {
    let action = audit_action(tamed);
    let mut observed_name: Option<String> = None;

    if tamed {
        let outcome = platform.tame_process_verified(pid, &mut |identity| {
            observed_name = Some(identity.name.clone());
            validate_mutation_target(identity, trimmed_expected, expected_creation_time, self_pid)
        });
        match outcome {
            Ok(applied) => {
                let pinned_ct = applied
                    .creation_time
                    .as_deref()
                    .or(expected_creation_time)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string);
                tame_ledger.record_tamed(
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
                if let Some(creation_time) = pinned_ct {
                    entry = entry.with_undo_action(UndoAction::UntameProcesses {
                        target_name: applied.process_name.clone(),
                        targets: vec![PinnedProcessTarget {
                            pid,
                            process_name: applied.process_name.clone(),
                            creation_time,
                        }],
                    });
                }
                ctx.record_audit(entry);
                Ok(TameResult {
                    target_name: applied.process_name,
                    tamed: true,
                    applied_count: 1,
                    skipped_protected_count: 0,
                    skipped_access_denied_count: 0,
                    skipped_already_in_state_count: 0,
                    failed_count: 0,
                })
            }
            Err(err) => {
                let target_name = observed_name.unwrap_or_else(|| trimmed_expected.to_string());
                ctx.record_audit(
                    AuditEntry::new(
                        "processes",
                        action,
                        format!("{target_name} (PID {pid})"),
                        false,
                        AuditOutcome::Failed,
                    )
                    .with_error_code(err.code),
                );
                Err(err)
            }
        }
    } else {
        // Peek existing record after pinning the handle so failed untames never lose
        // restore metadata and `expected_creation_time == None` still resolves TameLedger
        // via the pinned process's OS creation time.
        let outcome = platform.untame_process_verified(pid, &mut |identity| {
            observed_name = Some(identity.name.clone());
            validate_mutation_target(identity, trimmed_expected, expected_creation_time, self_pid)?;
            let saved_record = tame_ledger.peek(
                pid,
                identity.creation_time.as_deref().or(expected_creation_time),
            );
            Ok(restore_spec_from_record(saved_record.as_ref()))
        });
        match outcome {
            Ok(untamed) => {
                let _ = tame_ledger.take_for_untame(
                    pid,
                    untamed.creation_time.as_deref().or(expected_creation_time),
                );
                let target = format!("{} (PID {pid})", untamed.process_name);
                ctx.record_audit(AuditEntry::new(
                    "processes",
                    action,
                    target,
                    false,
                    AuditOutcome::Success,
                ));
                Ok(TameResult {
                    target_name: untamed.process_name,
                    tamed: false,
                    applied_count: 1,
                    skipped_protected_count: 0,
                    skipped_access_denied_count: 0,
                    skipped_already_in_state_count: 0,
                    failed_count: 0,
                })
            }
            Err(err) => {
                let target_name = observed_name.unwrap_or_else(|| trimmed_expected.to_string());
                ctx.record_audit(
                    AuditEntry::new(
                        "processes",
                        action,
                        format!("{target_name} (PID {pid})"),
                        false,
                        AuditOutcome::Failed,
                    )
                    .with_error_code(err.code),
                );
                Err(err)
            }
        }
    }
}

#[allow(
    clippy::too_many_arguments,
    reason = "Group/subtree tame loop sharing snapshot context"
)]
fn apply_group_tame(
    platform: &dyn ProcessesPlatform,
    tame_ledger: &TameLedger,
    ctx: &ModuleContext,
    self_pid: u32,
    raw_processes: &[RawProcessInfo],
    self_descendants: &HashSet<u32>,
    target_name: &str,
    root_pid: Option<u32>,
    candidate_pids: &[u32],
    tamed: bool,
) -> Result<TameResult, AppError> {
    let action = audit_action(tamed);
    let by_pid: HashMap<u32, &RawProcessInfo> = raw_processes.iter().map(|p| (p.pid, p)).collect();

    let mut applied_count: u32 = 0;
    let mut applied_targets: Vec<PinnedProcessTarget> = Vec::new();
    let mut skipped_protected_count: u32 = 0;
    let mut skipped_access_denied_count: u32 = 0;
    let mut skipped_already_in_state_count: u32 = 0;
    let mut failed_count: u32 = 0;

    for &candidate_pid in candidate_pids {
        let Some(&proc) = by_pid.get(&candidate_pid) else {
            continue;
        };
        let assessment = assess_protection(
            proc.pid,
            &proc.name,
            proc.exe_path.as_deref(),
            self_pid,
            self_descendants.contains(&proc.pid),
        );
        if assessment.protected {
            skipped_protected_count = skipped_protected_count.saturating_add(1);
            continue;
        }
        if proc.access_limited {
            skipped_access_denied_count = skipped_access_denied_count.saturating_add(1);
            continue;
        }

        let is_tracked_tamed = tame_ledger.is_tamed(proc.pid, proc.creation_time.as_deref());
        if tamed {
            if is_tracked_tamed {
                skipped_already_in_state_count = skipped_already_in_state_count.saturating_add(1);
                continue;
            }
            let outcome = platform.tame_process_verified(proc.pid, &mut |identity| {
                validate_mutation_target(
                    identity,
                    &proc.name,
                    proc.creation_time.as_deref(),
                    self_pid,
                )
            });
            match outcome {
                Ok(applied) => {
                    let pinned_ct = applied
                        .creation_time
                        .as_deref()
                        .or(proc.creation_time.as_deref())
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string);
                    tame_ledger.record_tamed(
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
                    applied_count = applied_count.saturating_add(1);
                }
                Err(err) => match err.code {
                    ErrorCode::ProtectedProcess => {
                        skipped_protected_count = skipped_protected_count.saturating_add(1);
                    }
                    ErrorCode::PermissionDenied => {
                        skipped_access_denied_count = skipped_access_denied_count.saturating_add(1);
                    }
                    ErrorCode::ProcessNotFound => {
                        // Exited mid-loop; ignore cleanly without failing the group.
                    }
                    _ => {
                        failed_count = failed_count.saturating_add(1);
                    }
                },
            }
        } else {
            // Untame eligible processes: either tracked in TameLedger or externally at Idle priority.
            if !is_tracked_tamed && proc.priority != Some(ProcessPriority::Idle) {
                skipped_already_in_state_count = skipped_already_in_state_count.saturating_add(1);
                continue;
            }
            let outcome = platform.untame_process_verified(proc.pid, &mut |identity| {
                validate_mutation_target(
                    identity,
                    &proc.name,
                    proc.creation_time.as_deref(),
                    self_pid,
                )?;
                let saved_record = tame_ledger.peek(
                    proc.pid,
                    identity
                        .creation_time
                        .as_deref()
                        .or(proc.creation_time.as_deref()),
                );
                Ok(restore_spec_from_record(saved_record.as_ref()))
            });
            match outcome {
                Ok(untamed) => {
                    let _ = tame_ledger.take_for_untame(
                        proc.pid,
                        untamed
                            .creation_time
                            .as_deref()
                            .or(proc.creation_time.as_deref()),
                    );
                    applied_count = applied_count.saturating_add(1);
                }
                Err(err) => match err.code {
                    ErrorCode::ProtectedProcess => {
                        skipped_protected_count = skipped_protected_count.saturating_add(1);
                    }
                    ErrorCode::PermissionDenied => {
                        skipped_access_denied_count = skipped_access_denied_count.saturating_add(1);
                    }
                    ErrorCode::ProcessNotFound => {
                        // Exited mid-loop; ignore cleanly without failing the group.
                    }
                    _ => {
                        failed_count = failed_count.saturating_add(1);
                    }
                },
            }
        }
    }

    let total_candidates = u32::try_from(candidate_pids.len()).unwrap_or(u32::MAX);
    let target_label = match root_pid {
        Some(pid) => {
            format!("{target_name} (PID {pid}, {applied_count}/{total_candidates} processes)")
        }
        None => format!("{target_name} ({applied_count}/{total_candidates} processes)"),
    };

    if applied_count == 0 && skipped_already_in_state_count == 0 {
        let err = if skipped_access_denied_count > 0 {
            AppError::permission(format!(
                "Access denied for all eligible '{target_name}' processes. They may require administrator privileges."
            ))
        } else if skipped_protected_count > 0 {
            AppError::new(
                ErrorCode::ProtectedProcess,
                ErrorCategory::Permission,
                format!("Refused to modify protected process group '{target_name}'."),
                true,
            )
        } else if failed_count > 0 {
            AppError::internal(
                ErrorCode::Internal,
                format!("Failed to update Efficiency mode for '{target_name}'."),
            )
        } else {
            AppError::user(
                ErrorCode::ProcessNotFound,
                format!("No running processes remain for '{target_name}'."),
            )
        };
        ctx.record_audit(
            AuditEntry::new(
                "processes",
                action,
                target_label,
                false,
                AuditOutcome::Failed,
            )
            .with_error_code(err.code),
        );
        return Err(err);
    }

    let mut entry = AuditEntry::new(
        "processes",
        action,
        target_label,
        false,
        AuditOutcome::Success,
    );
    if tamed && applied_count > 0 {
        entry = entry.with_undo_hint(format!("Untame {target_name} group"));
        if !applied_targets.is_empty() {
            entry = entry.with_undo_action(UndoAction::UntameProcesses {
                target_name: target_name.to_string(),
                targets: applied_targets,
            });
        }
    }
    ctx.record_audit(entry);

    Ok(TameResult {
        target_name: target_name.to_string(),
        tamed,
        applied_count,
        skipped_protected_count,
        skipped_access_denied_count,
        skipped_already_in_state_count,
        failed_count,
    })
}

pub(crate) fn untame_pinned_targets_for_undo_impl(
    platform: &dyn ProcessesPlatform,
    tame_ledger: &TameLedger,
    self_pid: u32,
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
    let mut applied_count: u32 = 0;
    let mut skipped_protected_count: u32 = 0;
    let mut skipped_access_denied_count: u32 = 0;
    let mut failed_count: u32 = 0;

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
            failed_count = failed_count.saturating_add(1);
            continue;
        }
        if let Err(err) = check_static_mutation_guards(target.pid, trimmed_name, self_pid) {
            if single_target {
                return Err(err);
            }
            if err.code == ErrorCode::ProtectedProcess {
                skipped_protected_count = skipped_protected_count.saturating_add(1);
            } else {
                failed_count = failed_count.saturating_add(1);
            }
            continue;
        }

        let outcome = platform.untame_process_verified(target.pid, &mut |identity| {
            validate_mutation_target(identity, trimmed_name, Some(trimmed_ct), self_pid)?;
            let saved_record = tame_ledger.peek(
                target.pid,
                identity.creation_time.as_deref().or(Some(trimmed_ct)),
            );
            Ok(restore_spec_from_record(saved_record.as_ref()))
        });

        match outcome {
            Ok(untamed) => {
                let _ = tame_ledger.take_for_untame(
                    target.pid,
                    untamed.creation_time.as_deref().or(Some(trimmed_ct)),
                );
                applied_count = applied_count.saturating_add(1);
            }
            Err(err) => {
                if single_target {
                    return Err(err);
                }
                match err.code {
                    ErrorCode::ProtectedProcess => {
                        skipped_protected_count = skipped_protected_count.saturating_add(1);
                    }
                    ErrorCode::PermissionDenied => {
                        skipped_access_denied_count = skipped_access_denied_count.saturating_add(1);
                    }
                    ErrorCode::ProcessNotFound => {
                        // Exited or PID reused; continue untaming remaining valid targets.
                    }
                    _ => {
                        failed_count = failed_count.saturating_add(1);
                    }
                }
            }
        }
    }

    if applied_count == 0 {
        return Err(if skipped_access_denied_count > 0 {
            AppError::permission(format!(
                "Access denied while restoring Efficiency mode for '{target_name}'."
            ))
        } else if skipped_protected_count > 0 {
            AppError::new(
                ErrorCode::ProtectedProcess,
                ErrorCategory::Permission,
                format!("Refused to modify protected process group '{target_name}'."),
                true,
            )
        } else if failed_count > 0 {
            AppError::internal(
                ErrorCode::Internal,
                format!("Failed to restore Efficiency mode for '{target_name}'."),
            )
        } else {
            AppError::user(
                ErrorCode::ProcessNotFound,
                format!(
                    "None of the original '{target_name}' processes are still running to restore."
                ),
            )
        });
    }

    Ok(TameResult {
        target_name: target_name.to_string(),
        tamed: false,
        applied_count,
        skipped_protected_count,
        skipped_access_denied_count,
        skipped_already_in_state_count: 0,
        failed_count,
    })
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
