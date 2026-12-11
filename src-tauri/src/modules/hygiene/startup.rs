//! Reversible Windows Startup Manager (`HKCU`/`HKLM` Run keys + Startup folders).

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::core::atomic_io::{atomic_write_json, rename_with_retry};
use crate::core::error::{AppError, ErrorCode};
use crate::core::platform::hygiene::HygienePlatform;
use crate::modules::hygiene::path_guard;
use crate::modules::hygiene::types::{StartupEntry, StartupSnapshot, StartupSource};

const BACKUP_FILE_NAME: &str = "startup-backup.json";
const DISABLED_STARTUP_DIR: &str = "disabled-startup";
const MAX_CORRUPT_RENAME_ATTEMPTS: usize = 64;

static CORRUPT_BACKUP_SEQUENCE: AtomicU64 = AtomicU64::new(1);
static BACKUP_FILE_NONCE: AtomicU64 = AtomicU64::new(1);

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

struct CollectedStartupState {
    snapshot: StartupSnapshot,
    expand_env_by_id: HashMap<String, bool>,
    user_startup_dir: Option<PathBuf>,
}

pub fn make_entry_id(source: StartupSource, name: &str) -> String {
    format!("{}:{}", source.prefix(), name.to_ascii_lowercase())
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

fn read_folder_entries(folder: &Path, source: StartupSource, out: &mut Vec<StartupEntry>) {
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    let location = folder.to_string_lossy().into_owned();
    let can_modify = source.is_user_modifiable();
    let read_only_reason = if can_modify {
        None
    } else {
        Some("All-Users startup folder requires administrator privileges".to_string())
    };

    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if path_guard::metadata_is_reparse_or_symlink(&meta) || !meta.is_file() {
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

        out.push(StartupEntry {
            id: make_entry_id(source, file_name),
            name,
            command: path.to_string_lossy().into_owned(),
            location: location.clone(),
            source,
            enabled: true,
            can_modify,
            read_only_kind: None,
            read_only_reason: read_only_reason.clone(),
            package_family_name: None,
        });
    }
}

fn collect_startup_entries(
    platform: &dyn HygienePlatform,
    data_dir: &Path,
) -> Result<CollectedStartupState, AppError> {
    let mut entries: Vec<StartupEntry> = Vec::new();
    let mut seen_ids: HashMap<String, usize> = HashMap::new();
    let mut expand_env_by_id: HashMap<String, bool> = HashMap::new();

    for raw in platform.list_registry_run_entries()? {
        let can_modify = raw.source.is_user_modifiable();
        let read_only_reason = if can_modify {
            None
        } else {
            Some("System-wide startup entry requires administrator privileges".to_string())
        };
        let id = make_entry_id(raw.source, &raw.name);
        if seen_ids.contains_key(&id) {
            continue;
        }
        seen_ids.insert(id.clone(), entries.len());
        if raw.source == StartupSource::HkcuRun {
            expand_env_by_id.insert(id.clone(), raw.expand_env);
        }
        entries.push(StartupEntry {
            id,
            name: raw.name,
            command: raw.command,
            location: raw.location,
            source: raw.source,
            enabled: true,
            can_modify,
            read_only_kind: None,
            read_only_reason,
            package_family_name: None,
        });
    }

    let folders = platform.startup_folders();
    if let Some(ref user_dir) = folders.user_folder {
        let start = entries.len();
        read_folder_entries(user_dir, StartupSource::UserStartupFolder, &mut entries);
        for (offset, item) in entries[start..].iter().enumerate() {
            seen_ids.insert(item.id.clone(), start + offset);
        }
    }
    if let Some(ref common_dir) = folders.common_folder {
        let start = entries.len();
        read_folder_entries(common_dir, StartupSource::CommonStartupFolder, &mut entries);
        for (offset, item) in entries[start..].iter().enumerate() {
            seen_ids.insert(item.id.clone(), start + offset);
        }
    }

    // Merge backed-up disabled entries so the user can restore them in one click.
    let backup = load_backup_store(data_dir)?;
    for disabled in backup.entries {
        if seen_ids.contains_key(&disabled.id) {
            continue;
        }
        seen_ids.insert(disabled.id.clone(), entries.len());
        let can_modify = disabled.source.is_user_modifiable();
        let read_only_reason = if can_modify {
            None
        } else {
            Some("System-wide startup entry requires administrator privileges".to_string())
        };
        entries.push(StartupEntry {
            id: disabled.id,
            name: disabled.name,
            command: disabled.command,
            location: disabled.location,
            source: disabled.source,
            enabled: false,
            can_modify,
            read_only_kind: None,
            read_only_reason,
            package_family_name: None,
        });
    }

    entries.sort_by(|a, b| {
        b.can_modify.cmp(&a.can_modify).then_with(|| {
            a.name
                .to_ascii_lowercase()
                .cmp(&b.name.to_ascii_lowercase())
        })
    });

    let read_only_count =
        u32::try_from(entries.iter().filter(|e| !e.can_modify).count()).unwrap_or(u32::MAX);

    Ok(CollectedStartupState {
        snapshot: StartupSnapshot {
            entries,
            read_only_count,
            migrated_legacy_count: 0,
            warnings: Vec::new(),
            captured_at: Timestamp::now().to_string(),
        },
        expand_env_by_id,
        user_startup_dir: folders.user_folder,
    })
}

pub fn list_startup_entries(
    platform: &dyn HygienePlatform,
    data_dir: &Path,
) -> Result<StartupSnapshot, AppError> {
    Ok(collect_startup_entries(platform, data_dir)?.snapshot)
}

pub fn set_startup_entry_enabled(
    platform: &dyn HygienePlatform,
    data_dir: &Path,
    entry_id: &str,
    enabled: bool,
) -> Result<StartupEntry, AppError> {
    let collected = collect_startup_entries(platform, data_dir)?;
    let target = collected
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
            "Cannot modify system-wide startup entry '{}': requires administrator privileges.",
            target.name
        )));
    }

    if target.enabled == enabled {
        return Ok(target);
    }

    match (target.source, enabled) {
        (StartupSource::HkcuRun, false) => {
            let expand_env = collected
                .expand_env_by_id
                .get(&target.id)
                .copied()
                .unwrap_or(false);
            disable_hkcu_entry(platform, data_dir, target, expand_env)
        }
        (StartupSource::HkcuRun, true) => restore_hkcu_entry(platform, data_dir, target),
        (StartupSource::UserStartupFolder, false) => {
            disable_folder_entry(data_dir, collected.user_startup_dir.as_deref(), target)
        }
        (StartupSource::UserStartupFolder, true) => {
            restore_folder_entry(data_dir, collected.user_startup_dir.as_deref(), target)
        }
        _ => Err(AppError::permission(
            "System-wide startup entries cannot be modified in Standard User mode.",
        )),
    }
}

