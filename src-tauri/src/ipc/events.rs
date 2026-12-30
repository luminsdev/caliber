use serde::{Deserialize, Serialize};
use specta::Type;
use tauri_specta::Event;

use crate::core::audit::AuditEntry;
use crate::core::config::AppConfig;
use crate::core::event_bus::HotkeyStatus;
use crate::core::module::{ModuleHealth, ModuleId};
use crate::core::updates::UpdateProgress;
use crate::modules::hygiene::types::HygieneScanProgress;
use crate::modules::monitor::types::{FlightIncident, FpsSnapshot, MonitorTelemetryTick};
use crate::modules::power::types::PowerSnapshot;
use crate::runtime::session::SessionState;
use crate::runtime::windows::{MainSection, MiniOverlayState};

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
pub struct AuditLogSnapshotEvent {
    pub entries: Vec<AuditEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct WindowVisibilityEvent {
    pub visible: bool,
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
pub struct HotkeyStatusUpdatedEvent {
    pub status: HotkeyStatus,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct MiniOverlayStateEvent {
    pub state: MiniOverlayState,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct PaletteOpenedEvent {
    pub seq: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct MainNavigateEvent {
    pub section: MainSection,
    pub query: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct MonitorTelemetryEvent {
    pub tick: MonitorTelemetryTick,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct MonitorFpsEvent {
    pub fps: FpsSnapshot,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct MonitorIncidentsEvent {
    pub incidents: Vec<FlightIncident>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct SessionStateEvent {
    pub session: SessionState,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct TrayActionErrorEvent {
    pub error: crate::core::error::AppError,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct UpdateDownloadProgressEvent {
    pub progress: UpdateProgress,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct HygieneScanProgressEvent {
    pub progress: HygieneScanProgress,
}
