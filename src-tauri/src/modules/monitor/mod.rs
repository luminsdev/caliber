pub mod collector;
pub mod fps;
pub mod sensors;
pub mod types;

use std::sync::atomic::{AtomicBool, Ordering};

use crate::core::error::AppError;
use crate::core::module::{Module, ModuleContext, ModuleHealth, ModuleId};

pub struct MonitorModule {
    active: AtomicBool,
}

impl MonitorModule {
    pub fn new() -> Self {
        Self {
            active: AtomicBool::new(false),
        }
    }
}

impl Default for MonitorModule {
    fn default() -> Self {
        Self::new()
    }
}

impl Module for MonitorModule {
    fn id(&self) -> ModuleId {
        ModuleId::Monitor
    }

    fn start(&self, _ctx: &ModuleContext) -> Result<(), AppError> {
        self.active.store(true, Ordering::SeqCst);
        Ok(())
    }

    fn stop(&self) -> Result<(), AppError> {
        self.active.store(false, Ordering::SeqCst);
        Ok(())
    }

    fn health(&self) -> ModuleHealth {
        if self.active.load(Ordering::SeqCst) {
            ModuleHealth::Degraded {
                reason: "Hardware & FPS telemetry port scheduled for Milestone 3".into(),
            }
        } else {
            ModuleHealth::Disabled
        }
    }
}
