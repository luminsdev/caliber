use serde::{Deserialize, Serialize};
use specta::Type;
use tauri_specta::Event;

use crate::core::audit::AuditEntry;
use crate::core::config::AppConfig;
use crate::core::module::{ModuleHealth, ModuleId};
use crate::modules::power::types::PowerSnapshot;

#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct ModuleHealthEvent {
    pub module: ModuleId,
    pub health: ModuleHealth,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct AuditLogUpdatedEvent {
    pub entry: AuditEntry,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct ConfigUpdatedEvent {
    pub config: AppConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct PowerStateEvent {
    pub snapshot: PowerSnapshot,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct PaletteOpenedEvent {
    pub opened_at_ms: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct MainNavigateEvent {
    pub section: String,
    pub query: Option<String>,
}
