//! Protected-process and PID-reuse safety guard for the `processes` module.

use crate::core::error::{AppError, ErrorCode};

/// Core Windows system processes that must never be terminated or reprioritized by Caliber.
const PROTECTED_PROCESS_NAMES: [&str; 13] = [
    "system",
    "system idle process",
    "registry",
    "memory compression",
    "smss.exe",
    "csrss.exe",
    "wininit.exe",
    "services.exe",
    "lsass.exe",
    "winlogon.exe",
    "lsm.exe",
    "fontdrvhost.exe",
    "dwm.exe",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProtectionAssessment {
    pub protected: bool,
    pub reason: Option<String>,
}

/// Evaluates whether a process must be shielded from termination or priority changes.
pub fn assess_protection(
    pid: u32,
    name: &str,
    exe_path: Option<&str>,
    self_pid: u32,
) -> ProtectionAssessment {
    if pid == 0 || pid == 4 {
        return ProtectionAssessment {
            protected: true,
            reason: Some("Core Windows kernel process".to_string()),
        };
    }

    if pid == self_pid {
        return ProtectionAssessment {
            protected: true,
            reason: Some("Current Caliber process".to_string()),
        };
    }

    let normalized_name = name.trim().to_ascii_lowercase();
    if PROTECTED_PROCESS_NAMES.contains(&normalized_name.as_str()) {
        return ProtectionAssessment {
            protected: true,
            reason: Some(format!("Critical Windows system process ({})", name.trim())),
        };
    }

    if let Some(path) = exe_path {
        let lower_path = path.replace('/', "\\").to_ascii_lowercase();
        let file_name = lower_path.rsplit('\\').next().unwrap_or("");
        if PROTECTED_PROCESS_NAMES.contains(&file_name)
            && (lower_path.contains("\\windows\\system32\\")
                || lower_path.contains("\\windows\\syswow64\\"))
        {
            return ProtectionAssessment {
                protected: true,
                reason: Some("Critical Windows system binary".to_string()),
            };
        }
    }

    ProtectionAssessment {
        protected: false,
        reason: None,
    }
}

/// Validates that a mutation target is neither protected nor recycled to a different image name.
pub fn validate_mutation_target(
    pid: u32,
    actual_name: &str,
    exe_path: Option<&str>,
    expected_name: &str,
    self_pid: u32,
) -> Result<(), AppError> {
    let assessment = assess_protection(pid, actual_name, exe_path, self_pid);
    if assessment.protected {
        let reason = assessment
            .reason
            .unwrap_or_else(|| "Protected system process".to_string());
        return Err(AppError::new(
            ErrorCode::ProtectedProcess,
            crate::core::error::ErrorCategory::Permission,
            format!("Refused to modify protected process '{actual_name}' (PID {pid}): {reason}"),
            true,
        ));
    }

    let expected_norm = expected_name.trim().to_ascii_lowercase();
    if expected_norm.is_empty() {
        return Err(AppError::user(
            ErrorCode::InvalidInput,
            "Expected process name is required to verify PID identity before modification.",
        ));
    }
    let actual_norm = actual_name.trim().to_ascii_lowercase();
    if expected_norm != actual_norm {
        return Err(AppError::user(
            ErrorCode::ProcessNotFound,
            format!(
                "PID {pid} no longer belongs to '{expected_name}' (now '{actual_name}'). Refresh the list and retry."
            ),
        ));
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shields_kernel_self_and_critical_windows_processes() {
        assert!(assess_protection(0, "System Idle Process", None, 9000).protected);
        assert!(assess_protection(4, "System", None, 9000).protected);
        assert!(assess_protection(9000, "caliber.exe", None, 9000).protected);
        assert!(
            assess_protection(
                612,
                "LSASS.EXE",
                Some("C:\\Windows\\System32\\lsass.exe"),
                9000
            )
            .protected
        );
        assert!(assess_protection(700, "csrss.exe", None, 9000).protected);
        assert!(assess_protection(800, "wininit.exe", None, 9000).protected);
        assert!(assess_protection(900, "services.exe", None, 9000).protected);
        assert!(assess_protection(950, "winlogon.exe", None, 9000).protected);
    }

    #[test]
    fn permits_normal_developer_processes() {
        let result = assess_protection(
            4242,
            "node.exe",
            Some("C:\\Program Files\\nodejs\\node.exe"),
            9000,
        );
        assert!(!result.protected);
        assert!(result.reason.is_none());
    }

    #[test]
    fn rejects_pid_reuse_when_expected_name_differs() {
        let err = validate_mutation_target(
            4242,
            "python.exe",
            Some("C:\\Python\\python.exe"),
            "node.exe",
            9000,
        )
        .unwrap_err();
        assert_eq!(err.code, ErrorCode::ProcessNotFound);
    }

    #[test]
    fn rejects_empty_expected_name_to_enforce_pid_reuse_guard() {
        let err = validate_mutation_target(
            4242,
            "node.exe",
            Some("C:\\Program Files\\nodejs\\node.exe"),
            "   ",
            9000,
        )
        .unwrap_err();
        assert_eq!(err.code, ErrorCode::InvalidInput);
    }

    #[test]
    fn rejects_protected_process_with_protected_error_code() {
        let err = validate_mutation_target(4, "System", None, "System", 9000).unwrap_err();
        assert_eq!(err.code, ErrorCode::ProtectedProcess);
    }
}
