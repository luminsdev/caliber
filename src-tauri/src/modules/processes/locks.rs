//! Pure-Rust file/folder candidate scanner and holder ranking for File Locks.
//!
//! Normalizes pasted paths, walks directories under strict entry/depth budgets
//! without hydrating cloud placeholders or following symlinks/junctions, and
//! ranks candidate files into at most 64 paths for a single Restart Manager call.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use crate::core::error::{AppError, ErrorCode};
use crate::core::platform::reparse::is_cloud_or_reparse_path;
#[cfg(test)]
use crate::core::platform::reparse::is_cloud_or_reparse_with_tag;
use crate::core::platform::restart_manager::RawLockHolder;
use crate::core::platform::{is_unc_or_device_path, strip_verbatim_prefix};
use crate::modules::processes::types::{FileLockHolder, LockAppType};

pub const MAX_INPUT_PATHS: usize = 64;
pub const MAX_LOCK_CANDIDATE_FILES: usize = 64;
pub const MAX_DIR_SCAN_ENTRIES: usize = 2_000;
pub const MAX_DIR_SCAN_DEPTH: usize = 8;

const PRIORITY_LOCK_EXTENSIONS: [&str; 28] = [
    "exe", "dll", "node", "pyd", "so", "pdb", "lib", "rlib", "rmeta", "lock", "lck", "pid", "db",
    "db-wal", "db-shm", "sqlite", "sqlite3", "ldb", "sst", "log", "pack", "idx", "msi", "cab",
    "vhdx", "jar", "class", "tmp",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LockCandidatePlan {
    pub queried_paths: Vec<String>,
    pub selected_files: Vec<String>,
    pub discovered_file_count: u32,
    pub truncated: bool,
    pub reparse_skipped_count: u32,
    pub missing_paths: Vec<String>,
    pub has_directory_input: bool,
}

#[derive(Debug, Clone)]
struct CandidateFile {
    tier: u8,
    modified_nanos: u128,
    clean_path: String,
    clean_path_lower: String,
}

#[cfg(test)]
pub(crate) fn is_reparse_or_cloud_attributes(attrs: u32) -> bool {
    is_cloud_or_reparse_with_tag(false, false, attrs, || None)
}

fn is_reparse_or_cloud(path: &Path, meta: &fs::Metadata) -> bool {
    is_cloud_or_reparse_path(path, meta)
}

fn is_priority_lock_extension(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    let lower = ext.to_ascii_lowercase();
    PRIORITY_LOCK_EXTENSIONS.contains(&lower.as_str())
}

fn modified_nanos(meta: &fs::Metadata) -> u128 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos())
}

fn clean_candidate_path(path: &Path) -> String {
    let resolved = fs::canonicalize(path)
        .or_else(|_| std::path::absolute(path))
        .unwrap_or_else(|_| path.to_path_buf());
    strip_verbatim_prefix(&resolved)
}

fn normalize_input_path(raw: &str) -> Result<Option<String>, AppError> {
    if raw.chars().any(|ch| matches!(ch, '\0' | '\r' | '\n')) {
        return Err(AppError::user(
            ErrorCode::InvalidInput,
            "File or folder path contains invalid control characters.",
        ));
    }
    let mut s = raw.trim();
    if s.len() >= 2
        && ((s.starts_with('"') && s.ends_with('"')) || (s.starts_with('\'') && s.ends_with('\'')))
    {
        s = s[1..s.len() - 1].trim();
    }
    if s.is_empty() {
        return Ok(None);
    }
    if is_unc_or_device_path(Path::new(s)) {
        return Err(AppError::user(
            ErrorCode::InvalidInput,
            "Network (UNC) and Windows device paths cannot be inspected for file locks.",
        ));
    }
    Ok(Some(s.to_string()))
}

