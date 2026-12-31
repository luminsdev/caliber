use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use specta::Type;

use crate::core::config::AppConfig;
use crate::core::error::AppError;
use crate::core::event_bus::HotkeyStatus;
use crate::core::platform::calibration::{CalibrationSecurityProbe, Win32CalibrationSecurityProbe};
use crate::core::platform::monitor::{
    SharedMemoryError, SharedMemoryReader, Win32SharedMemoryReader,
};
use crate::modules::monitor::fps::rtss::{RTSS_SHARED_MEMORY_NAME, RTSS_VALID_SIGNATURE};
use crate::modules::monitor::sensors::{
    HWINFO_GLOBAL_MAP_NAME, HWINFO_LOCAL_MAP_NAME, HWINFO_SIGNATURE_ACTIVE,
};
use crate::runtime::state::AppRuntime;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum SharedMemoryProbeState {
    Connected,
    NotRunning,
    AccessDenied,
    Unavailable,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CalibrationSnapshot {
    pub captured_at: String,
    pub is_elevated: Option<bool>,
    pub hotkey_status: HotkeyStatus,
    pub monitor_enabled: bool,
    pub sensors_enabled: bool,
    pub nvml_detected: bool,
    pub hwinfo_shm: SharedMemoryProbeState,
    pub fps_enabled: bool,
    pub rtss_shm: SharedMemoryProbeState,
    pub in_perf_log_users: Option<bool>,
    pub presentmon_available: bool,
    pub hygiene_enabled: bool,
    pub project_scan_roots: Vec<String>,
    pub power_enabled: bool,
}

pub(crate) fn probe_shm_signature(
    reader: &dyn SharedMemoryReader,
    names: &[&str],
    expected_sig: u32,
) -> SharedMemoryProbeState {
    let mut saw_access_denied = false;
    let mut saw_unavailable = false;

    for name in names {
        match reader.read_bounded(name, 4, &|_| Ok(4)) {
            Ok(bytes) => {
                if let Ok(arr) = <[u8; 4]>::try_from(bytes.as_slice())
                    && u32::from_le_bytes(arr) == expected_sig
                {
                    return SharedMemoryProbeState::Connected;
                }
                saw_unavailable = true;
            }
            Err(SharedMemoryError::NotFound) => {}
            Err(SharedMemoryError::AccessDenied) => {
                saw_access_denied = true;
            }
            Err(
                SharedMemoryError::Inactive
                | SharedMemoryError::InvalidLayout(_)
                | SharedMemoryError::OsError(_),
            ) => {
                saw_unavailable = true;
            }
        }
    }

    if saw_access_denied {
        SharedMemoryProbeState::AccessDenied
    } else if saw_unavailable {
        SharedMemoryProbeState::Unavailable
    } else {
        SharedMemoryProbeState::NotRunning
    }
}

pub(crate) fn collect_calibration_snapshot_with(
    security_probe: &dyn CalibrationSecurityProbe,
    shm_reader: &dyn SharedMemoryReader,
    config: &AppConfig,
    hotkey_status: HotkeyStatus,
    nvml_detected: bool,
    presentmon_available: bool,
) -> CalibrationSnapshot {
    let security = security_probe.probe();
    let hwinfo_shm = probe_shm_signature(
        shm_reader,
        &[HWINFO_GLOBAL_MAP_NAME, HWINFO_LOCAL_MAP_NAME],
        HWINFO_SIGNATURE_ACTIVE,
    );
    let rtss_shm =
        probe_shm_signature(shm_reader, &[RTSS_SHARED_MEMORY_NAME], RTSS_VALID_SIGNATURE);

    CalibrationSnapshot {
        captured_at: Timestamp::now().to_string(),
        is_elevated: security.is_elevated,
        hotkey_status,
        monitor_enabled: config.modules.monitor,
        sensors_enabled: config.monitor.sensors_enabled,
        nvml_detected,
        hwinfo_shm,
        fps_enabled: config.monitor.fps_enabled,
        rtss_shm,
        in_perf_log_users: security.in_perf_log_users,
        presentmon_available,
        hygiene_enabled: config.modules.hygiene,
        project_scan_roots: config.hygiene.project_scan_roots.clone(),
        power_enabled: config.modules.power,
    }
}

impl AppRuntime {
    pub fn calibration_snapshot(&self) -> Result<CalibrationSnapshot, AppError> {
        // Clone config and hotkey state briefly, then release all runtime locks before
        // executing Win32 token/group and shared-memory probes.
        let boot = self.bootstrap()?;
        let monitor = self.monitor();
        let nvml_detected = monitor.has_nvml_gpu();
        let presentmon_available = monitor.is_presentmon_available();

        Ok(collect_calibration_snapshot_with(
            &Win32CalibrationSecurityProbe,
            &Win32SharedMemoryReader,
            &boot.config,
            boot.hotkey_status,
            nvml_detected,
            presentmon_available,
        ))
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use tempfile::TempDir;

    use crate::core::module::ModuleId;
    use crate::core::platform::calibration::SecurityPostureProbe;

    use super::*;

    struct MockSecurityProbe {
        posture: SecurityPostureProbe,
    }

    impl CalibrationSecurityProbe for MockSecurityProbe {
        fn probe(&self) -> SecurityPostureProbe {
            self.posture
        }
    }

    struct MockShmReader {
        responses: HashMap<String, Result<Vec<u8>, SharedMemoryError>>,
    }

    impl MockShmReader {
        fn new(entries: Vec<(&str, Result<Vec<u8>, SharedMemoryError>)>) -> Self {
            Self {
                responses: entries
                    .into_iter()
                    .map(|(k, v)| (k.to_string(), v))
                    .collect(),
            }
        }
    }

    impl SharedMemoryReader for MockShmReader {
        fn read_bounded(
            &self,
            name: &str,
            header_len: usize,
            compute_len: &dyn Fn(&[u8]) -> Result<usize, SharedMemoryError>,
        ) -> Result<Vec<u8>, SharedMemoryError> {
            match self.responses.get(name) {
                Some(Ok(bytes)) => {
                    if bytes.len() < header_len {
                        return Err(SharedMemoryError::InvalidLayout(
                            "truncated mock header".to_string(),
                        ));
                    }
                    let req = compute_len(&bytes[..header_len])?;
                    if bytes.len() < req {
                        return Err(SharedMemoryError::InvalidLayout(
                            "truncated mock payload".to_string(),
                        ));
                    }
                    Ok(bytes[..req].to_vec())
                }
                Some(Err(err)) => Err(err.clone()),
                None => Err(SharedMemoryError::NotFound),
            }
        }
    }

    #[test]
    fn probes_hwinfo_global_then_local_fallback_and_validates_signature() {
        let valid_hwinfo = HWINFO_SIGNATURE_ACTIVE.to_le_bytes().to_vec();

        // Direct Global hit
        let global_hit =
            MockShmReader::new(vec![(HWINFO_GLOBAL_MAP_NAME, Ok(valid_hwinfo.clone()))]);
        assert_eq!(
            probe_shm_signature(
                &global_hit,
                &[HWINFO_GLOBAL_MAP_NAME, HWINFO_LOCAL_MAP_NAME],
                HWINFO_SIGNATURE_ACTIVE,
            ),
            SharedMemoryProbeState::Connected
        );

        // Global NotFound + Local valid HWiS -> Connected
        let local_fallback = MockShmReader::new(vec![
            (HWINFO_GLOBAL_MAP_NAME, Err(SharedMemoryError::NotFound)),
            (HWINFO_LOCAL_MAP_NAME, Ok(valid_hwinfo)),
        ]);
        assert_eq!(
            probe_shm_signature(
                &local_fallback,
                &[HWINFO_GLOBAL_MAP_NAME, HWINFO_LOCAL_MAP_NAME],
                HWINFO_SIGNATURE_ACTIVE,
            ),
            SharedMemoryProbeState::Connected
        );

        // Global AccessDenied + Local NotFound -> AccessDenied
        let denied = MockShmReader::new(vec![
            (HWINFO_GLOBAL_MAP_NAME, Err(SharedMemoryError::AccessDenied)),
            (HWINFO_LOCAL_MAP_NAME, Err(SharedMemoryError::NotFound)),
        ]);
        assert_eq!(
            probe_shm_signature(
                &denied,
                &[HWINFO_GLOBAL_MAP_NAME, HWINFO_LOCAL_MAP_NAME],
                HWINFO_SIGNATURE_ACTIVE,
            ),
            SharedMemoryProbeState::AccessDenied
        );

        // Invalid 4-byte signature -> Unavailable
        let bad_sig = MockShmReader::new(vec![(HWINFO_GLOBAL_MAP_NAME, Ok(b"DEAD".to_vec()))]);
        assert_eq!(
            probe_shm_signature(
                &bad_sig,
                &[HWINFO_GLOBAL_MAP_NAME, HWINFO_LOCAL_MAP_NAME],
                HWINFO_SIGNATURE_ACTIVE,
            ),
            SharedMemoryProbeState::Unavailable
        );

        // Both NotFound -> NotRunning
        let offline = MockShmReader::new(vec![]);
        assert_eq!(
            probe_shm_signature(
                &offline,
                &[HWINFO_GLOBAL_MAP_NAME, HWINFO_LOCAL_MAP_NAME],
                HWINFO_SIGNATURE_ACTIVE,
            ),
            SharedMemoryProbeState::NotRunning
        );
    }

    #[test]
    fn probes_rtss_signature_states() {
        let valid = MockShmReader::new(vec![(
            RTSS_SHARED_MEMORY_NAME,
            Ok(RTSS_VALID_SIGNATURE.to_le_bytes().to_vec()),
        )]);
        assert_eq!(
            probe_shm_signature(&valid, &[RTSS_SHARED_MEMORY_NAME], RTSS_VALID_SIGNATURE),
            SharedMemoryProbeState::Connected
        );

        let offline = MockShmReader::new(vec![]);
        assert_eq!(
            probe_shm_signature(&offline, &[RTSS_SHARED_MEMORY_NAME], RTSS_VALID_SIGNATURE),
            SharedMemoryProbeState::NotRunning
        );

        let denied = MockShmReader::new(vec![(
            RTSS_SHARED_MEMORY_NAME,
            Err(SharedMemoryError::AccessDenied),
        )]);
        assert_eq!(
            probe_shm_signature(&denied, &[RTSS_SHARED_MEMORY_NAME], RTSS_VALID_SIGNATURE),
            SharedMemoryProbeState::AccessDenied
        );

        let garbage = MockShmReader::new(vec![(RTSS_SHARED_MEMORY_NAME, Ok(b"NOPE".to_vec()))]);
        assert_eq!(
            probe_shm_signature(&garbage, &[RTSS_SHARED_MEMORY_NAME], RTSS_VALID_SIGNATURE),
            SharedMemoryProbeState::Unavailable
        );
    }

    #[test]
    fn collect_calibration_snapshot_reflects_standard_user_amd_desktop_and_disabled_modules() {
        let mut config = AppConfig::default();
        config.modules.monitor = true;
        config.modules.power = false;
        config.modules.hygiene = false;
        config.hygiene.project_scan_roots = vec![r"D:\Repos".to_string()];

        let probe = MockSecurityProbe {
            posture: SecurityPostureProbe {
                is_elevated: Some(false),
                in_perf_log_users: Some(false),
            },
        };
        let shm = MockShmReader::new(vec![]);
        let hotkey = HotkeyStatus::Registered {
            shortcut: "Alt+Space".to_string(),
        };

        let snap =
            collect_calibration_snapshot_with(&probe, &shm, &config, hotkey.clone(), false, true);

        assert!(!snap.captured_at.is_empty());
        assert_eq!(snap.is_elevated, Some(false));
        assert_eq!(snap.hotkey_status, hotkey);
        assert!(snap.monitor_enabled);
        assert!(snap.sensors_enabled);
        assert!(!snap.nvml_detected);
        assert_eq!(snap.hwinfo_shm, SharedMemoryProbeState::NotRunning);
        assert!(!snap.fps_enabled);
        assert_eq!(snap.rtss_shm, SharedMemoryProbeState::NotRunning);
        assert_eq!(snap.in_perf_log_users, Some(false));
        assert!(snap.presentmon_available);
        assert!(!snap.hygiene_enabled);
        assert_eq!(snap.project_scan_roots, vec![r"D:\Repos".to_string()]);
        assert!(!snap.power_enabled);
    }

    #[test]
    fn app_runtime_calibration_snapshot_succeeds_when_all_modules_disabled() {
        let dir = TempDir::new().unwrap();
        let runtime = AppRuntime::initialize(dir.path()).unwrap();
        runtime
            .set_module_enabled(ModuleId::Monitor, false)
            .unwrap();
        runtime.set_module_enabled(ModuleId::Power, false).unwrap();
        runtime
            .set_module_enabled(ModuleId::Processes, false)
            .unwrap();
        runtime
            .set_module_enabled(ModuleId::Hygiene, false)
            .unwrap();

        let snap = runtime.calibration_snapshot().unwrap();
        assert!(!snap.monitor_enabled);
        assert!(!snap.nvml_detected);
        assert!(!snap.power_enabled);
        assert!(!snap.hygiene_enabled);
        assert!(
            !runtime.monitor().has_active_workers(),
            "calibration_snapshot must never start Monitor workers when disabled"
        );
        #[cfg(windows)]
        {
            assert!(snap.is_elevated.is_some());
            assert!(snap.in_perf_log_users.is_some());
        }
        runtime.shutdown();
    }
}
