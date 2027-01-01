use std::cmp::Ordering;
use std::collections::hash_map::Entry;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, RwLock};

use jiff::Timestamp;

use crate::core::audit::{AuditEntry, AuditOutcome, PinnedProcessTarget, UndoAction};
use crate::core::error::{AppError, ErrorCode};
use crate::core::module::{Module, ModuleContext, ModuleHealth, ModuleId, ModuleLifecycle};
use crate::core::platform::cpu_tracker::ProcessCacheKey;
use crate::core::platform::processes::{
    PinnedProcessIdentity, ProcessesPlatform, RawPortBinding, RawProcessBatch, RawProcessInfo,
    Win32ProcessesPlatform,
};

pub mod guard;
pub mod locks;
pub mod tame;
pub mod types;

use crate::modules::processes::guard::{
    assess_protection, check_static_mutation_guards, compute_self_descendants, creation_time_lte,
    validate_mutation_target,
};
use crate::modules::processes::locks::{
    collect_lock_candidates, dedup_raw_lock_holders, sort_file_lock_holders,
};
use crate::modules::processes::tame::{
    TameContext, TameLedger, set_process_tamed_impl, tame_processes_by_name_impl,
    untame_pinned_targets_for_undo_impl,
};
use crate::modules::processes::types::{
    FileLockHolder, FileLockReport, PortBinding, ProcessInfo, ProcessPriority, ProcessesSnapshot,
    TameResult, TerminateResult,
};

const MAX_ANCESTOR_WALK_DEPTH: usize = 6;
const MAX_ICON_BATCH_SIZE: usize = 64;

/// Verifies that the currently inspected PID owner matches the Restart Manager lock holder's
/// `ProcessStartTime` (both are 100ns Win32 `FILETIME` counts from `GetProcessTimes`).
///
/// Returns `false` when both timestamps are present and disagree, indicating that the original
/// lock holder exited and Windows recycled its PID to an unrelated process.
fn owner_matches_rm_start_time(
    owner_creation_time: Option<&str>,
    rm_process_start_time: Option<u64>,
) -> bool {
    let (Some(owner_ct), Some(rm_start)) = (
        owner_creation_time.map(str::trim).filter(|s| !s.is_empty()),
        rm_process_start_time,
    ) else {
        return true;
    };
    match owner_ct.parse::<u64>() {
        Ok(owner_start) => owner_start == rm_start,
        Err(_) => owner_ct == rm_start.to_string(),
    }
}

pub struct ProcessesModule {
    lifecycle: ModuleLifecycle,
    snapshot_gate: RwLock<()>,
    platform: Arc<dyn ProcessesPlatform>,
    tame_ledger: TameLedger,
    self_pid: u32,
}

impl ProcessesModule {
    pub fn new() -> Self {
        Self::with_platform(Arc::new(Win32ProcessesPlatform::new()), std::process::id())
    }

    pub fn with_platform(platform: Arc<dyn ProcessesPlatform>, self_pid: u32) -> Self {
        Self {
            lifecycle: ModuleLifecycle::new(),
            snapshot_gate: RwLock::new(()),
            platform,
            tame_ledger: TameLedger::new(),
            self_pid,
        }
    }

    pub fn snapshot(&self) -> Result<ProcessesSnapshot, AppError> {
        let _gate = self
            .snapshot_gate
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        self.lifecycle.ensure_active("Processes")?;

        let raw_batch = self.platform.list_processes()?;
        let raw_ports = self.platform.list_port_bindings()?;

        let live_keys: HashSet<ProcessCacheKey> = raw_batch
            .processes
            .iter()
            .filter_map(|p| {
                let ct = p.creation_time.as_deref()?.trim().parse::<u64>().ok()?;
                Some(ProcessCacheKey {
                    pid: p.pid,
                    creation_time: ct,
                })
            })
            .collect();
        self.tame_ledger.prune(&live_keys);

        Ok(build_snapshot(
            raw_batch,
            raw_ports,
            &self.platform.list_app_window_pids(),
            self.self_pid,
            &self.tame_ledger,
        ))
    }

    pub fn find_port_bindings(&self, port: u16) -> Result<Vec<PortBinding>, AppError> {
        let _gate = self
            .snapshot_gate
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        self.lifecycle.ensure_active("Processes")?;
        if port == 0 {
            return Err(AppError::user(
                ErrorCode::InvalidInput,
                "Port number must be between 1 and 65535.",
            ));
        }

        let matching_raw: Vec<RawPortBinding> = self
            .platform
            .list_port_bindings()?
            .into_iter()
            .filter(|binding| binding.local_port == port)
            .collect();

        let mut inspected_cache: HashMap<u32, Option<RawProcessInfo>> = HashMap::new();
        let mut bindings = Vec::with_capacity(matching_raw.len());

        for binding in matching_raw {
            if let Entry::Vacant(entry) = inspected_cache.entry(binding.pid) {
                let inspected = self.platform.inspect_process(binding.pid)?;
                entry.insert(inspected);
            }

            let is_descendant =
                self.is_self_descendant_via_inspect(binding.pid, &mut inspected_cache);
            let owner = inspected_cache.get(&binding.pid).and_then(Option::as_ref);
            bindings.push(build_port_binding(
                binding,
                owner,
                self.self_pid,
                is_descendant,
            ));
        }

        sort_and_dedup_ports(&mut bindings);
        Ok(bindings)
    }

    pub fn terminate_process(
        &self,
        pid: u32,
        expected_name: &str,
        expected_creation_time: Option<&str>,
    ) -> Result<TerminateResult, AppError> {
        let process_name = self.end_process(
            "process.terminate",
            pid,
            expected_name,
            expected_creation_time,
            |validator| {
                let name = self.platform.terminate_process_verified(pid, validator)?;
                self.tame_ledger.remove_pid(pid);
                Ok(name)
            },
        )?;
        Ok(TerminateResult { pid, process_name })
    }

    /// Asks the windows of a process to close, as if the user had closed them. The app decides
    /// what happens next, and Caliber never follows up with a termination by itself.
    pub fn close_process(
        &self,
        pid: u32,
        expected_name: &str,
        expected_creation_time: Option<&str>,
    ) -> Result<(), AppError> {
        self.end_process(
            "process.close",
            pid,
            expected_name,
            expected_creation_time,
            |validator| self.platform.request_close_verified(pid, validator),
        )
        .map(|_| ())
    }

    pub fn is_process_running(
        &self,
        pid: u32,
        expected_creation_time: Option<&str>,
    ) -> Result<bool, AppError> {
        self.lifecycle.ensure_active("Processes")?;
        self.platform
            .is_process_running(pid, expected_creation_time)
    }

