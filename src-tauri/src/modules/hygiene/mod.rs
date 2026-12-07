use std::sync::atomic::{AtomicBool, Ordering};

use crate::core::error::AppError;
use crate::core::module::{Module, ModuleContext, ModuleHealth, ModuleId};

pub struct HygieneModule {
    active: AtomicBool,
}

impl HygieneModule {
    pub fn new() -> Self {
        Self {
            active: AtomicBool::new(false),
        }
    }
}

impl Default for HygieneModule {
    fn default() -> Self {
        Self::new()
    }
}

impl Module for HygieneModule {
    fn id(&self) -> ModuleId {
        ModuleId::Hygiene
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
                reason: "Dry-run Cache Cleaner & Startup Manager scheduled for Milestone 2".into(),
            }
        } else {
            ModuleHealth::Disabled
        }
    }
}
