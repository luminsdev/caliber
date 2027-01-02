//! Reversible Windows Startup Manager (`HKCU`/`HKLM` Run keys, Startup folders, and MSIX apps)
//! synchronized with Windows 11 `StartupApproved` state.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::core::atomic_io::{atomic_write_json, rename_with_retry};
use crate::core::error::{AppError, ErrorCode};
use crate::core::platform::hygiene::{HygienePlatform, RawMsixStateValue, StartupApprovedScope};
use crate::modules::hygiene::boot_tax::{
    StartupMatchHint, build_folder_match_hint, build_msix_match_hint, parse_command_match_hint,
};
use crate::modules::hygiene::path_guard;
use crate::modules::hygiene::types::{
    StartupEntry, StartupReadOnlyKind, StartupSnapshot, StartupSource,
};

const BACKUP_FILE_NAME: &str = "startup-backup.json";
const DISABLED_STARTUP_DIR: &str = "disabled-startup";
const MAX_CORRUPT_RENAME_ATTEMPTS: usize = 64;
const WINDOWS_TO_UNIX_EPOCH_SECS: i64 = 11_644_473_600;
const FILETIME_TICKS_PER_SEC: u64 = 10_000_000;

static CORRUPT_BACKUP_SEQUENCE: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DisabledStartupBackup {
    id: String,
    name: String,
    command: String,
    location: String,
    source: StartupSource,
    disabled_at: String,
    #[serde(default)]
    expand_env: bool,
    /// For `UserStartupFolder` entries, the original shortcut path in the Startup folder.
    original_file_path: Option<String>,
    /// For `UserStartupFolder` entries, where Caliber safely moved the shortcut while disabled.
    backup_file_path: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StartupBackupStore {
    entries: Vec<DisabledStartupBackup>,
}

pub(crate) struct MsixEntryTarget {
    pub(crate) package_family_name: String,
    pub(crate) task_id: String,
    pub(crate) package_root_folder: Option<String>,
}

pub(crate) struct LiveStartupState {
    pub(crate) entries: Vec<StartupEntry>,
    pub(crate) approved_value_name_by_id: HashMap<String, String>,
    pub(crate) msix_targets_by_id: HashMap<String, MsixEntryTarget>,
}

struct CollectedStartupState {
    snapshot: StartupSnapshot,
    approved_value_name_by_id: HashMap<String, String>,
    msix_targets_by_id: HashMap<String, MsixEntryTarget>,
}

pub fn make_entry_id(source: StartupSource, name: &str) -> String {
    format!("{}:{}", source.prefix(), name.to_ascii_lowercase())
}

pub fn make_msix_entry_id(package_family_name: &str, task_id: &str) -> String {
    format!(
        "{}:{}/{}",
        StartupSource::MsixStartupTask.prefix(),
        package_family_name.to_ascii_lowercase(),
        task_id.to_ascii_lowercase()
    )
}

/// Decodes a Windows 11 MSIX `StartupTask` `State` value into
/// `(enabled, can_modify, read_only_kind, read_only_reason)`.
pub fn decode_msix_state(
    state: RawMsixStateValue,
) -> (bool, bool, Option<StartupReadOnlyKind>, Option<String>) {
    match state {
        RawMsixStateValue::Dword(0 | 1) => (false, true, None, None),
        RawMsixStateValue::Dword(2) => (true, true, None, None),
        RawMsixStateValue::Dword(3) => (
            false,
            false,
            Some(StartupReadOnlyKind::PolicyManaged),
            Some("Managed by Windows or organization policy".to_string()),
        ),
        RawMsixStateValue::Dword(4) => (
            true,
            false,
            Some(StartupReadOnlyKind::PolicyManaged),
            Some("Managed by Windows or organization policy".to_string()),
        ),
        RawMsixStateValue::Dword(_) | RawMsixStateValue::Other => (
            false,
            false,
            Some(StartupReadOnlyKind::WindowsSettingsManaged),
            Some("Manage this app in Windows Startup Settings".to_string()),
        ),
    }
}

fn is_opaque_store_id(token: &str) -> bool {
    token.len() >= 6
        && token.chars().all(|c| c.is_ascii_hexdigit())
        && token.chars().any(|c| c.is_ascii_digit())
}

fn humanize_identifier(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }

    let mut words: Vec<String> = Vec::new();
    let mut current = String::new();
    let chars: Vec<char> = trimmed.chars().collect();

    for (idx, &ch) in chars.iter().enumerate() {
        if matches!(ch, '.' | '_' | '-' | '/' | '\\') || ch.is_whitespace() {
            if !current.is_empty() {
                words.push(std::mem::take(&mut current));
            }
            continue;
        }

        if idx > 0 && ch.is_uppercase() && !current.is_empty() {
            let prev = chars[idx - 1];
            let next_is_lower = chars.get(idx + 1).is_some_and(|c| c.is_lowercase());
            if prev.is_lowercase()
                || prev.is_ascii_digit()
                || (prev.is_uppercase() && next_is_lower)
            {
                words.push(std::mem::take(&mut current));
            }
        }
        current.push(ch);
    }
    if !current.is_empty() {
        words.push(current);
    }

    words
        .into_iter()
        .map(|word| {
            let mut chars = word.chars();
            match chars.next() {
                Some(first) if word.chars().all(|c| c.is_lowercase()) => {
                    let mut titled = String::with_capacity(word.len());
                    titled.extend(first.to_uppercase());
                    titled.push_str(chars.as_str());
                    titled
                }
                _ => word,
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Resolves a user-friendly display name for an MSIX `StartupTask`, never leaking
/// raw `ms-resource:` tokens, `@{...}` indirect strings, or `_<PublisherId>` hashes.
pub fn humanize_msix_display_name(
    raw_display_name: Option<&str>,
    package_family_name: &str,
    task_id: &str,
) -> String {
    if let Some(raw) = raw_display_name.map(str::trim)
        && !raw.is_empty()
        && !raw.starts_with("ms-resource:")
        && !raw.starts_with("@{")
    {
        return raw.to_string();
    }

    let package_name = package_family_name
        .rsplit_once('_')
        .map(|(left, _)| left)
        .unwrap_or(package_family_name);
    let candidate = package_name
        .split_once('.')
        .map(|(_, right)| right)
        .unwrap_or(package_name);

    let chosen = if candidate.trim().is_empty() || is_opaque_store_id(candidate.trim()) {
        humanize_identifier(task_id)
    } else {
        humanize_identifier(candidate)
    };

    if !chosen.is_empty() {
        chosen
    } else {
        let fallback = humanize_identifier(package_name);
        if !fallback.is_empty() {
            fallback
        } else {
            "Windows App".to_string()
        }
    }
}

/// Decodes a Windows `StartupApproved` `REG_BINARY` value into an enabled flag.
///
/// Missing or empty values default to `true` (enabled). For non-empty slices,
/// even first bytes (`0x02`, `0x06`, ...) indicate enabled and odd first bytes
/// (`0x01`, `0x03`, `0x05`, `0x07`, ...) indicate disabled.
pub fn decode_startup_approved_enabled(bytes: Option<&[u8]>) -> bool {
    match bytes {
        None | Some([]) => true,
        Some(slice) => (slice[0] & 0x01) == 0,
    }
}

/// Encodes the canonical 12-byte Windows `StartupApproved` enabled payload.
pub fn encode_startup_approved_enabled() -> [u8; 12] {
    [0x02, 0x00, 0x00, 0x00, 0, 0, 0, 0, 0, 0, 0, 0]
}

/// Encodes the canonical 12-byte Windows `StartupApproved` disabled payload
/// with `filetime_100ns` stored little-endian in bytes `4..12`.
pub fn encode_startup_approved_disabled(filetime_100ns: u64) -> [u8; 12] {
    let mut bytes = [0_u8; 12];
    bytes[0] = 0x03;
    bytes[4..12].copy_from_slice(&filetime_100ns.to_le_bytes());
    bytes
}

/// Converts a UTC [`Timestamp`] to a Windows FILETIME (100ns intervals since `1601-01-01T00:00:00Z`),
/// saturating at `0` for timestamps preceding 1601.
pub fn timestamp_to_windows_filetime(ts: Timestamp) -> u64 {
    let Some(secs) = ts.as_second().checked_add(WINDOWS_TO_UNIX_EPOCH_SECS) else {
        return 0;
    };
    if secs < 0 {
        return 0;
    }
    let subsec_ticks = (ts.subsec_nanosecond().max(0) as u64) / 100;
    (secs as u64)
        .saturating_mul(FILETIME_TICKS_PER_SEC)
        .saturating_add(subsec_ticks)
}

fn normalized_backup_entry_id(disabled: &DisabledStartupBackup) -> String {
    match disabled.source {
        StartupSource::HkcuRun | StartupSource::HklmRun | StartupSource::HklmRunWow64 => {
            make_entry_id(disabled.source, &disabled.name)
        }
        StartupSource::UserStartupFolder | StartupSource::CommonStartupFolder => disabled
            .original_file_path
            .as_deref()
            .and_then(|p| Path::new(p).file_name())
            .and_then(|n| n.to_str())
            .map(|file_name| make_entry_id(disabled.source, file_name))
            .unwrap_or_else(|| disabled.id.clone()),
        StartupSource::MsixStartupTask => disabled.id.clone(),
    }
}

fn backup_store_path(data_dir: &Path) -> PathBuf {
    data_dir.join(BACKUP_FILE_NAME)
}

fn path_slot_occupied(path: &Path) -> bool {
    !matches!(
        fs::symlink_metadata(path),
        Err(err) if err.kind() == io::ErrorKind::NotFound
    )
}

fn preserve_corrupt_backup_file(path: &Path) -> Result<PathBuf, AppError> {
    let dt = jiff::tz::TimeZone::UTC.to_datetime(Timestamp::now());
    let stamp = format!(
        "{:04}{:02}{:02}T{:02}{:02}{:02}{:03}Z",
        dt.year(),
        dt.month(),
        dt.day(),
        dt.hour(),
        dt.minute(),
        dt.second(),
        dt.millisecond(),
    );
    for _ in 0..MAX_CORRUPT_RENAME_ATTEMPTS {
        let seq = CORRUPT_BACKUP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let backup_name = format!("{BACKUP_FILE_NAME}.corrupt.{stamp}-{seq}");
        let backup_path = path.with_file_name(backup_name);
        if path_slot_occupied(&backup_path) {
            continue;
        }
        rename_with_retry(path, &backup_path, ErrorCode::Internal)?;
        return Ok(backup_path);
    }

    Err(AppError::internal(
        ErrorCode::Internal,
        "Failed to allocate a unique backup path for corrupt startup backup store",
    ))
}

fn handle_corrupt_backup_file(path: &Path, reason: &str) -> AppError {
    match preserve_corrupt_backup_file(path) {
        Ok(preserved) => {
            tracing::warn!(
                source = %path.display(),
                preserved = %preserved.display(),
                reason = %reason,
                "Corrupt startup-backup.json detected and moved aside"
            );
            AppError::internal(
                ErrorCode::Internal,
                format!(
                    "Startup backup store was corrupted and moved to '{}'. Refresh to continue.",
                    preserved.display()
                ),
            )
            .with_detail(reason.to_string())
        }
        Err(rename_err) => {
            tracing::error!(
                source = %path.display(),
                reason = %reason,
                rename_error = %rename_err,
                "Corrupt startup-backup.json detected and could not be renamed"
            );
            AppError::internal(
                ErrorCode::Internal,
                "Startup backup store is corrupted and could not be preserved automatically.",
            )
            .with_detail(format!("parse={reason}; rename={rename_err}"))
        }
    }
}

fn load_backup_store(data_dir: &Path) -> Result<StartupBackupStore, AppError> {
    let path = backup_store_path(data_dir);
    let raw_bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            return Ok(StartupBackupStore::default());
        }
        Err(err) => {
            return Err(AppError::internal(
                ErrorCode::Internal,
                "Failed to read startup backup store",
            )
            .with_detail(err.to_string()));
        }
    };

    let raw = match std::str::from_utf8(&raw_bytes) {
        Ok(text) => text,
        Err(err) => return Err(handle_corrupt_backup_file(&path, &err.to_string())),
    };

    let mut store: StartupBackupStore = match serde_json::from_str(raw) {
        Ok(parsed) => parsed,
        Err(err) => return Err(handle_corrupt_backup_file(&path, &err.to_string())),
    };

    for entry in &mut store.entries {
        entry.id = normalized_backup_entry_id(entry);
    }

    Ok(store)
}

fn save_backup_store(data_dir: &Path, store: &StartupBackupStore) -> Result<(), AppError> {
    let path = backup_store_path(data_dir);
    atomic_write_json(&path, store, ErrorCode::Internal)
}

fn ensure_regular_non_reparse_file(path: &Path, action: &str) -> Result<(), AppError> {
    let meta = fs::symlink_metadata(path).map_err(|err| {
        AppError::internal(ErrorCode::Internal, "Failed to inspect startup shortcut")
            .with_detail(err.to_string())
    })?;
    if path_guard::path_is_reparse_or_symlink(path, &meta) || !meta.is_file() {
        return Err(AppError::user(
            ErrorCode::PathNotAllowed,
            format!(
                "Refused to {action} '{}': symlinks, junctions, and directories are not allowed.",
                path.display()
            ),
        ));
    }
    Ok(())
}

fn move_file_resilient(from: &Path, to: &Path) -> Result<(), AppError> {
    ensure_regular_non_reparse_file(from, "move")?;

    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent).map_err(|err| {
            AppError::internal(ErrorCode::Internal, "Failed to prepare startup folder")
                .with_detail(err.to_string())
        })?;
    }

    match fs::rename(from, to) {
        Ok(()) => Ok(()),
        Err(rename_err) => {
            ensure_regular_non_reparse_file(from, "copy")?;
            if let Ok(dst_meta) = fs::symlink_metadata(to)
                && (path_guard::path_is_reparse_or_symlink(to, &dst_meta) || dst_meta.is_dir())
            {
                return Err(AppError::user(
                    ErrorCode::PathNotAllowed,
                    format!(
                        "Refused destination '{}': symlinks, junctions, and directories are not allowed.",
                        to.display()
                    ),
                ));
            }
            fs::copy(from, to).map_err(|err| {
                AppError::internal(ErrorCode::Internal, "Failed to copy startup shortcut")
                    .with_detail(format!("rename={rename_err}; copy={err}"))
            })?;
            fs::remove_file(from).map_err(|err| {
                let _ = fs::remove_file(to);
                AppError::internal(
                    ErrorCode::Internal,
                    "Failed to remove original startup shortcut",
                )
                .with_detail(err.to_string())
            })?;
            Ok(())
        }
    }
}

