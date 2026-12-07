use std::collections::{BTreeSet, HashMap};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};

use chrono::Utc;

use crate::core::audit::{AuditEntry, AuditOutcome};
use crate::core::error::{AppError, ErrorCode};
use crate::core::event_bus::CoreEvent;
use crate::core::module::{Module, ModuleContext, ModuleHealth, ModuleId};
use crate::core::platform::processes::{
    ProcessesPlatform, RawPortBinding, RawProcessInfo, Win32ProcessesPlatform,
};

pub mod guard;
pub mod types;

use crate::modules::processes::guard::{assess_protection, validate_mutation_target};
use crate::modules::processes::types::{
    PortBinding, ProcessInfo, ProcessPriority, ProcessesSnapshot, TerminateResult,
};

pub struct ProcessesModule {
    active: AtomicBool,
    platform: Arc<dyn ProcessesPlatform>,
    context: RwLock<Option<ModuleContext>>,
    self_pid: u32,
}

impl ProcessesModule {
    pub fn new() -> Self {
        Self::with_platform(Arc::new(Win32ProcessesPlatform::new()), std::process::id())
    }

    pub fn with_platform(platform: Arc<dyn ProcessesPlatform>, self_pid: u32) -> Self {
        Self {
            active: AtomicBool::new(false),
            platform,
            context: RwLock::new(None),
            self_pid,
        }
    }

    pub fn snapshot(&self) -> Result<ProcessesSnapshot, AppError> {
        self.ensure_active()?;

        let raw_processes = self.platform.list_processes()?;
        let raw_ports = self.platform.list_port_bindings()?;

        Ok(build_snapshot(raw_processes, raw_ports, self.self_pid))
    }

    pub fn find_port_bindings(&self, port: u16) -> Result<Vec<PortBinding>, AppError> {
        self.ensure_active()?;
        if port == 0 {
            return Err(AppError::user(
                ErrorCode::InvalidInput,
                "Port number must be between 1 and 65535.",
            ));
        }

        let snapshot = self.snapshot()?;
        Ok(snapshot
            .ports
            .into_iter()
            .filter(|binding| binding.local_port == port)
            .collect())
    }

