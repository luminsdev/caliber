use std::collections::HashMap;
use std::sync::Arc;

#[cfg(windows)]
use tauri::Manager;
use tauri::State;

use crate::core::audit::AuditEntry;
use crate::core::config::{AppConfig, HygieneConfig, MonitorConfig, SmartIdleConfig, ThemeMode};
use crate::core::diagnostics::{SelfDiagnosticsSnapshot, collect_self_diagnostics};
use crate::core::error::{AppError, ErrorCode};
use crate::core::event_bus::HotkeyStatus;
use crate::core::module::{ModuleId, ModuleStatus};
use crate::modules::hygiene::types::{
    CacheScanOptions, CacheScanReport, CleanCachesResult, DriveStorageOverview,
    StartupBootTaxSnapshot, StartupEntry, StartupSnapshot,
};
use crate::modules::monitor::types::{
    FpsSnapshot, IncidentExportFormat, MonitorSnapshot, MonitorTopConsumers,
};
use crate::modules::power::types::{PowerSnapshot, PowerTelemetry, SmartIdleDryRunResult};
use crate::modules::processes::types::{
    FileLockReport, PortBinding, ProcessPriority, ProcessesSnapshot, TameResult, TerminateResult,
};
use crate::runtime::hotkeys::{rollback_registered_hotkey, update_registered_hotkey};
use crate::runtime::state::{AppBootstrap, AppRuntime};
use crate::runtime::undo::UndoAuditResult;
use crate::runtime::windows::{
    MainSection, WindowLabel, hide_window as runtime_hide_window,
    navigate_main_view as runtime_navigate_main_view, toggle_window as runtime_toggle_window,
};

async fn run_blocking<T, F>(label: &'static str, f: F) -> Result<T, AppError>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, AppError> + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|err| {
            AppError::internal(ErrorCode::Internal, format!("{label} task failed"))
                .with_detail(err.to_string())
        })?
}

async fn run_blocking_bounded<T, F>(
    label: &'static str,
    gate: Arc<tokio::sync::Semaphore>,
    f: F,
) -> Result<T, AppError>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, AppError> + Send + 'static,
{
    let _permit = gate.acquire_owned().await.map_err(|err| {
        AppError::internal(ErrorCode::Internal, format!("{label} gate closed"))
            .with_detail(err.to_string())
    })?;
    run_blocking(label, f).await
}

#[tauri::command]
#[specta::specta]
pub fn get_app_bootstrap(state: State<'_, AppRuntime>) -> Result<AppBootstrap, AppError> {
    state.bootstrap()
}