fn disable_hkcu_entry(
    platform: &dyn HygienePlatform,
    data_dir: &Path,
    mut entry: StartupEntry,
    expand_env: bool,
) -> Result<StartupEntry, AppError> {
    let mut store = load_backup_store(data_dir)?;
    let previous = store.clone();

    store.entries.retain(|b| b.id != entry.id);
    store.entries.push(DisabledStartupBackup {
        id: entry.id.clone(),
        name: entry.name.clone(),
        command: entry.command.clone(),
        location: entry.location.clone(),
        source: StartupSource::HkcuRun,
        disabled_at: Timestamp::now().to_string(),
        expand_env,
        original_file_path: None,
        backup_file_path: None,
    });

    save_backup_store(data_dir, &store)?;

    if let Err(err) = platform.delete_hkcu_run_value(&entry.name) {
        if let Err(rollback_err) = save_backup_store(data_dir, &previous) {
            tracing::warn!(
                entry = %entry.name,
                error = %rollback_err,
                "Failed to roll back startup backup store after HKCU delete failure"
            );
        }
        return Err(err);
    }

    entry.enabled = false;
    Ok(entry)
}

fn restore_hkcu_entry(
    platform: &dyn HygienePlatform,
    data_dir: &Path,
    mut entry: StartupEntry,
) -> Result<StartupEntry, AppError> {
    let mut store = load_backup_store(data_dir)?;
    let backup = store
        .entries
        .iter()
        .find(|b| b.id == entry.id)
        .cloned()
        .ok_or_else(|| {
            AppError::user(
                ErrorCode::InvalidInput,
                format!(
                    "Original backup for startup entry '{}' is missing.",
                    entry.name
                ),
            )
        })?;

    platform.set_hkcu_run_value(&backup.name, &backup.command, backup.expand_env)?;

    store.entries.retain(|b| b.id != entry.id);
    if let Err(err) = save_backup_store(data_dir, &store) {
        if let Err(rollback_err) = platform.delete_hkcu_run_value(&backup.name) {
            tracing::warn!(
                entry = %backup.name,
                error = %rollback_err,
                "Failed to roll back restored HKCU startup entry after backup save failure"
            );
        }
        return Err(err);
    }

    entry.enabled = true;
    Ok(entry)
}