fn is_direct_child_of_missing_dir(backup_dir: &Path, stored: &Path) -> bool {
    if stored.as_os_str().is_empty() || path_guard::is_drive_relative(stored) {
        return false;
    }
    if stored
        .components()
        .any(|component| matches!(component, std::path::Component::ParentDir))
    {
        return false;
    }
    let Some(std::path::Component::Normal(file_name)) = stored.components().next_back() else {
        return false;
    };
    let name_str = file_name.to_string_lossy();
    if name_str.trim().is_empty() || name_str.eq_ignore_ascii_case("desktop.ini") {
        return false;
    }
    let Some(stored_parent) = stored.parent().filter(|p| !p.as_os_str().is_empty()) else {
        return false;
    };

    if path_guard::paths_equal_comparable(stored_parent, backup_dir) {
        return true;
    }

    if let (Some(backup_root), Some(backup_leaf), Some(stored_root), Some(stored_leaf)) = (
        backup_dir.parent(),
        backup_dir.file_name(),
        stored_parent.parent(),
        stored_parent.file_name(),
    ) && backup_leaf
        .to_string_lossy()
        .eq_ignore_ascii_case(&stored_leaf.to_string_lossy())
        && !path_guard::is_reparse_or_symlink(backup_root).unwrap_or(true)
        && !path_guard::is_reparse_or_symlink(stored_root).unwrap_or(true)
        && let (Ok(canon_backup_root), Ok(canon_stored_root)) =
            (fs::canonicalize(backup_root), fs::canonicalize(stored_root))
    {
        return path_guard::paths_equal_comparable(&canon_backup_root, &canon_stored_root);
    }

    false
}

fn validate_stored_backup_file(
    backup_dir: &Path,
    stored: &Path,
    entry_name: &str,
) -> Result<PathBuf, AppError> {
    let normalized_backup_dir: PathBuf = backup_dir.components().collect();
    if matches!(
        fs::symlink_metadata(&normalized_backup_dir),
        Err(err) if err.kind() == io::ErrorKind::NotFound
    ) {
        if is_direct_child_of_missing_dir(&normalized_backup_dir, stored) {
            return Err(AppError::unavailable(
                "Stored disabled startup backup file is missing.",
            ));
        }
        return Err(AppError::user(
            ErrorCode::PathNotAllowed,
            format!(
                "Refused backup path '{}': must be a direct child of disabled startup storage.",
                stored.display()
            ),
        ));
    }

    match path_guard::validate_candidate_under_root(backup_dir, stored) {
        Ok(canon_stored) => {
            ensure_regular_non_reparse_file(&canon_stored, "restore")?;
            Ok(canon_stored)
        }
        Err(err) => {
            if let Ok(expected_dest) =
                path_guard::validate_destination_under_root(backup_dir, stored)
                && matches!(
                    fs::symlink_metadata(&expected_dest),
                    Err(meta_err) if meta_err.kind() == io::ErrorKind::NotFound
                )
            {
                return Err(AppError::unavailable(format!(
                    "Disabled startup shortcut '{entry_name}' is no longer present in backup storage."
                )));
            }
            Err(err)
        }
    }
}

fn rollback_startup_approved(
    platform: &dyn HygienePlatform,
    scope: StartupApprovedScope,
    value_name: &str,
    prior_bytes: Option<&[u8]>,
    entry_name: &str,
) {
    let result = match prior_bytes {
        Some(prev) => platform.write_hkcu_startup_approved(scope, value_name, prev),
        None => platform.delete_hkcu_startup_approved(scope, value_name),
    };
    if let Err(rb_err) = result {
        tracing::warn!(
            entry = %entry_name,
            scope = ?scope,
            restored_prior = prior_bytes.is_some(),
            error = %rb_err,
            "Failed to roll back StartupApproved value after legacy migration error"
        );
    }
}

