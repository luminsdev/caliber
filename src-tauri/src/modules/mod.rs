use std::sync::Arc;

use crate::core::module::ModuleRegistry;

pub mod hygiene;
pub mod monitor;
pub mod power;
pub mod processes;

pub fn register_default_modules(registry: &mut ModuleRegistry) {
    registry.register(Arc::new(monitor::MonitorModule::new()));
    registry.register(Arc::new(power::PowerModule::new()));
    registry.register(Arc::new(processes::ProcessesModule::new()));
    registry.register(Arc::new(hygiene::HygieneModule::new()));
}