fn ensure_regular_non_reparse_file(path: &Path, action: &str) -> Result<(), AppError> {
    let meta = fs::symlink_metadata(path).map_err(|err| {
        AppError::internal(ErrorCode::Internal, "Failed to inspect startup shortcut")
            .with_detail(err.to_string())
    })?;
    if path_guard::metadata_is_reparse_or_symlink(&meta) || !meta.is_file() {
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
            // Re-verify non-symlink regular file before cross-volume copy+delete fallback.
            ensure_regular_non_reparse_file(from, "copy")?;
            if let Ok(dst_meta) = fs::symlink_metadata(to)
                && (path_guard::metadata_is_reparse_or_symlink(&dst_meta) || dst_meta.is_dir())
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

fn disable_folder_entry(
    data_dir: &Path,
    user_startup_dir: Option<&Path>,
    mut entry: StartupEntry,
) -> Result<StartupEntry, AppError> {
    // Load and validate backup store BEFORE moving the startup shortcut out of Startup.
    let mut store = load_backup_store(data_dir)?;

    let Some(user_dir) = user_startup_dir else {
        return Err(AppError::unavailable(
            "User Startup folder could not be resolved.",
        ));
    };

    let original_path = PathBuf::from(&entry.command);
    let validated_original = path_guard::validate_candidate_under_root(user_dir, &original_path)?;
    ensure_regular_non_reparse_file(&validated_original, "disable")?;

    let file_name = original_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("startup-item");
    let backup_dir = data_dir.join(DISABLED_STARTUP_DIR);
    fs::create_dir_all(&backup_dir).map_err(|err| {
        AppError::internal(
            ErrorCode::Internal,
            "Failed to create disabled startup backup directory",
        )
        .with_detail(err.to_string())
    })?;

    let stamp = Timestamp::now().as_millisecond();
    let nonce = BACKUP_FILE_NONCE.fetch_add(1, Ordering::Relaxed);
    let backup_file = backup_dir.join(format!("{stamp}-{nonce}-{file_name}"));
    let validated_backup = path_guard::validate_destination_under_root(&backup_dir, &backup_file)?;

    let superseded_backups: Vec<PathBuf> = store
        .entries
        .iter()
        .filter(|b| b.id == entry.id)
        .filter_map(|b| b.backup_file_path.as_deref())
        .filter(|p| !p.is_empty())
        .map(PathBuf::from)
        .collect();

    move_file_resilient(&validated_original, &validated_backup)?;

    store.entries.retain(|b| b.id != entry.id);
    store.entries.push(DisabledStartupBackup {
        id: entry.id.clone(),
        name: entry.name.clone(),
        command: entry.command.clone(),
        location: entry.location.clone(),
        source: StartupSource::UserStartupFolder,
        disabled_at: Timestamp::now().to_string(),
        expand_env: false,
        original_file_path: Some(original_path.to_string_lossy().into_owned()),
        backup_file_path: Some(backup_file.to_string_lossy().into_owned()),
    });

    if let Err(err) = save_backup_store(data_dir, &store) {
        if let Err(rollback_err) = move_file_resilient(&validated_backup, &validated_original) {
            tracing::warn!(
                entry = %entry.name,
                error = %rollback_err,
                "Failed to roll back disabled startup shortcut after backup save failure"
            );
        }
        return Err(err);
    }

    // Delete any superseded disabled-startup backups only AFTER the new store is persisted.
    for old_path in superseded_backups {
        if let Ok(canon_old) = path_guard::validate_candidate_under_root(&backup_dir, &old_path)
            && canon_old != validated_backup
            && ensure_regular_non_reparse_file(&canon_old, "remove").is_ok()
        {
            let _ = fs::remove_file(&canon_old);
        }
    }

    entry.enabled = false;
    Ok(entry)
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

    // Handle 8.3 short-path vs long-path differences in the existing parent directory
    // while still rejecting reparse parents and paths outside `backup_dir`.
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

fn restore_folder_entry(
    data_dir: &Path,
    user_startup_dir: Option<&Path>,
    mut entry: StartupEntry,
) -> Result<StartupEntry, AppError> {
    let mut store = load_backup_store(data_dir)?;
    let backup = store
        .entries
        .iter()
        .find(|b| b.id == entry.id)
        .cloned()
        .ok_or_else(|| {
            AppError::user(
                ErrorCode::InvalidInput,
                format!("Backup shortcut for '{}' was not found.", entry.name),
            )
        })?;

    let Some(user_dir) = user_startup_dir else {
        return Err(AppError::unavailable(
            "User Startup folder could not be resolved.",
        ));
    };

    let backup_dir = data_dir.join(DISABLED_STARTUP_DIR);
    let orig = PathBuf::from(
        backup
            .original_file_path
            .as_deref()
            .unwrap_or(&entry.command),
    );
    let stored = PathBuf::from(backup.backup_file_path.as_deref().unwrap_or(""));

    let validated_stored = validate_stored_backup_file(&backup_dir, &stored, &entry.name)?;
    let validated_orig = path_guard::validate_destination_under_root(user_dir, &orig)?;
    if let Ok(existing_meta) = fs::symlink_metadata(&validated_orig)
        && existing_meta.is_dir()
    {
        return Err(AppError::user(
            ErrorCode::PathNotAllowed,
            format!(
                "Refused destination '{}': cannot restore shortcut over a directory.",
                orig.display()
            ),
        ));
    }

    move_file_resilient(&validated_stored, &validated_orig)?;

    store.entries.retain(|b| b.id != entry.id);
    if let Err(err) = save_backup_store(data_dir, &store) {
        if let Err(rollback_err) = move_file_resilient(&validated_orig, &validated_stored) {
            tracing::warn!(
                entry = %entry.name,
                error = %rollback_err,
                "Failed to roll back restored startup shortcut after backup save failure"
            );
        }
        return Err(err);
    }

    entry.enabled = true;
    Ok(entry)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::Mutex;

    use tempfile::TempDir;

    use crate::core::error::{AppError, ErrorCode};
    use crate::core::platform::hygiene::{
        DeleteStatus, HygienePlatform, KnownCacheSpec, RawRegistryStartupEntry, StartupFolders,
    };
    use crate::modules::hygiene::types::StartupSource;

    use super::*;

    struct MockStartupPlatform {
        hkcu_entries: Mutex<Vec<(String, String, bool)>>,
        user_startup_dir: Option<PathBuf>,
        common_startup_dir: Option<PathBuf>,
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
            let entries = self.hkcu_entries.lock().unwrap();
            Ok(entries
                .iter()
                .map(|(name, command, expand_env)| RawRegistryStartupEntry {
                    source: StartupSource::HkcuRun,
                    name: name.clone(),
                    command: command.clone(),
                    location: r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run".to_string(),
                    expand_env: *expand_env,
                })
                .collect())
        }

        fn set_hkcu_run_value(
            &self,
            name: &str,
            command: &str,
            expand_env: bool,
        ) -> Result<(), AppError> {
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
            user_startup_dir: Some(user_startup.clone()),
            common_startup_dir: None,
        };

        // 1. Corrupt backup during HKCU registry disable: returns Err, renames corrupt file,
        // leaves HKCU entry untouched, and subsequent refresh recovers cleanly.
        let backup_path = data_dir.join(BACKUP_FILE_NAME);
        fs::write(&backup_path, "{broken").unwrap();

        let hkcu_id = make_entry_id(StartupSource::HkcuRun, "DevHelper");
        let reg_err = set_startup_entry_enabled(&platform, &data_dir, &hkcu_id, false).unwrap_err();
        assert_eq!(reg_err.code, ErrorCode::Internal);
        assert!(
            !backup_path.exists(),
            "corrupt startup-backup.json must be renamed away, not left in place"
        );
        let corrupt_after_reg = corrupt_backup_files(&data_dir);
        assert_eq!(corrupt_after_reg.len(), 1);
        assert_eq!(
            fs::read_to_string(&corrupt_after_reg[0]).unwrap(),
            "{broken"
        );
        assert_eq!(
            platform.hkcu_entries.lock().unwrap().len(),
            1,
            "HKCU entry must not be deleted when backup store is corrupt"
        );

        let refreshed = list_startup_entries(&platform, &data_dir).unwrap();
        assert_eq!(refreshed.entries.len(), 2);
        assert_eq!(
            corrupt_backup_files(&data_dir).len(),
            1,
            "subsequent refresh must not create duplicate .corrupt.* files"
        );

        // 2. Corrupt backup during User Startup Folder disable: returns Err, renames corrupt file,
        // and does NOT move/strand the startup shortcut out of the Startup folder.
        fs::write(&backup_path, "{broken").unwrap();
        let folder_id = make_entry_id(StartupSource::UserStartupFolder, "MyTool.lnk");
        let folder_err =
            set_startup_entry_enabled(&platform, &data_dir, &folder_id, false).unwrap_err();
        assert_eq!(folder_err.code, ErrorCode::Internal);
        assert!(!backup_path.exists());
        assert_eq!(corrupt_backup_files(&data_dir).len(), 2);
        assert!(
            shortcut.exists(),
            "startup shortcut must NOT be moved when backup store is corrupt"
        );
        assert_eq!(fs::read(&shortcut).unwrap(), b"shortcut-bytes");

        let refreshed_after_folder = list_startup_entries(&platform, &data_dir).unwrap();
        assert!(
            refreshed_after_folder
                .entries
                .iter()
                .any(|e| e.id == folder_id && e.enabled)
        );
        assert_eq!(corrupt_backup_files(&data_dir).len(), 2);
    }

    #[test]
    fn restore_folder_entry_rejects_backup_paths_outside_allowed_directories_and_restores_valid_destination()
     {
        let dir = TempDir::new().unwrap();
        let data_dir = dir.path().join("data");
        let backup_dir = data_dir.join(DISABLED_STARTUP_DIR);
        let user_startup = dir.path().join("user-startup");
        let outside_dir = dir.path().join("outside");
        fs::create_dir_all(&backup_dir).unwrap();
        fs::create_dir_all(&user_startup).unwrap();
        fs::create_dir_all(&outside_dir).unwrap();

        let platform = MockStartupPlatform {
            hkcu_entries: Mutex::new(Vec::new()),
            user_startup_dir: Some(user_startup.clone()),
            common_startup_dir: None,
        };

        // 1. original_file_path outside user startup dir -> Err(PathNotAllowed), file not moved.
        let valid_backup_file = backup_dir.join("1000-1-Escaped.lnk");
        fs::write(&valid_backup_file, b"escaped-payload").unwrap();
        let outside_dest = outside_dir.join("Escaped.lnk");
        let escaped_id = make_entry_id(StartupSource::UserStartupFolder, "Escaped.lnk");

        let outside_dest_store = StartupBackupStore {
            entries: vec![DisabledStartupBackup {
                id: escaped_id.clone(),
                name: "Escaped".to_string(),
                command: outside_dest.to_string_lossy().into_owned(),
                location: user_startup.to_string_lossy().into_owned(),
                source: StartupSource::UserStartupFolder,
                disabled_at: Timestamp::now().to_string(),
                expand_env: false,
                original_file_path: Some(outside_dest.to_string_lossy().into_owned()),
                backup_file_path: Some(valid_backup_file.to_string_lossy().into_owned()),
            }],
        };
        fs::write(
            data_dir.join(BACKUP_FILE_NAME),
            serde_json::to_string_pretty(&outside_dest_store).unwrap(),
        )
        .unwrap();

        let dest_err =
            set_startup_entry_enabled(&platform, &data_dir, &escaped_id, true).unwrap_err();
        assert_eq!(dest_err.code, ErrorCode::PathNotAllowed);
        assert!(
            valid_backup_file.exists(),
            "backup file must not be moved when original_file_path escapes Startup folder"
        );
        assert!(!outside_dest.exists());

        // 2. backup_file_path outside data_dir/disabled-startup -> Err(PathNotAllowed), file not moved.
        let outside_src = outside_dir.join("Victim.lnk");
        fs::write(&outside_src, b"do-not-touch").unwrap();
        let inside_dest = user_startup.join("Victim.lnk");
        let victim_id = make_entry_id(StartupSource::UserStartupFolder, "Victim.lnk");

        let outside_src_store = StartupBackupStore {
            entries: vec![DisabledStartupBackup {
                id: victim_id.clone(),
                name: "Victim".to_string(),
                command: inside_dest.to_string_lossy().into_owned(),
                location: user_startup.to_string_lossy().into_owned(),
                source: StartupSource::UserStartupFolder,
                disabled_at: Timestamp::now().to_string(),
                expand_env: false,
                original_file_path: Some(inside_dest.to_string_lossy().into_owned()),
                backup_file_path: Some(outside_src.to_string_lossy().into_owned()),
            }],
        };
        fs::write(
            data_dir.join(BACKUP_FILE_NAME),
            serde_json::to_string_pretty(&outside_src_store).unwrap(),
        )
        .unwrap();

        let src_err =
            set_startup_entry_enabled(&platform, &data_dir, &victim_id, true).unwrap_err();
        assert_eq!(src_err.code, ErrorCode::PathNotAllowed);
        assert!(
            outside_src.exists(),
            "file outside disabled-startup must not be moved"
        );
        assert!(!inside_dest.exists());

        // 3. Valid backup_file_path inside disabled-startup + valid non-existent original_file_path
        // inside user Startup dir -> succeeds cleanly.
        let good_backup = backup_dir.join("2000-1-ValidApp.lnk");
        fs::write(&good_backup, b"valid-shortcut").unwrap();
        let good_dest = user_startup.join("ValidApp.lnk");
        assert!(!good_dest.exists());
        let good_id = make_entry_id(StartupSource::UserStartupFolder, "ValidApp.lnk");

        let valid_store = StartupBackupStore {
            entries: vec![DisabledStartupBackup {
                id: good_id.clone(),
                name: "ValidApp".to_string(),
                command: good_dest.to_string_lossy().into_owned(),
                location: user_startup.to_string_lossy().into_owned(),
                source: StartupSource::UserStartupFolder,
                disabled_at: Timestamp::now().to_string(),
                expand_env: false,
                original_file_path: Some(good_dest.to_string_lossy().into_owned()),
                backup_file_path: Some(good_backup.to_string_lossy().into_owned()),
            }],
        };
        fs::write(
            data_dir.join(BACKUP_FILE_NAME),
            serde_json::to_string_pretty(&valid_store).unwrap(),
        )
        .unwrap();

        let restored = set_startup_entry_enabled(&platform, &data_dir, &good_id, true).unwrap();
        assert!(restored.enabled);
        assert!(good_dest.exists());
        assert_eq!(fs::read(&good_dest).unwrap(), b"valid-shortcut");
        assert!(!good_backup.exists());
    }

    #[test]
    fn distinct_whitespace_names_do_not_collide_in_entry_id() {
        assert_ne!(
            make_entry_id(StartupSource::HkcuRun, "MyApp"),
            make_entry_id(StartupSource::HkcuRun, " MyApp ")
        );
    }

    #[test]
    fn legacy_backup_entries_normalize_ids_on_load_without_duplicating_reinstalled_apps() {
        let dir = TempDir::new().unwrap();
        let data_dir = dir.path().join("data");
        let backup_dir = data_dir.join(DISABLED_STARTUP_DIR);
        let user_startup = dir.path().join("user-startup");
        fs::create_dir_all(&backup_dir).unwrap();
        fs::create_dir_all(&user_startup).unwrap();

        let padded_shortcut_path = user_startup.join(" MyTool.lnk");
        let stored_shortcut_backup = backup_dir.join("1000-1-MyTool.lnk");
        fs::write(&stored_shortcut_backup, b"legacy-lnk").unwrap();

        // Craft legacy startup-backup.json where IDs were previously trimmed.
        let legacy_store = StartupBackupStore {
            entries: vec![
                DisabledStartupBackup {
                    id: "hkcu:spacedapp".to_string(),
                    name: " SpacedApp ".to_string(),
                    command: r"C:\Apps\SpacedApp.exe".to_string(),
                    location: r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run".to_string(),
                    source: StartupSource::HkcuRun,
                    disabled_at: Timestamp::now().to_string(),
                    expand_env: false,
                    original_file_path: None,
                    backup_file_path: None,
                },
                DisabledStartupBackup {
                    id: "user_folder:mytool.lnk".to_string(),
                    name: " MyTool".to_string(),
                    command: padded_shortcut_path.to_string_lossy().into_owned(),
                    location: user_startup.to_string_lossy().into_owned(),
                    source: StartupSource::UserStartupFolder,
                    disabled_at: Timestamp::now().to_string(),
                    expand_env: false,
                    original_file_path: Some(padded_shortcut_path.to_string_lossy().into_owned()),
                    backup_file_path: Some(stored_shortcut_backup.to_string_lossy().into_owned()),
                },
            ],
        };
        fs::write(
            data_dir.join(BACKUP_FILE_NAME),
            serde_json::to_string_pretty(&legacy_store).unwrap(),
        )
        .unwrap();

        // Case 1: Reinstalled " SpacedApp " in HKCU must not produce a duplicate row alongside
        // the legacy disabled backup, while " MyTool.lnk" remains restorable by its normalized ID.
        let platform = MockStartupPlatform {
            hkcu_entries: Mutex::new(vec![(
                " SpacedApp ".to_string(),
                r"C:\Apps\SpacedApp.exe".to_string(),
                false,
            )]),
            user_startup_dir: Some(user_startup.clone()),
            common_startup_dir: None,
        };

        let snapshot = list_startup_entries(&platform, &data_dir).unwrap();
        let spaced_rows: Vec<_> = snapshot
            .entries
            .iter()
            .filter(|e| e.source == StartupSource::HkcuRun)
            .collect();
        assert_eq!(
            spaced_rows.len(),
            1,
            "reinstalled registry app must deduplicate against legacy trimmed backup ID"
        );
        assert!(spaced_rows[0].enabled);

        let expected_folder_id = make_entry_id(StartupSource::UserStartupFolder, " MyTool.lnk");
        assert!(
            snapshot
                .entries
                .iter()
                .any(|e| e.id == expected_folder_id && !e.enabled)
        );

        let restored =
            set_startup_entry_enabled(&platform, &data_dir, &expected_folder_id, true).unwrap();
        assert!(restored.enabled);
        assert!(padded_shortcut_path.exists());
        assert_eq!(fs::read(&padded_shortcut_path).unwrap(), b"legacy-lnk");
    }

    #[test]
    fn disable_hkcu_enumerates_registry_once_and_restore_rolls_back_on_backup_save_failure() {
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

        struct InstrumentedPlatform {
            hkcu_entries: Mutex<Vec<(String, String, bool)>>,
            list_calls: AtomicUsize,
            sabotage_backup_path: Option<PathBuf>,
            sabotage_armed: AtomicBool,
        }

        impl HygienePlatform for InstrumentedPlatform {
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
                self.list_calls.fetch_add(1, Ordering::SeqCst);
                let entries = self.hkcu_entries.lock().unwrap();
                Ok(entries
                    .iter()
                    .map(|(name, command, expand_env)| RawRegistryStartupEntry {
                        source: StartupSource::HkcuRun,
                        name: name.clone(),
                        command: command.clone(),
                        location: r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run".to_string(),
                        expand_env: *expand_env,
                    })
                    .collect())
            }
            fn set_hkcu_run_value(
                &self,
                name: &str,
                command: &str,
                expand_env: bool,
            ) -> Result<(), AppError> {
                let mut entries = self.hkcu_entries.lock().unwrap();
                entries.retain(|(existing, _, _)| !existing.eq_ignore_ascii_case(name));
                entries.push((name.to_string(), command.to_string(), expand_env));
                drop(entries);

                // Simulate disk failure on the subsequent `save_backup_store` by replacing
                // `startup-backup.json` with a directory so atomic rename fails.
                if self.sabotage_armed.swap(false, Ordering::SeqCst)
                    && let Some(ref backup_path) = self.sabotage_backup_path
                {
                    let _ = fs::remove_file(backup_path);
                    fs::create_dir(backup_path).unwrap();
                }
                Ok(())
            }
            fn delete_hkcu_run_value(&self, name: &str) -> Result<(), AppError> {
                let mut entries = self.hkcu_entries.lock().unwrap();
                entries.retain(|(existing, _, _)| !existing.eq_ignore_ascii_case(name));
                Ok(())
            }
            fn startup_folders(&self) -> StartupFolders {
                StartupFolders {
                    user_folder: None,
                    common_folder: None,
                }
            }
        }

        let dir = TempDir::new().unwrap();
        let data_dir = dir.path().join("data");
        let backup_path = data_dir.join(BACKUP_FILE_NAME);
        let platform = InstrumentedPlatform {
            hkcu_entries: Mutex::new(vec![(
                "ExpandTool".to_string(),
                r"%LOCALAPPDATA%\ExpandTool.exe".to_string(),
                true,
            )]),
            list_calls: AtomicUsize::new(0),
            sabotage_backup_path: Some(backup_path.clone()),
            sabotage_armed: AtomicBool::new(false),
        };

        let id = make_entry_id(StartupSource::HkcuRun, "ExpandTool");
        let disabled = set_startup_entry_enabled(&platform, &data_dir, &id, false).unwrap();
        assert!(!disabled.enabled);
        assert_eq!(
            platform.list_calls.load(Ordering::SeqCst),
            1,
            "disabling HKCU entry must enumerate registry keys only once"
        );
        let stored = load_backup_store(&data_dir).unwrap();
        assert_eq!(stored.entries.len(), 1);
        assert!(stored.entries[0].expand_env);

        // Arm sabotage so restore's `save_backup_store` fails -> HKCU value must be rolled back!
        platform.sabotage_armed.store(true, Ordering::SeqCst);
        let err = set_startup_entry_enabled(&platform, &data_dir, &id, true).unwrap_err();
        assert_eq!(err.code, ErrorCode::Internal);
        assert!(
            platform.hkcu_entries.lock().unwrap().is_empty(),
            "restored HKCU entry must be rolled back when save_backup_store fails"
        );
    }

    #[test]
    fn disable_folder_entry_cleans_up_superseded_backup_only_after_save_succeeds() {
        let dir = TempDir::new().unwrap();
        let data_dir = dir.path().join("data");
        let user_startup = dir.path().join("user-startup");
        fs::create_dir_all(&user_startup).unwrap();

        let shortcut = user_startup.join("ReinstallApp.lnk");
        fs::write(&shortcut, b"v1").unwrap();

        let platform = MockStartupPlatform {
            hkcu_entries: Mutex::new(Vec::new()),
            user_startup_dir: Some(user_startup.clone()),
            common_startup_dir: None,
        };
        let id = make_entry_id(StartupSource::UserStartupFolder, "ReinstallApp.lnk");

        // Disable v1 -> moves to first nonce-stamped backup file.
        set_startup_entry_enabled(&platform, &data_dir, &id, false).unwrap();
        let store_v1 = load_backup_store(&data_dir).unwrap();
        let backup_v1 = PathBuf::from(store_v1.entries[0].backup_file_path.as_deref().unwrap());
        assert!(backup_v1.exists());

        // App reinstalls shortcut into Startup folder -> disable v2.
        fs::write(&shortcut, b"v2").unwrap();
        set_startup_entry_enabled(&platform, &data_dir, &id, false).unwrap();

        let store_v2 = load_backup_store(&data_dir).unwrap();
        assert_eq!(store_v2.entries.len(), 1);
        let backup_v2 = PathBuf::from(store_v2.entries[0].backup_file_path.as_deref().unwrap());
        assert_ne!(
            backup_v1, backup_v2,
            "atomic counter nonce must produce distinct backup filenames"
        );
        assert!(backup_v2.exists());
        assert_eq!(fs::read(&backup_v2).unwrap(), b"v2");
        assert!(
            !backup_v1.exists(),
            "superseded disabled-startup backup must be removed after save succeeds"
        );
    }

    #[test]
    fn restore_folder_entry_when_disabled_startup_dir_deleted_returns_unavailable_for_direct_child_and_path_not_allowed_for_escape()
     {
        let dir = TempDir::new().unwrap();
        let data_dir = dir.path().join("data");
        let backup_dir = data_dir.join(DISABLED_STARTUP_DIR);
        let user_startup = dir.path().join("user-startup");
        let outside_dir = dir.path().join("outside");
        fs::create_dir_all(&data_dir).unwrap();
        fs::create_dir_all(&user_startup).unwrap();
        fs::create_dir_all(&outside_dir).unwrap();

        let platform = MockStartupPlatform {
            hkcu_entries: Mutex::new(Vec::new()),
            user_startup_dir: Some(user_startup.clone()),
            common_startup_dir: None,
        };

        // Case (a): Legitimate direct child inside a deleted `disabled-startup` dir -> Unavailable.
        let shortcut = user_startup.join("VanishedApp.lnk");
        fs::write(&shortcut, b"lnk-bytes").unwrap();
        let id = make_entry_id(StartupSource::UserStartupFolder, "VanishedApp.lnk");
        set_startup_entry_enabled(&platform, &data_dir, &id, false).unwrap();
        assert!(backup_dir.exists());

        // Externally delete the entire `disabled-startup` directory.
        fs::remove_dir_all(&backup_dir).unwrap();
        assert!(!backup_dir.exists());

        let missing_err = set_startup_entry_enabled(&platform, &data_dir, &id, true).unwrap_err();
        assert_eq!(missing_err.code, ErrorCode::Unavailable);

        // Case (b): With `disabled-startup` still missing, tampered/escaped backup paths MUST
        // still return `PathNotAllowed` and never touch outside files.
        let outside_victim = outside_dir.join("Victim.lnk");
        fs::write(&outside_victim, b"keep-untouched").unwrap();
        let restore_dest = user_startup.join("Victim.lnk");
        let victim_id = make_entry_id(StartupSource::UserStartupFolder, "Victim.lnk");

        let mut bad_paths = vec![
            outside_victim.clone(),
            backup_dir.join("..").join("Victim.lnk"),
            backup_dir.join("nested").join("Victim.lnk"),
            backup_dir.join("desktop.ini"),
        ];
        #[cfg(windows)]
        bad_paths.push(PathBuf::from("C:Victim.lnk"));

        for bad_path in bad_paths {
            let store = StartupBackupStore {
                entries: vec![DisabledStartupBackup {
                    id: victim_id.clone(),
                    name: "Victim".to_string(),
                    command: restore_dest.to_string_lossy().into_owned(),
                    location: user_startup.to_string_lossy().into_owned(),
                    source: StartupSource::UserStartupFolder,
                    disabled_at: Timestamp::now().to_string(),
                    expand_env: false,
                    original_file_path: Some(restore_dest.to_string_lossy().into_owned()),
                    backup_file_path: Some(bad_path.to_string_lossy().into_owned()),
                }],
            };
            fs::write(
                data_dir.join(BACKUP_FILE_NAME),
                serde_json::to_string_pretty(&store).unwrap(),
            )
            .unwrap();

            let err =
                set_startup_entry_enabled(&platform, &data_dir, &victim_id, true).unwrap_err();
            assert_eq!(
                err.code,
                ErrorCode::PathNotAllowed,
                "escaped/tampered path '{}' must return PathNotAllowed even when disabled-startup is missing",
                bad_path.display()
            );
        }

        assert!(outside_victim.exists());
        assert!(!restore_dest.exists());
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

        assert!(
            !broken_link.exists(),
            "Path::exists() returns false on a broken junction"
        );
        assert!(
            path_slot_occupied(&broken_link),
            "symlink_metadata-based check must treat a broken junction as occupied"
        );
        assert!(!path_slot_occupied(&unused_slot));

        let _ = fs::remove_dir(&broken_link);
    }

    mod prop_tests {
        use std::collections::HashSet;
        use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};

        use proptest::prelude::*;

        use super::*;

        struct FaultMockPlatform {
            hkcu_entries: Mutex<Vec<(String, String, bool)>>,
            fail_delete: AtomicBool,
            fail_set: AtomicBool,
            sabotage_dir_on_set: Mutex<Option<(PathBuf, PathBuf)>>,
        }

        impl FaultMockPlatform {
            fn new(entries: Vec<(String, String, bool)>) -> Self {
                Self {
                    hkcu_entries: Mutex::new(entries),
                    fail_delete: AtomicBool::new(false),
                    fail_set: AtomicBool::new(false),
                    sabotage_dir_on_set: Mutex::new(None),
                }
            }

            fn sorted_entries(&self) -> Vec<(String, String, bool)> {
                let mut rows = self.hkcu_entries.lock().unwrap().clone();
                rows.sort_by_key(|a| a.0.to_ascii_lowercase());
                rows
            }
        }

        impl HygienePlatform for FaultMockPlatform {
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
                let entries = self.hkcu_entries.lock().unwrap();
                Ok(entries
                    .iter()
                    .map(|(name, command, expand_env)| RawRegistryStartupEntry {
                        source: StartupSource::HkcuRun,
                        name: name.clone(),
                        command: command.clone(),
                        location: r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run".to_string(),
                        expand_env: *expand_env,
                    })
                    .collect())
            }

            fn set_hkcu_run_value(
                &self,
                name: &str,
                command: &str,
                expand_env: bool,
            ) -> Result<(), AppError> {
                if self.fail_set.load(AtomicOrdering::SeqCst) {
                    return Err(AppError::internal(
                        ErrorCode::RegistryError,
                        "Injected HKCU registry write failure",
                    ));
                }

                {
                    let mut entries = self.hkcu_entries.lock().unwrap();
                    entries.retain(|(existing, _, _)| !existing.eq_ignore_ascii_case(name));
                    entries.push((name.to_string(), command.to_string(), expand_env));
                }

                // Inject an immediate (non-retryable) filesystem failure for `save_backup_store`
                // by moving `data_dir` aside and occupying its path with a regular file.
                if let Some((data_dir, saved_dir)) = self.sabotage_dir_on_set.lock().unwrap().take()
                {
                    fs::rename(&data_dir, &saved_dir).unwrap();
                    fs::write(&data_dir, b"blocking-file").unwrap();
                }

                Ok(())
            }

            fn delete_hkcu_run_value(&self, name: &str) -> Result<(), AppError> {
                if self.fail_delete.load(AtomicOrdering::SeqCst) {
                    return Err(AppError::internal(
                        ErrorCode::RegistryError,
                        "Injected HKCU registry delete failure",
                    ));
                }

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
                    user_folder: None,
                    common_folder: None,
                }
            }
        }

        fn entry_name_strategy() -> impl Strategy<Value = String> {
            prop::collection::vec(
                prop_oneof![
                    prop::char::range('a', 'z'),
                    prop::char::range('A', 'Z'),
                    prop::char::range('0', '9'),
                    prop::sample::select(vec![' ', '_', '-', '.', 'é', '日']),
                ],
                1..=24,
            )
            .prop_map(|chars| chars.into_iter().collect())
        }

        fn command_strategy() -> impl Strategy<Value = String> {
            prop_oneof![
                3 => prop::collection::vec(
                    prop_oneof![
                        prop::char::range('a', 'z'),
                        prop::char::range('A', 'Z'),
                        prop::char::range('0', '9'),
                        prop::sample::select(vec!['\\', '/', ':', '%', '"', ' ', '-', '_', '.', 'é', '🚀']),
                    ],
                    0..=64,
                )
                .prop_map(|chars| chars.into_iter().collect()),
                1 => any::<String>(),
            ]
        }

        fn unique_entries_strategy() -> impl Strategy<Value = Vec<(String, String, bool)>> {
            prop::collection::vec(
                (entry_name_strategy(), command_strategy(), any::<bool>()),
                1..=4,
            )
            .prop_map(|raw| {
                let mut seen = HashSet::new();
                let mut deduped = Vec::new();
                for (name, command, expand_env) in raw {
                    let key = name.to_ascii_lowercase();
                    if !name.is_empty() && seen.insert(key) {
                        deduped.push((name, command, expand_env));
                    }
                }
                deduped
            })
            .prop_filter("must contain at least one entry", |v| !v.is_empty())
        }

        proptest! {
            #![proptest_config(ProptestConfig {
                failure_persistence: None,
                cases: 32,
                ..ProptestConfig::default()
            })]

            #[test]
            fn prop_startup_disable_restore_roundtrip(
                initial in unique_entries_strategy(),
                reverse_restore_order in any::<bool>(),
            ) {
                let dir = TempDir::new().unwrap();
                let data_dir = dir.path().join("data");
                let saved_dir = dir.path().join("data-saved");
                fs::create_dir_all(&data_dir).unwrap();

                let mut expected_sorted = initial.clone();
                expected_sorted.sort_by_key(|a| a.0.to_ascii_lowercase());

                let platform = FaultMockPlatform::new(initial.clone());

                // 1. Injected registry delete fault during disable: backup store must roll back cleanly.
                let first_id = make_entry_id(StartupSource::HkcuRun, &initial[0].0);
                platform.fail_delete.store(true, AtomicOrdering::SeqCst);
                let del_err = set_startup_entry_enabled(&platform, &data_dir, &first_id, false)
                    .expect_err("injected delete failure must propagate");
                prop_assert_eq!(del_err.code, ErrorCode::RegistryError);
                prop_assert_eq!(&platform.sorted_entries(), &expected_sorted);
                prop_assert!(load_backup_store(&data_dir).unwrap().entries.is_empty());
                platform.fail_delete.store(false, AtomicOrdering::SeqCst);

                // 2. Disable all entries and verify backup store captures exact metadata.
                let ids: Vec<String> = initial
                    .iter()
                    .map(|(name, _, _)| make_entry_id(StartupSource::HkcuRun, name))
                    .collect();
                for id in &ids {
                    let disabled = set_startup_entry_enabled(&platform, &data_dir, id, false).unwrap();
                    prop_assert!(!disabled.enabled);
                }
                prop_assert!(platform.hkcu_entries.lock().unwrap().is_empty());
                let backed_up = load_backup_store(&data_dir).unwrap();
                prop_assert_eq!(backed_up.entries.len(), initial.len());

                // 3. Injected registry write fault during restore: backup store remains intact, registry untouched.
                platform.fail_set.store(true, AtomicOrdering::SeqCst);
                let set_err = set_startup_entry_enabled(&platform, &data_dir, &first_id, true)
                    .expect_err("injected set failure must propagate");
                prop_assert_eq!(set_err.code, ErrorCode::RegistryError);
                prop_assert!(platform.hkcu_entries.lock().unwrap().is_empty());
                prop_assert_eq!(load_backup_store(&data_dir).unwrap().entries.len(), initial.len());
                platform.fail_set.store(false, AtomicOrdering::SeqCst);

                // 4. Injected backup save I/O fault during restore: restored HKCU key must roll back
                //    and backup store must remain completely intact once storage recovers.
                *platform.sabotage_dir_on_set.lock().unwrap() = Some((data_dir.clone(), saved_dir.clone()));
                let save_err = set_startup_entry_enabled(&platform, &data_dir, &first_id, true)
                    .expect_err("injected save_backup_store I/O failure must propagate");
                prop_assert_eq!(save_err.code, ErrorCode::Internal);
                prop_assert!(
                    platform.hkcu_entries.lock().unwrap().is_empty(),
                    "restored HKCU registry entry must be rolled back on backup save failure"
                );
                // Recover data_dir and verify zero silent backup loss.
                fs::remove_file(&data_dir).unwrap();
                fs::rename(&saved_dir, &data_dir).unwrap();
                prop_assert_eq!(load_backup_store(&data_dir).unwrap().entries.len(), initial.len());

                // 5. Restore all entries and verify lossless roundtrip + empty backup store.
                let mut restore_ids = ids;
                if reverse_restore_order {
                    restore_ids.reverse();
                }
                for id in &restore_ids {
                    let restored = set_startup_entry_enabled(&platform, &data_dir, id, true).unwrap();
                    prop_assert!(restored.enabled);
                }

                prop_assert_eq!(&platform.sorted_entries(), &expected_sorted);
                prop_assert!(load_backup_store(&data_dir).unwrap().entries.is_empty());

                let snapshot = list_startup_entries(&platform, &data_dir).unwrap();
                prop_assert_eq!(snapshot.entries.len(), initial.len());
                prop_assert!(snapshot.entries.iter().all(|e| e.enabled));
            }
        }
    }
}