pub fn collect_lock_candidates(raw_paths: &[String]) -> Result<LockCandidatePlan, AppError> {
    if raw_paths.is_empty() {
        return Err(AppError::user(
            ErrorCode::InvalidInput,
            "Enter at least one file or folder path to inspect locks.",
        ));
    }
    if raw_paths.len() > MAX_INPUT_PATHS {
        return Err(AppError::user(
            ErrorCode::InvalidInput,
            format!("At most {MAX_INPUT_PATHS} paths can be inspected in a single lock check."),
        ));
    }

    let mut normalized_inputs: Vec<String> = Vec::with_capacity(raw_paths.len());
    let mut seen_inputs: HashSet<String> = HashSet::with_capacity(raw_paths.len());
    for raw in raw_paths {
        let Some(clean) = normalize_input_path(raw)? else {
            continue;
        };
        let key = clean.replace('/', "\\").to_ascii_lowercase();
        if seen_inputs.insert(key) {
            normalized_inputs.push(clean);
        }
    }

    if normalized_inputs.is_empty() {
        return Err(AppError::user(
            ErrorCode::InvalidInput,
            "Enter at least one non-empty file or folder path to inspect locks.",
        ));
    }

    let mut missing_paths: Vec<String> = Vec::new();
    let mut candidates: Vec<CandidateFile> = Vec::new();
    let mut reparse_skipped_count: u32 = 0;
    let mut has_directory_input = false;
    let mut walk_truncated = false;
    let mut total_dir_entries_visited: usize = 0;

    for input in &normalized_inputs {
        let input_path = Path::new(input);
        match fs::symlink_metadata(input_path) {
            Err(err) if err.kind() == ErrorKind::NotFound => {
                missing_paths.push(input.clone());
            }
            Err(_) => {
                // Non-NotFound error (e.g., exclusively locked or restricted metadata):
                // still register as an explicit Tier 0 candidate so Restart Manager can inspect it.
                let clean = clean_candidate_path(input_path);
                let clean_lower = clean.to_ascii_lowercase();
                candidates.push(CandidateFile {
                    tier: 0,
                    modified_nanos: 0,
                    clean_path: clean,
                    clean_path_lower: clean_lower,
                });
            }
            Ok(meta) => {
                if is_reparse_or_cloud(input_path, &meta) {
                    reparse_skipped_count = reparse_skipped_count.saturating_add(1);
                    continue;
                }
                if meta.is_file() {
                    let clean = clean_candidate_path(input_path);
                    let clean_lower = clean.to_ascii_lowercase();
                    candidates.push(CandidateFile {
                        tier: 0,
                        modified_nanos: modified_nanos(&meta),
                        clean_path: clean,
                        clean_path_lower: clean_lower,
                    });
                } else if meta.is_dir() {
                    has_directory_input = true;
                    let mut queue: VecDeque<(PathBuf, usize)> = VecDeque::new();
                    queue.push_back((input_path.to_path_buf(), 0));

                    while let Some((dir_path, depth)) = queue.pop_front() {
                        let Ok(read_dir) = fs::read_dir(&dir_path) else {
                            continue;
                        };
                        for entry_res in read_dir {
                            if total_dir_entries_visited >= MAX_DIR_SCAN_ENTRIES {
                                walk_truncated = true;
                                break;
                            }
                            let Ok(entry) = entry_res else {
                                continue;
                            };
                            total_dir_entries_visited += 1;

                            let entry_path = entry.path();
                            let Ok(entry_meta) = fs::symlink_metadata(&entry_path) else {
                                continue;
                            };
                            if is_reparse_or_cloud(&entry_path, &entry_meta) {
                                reparse_skipped_count = reparse_skipped_count.saturating_add(1);
                                continue;
                            }

                            if entry_meta.is_dir() {
                                if depth < MAX_DIR_SCAN_DEPTH {
                                    queue.push_back((entry_path, depth + 1));
                                } else {
                                    walk_truncated = true;
                                }
                            } else if entry_meta.is_file() {
                                let tier = if is_priority_lock_extension(&entry_path) {
                                    1
                                } else {
                                    2
                                };
                                let clean = clean_candidate_path(&entry_path);
                                let clean_lower = clean.to_ascii_lowercase();
                                candidates.push(CandidateFile {
                                    tier,
                                    modified_nanos: modified_nanos(&entry_meta),
                                    clean_path: clean,
                                    clean_path_lower: clean_lower,
                                });
                            }
                        }

                        if total_dir_entries_visited >= MAX_DIR_SCAN_ENTRIES {
                            walk_truncated = true;
                            break;
                        }
                    }
                }
            }
        }
    }

    if missing_paths.len() == normalized_inputs.len() {
        return Err(AppError::user(
            ErrorCode::InvalidInput,
            "The specified file or folder does not exist.",
        ));
    }

    candidates.sort_by(|a, b| {
        a.tier
            .cmp(&b.tier)
            .then_with(|| b.modified_nanos.cmp(&a.modified_nanos))
            .then_with(|| a.clean_path_lower.cmp(&b.clean_path_lower))
    });

    let mut deduped: Vec<CandidateFile> = Vec::with_capacity(candidates.len());
    let mut seen_candidates: HashSet<String> = HashSet::with_capacity(candidates.len());
    for candidate in candidates {
        if seen_candidates.insert(candidate.clean_path_lower.clone()) {
            deduped.push(candidate);
        }
    }

    let discovered_file_count = u32::try_from(deduped.len()).unwrap_or(u32::MAX);
    let selected_files: Vec<String> = deduped
        .iter()
        .take(MAX_LOCK_CANDIDATE_FILES)
        .map(|c| c.clean_path.clone())
        .collect();
    let truncated = walk_truncated || deduped.len() > selected_files.len();

    Ok(LockCandidatePlan {
        queried_paths: normalized_inputs,
        selected_files,
        discovered_file_count,
        truncated,
        reparse_skipped_count,
        missing_paths,
        has_directory_input,
    })
}