/// Atomically migrates any legacy `startup-backup.json` / `disabled-startup/` records
/// into native Windows `StartupApproved` disabled state.
///
/// Fast-paths with zero disk writes when `startup-backup.json` does not exist.
/// Records that fail migration (e.g. missing or symlink-tampered backup shortcuts)
/// are retained safely in `startup-backup.json` and surfaced via warnings.
fn migrate_legacy_backup_store(
    platform: &dyn HygienePlatform,
    data_dir: &Path,
    user_startup_dir: Option<&Path>,
    live_hkcu_names: &mut HashSet<String>,
    existing_hkcu_approved: &mut HashMap<String, Vec<u8>>,
    existing_folder_approved: &mut HashMap<String, Vec<u8>>,
) -> Result<(u32, Vec<String>), AppError> {
    let store_path = backup_store_path(data_dir);
    if matches!(
        fs::symlink_metadata(&store_path),
        Err(err) if err.kind() == io::ErrorKind::NotFound
    ) {
        return Ok((0, Vec::new()));
    }

    let store = load_backup_store(data_dir)?;
    let backup_dir = data_dir.join(DISABLED_STARTUP_DIR);
    let disabled_bytes =
        encode_startup_approved_disabled(timestamp_to_windows_filetime(Timestamp::now()));

    let mut migrated_count: u32 = 0;
    let mut warnings: Vec<String> = Vec::new();
    let mut remaining: Vec<DisabledStartupBackup> = Vec::new();

    for entry in store.entries {
        match entry.source {
            StartupSource::HkcuRun => {
                let key_lower = entry.name.to_ascii_lowercase();
                if live_hkcu_names.contains(&key_lower) {
                    // Live Run entry already exists (user/installer recreated it): do not clobber.
                    migrated_count = migrated_count.saturating_add(1);
                    continue;
                }

                let prior_approved = existing_hkcu_approved.get(&key_lower).cloned();
                if let Err(err) = platform.write_hkcu_startup_approved(
                    StartupApprovedScope::HkcuRun,
                    &entry.name,
                    &disabled_bytes,
                ) {
                    warnings.push(format!(
                        "Could not migrate disabled startup entry '{}': {}",
                        entry.name, err.message
                    ));
                    remaining.push(entry);
                    continue;
                }

                if let Err(err) =
                    platform.set_hkcu_run_value(&entry.name, &entry.command, entry.expand_env)
                {
                    rollback_startup_approved(
                        platform,
                        StartupApprovedScope::HkcuRun,
                        &entry.name,
                        prior_approved.as_deref(),
                        &entry.name,
                    );
                    warnings.push(format!(
                        "Could not migrate disabled startup entry '{}': {}",
                        entry.name, err.message
                    ));
                    remaining.push(entry);
                    continue;
                }

                live_hkcu_names.insert(key_lower.clone());
                existing_hkcu_approved.insert(key_lower, disabled_bytes.to_vec());
                migrated_count = migrated_count.saturating_add(1);
            }
            StartupSource::UserStartupFolder => {
                let Some(user_dir) = user_startup_dir else {
                    warnings.push(format!(
                        "Could not migrate disabled startup shortcut '{}': User Startup folder is unavailable.",
                        entry.name
                    ));
                    remaining.push(entry);
                    continue;
                };

                let orig = PathBuf::from(
                    entry
                        .original_file_path
                        .as_deref()
                        .unwrap_or(&entry.command),
                );
                let validated_orig =
                    match path_guard::validate_destination_under_root(user_dir, &orig) {
                        Ok(path) => path,
                        Err(err) => {
                            warnings.push(format!(
                                "Could not migrate disabled startup shortcut '{}': {}",
                                entry.name, err.message
                            ));
                            remaining.push(entry);
                            continue;
                        }
                    };
                let Some(file_name) = validated_orig.file_name().and_then(|n| n.to_str()) else {
                    warnings.push(format!(
                        "Could not migrate disabled startup shortcut '{}': invalid shortcut filename.",
                        entry.name
                    ));
                    remaining.push(entry);
                    continue;
                };

                match fs::symlink_metadata(&validated_orig) {
                    Ok(meta) => {
                        if path_guard::path_is_reparse_or_symlink(&validated_orig, &meta)
                            || !meta.is_file()
                        {
                            warnings.push(format!(
                                "Could not migrate disabled startup shortcut '{}': destination is a directory or symbolic link.",
                                entry.name
                            ));
                            remaining.push(entry);
                            continue;
                        }
                        // Live shortcut already exists: preserve live file and clean up obsolete backup.
                        if let Some(stored_str) = entry.backup_file_path.as_deref()
                            && let Ok(valid_backup) = validate_stored_backup_file(
                                &backup_dir,
                                Path::new(stored_str),
                                &entry.name,
                            )
                        {
                            let _ = fs::remove_file(valid_backup);
                        }
                        migrated_count = migrated_count.saturating_add(1);
                        continue;
                    }
                    Err(err) if err.kind() == io::ErrorKind::NotFound => {}
                    Err(err) => {
                        tracing::warn!(
                            entry = %entry.name,
                            path = %validated_orig.display(),
                            error = %err,
                            "Failed to inspect destination startup shortcut during legacy migration"
                        );
                        warnings.push(format!(
                            "Could not migrate disabled startup shortcut '{}': unable to inspect the destination shortcut.",
                            entry.name
                        ));
                        remaining.push(entry);
                        continue;
                    }
                }

                let stored = PathBuf::from(entry.backup_file_path.as_deref().unwrap_or(""));
                let validated_stored =
                    match validate_stored_backup_file(&backup_dir, &stored, &entry.name) {
                        Ok(path) => path,
                        Err(err) => {
                            warnings.push(format!(
                                "Could not migrate disabled startup shortcut '{}': {}",
                                entry.name, err.message
                            ));
                            remaining.push(entry);
                            continue;
                        }
                    };

                let key_lower = file_name.to_ascii_lowercase();
                let prior_approved = existing_folder_approved.get(&key_lower).cloned();
                if let Err(err) = platform.write_hkcu_startup_approved(
                    StartupApprovedScope::HkcuStartupFolder,
                    file_name,
                    &disabled_bytes,
                ) {
                    warnings.push(format!(
                        "Could not migrate disabled startup shortcut '{}': {}",
                        entry.name, err.message
                    ));
                    remaining.push(entry);
                    continue;
                }

                if let Err(err) = move_file_resilient(&validated_stored, &validated_orig) {
                    rollback_startup_approved(
                        platform,
                        StartupApprovedScope::HkcuStartupFolder,
                        file_name,
                        prior_approved.as_deref(),
                        &entry.name,
                    );
                    warnings.push(format!(
                        "Could not migrate disabled startup shortcut '{}': {}",
                        entry.name, err.message
                    ));
                    remaining.push(entry);
                    continue;
                }

                existing_folder_approved.insert(key_lower, disabled_bytes.to_vec());
                migrated_count = migrated_count.saturating_add(1);
            }
            _ => {
                warnings.push(format!(
                    "Skipped unsupported legacy startup backup entry '{}'.",
                    entry.name
                ));
                remaining.push(entry);
            }
        }
    }

    if remaining.is_empty() {
        if let Err(err) = fs::remove_file(&store_path)
            && err.kind() != io::ErrorKind::NotFound
        {
            return Err(AppError::internal(
                ErrorCode::Internal,
                "Failed to remove migrated legacy startup backup file.",
            )
            .with_detail(err.to_string()));
        }
        let _ = fs::remove_dir(&backup_dir);
    } else {
        save_backup_store(data_dir, &StartupBackupStore { entries: remaining })?;
    }

    Ok((migrated_count, warnings))
}

fn read_folder_entries(
    folder: &Path,
    source: StartupSource,
    approved_map: &HashMap<String, Vec<u8>>,
    out: &mut Vec<StartupEntry>,
    approved_value_name_by_id: &mut HashMap<String, String>,
) {
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    let location = folder.to_string_lossy().into_owned();
    let can_modify = source.is_user_modifiable();
    let (read_only_kind, read_only_reason) = if can_modify {
        (None, None)
    } else {
        (
            Some(StartupReadOnlyKind::AdminRequired),
            Some("All-Users startup folder requires administrator privileges".to_string()),
        )
    };

    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if path_guard::path_is_reparse_or_symlink(&path, &meta) || !meta.is_file() {
            continue;
        }
        let Some(file_name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if file_name.eq_ignore_ascii_case("desktop.ini") {
            continue;
        }

        let name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(file_name)
            .to_string();
        let id = make_entry_id(source, file_name);
        let enabled = decode_startup_approved_enabled(
            approved_map
                .get(&file_name.to_ascii_lowercase())
                .map(Vec::as_slice),
        );

        if source == StartupSource::UserStartupFolder {
            approved_value_name_by_id.insert(id.clone(), file_name.to_string());
        }

        out.push(StartupEntry {
            id,
            name,
            command: path.to_string_lossy().into_owned(),
            location: location.clone(),
            source,
            enabled,
            can_modify,
            read_only_kind,
            read_only_reason: read_only_reason.clone(),
            package_family_name: None,
        });
    }
}

/// Strictly read-only enumeration of live Windows startup entries.
///
/// Never reads or mutates `startup-backup.json`.
pub(crate) fn collect_live_startup_state(
    platform: &dyn HygienePlatform,
) -> Result<LiveStartupState, AppError> {
    let hkcu_run_approved = platform.read_startup_approved(StartupApprovedScope::HkcuRun)?;
    let hkcu_folder_approved =
        platform.read_startup_approved(StartupApprovedScope::HkcuStartupFolder)?;
    let hklm_run_approved = platform.read_startup_approved(StartupApprovedScope::HklmRun)?;
    let hklm_run32_approved = platform.read_startup_approved(StartupApprovedScope::HklmRun32)?;
    let hklm_folder_approved =
        platform.read_startup_approved(StartupApprovedScope::HklmStartupFolder)?;

    let mut entries: Vec<StartupEntry> = Vec::new();
    let mut seen_ids: HashSet<String> = HashSet::new();
    let mut approved_value_name_by_id: HashMap<String, String> = HashMap::new();
    let mut msix_targets_by_id: HashMap<String, MsixEntryTarget> = HashMap::new();

    for raw in platform.list_registry_run_entries()? {
        let can_modify = raw.source.is_user_modifiable();
        let (read_only_kind, read_only_reason) = if can_modify {
            (None, None)
        } else {
            (
                Some(StartupReadOnlyKind::AdminRequired),
                Some("System-wide startup entry requires administrator privileges".to_string()),
            )
        };
        let id = make_entry_id(raw.source, &raw.name);
        if !seen_ids.insert(id.clone()) {
            continue;
        }

        let name_lower = raw.name.to_ascii_lowercase();
        let approved_bytes = match raw.source {
            StartupSource::HkcuRun => hkcu_run_approved.get(&name_lower).map(Vec::as_slice),
            StartupSource::HklmRun => hklm_run_approved.get(&name_lower).map(Vec::as_slice),
            StartupSource::HklmRunWow64 => hklm_run32_approved.get(&name_lower).map(Vec::as_slice),
            _ => None,
        };
        let enabled = decode_startup_approved_enabled(approved_bytes);

        if raw.source == StartupSource::HkcuRun {
            approved_value_name_by_id.insert(id.clone(), raw.name.clone());
        }

        entries.push(StartupEntry {
            id,
            name: raw.name,
            command: raw.command,
            location: raw.location,
            source: raw.source,
            enabled,
            can_modify,
            read_only_kind,
            read_only_reason,
            package_family_name: None,
        });
    }

    let folders = platform.startup_folders();
    if let Some(ref user_dir) = folders.user_folder {
        let start = entries.len();
        read_folder_entries(
            user_dir,
            StartupSource::UserStartupFolder,
            &hkcu_folder_approved,
            &mut entries,
            &mut approved_value_name_by_id,
        );
        for item in &entries[start..] {
            seen_ids.insert(item.id.clone());
        }
    }
    if let Some(ref common_dir) = folders.common_folder {
        let start = entries.len();
        read_folder_entries(
            common_dir,
            StartupSource::CommonStartupFolder,
            &hklm_folder_approved,
            &mut entries,
            &mut approved_value_name_by_id,
        );
        for item in &entries[start..] {
            seen_ids.insert(item.id.clone());
        }
    }

    let msix_tasks = platform.list_msix_startup_tasks()?;
    let mut family_task_counts: HashMap<String, usize> = HashMap::new();
    for task in &msix_tasks {
        *family_task_counts
            .entry(task.package_family_name.to_ascii_lowercase())
            .or_insert(0) += 1;
    }

    for task in msix_tasks {
        let id = make_msix_entry_id(&task.package_family_name, &task.task_id);
        if !seen_ids.insert(id.clone()) {
            continue;
        }
        let (enabled, can_modify, read_only_kind, read_only_reason) = decode_msix_state(task.state);
        let base_name = humanize_msix_display_name(
            task.display_name.as_deref(),
            &task.package_family_name,
            &task.task_id,
        );
        let family_lower = task.package_family_name.to_ascii_lowercase();
        let name = if family_task_counts.get(&family_lower).copied().unwrap_or(0) > 1 {
            let suffix = humanize_identifier(&task.task_id);
            if !suffix.is_empty() && !suffix.eq_ignore_ascii_case(&base_name) {
                format!("{base_name} ({suffix})")
            } else {
                base_name
            }
        } else {
            base_name
        };

        let command = task
            .package_root_folder
            .clone()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| format!("{}/{}", task.package_family_name, task.task_id));

        msix_targets_by_id.insert(
            id.clone(),
            MsixEntryTarget {
                package_family_name: task.package_family_name.clone(),
                task_id: task.task_id.clone(),
                package_root_folder: task.package_root_folder,
            },
        );

        entries.push(StartupEntry {
            id,
            name,
            command,
            location: "Windows App Startup".to_string(),
            source: StartupSource::MsixStartupTask,
            enabled,
            can_modify,
            read_only_kind,
            read_only_reason,
            package_family_name: Some(task.package_family_name),
        });
    }

    entries.sort_by(|a, b| {
        b.can_modify.cmp(&a.can_modify).then_with(|| {
            a.name
                .to_ascii_lowercase()
                .cmp(&b.name.to_ascii_lowercase())
        })
    });

    Ok(LiveStartupState {
        entries,
        approved_value_name_by_id,
        msix_targets_by_id,
    })
}

