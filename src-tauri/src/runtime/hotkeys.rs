use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::AppHandle;
use tauri_plugin_global_shortcut::{GlobalShortcut, GlobalShortcutExt, Modifiers, Shortcut};

use crate::core::error::{AppError, ErrorCode};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum HotkeyStatus {
    Registered { shortcut: String },
    Conflict { shortcut: String, reason: String },
    Disabled,
}

#[derive(Debug, Clone)]
pub struct HotkeyUpdateError {
    pub error: AppError,
    /// Present when an update failure changed the live OS registration state
    /// (for example, when rolling back to the previous shortcut also failed).
    pub updated_status: Option<HotkeyStatus>,
}

fn format_canonical_shortcut(shortcut: Shortcut) -> String {
    let mut parts: Vec<&str> = Vec::with_capacity(5);
    if shortcut.mods.contains(Modifiers::CONTROL) {
        parts.push("Ctrl");
    }
    if shortcut.mods.contains(Modifiers::ALT) {
        parts.push("Alt");
    }
    if shortcut.mods.contains(Modifiers::SHIFT) {
        parts.push("Shift");
    }
    if shortcut.mods.contains(Modifiers::SUPER) {
        parts.push("Super");
    }

    let key_raw = shortcut.key.to_string();
    let key_display = key_raw
        .strip_prefix("Key")
        .filter(|rest| rest.len() == 1)
        .or_else(|| key_raw.strip_prefix("Digit").filter(|rest| rest.len() == 1))
        .unwrap_or(&key_raw);
    parts.push(key_display);
    parts.join("+")
}

/// Validates and parses a user-supplied global shortcut string (e.g. `"Alt+Space"`, `"Ctrl+Alt+K"`).
///
/// An empty string disables the global hotkey. Bare keys without modifiers (e.g. `"Space"`, `"A"`)
/// are rejected so Caliber never hijacks normal desktop typing.
pub fn parse_and_validate_shortcut(input: &str) -> Result<Option<(String, Shortcut)>, AppError> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }

    let parsed: Shortcut = trimmed.parse().map_err(|_| {
        AppError::user(
            ErrorCode::ShortcutInvalid,
            format!("Invalid shortcut format: '{trimmed}'. Example: Alt+Space or Ctrl+Alt+P"),
        )
    })?;

    if parsed.mods.is_empty() {
        return Err(AppError::user(
            ErrorCode::ShortcutInvalid,
            "Global shortcut must include at least one modifier key (Alt, Ctrl, Shift, or Super)",
        )
        .with_detail(format!("input={trimmed}")));
    }

    Ok(Some((format_canonical_shortcut(parsed), parsed)))
}

/// Registers the configured global Command Palette shortcut on app startup.
///
/// Never fails startup: conflicts (e.g. PowerToys Run owning `Alt+Space`) degrade cleanly
/// into [`HotkeyStatus::Conflict`] so the user can rebind in Settings.
pub fn register_initial_hotkey(app: &AppHandle, configured: &str) -> HotkeyStatus {
    let parsed = match parse_and_validate_shortcut(configured) {
        Ok(Some((canonical, shortcut))) => (canonical, shortcut),
        Ok(None) => return HotkeyStatus::Disabled,
        Err(err) => {
            tracing::warn!(shortcut = configured, error = %err, "Configured global shortcut is invalid");
            return HotkeyStatus::Conflict {
                shortcut: configured.to_string(),
                reason: err.message,
            };
        }
    };

    let (canonical, shortcut) = parsed;
    match app.global_shortcut().register(shortcut) {
        Ok(()) => {
            tracing::info!(shortcut = %canonical, "Registered global Command Palette hotkey");
            HotkeyStatus::Registered {
                shortcut: canonical,
            }
        }
        Err(err) => {
            let reason = format!(
                "Could not register '{canonical}' (likely in use by another app such as PowerToys Run)"
            );
            tracing::warn!(shortcut = %canonical, error = %err, "Global hotkey registration conflicted");
            HotkeyStatus::Conflict {
                shortcut: canonical,
                reason,
            }
        }
    }
}

trait ShortcutBackend {
    fn is_registered(&self, shortcut: Shortcut) -> bool;
    fn register(&self, shortcut: Shortcut) -> Result<(), String>;
    fn unregister(&self, shortcut: Shortcut) -> Result<(), String>;
}

struct TauriShortcutBackend<'a>(&'a GlobalShortcut<tauri::Wry>);

