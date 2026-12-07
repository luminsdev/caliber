use std::sync::atomic::{AtomicBool, Ordering};

use crate::core::error::AppError;
use crate::core::module::{Module, ModuleContext, ModuleHealth, ModuleId};

pub struct ProcessesModule {
    active: AtomicBool,
}

impl ProcessesModule {
    pub fn new() -> Self {
        Self {
            active: AtomicBool::new(false),
        }
    }
}

impl Default for ProcessesModule {
    fn default() -> Self {
        Self::new()
    }
}

impl Module for ProcessesModule {
    fn id(&self) -> ModuleId {
        ModuleId::Processes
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
                reason: "Process Explorer & Port Finder scheduled for Milestone 2".into(),
            }
        } else {
            ModuleHealth::Disabled
        }
    }
}
