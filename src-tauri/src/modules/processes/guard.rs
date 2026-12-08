//! Protected-process and PID-reuse safety guard for the `processes` module.

use std::path::Path;

use crate::core::error::{AppError, ErrorCategory, ErrorCode};
use crate::core::platform::processes::PinnedProcessIdentity;
use crate::core::platform::strip_verbatim_prefix;

/// Core Windows system processes that must never be terminated or reprioritized by Caliber.
const PROTECTED_PROCESS_NAMES: [&str; 16] = [
    "system",
    "system idle process",
    "secure system",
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
    "sihost.exe",
    "msmpeng.exe",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProtectionAssessment {
    pub protected: bool,
    pub reason: Option<String>,
}

fn is_in_windows_system_dir(normalized_lower_path: &str) -> bool {
    if let Some(root) = std::env::var_os("SystemRoot")
        .or_else(|| std::env::var_os("WINDIR"))
        .filter(|v| !v.is_empty())
    {
        let root_str = strip_verbatim_prefix(Path::new(&root))
            .replace('/', "\\")
            .trim_end_matches('\\')
            .to_ascii_lowercase();
        if !root_str.is_empty() {
            let sys32 = format!("{root_str}\\system32\\");
            let syswow64 = format!("{root_str}\\syswow64\\");
            if normalized_lower_path.starts_with(&sys32)
                || normalized_lower_path.starts_with(&syswow64)
            {
                return true;
            }
        }
    }

    normalized_lower_path.contains("\\windows\\system32\\")
        || normalized_lower_path.contains("\\windows\\syswow64\\")
}

/// Evaluates whether a process must be shielded from termination or priority changes.
pub fn assess_protection(
    pid: u32,
    name: &str,
    exe_path: Option<&str>,
    self_pid: u32,
    is_self_descendant: bool,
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

    if is_self_descendant {
        return ProtectionAssessment {
            protected: true,
            reason: Some("Caliber runtime helper process".to_string()),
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
        let lower_path = strip_verbatim_prefix(Path::new(path))
            .replace('/', "\\")
            .trim()
            .to_ascii_lowercase();
        let file_name = lower_path.rsplit('\\').next().unwrap_or("");
        if PROTECTED_PROCESS_NAMES.contains(&file_name) && is_in_windows_system_dir(&lower_path) {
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

/// Validates that a pinned mutation target is neither protected nor recycled to a different
/// image name or creation timestamp.
pub fn validate_mutation_target(
    identity: &PinnedProcessIdentity,
    expected_name: &str,
    expected_creation_time: Option<&str>,
    self_pid: u32,
) -> Result<(), AppError> {
    let assessment = assess_protection(
        identity.pid,
        &identity.name,
        identity.exe_path.as_deref(),
        self_pid,
        identity.is_self_descendant,
    );
    if assessment.protected {
        let reason = assessment
            .reason
            .unwrap_or_else(|| "Protected system process".to_string());
        return Err(AppError::new(
            ErrorCode::ProtectedProcess,
            ErrorCategory::Permission,
            format!(
                "Refused to modify protected process '{}' (PID {}): {reason}",
                identity.name, identity.pid
            ),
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
    let actual_norm = identity.name.trim().to_ascii_lowercase();
    if expected_norm != actual_norm {
        return Err(AppError::user(
            ErrorCode::ProcessNotFound,
            format!(
                "PID {} no longer belongs to '{expected_name}' (now '{}'). Refresh the list and retry.",
                identity.pid, identity.name
            ),
        ));
    }

    if let Some(expected_ct) = expected_creation_time
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        match identity
            .creation_time
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(actual_ct) if actual_ct == expected_ct => {}
            Some(_) => {
                return Err(AppError::user(
                    ErrorCode::ProcessNotFound,
                    format!(
                        "PID {} was reused by a newer instance of '{}'. Refresh the list and retry.",
                        identity.pid, identity.name
                    ),
                ));
            }
            None => {
                return Err(AppError::user(
                    ErrorCode::ProcessNotFound,
                    format!(
                        "Unable to verify start time for '{}' (PID {}). Refresh the list and retry.",
                        identity.name, identity.pid
                    ),
                ));
            }
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn identity(
        pid: u32,
        name: &str,
        exe_path: Option<&str>,
        creation_time: Option<&str>,
        is_self_descendant: bool,
    ) -> PinnedProcessIdentity {
        PinnedProcessIdentity {
            pid,
            name: name.to_string(),
            exe_path: exe_path.map(ToString::to_string),
            creation_time: creation_time.map(ToString::to_string),
            is_self_descendant,
        }
    }

    #[test]
    fn shields_kernel_self_and_critical_windows_processes() {
        assert!(assess_protection(0, "System Idle Process", None, 9000, false).protected);
        assert!(assess_protection(4, "System", None, 9000, false).protected);
        assert!(assess_protection(9000, "caliber.exe", None, 9000, false).protected);
        assert!(
            assess_protection(
                612,
                "LSASS.EXE",
                Some("C:\\Windows\\System32\\lsass.exe"),
                9000,
                false,
            )
            .protected
        );
        assert!(assess_protection(700, "csrss.exe", None, 9000, false).protected);
        assert!(assess_protection(800, "wininit.exe", None, 9000, false).protected);
        assert!(assess_protection(900, "services.exe", None, 9000, false).protected);
        assert!(assess_protection(950, "winlogon.exe", None, 9000, false).protected);
    }

    #[test]
    fn permits_normal_developer_processes() {
        let result = assess_protection(
            4242,
            "node.exe",
            Some("C:\\Program Files\\nodejs\\node.exe"),
            9000,
            false,
        );
        assert!(!result.protected);
        assert!(result.reason.is_none());
    }

    #[test]
    fn rejects_pid_reuse_when_expected_name_differs() {
        let target = identity(
            4242,
            "python.exe",
            Some("C:\\Python\\python.exe"),
            Some("100"),
            false,
        );
        let err = validate_mutation_target(&target, "node.exe", Some("100"), 9000).unwrap_err();
        assert_eq!(err.code, ErrorCode::ProcessNotFound);
    }

    #[test]
    fn rejects_empty_expected_name_to_enforce_pid_reuse_guard() {
        let target = identity(
            4242,
            "node.exe",
            Some("C:\\Program Files\\nodejs\\node.exe"),
            Some("100"),
            false,
        );
        let err = validate_mutation_target(&target, "   ", Some("100"), 9000).unwrap_err();
        assert_eq!(err.code, ErrorCode::InvalidInput);
    }

    #[test]
    fn rejects_protected_process_with_protected_error_code() {
        let target = identity(4, "System", None, None, false);
        let err = validate_mutation_target(&target, "System", None, 9000).unwrap_err();
        assert_eq!(err.code, ErrorCode::ProtectedProcess);
    }

    #[test]
    fn protects_self_descendants_and_expanded_critical_system_names() {
        assert!(assess_protection(401, "msmpeng.exe", None, 9000, false).protected);
        assert!(assess_protection(402, "sihost.exe", None, 9000, false).protected);
        assert!(assess_protection(403, "Secure System", None, 9000, false).protected);

        let child = PinnedProcessIdentity {
            pid: 9123,
            name: "msedgewebview2.exe".to_string(),
            exe_path: Some(
                r"C:\Program Files (x86)\Microsoft\EdgeWebView\msedgewebview2.exe".to_string(),
            ),
            creation_time: Some("1000".to_string()),
            is_self_descendant: true,
        };
        let err =
            validate_mutation_target(&child, "msedgewebview2.exe", Some("1000"), 9000).unwrap_err();
        assert_eq!(err.code, ErrorCode::ProtectedProcess);
    }

    #[test]
    fn exe_path_fallback_catches_systemroot_critical_binary_when_name_is_pid_fallback() {
        let system_root = std::env::var("SystemRoot")
            .or_else(|_| std::env::var("WINDIR"))
            .unwrap_or_else(|_| r"C:\Windows".to_string());
        let lsass_path = format!(r"\\?\{system_root}\System32\lsass.exe");
        let cmd_path = format!(r"{system_root}\System32\cmd.exe");

        assert!(assess_protection(612, "PID 612", Some(&lsass_path), 9000, false).protected);
        assert!(!assess_protection(613, "cmd.exe", Some(&cmd_path), 9000, false).protected);
    }

    #[test]
    fn rejects_same_name_pid_reuse_and_missing_actual_creation_time_when_expected_supplied() {
        let newer = PinnedProcessIdentity {
            pid: 4242,
            name: "node.exe".to_string(),
            exe_path: Some(r"C:\Program Files\nodejs\node.exe".to_string()),
            creation_time: Some("200".to_string()),
            is_self_descendant: false,
        };
        let reuse_err =
            validate_mutation_target(&newer, "node.exe", Some("100"), 9000).unwrap_err();
        assert_eq!(reuse_err.code, ErrorCode::ProcessNotFound);

        let missing_ct = PinnedProcessIdentity {
            pid: 4242,
            name: "node.exe".to_string(),
            exe_path: Some(r"C:\Program Files\nodejs\node.exe".to_string()),
            creation_time: None,
            is_self_descendant: false,
        };
        let missing_err =
            validate_mutation_target(&missing_ct, "node.exe", Some("100"), 9000).unwrap_err();
        assert_eq!(missing_err.code, ErrorCode::ProcessNotFound);
    }
}