impl ShortcutBackend for TauriShortcutBackend<'_> {
    fn is_registered(&self, shortcut: Shortcut) -> bool {
        self.0.is_registered(shortcut)
    }

    fn register(&self, shortcut: Shortcut) -> Result<(), String> {
        self.0.register(shortcut).map_err(|err| err.to_string())
    }

    fn unregister(&self, shortcut: Shortcut) -> Result<(), String> {
        self.0.unregister(shortcut).map_err(|err| err.to_string())
    }
}

/// Live-updates the global Command Palette shortcut with rollback if the new shortcut conflicts.
pub fn update_registered_hotkey(
    app: &AppHandle,
    previous_configured: &str,
    next_input: &str,
) -> Result<(String, HotkeyStatus), HotkeyUpdateError> {
    let backend = TauriShortcutBackend(app.global_shortcut());
    update_registered_hotkey_with(&backend, previous_configured, next_input)
}

/// Rolls back an already-registered shortcut after config persistence fails.
///
/// Unregisters `failed_canonical` (unless it matches `previous_configured` and is already
/// registered) and attempts to restore `previous_configured` without ever re-registering
/// `failed_canonical` on conflict. Returns the truthful live [`HotkeyStatus`].
pub fn rollback_registered_hotkey(
    app: &AppHandle,
    failed_canonical: &str,
    previous_configured: &str,
) -> HotkeyStatus {
    let backend = TauriShortcutBackend(app.global_shortcut());
    rollback_registered_hotkey_with(&backend, failed_canonical, previous_configured)
}

fn rollback_registered_hotkey_with(
    backend: &dyn ShortcutBackend,
    failed_canonical: &str,
    previous_configured: &str,
) -> HotkeyStatus {
    let failed_parsed = parse_and_validate_shortcut(failed_canonical).ok().flatten();
    let prev_result = parse_and_validate_shortcut(previous_configured);

    if let (Some((_, failed_sc)), Ok(Some((prev_canonical, prev_sc)))) =
        (&failed_parsed, &prev_result)
        && *failed_sc == *prev_sc
        && backend.is_registered(*prev_sc)
    {
        return HotkeyStatus::Registered {
            shortcut: prev_canonical.clone(),
        };
    }

    if let Some((failed_display, failed_sc)) = &failed_parsed
        && backend.is_registered(*failed_sc)
        && let Err(err) = backend.unregister(*failed_sc)
    {
        tracing::warn!(
            shortcut = %failed_display,
            error = %err,
            "Failed to unregister unpersisted global shortcut during rollback"
        );
        return HotkeyStatus::Registered {
            shortcut: failed_display.clone(),
        };
    }

    match prev_result {
        Ok(None) => HotkeyStatus::Disabled,
        Ok(Some((prev_canonical, prev_sc))) => match backend.register(prev_sc) {
            Ok(()) => HotkeyStatus::Registered {
                shortcut: prev_canonical,
            },
            Err(err) => {
                tracing::warn!(
                    shortcut = %prev_canonical,
                    error = %err,
                    "Failed to restore previous global shortcut after config persistence error"
                );
                HotkeyStatus::Conflict {
                    shortcut: prev_canonical.clone(),
                    reason: format!(
                        "Could not restore previous shortcut '{prev_canonical}' after configuration save failed"
                    ),
                }
            }
        },
        Err(err) => HotkeyStatus::Conflict {
            shortcut: previous_configured.to_string(),
            reason: err.message,
        },
    }
}

