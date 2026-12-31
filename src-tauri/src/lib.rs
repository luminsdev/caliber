use std::path::Path;

use tauri::plugin::TauriPlugin;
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
use crate::runtime::hotkeys::{is_mini_click_through_hotkey, register_initial_hotkey};
use crate::runtime::logging::init_logging;
use crate::runtime::sign_in::is_background_launch;
use crate::runtime::startup_error::{describe_app_error, report_startup_error};
use crate::runtime::state::AppRuntime;
use crate::runtime::tray::{setup_tray, sync_tray_state};
use crate::runtime::windows::{
    MAIN_MISSED_ALL, MAIN_MISSED_AUDIT, MAIN_MISSED_BOOTSTRAP, MAIN_MISSED_INCIDENTS,
    MAIN_MISSED_POWER, WindowLabel, apply_main_window_theme, attach_window_handlers,
    hide_main_webview_if_hidden, is_window_actively_visible, mark_main_missed_events,
    show_and_focus_main, sync_monitor_visibility, toggle_mini_click_through, toggle_window,
};

const ALL_WINDOWS: [WindowLabel; 3] = [WindowLabel::Main, WindowLabel::Mini, WindowLabel::Palette];
const MONITOR_WINDOWS: [WindowLabel; 2] = [WindowLabel::Main, WindowLabel::Mini];
const HOTKEY_WINDOWS: [WindowLabel; 2] = [WindowLabel::Main, WindowLabel::Palette];
const MAIN_ONLY: [WindowLabel; 1] = [WindowLabel::Main];

fn emit_to_visible_windows<E: Event + serde::Serialize + Clone>(
    app: &tauri::AppHandle,
    targets: &[WindowLabel],
    event: &E,
    main_missed_bit: u8,
) {
    for &label in targets {
        if is_window_actively_visible(app, label) {
            let _ = event.emit_to(app, label.as_str());
        } else if label == WindowLabel::Main {
            mark_main_missed_events(main_missed_bit);
            // Re-check visibility after marking so an event arriving concurrently with a
            // hidden -> visible restore can never be lost if `take_main_missed_events` ran first.
            if is_window_actively_visible(app, WindowLabel::Main) {
                let _ = event.emit_to(app, WindowLabel::Main.as_str());
            }
        }
    }
}

fn collect_visible_targets(
    app: &tauri::AppHandle,
    targets: &[WindowLabel],
    main_missed_bit: u8,
) -> Vec<WindowLabel> {
    let mut visible = Vec::with_capacity(targets.len());
    for &label in targets {
        if is_window_actively_visible(app, label) {
            visible.push(label);
        } else if label == WindowLabel::Main {
            mark_main_missed_events(main_missed_bit);
            if is_window_actively_visible(app, WindowLabel::Main) {
                visible.push(WindowLabel::Main);
            }
        }
    }
    visible
}

fn emit_to_labels<E: Event + serde::Serialize + Clone>(
    app: &tauri::AppHandle,
    labels: &[WindowLabel],
    event: &E,
) {
    for &label in labels {
        let _ = event.emit_to(app, label.as_str());
    }
}

pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    let data_dir = caliber_data_dir().inspect_err(|err| report_startup_error(err, None))?;
    let _log_guard = init_logging(&data_dir);

    let result = run_with_logging(&data_dir);
    if let Err(ref err) = result {
        tracing::error!(error = %err, "Caliber exited with a fatal startup error");
        report_startup_error(err.as_ref(), Some(&data_dir));
    }
    result
}

/// Starts [`AppRuntime`] as a plugin. Tauri sets plugins up in order and before any window, so
/// a second launch ends in the single-instance plugin before it reads the settings or starts a
/// module.
fn runtime_plugin(data_dir: &Path) -> TauriPlugin<tauri::Wry> {
    let data_dir = data_dir.to_path_buf();
    tauri::plugin::Builder::new("caliber-runtime")
        .setup(move |app, _api| {
            let runtime =
                AppRuntime::initialize(&data_dir).map_err(|err| describe_app_error(&err))?;
            app.manage(runtime);
            Ok(())
        })
        .build()
}

