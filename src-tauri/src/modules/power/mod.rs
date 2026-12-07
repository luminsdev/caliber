use std::sync::atomic::{AtomicBool, Ordering};

use crate::core::error::AppError;
use crate::core::module::{Module, ModuleContext, ModuleHealth, ModuleId};

pub struct PowerModule {
    active: AtomicBool,
}

impl PowerModule {
    pub fn new() -> Self {
        Self {
            active: AtomicBool::new(false),
        }
    }
}

impl Default for PowerModule {
    fn default() -> Self {
        Self::new()
    }
}

impl Module for PowerModule {
    fn id(&self) -> ModuleId {
        ModuleId::Power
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
                reason: "Keep Awake & Power Plan controls scheduled for Milestone 1".into(),
            }
        } else {
            ModuleHealth::Disabled
        }
    }
}
