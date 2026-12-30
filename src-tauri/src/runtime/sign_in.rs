//! Starts Caliber at Windows sign-in through the per-user `Run` key.
//!
//! Windows holds the only copy of this setting, so Settings, Startup Manager, and Task Manager
//! always show the same state.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use specta::Type;

use crate::core::audit::{AuditEntry, AuditOutcome, UndoAction};
use crate::core::error::{AppError, ErrorCode};
use crate::core::platform::hygiene::{HygienePlatform, StartupApprovedScope, StartupSource};
use crate::core::platform::strip_verbatim_prefix;
use crate::modules::hygiene::startup::decode_startup_approved_enabled;
use crate::runtime::state::AppRuntime;

/// Marks a launch by Windows at sign-in, which stays in the tray whatever the settings say.
const BACKGROUND_ARG: &str = "--background";
/// Must match the product name, because the uninstaller deletes the value with that name.
const RUN_VALUE_NAME: &str = "Caliber";
/// Windows does not run longer commands from the `Run` key.
const MAX_RUN_COMMAND_UNITS: usize = 260;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum LaunchAtSignIn {
    Off,
    On,
    /// Windows starts a Caliber from another folder.
    OtherCopy,
}

pub fn is_background_launch<S: AsRef<OsStr>>(args: impl IntoIterator<Item = S>) -> bool {
    args.into_iter().any(|arg| arg.as_ref() == BACKGROUND_ARG)
}

/// Reads and changes the sign-in registration of one `Caliber.exe`.
pub(crate) struct SignInRegistration {
    platform: Arc<dyn HygienePlatform>,
    change_lock: Mutex<()>,
}

impl SignInRegistration {
    pub(crate) fn new(platform: Arc<dyn HygienePlatform>) -> Self {
        Self {
            platform,
            change_lock: Mutex::new(()),
        }
    }

    fn registered_command(&self) -> Result<Option<String>, AppError> {
        Ok(self
            .platform
            .list_registry_run_entries()?
            .into_iter()
            .find(|entry| {
                entry.source == StartupSource::HkcuRun
                    && entry.name.eq_ignore_ascii_case(RUN_VALUE_NAME)
            })
            .map(|entry| entry.command))
    }

    fn state(&self, exe: &Path) -> Result<LaunchAtSignIn, AppError> {
        let Some(command) = self.registered_command()? else {
            return Ok(LaunchAtSignIn::Off);
        };
        let approved = self
            .platform
            .read_startup_approved(StartupApprovedScope::HkcuRun)?;
        let approval = approved.get(&RUN_VALUE_NAME.to_ascii_lowercase());
        Ok(
            if !decode_startup_approved_enabled(approval.map(Vec::as_slice)) {
                LaunchAtSignIn::Off
            } else if command_starts(&command, exe) {
                LaunchAtSignIn::On
            } else {
                LaunchAtSignIn::OtherCopy
            },
        )
    }

    /// Returns whether anything had to change, and the state that Windows reports afterwards.
    fn set(&self, exe: &Path, enabled: bool) -> Result<(bool, LaunchAtSignIn), AppError> {
        let _guard = self.change_lock.lock().unwrap_or_else(|poisoned| {
            tracing::error!("Sign-in registration lock poisoned; recovering");
            poisoned.into_inner()
        });

        let before = self.state(exe)?;
        if (before == LaunchAtSignIn::On) == enabled {
            return Ok((false, before));
        }

        if enabled {
            self.platform
                .set_hkcu_run_value(RUN_VALUE_NAME, &sign_in_command(exe)?, false)?;
            // Clears an "off" set in Task Manager. It comes last, so that a failure leaves
            // Caliber off and never turns on an older command.
            self.platform
                .delete_hkcu_startup_approved(StartupApprovedScope::HkcuRun, RUN_VALUE_NAME)?;
        } else {
            self.platform.delete_hkcu_run_value(RUN_VALUE_NAME)?;
            if let Err(err) = self
                .platform
                .delete_hkcu_startup_approved(StartupApprovedScope::HkcuRun, RUN_VALUE_NAME)
            {
                // Without the `Run` value this leftover has no effect.
                tracing::warn!(error = %err, "Failed to remove the sign-in approval state");
            }
        }

        let after = self.state(exe)?;
        if (after == LaunchAtSignIn::On) != enabled {
            return Err(AppError::unavailable(
                "Windows did not keep the change. A security app or a policy may block it.",
            ));
        }
        Ok((true, after))
    }
}

fn sign_in_command(exe: &Path) -> Result<String, AppError> {
    let command = format!("\"{}\" {BACKGROUND_ARG}", strip_verbatim_prefix(exe));
    if command.encode_utf16().count() > MAX_RUN_COMMAND_UNITS {
        return Err(AppError::unavailable(
            "Caliber is in a folder whose path is too long for a Windows startup entry.",
        ));
    }
    Ok(command)
}