    /// Runs `apply` on the process that is still the one the user picked, audits the outcome,
    /// and returns the verified process name.
    fn end_process(
        &self,
        action: &'static str,
        pid: u32,
        expected_name: &str,
        expected_creation_time: Option<&str>,
        apply: impl FnOnce(
            &mut dyn FnMut(&PinnedProcessIdentity) -> Result<(), AppError>,
        ) -> Result<String, AppError>,
    ) -> Result<String, AppError> {
        let trimmed_expected = expected_name.trim();
        let (ctx, observed_name, outcome) = {
            let _gate = self
                .snapshot_gate
                .read()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let ctx = self.lifecycle.ensure_active("Processes")?;

            if let Err(err) = check_static_mutation_guards(pid, trimmed_expected, self.self_pid) {
                drop(_gate);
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

            let mut observed_name: Option<String> = None;
            let outcome = apply(&mut |identity| {
                observed_name = Some(identity.name.clone());
                validate_mutation_target(
                    identity,
                    trimmed_expected,
                    expected_creation_time,
                    self.self_pid,
                )
            });
            (ctx, observed_name, outcome)
        };

        match outcome {
            Ok(actual_name) => {
                ctx.record_audit(AuditEntry::new(
                    "processes",
                    action,
                    format!("{actual_name} (PID {pid})"),
                    false,
                    AuditOutcome::Success,
                ));
                Ok(actual_name)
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

    pub fn set_process_priority(
        &self,
        pid: u32,
        expected_name: &str,
        expected_creation_time: Option<&str>,
        priority: ProcessPriority,
    ) -> Result<(), AppError> {
        let trimmed_expected = expected_name.trim();
        let (ctx, observed_name, observed_creation_time, outcome) = {
            let _gate = self
                .snapshot_gate
                .read()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let ctx = self.lifecycle.ensure_active("Processes")?;

            if let Err(err) = check_static_mutation_guards(pid, trimmed_expected, self.self_pid) {
                drop(_gate);
                let target = if trimmed_expected.is_empty() {
                    format!("PID {pid} -> {}", priority.display_label())
                } else {
                    format!(
                        "{trimmed_expected} (PID {pid}) -> {}",
                        priority.display_label()
                    )
                };
                ctx.record_audit(
                    AuditEntry::new(
                        "processes",
                        "process.priority",
                        target,
                        false,
                        AuditOutcome::Failed,
                    )
                    .with_error_code(err.code),
                );
                return Err(err);
            }

            let mut observed_name: Option<String> = None;
            let mut observed_creation_time: Option<String> = None;
            let outcome =
                self.platform
                    .set_process_priority_verified(pid, priority, &mut |identity| {
                        observed_name = Some(identity.name.clone());
                        observed_creation_time = identity.creation_time.clone();
                        validate_mutation_target(
                            identity,
                            trimmed_expected,
                            expected_creation_time,
                            self.self_pid,
                        )
                    });
            (ctx, observed_name, observed_creation_time, outcome)
        };

        match outcome {
            Ok((actual_name, previous_priority)) => {
                let prev_label = previous_priority
                    .unwrap_or(ProcessPriority::Normal)
                    .display_label();
                let mut entry = AuditEntry::new(
                    "processes",
                    "process.priority",
                    format!("{actual_name} (PID {pid}) -> {}", priority.display_label()),
                    false,
                    AuditOutcome::Success,
                )
                .with_undo_hint(format!("Set PID {pid} priority back to {prev_label}"));

                let pinned_ct = observed_creation_time
                    .as_deref()
                    .or(expected_creation_time)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string);
                if let (Some(prev), Some(creation_time)) = (previous_priority, pinned_ct)
                    && prev != priority
                {
                    entry = entry.with_undo_action(UndoAction::SetProcessPriority {
                        pid,
                        process_name: actual_name,
                        creation_time,
                        priority: prev,
                    });
                }
                ctx.record_audit(entry);
                Ok(())
            }
            Err(err) => {
                let target_name = observed_name.unwrap_or_else(|| trimmed_expected.to_string());
                ctx.record_audit(
                    AuditEntry::new(
                        "processes",
                        "process.priority",
                        format!("{target_name} (PID {pid}) -> {}", priority.display_label()),
                        false,
                        AuditOutcome::Failed,
                    )
                    .with_error_code(err.code),
                );
                Err(err)
            }
        }
    }

    pub fn restore_process_priority_for_undo(
        &self,
        pid: u32,
        expected_name: &str,
        expected_creation_time: &str,
        priority: ProcessPriority,
    ) -> Result<String, AppError> {
        let trimmed_expected = expected_name.trim();
        let trimmed_ct = expected_creation_time.trim();
        if trimmed_ct.is_empty() {
            return Err(AppError::user(
                ErrorCode::InvalidInput,
                "Process start timestamp is required to safely verify identity before undo.",
            ));
        }

        let _gate = self
            .snapshot_gate
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let _ctx = self.lifecycle.ensure_active("Processes")?;
        check_static_mutation_guards(pid, trimmed_expected, self.self_pid)?;

        let (actual_name, _) =
            self.platform
                .set_process_priority_verified(pid, priority, &mut |identity| {
                    validate_mutation_target(
                        identity,
                        trimmed_expected,
                        Some(trimmed_ct),
                        self.self_pid,
                    )
                })?;
        Ok(actual_name)
    }

    pub fn reveal_process_folder(&self, pid: u32) -> Result<String, AppError> {
        let _gate = self
            .snapshot_gate
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        self.lifecycle.ensure_active("Processes")?;

        let target_proc = self.platform.inspect_process(pid)?.ok_or_else(|| {
            AppError::user(
                ErrorCode::ProcessNotFound,
                format!("Process (PID {pid}) is no longer running."),
            )
        })?;
        let exe_path = target_proc.exe_path.ok_or_else(|| {
            AppError::permission(format!(
                "Executable path for '{}' (PID {pid}) is unavailable under Standard User privileges.",
                target_proc.name
            ))
        })?;

        self.platform
            .reveal_path_in_explorer(Path::new(&exe_path))?;
        Ok(exe_path)
    }

    fn tame_context(&self) -> TameContext<'_> {
        TameContext {
            platform: self.platform.as_ref(),
            ledger: &self.tame_ledger,
            self_pid: self.self_pid,
        }
    }

    pub fn set_process_tamed(
        &self,
        pid: u32,
        expected_name: &str,
        expected_creation_time: Option<&str>,
        tamed: bool,
        include_children: bool,
    ) -> Result<TameResult, AppError> {
        let (result, _) = self.set_process_tamed_with_targets(
            pid,
            expected_name,
            expected_creation_time,
            tamed,
            include_children,
        )?;
        Ok(result)
    }

    pub fn set_process_tamed_with_targets(
        &self,
        pid: u32,
        expected_name: &str,
        expected_creation_time: Option<&str>,
        tamed: bool,
        include_children: bool,
    ) -> Result<(TameResult, Vec<PinnedProcessTarget>), AppError> {
        let (ctx, execution) = {
            let _gate = self
                .snapshot_gate
                .read()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let ctx = self.lifecycle.ensure_active("Processes")?;
            let execution = set_process_tamed_impl(
                &self.tame_context(),
                pid,
                expected_name,
                expected_creation_time,
                tamed,
                include_children,
            );
            (ctx, execution)
        };

        if let Some(entry) = execution.audit_entry {
            ctx.record_audit(entry);
        }
        execution
            .result
            .map(|result| (result, execution.affected_targets))
    }

    pub fn tame_processes_by_name(&self, query: &str, tamed: bool) -> Result<TameResult, AppError> {
        let (result, _) = self.tame_processes_by_name_with_targets(query, tamed)?;
        Ok(result)
    }

    pub fn tame_processes_by_name_with_targets(
        &self,
        query: &str,
        tamed: bool,
    ) -> Result<(TameResult, Vec<PinnedProcessTarget>), AppError> {
        let (ctx, execution) = {
            let _gate = self
                .snapshot_gate
                .read()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let ctx = self.lifecycle.ensure_active("Processes")?;
            let execution = tame_processes_by_name_impl(&self.tame_context(), query, tamed);
            (ctx, execution)
        };

        if let Some(entry) = execution.audit_entry {
            ctx.record_audit(entry);
        }
        execution
            .result
            .map(|result| (result, execution.affected_targets))
    }

    pub fn tame_processes_by_name_for_session(
        &self,
        query: &str,
    ) -> Result<(TameResult, Vec<PinnedProcessTarget>), AppError> {
        let execution = {
            let _gate = self
                .snapshot_gate
                .read()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let _ctx = self.lifecycle.ensure_active("Processes")?;
            tame_processes_by_name_impl(&self.tame_context(), query, true)
        };

        execution
            .result
            .map(|result| (result, execution.affected_targets))
    }

    pub fn filter_living_pinned_targets(
        &self,
        targets: &[PinnedProcessTarget],
    ) -> Result<Vec<PinnedProcessTarget>, AppError> {
        let _gate = self
            .snapshot_gate
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let _ctx = self.lifecycle.ensure_active("Processes")?;

        let mut living = Vec::new();
        for target in targets {
            let expected_ct = target.creation_time.trim();
            if expected_ct.is_empty() {
                continue;
            }
            if let Some(proc) = self.platform.inspect_process(target.pid)?
                && proc.creation_time.as_deref().map(str::trim) == Some(expected_ct)
            {
                living.push(target.clone());
            }
        }
        Ok(living)
    }

    pub fn untame_pinned_targets_for_undo(
        &self,
        target_name: &str,
        targets: &[PinnedProcessTarget],
    ) -> Result<TameResult, AppError> {
        let _gate = self
            .snapshot_gate
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let _ctx = self.lifecycle.ensure_active("Processes")?;

        untame_pinned_targets_for_undo_impl(&self.tame_context(), target_name, targets)
    }

    pub fn inspect_file_locks(&self, paths: Vec<String>) -> Result<FileLockReport, AppError> {
        let _gate = self
            .snapshot_gate
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        self.lifecycle.ensure_active("Processes")?;

        let plan = collect_lock_candidates(&paths)?;
        let raw_holders = if plan.selected_files.is_empty() {
            Vec::new()
        } else {
            self.platform.query_file_locks(&plan.selected_files)?
        };
        let unique_holders = dedup_raw_lock_holders(raw_holders);

        let app_window_pids = if unique_holders.is_empty() {
            HashSet::new()
        } else {
            self.platform.list_app_window_pids()
        };
        let mut inspected_cache: HashMap<u32, Option<RawProcessInfo>> = HashMap::new();
        let mut holders = Vec::with_capacity(unique_holders.len());

        for raw_holder in unique_holders {
            if let Entry::Vacant(entry) = inspected_cache.entry(raw_holder.pid) {
                let inspected = self.platform.inspect_process(raw_holder.pid)?;
                entry.insert(inspected);
            }

            let owner = inspected_cache
                .get(&raw_holder.pid)
                .and_then(Option::as_ref);
            let owner_creation_time = owner
                .and_then(|p| p.creation_time.as_deref())
                .map(str::trim)
                .filter(|s| !s.is_empty());
            if !owner_matches_rm_start_time(owner_creation_time, raw_holder.process_start_time) {
                tracing::debug!(
                    pid = raw_holder.pid,
                    rm_start_time = raw_holder.process_start_time,
                    owner_creation_time,
                    "Skipping stale file lock holder whose PID was reused"
                );
                continue;
            }

            let process_name = owner
                .map(|p| p.name.clone())
                .filter(|name| !name.trim().is_empty())
                .or_else(|| {
                    (!raw_holder.app_name.trim().is_empty()).then(|| raw_holder.app_name.clone())
                })
                .unwrap_or_else(|| format!("PID {}", raw_holder.pid));
            let display_name = if !raw_holder.app_name.trim().is_empty()
                && !raw_holder
                    .app_name
                    .trim()
                    .eq_ignore_ascii_case(process_name.trim())
            {
                raw_holder.app_name.clone()
            } else {
                process_name.clone()
            };

            let exe_path = owner.and_then(|p| p.exe_path.clone());
            let command_line = owner.and_then(|p| p.command_line.clone());
            let creation_time = owner_creation_time
                .map(str::to_string)
                .or_else(|| raw_holder.process_start_time.map(|v| v.to_string()));
            let access_limited = owner.map(|p| p.access_limited).unwrap_or(true);
            let is_descendant =
                self.is_self_descendant_via_inspect(raw_holder.pid, &mut inspected_cache);
            let assessment = assess_protection(
                raw_holder.pid,
                &process_name,
                exe_path.as_deref(),
                self.self_pid,
                is_descendant,
            );
            let tamed = self
                .tame_ledger
                .is_tamed(raw_holder.pid, creation_time.as_deref());

            holders.push(FileLockHolder {
                pid: raw_holder.pid,
                process_name,
                display_name,
                exe_path,
                command_line,
                creation_time,
                app_type: raw_holder.app_type,
                service_name: raw_holder.service_short_name,
                protected: assessment.protected,
                protected_reason: assessment.reason,
                access_limited,
                has_window: app_window_pids.contains(&raw_holder.pid),
                tamed,
            });
        }

        sort_file_lock_holders(&mut holders);

        Ok(FileLockReport {
            queried_paths: plan.queried_paths,
            registered_file_count: u32::try_from(plan.selected_files.len()).unwrap_or(u32::MAX),
            discovered_file_count: plan.discovered_file_count,
            truncated: plan.truncated,
            reparse_skipped_count: plan.reparse_skipped_count,
            missing_paths: plan.missing_paths,
            has_directory_input: plan.has_directory_input,
            holders,
            captured_at: Timestamp::now().to_string(),
        })
    }

    pub fn pick_lock_target_path(
        &self,
        pick_folder: bool,
        parent_hwnd: Option<isize>,
    ) -> Result<Option<String>, AppError> {
        // Deliberately does NOT hold `snapshot_gate` across the modal Windows dialog so
        // disabling the module cannot deadlock while the OS file picker is open.
        self.lifecycle.ensure_active("Processes")?;
        self.platform
            .pick_lock_target_path(pick_folder, parent_hwnd)
    }

    pub fn get_process_icons(
        &self,
        exe_paths: Vec<String>,
    ) -> Result<HashMap<String, Option<String>>, AppError> {
        let _gate = self
            .snapshot_gate
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        self.lifecycle.ensure_active("Processes")?;

        let mut results = HashMap::with_capacity(exe_paths.len().min(MAX_ICON_BATCH_SIZE));
        let mut resolved_by_key: HashMap<String, Option<String>> = HashMap::new();

        for raw_path in exe_paths {
            let trimmed = raw_path.trim();
            if trimmed.is_empty() || results.contains_key(&raw_path) {
                continue;
            }
            let dedup_key = trimmed.replace('/', "\\").to_ascii_lowercase();
            let icon = if let Some(existing) = resolved_by_key.get(&dedup_key) {
                existing.clone()
            } else {
                if resolved_by_key.len() >= MAX_ICON_BATCH_SIZE {
                    continue;
                }
                let fetched = self.platform.extract_exe_icon(trimmed);
                resolved_by_key.insert(dedup_key, fetched.clone());
                fetched
            };
            results.insert(raw_path, icon);
        }

        Ok(results)
    }

    fn is_self_descendant_via_inspect(
        &self,
        pid: u32,
        cache: &mut HashMap<u32, Option<RawProcessInfo>>,
    ) -> bool {
        if pid == 0 || pid == 4 || pid == self.self_pid {
            return false;
        }

        let mut visited = [0_u32; MAX_ANCESTOR_WALK_DEPTH + 1];
        visited[0] = pid;

        let mut current_pid = pid;
        for visited_len in 1..=MAX_ANCESTOR_WALK_DEPTH {
            let (parent_pid, child_ct) = match cache.get(&current_pid).and_then(Option::as_ref) {
                Some(info) => (info.parent_pid, info.creation_time.clone()),
                None => return false,
            };

            let Some(next_pid) = parent_pid else {
                return false;
            };
            if next_pid == 0 {
                return false;
            }
            if next_pid == self.self_pid {
                if let Entry::Vacant(entry) = cache.entry(self.self_pid)
                    && let Ok(inspected) = self.platform.inspect_process(self.self_pid)
                {
                    entry.insert(inspected);
                }
                let self_ct = cache
                    .get(&self.self_pid)
                    .and_then(Option::as_ref)
                    .and_then(|p| p.creation_time.as_deref());
                return creation_time_lte(self_ct, child_ct.as_deref());
            }
            if visited[..visited_len].contains(&next_pid) {
                return false;
            }
            visited[visited_len] = next_pid;

            if let Entry::Vacant(entry) = cache.entry(next_pid) {
                match self.platform.inspect_process(next_pid) {
                    Ok(inspected) => {
                        entry.insert(inspected);
                    }
                    Err(_) => return false,
                }
            }

            let parent_ct = cache
                .get(&next_pid)
                .and_then(Option::as_ref)
                .and_then(|p| p.creation_time.as_deref());
            if !creation_time_lte(parent_ct, child_ct.as_deref()) {
                return false;
            }
            current_pid = next_pid;
        }

        false
    }
}

impl Default for ProcessesModule {
    fn default() -> Self {
        Self::new()
    }
}

impl Module for ProcessesModule {
    fn id(&self) -> ModuleId {
        ModuleId::Processes
    }

    fn start(&self, ctx: &ModuleContext) -> Result<(), AppError> {
        self.lifecycle.start(ctx);
        Ok(())
    }

    fn stop(&self) -> Result<(), AppError> {
        let _gate = self
            .snapshot_gate
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        self.lifecycle.stop();
        self.tame_ledger.clear();
        self.platform.reset_cache();
        Ok(())
    }

    fn health(&self) -> ModuleHealth {
        if self.lifecycle.is_active() {
            ModuleHealth::Running
        } else {
            ModuleHealth::Disabled
        }
    }
}

fn build_port_binding(
    binding: RawPortBinding,
    owner: Option<&RawProcessInfo>,
    self_pid: u32,
    is_self_descendant: bool,
) -> PortBinding {
    let process_name = owner
        .map(|p| p.name.clone())
        .unwrap_or_else(|| format!("PID {}", binding.pid));
    let exe_path = owner.and_then(|p| p.exe_path.clone());
    let creation_time = owner.and_then(|p| p.creation_time.clone());
    let access_limited = owner.map(|p| p.access_limited).unwrap_or(true);
    let assessment = assess_protection(
        binding.pid,
        &process_name,
        exe_path.as_deref(),
        self_pid,
        is_self_descendant,
    );

    PortBinding {
        protocol: binding.protocol,
        local_addr: binding.local_addr,
        local_port: binding.local_port,
        state: binding.state,
        pid: binding.pid,
        process_name,
        exe_path,
        creation_time,
        protected: assessment.protected,
        protected_reason: assessment.reason,
        access_limited,
    }
}

fn sort_and_dedup_ports(ports: &mut Vec<PortBinding>) {
    ports.sort_by(|a, b| {
        a.local_port
            .cmp(&b.local_port)
            .then_with(|| a.protocol.as_str().cmp(b.protocol.as_str()))
            .then_with(|| a.pid.cmp(&b.pid))
            .then_with(|| a.local_addr.cmp(&b.local_addr))
    });
    ports.dedup_by(|a, b| {
        a.protocol == b.protocol
            && a.local_port == b.local_port
            && a.local_addr == b.local_addr
            && a.pid == b.pid
    });
}

fn cmp_ascii_case_insensitive(a: &str, b: &str) -> Ordering {
    a.bytes()
        .map(|byte| byte.to_ascii_lowercase())
        .cmp(b.bytes().map(|byte| byte.to_ascii_lowercase()))
}

fn build_snapshot(
    raw_batch: RawProcessBatch,
    raw_ports: Vec<RawPortBinding>,
    app_window_pids: &HashSet<u32>,
    self_pid: u32,
    tame_ledger: &TameLedger,
) -> ProcessesSnapshot {
    let RawProcessBatch {
        processes: raw_processes,
        io_ready,
    } = raw_batch;
    let self_descendants = compute_self_descendants(&raw_processes, self_pid);

    let mut ports_by_pid: HashMap<u32, BTreeSet<u16>> = HashMap::new();
    for binding in &raw_ports {
        ports_by_pid
            .entry(binding.pid)
            .or_default()
            .insert(binding.local_port);
    }

    let proc_index: HashMap<u32, &RawProcessInfo> =
        raw_processes.iter().map(|proc| (proc.pid, proc)).collect();

    let mut ports: Vec<PortBinding> = raw_ports
        .into_iter()
        .map(|binding| {
            let owner = proc_index.get(&binding.pid).copied();
            let is_descendant = self_descendants.contains(&binding.pid);
            build_port_binding(binding, owner, self_pid, is_descendant)
        })
        .collect();

    sort_and_dedup_ports(&mut ports);

    let mut access_limited_count: u32 = 0;
    let mut processes: Vec<ProcessInfo> = raw_processes
        .into_iter()
        .map(|raw| {
            if raw.access_limited {
                access_limited_count = access_limited_count.saturating_add(1);
            }
            let assessment = assess_protection(
                raw.pid,
                &raw.name,
                raw.exe_path.as_deref(),
                self_pid,
                self_descendants.contains(&raw.pid),
            );
            let listening_ports = ports_by_pid
                .remove(&raw.pid)
                .map(|set| set.into_iter().collect())
                .unwrap_or_default();

            let tamed = tame_ledger.is_tamed(raw.pid, raw.creation_time.as_deref());
            ProcessInfo {
                pid: raw.pid,
                parent_pid: raw.parent_pid,
                name: raw.name,
                exe_path: raw.exe_path,
                command_line: raw.command_line,
                creation_time: raw.creation_time,
                cpu_tenths: raw.cpu_tenths,
                memory_kb: raw.memory_kb,
                io_bytes_per_sec: raw.io_bytes_per_sec,
                priority: raw.priority,
                protected: assessment.protected,
                protected_reason: assessment.reason,
                access_limited: raw.access_limited,
                has_window: app_window_pids.contains(&raw.pid),
                tamed,
                listening_ports,
            }
        })
        .collect();

    processes.sort_by(|a, b| {
        b.memory_kb
            .cmp(&a.memory_kb)
            .then_with(|| cmp_ascii_case_insensitive(&a.name, &b.name))
            .then_with(|| a.pid.cmp(&b.pid))
    });

    ProcessesSnapshot {
        processes,
        ports,
        access_limited_count,
        io_ready,
        captured_at: Timestamp::now().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use tempfile::TempDir;

    use crate::core::audit::AuditLog;
    use crate::core::event_bus::EventBus;
    use crate::core::platform::processes::{
        PinnedProcessIdentity, TameApplyOutcome, UntameOutcome, UntameRestoreSpec,
    };
    use crate::core::platform::restart_manager::RawLockHolder;
    use crate::modules::processes::types::{LockAppType, TransportProtocol};

    use super::*;

    struct MockProcessesPlatform {
        processes: Mutex<Vec<RawProcessInfo>>,
        io_ready: Mutex<bool>,
        ports: Mutex<Vec<RawPortBinding>>,
        terminated: Mutex<Vec<u32>>,
        window_pids: HashSet<u32>,
        close_requests: Mutex<Vec<u32>>,
        priorities: Mutex<Vec<(u32, ProcessPriority)>>,
        tamed_pids: Mutex<Vec<u32>>,
        untamed_calls: Mutex<Vec<(u32, UntameRestoreSpec)>>,
        fail_untame_error: Mutex<Option<AppError>>,
        missing_on_tame_pids: Mutex<HashSet<u32>>,
        lock_holders_result: Mutex<Result<Vec<RawLockHolder>, AppError>>,
        pick_result: Mutex<Result<Option<String>, AppError>>,
        on_pick_hook: Mutex<Option<Box<dyn Fn() + Send + Sync>>>,
        revealed: Mutex<Vec<PathBuf>>,
        list_processes_calls: AtomicUsize,
        icon_calls: AtomicUsize,
        reset_cache_calls: AtomicUsize,
        fail_terminate_permission: bool,
        self_pid: u32,
    }

    impl MockProcessesPlatform {
        fn sample() -> Self {
            Self {
                processes: Mutex::new(vec![
                    RawProcessInfo {
                        pid: 4,
                        parent_pid: None,
                        name: "System".to_string(),
                        exe_path: None,
                        command_line: None,
                        creation_time: None,
                        cpu_tenths: 5,
                        memory_kb: 4096,
                        io_bytes_per_sec: 0.0,
                        priority: None,
                        access_limited: true,
                    },
                    RawProcessInfo {
                        pid: 1200,
                        parent_pid: Some(4),
                        name: "node.exe".to_string(),
                        exe_path: Some(r"C:\Program Files\nodejs\node.exe".to_string()),
                        command_line: Some("node server.js".to_string()),
                        creation_time: Some("100200".to_string()),
                        cpu_tenths: 142,
                        memory_kb: 98_304,
                        io_bytes_per_sec: 2_097_152.0,
                        priority: Some(ProcessPriority::Normal),
                        access_limited: false,
                    },
                    RawProcessInfo {
                        pid: 2400,
                        parent_pid: Some(1200),
                        name: "elevated.exe".to_string(),
                        exe_path: Some(r"C:\Tools\elevated.exe".to_string()),
                        command_line: None,
                        creation_time: Some("100300".to_string()),
                        cpu_tenths: 0,
                        memory_kb: 16_384,
                        io_bytes_per_sec: 0.0,
                        priority: Some(ProcessPriority::Normal),
                        access_limited: true,
                    },
                ]),
                io_ready: Mutex::new(true),
                ports: Mutex::new(vec![
                    RawPortBinding {
                        protocol: TransportProtocol::Tcp,
                        local_addr: "127.0.0.1".to_string(),
                        local_port: 3000,
                        state: "LISTEN".to_string(),
                        pid: 1200,
                    },
                    RawPortBinding {
                        protocol: TransportProtocol::Udp,
                        local_addr: "::".to_string(),
                        local_port: 5353,
                        state: "BOUND".to_string(),
                        pid: 4,
                    },
                ]),
                terminated: Mutex::new(Vec::new()),
                window_pids: HashSet::from([1200]),
                close_requests: Mutex::new(Vec::new()),
                priorities: Mutex::new(Vec::new()),
                tamed_pids: Mutex::new(Vec::new()),
                untamed_calls: Mutex::new(Vec::new()),
                fail_untame_error: Mutex::new(None),
                missing_on_tame_pids: Mutex::new(HashSet::new()),
                lock_holders_result: Mutex::new(Ok(Vec::new())),
                pick_result: Mutex::new(Ok(None)),
                on_pick_hook: Mutex::new(None),
                revealed: Mutex::new(Vec::new()),
                list_processes_calls: AtomicUsize::new(0),
                icon_calls: AtomicUsize::new(0),
                reset_cache_calls: AtomicUsize::new(0),
                fail_terminate_permission: false,
                self_pid: 9999,
            }
        }

        fn build_pinned_identity(
            &self,
            pid: u32,
        ) -> Option<(PinnedProcessIdentity, Option<ProcessPriority>)> {
            let procs = self.processes.lock().unwrap();
            let target = procs.iter().find(|p| p.pid == pid)?;
            let descendants = compute_self_descendants(&procs, self.self_pid);
            let identity = PinnedProcessIdentity {
                pid: target.pid,
                name: target.name.clone(),
                exe_path: target.exe_path.clone(),
                creation_time: target.creation_time.clone(),
                is_self_descendant: descendants.contains(&target.pid),
            };
            Some((identity, target.priority))
        }
    }

    impl ProcessesPlatform for MockProcessesPlatform {
        fn list_processes(&self) -> Result<RawProcessBatch, AppError> {
            self.list_processes_calls.fetch_add(1, Ordering::SeqCst);
            Ok(RawProcessBatch {
                processes: self.processes.lock().unwrap().clone(),
                io_ready: *self.io_ready.lock().unwrap(),
            })
        }

        fn inspect_process(&self, pid: u32) -> Result<Option<RawProcessInfo>, AppError> {
            Ok(self
                .processes
                .lock()
                .unwrap()
                .iter()
                .find(|p| p.pid == pid)
                .cloned())
        }

        fn list_port_bindings(&self) -> Result<Vec<RawPortBinding>, AppError> {
            Ok(self.ports.lock().unwrap().clone())
        }

        fn terminate_process_verified(
            &self,
            pid: u32,
            validator: &mut dyn FnMut(&PinnedProcessIdentity) -> Result<(), AppError>,
        ) -> Result<String, AppError> {
            let Some((identity, _)) = self.build_pinned_identity(pid) else {
                return Err(AppError::user(
                    ErrorCode::ProcessNotFound,
                    format!("Process (PID {pid}) is no longer running."),
                ));
            };
            validator(&identity)?;
            if self.fail_terminate_permission {
                return Err(AppError::permission("Access denied"));
            }
            self.terminated.lock().unwrap().push(pid);
            Ok(identity.name)
        }

        fn list_app_window_pids(&self) -> HashSet<u32> {
            self.window_pids.clone()
        }

        fn request_close_verified(
            &self,
            pid: u32,
            validator: &mut dyn FnMut(&PinnedProcessIdentity) -> Result<(), AppError>,
        ) -> Result<String, AppError> {
            let Some((identity, _)) = self.build_pinned_identity(pid) else {
                return Err(AppError::user(
                    ErrorCode::ProcessNotFound,
                    format!("Process (PID {pid}) is no longer running."),
                ));
            };
            validator(&identity)?;
            if !self.window_pids.contains(&pid) {
                return Err(AppError::user(
                    ErrorCode::Unavailable,
                    format!("{} has no open window to close.", identity.name),
                ));
            }
            self.close_requests.lock().unwrap().push(pid);
            Ok(identity.name)
        }

        fn is_process_running(
            &self,
            pid: u32,
            expected_creation_time: Option<&str>,
        ) -> Result<bool, AppError> {
            Ok(self.processes.lock().unwrap().iter().any(|p| {
                p.pid == pid
                    && (expected_creation_time.is_none()
                        || p.creation_time.as_deref() == expected_creation_time)
            }))
        }

        fn set_process_priority_verified(
            &self,
            pid: u32,
            priority: ProcessPriority,
            validator: &mut dyn FnMut(&PinnedProcessIdentity) -> Result<(), AppError>,
        ) -> Result<(String, Option<ProcessPriority>), AppError> {
            let Some((identity, prev_priority)) = self.build_pinned_identity(pid) else {
                return Err(AppError::user(
                    ErrorCode::ProcessNotFound,
                    format!("Process (PID {pid}) is no longer running."),
                ));
            };
            validator(&identity)?;
            self.priorities.lock().unwrap().push((pid, priority));
            Ok((identity.name, prev_priority))
        }

        fn tame_process_verified(
            &self,
            pid: u32,
            validator: &mut dyn FnMut(&PinnedProcessIdentity) -> Result<(), AppError>,
        ) -> Result<TameApplyOutcome, AppError> {
            if self.missing_on_tame_pids.lock().unwrap().contains(&pid) {
                return Err(AppError::user(
                    ErrorCode::ProcessNotFound,
                    format!("Process (PID {pid}) exited mid-loop."),
                ));
            }
            let Some((identity, prev_priority)) = self.build_pinned_identity(pid) else {
                return Err(AppError::user(
                    ErrorCode::ProcessNotFound,
                    format!("Process (PID {pid}) is no longer running."),
                ));
            };
            validator(&identity)?;
            self.tamed_pids.lock().unwrap().push(pid);
            Ok(TameApplyOutcome {
                process_name: identity.name,
                creation_time: identity.creation_time,
                previous_priority: prev_priority,
                previous_memory_priority: Some(5),
                memory_priority_applied: true,
            })
        }

        fn untame_process_verified(
            &self,
            pid: u32,
            resolve_restore: &mut dyn FnMut(
                &PinnedProcessIdentity,
            ) -> Result<UntameRestoreSpec, AppError>,
        ) -> Result<UntameOutcome, AppError> {
            let Some((identity, _)) = self.build_pinned_identity(pid) else {
                return Err(AppError::user(
                    ErrorCode::ProcessNotFound,
                    format!("Process (PID {pid}) is no longer running."),
                ));
            };
            let restore = resolve_restore(&identity)?;
            if let Some(err) = self.fail_untame_error.lock().unwrap().clone() {
                return Err(err);
            }
            self.untamed_calls.lock().unwrap().push((pid, restore));
            Ok(UntameOutcome {
                process_name: identity.name,
                creation_time: identity.creation_time,
                priority_restored: true,
            })
        }

        fn query_file_locks(&self, _file_paths: &[String]) -> Result<Vec<RawLockHolder>, AppError> {
            self.lock_holders_result.lock().unwrap().clone()
        }

        fn pick_lock_target_path(
            &self,
            _pick_folder: bool,
            _parent_hwnd: Option<isize>,
        ) -> Result<Option<String>, AppError> {
            if let Some(hook) = self.on_pick_hook.lock().unwrap().as_ref() {
                hook();
            }
            self.pick_result.lock().unwrap().clone()
        }

        fn reveal_path_in_explorer(&self, path: &Path) -> Result<(), AppError> {
            self.revealed.lock().unwrap().push(path.to_path_buf());
            Ok(())
        }

        fn extract_exe_icon(&self, exe_path: &str) -> Option<String> {
            self.icon_calls.fetch_add(1, Ordering::SeqCst);
            if exe_path.to_ascii_lowercase().ends_with("node.exe") {
                Some("data:image/png;base64,NODEICON".to_string())
            } else {
                None
            }
        }

        fn reset_cache(&self) {
            self.reset_cache_calls.fetch_add(1, Ordering::SeqCst);
        }
    }

    fn setup_module(
        platform: Arc<MockProcessesPlatform>,
    ) -> (ProcessesModule, TempDir, Arc<AuditLog>) {
        let dir = TempDir::new().unwrap();
        let audit_log = Arc::new(AuditLog::new(dir.path().join("audit.jsonl")));
        let ctx = ModuleContext {
            event_bus: EventBus::default(),
            audit_log: Arc::clone(&audit_log),
        };
        let module = ProcessesModule::with_platform(platform, 9999);
        module.start(&ctx).unwrap();
        (module, dir, audit_log)
    }

    #[test]
    fn disabled_module_rejects_all_operations_with_module_disabled() {
        let platform = Arc::new(MockProcessesPlatform::sample());
        let module = ProcessesModule::with_platform(platform, 9999);
        assert_eq!(module.health(), ModuleHealth::Disabled);

        let err = module.snapshot().unwrap_err();
        assert_eq!(err.code, ErrorCode::ModuleDisabled);
        assert_eq!(
            module
                .terminate_process(1200, "node.exe", None)
                .unwrap_err()
                .code,
            ErrorCode::ModuleDisabled
        );
    }

    #[test]
    fn snapshot_joins_tcp_udp_ports_marks_protected_and_counts_access_limited() {
        let platform = Arc::new(MockProcessesPlatform::sample());
        let (module, _dir, _audit) = setup_module(platform);
        assert_eq!(module.health(), ModuleHealth::Running);

        let snap = module.snapshot().unwrap();
        assert_eq!(snap.access_limited_count, 2);
        assert_eq!(snap.ports.len(), 2);

        let port_3000 = snap.ports.iter().find(|p| p.local_port == 3000).unwrap();
        assert_eq!(port_3000.process_name, "node.exe");
        assert!(!port_3000.protected);

        let port_5353 = snap.ports.iter().find(|p| p.local_port == 5353).unwrap();
        assert_eq!(port_5353.process_name, "System");
        assert!(port_5353.protected);

        let node = snap.processes.iter().find(|p| p.pid == 1200).unwrap();
        assert_eq!(node.listening_ports, vec![3000]);

        let found = module.find_port_bindings(3000).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].pid, 1200);
    }

    #[test]
    fn terminate_refuses_protected_pid_and_pid_reuse_and_audits_success() {
        let platform = Arc::new(MockProcessesPlatform::sample());
        let (module, _dir, audit_log) = setup_module(Arc::clone(&platform));

        // Protected PID 4 refused
        let err = module.terminate_process(4, "System", None).unwrap_err();
        assert_eq!(err.code, ErrorCode::ProtectedProcess);

        // Recycled PID mismatch refused
        let reuse_err = module
            .terminate_process(1200, "other.exe", Some("100200"))
            .unwrap_err();
        assert_eq!(reuse_err.code, ErrorCode::ProcessNotFound);

        // Missing PID returns ProcessNotFound and is consistently audited
        let missing_err = module
            .terminate_process(77777, "gone.exe", None)
            .unwrap_err();
        assert_eq!(missing_err.code, ErrorCode::ProcessNotFound);

        // Valid termination succeeds and logs AuditLog
        let res = module
            .terminate_process(1200, "node.exe", Some("100200"))
            .unwrap();
        assert_eq!(res.pid, 1200);
        assert_eq!(*platform.terminated.lock().unwrap(), vec![1200]);

        let entries = audit_log.recent(10).unwrap();
        assert_eq!(entries.len(), 4);
        assert_eq!(entries[0].outcome, AuditOutcome::Success);
        assert_eq!(entries[0].action, "process.terminate");
        assert_eq!(entries[1].outcome, AuditOutcome::Failed);
        assert_eq!(entries[1].error_code, Some(ErrorCode::ProcessNotFound));
        assert_eq!(entries[2].outcome, AuditOutcome::Failed);
        assert_eq!(entries[2].error_code, Some(ErrorCode::ProcessNotFound));
        assert_eq!(entries[3].outcome, AuditOutcome::Failed);
        assert_eq!(entries[3].error_code, Some(ErrorCode::ProtectedProcess));
    }

    #[test]
    fn close_asks_only_the_verified_process_and_never_terminates_it() {
        let platform = Arc::new(MockProcessesPlatform::sample());
        let (module, _dir, audit_log) = setup_module(Arc::clone(&platform));

        for (pid, name, creation_time, code) in [
            (4, "System", None, ErrorCode::ProtectedProcess),
            (
                1200,
                "other.exe",
                Some("100200"),
                ErrorCode::ProcessNotFound,
            ),
            (1200, "node.exe", Some("999"), ErrorCode::ProcessNotFound),
            (2400, "elevated.exe", Some("100300"), ErrorCode::Unavailable),
        ] {
            let err = module.close_process(pid, name, creation_time).unwrap_err();
            assert_eq!(err.code, code, "{name}");
        }
        assert!(platform.close_requests.lock().unwrap().is_empty());

        module
            .close_process(1200, "node.exe", Some("100200"))
            .unwrap();
        assert_eq!(*platform.close_requests.lock().unwrap(), vec![1200]);
        assert!(platform.terminated.lock().unwrap().is_empty());

        let entries = audit_log.recent(10).unwrap();
        assert_eq!(entries.len(), 5);
        assert!(entries.iter().all(|entry| entry.action == "process.close"));
        assert_eq!(entries[0].outcome, AuditOutcome::Success);
        assert_eq!(entries[0].target, "node.exe (PID 1200)");
        assert_eq!(entries[1].error_code, Some(ErrorCode::Unavailable));
    }

    #[test]
    fn running_check_ignores_a_process_that_reused_the_pid() {
        let platform = Arc::new(MockProcessesPlatform::sample());
        let (module, _dir, _audit) = setup_module(platform);

        assert!(module.is_process_running(1200, Some("100200")).unwrap());
        assert!(!module.is_process_running(1200, Some("999")).unwrap());
        assert!(!module.is_process_running(77777, None).unwrap());

        module.stop().unwrap();
        let err = module.is_process_running(1200, None).unwrap_err();
        assert_eq!(err.code, ErrorCode::ModuleDisabled);
        let err = module.close_process(1200, "node.exe", None).unwrap_err();
        assert_eq!(err.code, ErrorCode::ModuleDisabled);
    }

    #[test]
    fn snapshot_marks_processes_that_have_a_window() {
        let platform = Arc::new(MockProcessesPlatform::sample());
        let (module, _dir, _audit) = setup_module(platform);

        let snapshot = module.snapshot().unwrap();
        let with_window: Vec<u32> = snapshot
            .processes
            .iter()
            .filter(|proc| proc.has_window)
            .map(|proc| proc.pid)
            .collect();
        assert_eq!(with_window, vec![1200]);
    }

    #[test]
    fn priority_change_and_reveal_folder_record_expected_actions() {
        let platform = Arc::new(MockProcessesPlatform::sample());
        let (module, _dir, audit_log) = setup_module(Arc::clone(&platform));

        module
            .set_process_priority(
                1200,
                "node.exe",
                Some("100200"),
                ProcessPriority::BelowNormal,
            )
            .unwrap();
        assert_eq!(
            *platform.priorities.lock().unwrap(),
            vec![(1200, ProcessPriority::BelowNormal)]
        );

        let path = module.reveal_process_folder(1200).unwrap();
        assert_eq!(path, r"C:\Program Files\nodejs\node.exe");
        assert_eq!(platform.revealed.lock().unwrap().len(), 1);

        let entries = audit_log.recent(5).unwrap();
        assert_eq!(entries[0].action, "process.priority");
        assert!(entries[0].undo_hint.as_deref().unwrap().contains("Normal"));
    }

    #[test]
    fn permission_denied_on_terminate_propagates_and_logs_failed_audit() {
        let mut mock = MockProcessesPlatform::sample();
        mock.fail_terminate_permission = true;
        let platform = Arc::new(mock);
        let (module, _dir, audit_log) = setup_module(platform);

        let err = module
            .terminate_process(2400, "elevated.exe", Some("100300"))
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::PermissionDenied);

        let entries = audit_log.recent(5).unwrap();
        assert_eq!(entries[0].outcome, AuditOutcome::Failed);
        assert_eq!(entries[0].error_code, Some(ErrorCode::PermissionDenied));
    }