pub fn dedup_raw_lock_holders(raw: Vec<RawLockHolder>) -> Vec<RawLockHolder> {
    let mut deduped: Vec<RawLockHolder> = Vec::with_capacity(raw.len());
    let mut indices_by_pid: HashMap<u32, Vec<usize>> = HashMap::with_capacity(raw.len());

    for item in raw {
        let matching_idx = indices_by_pid.get(&item.pid).and_then(|indices| {
            // Prefer exact `(pid, Some(start_time))` matches before merging with a `None` start time,
            // and never merge two distinct non-None start times for the same PID so PID-reuse
            // filtering can drop the exited instance without hiding the live one.
            if let Some(start_time) = item.process_start_time
                && let Some(&idx) = indices
                    .iter()
                    .find(|&&idx| deduped[idx].process_start_time == Some(start_time))
            {
                return Some(idx);
            }
            indices.iter().copied().find(|&idx| {
                matches!(
                    (deduped[idx].process_start_time, item.process_start_time),
                    (None, _) | (_, None)
                )
            })
        });

        match matching_idx {
            None => {
                let idx = deduped.len();
                indices_by_pid.entry(item.pid).or_default().push(idx);
                deduped.push(item);
            }
            Some(idx) => {
                let existing = &mut deduped[idx];
                if existing.app_name.is_empty() && !item.app_name.is_empty() {
                    existing.app_name = item.app_name;
                }
                if existing.service_short_name.is_none() && item.service_short_name.is_some() {
                    existing.service_short_name = item.service_short_name;
                }
                if existing.app_type == LockAppType::Unknown
                    && item.app_type != LockAppType::Unknown
                {
                    existing.app_type = item.app_type;
                }
                if existing.process_start_time.is_none() && item.process_start_time.is_some() {
                    existing.process_start_time = item.process_start_time;
                }
                existing.restartable = existing.restartable || item.restartable;
            }
        }
    }

    deduped
}