fn collect_startup_entries(
    platform: &dyn HygienePlatform,
    data_dir: &Path,
) -> Result<CollectedStartupState, AppError> {
    let (migrated_legacy_count, warnings) = if !matches!(
        fs::symlink_metadata(backup_store_path(data_dir)),
        Err(err) if err.kind() == io::ErrorKind::NotFound
    ) {
        let mut live_hkcu_names: HashSet<String> = platform
            .list_registry_run_entries()?
            .into_iter()
            .filter(|raw| raw.source == StartupSource::HkcuRun)
            .map(|raw| raw.name.to_ascii_lowercase())
            .collect();
        let mut existing_hkcu_approved =
            platform.read_startup_approved(StartupApprovedScope::HkcuRun)?;
        let mut existing_folder_approved =
            platform.read_startup_approved(StartupApprovedScope::HkcuStartupFolder)?;
        let folders = platform.startup_folders();

        migrate_legacy_backup_store(
            platform,
            data_dir,
            folders.user_folder.as_deref(),
            &mut live_hkcu_names,
            &mut existing_hkcu_approved,
            &mut existing_folder_approved,
        )?
    } else {
        (0, Vec::new())
    };

    let live = collect_live_startup_state(platform)?;
    let read_only_count =
        u32::try_from(live.entries.iter().filter(|e| !e.can_modify).count()).unwrap_or(u32::MAX);

    Ok(CollectedStartupState {
        snapshot: StartupSnapshot {
            entries: live.entries,
            read_only_count,
            migrated_legacy_count,
            warnings,
            captured_at: Timestamp::now().to_string(),
        },
        approved_value_name_by_id: live.approved_value_name_by_id,
        msix_targets_by_id: live.msix_targets_by_id,
    })
}

pub fn list_startup_entries(
    platform: &dyn HygienePlatform,
    data_dir: &Path,
) -> Result<StartupSnapshot, AppError> {
    Ok(collect_startup_entries(platform, data_dir)?.snapshot)
}

/// Builds read-only Boot-Tax match hints for all live startup entries without
/// reading or mutating `startup-backup.json`.
pub fn collect_startup_match_hints(
    platform: &dyn HygienePlatform,
) -> Result<Vec<StartupMatchHint>, AppError> {
    let live = collect_live_startup_state(platform)?;
    let env_lookup = |key: &str| std::env::var(key).ok();
    let mut hints = Vec::with_capacity(live.entries.len());

    for entry in &live.entries {
        let hint = match entry.source {
            StartupSource::MsixStartupTask => {
                let root = live
                    .msix_targets_by_id
                    .get(&entry.id)
                    .and_then(|target| target.package_root_folder.as_deref());
                build_msix_match_hint(&entry.id, root)
            }
            StartupSource::HkcuRun | StartupSource::HklmRun | StartupSource::HklmRunWow64 => {
                parse_command_match_hint(&entry.id, &entry.command, &env_lookup)
            }
            StartupSource::UserStartupFolder | StartupSource::CommonStartupFolder => {
                let file_path = Path::new(&entry.command);
                let resolved = file_path
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("lnk"))
                    .then(|| platform.resolve_shortcut_target(file_path))
                    .flatten();
                build_folder_match_hint(&entry.id, file_path, resolved.as_deref(), &env_lookup)
            }
        };
        hints.push(hint);
    }

    Ok(hints)
}

pub(crate) fn set_startup_entry_enabled_with_migration(
    platform: &dyn HygienePlatform,
    data_dir: &Path,
    entry_id: &str,
    enabled: bool,
) -> Result<(StartupEntry, u32), AppError> {
    let collected = collect_startup_entries(platform, data_dir)?;
    let migrated_count = collected.snapshot.migrated_legacy_count;

    let mut target = collected
        .snapshot
        .entries
        .into_iter()
        .find(|e| e.id == entry_id)
        .ok_or_else(|| {
            AppError::user(
                ErrorCode::InvalidInput,
                format!("Startup entry '{entry_id}' was not found."),
            )
        })?;

    if !target.can_modify || !target.source.is_user_modifiable() {
        return Err(AppError::permission(format!(
            "Cannot modify startup entry '{}': {}",
            target.name,
            target
                .read_only_reason
                .as_deref()
                .unwrap_or("requires administrator privileges.")
        )));
    }

    if target.enabled == enabled {
        return Ok((target, migrated_count));
    }

    match target.source {
        StartupSource::HkcuRun => {
            let value_name = collected
                .approved_value_name_by_id
                .get(&target.id)
                .cloned()
                .unwrap_or_else(|| target.name.clone());
            set_approved_entry_enabled(
                platform,
                StartupApprovedScope::HkcuRun,
                &value_name,
                &mut target,
                enabled,
            )?;
            Ok((target, migrated_count))
        }
        StartupSource::UserStartupFolder => {
            let value_name = collected
                .approved_value_name_by_id
                .get(&target.id)
                .map(String::as_str)
                .ok_or_else(|| {
                    AppError::internal(
                        ErrorCode::Internal,
                        format!(
                            "Startup shortcut filename for '{}' was unavailable.",
                            target.name
                        ),
                    )
                })?;
            set_approved_entry_enabled(
                platform,
                StartupApprovedScope::HkcuStartupFolder,
                value_name,
                &mut target,
                enabled,
            )?;
            Ok((target, migrated_count))
        }
        StartupSource::MsixStartupTask => {
            let msix_target = collected
                .msix_targets_by_id
                .get(&target.id)
                .ok_or_else(|| {
                    AppError::internal(
                        ErrorCode::Internal,
                        format!(
                            "Windows App startup metadata for '{}' was unavailable.",
                            target.name
                        ),
                    )
                })?;

            // Re-read State right before mutating to prevent TOCTOU if Windows policy changed.
            match platform
                .read_msix_startup_state(&msix_target.package_family_name, &msix_target.task_id)?
            {
                Some(RawMsixStateValue::Dword(0..=2)) => {}
                Some(RawMsixStateValue::Dword(3 | 4)) => {
                    return Err(AppError::permission(format!(
                        "Cannot modify '{}': managed by Windows or organization policy. Use Windows Startup Settings.",
                        target.name
                    )));
                }
                _ => {
                    return Err(AppError::permission(format!(
                        "Cannot modify '{}' directly. Manage this app in Windows Startup Settings.",
                        target.name
                    )));
                }
            }

            if enabled {
                platform.write_msix_startup_state(
                    &msix_target.package_family_name,
                    &msix_target.task_id,
                    2,
                    None,
                    Some(1),
                )?;
            } else {
                let unix_secs = u64::try_from(Timestamp::now().as_second().max(0)).unwrap_or(0);
                platform.write_msix_startup_state(
                    &msix_target.package_family_name,
                    &msix_target.task_id,
                    1,
                    Some(unix_secs),
                    None,
                )?;
            }
            target.enabled = enabled;
            Ok((target, migrated_count))
        }
        _ => Err(AppError::permission(
            "System-wide startup entries cannot be modified in Standard User mode.",
        )),
    }
}

pub fn set_startup_entry_enabled(
    platform: &dyn HygienePlatform,
    data_dir: &Path,
    entry_id: &str,
    enabled: bool,
) -> Result<StartupEntry, AppError> {
    Ok(set_startup_entry_enabled_with_migration(platform, data_dir, entry_id, enabled)?.0)
}

