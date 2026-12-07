use std::path::Path;

use specta_typescript::Typescript;
use tauri_specta::{Builder, ErrorHandlingMode, collect_commands, collect_events};

pub mod commands;
pub mod events;

pub fn build_specta_builder() -> Builder<tauri::Wry> {
    Builder::<tauri::Wry>::new()
        .error_handling(ErrorHandlingMode::Result)
        .commands(collect_commands![
            commands::get_app_bootstrap,
            commands::set_module_enabled,
            commands::update_shell_settings,
            commands::list_audit_entries,
            commands::toggle_window,
            commands::navigate_main_view,
            commands::update_palette_shortcut,
            commands::get_power_state,
            commands::start_keep_awake,
            commands::stop_keep_awake,
            commands::switch_power_plan,
            commands::update_smart_idle,
            commands::cancel_smart_idle_countdown,
            commands::run_smart_idle_dry_run,
            commands::get_processes_snapshot,
            commands::find_port_bindings,
            commands::terminate_process,
            commands::set_process_priority,
            commands::reveal_process_folder,
            commands::scan_hygiene_caches,
            commands::clean_hygiene_caches,
            commands::update_hygiene_config,
            commands::list_startup_entries,
            commands::set_startup_entry_enabled,
        ])
        .events(collect_events![
            events::ModuleHealthEvent,
            events::AuditLogUpdatedEvent,
            events::ConfigUpdatedEvent,
            events::PowerStateEvent,
            events::PaletteOpenedEvent,
            events::MainNavigateEvent,
        ])
}

pub fn export_bindings(path: &Path) -> Result<(), Box<dyn std::error::Error>> {
    build_specta_builder().export(Typescript::default(), path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use tempfile::TempDir;

    use super::*;

    fn normalize_lf(input: &str) -> String {
        input.replace("\r\n", "\n")
    }

    #[test]
    fn ts_bindings_are_up_to_date() {
        let dir = TempDir::new().unwrap();
        let generated_path = dir.path().join("bindings.ts");
        export_bindings(&generated_path).unwrap();
        let generated = normalize_lf(&fs::read_to_string(&generated_path).unwrap());

        let target = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("src")
            .join("shared")
            .join("ipc")
            .join("bindings.ts");

        if std::env::var("CALIBER_UPDATE_BINDINGS").as_deref() == Ok("1") {
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent).unwrap();
            }
            fs::write(&target, &generated).unwrap();
        }

        assert!(
            target.exists(),
            "Generated bindings file missing at {}. Run CALIBER_UPDATE_BINDINGS=1 cargo test ts_bindings_are_up_to_date",
            target.display()
        );

        let committed = normalize_lf(&fs::read_to_string(&target).unwrap());
        assert_eq!(
            committed, generated,
            "src/shared/ipc/bindings.ts is out of sync with Rust IPC contracts. Regenerate with CALIBER_UPDATE_BINDINGS=1 cargo test ts_bindings_are_up_to_date"
        );
    }
}