fn cmp_ascii_case_insensitive(a: &str, b: &str) -> Ordering {
    a.bytes()
        .map(|b| b.to_ascii_lowercase())
        .cmp(b.bytes().map(|b| b.to_ascii_lowercase()))
}

pub fn sort_file_lock_holders(holders: &mut [FileLockHolder]) {
    holders.sort_by(|a, b| {
        let a_restricted = a.protected || a.access_limited;
        let b_restricted = b.protected || b.access_limited;
        a_restricted
            .cmp(&b_restricted)
            .then_with(|| cmp_ascii_case_insensitive(&a.process_name, &b.process_name))
            .then_with(|| a.pid.cmp(&b.pid))
    });
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tempfile::TempDir;

    use crate::modules::processes::types::LockAppType;

    use super::*;

    #[test]
    fn rejects_empty_blank_control_char_and_over_cap_inputs() {
        assert_eq!(
            collect_lock_candidates(&[]).err().map(|e| e.code),
            Some(ErrorCode::InvalidInput)
        );
        assert_eq!(
            collect_lock_candidates(&["   ".to_string()])
                .err()
                .map(|e| e.code),
            Some(ErrorCode::InvalidInput)
        );
        assert_eq!(
            collect_lock_candidates(&["C:\\bad\0path".to_string()])
                .err()
                .map(|e| e.code),
            Some(ErrorCode::InvalidInput)
        );
        assert_eq!(
            collect_lock_candidates(&["C:\\bad\npath".to_string()])
                .err()
                .map(|e| e.code),
            Some(ErrorCode::InvalidInput)
        );
        let over_cap: Vec<String> = (0..=MAX_INPUT_PATHS)
            .map(|i| format!("C:\\Dev\\file_{i}.txt"))
            .collect();
        assert_eq!(
            collect_lock_candidates(&over_cap).err().map(|e| e.code),
            Some(ErrorCode::InvalidInput)
        );
    }

    #[test]
    fn strips_matching_surrounding_quotes_and_deduplicates_case_insensitively() {
        let dir = TempDir::new().unwrap();
        let file_path = dir.path().join("Sample.txt");
        fs::write(&file_path, b"hello").unwrap();

        let raw_str = file_path.to_string_lossy().to_string();
        let inputs = vec![
            format!("\"{raw_str}\""),
            format!(" '{}' ", raw_str.to_ascii_lowercase()),
        ];

        let plan = collect_lock_candidates(&inputs).unwrap();
        assert_eq!(plan.queried_paths.len(), 1);
        assert_eq!(plan.selected_files.len(), 1);
        assert!(!plan.selected_files[0].starts_with('"'));
        assert!(!plan.selected_files[0].starts_with(r"\\?\"));
        assert!(!plan.has_directory_input);
    }

    #[test]
    fn missing_only_returns_invalid_input_while_partial_missing_is_reported() {
        let dir = TempDir::new().unwrap();
        let missing = dir.path().join("does-not-exist.lock");
        let missing_str = missing.to_string_lossy().to_string();
        assert_eq!(
            collect_lock_candidates(std::slice::from_ref(&missing_str))
                .err()
                .map(|e| e.code),
            Some(ErrorCode::InvalidInput)
        );

        let existing = dir.path().join("present.db");
        fs::write(&existing, b"db").unwrap();
        let existing_str = existing.to_string_lossy().to_string();

        let plan = collect_lock_candidates(&[existing_str, missing_str]).unwrap();
        assert_eq!(plan.missing_paths.len(), 1);
        assert_eq!(plan.selected_files.len(), 1);
    }

    #[test]
    fn directory_walk_prioritizes_explicit_then_lock_prone_extensions_and_caps_at_64() {
        let dir = TempDir::new().unwrap();
        let explicit_txt = dir.path().join("explicit_note.txt");
        fs::write(&explicit_txt, b"note").unwrap();

        let folder = dir.path().join("project");
        fs::create_dir(&folder).unwrap();
        for i in 0..40 {
            let ext = match i % 3 {
                0 => "dll",
                1 => "lock",
                _ => "db",
            };
            fs::write(folder.join(format!("prio_{i:02}.{ext}")), b"x").unwrap();
        }
        for i in 0..40 {
            fs::write(folder.join(format!("plain_{i:02}.txt")), b"x").unwrap();
        }

        let plan = collect_lock_candidates(&[
            explicit_txt.to_string_lossy().to_string(),
            folder.to_string_lossy().to_string(),
        ])
        .unwrap();

        assert!(plan.has_directory_input);
        assert_eq!(plan.discovered_file_count, 81);
        assert_eq!(plan.selected_files.len(), MAX_LOCK_CANDIDATE_FILES);
        assert!(plan.truncated);
        assert!(
            plan.selected_files[0].ends_with("explicit_note.txt"),
            "explicit Tier 0 file must rank first, got {}",
            plan.selected_files[0]
        );
        // Next 40 entries must all be Tier 1 lock-prone extensions (.dll / .lock / .db).
        for path in &plan.selected_files[1..=40] {
            assert!(
                path.ends_with(".dll") || path.ends_with(".lock") || path.ends_with(".db"),
                "expected Tier 1 file, got {path}"
            );
        }
        for path in &plan.selected_files {
            assert!(!path.starts_with(r"\\?\"));
        }
    }

    #[test]
    fn directory_walk_enforces_depth_8_cap_and_marks_truncated() {
        let dir = TempDir::new().unwrap();
        let mut cursor = dir.path().to_path_buf();
        for level in 1..=10 {
            cursor = cursor.join(format!("d{level}"));
            fs::create_dir(&cursor).unwrap();
            fs::write(cursor.join(format!("f{level}.lock")), b"x").unwrap();
        }

        let plan = collect_lock_candidates(&[dir.path().to_string_lossy().to_string()]).unwrap();
        assert!(plan.truncated);
        assert!(plan.selected_files.iter().any(|p| p.ends_with("f8.lock")));
        assert!(plan.selected_files.iter().all(|p| !p.ends_with("f10.lock")));
    }

    #[test]
    fn detects_reparse_and_cloud_placeholder_attribute_masks() {
        assert!(!is_reparse_or_cloud_attributes(0x20)); // FILE_ATTRIBUTE_ARCHIVE
        assert!(is_reparse_or_cloud_attributes(0x0400)); // REPARSE_POINT
        assert!(is_reparse_or_cloud_attributes(0x1000)); // OFFLINE
        assert!(is_reparse_or_cloud_attributes(0x0004_0000)); // RECALL_ON_OPEN
        assert!(is_reparse_or_cloud_attributes(0x0040_0000)); // RECALL_ON_DATA_ACCESS
    }

    #[test]
    fn dedups_raw_holders_by_pid_preferring_richer_metadata_and_sorts_controllable_first() {
        let deduped = dedup_raw_lock_holders(vec![
            RawLockHolder {
                pid: 400,
                app_name: String::new(),
                service_short_name: None,
                app_type: LockAppType::Unknown,
                restartable: false,
                process_start_time: None,
            },
            RawLockHolder {
                pid: 400,
                app_name: "Visual Studio Code".to_string(),
                service_short_name: Some("CodeSvc".to_string()),
                app_type: LockAppType::MainWindow,
                restartable: true,
                process_start_time: Some(12345),
            },
        ]);
        assert_eq!(deduped.len(), 1);
        assert_eq!(deduped[0].app_name, "Visual Studio Code");
        assert_eq!(deduped[0].service_short_name.as_deref(), Some("CodeSvc"));
        assert_eq!(deduped[0].process_start_time, Some(12345));

        let mut holders = vec![
            FileLockHolder {
                pid: 90,
                process_name: "System".to_string(),
                display_name: "System".to_string(),
                exe_path: None,
                command_line: None,
                creation_time: None,
                app_type: LockAppType::Critical,
                service_name: None,
                protected: true,
                protected_reason: Some("Core".to_string()),
                access_limited: true,
                has_window: false,
                tamed: false,
            },
            FileLockHolder {
                pid: 300,
                process_name: "node.exe".to_string(),
                display_name: "Node".to_string(),
                exe_path: None,
                command_line: None,
                creation_time: None,
                app_type: LockAppType::Console,
                service_name: None,
                protected: false,
                protected_reason: None,
                access_limited: false,
                has_window: false,
                tamed: false,
            },
            FileLockHolder {
                pid: 200,
                process_name: "Code.exe".to_string(),
                display_name: "VS Code".to_string(),
                exe_path: None,
                command_line: None,
                creation_time: None,
                app_type: LockAppType::MainWindow,
                service_name: None,
                protected: false,
                protected_reason: None,
                access_limited: false,
                has_window: false,
                tamed: false,
            },
        ];

        sort_file_lock_holders(&mut holders);
        assert_eq!(holders[0].pid, 200);
        assert_eq!(holders[1].pid, 300);
        assert_eq!(holders[2].pid, 90);
    }

    #[test]
    fn dedup_raw_lock_holders_keeps_distinct_start_times_for_same_pid_separate() {
        let deduped = dedup_raw_lock_holders(vec![
            RawLockHolder {
                pid: 400,
                app_name: "Exited App".to_string(),
                service_short_name: None,
                app_type: LockAppType::Console,
                restartable: false,
                process_start_time: Some(100),
            },
            RawLockHolder {
                pid: 400,
                app_name: "Live App".to_string(),
                service_short_name: None,
                app_type: LockAppType::MainWindow,
                restartable: true,
                process_start_time: Some(200),
            },
            RawLockHolder {
                pid: 400,
                app_name: String::new(),
                service_short_name: Some("LiveSvc".to_string()),
                app_type: LockAppType::Unknown,
                restartable: false,
                process_start_time: Some(200),
            },
        ]);

        assert_eq!(deduped.len(), 2);
        assert_eq!(deduped[0].process_start_time, Some(100));
        assert_eq!(deduped[1].process_start_time, Some(200));
        assert_eq!(deduped[1].service_short_name.as_deref(), Some("LiveSvc"));
    }

    #[test]
    fn rejects_unc_and_win32_device_paths_up_front() {
        for forbidden in [
            r"\\.\NUL",
            r"\\.\C:\Windows\System32\notepad.exe",
            r"\??\C:\Windows\System32\notepad.exe",
            r"\??\NUL",
            r"\\127.0.0.1\nonexistent_caliber_share\file.txt",
            "//server/share/file.txt",
            r"\\?\UNC\server\share\file.txt",
        ] {
            let err = collect_lock_candidates(&[forbidden.to_string()])
                .expect_err(&format!("expected path '{forbidden}' to be rejected"));
            assert_eq!(err.code, ErrorCode::InvalidInput, "path={forbidden}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn collect_lock_candidates_includes_wof_compressed_regular_files() {
        let dir = TempDir::new().unwrap();
        let folder = dir.path().join("app");
        fs::create_dir(&folder).unwrap();
        let wof_dll = folder.join("module.dll");
        if !crate::core::platform::reparse::try_create_wof_compressed_file(&wof_dll, 65_536) {
            return;
        }

        let direct = collect_lock_candidates(&[wof_dll.to_string_lossy().to_string()]).unwrap();
        assert_eq!(direct.selected_files.len(), 1);
        assert_eq!(direct.reparse_skipped_count, 0);

        let walked = collect_lock_candidates(&[folder.to_string_lossy().to_string()]).unwrap();
        assert_eq!(walked.selected_files.len(), 1);
        assert_eq!(walked.reparse_skipped_count, 0);
    }
}
