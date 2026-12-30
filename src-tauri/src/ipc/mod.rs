use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use specta_typescript::Typescript;
use tauri_specta::{Builder, ErrorHandlingMode, collect_commands, collect_events};

pub mod commands;
pub mod events;

static BINDINGS_EXPORT_SEQ: AtomicU64 = AtomicU64::new(0);

struct TempFileGuard {
    path: PathBuf,
}

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

fn normalize_lf(input: &str) -> String {
    input.replace("\r\n", "\n")
}

pub fn build_specta_builder() -> Builder<tauri::Wry> {
    Builder::<tauri::Wry>::new()
        .disable_serde_phases()
        .error_handling(ErrorHandlingMode::Result)
        .commands(collect_commands![
            commands::get_app_bootstrap,
            commands::set_module_enabled,
            commands::update_shell_settings,
            commands::get_launch_at_sign_in,
            commands::set_launch_at_sign_in,
            commands::list_audit_entries,
            commands::undo_audit_entry,
            commands::get_session_state,
            commands::start_session_mode,
            commands::end_session_mode,
            commands::dismiss_recovered_session,
            commands::update_session_profiles,
            commands::toggle_window,
            commands::hide_window,
            commands::get_mini_overlay_state,
            commands::set_mini_click_through,
            commands::quit_app,
            commands::get_window_visibility,
            commands::navigate_main_view,
            commands::update_palette_shortcut,
            commands::get_power_state,
            commands::get_power_telemetry,
            commands::start_keep_awake,
            commands::set_keep_awake_display,
            commands::stop_keep_awake,
            commands::switch_power_plan,
            commands::update_smart_idle,
            commands::cancel_smart_idle_countdown,
            commands::run_smart_idle_dry_run,
            commands::get_processes_snapshot,
            commands::find_port_bindings,
            commands::terminate_process,
            commands::close_process,
            commands::is_process_running,
            commands::set_process_priority,
            commands::reveal_process_folder,
            commands::get_process_icons,
            commands::set_process_tamed,
            commands::tame_processes_by_name,
            commands::inspect_file_locks,
            commands::pick_lock_target_path,
            commands::get_hygiene_storage_overview,
            commands::get_hygiene_project_root_suggestions,
            commands::scan_hygiene_caches,
            commands::cancel_hygiene_scan,
            commands::analyze_hygiene_folder,
            commands::list_hygiene_folder,
            commands::close_hygiene_folder_analysis,
            commands::clean_hygiene_caches,
            commands::reveal_hygiene_path,
            commands::open_recycle_bin,
            commands::update_hygiene_config,
            commands::list_startup_entries,
            commands::set_startup_entry_enabled,
            commands::get_startup_boot_tax,
            commands::open_windows_startup_settings,
            commands::get_monitor_snapshot,
            commands::get_monitor_top_consumers,
            commands::update_monitor_config,
            commands::set_fps_tracking,
            commands::resume_fps_tracking,
            commands::clear_monitor_incidents,
            commands::render_monitor_incidents_report,
            commands::save_monitor_incidents_report,
            commands::get_self_diagnostics,
            commands::get_calibration_snapshot,
            commands::set_calibration_dismissed,
            commands::pick_hygiene_project_root,
            commands::pick_hygiene_space_folder,
            commands::check_for_updates,
            commands::open_release_page,
            commands::download_and_install_update,
            commands::cancel_update_download,
        ])
        .events(collect_events![
            events::ModuleHealthEvent,
            events::AuditLogUpdatedEvent,
            events::AuditLogSnapshotEvent,
            events::WindowVisibilityEvent,
            events::ConfigUpdatedEvent,
            events::PowerStateEvent,
            events::HotkeyStatusUpdatedEvent,
            events::PaletteOpenedEvent,
            events::MiniOverlayStateEvent,
            events::MainNavigateEvent,
            events::MonitorTelemetryEvent,
            events::MonitorFpsEvent,
            events::MonitorIncidentsEvent,
            events::SessionStateEvent,
            events::TrayActionErrorEvent,
            events::UpdateDownloadProgressEvent,
            events::HygieneScanProgressEvent,
        ])
}

