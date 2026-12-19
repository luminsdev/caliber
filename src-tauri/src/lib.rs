use std::path::Path;

use tauri::{Manager, RunEvent};
use tauri_plugin_global_shortcut::ShortcutState;
use tauri_specta::Event;

pub mod core;
pub mod ipc;
pub mod modules;
pub mod runtime;

use crate::core::event_bus::CoreEvent;
use crate::core::module::ModuleId;
use crate::core::platform::caliber_data_dir;
use crate::ipc::events::{
    AuditLogSnapshotEvent, AuditLogUpdatedEvent, ConfigUpdatedEvent, HotkeyStatusUpdatedEvent,
    ModuleHealthEvent, MonitorFpsEvent, MonitorIncidentsEvent, MonitorTelemetryEvent,
    PowerStateEvent, SessionStateEvent,
};
use crate::runtime::hotkeys::register_initial_hotkey;
use crate::runtime::logging::init_logging;
use crate::runtime::state::AppRuntime;
use crate::runtime::tray::{setup_tray, sync_tray_state};
use crate::runtime::windows::{
    WindowLabel, apply_main_window_theme, attach_window_handlers, hide_main_webview_if_hidden,
    is_window_actively_visible, show_and_focus_main, sync_monitor_visibility, toggle_window,
};

fn emit_to_visible_monitor_windows<E: Event + serde::Serialize + Clone>(
    app: &tauri::AppHandle,
    event: &E,
) {
    for label in [WindowLabel::Main, WindowLabel::Mini] {
        if is_window_actively_visible(app, label) {
            let _ = event.emit_to(app, label.as_str());
        }
    }
}

fn emit_to_main_if_visible<E: Event + serde::Serialize + Clone>(app: &tauri::AppHandle, event: &E) {
    if is_window_actively_visible(app, WindowLabel::Main) {
        let _ = event.emit_to(app, WindowLabel::Main.as_str());
    }
}

pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    let data_dir = caliber_data_dir()?;
    let _log_guard = init_logging(&data_dir);

    let result = run_with_logging(&data_dir);
    if let Err(ref err) = result {
        tracing::error!(error = %err, "Caliber exited with a fatal startup error");
    }
    result
}

