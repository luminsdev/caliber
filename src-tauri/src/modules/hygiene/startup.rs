//! Reversible Windows Startup Manager (`HKCU`/`HKLM` Run keys + Startup folders).

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};

use chrono::Utc;
use serde::{Deserialize, Serialize};

use crate::core::error::{AppError, ErrorCode};
use crate::core::platform::hygiene::HygienePlatform;
use crate::modules::hygiene::types::{StartupEntry, StartupSnapshot, StartupSource};

const BACKUP_FILE_NAME: &str = "startup-backup.json";
const DISABLED_STARTUP_DIR: &str = "disabled-startup";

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

pub fn make_entry_id(source: StartupSource, name: &str) -> String {
    format!("{}:{}", source.prefix(), name.trim().to_ascii_lowercase())
}

fn backup_store_path(data_dir: &Path) -> PathBuf {
    data_dir.join(BACKUP_FILE_NAME)
}

fn load_backup_store(data_dir: &Path) -> StartupBackupStore {
    let path = backup_store_path(data_dir);
    let Ok(raw) = fs::read_to_string(path) else {
        return StartupBackupStore::default();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

fn save_backup_store(data_dir: &Path, store: &StartupBackupStore) -> Result<(), AppError> {
    fs::create_dir_all(data_dir).map_err(|err| {
        AppError::internal(
            ErrorCode::Internal,
            "Failed to create startup backup directory",
        )
        .with_detail(err.to_string())
    })?;

    let path = backup_store_path(data_dir);
    let tmp = data_dir.join(format!("{BACKUP_FILE_NAME}.tmp"));
    let payload = serde_json::to_string_pretty(store).map_err(|err| {
        AppError::internal(
            ErrorCode::Internal,
            "Failed to serialize startup backup store",
        )
        .with_detail(err.to_string())
    })?;

    {
        let mut file = File::create(&tmp).map_err(|err| {
            AppError::internal(
                ErrorCode::Internal,
                "Failed to create temporary backup file",
            )
            .with_detail(err.to_string())
        })?;
        file.write_all(payload.as_bytes()).map_err(|err| {
            AppError::internal(ErrorCode::Internal, "Failed to write startup backup store")
                .with_detail(err.to_string())
        })?;
        file.sync_all().map_err(|err| {
            AppError::internal(ErrorCode::Internal, "Failed to flush startup backup store")
                .with_detail(err.to_string())
        })?;
    }

    fs::rename(&tmp, &path).map_err(|err| {
        let _ = fs::remove_file(&tmp);
        AppError::internal(
            ErrorCode::Internal,
            "Failed to replace startup backup store",
        )
        .with_detail(err.to_string())
    })?;

    Ok(())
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
        if !path.is_file() {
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
            read_only_reason: read_only_reason.clone(),
        });
    }
}

