use tauri::State;

use crate::core::audit::AuditEntry;
use crate::core::config::{AppConfig, HygieneConfig, SmartIdleConfig, ThemeMode};
use crate::core::error::{AppError, ErrorCode};
use crate::core::module::{ModuleId, ModuleStatus};
use crate::modules::hygiene::types::{
    CacheScanReport, CleanCachesResult, StartupEntry, StartupSnapshot,
};
use crate::modules::power::types::{PowerSnapshot, SmartIdleDryRunResult};
use crate::modules::processes::types::{
    PortBinding, ProcessPriority, ProcessesSnapshot, TerminateResult,
};
use crate::runtime::hotkeys::{
    HotkeyStatus, parse_and_validate_shortcut, update_registered_hotkey,
};
use crate::runtime::state::{AppBootstrap, AppRuntime};
use crate::runtime::windows::{
    WindowLabel, navigate_main_view as runtime_navigate_main_view,
    toggle_window as runtime_toggle_window,
};

#[tauri::command]
#[specta::specta]
pub fn get_app_bootstrap(state: State<'_, AppRuntime>) -> Result<AppBootstrap, AppError> {
    state.bootstrap()
}

#[tauri::command]
#[specta::specta]
pub fn set_module_enabled(
    module: ModuleId,
    enabled: bool,
    state: State<'_, AppRuntime>,
) -> Result<ModuleStatus, AppError> {
    state.set_module_enabled(module, enabled)
}

#[tauri::command]
#[specta::specta]
pub fn update_shell_settings(
    theme: ThemeMode,
    start_minimized: bool,
    state: State<'_, AppRuntime>,
) -> Result<AppConfig, AppError> {
    state.update_shell_settings(theme, start_minimized)
}

#[tauri::command]
#[specta::specta]
pub fn list_audit_entries(
    limit: u32,
    state: State<'_, AppRuntime>,
) -> Result<Vec<AuditEntry>, AppError> {
    let bounded = usize::try_from(limit).unwrap_or(100).min(500);
    state.list_audit_entries(bounded)
}

#[tauri::command]
#[specta::specta]
pub async fn toggle_window(label: WindowLabel, app: tauri::AppHandle) -> Result<bool, AppError> {
    tauri::async_runtime::spawn_blocking(move || runtime_toggle_window(&app, label))
        .await
        .map_err(|err| {
            AppError::internal(ErrorCode::Internal, "Window toggle task failed")
                .with_detail(err.to_string())
        })?
}

#[tauri::command]
#[specta::specta]
pub fn navigate_main_view(
    section: String,
    query: Option<String>,
    app: tauri::AppHandle,
) -> Result<(), AppError> {
    runtime_navigate_main_view(&app, &section, query)
}

#[tauri::command]
#[specta::specta]
pub fn update_palette_shortcut(
    shortcut: String,
    app: tauri::AppHandle,
    state: State<'_, AppRuntime>,
) -> Result<HotkeyStatus, AppError> {
    let _hotkey_guard = state.hotkey_update_lock();
    let previous = state.palette_shortcut();
    match update_registered_hotkey(&app, &previous, &shortcut) {
        Ok((canonical, status)) => {
            match state.persist_palette_shortcut(&previous, canonical.clone(), status) {
                Ok(saved_status) => Ok(saved_status),
                Err(save_err) => {
                    match parse_and_validate_shortcut(&previous) {
                        Ok(_) => match update_registered_hotkey(&app, &canonical, &previous) {
                            Ok((_, restored_status)) => {
                                state.set_hotkey_status(restored_status);
                            }
                            Err(rollback_err) => {
                                let fallback = rollback_err.updated_status.unwrap_or_else(|| {
                                    if previous.trim().is_empty() {
                                        HotkeyStatus::Disabled
                                    } else {
                                        HotkeyStatus::Conflict {
                                            shortcut: previous.clone(),
                                            reason: rollback_err.error.message.clone(),
                                        }
                                    }
                                });
                                state.set_hotkey_status(fallback);
                            }
                        },
                        Err(prev_err) => {
                            let _ = update_registered_hotkey(&app, &canonical, "");
                            state.set_hotkey_status(HotkeyStatus::Conflict {
                                shortcut: previous.clone(),
                                reason: prev_err.message,
                            });
                        }
                    }
                    state.record_hotkey_failure(&shortcut, save_err.code);
                    Err(save_err)
                }
            }
        }
        Err(update_err) => {
            if let Some(status) = update_err.updated_status {
                state.set_hotkey_status(status);
            }
            state.record_hotkey_failure(&shortcut, update_err.error.code);
            Err(update_err.error)
        }
    }
}