fn set_approved_entry_enabled(
    platform: &dyn HygienePlatform,
    scope: StartupApprovedScope,
    value_name: &str,
    entry: &mut StartupEntry,
    enabled: bool,
) -> Result<(), AppError> {
    let bytes = if enabled {
        encode_startup_approved_enabled()
    } else {
        encode_startup_approved_disabled(timestamp_to_windows_filetime(Timestamp::now()))
    };
    platform.write_hkcu_startup_approved(scope, value_name, &bytes)?;
    entry.enabled = enabled;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};

    use tempfile::TempDir;

    use crate::core::error::{AppError, ErrorCode};
    use crate::core::platform::hygiene::{
        DeleteStatus, HygienePlatform, KnownCacheSpec, RawMsixStartupTask, RawMsixStateValue,
        RawRegistryStartupEntry, StartupApprovedScope, StartupFolders,
    };
    use crate::modules::hygiene::types::{StartupReadOnlyKind, StartupSource};

    use super::*;

    type MsixWriteRecord = (String, String, u32, Option<u64>, Option<u32>);

    struct MockStartupPlatform {
        hkcu_entries: Mutex<Vec<(String, String, bool)>>,
        hklm_entries: Vec<(String, String)>,
        hklm_wow64_entries: Vec<(String, String)>,
        user_startup_dir: Option<PathBuf>,
        common_startup_dir: Option<PathBuf>,
        approved: Mutex<HashMap<StartupApprovedScope, HashMap<String, Vec<u8>>>>,
        approved_exact_names: Mutex<Vec<(StartupApprovedScope, String, Vec<u8>)>>,
        deleted_approved: Mutex<Vec<(StartupApprovedScope, String)>>,
        op_log: Mutex<Vec<String>>,
        fail_set_hkcu: AtomicBool,
        msix_tasks: Mutex<Vec<RawMsixStartupTask>>,
        msix_state_overrides: Mutex<HashMap<(String, String), RawMsixStateValue>>,
        msix_writes: Mutex<Vec<MsixWriteRecord>>,
    }

    impl MockStartupPlatform {
        fn empty() -> Self {
            Self {
                hkcu_entries: Mutex::new(Vec::new()),
                hklm_entries: Vec::new(),
                hklm_wow64_entries: Vec::new(),
                user_startup_dir: None,
                common_startup_dir: None,
                approved: Mutex::new(HashMap::new()),
                approved_exact_names: Mutex::new(Vec::new()),
                deleted_approved: Mutex::new(Vec::new()),
                op_log: Mutex::new(Vec::new()),
                fail_set_hkcu: AtomicBool::new(false),
                msix_tasks: Mutex::new(Vec::new()),
                msix_state_overrides: Mutex::new(HashMap::new()),
                msix_writes: Mutex::new(Vec::new()),
            }
        }

        fn seed_approved(&self, scope: StartupApprovedScope, name: &str, bytes: &[u8]) {
            self.approved
                .lock()
                .unwrap()
                .entry(scope)
                .or_default()
                .insert(name.to_ascii_lowercase(), bytes.to_vec());
        }
    }

    impl HygienePlatform for MockStartupPlatform {
        fn resolve_known_cache_targets(&self, _temp_min_age_hours: u32) -> Vec<KnownCacheSpec> {
            Vec::new()
        }

        fn delete_to_recycle_bin(&self, _path: &Path) -> DeleteStatus {
            DeleteStatus::Deleted
        }

        fn delete_batch_to_recycle_bin(&self, paths: &[PathBuf]) -> Vec<DeleteStatus> {
            vec![DeleteStatus::Deleted; paths.len()]
        }

        fn delete_permanently(&self, _path: &Path) -> DeleteStatus {
            DeleteStatus::Deleted
        }

        fn list_registry_run_entries(&self) -> Result<Vec<RawRegistryStartupEntry>, AppError> {
            let mut out = Vec::new();
            for (name, command, expand_env) in self.hkcu_entries.lock().unwrap().iter() {
                out.push(RawRegistryStartupEntry {
                    source: StartupSource::HkcuRun,
                    name: name.clone(),
                    command: command.clone(),
                    location: r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run".to_string(),
                    expand_env: *expand_env,
                });
            }
            for (name, command) in &self.hklm_entries {
                out.push(RawRegistryStartupEntry {
                    source: StartupSource::HklmRun,
                    name: name.clone(),
                    command: command.clone(),
                    location: r"HKLM\Software\Microsoft\Windows\CurrentVersion\Run".to_string(),
                    expand_env: false,
                });
            }
            for (name, command) in &self.hklm_wow64_entries {
                out.push(RawRegistryStartupEntry {
                    source: StartupSource::HklmRunWow64,
                    name: name.clone(),
                    command: command.clone(),
                    location: r"HKLM\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run"
                        .to_string(),
                    expand_env: false,
                });
            }
            Ok(out)
        }

        fn set_hkcu_run_value(
            &self,
            name: &str,
            command: &str,
            expand_env: bool,
        ) -> Result<(), AppError> {
            self.op_log.lock().unwrap().push(format!("set_hkcu:{name}"));
            if self.fail_set_hkcu.load(AtomicOrdering::SeqCst) {
                return Err(AppError::internal(
                    ErrorCode::RegistryError,
                    "Injected HKCU registry write failure",
                ));
            }
            let mut entries = self.hkcu_entries.lock().unwrap();
            entries.retain(|(existing, _, _)| !existing.eq_ignore_ascii_case(name));
            entries.push((name.to_string(), command.to_string(), expand_env));
            Ok(())
        }

        fn delete_hkcu_run_value(&self, name: &str) -> Result<(), AppError> {
            let mut entries = self.hkcu_entries.lock().unwrap();
            let before = entries.len();
            entries.retain(|(existing, _, _)| !existing.eq_ignore_ascii_case(name));
            if entries.len() == before {
                return Err(AppError::user(
                    ErrorCode::RegistryError,
                    format!("Startup entry '{name}' was not found."),
                ));
            }
            Ok(())
        }

        fn startup_folders(&self) -> StartupFolders {
            StartupFolders {
                user_folder: self.user_startup_dir.clone(),
                common_folder: self.common_startup_dir.clone(),
            }
        }

        fn read_startup_approved(
            &self,
            scope: StartupApprovedScope,
        ) -> Result<HashMap<String, Vec<u8>>, AppError> {
            Ok(self
                .approved
                .lock()
                .unwrap()
                .get(&scope)
                .cloned()
                .unwrap_or_default())
        }

        fn write_hkcu_startup_approved(
            &self,
            scope: StartupApprovedScope,
            value_name: &str,
            bytes: &[u8],
        ) -> Result<(), AppError> {
            self.op_log
                .lock()
                .unwrap()
                .push(format!("write_approved:{scope:?}:{value_name}"));
            self.approved_exact_names.lock().unwrap().push((
                scope,
                value_name.to_string(),
                bytes.to_vec(),
            ));
            self.approved
                .lock()
                .unwrap()
                .entry(scope)
                .or_default()
                .insert(value_name.to_ascii_lowercase(), bytes.to_vec());
            Ok(())
        }

        fn delete_hkcu_startup_approved(
            &self,
            scope: StartupApprovedScope,
            value_name: &str,
        ) -> Result<(), AppError> {
            self.op_log
                .lock()
                .unwrap()
                .push(format!("delete_approved:{scope:?}:{value_name}"));
            self.deleted_approved
                .lock()
                .unwrap()
                .push((scope, value_name.to_string()));
            if let Some(map) = self.approved.lock().unwrap().get_mut(&scope) {
                map.remove(&value_name.to_ascii_lowercase());
            }
            Ok(())
        }

        fn list_msix_startup_tasks(&self) -> Result<Vec<RawMsixStartupTask>, AppError> {
            Ok(self.msix_tasks.lock().unwrap().clone())
        }

        fn read_msix_startup_state(
            &self,
            package_family_name: &str,
            task_id: &str,
        ) -> Result<Option<RawMsixStateValue>, AppError> {
            let key = (
                package_family_name.to_ascii_lowercase(),
                task_id.to_ascii_lowercase(),
            );
            if let Some(&override_val) = self.msix_state_overrides.lock().unwrap().get(&key) {
                return Ok(Some(override_val));
            }
            Ok(self
                .msix_tasks
                .lock()
                .unwrap()
                .iter()
                .find(|t| {
                    t.package_family_name
                        .eq_ignore_ascii_case(package_family_name)
                        && t.task_id.eq_ignore_ascii_case(task_id)
                })
                .map(|t| t.state))
        }

        fn write_msix_startup_state(
            &self,
            package_family_name: &str,
            task_id: &str,
            state: u32,
            last_disabled_unix_secs: Option<u64>,
            user_enabled_once: Option<u32>,
        ) -> Result<(), AppError> {
            self.msix_writes.lock().unwrap().push((
                package_family_name.to_string(),
                task_id.to_string(),
                state,
                last_disabled_unix_secs,
                user_enabled_once,
            ));
            for task in self.msix_tasks.lock().unwrap().iter_mut() {
                if task
                    .package_family_name
                    .eq_ignore_ascii_case(package_family_name)
                    && task.task_id.eq_ignore_ascii_case(task_id)
                {
                    task.state = RawMsixStateValue::Dword(state);
                }
            }
            Ok(())
        }
    }

    fn corrupt_backup_files(data_dir: &Path) -> Vec<PathBuf> {
        fs::read_dir(data_dir)
            .unwrap()
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| {
                path.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with("startup-backup.json.corrupt."))
            })
            .collect()
    }

    #[test]
    fn timestamp_to_windows_filetime_handles_unix_epoch_and_pre_1601() {
        let unix_epoch = Timestamp::from_second(0).unwrap();
        assert_eq!(
            timestamp_to_windows_filetime(unix_epoch),
            116_444_736_000_000_000
        );

        let unix_plus_half_sec = Timestamp::new(1, 500_000_000).unwrap();
        assert_eq!(
            timestamp_to_windows_filetime(unix_plus_half_sec),
            116_444_736_015_000_000
        );

        let pre_1601 = Timestamp::from_second(-11_644_473_601).unwrap();
        assert_eq!(timestamp_to_windows_filetime(pre_1601), 0);
    }

    #[test]
    fn toggle_hkcu_run_and_user_folder_writes_startup_approved_without_deleting_or_moving() {
        let dir = TempDir::new().unwrap();
        let data_dir = dir.path().join("data");
        let user_startup = dir.path().join("user-startup");
        fs::create_dir_all(&data_dir).unwrap();
        fs::create_dir_all(&user_startup).unwrap();

        let shortcut = user_startup.join("Discord.lnk");
        fs::write(&shortcut, b"discord-shortcut").unwrap();

        let platform = MockStartupPlatform {
            hkcu_entries: Mutex::new(vec![(
                "DevHelper".to_string(),
                r"C:\Tools\DevHelper.exe --tray".to_string(),
                true,
            )]),
            user_startup_dir: Some(user_startup.clone()),
            ..MockStartupPlatform::empty()
        };

        let hkcu_id = make_entry_id(StartupSource::HkcuRun, "DevHelper");
        let folder_id = make_entry_id(StartupSource::UserStartupFolder, "Discord.lnk");

        // Disable HKCU Run -> value remains intact, StartupApproved\Run written with 0x03.
        let disabled_run =
            set_startup_entry_enabled(&platform, &data_dir, &hkcu_id, false).unwrap();
        assert!(!disabled_run.enabled);
        assert_eq!(
            platform.hkcu_entries.lock().unwrap().len(),
            1,
            "HKCU Run value must stay intact when disabled via StartupApproved"
        );
        assert!(!backup_store_path(&data_dir).exists());

        // Disable User Startup Folder -> shortcut file stays in place, StartupApproved\StartupFolder
        // written under exact filename `Discord.lnk` (not stem `Discord`).
        let disabled_folder =
            set_startup_entry_enabled(&platform, &data_dir, &folder_id, false).unwrap();
        assert!(!disabled_folder.enabled);
        assert!(shortcut.exists());
        assert!(!backup_store_path(&data_dir).exists());

        {
            let writes = platform.approved_exact_names.lock().unwrap();
            assert_eq!(writes[0].0, StartupApprovedScope::HkcuRun);
            assert_eq!(writes[0].1, "DevHelper");
            assert_eq!(&writes[0].2[0..4], &[0x03, 0, 0, 0]);
            assert_eq!(writes[1].0, StartupApprovedScope::HkcuStartupFolder);
            assert_eq!(writes[1].1, "Discord.lnk");
            assert_eq!(&writes[1].2[0..4], &[0x03, 0, 0, 0]);
        }

        // Snapshot reflects both disabled via StartupApproved.
        let mid = list_startup_entries(&platform, &data_dir).unwrap();
        assert!(mid.entries.iter().all(|e| !e.enabled));

        // Re-enable both -> writes 0x02 + zeroes.
        let enabled_run = set_startup_entry_enabled(&platform, &data_dir, &hkcu_id, true).unwrap();
        let enabled_folder =
            set_startup_entry_enabled(&platform, &data_dir, &folder_id, true).unwrap();
        assert!(enabled_run.enabled);
        assert!(enabled_folder.enabled);

        {
            let writes = platform.approved_exact_names.lock().unwrap();
            assert_eq!(writes[2].2.as_slice(), &encode_startup_approved_enabled());
            assert_eq!(writes[3].2.as_slice(), &encode_startup_approved_enabled());
        }
    }

    #[test]
    fn hklm_and_common_folder_entries_reflect_readonly_startup_approved_state() {
        let dir = TempDir::new().unwrap();
        let data_dir = dir.path().join("data");
        let common_startup = dir.path().join("common-startup");
        fs::create_dir_all(&data_dir).unwrap();
        fs::create_dir_all(&common_startup).unwrap();
        fs::write(common_startup.join("GlobalAgent.lnk"), b"agent").unwrap();

        let platform = MockStartupPlatform {
            hklm_entries: vec![(
                "SecurityHealth".to_string(),
                r"C:\Windows\System32\SecurityHealthSystray.exe".to_string(),
            )],
            hklm_wow64_entries: vec![(
                "Legacy32".to_string(),
                r"C:\Program Files (x86)\Legacy\app.exe".to_string(),
            )],
            common_startup_dir: Some(common_startup),
            ..MockStartupPlatform::empty()
        };

        let disabled_bytes = encode_startup_approved_disabled(133_000_000_000_000_000);
        platform.seed_approved(
            StartupApprovedScope::HklmRun,
            "SecurityHealth",
            &disabled_bytes,
        );
        platform.seed_approved(StartupApprovedScope::HklmRun32, "Legacy32", &disabled_bytes);
        platform.seed_approved(
            StartupApprovedScope::HklmStartupFolder,
            "GlobalAgent.lnk",
            &disabled_bytes,
        );

        let snapshot = list_startup_entries(&platform, &data_dir).unwrap();
        assert_eq!(snapshot.entries.len(), 3);
        assert_eq!(snapshot.read_only_count, 3);
        for entry in &snapshot.entries {
            assert!(
                !entry.enabled,
                "HKLM entry '{}' must reflect StartupApproved disabled",
                entry.name
            );
            assert!(!entry.can_modify);
            assert_eq!(
                entry.read_only_kind,
                Some(StartupReadOnlyKind::AdminRequired)
            );
        }
    }

    #[test]
    fn migrates_legacy_hkcu_and_folder_backups_atomically_and_cleans_up_files() {
        let dir = TempDir::new().unwrap();
        let data_dir = dir.path().join("data");
        let backup_dir = data_dir.join(DISABLED_STARTUP_DIR);
        let user_startup = dir.path().join("user-startup");
        fs::create_dir_all(&backup_dir).unwrap();
        fs::create_dir_all(&user_startup).unwrap();

        let orig_shortcut = user_startup.join("MyTool.lnk");
        let stored_backup = backup_dir.join("1000-1-MyTool.lnk");
        fs::write(&stored_backup, b"shortcut-payload").unwrap();

        let legacy_store = StartupBackupStore {
            entries: vec![
                DisabledStartupBackup {
                    id: make_entry_id(StartupSource::HkcuRun, "ExpandApp"),
                    name: "ExpandApp".to_string(),
                    command: r"%LOCALAPPDATA%\ExpandApp\app.exe".to_string(),
                    location: r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run".to_string(),
                    source: StartupSource::HkcuRun,
                    disabled_at: Timestamp::now().to_string(),
                    expand_env: true,
                    original_file_path: None,
                    backup_file_path: None,
                },
                DisabledStartupBackup {
                    id: make_entry_id(StartupSource::UserStartupFolder, "MyTool.lnk"),
                    name: "MyTool".to_string(),
                    command: orig_shortcut.to_string_lossy().into_owned(),
                    location: user_startup.to_string_lossy().into_owned(),
                    source: StartupSource::UserStartupFolder,
                    disabled_at: Timestamp::now().to_string(),
                    expand_env: false,
                    original_file_path: Some(orig_shortcut.to_string_lossy().into_owned()),
                    backup_file_path: Some(stored_backup.to_string_lossy().into_owned()),
                },
            ],
        };
        fs::write(
            backup_store_path(&data_dir),
            serde_json::to_string_pretty(&legacy_store).unwrap(),
        )
        .unwrap();

        let platform = MockStartupPlatform {
            user_startup_dir: Some(user_startup),
            ..MockStartupPlatform::empty()
        };

        let snapshot = list_startup_entries(&platform, &data_dir).unwrap();
        assert_eq!(snapshot.migrated_legacy_count, 2);
        assert!(snapshot.warnings.is_empty());
        assert_eq!(snapshot.entries.len(), 2);
        assert!(snapshot.entries.iter().all(|e| !e.enabled));

        // Verify crash-safe ordering: StartupApproved written BEFORE HKCU Run restore.
        let log = platform.op_log.lock().unwrap();
        let write_pos = log
            .iter()
            .position(|op| op == "write_approved:HkcuRun:ExpandApp")
            .unwrap();
        let set_pos = log
            .iter()
            .position(|op| op == "set_hkcu:ExpandApp")
            .unwrap();
        assert!(
            write_pos < set_pos,
            "StartupApproved disabled flag must be written before restoring HKCU Run value"
        );

        // Verify expand_env preserved and shortcut moved back.
        let hkcu = platform.hkcu_entries.lock().unwrap();
        assert_eq!(hkcu.len(), 1);
        assert!(hkcu[0].2, "REG_EXPAND_SZ expand_env must be preserved");
        assert!(orig_shortcut.exists());
        assert_eq!(fs::read(&orig_shortcut).unwrap(), b"shortcut-payload");

        // Verify legacy backup file and empty disabled-startup dir cleaned up.
        assert!(!backup_store_path(&data_dir).exists());
        assert!(!backup_dir.exists());
    }

    #[test]
    fn legacy_migration_does_not_clobber_reinstalled_live_entry() {
        let dir = TempDir::new().unwrap();
        let data_dir = dir.path().join("data");
        let backup_dir = data_dir.join(DISABLED_STARTUP_DIR);
        let user_startup = dir.path().join("user-startup");
        fs::create_dir_all(&backup_dir).unwrap();
        fs::create_dir_all(&user_startup).unwrap();

        let live_shortcut = user_startup.join("Reinstalled.lnk");
        fs::write(&live_shortcut, b"new-live-version").unwrap();
        let stale_backup = backup_dir.join("1000-1-Reinstalled.lnk");
        fs::write(&stale_backup, b"old-stale-version").unwrap();

        let legacy_store = StartupBackupStore {
            entries: vec![
                DisabledStartupBackup {
                    id: "hkcu:spacedapp".to_string(),
                    name: " SpacedApp ".to_string(),
                    command: r"C:\Old\SpacedApp.exe".to_string(),
                    location: r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run".to_string(),
                    source: StartupSource::HkcuRun,
                    disabled_at: Timestamp::now().to_string(),
                    expand_env: false,
                    original_file_path: None,
                    backup_file_path: None,
                },
                DisabledStartupBackup {
                    id: make_entry_id(StartupSource::UserStartupFolder, "Reinstalled.lnk"),
                    name: "Reinstalled".to_string(),
                    command: live_shortcut.to_string_lossy().into_owned(),
                    location: user_startup.to_string_lossy().into_owned(),
                    source: StartupSource::UserStartupFolder,
                    disabled_at: Timestamp::now().to_string(),
                    expand_env: false,
                    original_file_path: Some(live_shortcut.to_string_lossy().into_owned()),
                    backup_file_path: Some(stale_backup.to_string_lossy().into_owned()),
                },
            ],
        };
        fs::write(
            backup_store_path(&data_dir),
            serde_json::to_string_pretty(&legacy_store).unwrap(),
        )
        .unwrap();

        let platform = MockStartupPlatform {
            hkcu_entries: Mutex::new(vec![(
                " SpacedApp ".to_string(),
                r"C:\New\SpacedApp.exe".to_string(),
                false,
            )]),
            user_startup_dir: Some(user_startup),
            ..MockStartupPlatform::empty()
        };

        let snapshot = list_startup_entries(&platform, &data_dir).unwrap();
        assert_eq!(snapshot.migrated_legacy_count, 2);
        assert!(snapshot.warnings.is_empty());
        assert!(!backup_store_path(&data_dir).exists());
        assert!(!stale_backup.exists());
        assert_eq!(fs::read(&live_shortcut).unwrap(), b"new-live-version");

        let run_entry = snapshot
            .entries
            .iter()
            .find(|e| e.source == StartupSource::HkcuRun)
            .unwrap();
        assert_eq!(run_entry.command, r"C:\New\SpacedApp.exe");
        assert!(run_entry.enabled);
    }

    #[test]
    fn legacy_migration_retains_missing_or_symlink_backup_with_warning_and_omits_from_entries() {
        let dir = TempDir::new().unwrap();
        let data_dir = dir.path().join("data");
        let backup_dir = data_dir.join(DISABLED_STARTUP_DIR);
        let user_startup = dir.path().join("user-startup");
        let outside_dir = dir.path().join("outside");
        fs::create_dir_all(&backup_dir).unwrap();
        fs::create_dir_all(&user_startup).unwrap();
        fs::create_dir_all(&outside_dir).unwrap();

        let outside_victim = outside_dir.join("Victim.lnk");
        fs::write(&outside_victim, b"do-not-touch").unwrap();

        let missing_dest = user_startup.join("MissingApp.lnk");
        let missing_stored = backup_dir.join("1000-1-MissingApp.lnk");
        let escaped_dest = user_startup.join("Victim.lnk");

        let legacy_store = StartupBackupStore {
            entries: vec![
                DisabledStartupBackup {
                    id: make_entry_id(StartupSource::HkcuRun, "ValidRun"),
                    name: "ValidRun".to_string(),
                    command: r"C:\Apps\ValidRun.exe".to_string(),
                    location: r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run".to_string(),
                    source: StartupSource::HkcuRun,
                    disabled_at: Timestamp::now().to_string(),
                    expand_env: false,
                    original_file_path: None,
                    backup_file_path: None,
                },
                DisabledStartupBackup {
                    id: make_entry_id(StartupSource::UserStartupFolder, "MissingApp.lnk"),
                    name: "MissingApp".to_string(),
                    command: missing_dest.to_string_lossy().into_owned(),
                    location: user_startup.to_string_lossy().into_owned(),
                    source: StartupSource::UserStartupFolder,
                    disabled_at: Timestamp::now().to_string(),
                    expand_env: false,
                    original_file_path: Some(missing_dest.to_string_lossy().into_owned()),
                    backup_file_path: Some(missing_stored.to_string_lossy().into_owned()),
                },
                DisabledStartupBackup {
                    id: make_entry_id(StartupSource::UserStartupFolder, "Victim.lnk"),
                    name: "Victim".to_string(),
                    command: escaped_dest.to_string_lossy().into_owned(),
                    location: user_startup.to_string_lossy().into_owned(),
                    source: StartupSource::UserStartupFolder,
                    disabled_at: Timestamp::now().to_string(),
                    expand_env: false,
                    original_file_path: Some(escaped_dest.to_string_lossy().into_owned()),
                    backup_file_path: Some(outside_victim.to_string_lossy().into_owned()),
                },
            ],
        };
        fs::write(
            backup_store_path(&data_dir),
            serde_json::to_string_pretty(&legacy_store).unwrap(),
        )
        .unwrap();

        let platform = MockStartupPlatform {
            user_startup_dir: Some(user_startup),
            ..MockStartupPlatform::empty()
        };

        let snapshot = list_startup_entries(&platform, &data_dir).unwrap();
        assert_eq!(snapshot.migrated_legacy_count, 1);
        assert_eq!(snapshot.warnings.len(), 2);
        assert_eq!(
            snapshot.entries.len(),
            1,
            "retained unmigrated records must be omitted from StartupSnapshot.entries"
        );
        assert_eq!(snapshot.entries[0].name, "ValidRun");
        assert!(!snapshot.entries[0].enabled);

        // Failing records remain safely preserved in startup-backup.json; outside file untouched.
        let retained = load_backup_store(&data_dir).unwrap();
        assert_eq!(retained.entries.len(), 2);
        assert!(outside_victim.exists());
        assert!(!escaped_dest.exists());
    }

    #[test]
    fn legacy_migration_rolls_back_startup_approved_when_hkcu_restore_fails() {
        let dir = TempDir::new().unwrap();
        let data_dir = dir.path().join("data");
        fs::create_dir_all(&data_dir).unwrap();

        let legacy_store = StartupBackupStore {
            entries: vec![DisabledStartupBackup {
                id: make_entry_id(StartupSource::HkcuRun, "FailingApp"),
                name: "FailingApp".to_string(),
                command: r"C:\Apps\FailingApp.exe".to_string(),
                location: r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run".to_string(),
                source: StartupSource::HkcuRun,
                disabled_at: Timestamp::now().to_string(),
                expand_env: false,
                original_file_path: None,
                backup_file_path: None,
            }],
        };
        fs::write(
            backup_store_path(&data_dir),
            serde_json::to_string_pretty(&legacy_store).unwrap(),
        )
        .unwrap();

        let platform = MockStartupPlatform::empty();
        platform.fail_set_hkcu.store(true, AtomicOrdering::SeqCst);

        let snapshot = list_startup_entries(&platform, &data_dir).unwrap();
        assert_eq!(snapshot.migrated_legacy_count, 0);
        assert_eq!(snapshot.warnings.len(), 1);
        assert!(snapshot.entries.is_empty());

        assert_eq!(
            platform.deleted_approved.lock().unwrap().as_slice(),
            &[(StartupApprovedScope::HkcuRun, "FailingApp".to_string())]
        );
        assert!(
            platform
                .read_startup_approved(StartupApprovedScope::HkcuRun)
                .unwrap()
                .is_empty()
        );
        assert_eq!(load_backup_store(&data_dir).unwrap().entries.len(), 1);
    }

    #[test]
    fn legacy_migration_restores_preexisting_startup_approved_bytes_on_rollback() {
        let dir = TempDir::new().unwrap();
        let data_dir = dir.path().join("data");
        fs::create_dir_all(&data_dir).unwrap();

        let legacy_store = StartupBackupStore {
            entries: vec![DisabledStartupBackup {
                id: make_entry_id(StartupSource::HkcuRun, "FailingApp"),
                name: "FailingApp".to_string(),
                command: r"C:\Apps\FailingApp.exe".to_string(),
                location: r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run".to_string(),
                source: StartupSource::HkcuRun,
                disabled_at: Timestamp::now().to_string(),
                expand_env: false,
                original_file_path: None,
                backup_file_path: None,
            }],
        };
        fs::write(
            backup_store_path(&data_dir),
            serde_json::to_string_pretty(&legacy_store).unwrap(),
        )
        .unwrap();

        let original_bytes = vec![
            0x02, 0x00, 0x00, 0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88,
        ];
        let platform = MockStartupPlatform::empty();
        platform
            .approved
            .lock()
            .unwrap()
            .entry(StartupApprovedScope::HkcuRun)
            .or_default()
            .insert("failingapp".to_string(), original_bytes.clone());
        platform.fail_set_hkcu.store(true, AtomicOrdering::SeqCst);

        let snapshot = list_startup_entries(&platform, &data_dir).unwrap();
        assert_eq!(snapshot.migrated_legacy_count, 0);
        assert_eq!(snapshot.warnings.len(), 1);
        assert!(
            platform.deleted_approved.lock().unwrap().is_empty(),
            "rollback must restore pre-existing bytes instead of deleting the value"
        );
        assert_eq!(
            platform
                .read_startup_approved(StartupApprovedScope::HkcuRun)
                .unwrap()
                .get("failingapp"),
            Some(&original_bytes),
            "pre-existing StartupApproved bytes must be restored verbatim on rollback"
        );

        // Also verify rollback helper restores pre-existing bytes or deletes when absent for StartupFolder.
        let folder_bytes = vec![
            0x02, 0x00, 0x00, 0x00, 0xAA, 0xBB, 0xCC, 0xDD, 0x01, 0x02, 0x03, 0x04,
        ];
        platform
            .write_hkcu_startup_approved(
                StartupApprovedScope::HkcuStartupFolder,
                "App.lnk",
                &encode_startup_approved_disabled(1234),
            )
            .unwrap();
        rollback_startup_approved(
            &platform,
            StartupApprovedScope::HkcuStartupFolder,
            "App.lnk",
            Some(&folder_bytes),
            "App",
        );
        assert_eq!(
            platform
                .read_startup_approved(StartupApprovedScope::HkcuStartupFolder)
                .unwrap()
                .get("app.lnk"),
            Some(&folder_bytes)
        );
        rollback_startup_approved(
            &platform,
            StartupApprovedScope::HkcuStartupFolder,
            "App.lnk",
            None,
            "App",
        );
        assert!(
            platform
                .read_startup_approved(StartupApprovedScope::HkcuStartupFolder)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn corrupt_backup_json_is_renamed_and_returns_error_without_stranding_startup_file() {
        let dir = TempDir::new().unwrap();
        let data_dir = dir.path().join("data");
        let user_startup = dir.path().join("user-startup");
        fs::create_dir_all(&data_dir).unwrap();
        fs::create_dir_all(&user_startup).unwrap();

        let shortcut = user_startup.join("MyTool.lnk");
        fs::write(&shortcut, b"shortcut-bytes").unwrap();

        let platform = MockStartupPlatform {
            hkcu_entries: Mutex::new(vec![(
                "DevHelper".to_string(),
                r"C:\Tools\DevHelper.exe".to_string(),
                false,
            )]),
            user_startup_dir: Some(user_startup),
            ..MockStartupPlatform::empty()
        };

        let backup_path = data_dir.join(BACKUP_FILE_NAME);
        fs::write(&backup_path, "{broken").unwrap();

        let hkcu_id = make_entry_id(StartupSource::HkcuRun, "DevHelper");
        let reg_err = set_startup_entry_enabled(&platform, &data_dir, &hkcu_id, false).unwrap_err();
        assert_eq!(reg_err.code, ErrorCode::Internal);
        assert!(!backup_path.exists());
        let corrupt_after = corrupt_backup_files(&data_dir);
        assert_eq!(corrupt_after.len(), 1);
        assert_eq!(fs::read_to_string(&corrupt_after[0]).unwrap(), "{broken");
        assert_eq!(platform.hkcu_entries.lock().unwrap().len(), 1);
        assert!(shortcut.exists());

        let refreshed = list_startup_entries(&platform, &data_dir).unwrap();
        assert_eq!(refreshed.entries.len(), 2);
        assert_eq!(corrupt_backup_files(&data_dir).len(), 1);
    }

    #[test]
    fn distinct_whitespace_names_do_not_collide_in_entry_id() {
        assert_ne!(
            make_entry_id(StartupSource::HkcuRun, "MyApp"),
            make_entry_id(StartupSource::HkcuRun, " MyApp ")
        );
    }

    #[cfg(windows)]
    #[test]
    fn path_slot_occupied_detects_broken_junction_where_exists_returns_false() {
        let dir = TempDir::new().unwrap();
        let target = dir.path().join("vanishing-target");
        let broken_link = dir.path().join("startup-backup.json.corrupt.slot");
        let unused_slot = dir.path().join("startup-backup.json.corrupt.free");
        fs::create_dir_all(&target).unwrap();

        let status = std::process::Command::new("cmd")
            .args([
                "/C",
                "mklink",
                "/J",
                &broken_link.to_string_lossy(),
                &target.to_string_lossy(),
            ])
            .status()
            .unwrap();
        assert!(status.success(), "mklink /J should succeed");
        fs::remove_dir(&target).unwrap();

        assert!(!broken_link.exists());
        assert!(path_slot_occupied(&broken_link));
        assert!(!path_slot_occupied(&unused_slot));

        let _ = fs::remove_dir(&broken_link);
    }

    #[test]
    fn decode_msix_state_maps_all_known_policy_and_unknown_values() {
        assert_eq!(
            decode_msix_state(RawMsixStateValue::Dword(0)),
            (false, true, None, None)
        );
        assert_eq!(
            decode_msix_state(RawMsixStateValue::Dword(1)),
            (false, true, None, None)
        );
        assert_eq!(
            decode_msix_state(RawMsixStateValue::Dword(2)),
            (true, true, None, None)
        );

        let (en3, mod3, kind3, reason3) = decode_msix_state(RawMsixStateValue::Dword(3));
        assert!(!en3 && !mod3);
        assert_eq!(kind3, Some(StartupReadOnlyKind::PolicyManaged));
        assert!(reason3.is_some());

        let (en4, mod4, kind4, reason4) = decode_msix_state(RawMsixStateValue::Dword(4));
        assert!(en4 && !mod4);
        assert_eq!(kind4, Some(StartupReadOnlyKind::PolicyManaged));
        assert!(reason4.is_some());

        for unknown in [RawMsixStateValue::Dword(5), RawMsixStateValue::Other] {
            let (en, can_mod, kind, reason) = decode_msix_state(unknown);
            assert!(!en && !can_mod);
            assert_eq!(kind, Some(StartupReadOnlyKind::WindowsSettingsManaged));
            assert!(reason.is_some());
        }
    }

    #[test]
    fn humanize_msix_display_name_handles_verbatim_resource_opaque_hex_and_camel_case() {
        assert_eq!(
            humanize_msix_display_name(
                Some("Microsoft Teams"),
                "MSTeams_8wekyb3d8bbwe",
                "TeamsStartupTask"
            ),
            "Microsoft Teams"
        );

        let spotify = humanize_msix_display_name(
            Some("ms-resource:AppTitle"),
            "SpotifyAB.SpotifyMusic_zpdnekdrzrea0",
            "Spotify",
        );
        assert_eq!(spotify, "Spotify Music");
        assert!(!spotify.contains("ms-resource:"));
        assert!(!spotify.contains("_zpdnekdrzrea0"));

        let defender = humanize_msix_display_name(
            None,
            "Microsoft.6365217CE6EB4_8wekyb3d8bbwe",
            "microsoftdefender",
        );
        assert!(!defender.contains("6365217CE6EB4"));
        assert!(!defender.is_empty());

        let terminal = humanize_msix_display_name(
            None,
            "Microsoft.WindowsTerminal_8wekyb3d8bbwe",
            "StartTerminalOnLoginTask",
        );
        assert_eq!(terminal, "Windows Terminal");
    }

    #[test]
    fn multi_task_msix_package_disambiguates_display_names_and_ids() {
        let dir = TempDir::new().unwrap();
        let data_dir = dir.path().join("data");
        fs::create_dir_all(&data_dir).unwrap();

        let platform = MockStartupPlatform::empty();
        *platform.msix_tasks.lock().unwrap() = vec![
            RawMsixStartupTask {
                package_family_name: "SpotifyAB.SpotifyMusic_zpdnekdrzrea0".to_string(),
                task_id: "Spotify".to_string(),
                state: RawMsixStateValue::Dword(2),
                package_full_name: Some("SpotifyAB.SpotifyMusic_1.313.0.0_x64__zpdnekdrzrea0".to_string()),
                display_name: Some("Spotify".to_string()),
                package_root_folder: Some(r"C:\Program Files\WindowsApps\SpotifyAB.SpotifyMusic_1.313.0.0_x64__zpdnekdrzrea0".to_string()),
            },
            RawMsixStartupTask {
                package_family_name: "SpotifyAB.SpotifyMusic_zpdnekdrzrea0".to_string(),
                task_id: "SpotifyLauncher".to_string(),
                state: RawMsixStateValue::Dword(1),
                package_full_name: Some("SpotifyAB.SpotifyMusic_1.313.0.0_x64__zpdnekdrzrea0".to_string()),
                display_name: Some("Spotify".to_string()),
                package_root_folder: Some(r"C:\Program Files\WindowsApps\SpotifyAB.SpotifyMusic_1.313.0.0_x64__zpdnekdrzrea0".to_string()),
            },
        ];

        let snapshot = list_startup_entries(&platform, &data_dir).unwrap();
        assert_eq!(snapshot.entries.len(), 2);
        let id1 = make_msix_entry_id("SpotifyAB.SpotifyMusic_zpdnekdrzrea0", "Spotify");
        let id2 = make_msix_entry_id("SpotifyAB.SpotifyMusic_zpdnekdrzrea0", "SpotifyLauncher");
        assert_eq!(id1, "msix:spotifyab.spotifymusic_zpdnekdrzrea0/spotify");
        assert_eq!(
            id2,
            "msix:spotifyab.spotifymusic_zpdnekdrzrea0/spotifylauncher"
        );

        let e1 = snapshot.entries.iter().find(|e| e.id == id1).unwrap();
        let e2 = snapshot.entries.iter().find(|e| e.id == id2).unwrap();
        assert_ne!(
            e1.name, e2.name,
            "multi-task MSIX entries must have distinct display names"
        );
        assert_eq!(e1.location, "Windows App Startup");
        assert_eq!(
            e1.package_family_name.as_deref(),
            Some("SpotifyAB.SpotifyMusic_zpdnekdrzrea0")
        );
    }

    #[test]
    fn toggle_msix_entry_writes_expected_state_qword_and_user_enabled_flag() {
        let dir = TempDir::new().unwrap();
        let data_dir = dir.path().join("data");
        fs::create_dir_all(&data_dir).unwrap();

        let platform = MockStartupPlatform::empty();
        *platform.msix_tasks.lock().unwrap() = vec![RawMsixStartupTask {
            package_family_name: "MSTeams_8wekyb3d8bbwe".to_string(),
            task_id: "TeamsStartupTask".to_string(),
            state: RawMsixStateValue::Dword(2),
            package_full_name: Some("MSTeams_26260.0.0.0_x64__8wekyb3d8bbwe".to_string()),
            display_name: Some("Microsoft Teams".to_string()),
            package_root_folder: Some(r"C:\Program Files\WindowsApps\MSTeams_26260".to_string()),
        }];

        let id = make_msix_entry_id("MSTeams_8wekyb3d8bbwe", "TeamsStartupTask");
        let disabled = set_startup_entry_enabled(&platform, &data_dir, &id, false).unwrap();
        assert!(!disabled.enabled);

        let enabled = set_startup_entry_enabled(&platform, &data_dir, &id, true).unwrap();
        assert!(enabled.enabled);

        let writes = platform.msix_writes.lock().unwrap();
        assert_eq!(writes.len(), 2);
        assert_eq!(writes[0].2, 1);
        assert!(writes[0].3.is_some_and(|secs| secs > 0));
        assert_eq!(writes[0].4, None);

        assert_eq!(writes[1].2, 2);
        assert_eq!(writes[1].3, None);
        assert_eq!(writes[1].4, Some(1));
    }

    #[test]
    fn toggle_msix_entry_rejects_toctou_policy_transition() {
        let dir = TempDir::new().unwrap();
        let data_dir = dir.path().join("data");
        fs::create_dir_all(&data_dir).unwrap();

        let platform = MockStartupPlatform::empty();
        *platform.msix_tasks.lock().unwrap() = vec![RawMsixStartupTask {
            package_family_name: "MSTeams_8wekyb3d8bbwe".to_string(),
            task_id: "TeamsStartupTask".to_string(),
            state: RawMsixStateValue::Dword(2),
            package_full_name: Some("MSTeams_26260.0.0.0_x64__8wekyb3d8bbwe".to_string()),
            display_name: Some("Microsoft Teams".to_string()),
            package_root_folder: Some(r"C:\Program Files\WindowsApps\MSTeams_26260".to_string()),
        }];

        // Simulate Windows policy flipping State to EnabledByPolicy (4) between list and write.
        platform.msix_state_overrides.lock().unwrap().insert(
            (
                "msteams_8wekyb3d8bbwe".to_string(),
                "teamsstartuptask".to_string(),
            ),
            RawMsixStateValue::Dword(4),
        );

        let id = make_msix_entry_id("MSTeams_8wekyb3d8bbwe", "TeamsStartupTask");
        let err = set_startup_entry_enabled(&platform, &data_dir, &id, false).unwrap_err();
        assert_eq!(err.code, ErrorCode::PermissionDenied);
        assert!(
            platform.msix_writes.lock().unwrap().is_empty(),
            "must not write MSIX state when TOCTOU re-read detects policy lock"
        );

        // Also test transition to unknown/non-DWORD state.
        platform.msix_state_overrides.lock().unwrap().insert(
            (
                "msteams_8wekyb3d8bbwe".to_string(),
                "teamsstartuptask".to_string(),
            ),
            RawMsixStateValue::Other,
        );
        let err2 = set_startup_entry_enabled(&platform, &data_dir, &id, false).unwrap_err();
        assert_eq!(err2.code, ErrorCode::PermissionDenied);
        assert!(platform.msix_writes.lock().unwrap().is_empty());
    }

    mod prop_tests {
        use proptest::prelude::*;

        use super::*;

        proptest! {
            #![proptest_config(ProptestConfig {
                failure_persistence: None,
                cases: 256,
                ..ProptestConfig::default()
            })]

            #[test]
            fn startup_approved_codec_round_trip_and_flag_parity(
                filetime in any::<u64>(),
                raw_bytes in prop::collection::vec(any::<u8>(), 0..=24),
            ) {
                prop_assert!(decode_startup_approved_enabled(None));
                prop_assert!(decode_startup_approved_enabled(Some(&[])));

                let enabled = encode_startup_approved_enabled();
                prop_assert_eq!(enabled, [0x02, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
                prop_assert!(decode_startup_approved_enabled(Some(&enabled)));

                let disabled = encode_startup_approved_disabled(filetime);
                prop_assert_eq!(&disabled[0..4], &[0x03, 0, 0, 0]);
                prop_assert_eq!(&disabled[4..12], &filetime.to_le_bytes());
                prop_assert!(!decode_startup_approved_enabled(Some(&disabled)));

                let expected = raw_bytes.first().is_none_or(|&b| (b & 0x01) == 0);
                prop_assert_eq!(decode_startup_approved_enabled(Some(&raw_bytes)), expected);
            }
        }
    }
}
