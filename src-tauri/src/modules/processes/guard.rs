//! Protected-process and PID-reuse safety guard for the `processes` module.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::Path;

use crate::core::error::{AppError, ErrorCategory, ErrorCode};
use crate::core::platform::processes::{PinnedProcessIdentity, RawProcessInfo};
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

pub(crate) fn check_static_mutation_guards(
    pid: u32,
    trimmed_expected_name: &str,
    self_pid: u32,
) -> Result<(), AppError> {
    if trimmed_expected_name.is_empty() {
        return Err(AppError::user(
            ErrorCode::InvalidInput,
            "Expected process name is required to verify PID identity before modification.",
        ));
    }

    if pid == 0 || pid == 4 || pid == self_pid {
        let assessment = assess_protection(pid, trimmed_expected_name, None, self_pid, false);
        let reason = assessment
            .reason
            .unwrap_or_else(|| "Protected system process".to_string());
        return Err(AppError::new(
            ErrorCode::ProtectedProcess,
            ErrorCategory::Permission,
            format!(
                "Refused to modify protected process '{trimmed_expected_name}' (PID {pid}): {reason}"
            ),
            true,
        ));
    }

    Ok(())
}

pub(crate) fn creation_time_lte(parent: Option<&str>, child: Option<&str>) -> bool {
    match (parent, child) {
        (Some(p), Some(c)) => match (p.parse::<u64>(), c.parse::<u64>()) {
            (Ok(p_val), Ok(c_val)) => p_val <= c_val,
            _ => p <= c,
        },
        _ => true,
    }
}