#[tauri::command]
#[specta::specta]
pub async fn get_power_state(state: State<'_, AppRuntime>) -> Result<PowerSnapshot, AppError> {
    let power = state.power();
    tauri::async_runtime::spawn_blocking(move || power.snapshot())
        .await
        .map_err(|err| {
            AppError::internal(ErrorCode::Internal, "Power snapshot task failed")
                .with_detail(err.to_string())
        })?
}

#[tauri::command]
#[specta::specta]
pub async fn start_keep_awake(
    duration_minutes: Option<u32>,
    keep_display_on: bool,
    state: State<'_, AppRuntime>,
) -> Result<PowerSnapshot, AppError> {
    let power = state.power();
    let snapshot = tauri::async_runtime::spawn_blocking(move || {
        power.start_keep_awake(duration_minutes, keep_display_on)
    })
    .await
    .map_err(|err| {
        AppError::internal(ErrorCode::Internal, "Keep Awake start task failed")
            .with_detail(err.to_string())
    })??;

    state.persist_keep_display_preference(keep_display_on)?;
    Ok(snapshot)
}

#[tauri::command]
#[specta::specta]
pub async fn stop_keep_awake(state: State<'_, AppRuntime>) -> Result<PowerSnapshot, AppError> {
    let power = state.power();
    tauri::async_runtime::spawn_blocking(move || power.stop_keep_awake())
        .await
        .map_err(|err| {
            AppError::internal(ErrorCode::Internal, "Keep Awake stop task failed")
                .with_detail(err.to_string())
        })?
}

#[tauri::command]
#[specta::specta]
pub async fn switch_power_plan(
    plan_guid: String,
    state: State<'_, AppRuntime>,
) -> Result<PowerSnapshot, AppError> {
    let power = state.power();
    tauri::async_runtime::spawn_blocking(move || power.switch_power_plan(&plan_guid))
        .await
        .map_err(|err| {
            AppError::internal(ErrorCode::Internal, "Power Plan switch task failed")
                .with_detail(err.to_string())
        })?
}

#[tauri::command]
#[specta::specta]
pub async fn update_smart_idle(
    config: SmartIdleConfig,
    state: State<'_, AppRuntime>,
) -> Result<PowerSnapshot, AppError> {
    let sanitized = config.sanitized();
    let power = state.power();
    let cfg_for_module = sanitized.clone();
    let snapshot =
        tauri::async_runtime::spawn_blocking(move || power.update_smart_idle(cfg_for_module))
            .await
            .map_err(|err| {
                AppError::internal(ErrorCode::Internal, "Smart Idle update task failed")
                    .with_detail(err.to_string())
            })??;

    let _ = state.persist_smart_idle_config(sanitized)?;
    Ok(snapshot)
}

#[tauri::command]
#[specta::specta]
pub async fn cancel_smart_idle_countdown(
    state: State<'_, AppRuntime>,
) -> Result<PowerSnapshot, AppError> {
    let power = state.power();
    tauri::async_runtime::spawn_blocking(move || power.cancel_smart_idle_countdown())
        .await
        .map_err(|err| {
            AppError::internal(ErrorCode::Internal, "Smart Idle cancel task failed")
                .with_detail(err.to_string())
        })?
}

#[tauri::command]
#[specta::specta]
pub async fn run_smart_idle_dry_run(
    state: State<'_, AppRuntime>,
) -> Result<SmartIdleDryRunResult, AppError> {
    let power = state.power();
    tauri::async_runtime::spawn_blocking(move || power.run_smart_idle_dry_run())
        .await
        .map_err(|err| {
            AppError::internal(ErrorCode::Internal, "Smart Idle dry-run task failed")
                .with_detail(err.to_string())
        })?
}

#[tauri::command]
#[specta::specta]
pub async fn get_processes_snapshot(
    state: State<'_, AppRuntime>,
) -> Result<ProcessesSnapshot, AppError> {
    let processes = state.processes();
    tauri::async_runtime::spawn_blocking(move || processes.snapshot())
        .await
        .map_err(|err| {
            AppError::internal(ErrorCode::Internal, "Processes snapshot task failed")
                .with_detail(err.to_string())
        })?
}