/// Whether a `Run` command starts this executable, with or without quotes and arguments.
fn command_starts(command: &str, exe: &Path) -> bool {
    let exe = strip_verbatim_prefix(exe).to_lowercase();
    let command = command.trim().to_lowercase();
    match command.strip_prefix('"') {
        Some(quoted) => quoted.split('"').next() == Some(exe.as_str()),
        None => command
            .strip_prefix(exe.as_str())
            .is_some_and(|rest| rest.is_empty() || rest.starts_with(char::is_whitespace)),
    }
}

fn current_exe() -> Result<PathBuf, AppError> {
    std::env::current_exe().map_err(|err| {
        AppError::internal(
            ErrorCode::Internal,
            "Could not locate the Caliber executable.",
        )
        .with_detail(err.to_string())
    })
}

impl AppRuntime {
    pub fn launch_at_sign_in(&self) -> Result<LaunchAtSignIn, AppError> {
        self.sign_in_registration().state(&current_exe()?)
    }

    pub fn set_launch_at_sign_in(&self, enabled: bool) -> Result<LaunchAtSignIn, AppError> {
        let action = if enabled {
            "sign_in.enable"
        } else {
            "sign_in.disable"
        };
        let entry = |outcome| AuditEntry::new("shell", action, RUN_VALUE_NAME, false, outcome);

        match self.change_launch_at_sign_in(enabled) {
            Ok((changed, state)) => {
                if changed {
                    let undo = UndoAction::SetLaunchAtSignIn { enabled: !enabled };
                    self.context().record_audit(
                        entry(AuditOutcome::Success)
                            .with_undo_hint(undo.describe())
                            .with_undo_action(undo),
                    );
                }
                Ok(state)
            }
            Err(err) => {
                self.context()
                    .record_audit(entry(AuditOutcome::Failed).with_error_code(err.code));
                Err(err)
            }
        }
    }

    /// Changes the registration without an `AuditEntry`, for undo.
    pub(crate) fn change_launch_at_sign_in(
        &self,
        enabled: bool,
    ) -> Result<(bool, LaunchAtSignIn), AppError> {
        self.sign_in_registration().set(&current_exe()?, enabled)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, Ordering};

    use crate::core::platform::hygiene::{
        DeleteStatus, KnownCacheSpec, RawRegistryStartupEntry, StartupFolders,
    };
    use crate::modules::hygiene::startup::encode_startup_approved_disabled;

    use super::*;

    const EXE: &str = r"C:\Users\Ada Lovelace\AppData\Local\Caliber\caliber.exe";
    const COMMAND: &str =
        r#""C:\Users\Ada Lovelace\AppData\Local\Caliber\caliber.exe" --background"#;

    #[derive(Default)]
    struct MockRegistry {
        command: Mutex<Option<String>>,
        approval: Mutex<Option<Vec<u8>>>,
        reject_approval_changes: AtomicBool,
        ignore_writes: AtomicBool,
    }

    impl HygienePlatform for MockRegistry {
        fn resolve_known_cache_targets(&self, _temp_min_age_hours: u32) -> Vec<KnownCacheSpec> {
            unimplemented!()
        }

        fn delete_to_recycle_bin(&self, _path: &Path) -> DeleteStatus {
            unimplemented!()
        }

        fn delete_batch_to_recycle_bin(&self, _paths: &[PathBuf]) -> Vec<DeleteStatus> {
            unimplemented!()
        }

        fn delete_permanently(&self, _path: &Path) -> DeleteStatus {
            unimplemented!()
        }

        fn startup_folders(&self) -> StartupFolders {
            unimplemented!()
        }

        fn list_registry_run_entries(&self) -> Result<Vec<RawRegistryStartupEntry>, AppError> {
            let entry = |source, command: &str| RawRegistryStartupEntry {
                source,
                name: RUN_VALUE_NAME.to_string(),
                command: command.to_string(),
                location: String::new(),
                expand_env: false,
            };
            // An entry for all users with the same name is not the one that Caliber manages.
            let mut entries = vec![entry(StartupSource::HklmRun, COMMAND)];
            if let Some(command) = self.command.lock().unwrap().as_deref() {
                entries.push(entry(StartupSource::HkcuRun, command));
            }
            Ok(entries)
        }

        fn set_hkcu_run_value(
            &self,
            name: &str,
            command: &str,
            expand_env: bool,
        ) -> Result<(), AppError> {
            assert_eq!((name, expand_env), (RUN_VALUE_NAME, false));
            if !self.ignore_writes.load(Ordering::Relaxed) {
                *self.command.lock().unwrap() = Some(command.to_string());
            }
            Ok(())
        }

        fn delete_hkcu_run_value(&self, name: &str) -> Result<(), AppError> {
            assert_eq!(name, RUN_VALUE_NAME);
            *self.command.lock().unwrap() = None;
            Ok(())
        }

        fn read_startup_approved(
            &self,
            scope: StartupApprovedScope,
        ) -> Result<HashMap<String, Vec<u8>>, AppError> {
            assert_eq!(scope, StartupApprovedScope::HkcuRun);
            let approval = self.approval.lock().unwrap().clone();
            Ok(approval
                .map(|bytes| ("caliber".to_string(), bytes))
                .into_iter()
                .collect())
        }