fn update_registered_hotkey_with(
    backend: &dyn ShortcutBackend,
    previous_configured: &str,
    next_input: &str,
) -> Result<(String, HotkeyStatus), HotkeyUpdateError> {
    let next_parsed =
        parse_and_validate_shortcut(next_input).map_err(|error| HotkeyUpdateError {
            error,
            updated_status: None,
        })?;
    let prev_parsed = parse_and_validate_shortcut(previous_configured)
        .ok()
        .flatten();

    if let (Some((_, prev_sc)), Some((canonical, next_sc))) = (&prev_parsed, &next_parsed)
        && *prev_sc == *next_sc
        && backend.is_registered(*prev_sc)
    {
        return Ok((
            canonical.clone(),
            HotkeyStatus::Registered {
                shortcut: canonical.clone(),
            },
        ));
    }

    let mut prev_was_registered = false;
    if let Some((prev_canonical, prev_sc)) = &prev_parsed
        && backend.is_registered(*prev_sc)
    {
        if let Err(err) = backend.unregister(*prev_sc) {
            tracing::warn!(
                shortcut = %prev_canonical,
                error = %err,
                "Failed to unregister previous global shortcut"
            );
            return Err(HotkeyUpdateError {
                error: AppError::unavailable(format!(
                    "Could not unregister previous shortcut '{prev_canonical}'. Please try again."
                ))
                .with_detail(err),
                updated_status: None,
            });
        }
        prev_was_registered = true;
    }

    match next_parsed {
        None => Ok((String::new(), HotkeyStatus::Disabled)),
        Some((canonical, next_sc)) => match backend.register(next_sc) {
            Ok(()) => Ok((
                canonical.clone(),
                HotkeyStatus::Registered {
                    shortcut: canonical,
                },
            )),
            Err(err) => {
                let updated_status = if prev_was_registered
                    && let Some((prev_canonical, prev_sc)) = prev_parsed
                {
                    match backend.register(prev_sc) {
                        Ok(()) => None,
                        Err(rollback_err) => {
                            tracing::warn!(
                                shortcut = %prev_canonical,
                                error = %rollback_err,
                                "Failed to roll back previous global shortcut after conflict"
                            );
                            Some(HotkeyStatus::Conflict {
                                shortcut: prev_canonical.clone(),
                                reason: format!(
                                    "Previous shortcut '{prev_canonical}' could not be restored after '{canonical}' conflicted"
                                ),
                            })
                        }
                    }
                } else {
                    None
                };

                Err(HotkeyUpdateError {
                    error: AppError::new(
                        ErrorCode::ShortcutConflict,
                        crate::core::error::ErrorCategory::Unavailable,
                        format!(
                            "Shortcut '{canonical}' is already claimed by another application. Try Ctrl+Alt+Space or Alt+Shift+Space."
                        ),
                        true,
                    )
                    .with_detail(err),
                    updated_status,
                })
            }
        },
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::sync::Mutex;

    use super::*;

    struct MockShortcutBackend {
        registered: Mutex<HashSet<Shortcut>>,
        fail_register: Mutex<HashSet<Shortcut>>,
        fail_unregister: Mutex<HashSet<Shortcut>>,
        register_calls: Mutex<Vec<Shortcut>>,
        unregister_calls: Mutex<Vec<Shortcut>>,
    }

    impl MockShortcutBackend {
        fn new() -> Self {
            Self {
                registered: Mutex::new(HashSet::new()),
                fail_register: Mutex::new(HashSet::new()),
                fail_unregister: Mutex::new(HashSet::new()),
                register_calls: Mutex::new(Vec::new()),
                unregister_calls: Mutex::new(Vec::new()),
            }
        }
    }

    impl ShortcutBackend for MockShortcutBackend {
        fn is_registered(&self, shortcut: Shortcut) -> bool {
            self.registered.lock().unwrap().contains(&shortcut)
        }

        fn register(&self, shortcut: Shortcut) -> Result<(), String> {
            self.register_calls.lock().unwrap().push(shortcut);
            if self.fail_register.lock().unwrap().contains(&shortcut) {
                return Err("simulated register conflict".to_string());
            }
            self.registered.lock().unwrap().insert(shortcut);
            Ok(())
        }

        fn unregister(&self, shortcut: Shortcut) -> Result<(), String> {
            self.unregister_calls.lock().unwrap().push(shortcut);
            if self.fail_unregister.lock().unwrap().contains(&shortcut) {
                return Err("simulated unregister failure".to_string());
            }
            self.registered.lock().unwrap().remove(&shortcut);
            Ok(())
        }
    }

    #[test]
    fn accepts_valid_modifier_shortcuts_and_empty_disable() {
        let (text, sc) = parse_and_validate_shortcut("Alt+Space").unwrap().unwrap();
        assert_eq!(text, "Alt+Space");
        assert!(!sc.mods.is_empty());

        let (text2, sc2) = parse_and_validate_shortcut("Ctrl+Shift+P")
            .unwrap()
            .unwrap();
        assert_eq!(text2, "Ctrl+Shift+P");
        assert!(!sc2.mods.is_empty());

        assert!(parse_and_validate_shortcut("   ").unwrap().is_none());
    }

    #[test]
    fn rejects_bare_keys_and_unparseable_strings() {
        let err = parse_and_validate_shortcut("Space").unwrap_err();
        assert_eq!(err.code, ErrorCode::ShortcutInvalid);

        let err2 = parse_and_validate_shortcut("K").unwrap_err();
        assert_eq!(err2.code, ErrorCode::ShortcutInvalid);

        let err3 = parse_and_validate_shortcut("NotAMod+NotAKey").unwrap_err();
        assert_eq!(err3.code, ErrorCode::ShortcutInvalid);
    }

    #[test]
    fn parse_and_validate_shortcut_canonicalizes_modifier_and_key_casing_idempotently() {
        let cases = [
            ("  ctrl+alt+p  ", "Ctrl+Alt+P"),
            ("alt+space", "Alt+Space"),
            ("shift+ctrl+digit1", "Ctrl+Shift+1"),
            ("super+shift+alt+control+keyk", "Ctrl+Alt+Shift+Super+K"),
            ("alt+f12", "Alt+F12"),
        ];

        for (raw, expected) in cases {
            let (canonical, parsed) = parse_and_validate_shortcut(raw)
                .unwrap()
                .expect("expected valid shortcut");
            assert_eq!(canonical, expected, "raw input '{raw}'");

            let (reparsed, reparsed_sc) = parse_and_validate_shortcut(&canonical)
                .unwrap()
                .expect("canonical shortcut must re-parse cleanly");
            assert_eq!(
                reparsed, canonical,
                "canonical formatting must be idempotent"
            );
            assert_eq!(reparsed_sc, parsed);
        }
    }

    #[test]
    fn update_registered_hotkey_short_circuits_when_same_shortcut_already_registered() {
        let backend = MockShortcutBackend::new();
        let (_, alt_space) = parse_and_validate_shortcut("Alt+Space").unwrap().unwrap();
        backend.registered.lock().unwrap().insert(alt_space);

        let (canonical, status) =
            update_registered_hotkey_with(&backend, "Alt+Space", "  alt+space  ").unwrap();
        assert_eq!(canonical, "Alt+Space");
        assert_eq!(
            status,
            HotkeyStatus::Registered {
                shortcut: "Alt+Space".to_string()
            }
        );
        assert!(backend.unregister_calls.lock().unwrap().is_empty());
        assert!(backend.register_calls.lock().unwrap().is_empty());
    }

    #[test]
    fn update_registered_hotkey_aborts_without_double_registering_on_unregister_failure() {
        let backend = MockShortcutBackend::new();
        let (_, alt_space) = parse_and_validate_shortcut("Alt+Space").unwrap().unwrap();
        backend.registered.lock().unwrap().insert(alt_space);
        backend.fail_unregister.lock().unwrap().insert(alt_space);

        let err = update_registered_hotkey_with(&backend, "Alt+Space", "Ctrl+Alt+P").unwrap_err();
        assert_eq!(err.error.code, ErrorCode::Unavailable);
        assert!(err.updated_status.is_none());
        assert!(backend.register_calls.lock().unwrap().is_empty());
        assert!(backend.is_registered(alt_space));
    }

    #[test]
    fn update_registered_hotkey_reports_rollback_failure_status_when_restore_also_fails() {
        let backend = MockShortcutBackend::new();
        let (_, alt_space) = parse_and_validate_shortcut("Alt+Space").unwrap().unwrap();
        let (_, ctrl_alt_p) = parse_and_validate_shortcut("Ctrl+Alt+P").unwrap().unwrap();

        backend.registered.lock().unwrap().insert(alt_space);
        backend.fail_register.lock().unwrap().insert(ctrl_alt_p);
        backend.fail_register.lock().unwrap().insert(alt_space);

        let err = update_registered_hotkey_with(&backend, "Alt+Space", "Ctrl+Alt+P").unwrap_err();
        assert_eq!(err.error.code, ErrorCode::ShortcutConflict);
        assert!(matches!(
            err.updated_status,
            Some(HotkeyStatus::Conflict { ref shortcut, .. }) if shortcut == "Alt+Space"
        ));
        assert!(!backend.is_registered(alt_space));
        assert!(!backend.is_registered(ctrl_alt_p));
    }

    #[test]
    fn rollback_registered_hotkey_restores_previous_shortcut_on_success() {
        let backend = MockShortcutBackend::new();
        let (_, alt_space) = parse_and_validate_shortcut("Alt+Space").unwrap().unwrap();
        let (_, ctrl_alt_p) = parse_and_validate_shortcut("Ctrl+Alt+P").unwrap().unwrap();
        backend.registered.lock().unwrap().insert(ctrl_alt_p);

        let status = rollback_registered_hotkey_with(&backend, "Ctrl+Alt+P", "Alt+Space");
        assert_eq!(
            status,
            HotkeyStatus::Registered {
                shortcut: "Alt+Space".to_string()
            }
        );
        assert!(!backend.is_registered(ctrl_alt_p));
        assert!(backend.is_registered(alt_space));
        assert_eq!(*backend.unregister_calls.lock().unwrap(), vec![ctrl_alt_p]);
        assert_eq!(*backend.register_calls.lock().unwrap(), vec![alt_space]);
    }

    #[test]
    fn rollback_registered_hotkey_never_reregisters_failed_shortcut_when_restore_conflicts() {
        let backend = MockShortcutBackend::new();
        let (_, alt_space) = parse_and_validate_shortcut("Alt+Space").unwrap().unwrap();
        let (_, ctrl_alt_p) = parse_and_validate_shortcut("Ctrl+Alt+P").unwrap().unwrap();
        backend.registered.lock().unwrap().insert(ctrl_alt_p);
        backend.fail_register.lock().unwrap().insert(alt_space);

        let status = rollback_registered_hotkey_with(&backend, "Ctrl+Alt+P", "Alt+Space");
        assert!(matches!(
            status,
            HotkeyStatus::Conflict { ref shortcut, .. } if shortcut == "Alt+Space"
        ));
        assert!(!backend.is_registered(ctrl_alt_p));
        assert!(!backend.is_registered(alt_space));
        assert_eq!(*backend.unregister_calls.lock().unwrap(), vec![ctrl_alt_p]);
        assert_eq!(*backend.register_calls.lock().unwrap(), vec![alt_space]);
    }

    #[test]
    fn rollback_registered_hotkey_handles_empty_and_invalid_previous_shortcuts() {
        let (_, ctrl_alt_p) = parse_and_validate_shortcut("Ctrl+Alt+P").unwrap().unwrap();

        let empty_backend = MockShortcutBackend::new();
        empty_backend.registered.lock().unwrap().insert(ctrl_alt_p);
        let disabled_status = rollback_registered_hotkey_with(&empty_backend, "Ctrl+Alt+P", "   ");
        assert_eq!(disabled_status, HotkeyStatus::Disabled);
        assert!(!empty_backend.is_registered(ctrl_alt_p));
        assert!(empty_backend.register_calls.lock().unwrap().is_empty());

        let invalid_backend = MockShortcutBackend::new();
        invalid_backend
            .registered
            .lock()
            .unwrap()
            .insert(ctrl_alt_p);
        let conflict_status =
            rollback_registered_hotkey_with(&invalid_backend, "Ctrl+Alt+P", "Space");
        assert!(matches!(
            conflict_status,
            HotkeyStatus::Conflict { ref shortcut, .. } if shortcut == "Space"
        ));
        assert!(!invalid_backend.is_registered(ctrl_alt_p));
        assert!(invalid_backend.register_calls.lock().unwrap().is_empty());
    }

    #[test]
    fn rollback_registered_hotkey_keeps_registered_status_when_unregister_fails() {
        let (_, ctrl_alt_p) = parse_and_validate_shortcut("Ctrl+Alt+P").unwrap().unwrap();

        for previous in ["Alt+Space", "", "Space"] {
            let backend = MockShortcutBackend::new();
            backend.registered.lock().unwrap().insert(ctrl_alt_p);
            backend.fail_unregister.lock().unwrap().insert(ctrl_alt_p);

            let status = rollback_registered_hotkey_with(&backend, "Ctrl+Alt+P", previous);
            assert_eq!(
                status,
                HotkeyStatus::Registered {
                    shortcut: "Ctrl+Alt+P".to_string()
                },
                "previous='{previous}'"
            );
            assert!(backend.is_registered(ctrl_alt_p));
            assert!(backend.register_calls.lock().unwrap().is_empty());
        }
    }

    #[test]
    fn rollback_registered_hotkey_short_circuits_when_same_shortcut_still_registered() {
        let backend = MockShortcutBackend::new();
        let (_, alt_space) = parse_and_validate_shortcut("Alt+Space").unwrap().unwrap();
        backend.registered.lock().unwrap().insert(alt_space);

        let status = rollback_registered_hotkey_with(&backend, "Alt+Space", "  alt+space  ");
        assert_eq!(
            status,
            HotkeyStatus::Registered {
                shortcut: "Alt+Space".to_string()
            }
        );
        assert!(backend.unregister_calls.lock().unwrap().is_empty());
        assert!(backend.register_calls.lock().unwrap().is_empty());
    }
}