fn run_with_logging(data_dir: &Path) -> Result<(), Box<dyn std::error::Error>> {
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
            |app_handle, argv, _cwd| {
                // At sign-in Windows may start Caliber after the user already did.
                if !is_background_launch(argv) {
                    show_and_focus_main(app_handle);
                }
            },
        ))
        .plugin(runtime_plugin(data_dir))
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app_handle, shortcut, event| {
                    if event.state == ShortcutState::Pressed {
                        let handle = app_handle.clone();
                        if is_mini_click_through_hotkey(shortcut) {
                            tauri::async_runtime::spawn_blocking(move || {
                                if let Err(err) = toggle_mini_click_through(&handle) {
                                    tracing::warn!(
                                        error = %err,
                                        "Failed to toggle Mini Mode click-through from global hotkey"
                                    );
                                }
                            });
                            return;
                        }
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
        .invoke_handler(specta_builder.invoke_handler())
        .setup(move |app| {
            let handle = app.handle().clone();
            specta_builder.mount_events(app);
            attach_window_handlers(&handle);
            setup_tray(&handle)?;

            let runtime = app.state::<AppRuntime>();
            let start_in_tray =
                runtime.should_start_minimized() || is_background_launch(std::env::args_os());
            let initial_theme = runtime.current_theme();
            let initial_shortcut = runtime.palette_shortcut();
            runtime
                .monitor()
                .set_resource_dir(app.path().resource_dir().ok());

            let mut rx = runtime.event_bus().subscribe();
            let bridge_handle = handle.clone();
            tauri::async_runtime::spawn(async move {
                loop {
                    match rx.recv().await {
                        Ok(CoreEvent::ModuleHealthChanged { module, health }) => {
                            let evt = ModuleHealthEvent { module, health };
                            emit_to_visible_windows(
                                &bridge_handle,
                                &ALL_WINDOWS,
                                &evt,
                                MAIN_MISSED_BOOTSTRAP,
                            );
                            if module == ModuleId::Power {
                                sync_tray_state(&bridge_handle);
                            }
                        }
                        Ok(CoreEvent::AuditEntryRecorded { entry }) => {
                            let evt = AuditLogUpdatedEvent { entry: *entry };
                            emit_to_visible_windows(
                                &bridge_handle,
                                &MAIN_ONLY,
                                &evt,
                                MAIN_MISSED_AUDIT,
                            );
                        }
                        Ok(CoreEvent::ConfigUpdated { config }) => {
                            apply_main_window_theme(&bridge_handle, config.theme);
                            let evt = ConfigUpdatedEvent { config: *config };
                            emit_to_visible_windows(
                                &bridge_handle,
                                &ALL_WINDOWS,
                                &evt,
                                MAIN_MISSED_BOOTSTRAP,
                            );
                            sync_tray_state(&bridge_handle);
                        }
                        Ok(CoreEvent::PowerStateChanged) => {
                            let visible = collect_visible_targets(
                                &bridge_handle,
                                &ALL_WINDOWS,
                                MAIN_MISSED_POWER,
                            );
                            if !visible.is_empty()
                                && let Some(runtime) = bridge_handle.try_state::<AppRuntime>()
                                && let Some(snapshot) = runtime.cached_power_snapshot()
                            {
                                let evt = PowerStateEvent { snapshot };
                                emit_to_labels(&bridge_handle, &visible, &evt);
                            }
                            sync_tray_state(&bridge_handle);
                        }
                        Ok(CoreEvent::MonitorTelemetryUpdated) => {
                            let visible =
                                collect_visible_targets(&bridge_handle, &MONITOR_WINDOWS, 0);
                            if !visible.is_empty()
                                && let Some(runtime) = bridge_handle.try_state::<AppRuntime>()
                                && let Some(tick) = runtime.cached_monitor_tick()
                            {
                                let evt = MonitorTelemetryEvent { tick };
                                emit_to_labels(&bridge_handle, &visible, &evt);
                            }
                        }
                        Ok(CoreEvent::MonitorFpsUpdated) => {
                            let visible =
                                collect_visible_targets(&bridge_handle, &MONITOR_WINDOWS, 0);
                            if !visible.is_empty()
                                && let Some(runtime) = bridge_handle.try_state::<AppRuntime>()
                            {
                                let fps = runtime.cached_monitor_fps();
                                let evt = MonitorFpsEvent { fps };
                                emit_to_labels(&bridge_handle, &visible, &evt);
                            }
                        }
                        Ok(CoreEvent::MonitorIncidentsUpdated) => {
                            let visible = collect_visible_targets(
                                &bridge_handle,
                                &MAIN_ONLY,
                                MAIN_MISSED_INCIDENTS,
                            );
                            if !visible.is_empty()
                                && let Some(runtime) = bridge_handle.try_state::<AppRuntime>()
                            {
                                let incidents = runtime.cached_monitor_incidents();
                                let evt = MonitorIncidentsEvent { incidents };
                                emit_to_labels(&bridge_handle, &visible, &evt);
                            }
                        }
                        Ok(CoreEvent::HotkeyStatusChanged { status }) => {
                            let evt = HotkeyStatusUpdatedEvent { status };
                            emit_to_visible_windows(
                                &bridge_handle,
                                &HOTKEY_WINDOWS,
                                &evt,
                                MAIN_MISSED_BOOTSTRAP,
                            );
                        }
                        Ok(CoreEvent::SessionStateChanged) => {
                            let visible = collect_visible_targets(
                                &bridge_handle,
                                &ALL_WINDOWS,
                                MAIN_MISSED_BOOTSTRAP,
                            );
                            if !visible.is_empty()
                                && let Some(runtime) = bridge_handle.try_state::<AppRuntime>()
                            {
                                let evt = SessionStateEvent {
                                    session: runtime.session_state(),
                                };
                                emit_to_labels(&bridge_handle, &visible, &evt);
                            }
                            sync_tray_state(&bridge_handle);
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(skipped)) => {
                            tracing::warn!(
                                skipped,
                                "Frontend event bridge lagged behind EventBus; resyncing snapshots"
                            );
                            let visible_all = collect_visible_targets(
                                &bridge_handle,
                                &ALL_WINDOWS,
                                MAIN_MISSED_ALL,
                            );
                            if !visible_all.is_empty()
                                && let Some(runtime) = bridge_handle.try_state::<AppRuntime>()
                            {
                                let visible_monitor: Vec<WindowLabel> = visible_all
                                    .iter()
                                    .copied()
                                    .filter(|l| matches!(l, WindowLabel::Main | WindowLabel::Mini))
                                    .collect();
                                let visible_hotkey: Vec<WindowLabel> = visible_all
                                    .iter()
                                    .copied()
                                    .filter(|l| {
                                        matches!(l, WindowLabel::Main | WindowLabel::Palette)
                                    })
                                    .collect();
                                let main_visible = visible_all.contains(&WindowLabel::Main);

                                if let Ok(snapshot) = runtime.bootstrap() {
                                    emit_to_labels(
                                        &bridge_handle,
                                        &visible_all,
                                        &ConfigUpdatedEvent {
                                            config: snapshot.config,
                                        },
                                    );
                                    if !visible_hotkey.is_empty() {
                                        emit_to_labels(
                                            &bridge_handle,
                                            &visible_hotkey,
                                            &HotkeyStatusUpdatedEvent {
                                                status: snapshot.hotkey_status,
                                            },
                                        );
                                    }
                                    emit_to_labels(
                                        &bridge_handle,
                                        &visible_all,
                                        &SessionStateEvent {
                                            session: snapshot.session,
                                        },
                                    );
                                    for status in snapshot.modules {
                                        emit_to_labels(
                                            &bridge_handle,
                                            &visible_all,
                                            &ModuleHealthEvent {
                                                module: status.id,
                                                health: status.health,
                                            },
                                        );
                                    }
                                }
                                if let Some(power_snapshot) = runtime.cached_power_snapshot() {
                                    emit_to_labels(
                                        &bridge_handle,
                                        &visible_all,
                                        &PowerStateEvent {
                                            snapshot: power_snapshot,
                                        },
                                    );
                                }
                                if !visible_monitor.is_empty() {
                                    if let Some(tick) = runtime.cached_monitor_tick() {
                                        emit_to_labels(
                                            &bridge_handle,
                                            &visible_monitor,
                                            &MonitorTelemetryEvent { tick },
                                        );
                                    }
                                    let fps = runtime.cached_monitor_fps();
                                    emit_to_labels(
                                        &bridge_handle,
                                        &visible_monitor,
                                        &MonitorFpsEvent { fps },
                                    );
                                }
                                if main_visible {
                                    let incidents = runtime.cached_monitor_incidents();
                                    let _ = MonitorIncidentsEvent { incidents }
                                        .emit_to(&bridge_handle, WindowLabel::Main.as_str());
                                    if let Ok(entries) = runtime.list_audit_entries(100) {
                                        let _ = AuditLogSnapshotEvent { entries }
                                            .emit_to(&bridge_handle, WindowLabel::Main.as_str());
                                    }
                                }
                            }
                            sync_tray_state(&bridge_handle);
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                    }
                }
            });

            let hotkey_status = register_initial_hotkey(&handle, &initial_shortcut);
            runtime.set_hotkey_status(hotkey_status);

            apply_main_window_theme(&handle, initial_theme);
            if start_in_tray {
                hide_main_webview_if_hidden(&handle);
            } else {
                show_and_focus_main(&handle);
            }
            sync_monitor_visibility(&handle);
            let gate = runtime.update_install_gate();
            tauri::async_runtime::spawn(async move {
                if let Ok(_permit) = gate.try_acquire_owned() {
                    let _ = tauri::async_runtime::spawn_blocking(
                        crate::core::updates::cleanup_stale_update_cache,
                    )
                    .await;
                }
            });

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