pub(crate) fn compute_self_descendants(
    raw_processes: &[RawProcessInfo],
    self_pid: u32,
) -> HashSet<u32> {
    let by_pid: HashMap<u32, &RawProcessInfo> = raw_processes.iter().map(|p| (p.pid, p)).collect();
    let mut children_by_parent: HashMap<u32, Vec<&RawProcessInfo>> = HashMap::new();
    for proc in raw_processes {
        if let Some(parent_pid) = proc.parent_pid
            && parent_pid != proc.pid
        {
            children_by_parent.entry(parent_pid).or_default().push(proc);
        }
    }

    let mut descendants = HashSet::new();
    let mut queue = VecDeque::new();
    let self_ct = by_pid
        .get(&self_pid)
        .and_then(|p| p.creation_time.as_deref());
    queue.push_back((self_pid, self_ct));

    while let Some((parent_pid, parent_ct)) = queue.pop_front() {
        if let Some(children) = children_by_parent.get(&parent_pid) {
            for child in children {
                if child.pid == self_pid || descendants.contains(&child.pid) {
                    continue;
                }
                if !creation_time_lte(parent_ct, child.creation_time.as_deref()) {
                    continue;
                }
                descendants.insert(child.pid);
                queue.push_back((child.pid, child.creation_time.as_deref()));
            }
        }
    }

    descendants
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
        let syswow64_services_path = format!(r"{system_root}\SysWOW64\services.exe");
        let cmd_path = format!(r"{system_root}\System32\cmd.exe");
        let syswow64_cmd_path = format!(r"{system_root}\SysWOW64\cmd.exe");

        assert!(assess_protection(612, "PID 612", Some(&lsass_path), 9000, false).protected);
        assert!(
            assess_protection(614, "PID 614", Some(&syswow64_services_path), 9000, false).protected
        );
        assert!(!assess_protection(613, "cmd.exe", Some(&cmd_path), 9000, false).protected);
        assert!(
            !assess_protection(615, "cmd.exe", Some(&syswow64_cmd_path), 9000, false).protected
        );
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

    mod prop_tests {
        use proptest::prelude::*;

        use super::*;

        fn normalize_oracle_path(raw: &str) -> String {
            let without_verbatim = if raw
                .get(..8)
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case(r"\\?\unc\"))
            {
                format!(r"\\{}", &raw[8..])
            } else {
                raw.strip_prefix(r"\\?\").unwrap_or(raw).to_string()
            };
            without_verbatim
                .replace('/', "\\")
                .trim()
                .to_ascii_lowercase()
        }

        fn oracle_is_windows_system_dir(normalized_lower_path: &str) -> bool {
            let matches_env_root = std::env::var_os("SystemRoot")
                .or_else(|| std::env::var_os("WINDIR"))
                .filter(|v| !v.is_empty())
                .is_some_and(|root| {
                    let root_raw = root.to_string_lossy();
                    let root_no_verbatim = if root_raw
                        .get(..8)
                        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(r"\\?\unc\"))
                    {
                        format!(r"\\{}", &root_raw[8..])
                    } else {
                        root_raw
                            .strip_prefix(r"\\?\")
                            .unwrap_or(&root_raw)
                            .to_string()
                    };
                    let root_norm = root_no_verbatim
                        .replace('/', "\\")
                        .trim_end_matches('\\')
                        .to_ascii_lowercase();
                    !root_norm.is_empty()
                        && (normalized_lower_path.starts_with(&format!("{root_norm}\\system32\\"))
                            || normalized_lower_path
                                .starts_with(&format!("{root_norm}\\syswow64\\")))
                });

            matches_env_root
                || normalized_lower_path.contains("\\windows\\system32\\")
                || normalized_lower_path.contains("\\windows\\syswow64\\")
        }

        fn apply_ascii_case(input: &str, mask: u64) -> String {
            input
                .chars()
                .enumerate()
                .map(|(idx, ch)| {
                    if ch.is_ascii_alphabetic() {
                        if ((mask >> (idx % 64)) & 1) == 1 {
                            ch.to_ascii_uppercase()
                        } else {
                            ch.to_ascii_lowercase()
                        }
                    } else {
                        ch
                    }
                })
                .collect()
        }

        fn process_name_strategy() -> impl Strategy<Value = String> {
            prop_oneof![
                3 => (
                    0_usize..PROTECTED_PROCESS_NAMES.len(),
                    any::<u64>(),
                    0_usize..=2,
                    0_usize..=2,
                )
                    .prop_map(|(idx, mask, pad_l, pad_r)| {
                        let base = apply_ascii_case(PROTECTED_PROCESS_NAMES[idx], mask);
                        format!("{}{}{}", " ".repeat(pad_l), base, " ".repeat(pad_r))
                    }),
                4 => (
                    prop::sample::select(vec![
                        "node.exe",
                        "python.exe",
                        "code.exe",
                        "cmd.exe",
                        "PID 612",
                        "cargo.exe",
                    ]),
                    any::<u64>(),
                    0_usize..=1,
                    0_usize..=1,
                )
                    .prop_map(|(name, mask, pad_l, pad_r)| {
                        let base = apply_ascii_case(name, mask);
                        format!("{}{}{}", " ".repeat(pad_l), base, " ".repeat(pad_r))
                    }),
                2 => prop::collection::vec(
                    prop_oneof![
                        prop::char::range('a', 'z'),
                        prop::char::range('A', 'Z'),
                        prop::char::range('0', '9'),
                        Just('.'),
                        Just('_'),
                        Just(' '),
                    ],
                    0..=20,
                )
                .prop_map(|chars| chars.into_iter().collect()),
            ]
        }

        fn exe_path_strategy() -> impl Strategy<Value = Option<String>> {
            prop_oneof![
                3 => Just(None),
                3 => (
                    0_usize..PROTECTED_PROCESS_NAMES.len(),
                    any::<bool>(),
                    any::<bool>(),
                    any::<bool>(),
                    any::<u64>(),
                )
                    .prop_map(|(idx, use_wow64, verbatim, forward_slash, mask)| {
                        let system_root = std::env::var("SystemRoot")
                            .or_else(|_| std::env::var("WINDIR"))
                            .unwrap_or_else(|_| r"C:\Windows".to_string());
                        let subdir = if use_wow64 { "SysWOW64" } else { "System32" };
                        let sep = if forward_slash && !verbatim { "/" } else { "\\" };
                        let prefix = if verbatim { r"\\?\" } else { "" };
                        let raw = format!(
                            "{prefix}{system_root}{sep}{subdir}{sep}{}",
                            PROTECTED_PROCESS_NAMES[idx]
                        );
                        Some(apply_ascii_case(&raw, mask))
                    }),
                2 => prop::sample::select(vec![
                    r"C:\Windows\System32\cmd.exe".to_string(),
                    r"C:\Program Files\nodejs\node.exe".to_string(),
                    r"C:\Users\Demo\lsass.exe".to_string(),
                    r"D:\Tools\services.exe".to_string(),
                ])
                .prop_map(Some),
                1 => any::<String>().prop_map(Some),
            ]
        }

        fn creation_time_strategy() -> impl Strategy<Value = Option<String>> {
            prop_oneof![
                3 => Just(None),
                3 => prop::sample::select(vec![
                    "100".to_string(),
                    "200".to_string(),
                    " 100 ".to_string(),
                    "   ".to_string(),
                    "133500000000000000".to_string(),
                ])
                .prop_map(Some),
                2 => (0_u64..10_000).prop_map(|n| Some(n.to_string())),
            ]
        }

        proptest! {
            #![proptest_config(ProptestConfig {
                failure_persistence: None,
                cases: 256,
                ..ProptestConfig::default()
            })]

            #[test]
            fn prop_protection_totality_and_identity_soundness(
                self_pid in prop_oneof![Just(9000_u32), 100_u32..50_000],
                pid_mode in 0_u8..=6,
                raw_pid in 1_u32..=65_535,
                name in process_name_strategy(),
                exe_path in exe_path_strategy(),
                creation_time in creation_time_strategy(),
                is_self_descendant in any::<bool>(),
                expected_name_mode in 0_u8..=4,
                expected_name_case in any::<u64>(),
                alt_expected_name in process_name_strategy(),
                expected_ct_mode in 0_u8..=4,
                alt_expected_ct in creation_time_strategy(),
            ) {
                let pid = match pid_mode {
                    0 => 0,
                    1 => 4,
                    2 => self_pid,
                    _ => raw_pid,
                };

                let expected_name = match expected_name_mode {
                    0 | 1 => apply_ascii_case(&name, expected_name_case),
                    2 => format!("  {}  ", apply_ascii_case(&name, expected_name_case)),
                    3 => "   ".to_string(),
                    _ => alt_expected_name,
                };

                let expected_creation_time = match expected_ct_mode {
                    0 => None,
                    1 => creation_time.clone(),
                    2 => Some("999999999".to_string()),
                    3 => Some("   ".to_string()),
                    _ => alt_expected_ct,
                };

                let target = PinnedProcessIdentity {
                    pid,
                    name: name.clone(),
                    exe_path: exe_path.clone(),
                    creation_time: creation_time.clone(),
                    is_self_descendant,
                };

                let assessment = assess_protection(
                    target.pid,
                    &target.name,
                    target.exe_path.as_deref(),
                    self_pid,
                    target.is_self_descendant,
                );
                let res = validate_mutation_target(
                    &target,
                    &expected_name,
                    expected_creation_time.as_deref(),
                    self_pid,
                );

                let protected_by_name =
                    PROTECTED_PROCESS_NAMES.contains(&name.trim().to_ascii_lowercase().as_str());
                let protected_by_path = exe_path.as_deref().is_some_and(|path| {
                    let lower = normalize_oracle_path(path);
                    let file_name = lower.rsplit('\\').next().unwrap_or("");
                    PROTECTED_PROCESS_NAMES.contains(&file_name)
                        && oracle_is_windows_system_dir(&lower)
                });
                let expected_protected = pid == 0
                    || pid == 4
                    || pid == self_pid
                    || is_self_descendant
                    || protected_by_name
                    || protected_by_path;

                prop_assert_eq!(assessment.protected, expected_protected);

                if expected_protected {
                    let err = res.expect_err("protected process must always be rejected");
                    prop_assert_eq!(err.code, ErrorCode::ProtectedProcess);
                    return Ok(());
                }

                let exp_name_norm = expected_name.trim().to_ascii_lowercase();
                let actual_name_norm = target.name.trim().to_ascii_lowercase();
                let exp_ct_norm = expected_creation_time
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                let actual_ct_norm = target
                    .creation_time
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty());

                match res {
                    Ok(()) => {
                        prop_assert!(!expected_protected);
                        prop_assert!(!exp_name_norm.is_empty());
                        prop_assert_eq!(exp_name_norm, actual_name_norm);
                        if let Some(exp_ct) = exp_ct_norm {
                            prop_assert_eq!(actual_ct_norm, Some(exp_ct));
                        }
                    }
                    Err(err) => {
                        if exp_name_norm.is_empty() {
                            prop_assert_eq!(err.code, ErrorCode::InvalidInput);
                        } else if exp_name_norm != actual_name_norm {
                            prop_assert_eq!(err.code, ErrorCode::ProcessNotFound);
                        } else {
                            let exp_ct = exp_ct_norm.expect(
                                "non-protected target with matching name must only fail on creation_time mismatch",
                            );
                            prop_assert_ne!(actual_ct_norm, Some(exp_ct));
                            prop_assert_eq!(err.code, ErrorCode::ProcessNotFound);
                        }
                    }
                }
            }
        }
    }
}