/// Exports TypeScript bindings to a unique RAII-guarded temp file in `std::env::temp_dir()`,
/// normalizes CRLF -> LF, and writes `path` only when the disk contents differ.
///
/// Returns `Ok(true)` if `path` was written, or `Ok(false)` if it was already up to date.
pub fn export_bindings_if_changed(
    builder: &Builder<tauri::Wry>,
    path: &Path,
) -> Result<bool, Box<dyn std::error::Error>> {
    let seq = BINDINGS_EXPORT_SEQ.fetch_add(1, Ordering::Relaxed);
    let temp_path =
        std::env::temp_dir().join(format!("caliber-bindings-{}-{seq}.ts", std::process::id()));
    let _temp_guard = TempFileGuard {
        path: temp_path.clone(),
    };

    builder.export(Typescript::default(), &temp_path)?;
    let generated = normalize_lf(&fs::read_to_string(&temp_path)?);

    let unchanged = match fs::read_to_string(path) {
        Ok(existing) => normalize_lf(&existing) == generated,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => false,
        Err(err) => return Err(err.into()),
    };

    if unchanged {
        return Ok(false);
    }

    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, generated)?;
    Ok(true)
}

pub fn export_bindings(path: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let builder = build_specta_builder();
    let _ = export_bindings_if_changed(&builder, path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use tempfile::TempDir;

    use super::*;

    #[test]
    fn exported_bindings_contain_no_serde_phase_suffixes_and_include_hide_window() {
        let dir = TempDir::new().unwrap();
        let generated_path = dir.path().join("bindings.ts");
        export_bindings(&generated_path).unwrap();
        let generated = normalize_lf(&fs::read_to_string(&generated_path).unwrap());

        assert!(
            !generated.contains("_Serialize"),
            "Generated bindings should not contain _Serialize phase suffix"
        );
        assert!(
            !generated.contains("_Deserialize"),
            "Generated bindings should not contain _Deserialize phase suffix"
        );
        assert!(
            generated.contains("hideWindow"),
            "Generated bindings must include hideWindow command"
        );
        assert!(
            generated.contains("MainSection"),
            "Generated bindings must include MainSection type"
        );
        assert!(
            generated.contains("hotkeyStatusUpdatedEvent"),
            "Generated bindings must include hotkeyStatusUpdatedEvent"
        );
        assert!(
            generated.contains("setProcessTamed"),
            "Generated bindings must include setProcessTamed command"
        );
        assert!(
            generated.contains("tameProcessesByName"),
            "Generated bindings must include tameProcessesByName command"
        );
        assert!(
            generated.contains("inspectFileLocks"),
            "Generated bindings must include inspectFileLocks command"
        );
        assert!(
            generated.contains("pickLockTargetPath"),
            "Generated bindings must include pickLockTargetPath command"
        );
        assert!(
            generated.contains("FileLockReport"),
            "Generated bindings must include FileLockReport type"
        );
        assert!(
            generated.contains("TameResult"),
            "Generated bindings must include TameResult type"
        );
        assert!(
            generated.contains("clearMonitorIncidents"),
            "Generated bindings must include clearMonitorIncidents command"
        );
        assert!(
            generated.contains("renderMonitorIncidentsReport"),
            "Generated bindings must include renderMonitorIncidentsReport command"
        );
        assert!(
            generated.contains("saveMonitorIncidentsReport"),
            "Generated bindings must include saveMonitorIncidentsReport command"
        );
        assert!(
            generated.contains("monitorIncidentsEvent"),
            "Generated bindings must include monitorIncidentsEvent"
        );
        assert!(
            generated.contains("CommitMemoryTelemetry"),
            "Generated bindings must include CommitMemoryTelemetry type"
        );
        assert!(
            generated.contains("FlightIncident"),
            "Generated bindings must include FlightIncident type"
        );
        assert!(
            generated.contains("getPowerTelemetry"),
            "Generated bindings must include getPowerTelemetry command"
        );
        assert!(
            generated.contains("PowerTelemetry"),
            "Generated bindings must include PowerTelemetry type"
        );
        assert!(
            generated.contains("BatteryTelemetry"),
            "Generated bindings must include BatteryTelemetry type"
        );
        assert!(
            generated.contains("SleepLockStatus"),
            "Generated bindings must include SleepLockStatus type"
        );
        assert!(
            generated.contains("getStartupBootTax"),
            "Generated bindings must include getStartupBootTax command"
        );
        assert!(
            generated.contains("openWindowsStartupSettings"),
            "Generated bindings must include openWindowsStartupSettings command"
        );
        assert!(
            generated.contains("StartupBootTaxSnapshot"),
            "Generated bindings must include StartupBootTaxSnapshot type"
        );
        assert!(
            generated.contains("StartupEntryFootprint"),
            "Generated bindings must include StartupEntryFootprint type"
        );
        assert!(
            generated.contains("StartupRootFootprint"),
            "Generated bindings must include StartupRootFootprint type"
        );
        assert!(
            generated.contains("StartupReadOnlyKind"),
            "Generated bindings must include StartupReadOnlyKind type"
        );
        assert!(
            generated.contains("undoAuditEntry"),
            "Generated bindings must include undoAuditEntry command"
        );
        assert!(
            generated.contains("UndoAction"),
            "Generated bindings must include UndoAction type"
        );
        assert!(
            generated.contains("UndoAuditResult"),
            "Generated bindings must include UndoAuditResult type"
        );
        assert!(
            generated.contains("PinnedProcessTarget"),
            "Generated bindings must include PinnedProcessTarget type"
        );
        assert!(
            generated.contains("getSessionState"),
            "Generated bindings must include getSessionState command"
        );
        assert!(
            generated.contains("startSessionMode"),
            "Generated bindings must include startSessionMode command"
        );
        assert!(
            generated.contains("endSessionMode"),
            "Generated bindings must include endSessionMode command"
        );
        assert!(
            generated.contains("dismissRecoveredSession"),
            "Generated bindings must include dismissRecoveredSession command"
        );
        assert!(
            generated.contains("updateSessionProfiles"),
            "Generated bindings must include updateSessionProfiles command"
        );
        assert!(
            generated.contains("sessionStateEvent"),
            "Generated bindings must include sessionStateEvent"
        );
        assert!(
            generated.contains("SessionTransitionResult"),
            "Generated bindings must include SessionTransitionResult type"
        );
        assert!(
            generated.contains("SessionProfilesConfig"),
            "Generated bindings must include SessionProfilesConfig type"
        );
        assert!(
            generated.contains("getCalibrationSnapshot"),
            "Generated bindings must include getCalibrationSnapshot command"
        );
        assert!(
            generated.contains("setCalibrationDismissed"),
            "Generated bindings must include setCalibrationDismissed command"
        );
        assert!(
            generated.contains("pickHygieneProjectRoot"),
            "Generated bindings must include pickHygieneProjectRoot command"
        );
        assert!(
            generated.contains("CalibrationSnapshot"),
            "Generated bindings must include CalibrationSnapshot type"
        );
        assert!(
            generated.contains("CalibrationConfig"),
            "Generated bindings must include CalibrationConfig type"
        );
        assert!(
            generated.contains("SharedMemoryProbeState"),
            "Generated bindings must include SharedMemoryProbeState type"
        );
        assert!(
            generated.contains("\"calibration\""),
            "Generated bindings must include calibration MainSection variant"
        );
        assert!(
            generated.contains("quitApp"),
            "Generated bindings must include quitApp command"
        );
        assert!(
            generated.contains("trayActionErrorEvent"),
            "Generated bindings must include trayActionErrorEvent"
        );
        assert!(
            generated.contains("checkForUpdates"),
            "Generated bindings must include checkForUpdates command"
        );
        assert!(
            generated.contains("openReleasePage"),
            "Generated bindings must include openReleasePage command"
        );
        assert!(
            generated.contains("UpdateCheckResult"),
            "Generated bindings must include UpdateCheckResult type"
        );
        assert!(
            generated.contains("UpdateCheckStatus"),
            "Generated bindings must include UpdateCheckStatus type"
        );
        assert!(
            generated.contains("downloadAndInstallUpdate"),
            "Generated bindings must include downloadAndInstallUpdate command"
        );
        assert!(
            generated.contains("cancelUpdateDownload"),
            "Generated bindings must include cancelUpdateDownload command"
        );
        assert!(
            generated.contains("updateDownloadProgressEvent"),
            "Generated bindings must include updateDownloadProgressEvent"
        );
        assert!(
            generated.contains("UpdateInstallOutcome"),
            "Generated bindings must include UpdateInstallOutcome type"
        );
        assert!(
            generated.contains("UpdateInstallStage"),
            "Generated bindings must include UpdateInstallStage type"
        );
        assert!(
            generated.contains("UpdateProgress"),
            "Generated bindings must include UpdateProgress type"
        );
    }

    #[test]
    fn export_bindings_if_changed_normalizes_lf_and_skips_redundant_writes() {
        let dir = TempDir::new().unwrap();
        let target = dir.path().join("bindings.ts");
        let builder = build_specta_builder();

        // First call creates the file with LF endings.
        assert!(export_bindings_if_changed(&builder, &target).unwrap());
        let written = fs::read_to_string(&target).unwrap();
        assert!(!written.contains("\r\n"), "Exported bindings must use LF");

        // Second call sees identical content and skips writing.
        assert!(!export_bindings_if_changed(&builder, &target).unwrap());

        // CRLF variant on disk is treated as unchanged (avoids Windows autocrlf churn).
        let crlf_content = written.replace('\n', "\r\n");
        fs::write(&target, crlf_content).unwrap();
        assert!(!export_bindings_if_changed(&builder, &target).unwrap());

        // Modified content triggers a rewrite back to normalized LF.
        fs::write(&target, "// stale bindings\n").unwrap();
        assert!(export_bindings_if_changed(&builder, &target).unwrap());
        let rewritten = fs::read_to_string(&target).unwrap();
        assert_eq!(rewritten, written);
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

    fn parse_major_minor(spec: &str) -> (u64, u64) {
        let trimmed = spec.trim().trim_start_matches(['~', '^', '=']);
        let mut parts = trimmed.split('.');
        let major = parts
            .next()
            .and_then(|part| part.parse::<u64>().ok())
            .expect("valid semver major component");
        let minor = parts
            .next()
            .and_then(|part| part.parse::<u64>().ok())
            .expect("valid semver minor component");
        (major, minor)
    }

    fn locked_crate_version(lockfile: &str, crate_name: &str) -> Option<String> {
        let target_name = format!("name = \"{crate_name}\"");
        let mut lines = lockfile.lines();
        while let Some(line) = lines.next() {
            if line.trim() == target_name {
                let version_line = lines.next()?.trim();
                return version_line
                    .strip_prefix("version = \"")
                    .and_then(|rest| rest.strip_suffix('"'))
                    .map(str::to_string);
            }
        }
        None
    }

    #[test]
    fn tauri_js_and_rust_minor_versions_match() {
        let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let package_json_raw = fs::read_to_string(manifest_dir.join("..").join("package.json"))
            .expect("read root package.json");
        let package_json: serde_json::Value =
            serde_json::from_str(&package_json_raw).expect("parse root package.json");

        let api_spec = package_json["dependencies"]["@tauri-apps/api"]
            .as_str()
            .expect("@tauri-apps/api in dependencies");
        let cli_spec = package_json["devDependencies"]["@tauri-apps/cli"]
            .as_str()
            .expect("@tauri-apps/cli in devDependencies");

        let lockfile =
            fs::read_to_string(manifest_dir.join("Cargo.lock")).expect("read src-tauri/Cargo.lock");
        let rust_tauri =
            locked_crate_version(&lockfile, "tauri").expect("tauri crate in src-tauri/Cargo.lock");

        let rust_mm = parse_major_minor(&rust_tauri);
        assert_eq!(
            rust_mm,
            parse_major_minor(api_spec),
            "Rust tauri ({rust_tauri}) and @tauri-apps/api ({api_spec}) must stay on the same major.minor release"
        );
        assert_eq!(
            rust_mm,
            parse_major_minor(cli_spec),
            "Rust tauri ({rust_tauri}) and @tauri-apps/cli ({cli_spec}) must stay on the same major.minor release"
        );
    }
}
