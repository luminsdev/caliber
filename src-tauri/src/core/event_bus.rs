use serde::{Deserialize, Serialize};
use specta::Type;
use tokio::sync::broadcast;

use crate::core::audit::AuditEntry;
use crate::core::config::AppConfig;
use crate::core::module::{ModuleHealth, ModuleId};

pub const DEFAULT_EVENT_BUS_CAPACITY: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum HotkeyStatus {
    Registered { shortcut: String },
    Conflict { shortcut: String, reason: String },
    Disabled,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CoreEvent {
    ModuleHealthChanged {
        module: ModuleId,
        health: ModuleHealth,
    },
    ConfigUpdated {
        config: Box<AppConfig>,
    },
    AuditEntryRecorded {
        entry: Box<AuditEntry>,
    },
    PowerStateChanged,
    MonitorTelemetryUpdated,
    MonitorFpsUpdated,
    MonitorIncidentsUpdated,
    HotkeyStatusChanged {
        status: HotkeyStatus,
    },
    SessionStateChanged,
}

#[derive(Clone)]
pub struct EventBus {
    sender: broadcast::Sender<CoreEvent>,
}

impl EventBus {
    pub fn new(capacity: usize) -> Self {
        let (sender, _) = broadcast::channel(capacity.max(1));
        Self { sender }
    }

    pub fn publish(&self, event: CoreEvent) {
        let _ = self.sender.send(event);
    }

    pub fn subscribe(&self) -> broadcast::Receiver<CoreEvent> {
        self.sender.subscribe()
    }
}

impl Default for EventBus {
    fn default() -> Self {
        Self::new(DEFAULT_EVENT_BUS_CAPACITY)
    }
}

#[cfg(test)]
mod tests {
    use tokio::sync::broadcast::error::TryRecvError;

    use super::*;

    #[test]
    fn publishes_events_to_subscribers() {
        let bus = EventBus::new(4);
        let mut rx = bus.subscribe();

        let cfg = AppConfig::default();
        bus.publish(CoreEvent::ConfigUpdated {
            config: Box::new(cfg.clone()),
        });
        assert_eq!(
            rx.try_recv().unwrap(),
            CoreEvent::ConfigUpdated {
                config: Box::new(cfg)
            }
        );
    }

    #[test]
    fn slow_subscriber_lags_without_blocking_producer() {
        let bus = EventBus::new(2);
        let mut rx = bus.subscribe();

        bus.publish(CoreEvent::ConfigUpdated {
            config: Box::new(AppConfig::default()),
        });
        bus.publish(CoreEvent::ModuleHealthChanged {
            module: ModuleId::Power,
            health: ModuleHealth::Running,
        });
        bus.publish(CoreEvent::ModuleHealthChanged {
            module: ModuleId::Power,
            health: ModuleHealth::Disabled,
        });

        assert!(matches!(rx.try_recv(), Err(TryRecvError::Lagged(1))));
        assert_eq!(
            rx.try_recv().unwrap(),
            CoreEvent::ModuleHealthChanged {
                module: ModuleId::Power,
                health: ModuleHealth::Running,
            }
        );
    }

    #[test]
    fn core_event_stays_compact_by_boxing_large_variants() {
        assert!(
            std::mem::size_of::<CoreEvent>() <= 64,
            "CoreEvent size ({} bytes) grew unexpectedly; keep large variants boxed",
            std::mem::size_of::<CoreEvent>()
        );
    }
}
