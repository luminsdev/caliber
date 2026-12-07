use tauri::{Manager, RunEvent};
use tauri_specta::Event;

pub mod core;
pub mod ipc;
pub mod modules;
pub mod runtime;

use crate::core::event_bus::CoreEvent;
use crate::core::platform::caliber_data_dir;
use crate::ipc::events::{AuditLogUpdatedEvent, ModuleHealthEvent};
use crate::runtime::logging::init_logging;
use crate::runtime::state::AppRuntime;
use crate::runtime::tray::setup_tray;
use crate::runtime::windows::{WindowLabel, attach_window_handlers, show_and_focus_main};

pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    let data_dir = caliber_data_dir()?;
    let _log_guard = init_logging(&data_dir);
    let app_runtime = AppRuntime::initialize(&data_dir)?;
    let event_bus = app_runtime.event_bus();
    let start_minimized = app_runtime.should_start_minimized();

    let specta_builder = ipc::build_specta_builder();

    #[cfg(debug_assertions)]
    {
        let bindings_path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("src")
            .join("shared")
            .join("ipc")
            .join("bindings.ts");
        if let Err(err) = ipc::export_bindings(&bindings_path) {
            tracing::warn!(error = %err, "Failed to export TypeScript bindings in debug mode");
        }
    }

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(
            |app_handle, _argv, _cwd| {
                show_and_focus_main(app_handle);
            },
        ))
        .manage(app_runtime)
        .invoke_handler(specta_builder.invoke_handler())
        .setup(move |app| {
            let handle = app.handle().clone();
            specta_builder.mount_events(app);
            attach_window_handlers(&handle);
            setup_tray(&handle)?;

            if start_minimized
                && let Some(main_window) = handle.get_webview_window(WindowLabel::Main.as_str())
            {
                let _ = main_window.hide();
            }

            let mut rx = event_bus.subscribe();
            let bridge_handle = handle.clone();
            tauri::async_runtime::spawn(async move {
                loop {
                    match rx.recv().await {
                        Ok(CoreEvent::ModuleHealthChanged { module, health }) => {
                            let evt = ModuleHealthEvent { module, health };
                            let _ = evt.emit(&bridge_handle);
                        }
                        Ok(CoreEvent::AuditEntryRecorded { entry }) => {
                            let evt = AuditLogUpdatedEvent { entry };
                            let _ = evt.emit(&bridge_handle);
                        }
                        Ok(CoreEvent::ConfigUpdated) => {}
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(skipped)) => {
                            tracing::warn!(skipped, "Frontend event bridge lagged behind EventBus");
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                    }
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