pub fn list_startup_entries(
    platform: &dyn HygienePlatform,
    data_dir: &Path,
) -> Result<StartupSnapshot, AppError> {
    let mut entries: Vec<StartupEntry> = Vec::new();
    let mut seen_ids: HashMap<String, usize> = HashMap::new();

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
        entries.push(StartupEntry {
            id,
            name: raw.name,
            command: raw.command,
            location: raw.location,
            source: raw.source,
            enabled: true,
            can_modify,
            read_only_reason,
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
    let backup = load_backup_store(data_dir);
    for disabled in backup.entries {
        if seen_ids.contains_key(&disabled.id) {
            continue;
        }
        entries.push(StartupEntry {
            id: disabled.id,
            name: disabled.name,
            command: disabled.command,
            location: disabled.location,
            source: disabled.source,
            enabled: false,
            can_modify: disabled.source.is_user_modifiable(),
            read_only_reason: None,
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

    Ok(StartupSnapshot {
        entries,
        read_only_count,
        captured_at: Utc::now().to_rfc3339(),
    })
}

pub fn set_startup_entry_enabled(
    platform: &dyn HygienePlatform,
    data_dir: &Path,
    entry_id: &str,
    enabled: bool,
) -> Result<StartupEntry, AppError> {
    let snapshot = list_startup_entries(platform, data_dir)?;
    let target = snapshot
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
            let expand_env = platform
                .list_registry_run_entries()?
                .into_iter()
                .find(|r| {
                    r.source == StartupSource::HkcuRun
                        && make_entry_id(r.source, &r.name) == target.id
                })
                .is_some_and(|r| r.expand_env);
            disable_hkcu_entry(platform, data_dir, target, expand_env)
        }
        (StartupSource::HkcuRun, true) => restore_hkcu_entry(platform, data_dir, target),
        (StartupSource::UserStartupFolder, false) => disable_folder_entry(data_dir, target),
        (StartupSource::UserStartupFolder, true) => restore_folder_entry(data_dir, target),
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
    let mut store = load_backup_store(data_dir);
    let previous = store.clone();

    store.entries.retain(|b| b.id != entry.id);
    store.entries.push(DisabledStartupBackup {
        id: entry.id.clone(),
        name: entry.name.clone(),
        command: entry.command.clone(),
        location: entry.location.clone(),
        source: StartupSource::HkcuRun,
        disabled_at: Utc::now().to_rfc3339(),
        expand_env,
        original_file_path: None,
        backup_file_path: None,
    });

    save_backup_store(data_dir, &store)?;

    if let Err(err) = platform.delete_hkcu_run_value(&entry.name) {
        let _ = save_backup_store(data_dir, &previous);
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
    let mut store = load_backup_store(data_dir);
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
    save_backup_store(data_dir, &store)?;

    entry.enabled = true;
    Ok(entry)
}

fn move_file_resilient(from: &Path, to: &Path) -> Result<(), AppError> {
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent).map_err(|err| {
            AppError::internal(ErrorCode::Internal, "Failed to prepare startup folder")
                .with_detail(err.to_string())
        })?;
    }

    match fs::rename(from, to) {
        Ok(()) => Ok(()),
        Err(_) => {
            fs::copy(from, to).map_err(|err| {
                AppError::internal(ErrorCode::Internal, "Failed to copy startup shortcut")
                    .with_detail(err.to_string())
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
    mut entry: StartupEntry,
) -> Result<StartupEntry, AppError> {
    let original_path = PathBuf::from(&entry.command);
    let file_name = original_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("startup-item");
    let backup_dir = data_dir.join(DISABLED_STARTUP_DIR);
    let stamp = Utc::now().timestamp_millis();
    let backup_file = backup_dir.join(format!("{stamp}-{file_name}"));

    move_file_resilient(&original_path, &backup_file)?;

    let mut store = load_backup_store(data_dir);
    store.entries.retain(|b| b.id != entry.id);
    store.entries.push(DisabledStartupBackup {
        id: entry.id.clone(),
        name: entry.name.clone(),
        command: entry.command.clone(),
        location: entry.location.clone(),
        source: StartupSource::UserStartupFolder,
        disabled_at: Utc::now().to_rfc3339(),
        expand_env: false,
        original_file_path: Some(original_path.to_string_lossy().into_owned()),
        backup_file_path: Some(backup_file.to_string_lossy().into_owned()),
    });

    if let Err(err) = save_backup_store(data_dir, &store) {
        let _ = move_file_resilient(&backup_file, &original_path);
        return Err(err);
    }

    entry.enabled = false;
    Ok(entry)
}

fn restore_folder_entry(
    data_dir: &Path,
    mut entry: StartupEntry,
) -> Result<StartupEntry, AppError> {
    let mut store = load_backup_store(data_dir);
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

    let orig = PathBuf::from(
        backup
            .original_file_path
            .as_deref()
            .unwrap_or(&entry.command),
    );
    let stored = PathBuf::from(backup.backup_file_path.as_deref().unwrap_or(""));
    if !stored.exists() {
        return Err(AppError::unavailable(format!(
            "Disabled startup shortcut '{}' is no longer present in backup storage.",
            entry.name
        )));
    }

    move_file_resilient(&stored, &orig)?;

    store.entries.retain(|b| b.id != entry.id);
    save_backup_store(data_dir, &store)?;

    entry.enabled = true;
    Ok(entry)
}
