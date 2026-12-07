use serde::{Deserialize, Serialize};
use specta::Type;
use tauri_specta::Event;

use crate::core::audit::AuditEntry;
use crate::core::module::{ModuleHealth, ModuleId};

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