        fn delete_hkcu_startup_approved(
            &self,
            scope: StartupApprovedScope,
            value_name: &str,
        ) -> Result<(), AppError> {
            assert_eq!(
                (scope, value_name),
                (StartupApprovedScope::HkcuRun, RUN_VALUE_NAME)
            );
            if self.reject_approval_changes.load(Ordering::Relaxed) {
                return Err(AppError::permission("denied"));
            }
            *self.approval.lock().unwrap() = None;
            Ok(())
        }
    }

    fn registration(
        command: Option<&str>,
        disabled_in_windows: bool,
    ) -> (Arc<MockRegistry>, SignInRegistration) {
        let registry = Arc::new(MockRegistry {
            command: Mutex::new(command.map(str::to_string)),
            approval: Mutex::new(
                disabled_in_windows.then(|| encode_startup_approved_disabled(7).to_vec()),
            ),
            ..MockRegistry::default()
        });
        let registration =
            SignInRegistration::new(Arc::clone(&registry) as Arc<dyn HygienePlatform>);
        (registry, registration)
    }

    #[test]
    fn turning_it_on_and_off_leaves_nothing_behind() {
        let exe = Path::new(EXE);
        let (registry, sign_in) = registration(None, false);
        assert_eq!(sign_in.state(exe).unwrap(), LaunchAtSignIn::Off);

        assert_eq!(sign_in.set(exe, true).unwrap(), (true, LaunchAtSignIn::On));
        assert_eq!(registry.command.lock().unwrap().as_deref(), Some(COMMAND));

        assert_eq!(
            sign_in.set(exe, false).unwrap(),
            (true, LaunchAtSignIn::Off)
        );
        assert_eq!(*registry.command.lock().unwrap(), None);
        assert_eq!(*registry.approval.lock().unwrap(), None);
    }

    #[test]
    fn an_entry_turned_off_in_task_manager_reads_as_off_and_can_be_turned_on() {
        let exe = Path::new(EXE);
        let (registry, sign_in) = registration(Some(COMMAND), true);
        assert_eq!(sign_in.state(exe).unwrap(), LaunchAtSignIn::Off);
        // It is off already, and its entry stays listed in Task Manager.
        assert_eq!(
            sign_in.set(exe, false).unwrap(),
            (false, LaunchAtSignIn::Off)
        );
        assert!(registry.command.lock().unwrap().is_some());

        assert_eq!(sign_in.set(exe, true).unwrap(), (true, LaunchAtSignIn::On));
    }

    #[test]
    fn another_copy_is_reported_and_only_replaced_on_request() {
        let exe = Path::new(EXE);
        let other = r#""D:\Tools\Caliber\caliber.exe" --background"#;
        let (registry, sign_in) = registration(Some(other), false);
        assert_eq!(
            sign_in.set(exe, false).unwrap(),
            (false, LaunchAtSignIn::OtherCopy)
        );
        assert_eq!(registry.command.lock().unwrap().as_deref(), Some(other));

        assert_eq!(sign_in.set(exe, true).unwrap(), (true, LaunchAtSignIn::On));
        assert_eq!(registry.command.lock().unwrap().as_deref(), Some(COMMAND));
    }

    #[test]
    fn a_change_that_windows_does_not_keep_is_an_error() {
        let exe = Path::new(EXE);
        let (registry, sign_in) = registration(None, false);
        registry.ignore_writes.store(true, Ordering::Relaxed);
        assert_eq!(
            sign_in.set(exe, true).unwrap_err().code,
            ErrorCode::Unavailable
        );

        // The entry stays off when only its command could be written.
        let (registry, sign_in) = registration(None, true);
        registry
            .reject_approval_changes
            .store(true, Ordering::Relaxed);
        assert_eq!(
            sign_in.set(exe, true).unwrap_err().code,
            ErrorCode::PermissionDenied
        );
        assert_eq!(sign_in.state(exe).unwrap(), LaunchAtSignIn::Off);
    }

    #[test]
    fn recognizes_its_own_command_in_every_form_windows_accepts() {
        let exe = Path::new(EXE);
        for own in [
            COMMAND.to_string(),
            COMMAND.to_uppercase(),
            EXE.to_string(),
            format!("{EXE} --background"),
        ] {
            assert!(command_starts(&own, exe), "{own}");
        }
        for other in ["", "\"\"", r"C:\Tools\caliber.exe"] {
            assert!(!command_starts(other, exe), "{other}");
        }
        assert!(!command_starts(&format!("{EXE}.bak"), exe));

        let verbatim = PathBuf::from(format!(r"\\?\{EXE}"));
        assert_eq!(sign_in_command(&verbatim).unwrap(), COMMAND);
        let deep = PathBuf::from(format!(r"C:\{}\caliber.exe", "a".repeat(240)));
        assert_eq!(
            sign_in_command(&deep).unwrap_err().code,
            ErrorCode::Unavailable
        );
    }

    #[test]
    fn only_the_background_argument_marks_a_sign_in_launch() {
        assert!(is_background_launch([EXE, "--background"]));
        assert!(!is_background_launch([EXE]));
        assert!(!is_background_launch([EXE, "--backgrounds"]));
    }
}