    pub fn terminate_process(
        &self,
        pid: u32,
        expected_name: &str,
    ) -> Result<TerminateResult, AppError> {
        self.ensure_active()?;

        let target_proc = self.find_live_process(pid)?;
        if let Err(err) = validate_mutation_target(
            pid,
            &target_proc.name,
            target_proc.exe_path.as_deref(),
            expected_name,
            self.self_pid,
        ) {
            self.record_audit(
                AuditEntry::new(
                    "processes",
                    "process.terminate",
                    format!("{} (PID {pid})", target_proc.name),
                    false,
                    AuditOutcome::Failed,
                )
                .with_error_code(err.code),
            );
            return Err(err);
        }

        match self.platform.terminate_process(pid) {
            Ok(()) => {
                self.record_audit(AuditEntry::new(
                    "processes",
                    "process.terminate",
                    format!("{} (PID {pid})", target_proc.name),
                    false,
                    AuditOutcome::Success,
                ));
                Ok(TerminateResult {
                    pid,
                    process_name: target_proc.name,
                })
            }
            Err(err) => {
                self.record_audit(
                    AuditEntry::new(
                        "processes",
                        "process.terminate",
                        format!("{} (PID {pid})", target_proc.name),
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
        priority: ProcessPriority,
    ) -> Result<(), AppError> {
        self.ensure_active()?;

        let target_proc = self.find_live_process(pid)?;
        if let Err(err) = validate_mutation_target(
            pid,
            &target_proc.name,
            target_proc.exe_path.as_deref(),
            expected_name,
            self.self_pid,
        ) {
            self.record_audit(
                AuditEntry::new(
                    "processes",
                    "process.priority",
                    format!(
                        "{} (PID {pid}) -> {}",
                        target_proc.name,
                        priority.display_label()
                    ),
                    false,
                    AuditOutcome::Failed,
                )
                .with_error_code(err.code),
            );
            return Err(err);
        }

        let prev_label = target_proc
            .priority
            .unwrap_or(ProcessPriority::Normal)
            .display_label();

        match self.platform.set_process_priority(pid, priority) {
            Ok(()) => {
                self.record_audit(
                    AuditEntry::new(
                        "processes",
                        "process.priority",
                        format!(
                            "{} (PID {pid}) -> {}",
                            target_proc.name,
                            priority.display_label()
                        ),
                        false,
                        AuditOutcome::Success,
                    )
                    .with_undo_hint(format!("Set PID {pid} priority back to {prev_label}")),
                );
                Ok(())
            }
            Err(err) => {
                self.record_audit(
                    AuditEntry::new(
                        "processes",
                        "process.priority",
                        format!(
                            "{} (PID {pid}) -> {}",
                            target_proc.name,
                            priority.display_label()
                        ),
                        false,
                        AuditOutcome::Failed,
                    )
                    .with_error_code(err.code),
                );
                Err(err)
            }
        }
    }

    pub fn reveal_process_folder(&self, pid: u32) -> Result<String, AppError> {
        self.ensure_active()?;

        let target_proc = self.find_live_process(pid)?;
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

    fn find_live_process(&self, pid: u32) -> Result<RawProcessInfo, AppError> {
        let processes = self.platform.list_processes()?;
        processes.into_iter().find(|p| p.pid == pid).ok_or_else(|| {
            AppError::user(
                ErrorCode::ProcessNotFound,
                format!("Process (PID {pid}) is no longer running."),
            )
        })
    }

    fn ensure_active(&self) -> Result<(), AppError> {
        if self.active.load(Ordering::SeqCst) {
            Ok(())
        } else {
            Err(AppError::module_disabled("Processes"))
        }
    }

    fn record_audit(&self, entry: AuditEntry) {
        let ctx = self.context.read().ok().and_then(|guard| guard.clone());
        if let Some(context) = ctx
            && let Ok(saved) = context.audit_log.record(entry)
        {
            context
                .event_bus
                .publish(CoreEvent::AuditEntryRecorded { entry: saved });
        }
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
        if let Ok(mut guard) = self.context.write() {
            *guard = Some(ctx.clone());
        }
        self.active.store(true, Ordering::SeqCst);
        Ok(())
    }

    fn stop(&self) -> Result<(), AppError> {
        self.active.store(false, Ordering::SeqCst);
        self.platform.reset_cache();
        if let Ok(mut guard) = self.context.write() {
            *guard = None;
        }
        Ok(())
    }

    fn health(&self) -> ModuleHealth {
        if self.active.load(Ordering::SeqCst) {
            ModuleHealth::Running
        } else {
            ModuleHealth::Disabled
        }
    }
}

fn build_snapshot(
    raw_processes: Vec<RawProcessInfo>,
    raw_ports: Vec<RawPortBinding>,
    self_pid: u32,
) -> ProcessesSnapshot {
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
            let process_name = owner
                .map(|p| p.name.clone())
                .unwrap_or_else(|| format!("PID {}", binding.pid));
            let exe_path = owner.and_then(|p| p.exe_path.clone());
            let access_limited = owner.map(|p| p.access_limited).unwrap_or(true);
            let assessment =
                assess_protection(binding.pid, &process_name, exe_path.as_deref(), self_pid);

            PortBinding {
                protocol: binding.protocol,
                local_addr: binding.local_addr,
                local_port: binding.local_port,
                state: binding.state,
                pid: binding.pid,
                process_name,
                exe_path,
                protected: assessment.protected,
                protected_reason: assessment.reason,
                access_limited,
            }
        })
        .collect();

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

    let mut access_limited_count: u32 = 0;
    let mut processes: Vec<ProcessInfo> = raw_processes
        .into_iter()
        .map(|raw| {
            if raw.access_limited {
                access_limited_count = access_limited_count.saturating_add(1);
            }
            let assessment =
                assess_protection(raw.pid, &raw.name, raw.exe_path.as_deref(), self_pid);
            let listening_ports = ports_by_pid
                .remove(&raw.pid)
                .map(|set| set.into_iter().collect())
                .unwrap_or_default();

            ProcessInfo {
                pid: raw.pid,
                parent_pid: raw.parent_pid,
                name: raw.name,
                exe_path: raw.exe_path,
                command_line: raw.command_line,
                cpu_tenths: raw.cpu_tenths,
                memory_kb: raw.memory_kb,
                priority: raw.priority,
                protected: assessment.protected,
                protected_reason: assessment.reason,
                access_limited: raw.access_limited,
                listening_ports,
            }
        })
        .collect();

    processes.sort_by(|a, b| {
        b.memory_kb
            .cmp(&a.memory_kb)
            .then_with(|| {
                a.name
                    .to_ascii_lowercase()
                    .cmp(&b.name.to_ascii_lowercase())
            })
            .then_with(|| a.pid.cmp(&b.pid))
    });

    ProcessesSnapshot {
        processes,
        ports,
        access_limited_count,
        captured_at: Utc::now().to_rfc3339(),
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Mutex;

    use tempfile::TempDir;

    use crate::core::audit::AuditLog;
    use crate::core::event_bus::EventBus;
    use crate::modules::processes::types::TransportProtocol;

    use super::*;

    struct MockProcessesPlatform {
        processes: Mutex<Vec<RawProcessInfo>>,
        ports: Mutex<Vec<RawPortBinding>>,
        terminated: Mutex<Vec<u32>>,
        priorities: Mutex<Vec<(u32, ProcessPriority)>>,
        revealed: Mutex<Vec<PathBuf>>,
        fail_terminate_permission: bool,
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
                        cpu_tenths: 5,
                        memory_kb: 4096,
                        priority: None,
                        access_limited: true,
                    },
                    RawProcessInfo {
                        pid: 1200,
                        parent_pid: Some(4),
                        name: "node.exe".to_string(),
                        exe_path: Some(r"C:\Program Files\nodejs\node.exe".to_string()),
                        command_line: Some("node server.js".to_string()),
                        cpu_tenths: 142,
                        memory_kb: 98_304,
                        priority: Some(ProcessPriority::Normal),
                        access_limited: false,
                    },
                    RawProcessInfo {
                        pid: 2400,
                        parent_pid: Some(1200),
                        name: "elevated.exe".to_string(),
                        exe_path: Some(r"C:\Tools\elevated.exe".to_string()),
                        command_line: None,
                        cpu_tenths: 0,
                        memory_kb: 16_384,
                        priority: Some(ProcessPriority::Normal),
                        access_limited: true,
                    },
                ]),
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
                priorities: Mutex::new(Vec::new()),
                revealed: Mutex::new(Vec::new()),
                fail_terminate_permission: false,
            }
        }
    }

    impl ProcessesPlatform for MockProcessesPlatform {
        fn list_processes(&self) -> Result<Vec<RawProcessInfo>, AppError> {
            Ok(self.processes.lock().unwrap().clone())
        }

        fn list_port_bindings(&self) -> Result<Vec<RawPortBinding>, AppError> {
            Ok(self.ports.lock().unwrap().clone())
        }

        fn terminate_process(&self, pid: u32) -> Result<(), AppError> {
            if self.fail_terminate_permission {
                return Err(AppError::permission("Access denied"));
            }
            self.terminated.lock().unwrap().push(pid);
            Ok(())
        }

        fn set_process_priority(
            &self,
            pid: u32,
            priority: ProcessPriority,
        ) -> Result<(), AppError> {
            self.priorities.lock().unwrap().push((pid, priority));
            Ok(())
        }

        fn reveal_path_in_explorer(&self, path: &Path) -> Result<(), AppError> {
            self.revealed.lock().unwrap().push(path.to_path_buf());
            Ok(())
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
            module.terminate_process(1200, "node.exe").unwrap_err().code,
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
        let err = module.terminate_process(4, "System").unwrap_err();
        assert_eq!(err.code, ErrorCode::ProtectedProcess);

        // Recycled PID mismatch refused
        let reuse_err = module.terminate_process(1200, "other.exe").unwrap_err();
        assert_eq!(reuse_err.code, ErrorCode::ProcessNotFound);

        // Missing PID returns ProcessNotFound
        let missing_err = module.terminate_process(77777, "gone.exe").unwrap_err();
        assert_eq!(missing_err.code, ErrorCode::ProcessNotFound);

        // Valid termination succeeds and logs AuditLog
        let res = module.terminate_process(1200, "node.exe").unwrap();
        assert_eq!(res.pid, 1200);
        assert_eq!(*platform.terminated.lock().unwrap(), vec![1200]);

        let entries = audit_log.recent(10).unwrap();
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].outcome, AuditOutcome::Success);
        assert_eq!(entries[0].action, "process.terminate");
        assert_eq!(entries[1].outcome, AuditOutcome::Failed);
        assert_eq!(entries[2].error_code, Some(ErrorCode::ProtectedProcess));
    }

    #[test]
    fn priority_change_and_reveal_folder_record_expected_actions() {
        let platform = Arc::new(MockProcessesPlatform::sample());
        let (module, _dir, audit_log) = setup_module(Arc::clone(&platform));

        module
            .set_process_priority(1200, "node.exe", ProcessPriority::BelowNormal)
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

        let err = module.terminate_process(2400, "elevated.exe").unwrap_err();
        assert_eq!(err.code, ErrorCode::PermissionDenied);

        let entries = audit_log.recent(5).unwrap();
        assert_eq!(entries[0].outcome, AuditOutcome::Failed);
        assert_eq!(entries[0].error_code, Some(ErrorCode::PermissionDenied));
    }
}
