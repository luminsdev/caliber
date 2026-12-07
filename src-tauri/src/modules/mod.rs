use std::path::PathBuf;
use std::sync::Arc;

use crate::core::config::{HygieneConfig, PowerConfig};
use crate::core::module::ModuleRegistry;

pub mod hygiene;
pub mod monitor;
pub mod power;
pub mod processes;

pub struct RegisteredModules {
    pub power: Arc<power::PowerModule>,
    pub processes: Arc<processes::ProcessesModule>,
    pub hygiene: Arc<hygiene::HygieneModule>,
}

pub fn register_default_modules(
    registry: &mut ModuleRegistry,
    power_config: PowerConfig,
    hygiene_config: HygieneConfig,
    data_dir: PathBuf,
) -> RegisteredModules {
    let power_module = Arc::new(power::PowerModule::with_config(power_config));
    let processes_module = Arc::new(processes::ProcessesModule::new());
    let hygiene_module = Arc::new(hygiene::HygieneModule::with_config(
        hygiene_config,
        data_dir,
    ));

    registry.register(Arc::new(monitor::MonitorModule::new()));
    registry.register(Arc::clone(&power_module) as Arc<dyn crate::core::module::Module>);
    registry.register(Arc::clone(&processes_module) as Arc<dyn crate::core::module::Module>);
    registry.register(Arc::clone(&hygiene_module) as Arc<dyn crate::core::module::Module>);

    RegisteredModules {
        power: power_module,
        processes: processes_module,
        hygiene: hygiene_module,
    }
}