    #[test]
    fn find_port_bindings_uses_single_pid_inspect_without_calling_list_processes() {
        let platform = Arc::new(MockProcessesPlatform::sample());
        let (module, _dir, _audit) = setup_module(Arc::clone(&platform));

        let found = module.find_port_bindings(3000).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].pid, 1200);
        assert_eq!(found[0].process_name, "node.exe");
        assert_eq!(found[0].creation_time.as_deref(), Some("100200"));
        assert_eq!(platform.list_processes_calls.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn terminate_and_priority_do_not_call_list_processes_and_verify_pinned_identity() {
        let platform = Arc::new(MockProcessesPlatform::sample());
        let (module, _dir, audit_log) = setup_module(Arc::clone(&platform));

        module
            .set_process_priority(
                1200,
                "node.exe",
                Some("100200"),
                ProcessPriority::BelowNormal,
            )
            .unwrap();
        assert_eq!(platform.list_processes_calls.load(Ordering::SeqCst), 0);

        let res = module
            .terminate_process(1200, "node.exe", Some("100200"))
            .unwrap();
        assert_eq!(res.pid, 1200);
        assert_eq!(res.process_name, "node.exe");
        assert_eq!(platform.list_processes_calls.load(Ordering::SeqCst), 0);

        let entries = audit_log.recent(5).unwrap();
        assert_eq!(entries[0].action, "process.terminate");
        assert_eq!(entries[0].outcome, AuditOutcome::Success);
        assert_eq!(entries[1].action, "process.priority");
        assert!(entries[1].undo_hint.as_deref().unwrap().contains("Normal"));
    }

    #[test]
    fn elevated_access_denied_process_degrades_gracefully_in_snapshot_and_ports() {
        let platform = Arc::new(MockProcessesPlatform::sample());
        platform.processes.lock().unwrap().push(RawProcessInfo {
            pid: 5500,
            parent_pid: Some(4),
            name: "MsMpEng.exe".to_string(),
            exe_path: None,
            command_line: None,
            creation_time: None,
            cpu_tenths: 0,
            memory_kb: 0,
            io_bytes_per_sec: 0.0,
            priority: None,
            access_limited: true,
        });
        platform.ports.lock().unwrap().push(RawPortBinding {
            protocol: TransportProtocol::Tcp,
            local_addr: "127.0.0.1".to_string(),
            local_port: 9090,
            state: "LISTEN".to_string(),
            pid: 5500,
        });

        let (module, _dir, _audit) = setup_module(Arc::clone(&platform));

        let snap = module.snapshot().unwrap();
        let defender = snap.processes.iter().find(|p| p.pid == 5500).unwrap();
        assert_eq!(defender.name, "MsMpEng.exe");
        assert!(defender.protected);
        assert!(defender.access_limited);
        assert!(defender.exe_path.is_none());
        assert!(defender.creation_time.is_none());
        assert!(defender.priority.is_none());

        let bindings = module.find_port_bindings(9090).unwrap();
        assert_eq!(bindings.len(), 1);
        assert_eq!(bindings[0].pid, 5500);
        assert_eq!(bindings[0].process_name, "MsMpEng.exe");
        assert!(bindings[0].protected);
        assert!(bindings[0].access_limited);
        assert!(bindings[0].exe_path.is_none());
        assert!(bindings[0].creation_time.is_none());
    }

    #[test]
    fn snapshot_protects_self_descendant_tree_and_ignores_recycled_parent_pid() {
        let platform = Arc::new(MockProcessesPlatform::sample());
        {
            let mut procs = platform.processes.lock().unwrap();
            procs.push(RawProcessInfo {
                pid: 9999,
                parent_pid: Some(1200),
                name: "caliber.exe".to_string(),
                exe_path: Some(r"C:\Tools\caliber.exe".to_string()),
                command_line: None,
                creation_time: Some("5000".to_string()),
                cpu_tenths: 0,
                memory_kb: 50_000,
                io_bytes_per_sec: 0.0,
                priority: Some(ProcessPriority::Normal),
                access_limited: false,
            });
            // WebView2 browser child started after Caliber (5000 <= 5010)
            procs.push(RawProcessInfo {
                pid: 10001,
                parent_pid: Some(9999),
                name: "msedgewebview2.exe".to_string(),
                exe_path: None,
                command_line: None,
                creation_time: Some("5010".to_string()),
                cpu_tenths: 0,
                memory_kb: 40_000,
                io_bytes_per_sec: 0.0,
                priority: Some(ProcessPriority::Normal),
                access_limited: false,
            });
            // Grandchild renderer process started after WebView2 browser (5010 <= 5020)
            procs.push(RawProcessInfo {
                pid: 10002,
                parent_pid: Some(10001),
                name: "msedgewebview2.exe".to_string(),
                exe_path: None,
                command_line: None,
                creation_time: Some("5020".to_string()),
                cpu_tenths: 0,
                memory_kb: 30_000,
                io_bytes_per_sec: 0.0,
                priority: Some(ProcessPriority::Normal),
                access_limited: false,
            });
            // Unrelated older process whose dead parent PID happened to be recycled to 9999 (4000 < 5000)
            procs.push(RawProcessInfo {
                pid: 10003,
                parent_pid: Some(9999),
                name: "old-tool.exe".to_string(),
                exe_path: None,
                command_line: None,
                creation_time: Some("4000".to_string()),
                cpu_tenths: 0,
                memory_kb: 10_000,
                io_bytes_per_sec: 0.0,
                priority: Some(ProcessPriority::Normal),
                access_limited: false,
            });
        }

        let (module, _dir, _audit) = setup_module(Arc::clone(&platform));
        let snap = module.snapshot().unwrap();

        let browser = snap.processes.iter().find(|p| p.pid == 10001).unwrap();
        let renderer = snap.processes.iter().find(|p| p.pid == 10002).unwrap();
        let older = snap.processes.iter().find(|p| p.pid == 10003).unwrap();

        assert!(browser.protected);
        assert!(renderer.protected);
        assert!(!older.protected);

        // Termination of grandchild renderer is refused as ProtectedProcess
        let err = module
            .terminate_process(10002, "msedgewebview2.exe", Some("5020"))
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::ProtectedProcess);

        // Stopping the module resets caches and marks health disabled
        module.stop().unwrap();
        assert_eq!(module.health(), ModuleHealth::Disabled);
        assert_eq!(platform.reset_cache_calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn get_process_icons_rejects_disabled_module_and_deduplicates_case_insensitively() {
        let platform = Arc::new(MockProcessesPlatform::sample());
        let disabled_module = ProcessesModule::with_platform(
            Arc::clone(&platform) as Arc<dyn ProcessesPlatform>,
            9999,
        );
        let disabled_err = disabled_module
            .get_process_icons(vec![r"C:\Program Files\nodejs\node.exe".to_string()])
            .unwrap_err();
        assert_eq!(disabled_err.code, ErrorCode::ModuleDisabled);
        assert_eq!(platform.icon_calls.load(Ordering::SeqCst), 0);

        let (module, _dir, _audit) = setup_module(Arc::clone(&platform));
        let icons = module
            .get_process_icons(vec![
                r"C:\Program Files\nodejs\node.exe".to_string(),
                r"c:/program files/nodejs/NODE.EXE".to_string(),
                r"C:\Tools\iconless.exe".to_string(),
                "   ".to_string(),
            ])
            .unwrap();

        assert_eq!(icons.len(), 3);
        assert_eq!(
            icons.get(r"C:\Program Files\nodejs\node.exe"),
            Some(&Some("data:image/png;base64,NODEICON".to_string()))
        );
        assert_eq!(
            icons.get(r"c:/program files/nodejs/NODE.EXE"),
            Some(&Some("data:image/png;base64,NODEICON".to_string()))
        );
        assert_eq!(icons.get(r"C:\Tools\iconless.exe"), Some(&None));
        // Duplicate casing/slashes hit in-batch dedup, so only 2 unique extractions occurred.
        assert_eq!(platform.icon_calls.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn snapshot_propagates_io_bytes_per_sec_and_io_ready_flag() {
        let platform = Arc::new(MockProcessesPlatform::sample());
        *platform.io_ready.lock().unwrap() = false;
        let (module, _dir, _audit) = setup_module(Arc::clone(&platform));

        let cold_snap = module.snapshot().unwrap();
        assert!(!cold_snap.io_ready);
        let sys_proc = cold_snap.processes.iter().find(|p| p.pid == 4).unwrap();
        assert_eq!(sys_proc.io_bytes_per_sec, 0.0);

        *platform.io_ready.lock().unwrap() = true;
        let warm_snap = module.snapshot().unwrap();
        assert!(warm_snap.io_ready);
        let node_proc = warm_snap.processes.iter().find(|p| p.pid == 1200).unwrap();
        assert_eq!(node_proc.io_bytes_per_sec, 2_097_152.0);
    }

    #[test]
    fn single_pid_tame_and_untame_updates_snapshot_ledger_and_audit_log() {
        let platform = Arc::new(MockProcessesPlatform::sample());
        let (module, _dir, audit_log) = setup_module(Arc::clone(&platform));

        let tame_res = module
            .set_process_tamed(1200, "node.exe", Some("100200"), true, false)
            .unwrap();
        assert_eq!(tame_res.applied_count, 1);
        assert!(tame_res.tamed);

        let snap = module.snapshot().unwrap();
        assert!(snap.processes.iter().find(|p| p.pid == 1200).unwrap().tamed);

        let untame_res = module
            .set_process_tamed(1200, "node.exe", Some("100200"), false, false)
            .unwrap();
        assert_eq!(untame_res.applied_count, 1);
        assert!(!untame_res.tamed);

        let snap_after = module.snapshot().unwrap();
        assert!(
            !snap_after
                .processes
                .iter()
                .find(|p| p.pid == 1200)
                .unwrap()
                .tamed
        );

        let untamed = platform.untamed_calls.lock().unwrap();
        assert_eq!(untamed.len(), 1);
        assert_eq!(
            untamed[0].1.previous_priority,
            Some(ProcessPriority::Normal)
        );
        assert_eq!(untamed[0].1.previous_memory_priority, Some(5));

        let entries = audit_log.recent(10).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].action, "process.untame");
        assert!(entries[0].undo_hint.is_none());
        assert_eq!(entries[1].action, "process.tame");
        assert!(
            entries[1]
                .undo_hint
                .as_deref()
                .unwrap()
                .contains("Untame node.exe")
        );
    }

    #[test]
    fn untame_when_absent_from_ledger_uses_normal_fallback() {
        let platform = Arc::new(MockProcessesPlatform::sample());
        let (module, _dir, _audit) = setup_module(Arc::clone(&platform));

        let res = module
            .set_process_tamed(1200, "node.exe", Some("100200"), false, false)
            .unwrap();
        assert_eq!(res.applied_count, 1);
        let calls = platform.untamed_calls.lock().unwrap();
        assert_eq!(calls.len(), 1);
        assert_eq!(
            calls[0].1,
            UntameRestoreSpec {
                previous_priority: Some(ProcessPriority::Normal),
                previous_memory_priority: Some(5),
                restore_memory_priority: true,
            }
        );
    }

    #[test]
    fn untame_without_expected_creation_time_still_restores_tame_ledger_priority() {
        let platform = Arc::new(MockProcessesPlatform::sample());
        // Raise PID 1200's pre-tame priority to AboveNormal so Normal fallback is distinguishable.
        {
            let mut procs = platform.processes.lock().unwrap();
            let node = procs.iter_mut().find(|p| p.pid == 1200).unwrap();
            node.priority = Some(ProcessPriority::AboveNormal);
        }
        let (module, _dir, _audit) = setup_module(Arc::clone(&platform));

        module
            .set_process_tamed(1200, "node.exe", Some("100200"), true, false)
            .unwrap();

        // Untame without passing expected_creation_time: must still look up TameLedger via
        // the pinned process creation time and restore AboveNormal instead of Normal.
        module
            .set_process_tamed(1200, "node.exe", None, false, false)
            .unwrap();

        let calls = platform.untamed_calls.lock().unwrap();
        assert_eq!(calls.len(), 1);
        assert_eq!(
            calls[0].1.previous_priority,
            Some(ProcessPriority::AboveNormal),
            "untame must restore TameLedger priority even when expected_creation_time is None"
        );
    }

    #[test]
    fn subtree_tame_skips_protected_elevated_already_tamed_and_mid_loop_exited_children() {
        let platform = Arc::new(MockProcessesPlatform::sample());
        {
            let mut procs = platform.processes.lock().unwrap();
            procs.clear();
            // OS host launcher explorer.exe must NOT pull sibling apps into chrome's subtree.
            procs.push(RawProcessInfo {
                pid: 100,
                parent_pid: None,
                name: "explorer.exe".to_string(),
                exe_path: None,
                command_line: None,
                creation_time: Some("100".to_string()),
                cpu_tenths: 0,
                memory_kb: 10_000,
                io_bytes_per_sec: 0.0,
                priority: Some(ProcessPriority::Normal),
                access_limited: false,
            });
            procs.push(RawProcessInfo {
                pid: 9999,
                parent_pid: Some(100),
                name: "caliber.exe".to_string(),
                exe_path: None,
                command_line: None,
                creation_time: Some("200".to_string()),
                cpu_tenths: 0,
                memory_kb: 10_000,
                io_bytes_per_sec: 0.0,
                priority: Some(ProcessPriority::Normal),
                access_limited: false,
            });
            // Root chrome.exe (normal #1)
            procs.push(RawProcessInfo {
                pid: 500,
                parent_pid: Some(100),
                name: "chrome.exe".to_string(),
                exe_path: Some(r"C:\Chrome\chrome.exe".to_string()),
                command_line: None,
                creation_time: Some("500".to_string()),
                cpu_tenths: 0,
                memory_kb: 50_000,
                io_bytes_per_sec: 0.0,
                priority: Some(ProcessPriority::Normal),
                access_limited: false,
            });
            // Normal child #2
            procs.push(RawProcessInfo {
                pid: 501,
                parent_pid: Some(500),
                name: "chrome.exe".to_string(),
                exe_path: Some(r"C:\Chrome\chrome.exe".to_string()),
                command_line: None,
                creation_time: Some("501".to_string()),
                cpu_tenths: 0,
                memory_kb: 20_000,
                io_bytes_per_sec: 0.0,
                priority: Some(ProcessPriority::Normal),
                access_limited: false,
            });
            // Protected child (lsass.exe name triggers protection)
            procs.push(RawProcessInfo {
                pid: 502,
                parent_pid: Some(500),
                name: "lsass.exe".to_string(),
                exe_path: None,
                command_line: None,
                creation_time: Some("502".to_string()),
                cpu_tenths: 0,
                memory_kb: 10_000,
                io_bytes_per_sec: 0.0,
                priority: Some(ProcessPriority::Normal),
                access_limited: false,
            });
            // Access-limited elevated child
            procs.push(RawProcessInfo {
                pid: 503,
                parent_pid: Some(500),
                name: "chrome_elev.exe".to_string(),
                exe_path: None,
                command_line: None,
                creation_time: Some("503".to_string()),
                cpu_tenths: 0,
                memory_kb: 10_000,
                io_bytes_per_sec: 0.0,
                priority: Some(ProcessPriority::Normal),
                access_limited: true,
            });
            // Already tamed child
            procs.push(RawProcessInfo {
                pid: 504,
                parent_pid: Some(500),
                name: "chrome.exe".to_string(),
                exe_path: Some(r"C:\Chrome\chrome.exe".to_string()),
                command_line: None,
                creation_time: Some("504".to_string()),
                cpu_tenths: 0,
                memory_kb: 10_000,
                io_bytes_per_sec: 0.0,
                priority: Some(ProcessPriority::Idle),
                access_limited: false,
            });
            // Mid-loop exited child
            procs.push(RawProcessInfo {
                pid: 505,
                parent_pid: Some(500),
                name: "chrome.exe".to_string(),
                exe_path: Some(r"C:\Chrome\chrome.exe".to_string()),
                command_line: None,
                creation_time: Some("505".to_string()),
                cpu_tenths: 0,
                memory_kb: 10_000,
                io_bytes_per_sec: 0.0,
                priority: Some(ProcessPriority::Normal),
                access_limited: false,
            });
        }
        platform.missing_on_tame_pids.lock().unwrap().insert(505);

        let (module, _dir, audit_log) = setup_module(Arc::clone(&platform));
        // Pre-tame child 504 so it counts as skipped_already_in_state.
        module
            .set_process_tamed(504, "chrome.exe", Some("504"), true, false)
            .unwrap();

        let res = module
            .set_process_tamed(500, "chrome.exe", Some("500"), true, true)
            .unwrap();
        assert_eq!(res.applied_count, 2); // 500 and 501
        assert_eq!(res.skipped_protected_count, 1); // 502
        assert_eq!(res.skipped_access_denied_count, 1); // 503
        assert_eq!(res.skipped_already_in_state_count, 1); // 504
        assert_eq!(res.failed_count, 0);

        let entries = audit_log.recent(10).unwrap();
        // 1 from pre-tame of 504 + 1 summary entry for the whole subtree
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].action, "process.tame");
        assert!(entries[0].target.contains("2/6 processes"));
    }

    #[test]
    fn subtree_tame_returns_error_when_zero_applied_and_zero_already_in_state() {
        let platform = Arc::new(MockProcessesPlatform::sample());
        let (module, _dir, audit_log) = setup_module(Arc::clone(&platform));

        // PID 2400 is access_limited with no controllable children.
        let err = module
            .set_process_tamed(2400, "elevated.exe", Some("100300"), true, true)
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::PermissionDenied);

        let entries = audit_log.recent(5).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].outcome, AuditOutcome::Failed);
        assert_eq!(entries[0].error_code, Some(ErrorCode::PermissionDenied));
    }

    #[test]
    fn tame_processes_by_name_and_stop_ledger_cleanup_behave_deterministically() {
        let platform = Arc::new(MockProcessesPlatform::sample());
        {
            let mut procs = platform.processes.lock().unwrap();
            procs.push(RawProcessInfo {
                pid: 3000,
                parent_pid: None,
                name: "firefox.exe".to_string(),
                exe_path: Some(r"C:\Firefox\firefox.exe".to_string()),
                command_line: None,
                creation_time: Some("3000".to_string()),
                cpu_tenths: 0,
                memory_kb: 80_000,
                io_bytes_per_sec: 0.0,
                priority: Some(ProcessPriority::Idle),
                access_limited: false,
            });
            procs.push(RawProcessInfo {
                pid: 3001,
                parent_pid: Some(3000),
                name: "firefox.exe".to_string(),
                exe_path: Some(r"C:\Firefox\firefox.exe".to_string()),
                command_line: None,
                creation_time: Some("3001".to_string()),
                cpu_tenths: 0,
                memory_kb: 40_000,
                io_bytes_per_sec: 0.0,
                priority: Some(ProcessPriority::Normal),
                access_limited: false,
            });
        }
        let (module, dir, audit_log) = setup_module(Arc::clone(&platform));

        // External Idle-priority firefox (PID 3000) is untamed by name even before being in TameLedger;
        // Normal child 3001 is counted as skipped_already_in_state.
        let ext_untame = module.tame_processes_by_name("fire", false).unwrap();
        assert_eq!(ext_untame.applied_count, 1);
        assert_eq!(ext_untame.skipped_already_in_state_count, 1);

        // Tame node.exe by name -> tracked in TameLedger -> cleared on stop().
        let tame_res = module.tame_processes_by_name("node", true).unwrap();
        assert_eq!(tame_res.applied_count, 1);
        assert!(
            module
                .snapshot()
                .unwrap()
                .processes
                .iter()
                .find(|p| p.pid == 1200)
                .unwrap()
                .tamed
        );

        module.stop().unwrap();
        let ctx = ModuleContext {
            event_bus: EventBus::default(),
            audit_log: Arc::clone(&audit_log),
        };
        let _keep_dir = dir;
        module.start(&ctx).unwrap();
        assert!(
            !module
                .snapshot()
                .unwrap()
                .processes
                .iter()
                .find(|p| p.pid == 1200)
                .unwrap()
                .tamed
        );
    }

    #[test]
    fn inspect_file_locks_enriches_holders_falls_back_to_rm_start_time_and_does_not_write_audit() {
        let platform = Arc::new(MockProcessesPlatform::sample());
        // Add an access-limited process whose inspect_process has creation_time: None.
        platform.processes.lock().unwrap().push(RawProcessInfo {
            pid: 7777,
            parent_pid: None,
            name: "service_host.exe".to_string(),
            exe_path: None,
            command_line: None,
            creation_time: None,
            cpu_tenths: 0,
            memory_kb: 0,
            io_bytes_per_sec: 0.0,
            priority: None,
            access_limited: true,
        });
        *platform.lock_holders_result.lock().unwrap() = Ok(vec![
            RawLockHolder {
                pid: 7777,
                app_name: "Background Sync Service".to_string(),
                service_short_name: Some("SyncSvc".to_string()),
                app_type: LockAppType::Service,
                restartable: true,
                process_start_time: Some(999),
            },
            RawLockHolder {
                pid: 1200,
                app_name: "Node.js".to_string(),
                service_short_name: None,
                app_type: LockAppType::Console,
                restartable: true,
                process_start_time: Some(100200),
            },
        ]);

        let (module, dir, audit_log) = setup_module(Arc::clone(&platform));
        // Tame PID 1200 first, then verify inspect_file_locks writes ZERO additional audit entries.
        module
            .set_process_tamed(1200, "node.exe", Some("100200"), true, false)
            .unwrap();
        let audit_before = audit_log.recent(20).unwrap().len();

        let locked_file = dir.path().join("held.db");
        std::fs::write(&locked_file, b"sqlite").unwrap();

        let report = module
            .inspect_file_locks(vec![locked_file.to_string_lossy().to_string()])
            .unwrap();
        assert_eq!(report.registered_file_count, 1);
        assert_eq!(report.holders.len(), 2);
        // Controllable user process sorted first, access-limited service second.
        assert_eq!(report.holders[0].pid, 1200);
        assert!(report.holders[0].tamed);
        assert_eq!(report.holders[0].display_name, "Node.js");
        assert_eq!(report.holders[1].pid, 7777);
        assert_eq!(report.holders[1].creation_time.as_deref(), Some("999"));
        assert_eq!(report.holders[1].service_name.as_deref(), Some("SyncSvc"));
        assert_eq!(audit_log.recent(20).unwrap().len(), audit_before);
    }

    #[test]
    fn inspect_file_locks_drops_recycled_pid_when_start_time_mismatches() {
        let platform = Arc::new(MockProcessesPlatform::sample());
        // PID 1200 in MockProcessesPlatform::sample() is live `node.exe` with creation_time "100200".
        // Restart Manager reports a stale lock holder for PID 1200 from an earlier exited instance (55555),
        // alongside an unrelated live elevated holder PID 2400 ("100300").
        *platform.lock_holders_result.lock().unwrap() = Ok(vec![
            RawLockHolder {
                pid: 1200,
                app_name: "Exited Old App".to_string(),
                service_short_name: None,
                app_type: LockAppType::MainWindow,
                restartable: true,
                process_start_time: Some(55555),
            },
            RawLockHolder {
                pid: 2400,
                app_name: "Elevated Tool".to_string(),
                service_short_name: None,
                app_type: LockAppType::Console,
                restartable: false,
                process_start_time: Some(100300),
            },
        ]);

        let (module, dir, _audit) = setup_module(Arc::clone(&platform));
        let locked_file = dir.path().join("held.db");
        std::fs::write(&locked_file, b"sqlite").unwrap();

        let report = module
            .inspect_file_locks(vec![locked_file.to_string_lossy().to_string()])
            .unwrap();

        assert_eq!(
            report.holders.len(),
            1,
            "stale recycled PID 1200 must be dropped instead of misattributed to live node.exe"
        );
        assert_eq!(report.holders[0].pid, 2400);
        assert_eq!(report.holders[0].creation_time.as_deref(), Some("100300"));
    }

    #[test]
    fn inspect_file_locks_keeps_live_instance_when_rm_reports_both_stale_and_live_for_same_pid() {
        let platform = Arc::new(MockProcessesPlatform::sample());
        *platform.lock_holders_result.lock().unwrap() = Ok(vec![
            RawLockHolder {
                pid: 1200,
                app_name: "Exited App".to_string(),
                service_short_name: None,
                app_type: LockAppType::MainWindow,
                restartable: false,
                process_start_time: Some(55555),
            },
            RawLockHolder {
                pid: 1200,
                app_name: "Node.js".to_string(),
                service_short_name: None,
                app_type: LockAppType::Console,
                restartable: true,
                process_start_time: Some(100200),
            },
        ]);

        let (module, dir, _audit) = setup_module(Arc::clone(&platform));
        let locked_file = dir.path().join("held.db");
        std::fs::write(&locked_file, b"sqlite").unwrap();

        let report = module
            .inspect_file_locks(vec![locked_file.to_string_lossy().to_string()])
            .unwrap();

        assert_eq!(report.holders.len(), 1);
        assert_eq!(report.holders[0].pid, 1200);
        assert_eq!(report.holders[0].display_name, "Node.js");
        assert_eq!(report.holders[0].creation_time.as_deref(), Some("100200"));
    }

    #[test]
    fn inspect_file_locks_propagates_max_sessions_unavailable_error() {
        let platform = Arc::new(MockProcessesPlatform::sample());
        *platform.lock_holders_result.lock().unwrap() =
            Err(AppError::unavailable("Restart Manager session cap reached"));
        let (module, dir, _audit) = setup_module(Arc::clone(&platform));
        let file = dir.path().join("busy.lock");
        std::fs::write(&file, b"1").unwrap();

        let err = module
            .inspect_file_locks(vec![file.to_string_lossy().to_string()])
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::Unavailable);
    }

    #[test]
    fn pick_lock_target_path_checks_active_and_passes_cancel_none_without_holding_snapshot_gate() {
        let platform = Arc::new(MockProcessesPlatform::sample());
        let disabled = ProcessesModule::with_platform(
            Arc::clone(&platform) as Arc<dyn ProcessesPlatform>,
            9999,
        );
        assert_eq!(
            disabled
                .pick_lock_target_path(false, None)
                .unwrap_err()
                .code,
            ErrorCode::ModuleDisabled
        );

        let (module, _dir, _audit) = setup_module(Arc::clone(&platform));
        let module = Arc::new(module);
        let gate_was_writable = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let module_for_hook = Arc::clone(&module);
        let flag_for_hook = Arc::clone(&gate_was_writable);
        *platform.on_pick_hook.lock().unwrap() = Some(Box::new(move || {
            if module_for_hook.snapshot_gate.try_write().is_ok() {
                flag_for_hook.store(true, Ordering::SeqCst);
            }
        }));

        let picked = module.pick_lock_target_path(true, Some(42)).unwrap();
        assert_eq!(picked, None);
        assert!(
            gate_was_writable.load(Ordering::SeqCst),
            "pick_lock_target_path must NOT hold snapshot_gate across the modal dialog"
        );
    }

    #[test]
    fn untame_failure_preserves_tame_ledger_and_records_failed_audit_then_recovers_on_retry() {
        let platform = Arc::new(MockProcessesPlatform::sample());
        let (module, _dir, audit_log) = setup_module(Arc::clone(&platform));

        // 1. Tame PID 1200 (node.exe, baseline Normal + mem priority 5).
        let tamed = module
            .set_process_tamed(1200, "node.exe", Some("100200"), true, false)
            .unwrap();
        assert_eq!(tamed.applied_count, 1);
        assert!(
            module
                .snapshot()
                .unwrap()
                .processes
                .iter()
                .find(|p| p.pid == 1200)
                .unwrap()
                .tamed
        );

        // 2. Simulate OS failure inside untame_process_verified.
        *platform.fail_untame_error.lock().unwrap() = Some(AppError::permission(
            "Access denied while restoring priority",
        ));
        let err = module
            .set_process_tamed(1200, "node.exe", Some("100200"), false, false)
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::PermissionDenied);

        // TameLedger entry MUST remain intact so the UI still shows tamed=true and a retry can restore metadata.
        assert!(
            module
                .snapshot()
                .unwrap()
                .processes
                .iter()
                .find(|p| p.pid == 1200)
                .unwrap()
                .tamed,
            "failed untame must preserve TameLedger baseline entry"
        );
        let latest = audit_log.recent(1).unwrap().pop().unwrap();
        assert_eq!(latest.action, "process.untame");
        assert_eq!(latest.outcome, AuditOutcome::Failed);
        assert_eq!(latest.error_code, Some(ErrorCode::PermissionDenied));

        // 3. Clearing the failure and retrying untame restores the preserved baseline cleanly.
        *platform.fail_untame_error.lock().unwrap() = None;
        let untamed = module
            .set_process_tamed(1200, "node.exe", Some("100200"), false, false)
            .unwrap();
        assert_eq!(untamed.applied_count, 1);
        assert!(
            !module
                .snapshot()
                .unwrap()
                .processes
                .iter()
                .find(|p| p.pid == 1200)
                .unwrap()
                .tamed
        );
        let untame_calls = platform.untamed_calls.lock().unwrap();
        assert_eq!(untame_calls.len(), 1);
        assert_eq!(
            untame_calls[0].1.previous_priority,
            Some(ProcessPriority::Normal)
        );
        assert_eq!(untame_calls[0].1.previous_memory_priority, Some(5));
        assert!(untame_calls[0].1.restore_memory_priority);
    }

    #[test]
    fn session_tame_returns_pinned_targets_silently_and_filters_living_targets() {
        let platform = Arc::new(MockProcessesPlatform::sample());
        let (module, _dir, audit_log) = setup_module(Arc::clone(&platform));

        let (result, targets) = module.tame_processes_by_name_for_session("node").unwrap();
        assert_eq!(result.applied_count, 1);
        assert_eq!(targets.len(), 1);
        assert_eq!(targets[0].pid, 1200);
        assert_eq!(targets[0].process_name, "node.exe");
        assert_eq!(targets[0].creation_time, "100200");
        assert!(
            audit_log.recent(10).unwrap().is_empty(),
            "tame_processes_by_name_for_session must not write a forward audit entry"
        );

        // filter_living_pinned_targets keeps exact live (pid, creation_time) and drops exited or reused PIDs.
        let candidates = vec![
            targets[0].clone(),
            PinnedProcessTarget {
                pid: 1200,
                process_name: "node.exe".to_string(),
                creation_time: "999999".to_string(),
            },
            PinnedProcessTarget {
                pid: 7777,
                process_name: "gone.exe".to_string(),
                creation_time: "100001".to_string(),
            },
        ];
        let living = module.filter_living_pinned_targets(&candidates).unwrap();
        assert_eq!(living, vec![targets[0].clone()]);

        // set_process_tamed_with_targets returns affected targets for manual untame as well.
        let (untame_res, untamed_targets) = module
            .set_process_tamed_with_targets(1200, "node.exe", Some("100200"), false, false)
            .unwrap();
        assert_eq!(untame_res.applied_count, 1);
        assert_eq!(untamed_targets, vec![targets[0].clone()]);
        assert_eq!(audit_log.recent(10).unwrap().len(), 1);
    }
}