#[tauri::command]
#[specta::specta]
pub async fn set_module_enabled(
    module: ModuleId,
    enabled: bool,
    state: State<'_, AppRuntime>,
) -> Result<ModuleStatus, AppError> {
    let runtime = state.inner().clone();
    run_blocking("Module toggle", move || {
        runtime.set_module_enabled(module, enabled)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn update_shell_settings(
    theme: ThemeMode,
    start_minimized: bool,
    state: State<'_, AppRuntime>,
) -> Result<AppConfig, AppError> {
    let runtime = state.inner().clone();
    run_blocking("Shell settings update", move || {
        runtime.update_shell_settings(theme, start_minimized)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn list_audit_entries(
    limit: u32,
    state: State<'_, AppRuntime>,
) -> Result<Vec<AuditEntry>, AppError> {
    let bounded = usize::try_from(limit).unwrap_or(100).min(500);
    let runtime = state.inner().clone();
    run_blocking("Audit log query", move || {
        runtime.list_audit_entries(bounded)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn undo_audit_entry(
    entry_id: String,
    state: State<'_, AppRuntime>,
) -> Result<UndoAuditResult, AppError> {
    let runtime = state.inner().clone();
    run_blocking("Audit log undo", move || {
        runtime.undo_audit_entry(&entry_id)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn toggle_window(label: WindowLabel, app: tauri::AppHandle) -> Result<bool, AppError> {
    run_blocking("Window toggle", move || runtime_toggle_window(&app, label)).await
}

#[tauri::command]
#[specta::specta]
pub fn hide_window(label: WindowLabel, app: tauri::AppHandle) -> Result<(), AppError> {
    runtime_hide_window(&app, label)
}

#[tauri::command]
#[specta::specta]
pub fn get_window_visibility(window: tauri::WebviewWindow) -> Result<bool, AppError> {
    Ok(window.is_visible().unwrap_or(false) && !window.is_minimized().unwrap_or(false))
}

#[tauri::command]
#[specta::specta]
pub fn navigate_main_view(
    section: MainSection,
    query: Option<String>,
    app: tauri::AppHandle,
) -> Result<(), AppError> {
    runtime_navigate_main_view(&app, section, query)
}

#[tauri::command]
#[specta::specta]
pub async fn update_palette_shortcut(
    shortcut: String,
    app: tauri::AppHandle,
    state: State<'_, AppRuntime>,
) -> Result<HotkeyStatus, AppError> {
    let runtime = state.inner().clone();
    run_blocking("Hotkey update", move || {
        let _hotkey_guard = runtime.hotkey_update_lock();
        let previous = runtime.palette_shortcut();
        match update_registered_hotkey(&app, &previous, &shortcut) {
            Ok((canonical, status)) => {
                match runtime.persist_palette_shortcut(&previous, canonical.clone(), status) {
                    Ok(saved_status) => Ok(saved_status),
                    Err(save_err) => {
                        let rolled_back_status =
                            rollback_registered_hotkey(&app, &canonical, &previous);
                        runtime.set_hotkey_status(rolled_back_status);
                        runtime.record_hotkey_failure(&shortcut, save_err.code);
                        Err(save_err)
                    }
                }
            }
            Err(update_err) => {
                if let Some(status) = update_err.updated_status {
                    runtime.set_hotkey_status(status);
                }
                runtime.record_hotkey_failure(&shortcut, update_err.error.code);
                Err(update_err.error)
            }
        }
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn get_power_state(state: State<'_, AppRuntime>) -> Result<PowerSnapshot, AppError> {
    let power = state.power();
    run_blocking("Power snapshot", move || power.snapshot()).await
}

#[tauri::command]
#[specta::specta]
pub async fn get_power_telemetry(state: State<'_, AppRuntime>) -> Result<PowerTelemetry, AppError> {
    let power = state.power();
    run_blocking("Power telemetry", move || power.telemetry()).await
}

#[tauri::command]
#[specta::specta]
pub async fn start_keep_awake(
    duration_minutes: Option<u32>,
    keep_display_on: bool,
    state: State<'_, AppRuntime>,
) -> Result<PowerSnapshot, AppError> {
    let runtime = state.inner().clone();
    run_blocking("Keep Awake start", move || {
        runtime.start_keep_awake(duration_minutes, keep_display_on)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn stop_keep_awake(state: State<'_, AppRuntime>) -> Result<PowerSnapshot, AppError> {
    let power = state.power();
    run_blocking("Keep Awake stop", move || power.stop_keep_awake()).await
}

#[tauri::command]
#[specta::specta]
pub async fn switch_power_plan(
    plan_guid: String,
    state: State<'_, AppRuntime>,
) -> Result<PowerSnapshot, AppError> {
    let power = state.power();
    run_blocking("Power Plan switch", move || {
        power.switch_power_plan(&plan_guid)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn update_smart_idle(
    config: SmartIdleConfig,
    state: State<'_, AppRuntime>,
) -> Result<PowerSnapshot, AppError> {
    let runtime = state.inner().clone();
    run_blocking("Smart Idle update", move || {
        runtime.update_smart_idle(config)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn cancel_smart_idle_countdown(
    state: State<'_, AppRuntime>,
) -> Result<PowerSnapshot, AppError> {
    let power = state.power();
    run_blocking("Smart Idle cancel", move || {
        power.cancel_smart_idle_countdown()
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn run_smart_idle_dry_run(
    state: State<'_, AppRuntime>,
) -> Result<SmartIdleDryRunResult, AppError> {
    let power = state.power();
    run_blocking("Smart Idle dry-run", move || power.run_smart_idle_dry_run()).await
}

#[tauri::command]
#[specta::specta]
pub async fn get_processes_snapshot(
    state: State<'_, AppRuntime>,
) -> Result<ProcessesSnapshot, AppError> {
    let processes = state.processes();
    run_blocking("Processes snapshot", move || processes.snapshot()).await
}

#[tauri::command]
#[specta::specta]
pub async fn find_port_bindings(
    port: u16,
    state: State<'_, AppRuntime>,
) -> Result<Vec<PortBinding>, AppError> {
    let processes = state.processes();
    run_blocking("Port lookup", move || processes.find_port_bindings(port)).await
}

#[tauri::command]
#[specta::specta]
pub async fn terminate_process(
    pid: u32,
    expected_name: String,
    expected_creation_time: Option<String>,
    state: State<'_, AppRuntime>,
) -> Result<TerminateResult, AppError> {
    let processes = state.processes();
    run_blocking("Process termination", move || {
        processes.terminate_process(pid, &expected_name, expected_creation_time.as_deref())
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn set_process_priority(
    pid: u32,
    expected_name: String,
    expected_creation_time: Option<String>,
    priority: ProcessPriority,
    state: State<'_, AppRuntime>,
) -> Result<(), AppError> {
    let processes = state.processes();
    run_blocking("Process priority update", move || {
        processes.set_process_priority(
            pid,
            &expected_name,
            expected_creation_time.as_deref(),
            priority,
        )
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn reveal_process_folder(
    pid: u32,
    state: State<'_, AppRuntime>,
) -> Result<String, AppError> {
    let processes = state.processes();
    run_blocking("Reveal process folder", move || {
        processes.reveal_process_folder(pid)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn get_process_icons(
    exe_paths: Vec<String>,
    state: State<'_, AppRuntime>,
) -> Result<HashMap<String, Option<String>>, AppError> {
    let processes = state.processes();
    run_blocking("Process icon extraction", move || {
        processes.get_process_icons(exe_paths)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn set_process_tamed(
    pid: u32,
    expected_name: String,
    expected_creation_time: Option<String>,
    tamed: bool,
    include_children: bool,
    state: State<'_, AppRuntime>,
) -> Result<TameResult, AppError> {
    let processes = state.processes();
    run_blocking("Process Efficiency mode update", move || {
        processes.set_process_tamed(
            pid,
            &expected_name,
            expected_creation_time.as_deref(),
            tamed,
            include_children,
        )
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn tame_processes_by_name(
    query: String,
    tamed: bool,
    state: State<'_, AppRuntime>,
) -> Result<TameResult, AppError> {
    let processes = state.processes();
    run_blocking("Process group Efficiency mode update", move || {
        processes.tame_processes_by_name(&query, tamed)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn inspect_file_locks(
    paths: Vec<String>,
    state: State<'_, AppRuntime>,
) -> Result<FileLockReport, AppError> {
    let processes = state.processes();
    run_blocking("File lock inspection", move || {
        processes.inspect_file_locks(paths)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn pick_lock_target_path(
    pick_folder: bool,
    app: tauri::AppHandle,
    state: State<'_, AppRuntime>,
) -> Result<Option<String>, AppError> {
    #[cfg(windows)]
    let parent_hwnd = app
        .get_webview_window("main")
        .and_then(|win| win.hwnd().ok())
        .map(|hwnd| hwnd.0 as isize);
    #[cfg(not(windows))]
    let parent_hwnd = {
        let _ = &app;
        None
    };

    let processes = state.processes();
    run_blocking("File lock path picker", move || {
        processes.pick_lock_target_path(pick_folder, parent_hwnd)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn get_hygiene_storage_overview(
    state: State<'_, AppRuntime>,
) -> Result<DriveStorageOverview, AppError> {
    let hygiene = state.hygiene();
    run_blocking("Storage overview", move || hygiene.storage_overview()).await
}

#[tauri::command]
#[specta::specta]
pub async fn scan_hygiene_caches(
    scan_options: CacheScanOptions,
    state: State<'_, AppRuntime>,
) -> Result<CacheScanReport, AppError> {
    let hygiene = state.hygiene();
    let gate = state.hygiene_scan_gate();
    run_blocking_bounded("Cache scan", gate, move || {
        hygiene.scan_caches(scan_options)
    })
    .await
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
    run_blocking("Cache cleanup", move || {
        hygiene.clean_caches(target_ids, artifact_paths, permanent)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn reveal_hygiene_path(
    path: String,
    state: State<'_, AppRuntime>,
) -> Result<(), AppError> {
    let hygiene = state.hygiene();
    run_blocking("Reveal hygiene path", move || hygiene.reveal_path(&path)).await
}

#[tauri::command]
#[specta::specta]
pub async fn open_recycle_bin(state: State<'_, AppRuntime>) -> Result<(), AppError> {
    let hygiene = state.hygiene();
    run_blocking("Open Recycle Bin", move || hygiene.open_recycle_bin()).await
}

#[tauri::command]
#[specta::specta]
pub async fn update_hygiene_config(
    config: HygieneConfig,
    state: State<'_, AppRuntime>,
) -> Result<AppConfig, AppError> {
    let runtime = state.inner().clone();
    run_blocking("Hygiene config update", move || {
        runtime.persist_hygiene_config(config)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn list_startup_entries(
    state: State<'_, AppRuntime>,
) -> Result<StartupSnapshot, AppError> {
    let hygiene = state.hygiene();
    run_blocking("Startup entries", move || hygiene.list_startup_entries()).await
}

#[tauri::command]
#[specta::specta]
pub async fn set_startup_entry_enabled(
    entry_id: String,
    enabled: bool,
    state: State<'_, AppRuntime>,
) -> Result<StartupEntry, AppError> {
    let hygiene = state.hygiene();
    run_blocking("Startup toggle", move || {
        hygiene.set_startup_entry_enabled(&entry_id, enabled)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn get_startup_boot_tax(
    state: State<'_, AppRuntime>,
) -> Result<StartupBootTaxSnapshot, AppError> {
    let hygiene = state.hygiene();
    run_blocking("Startup Boot-Tax", move || hygiene.get_startup_boot_tax()).await
}

#[tauri::command]
#[specta::specta]
pub async fn open_windows_startup_settings(state: State<'_, AppRuntime>) -> Result<(), AppError> {
    let hygiene = state.hygiene();
    run_blocking("Windows Startup Settings", move || {
        hygiene.open_windows_startup_settings()
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn get_monitor_snapshot(
    state: State<'_, AppRuntime>,
) -> Result<MonitorSnapshot, AppError> {
    let monitor = state.monitor();
    run_blocking("Monitor snapshot", move || monitor.snapshot()).await
}

#[tauri::command]
#[specta::specta]
pub async fn get_monitor_top_consumers(
    state: State<'_, AppRuntime>,
) -> Result<MonitorTopConsumers, AppError> {
    let monitor = state.monitor();
    run_blocking("Monitor top consumers", move || monitor.top_consumers()).await
}

#[tauri::command]
#[specta::specta]
pub async fn update_monitor_config(
    monitor_config: MonitorConfig,
    state: State<'_, AppRuntime>,
) -> Result<AppConfig, AppError> {
    let runtime = state.inner().clone();
    run_blocking("Monitor config update", move || {
        runtime.persist_monitor_config(monitor_config)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn set_fps_tracking(
    enabled: bool,
    state: State<'_, AppRuntime>,
) -> Result<FpsSnapshot, AppError> {
    let runtime = state.inner().clone();
    run_blocking("FPS tracking toggle", move || {
        runtime.set_fps_tracking(enabled)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn resume_fps_tracking(state: State<'_, AppRuntime>) -> Result<FpsSnapshot, AppError> {
    let monitor = state.monitor();
    run_blocking("FPS tracking resume", move || monitor.resume_fps_tracking()).await
}

#[tauri::command]
#[specta::specta]
pub async fn clear_monitor_incidents(state: State<'_, AppRuntime>) -> Result<(), AppError> {
    let monitor = state.monitor();
    run_blocking("Clear Flight Recorder incidents", move || {
        monitor.clear_incidents()
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn render_monitor_incidents_report(
    incident_id: Option<u32>,
    format: IncidentExportFormat,
    state: State<'_, AppRuntime>,
) -> Result<String, AppError> {
    let monitor = state.monitor();
    run_blocking("Render Flight Recorder report", move || {
        monitor.render_incidents_report(incident_id, format)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn save_monitor_incidents_report(
    incident_id: Option<u32>,
    format: IncidentExportFormat,
    app: tauri::AppHandle,
    state: State<'_, AppRuntime>,
) -> Result<Option<String>, AppError> {
    #[cfg(windows)]
    let parent_hwnd = app
        .get_webview_window("main")
        .and_then(|win| win.hwnd().ok())
        .map(|hwnd| hwnd.0 as isize);
    #[cfg(not(windows))]
    let parent_hwnd = {
        let _ = &app;
        None
    };

    let monitor = state.monitor();
    run_blocking("Save Flight Recorder report", move || {
        monitor.save_incidents_report(incident_id, format, parent_hwnd)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn get_self_diagnostics(
    state: State<'_, AppRuntime>,
) -> Result<SelfDiagnosticsSnapshot, AppError> {
    let gate = state.diagnostics_gate();
    run_blocking_bounded("Self diagnostics", gate, || Ok(collect_self_diagnostics())).await
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tempfile::TempDir;

    use crate::core::audit::AuditOutcome;
    use crate::core::config::{ConfigStore, SmartIdleAction};

    use super::*;

    #[test]
    fn start_keep_awake_does_not_mutate_config_when_disabled_or_invalid() {
        let dir = TempDir::new().unwrap();
        let runtime = AppRuntime::initialize(dir.path()).unwrap();

        // Invalid duration must not persist keep_display_on = false.
        let invalid_err = runtime.start_keep_awake(Some(0), false).unwrap_err();
        assert_eq!(invalid_err.code, ErrorCode::InvalidInput);
        assert!(runtime.bootstrap().unwrap().config.power.keep_display_on);

        // Disabled Power module must not persist keep_display_on = false.
        runtime.set_module_enabled(ModuleId::Power, false).unwrap();
        let disabled_err = runtime.start_keep_awake(Some(30), false).unwrap_err();
        assert_eq!(disabled_err.code, ErrorCode::ModuleDisabled);
        assert!(runtime.bootstrap().unwrap().config.power.keep_display_on);
        runtime.shutdown();
    }

    #[test]
    fn start_keep_awake_stops_session_when_disk_persistence_fails() {
        let dir = TempDir::new().unwrap();
        let runtime = AppRuntime::initialize(dir.path()).unwrap();

        // Replace config.json with a directory so saving keep_display_on = false fails.
        let config_path = dir.path().join("config.json");
        fs::remove_file(&config_path).unwrap();
        fs::create_dir(&config_path).unwrap();

        let err = runtime.start_keep_awake(Some(30), false).unwrap_err();
        assert_eq!(err.code, ErrorCode::ConfigIo);
        assert!(
            !runtime.power().snapshot().unwrap().keep_awake.active,
            "Keep Awake must be rolled back and stopped when disk persistence fails"
        );
        assert!(runtime.bootstrap().unwrap().config.power.keep_display_on);
        runtime.shutdown();
    }

    #[test]
    fn update_smart_idle_blocking_writes_single_audit_and_rejects_disabled_without_config_mutation()
    {
        let dir = TempDir::new().unwrap();
        let runtime = AppRuntime::initialize(dir.path()).unwrap();
        let config_path = dir.path().join("config.json");

        // Active update persists sanitized config and writes exactly one AuditEntry.
        let snapshot = runtime
            .update_smart_idle(SmartIdleConfig {
                enabled: false,
                idle_minutes: 25,
                max_cpu_percent: 15,
                max_net_kbps: 100,
                action: SmartIdleAction::Sleep,
            })
            .unwrap();
        assert_eq!(snapshot.smart_idle.config.idle_minutes, 25);
        let on_disk = ConfigStore::new(config_path).load_or_init().unwrap().config;
        assert_eq!(on_disk.power.smart_idle.idle_minutes, 25);

        let entries = runtime.list_audit_entries(10).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].action, "smart_idle.update");
        assert_eq!(entries[0].outcome, AuditOutcome::Success);

        // Disabled Power module rejects Smart Idle update without mutating config.
        runtime.set_module_enabled(ModuleId::Power, false).unwrap();
        let before_count = runtime.list_audit_entries(10).unwrap().len();
        let err = runtime
            .update_smart_idle(SmartIdleConfig {
                enabled: true,
                idle_minutes: 45,
                max_cpu_percent: 5,
                max_net_kbps: 20,
                action: SmartIdleAction::DisplayOff,
            })
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::ModuleDisabled);
        assert_eq!(
            runtime
                .bootstrap()
                .unwrap()
                .config
                .power
                .smart_idle
                .idle_minutes,
            25
        );
        assert_eq!(runtime.list_audit_entries(10).unwrap().len(), before_count);
        runtime.shutdown();
    }
}