#[tauri::command]
#[specta::specta]
pub async fn find_port_bindings(
    port: u16,
    state: State<'_, AppRuntime>,
) -> Result<Vec<PortBinding>, AppError> {
    let processes = state.processes();
    tauri::async_runtime::spawn_blocking(move || processes.find_port_bindings(port))
        .await
        .map_err(|err| {
            AppError::internal(ErrorCode::Internal, "Port lookup task failed")
                .with_detail(err.to_string())
        })?
}

#[tauri::command]
#[specta::specta]
pub async fn terminate_process(
    pid: u32,
    expected_name: String,
    state: State<'_, AppRuntime>,
) -> Result<TerminateResult, AppError> {
    let processes = state.processes();
    tauri::async_runtime::spawn_blocking(move || processes.terminate_process(pid, &expected_name))
        .await
        .map_err(|err| {
            AppError::internal(ErrorCode::Internal, "Process termination task failed")
                .with_detail(err.to_string())
        })?
}

#[tauri::command]
#[specta::specta]
pub async fn set_process_priority(
    pid: u32,
    expected_name: String,
    priority: ProcessPriority,
    state: State<'_, AppRuntime>,
) -> Result<(), AppError> {
    let processes = state.processes();
    tauri::async_runtime::spawn_blocking(move || {
        processes.set_process_priority(pid, &expected_name, priority)
    })
    .await
    .map_err(|err| {
        AppError::internal(ErrorCode::Internal, "Process priority update task failed")
            .with_detail(err.to_string())
    })?
}

#[tauri::command]
#[specta::specta]
pub async fn reveal_process_folder(
    pid: u32,
    state: State<'_, AppRuntime>,
) -> Result<String, AppError> {
    let processes = state.processes();
    tauri::async_runtime::spawn_blocking(move || processes.reveal_process_folder(pid))
        .await
        .map_err(|err| {
            AppError::internal(ErrorCode::Internal, "Reveal process folder task failed")
                .with_detail(err.to_string())
        })?
}

#[tauri::command]
#[specta::specta]
pub async fn scan_hygiene_caches(
    target_ids: Option<Vec<String>>,
    include_project_artifacts: bool,
    state: State<'_, AppRuntime>,
) -> Result<CacheScanReport, AppError> {
    let hygiene = state.hygiene();
    tauri::async_runtime::spawn_blocking(move || {
        hygiene.scan_caches(target_ids, include_project_artifacts)
    })
    .await
    .map_err(|err| {
        AppError::internal(ErrorCode::Internal, "Cache scan task failed")
            .with_detail(err.to_string())
    })?
}

#[tauri::command]
#[specta::specta]
pub async fn clean_hygiene_caches(
    target_ids: Vec<String>,
    artifact_paths: Vec<String>,
    permanent: bool,
    state: State<'_, AppRuntime>,
) -> Result<CleanCachesResult, AppError> {
    let hygiene = state.hygiene();
    tauri::async_runtime::spawn_blocking(move || {
        hygiene.clean_caches(target_ids, artifact_paths, permanent)
    })
    .await
    .map_err(|err| {
        AppError::internal(ErrorCode::Internal, "Cache cleanup task failed")
            .with_detail(err.to_string())
    })?
}

#[tauri::command]
#[specta::specta]
pub fn update_hygiene_config(
    config: HygieneConfig,
    state: State<'_, AppRuntime>,
) -> Result<AppConfig, AppError> {
    state.persist_hygiene_config(config)
}

#[tauri::command]
#[specta::specta]
pub async fn list_startup_entries(
    state: State<'_, AppRuntime>,
) -> Result<StartupSnapshot, AppError> {
    let hygiene = state.hygiene();
    tauri::async_runtime::spawn_blocking(move || hygiene.list_startup_entries())
        .await
        .map_err(|err| {
            AppError::internal(ErrorCode::Internal, "Startup entries task failed")
                .with_detail(err.to_string())
        })?
}

#[tauri::command]
#[specta::specta]
pub async fn set_startup_entry_enabled(
    entry_id: String,
    enabled: bool,
    state: State<'_, AppRuntime>,
) -> Result<StartupEntry, AppError> {
    let hygiene = state.hygiene();
    tauri::async_runtime::spawn_blocking(move || {
        hygiene.set_startup_entry_enabled(&entry_id, enabled)
    })
    .await
    .map_err(|err| {
        AppError::internal(ErrorCode::Internal, "Startup toggle task failed")
            .with_detail(err.to_string())
    })?
}
