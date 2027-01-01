use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::Ordering;

#[cfg(windows)]
use tauri::Manager;
use tauri::State;
use tauri_specta::Event;

use crate::core::audit::{AuditEntry, AuditOutcome};
use crate::core::config::{
    AppConfig, HygieneConfig, MonitorConfig, SessionProfilesConfig, SmartIdleConfig, ThemeMode,
};
use crate::core::diagnostics::{SelfDiagnosticsSnapshot, collect_self_diagnostics};
use crate::core::error::{AppError, ErrorCode};
use crate::core::event_bus::HotkeyStatus;
use crate::core::module::{ModuleId, ModuleStatus};
use crate::core::platform::file_dialog::pick_folder_dialog;
use crate::core::updates::{
    StagedUpdateOutcome, UpdateCheckResult, UpdateInstallOutcome,
    check_for_updates as core_check_for_updates,
    launch_staged_installer_if_not_cancelled as core_launch_staged_installer_if_not_cancelled,
    open_release_page as core_open_release_page,
    stage_verified_update as core_stage_verified_update,
};
use crate::ipc::events::{HygieneScanProgressEvent, UpdateDownloadProgressEvent};
use crate::modules::hygiene::path_guard::validate_allowlisted_root;
use crate::modules::hygiene::types::{
    CacheScanOptions, CacheScanReport, CleanCachesResult, DriveStorageOverview, FolderListing,
    HygieneScanProgress, StartupBootTaxSnapshot, StartupEntry, StartupSnapshot,
};
use crate::modules::monitor::types::{
    FpsSnapshot, IncidentExportFormat, MonitorSnapshot, MonitorTopConsumers,
};
use crate::modules::power::types::{PowerSnapshot, PowerTelemetry, SmartIdleDryRunResult};
use crate::modules::processes::types::{
    FileLockReport, PortBinding, ProcessPriority, ProcessesSnapshot, TameResult, TerminateResult,
};
use crate::runtime::calibration::CalibrationSnapshot;
use crate::runtime::session::{SessionModeId, SessionState, SessionTransitionResult};
use crate::runtime::sign_in::LaunchAtSignIn;
use crate::runtime::state::{AppBootstrap, AppRuntime};
use crate::runtime::undo::UndoAuditResult;
use crate::runtime::windows::{
    MainSection, MiniOverlayState, WindowLabel, hide_window as runtime_hide_window,
    main_was_actively_visible, mini_overlay_state,
    navigate_main_view as runtime_navigate_main_view,
    set_mini_click_through as runtime_set_mini_click_through,
    toggle_window as runtime_toggle_window,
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
pub async fn get_launch_at_sign_in(
    state: State<'_, AppRuntime>,
) -> Result<LaunchAtSignIn, AppError> {
    let runtime = state.inner().clone();
    run_blocking("Sign-in launch check", move || runtime.launch_at_sign_in()).await
}

#[tauri::command]
#[specta::specta]
pub async fn set_launch_at_sign_in(
    enabled: bool,
    state: State<'_, AppRuntime>,
) -> Result<LaunchAtSignIn, AppError> {
    let runtime = state.inner().clone();
    run_blocking("Sign-in launch update", move || {
        runtime.set_launch_at_sign_in(enabled)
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
pub fn get_session_state(state: State<'_, AppRuntime>) -> Result<SessionState, AppError> {
    Ok(state.session_state())
}

#[tauri::command]
#[specta::specta]
pub async fn start_session_mode(
    mode: SessionModeId,
    state: State<'_, AppRuntime>,
) -> Result<SessionTransitionResult, AppError> {
    let runtime = state.inner().clone();
    run_blocking("Start session mode", move || {
        runtime.start_session_mode(mode)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn end_session_mode(
    state: State<'_, AppRuntime>,
) -> Result<SessionTransitionResult, AppError> {
    let runtime = state.inner().clone();
    run_blocking("End session mode", move || runtime.end_session_mode()).await
}

#[tauri::command]
#[specta::specta]
pub async fn dismiss_recovered_session(
    state: State<'_, AppRuntime>,
) -> Result<SessionState, AppError> {
    let runtime = state.inner().clone();
    run_blocking("Dismiss recovered session", move || {
        runtime.dismiss_recovered_session()
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn update_session_profiles(
    profiles: SessionProfilesConfig,
    state: State<'_, AppRuntime>,
) -> Result<AppConfig, AppError> {
    let runtime = state.inner().clone();
    run_blocking("Session profiles update", move || {
        runtime.persist_session_profiles(profiles)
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
pub async fn hide_window(label: WindowLabel, app: tauri::AppHandle) -> Result<(), AppError> {
    run_blocking("Window hide", move || runtime_hide_window(&app, label)).await
}

#[tauri::command]
#[specta::specta]
pub fn get_mini_overlay_state() -> Result<MiniOverlayState, AppError> {
    Ok(mini_overlay_state())
}

#[tauri::command]
#[specta::specta]
pub async fn set_mini_click_through(
    enabled: bool,
    app: tauri::AppHandle,
) -> Result<MiniOverlayState, AppError> {
    run_blocking("Mini Mode click-through", move || {
        runtime_set_mini_click_through(&app, enabled)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub fn quit_app(app: tauri::AppHandle) -> Result<(), AppError> {
    crate::runtime::tray::request_app_quit(&app);
    Ok(())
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
        runtime.update_palette_shortcut(&app, &shortcut)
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
    let runtime = state.inner().clone();
    run_blocking("Keep Awake stop", move || runtime.stop_keep_awake()).await
}

#[tauri::command]
#[specta::specta]
pub async fn set_keep_awake_display(
    keep_display_on: bool,
    state: State<'_, AppRuntime>,
) -> Result<PowerSnapshot, AppError> {
    let runtime = state.inner().clone();
    run_blocking("Keep Awake display update", move || {
        runtime.set_keep_awake_display(keep_display_on)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn switch_power_plan(
    plan_guid: String,
    state: State<'_, AppRuntime>,
) -> Result<PowerSnapshot, AppError> {
    let runtime = state.inner().clone();
    run_blocking("Power Plan switch", move || {
        runtime.switch_power_plan(&plan_guid)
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
pub async fn close_process(
    pid: u32,
    expected_name: String,
    expected_creation_time: Option<String>,
    state: State<'_, AppRuntime>,
) -> Result<(), AppError> {
    let processes = state.processes();
    run_blocking("Close request", move || {
        processes.close_process(pid, &expected_name, expected_creation_time.as_deref())
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn is_process_running(
    pid: u32,
    expected_creation_time: Option<String>,
    state: State<'_, AppRuntime>,
) -> Result<bool, AppError> {
    let processes = state.processes();
    run_blocking("Process check", move || {
        processes.is_process_running(pid, expected_creation_time.as_deref())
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
    let runtime = state.inner().clone();
    run_blocking("Process Efficiency mode update", move || {
        runtime.set_process_tamed(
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
    let runtime = state.inner().clone();
    run_blocking("Process group Efficiency mode update", move || {
        runtime.tame_processes_by_name(&query, tamed)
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
pub async fn get_hygiene_project_root_suggestions(
    state: State<'_, AppRuntime>,
) -> Result<Vec<String>, AppError> {
    let hygiene = state.hygiene();
    run_blocking("Project folder suggestions", move || {
        hygiene.project_root_suggestions()
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn scan_hygiene_caches(
    scan_id: String,
    scan_options: CacheScanOptions,
    app: tauri::AppHandle,
    state: State<'_, AppRuntime>,
) -> Result<CacheScanReport, AppError> {
    let hygiene = state.hygiene();
    let gate = state.hygiene_scan_gate();
    // Registered before waiting for the gate, so a queued scan can be cancelled too.
    let ticket = hygiene.begin_scan(&scan_id);
    run_blocking_bounded("Cache scan", gate, move || {
        hygiene.scan_caches_with_progress(&scan_options, &ticket, &mut |progress| {
            emit_scan_progress(&app, progress)
        })
    })
    .await
}

/// Returns `false` if the main window could not show the progress.
fn emit_scan_progress(app: &tauri::AppHandle, progress: HygieneScanProgress) -> bool {
    // `emit_to` must not wait for the main thread, because `stop()` waits there at exit. It would
    // do so if Tauri's `tracing` feature were enabled.
    main_was_actively_visible()
        && HygieneScanProgressEvent { progress }
            .emit_to(app, WindowLabel::Main.as_str())
            .is_ok()
}

/// Measures a folder for the read-only explorer. Returns `None` if `scan_id` was cancelled.
#[tauri::command]
#[specta::specta]
pub async fn analyze_hygiene_folder(
    scan_id: String,
    path: String,
    app: tauri::AppHandle,
    state: State<'_, AppRuntime>,
) -> Result<Option<FolderListing>, AppError> {
    let hygiene = state.hygiene();
    let gate = state.hygiene_scan_gate();
    let ticket = hygiene.begin_scan(&scan_id);
    run_blocking_bounded("Folder analysis", gate, move || {
        hygiene.analyze_folder(&path, &ticket, &mut |progress| {
            emit_scan_progress(&app, progress)
        })
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn list_hygiene_folder(
    analysis_id: String,
    folder: u32,
    state: State<'_, AppRuntime>,
) -> Result<FolderListing, AppError> {
    let hygiene = state.hygiene();
    run_blocking("Folder listing", move || {
        hygiene.list_analyzed_folder(&analysis_id, folder)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn close_hygiene_folder_analysis(
    analysis_id: String,
    state: State<'_, AppRuntime>,
) -> Result<(), AppError> {
    let hygiene = state.hygiene();
    run_blocking("Close folder analysis", move || {
        hygiene.close_folder_analysis(&analysis_id);
        Ok(())
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub fn cancel_hygiene_scan(scan_id: String, state: State<'_, AppRuntime>) -> Result<(), AppError> {
    state.hygiene().cancel_scan(&scan_id);
    Ok(())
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

#[tauri::command]
#[specta::specta]
pub async fn get_calibration_snapshot(
    state: State<'_, AppRuntime>,
) -> Result<CalibrationSnapshot, AppError> {
    let runtime = state.inner().clone();
    let gate = state.calibration_gate();
    run_blocking_bounded("System calibration probe", gate, move || {
        runtime.calibration_snapshot()
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn set_calibration_dismissed(
    dismissed: bool,
    state: State<'_, AppRuntime>,
) -> Result<AppConfig, AppError> {
    let runtime = state.inner().clone();
    run_blocking("Calibration dismissal update", move || {
        runtime.set_calibration_dismissed(dismissed)
    })
    .await
}

/// Lets the user choose a folder. `title` says what the folder is for.
async fn pick_hygiene_folder(
    title: &'static str,
    app: tauri::AppHandle,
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

    run_blocking("Hygiene folder picker", move || {
        pick_folder_dialog(title, parent_hwnd)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn pick_hygiene_project_root(app: tauri::AppHandle) -> Result<Option<String>, AppError> {
    let picked = pick_hygiene_folder("Select project root folder for Hygiene", app).await?;
    let Some(folder) = picked else {
        return Ok(None);
    };
    // Say at once what is wrong with a folder that every scan would skip.
    run_blocking("Hygiene folder check", move || {
        validate_allowlisted_root(Path::new(&folder)).map(|_| Some(folder))
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn pick_hygiene_space_folder(app: tauri::AppHandle) -> Result<Option<String>, AppError> {
    pick_hygiene_folder("Select a folder to look into", app).await
}

#[tauri::command]
#[specta::specta]
pub async fn check_for_updates(
    state: State<'_, AppRuntime>,
) -> Result<UpdateCheckResult, AppError> {
    let gate = state.update_check_gate();
    run_blocking_bounded("Update check", gate, core_check_for_updates).await
}

#[tauri::command]
#[specta::specta]
pub async fn open_release_page(url: Option<String>) -> Result<(), AppError> {
    run_blocking("Open release page", move || {
        core_open_release_page(url.as_deref())
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn download_and_install_update(
    app: tauri::AppHandle,
    state: State<'_, AppRuntime>,
    expected_version: Option<String>,
) -> Result<UpdateInstallOutcome, AppError> {
    let gate = state.update_install_gate();
    let permit = gate
        .try_acquire_owned()
        .map_err(|_| AppError::unavailable("An update download is already in progress."))?;

    let cancel_flag = state.update_cancel_flag();
    cancel_flag.store(false, Ordering::Release);

    let app_for_progress = app.clone();
    let cancel_flag_for_stage = std::sync::Arc::clone(&cancel_flag);
    let staged = run_blocking("Update download", move || {
        core_stage_verified_update(
            expected_version.as_deref(),
            &cancel_flag_for_stage,
            |progress| {
                let evt = UpdateDownloadProgressEvent { progress };
                let _ = evt.emit_to(&app_for_progress, WindowLabel::Main.as_str());
            },
        )
    })
    .await?;

    match staged {
        StagedUpdateOutcome::Cancelled => Ok(UpdateInstallOutcome::Cancelled),
        StagedUpdateOutcome::Verified {
            version,
            installer_name,
            installer_path,
        } => {
            let launch_path = installer_path.clone();
            let cancel_flag_for_launch = std::sync::Arc::clone(&cancel_flag);
            let launch_result = run_blocking("Launch update installer", move || {
                core_launch_staged_installer_if_not_cancelled(&launch_path, &cancel_flag_for_launch)
            })
            .await;

            match launch_result {
                Ok(false) => {
                    let evt = UpdateDownloadProgressEvent {
                        progress: crate::core::updates::UpdateProgress {
                            version,
                            stage: crate::core::updates::UpdateInstallStage::Cancelled,
                            downloaded_bytes: 0,
                            total_bytes: None,
                        },
                    };
                    let _ = evt.emit_to(&app, WindowLabel::Main.as_str());
                    Ok(UpdateInstallOutcome::Cancelled)
                }
                Ok(true) => {
                    state.record_update_install_audit(
                        &version,
                        &installer_name,
                        AuditOutcome::Success,
                        None,
                    );
                    let runtime = state.inner().clone();
                    let _ = tauri::async_runtime::spawn_blocking(move || {
                        runtime.shutdown();
                    })
                    .await;
                    let exit_handle = app.clone();
                    tauri::async_runtime::spawn(async move {
                        let _hold_permit_until_exit = permit;
                        tokio::time::sleep(std::time::Duration::from_millis(120)).await;
                        exit_handle.exit(0);
                    });
                    Ok(UpdateInstallOutcome::Launched)
                }
                Err(err) => {
                    let _ = std::fs::remove_file(&installer_path);
                    state.record_update_install_audit(
                        &version,
                        &installer_name,
                        AuditOutcome::Failed,
                        Some(err.code),
                    );
                    Err(err)
                }
            }
        }
    }
}

#[tauri::command]
#[specta::specta]
pub fn cancel_update_download(state: State<'_, AppRuntime>) -> Result<(), AppError> {
    state.cancel_update_download();
    Ok(())
}
