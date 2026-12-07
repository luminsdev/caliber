use std::sync::Arc;

use crate::core::config::PowerConfig;
use crate::core::module::ModuleRegistry;

pub mod hygiene;
pub mod monitor;
pub mod power;
pub mod processes;

pub struct RegisteredModules {
    pub power: Arc<power::PowerModule>,
    pub processes: Arc<processes::ProcessesModule>,
}

pub fn register_default_modules(
    registry: &mut ModuleRegistry,
    power_config: PowerConfig,
) -> RegisteredModules {
    let power_module = Arc::new(power::PowerModule::with_config(power_config));
    let processes_module = Arc::new(processes::ProcessesModule::new());

    registry.register(Arc::new(monitor::MonitorModule::new()));
    registry.register(Arc::clone(&power_module) as Arc<dyn crate::core::module::Module>);
    registry.register(Arc::clone(&processes_module) as Arc<dyn crate::core::module::Module>);
    registry.register(Arc::new(hygiene::HygieneModule::new()));

    RegisteredModules {
        power: power_module,
        processes: processes_module,
    }
}