fn run_with_logging(data_dir: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let app_runtime = AppRuntime::initialize(data_dir)?;
    let event_bus = app_runtime.event_bus();
    let start_minimized = app_runtime.should_start_minimized();
    let initial_theme = app_runtime.current_theme();
    let initial_shortcut = app_runtime.palette_shortcut();

    let specta_builder = ipc::build_specta_builder();

    #[cfg(debug_assertions)]
    {
        let bindings_path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("src")
            .join("shared")
            .join("ipc")
            .join("bindings.ts");
        if let Err(err) = ipc::export_bindings_if_changed(&specta_builder, &bindings_path) {
            tracing::warn!(error = %err, "Failed to export TypeScript bindings in debug mode");
        }
    }

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(
            |app_handle, _argv, _cwd| {
                show_and_focus_main(app_handle);
            },
        ))
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app_handle, _shortcut, event| {
                    if event.state == ShortcutState::Pressed {
                        let handle = app_handle.clone();
                        tauri::async_runtime::spawn_blocking(move || {
                            if let Err(err) = toggle_window(&handle, WindowLabel::Palette) {
                                tracing::warn!(
                                    error = %err,
                                    "Failed to toggle Command Palette from global hotkey"
                                );
                            }
                        });
                    }
                })
                .build(),
        )
        .manage(app_runtime)
        .invoke_handler(specta_builder.invoke_handler())
        .setup(move |app| {
            let handle = app.handle().clone();
            specta_builder.mount_events(app);
            attach_window_handlers(&handle);
            setup_tray(&handle)?;

            if let Some(runtime) = handle.try_state::<AppRuntime>() {
                runtime
                    .monitor()
                    .set_resource_dir(app.path().resource_dir().ok());
            }

            let mut rx = event_bus.subscribe();
            let bridge_handle = handle.clone();
            tauri::async_runtime::spawn(async move {
                loop {
                    match rx.recv().await {
                        Ok(CoreEvent::ModuleHealthChanged { module, health }) => {
                            let evt = ModuleHealthEvent { module, health };
                            let _ = evt.emit(&bridge_handle);
                            if module == ModuleId::Power {
                                sync_tray_state(&bridge_handle);
                            }
                        }
                        Ok(CoreEvent::AuditEntryRecorded { entry }) => {
                            let evt = AuditLogUpdatedEvent { entry };
                            let _ = evt.emit(&bridge_handle);
                        }
                        Ok(CoreEvent::ConfigUpdated { config }) => {
                            apply_main_window_theme(&bridge_handle, config.theme);
                            let evt = ConfigUpdatedEvent { config };
                            let _ = evt.emit(&bridge_handle);
                            sync_tray_state(&bridge_handle);
                        }
                        Ok(CoreEvent::PowerStateChanged) => {
                            if let Some(runtime) = bridge_handle.try_state::<AppRuntime>()
                                && let Some(snapshot) = runtime.cached_power_snapshot()
                            {
                                let evt = PowerStateEvent { snapshot };
                                let _ = evt.emit(&bridge_handle);
                            }
                            sync_tray_state(&bridge_handle);
                        }
                        Ok(CoreEvent::MonitorTelemetryUpdated) => {
                            if let Some(runtime) = bridge_handle.try_state::<AppRuntime>()
                                && let Some(tick) = runtime.cached_monitor_tick()
                            {
                                let evt = MonitorTelemetryEvent { tick };
                                emit_to_visible_monitor_windows(&bridge_handle, &evt);
                            }
                        }
                        Ok(CoreEvent::MonitorFpsUpdated) => {
                            if let Some(runtime) = bridge_handle.try_state::<AppRuntime>() {
                                let fps = runtime.cached_monitor_fps();
                                let evt = MonitorFpsEvent { fps };
                                emit_to_visible_monitor_windows(&bridge_handle, &evt);
                            }
                        }
                        Ok(CoreEvent::MonitorIncidentsUpdated) => {
                            if let Some(runtime) = bridge_handle.try_state::<AppRuntime>() {
                                let incidents = runtime.cached_monitor_incidents();
                                let evt = MonitorIncidentsEvent { incidents };
                                emit_to_main_if_visible(&bridge_handle, &evt);
                            }
                        }
                        Ok(CoreEvent::HotkeyStatusChanged { status }) => {
                            let evt = HotkeyStatusUpdatedEvent { status };
                            let _ = evt.emit(&bridge_handle);
                        }
                        Ok(CoreEvent::SessionStateChanged) => {
                            if let Some(runtime) = bridge_handle.try_state::<AppRuntime>() {
                                let evt = SessionStateEvent {
                                    session: runtime.session_state(),
                                };
                                let _ = evt.emit(&bridge_handle);
                            }
                            sync_tray_state(&bridge_handle);
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(skipped)) => {
                            tracing::warn!(
                                skipped,
                                "Frontend event bridge lagged behind EventBus; resyncing snapshots"
                            );
                            if let Some(runtime) = bridge_handle.try_state::<AppRuntime>() {
                                if let Ok(snapshot) = runtime.bootstrap() {
                                    let _ = ConfigUpdatedEvent {
                                        config: snapshot.config,
                                    }
                                    .emit(&bridge_handle);
                                    let _ = HotkeyStatusUpdatedEvent {
                                        status: snapshot.hotkey_status,
                                    }
                                    .emit(&bridge_handle);
                                    let _ = SessionStateEvent {
                                        session: snapshot.session,
                                    }
                                    .emit(&bridge_handle);
                                    for status in snapshot.modules {
                                        let _ = ModuleHealthEvent {
                                            module: status.id,
                                            health: status.health,
                                        }
                                        .emit(&bridge_handle);
                                    }
                                }
                                if let Some(power_snapshot) = runtime.cached_power_snapshot() {
                                    let _ = PowerStateEvent {
                                        snapshot: power_snapshot,
                                    }
                                    .emit(&bridge_handle);
                                }
                                if let Some(tick) = runtime.cached_monitor_tick() {
                                    let evt = MonitorTelemetryEvent { tick };
                                    emit_to_visible_monitor_windows(&bridge_handle, &evt);
                                }
                                let fps = runtime.cached_monitor_fps();
                                let evt = MonitorFpsEvent { fps };
                                emit_to_visible_monitor_windows(&bridge_handle, &evt);
                                let incidents = runtime.cached_monitor_incidents();
                                let incidents_evt = MonitorIncidentsEvent { incidents };
                                emit_to_main_if_visible(&bridge_handle, &incidents_evt);
                                if let Ok(entries) = runtime.list_audit_entries(100) {
                                    let _ = AuditLogSnapshotEvent { entries }
                                        .emit_to(&bridge_handle, WindowLabel::Main.as_str());
                                }
                            }
                            sync_tray_state(&bridge_handle);
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                    }
                }
            });

            let hotkey_status = register_initial_hotkey(&handle, &initial_shortcut);
            if let Some(runtime) = handle.try_state::<AppRuntime>() {
                runtime.set_hotkey_status(hotkey_status);
            }

            apply_main_window_theme(&handle, initial_theme);
            if start_minimized {
                hide_main_webview_if_hidden(&handle);
            } else {
                show_and_focus_main(&handle);
            }
            sync_monitor_visibility(&handle);

            Ok(())
        })
        .build(tauri::generate_context!())?;

    app.run(|app_handle, event| {
        if let RunEvent::ExitRequested { .. } | RunEvent::Exit = event
            && let Some(runtime) = app_handle.try_state::<AppRuntime>()
        {
            runtime.shutdown();
        }
    });

    Ok(())
}
