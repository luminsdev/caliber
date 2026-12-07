use tauri::State;

use crate::core::audit::AuditEntry;
use crate::core::config::{AppConfig, ThemeMode};
use crate::core::error::AppError;
use crate::core::module::{ModuleId, ModuleStatus};
use crate::runtime::state::{AppBootstrap, AppRuntime};
use crate::runtime::windows::{WindowLabel, toggle_window as runtime_toggle_window};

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
pub fn toggle_window(label: WindowLabel, app: tauri::AppHandle) -> Result<bool, AppError> {
    runtime_toggle_window(&app, label)
}
