use std::sync::atomic::{AtomicUsize, Ordering};

use tauri::AppHandle;
use tauri_plugin_global_shortcut::{Code, GlobalShortcut, GlobalShortcutExt, Modifiers, Shortcut};

use crate::core::audit::{AuditEntry, AuditOutcome};
use crate::core::error::{AppError, ErrorCode};
pub use crate::core::event_bus::HotkeyStatus;
use crate::runtime::state::AppRuntime;

/// Global shortcuts that let clicks pass through Mini Mode, or stop it, in order of preference.
/// Caliber holds the first one that no other app owns, and only while Mini Mode is open.
const MINI_CLICK_THROUGH_SHORTCUTS: [(&str, Modifiers); 2] = [
    ("Ctrl+Alt+M", Modifiers::CONTROL.union(Modifiers::ALT)),
    ("Alt+Shift+M", Modifiers::ALT.union(Modifiers::SHIFT)),
];

/// Position in `MINI_CLICK_THROUGH_SHORTCUTS` of the shortcut Mini Mode holds now.
struct HeldMiniShortcut(AtomicUsize);

impl HeldMiniShortcut {
    const NONE: usize = usize::MAX;

    const fn new() -> Self {
        Self(AtomicUsize::new(Self::NONE))
    }

    fn get(&self) -> Option<(&'static str, Shortcut)> {
        mini_click_through_shortcut(self.0.load(Ordering::Acquire))
    }

    fn owns(&self, shortcut: Shortcut) -> bool {
        self.get().is_some_and(|(_, held)| held == shortcut)
    }

    fn hold(&self, index: usize) {
        self.0.store(index, Ordering::Release);
    }

    fn take(&self) -> Option<(&'static str, Shortcut)> {
        mini_click_through_shortcut(self.0.swap(Self::NONE, Ordering::AcqRel))
    }
}

static HELD_MINI_SHORTCUT: HeldMiniShortcut = HeldMiniShortcut::new();

fn mini_click_through_shortcut(index: usize) -> Option<(&'static str, Shortcut)> {
    MINI_CLICK_THROUGH_SHORTCUTS
        .get(index)
        .map(|(label, modifiers)| (*label, Shortcut::new(Some(*modifiers), Code::KeyM)))
}

fn reserved_mini_shortcut_label(shortcut: Shortcut) -> Option<&'static str> {
    (0..MINI_CLICK_THROUGH_SHORTCUTS.len())
        .filter_map(mini_click_through_shortcut)
        .find_map(|(label, reserved)| (reserved == shortcut).then_some(label))
}

/// Label of the shortcut Mini Mode holds, or `None` when other apps own all of them.
pub fn mini_click_through_hotkey_label() -> Option<&'static str> {
    HELD_MINI_SHORTCUT.get().map(|(label, _)| label)
}

/// The Command Palette may own the same keys through an older configuration. Then Mini Mode never
/// registered them, and the press still belongs to the palette.
pub fn is_mini_click_through_hotkey(shortcut: &Shortcut) -> bool {
    HELD_MINI_SHORTCUT.owns(*shortcut)
}

pub fn register_mini_click_through_hotkey(app: &AppHandle) {
    register_mini_hotkey_with(
        &TauriShortcutBackend(app.global_shortcut()),
        &HELD_MINI_SHORTCUT,
    );
}

pub fn unregister_mini_click_through_hotkey(app: &AppHandle) {
    unregister_mini_hotkey_with(
        &TauriShortcutBackend(app.global_shortcut()),
        &HELD_MINI_SHORTCUT,
    );
}

fn register_mini_hotkey_with(backend: &dyn ShortcutBackend, held: &HeldMiniShortcut) {
    if held.get().is_some() {
        return;
    }
    for index in 0..MINI_CLICK_THROUGH_SHORTCUTS.len() {
        let Some((label, shortcut)) = mini_click_through_shortcut(index) else {
            continue;
        };
        match backend.register(shortcut) {
            Ok(()) => {
                held.hold(index);
                return;
            }
            Err(err) => tracing::info!(
                shortcut = label,
                error = %err,
                "Another owner holds this Mini Mode click-through shortcut"
            ),
        }
    }
    tracing::warn!("No Mini Mode click-through shortcut is free; only the tray can change it");
}

fn unregister_mini_hotkey_with(backend: &dyn ShortcutBackend, held: &HeldMiniShortcut) {
    // Only release what Mini Mode registered, never a palette shortcut on the same keys.
    let Some((label, shortcut)) = held.take() else {
        return;
    };
    if let Err(err) = backend.unregister(shortcut) {
        tracing::warn!(
            shortcut = label,
            error = %err,
            "Failed to release the Mini Mode click-through shortcut"
        );
    }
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
        parts.push("Win");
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

fn normalize_shortcut_input(trimmed: &str) -> String {
    trimmed
        .split('+')
        .map(|token| {
            let part = token.trim();
            if part.eq_ignore_ascii_case("win") || part.eq_ignore_ascii_case("windows") {
                "Super"
            } else {
                part
            }
        })
        .collect::<Vec<_>>()
        .join("+")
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

    let normalized = normalize_shortcut_input(trimmed);
    let parsed: Shortcut = normalized.parse().map_err(|_| {
        AppError::user(
            ErrorCode::ShortcutInvalid,
            format!("Invalid shortcut format: '{trimmed}'. Example: Alt+Space or Ctrl+Alt+P"),
        )
    })?;

    if parsed.mods.is_empty() {
        return Err(AppError::user(
            ErrorCode::ShortcutInvalid,
            "Global shortcut must include at least one modifier key (Alt, Ctrl, Shift, or Win)",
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

impl AppRuntime {
    /// Atomically updates the global Command Palette shortcut in the OS backend, persists
    /// the canonical shortcut to `config.json`, updates runtime hotkey status, emits events,
    /// and writes an `AuditLog` entry (rolling back OS registration if disk persistence fails).
    pub fn update_palette_shortcut(
        &self,
        app: &AppHandle,
        shortcut: &str,
    ) -> Result<HotkeyStatus, AppError> {
        let backend = TauriShortcutBackend(app.global_shortcut());
        self.update_palette_shortcut_with(&backend, &HELD_MINI_SHORTCUT, shortcut)
    }

    fn update_palette_shortcut_with(
        &self,
        backend: &dyn ShortcutBackend,
        held_mini: &HeldMiniShortcut,
        shortcut: &str,
    ) -> Result<HotkeyStatus, AppError> {
        let outcome = {
            let _hotkey_guard = self.lock_hotkey_update();
            let previous = self.palette_shortcut();
            match update_registered_hotkey_with(backend, held_mini, &previous, shortcut) {
                Ok((canonical, status)) => match self.save_palette_shortcut(canonical.clone()) {
                    Ok(updated_config) => {
                        let status_stored = self.store_hotkey_status(status.clone());
                        Ok((previous, canonical, status, status_stored, updated_config))
                    }
                    Err(save_err) => {
                        let rolled_back_status = rollback_registered_hotkey_with(
                            backend, held_mini, &canonical, &previous,
                        );
                        let status_stored = self.store_hotkey_status(rolled_back_status.clone());
                        Err((save_err, status_stored.then_some(rolled_back_status)))
                    }
                },
                Err(update_err) => {
                    let publish_status = update_err
                        .updated_status
                        .filter(|status| self.store_hotkey_status(status.clone()));
                    Err((update_err.error, publish_status))
                }
            }
        };

        match outcome {
            Ok((previous, canonical, status, status_stored, updated_config)) => {
                if status_stored {
                    self.publish_hotkey_status(status.clone());
                }
                self.publish_config_updated(updated_config);

                let target = if canonical.is_empty() {
                    "disabled".to_string()
                } else {
                    canonical
                };
                let mut entry = AuditEntry::new(
                    "shell",
                    "hotkey.update",
                    target,
                    false,
                    AuditOutcome::Success,
                );
                if !previous.is_empty() {
                    entry = entry.with_undo_hint(format!("Restore '{previous}' in Settings"));
                }
                self.context().record_audit(entry);
                Ok(status)
            }
            Err((err, updated_status)) => {
                if let Some(status) = updated_status {
                    self.publish_hotkey_status(status);
                }
                self.context().record_audit(
                    AuditEntry::new(
                        "shell",
                        "hotkey.update",
                        shortcut,
                        false,
                        AuditOutcome::Failed,
                    )
                    .with_error_code(err.code),
                );
                Err(err)
            }
        }
    }
}

fn rollback_registered_hotkey_with(
    backend: &dyn ShortcutBackend,
    held_mini: &HeldMiniShortcut,
    failed_canonical: &str,
    previous_configured: &str,
) -> HotkeyStatus {
    let failed_parsed = parse_and_validate_shortcut(failed_canonical).ok().flatten();
    let prev_result = parse_and_validate_shortcut(previous_configured);

    if let (Some((_, failed_sc)), Ok(Some((prev_canonical, prev_sc)))) =
        (&failed_parsed, &prev_result)
        && *failed_sc == *prev_sc
        && !held_mini.owns(*prev_sc)
        && backend.is_registered(*prev_sc)
    {
        return HotkeyStatus::Registered {
            shortcut: prev_canonical.clone(),
        };
    }

    if let Some((failed_display, failed_sc)) = &failed_parsed
        && !held_mini.owns(*failed_sc)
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
        Ok(Some((prev_canonical, prev_sc))) if held_mini.owns(prev_sc) => HotkeyStatus::Conflict {
            shortcut: prev_canonical.clone(),
            reason: format!("Previous shortcut '{prev_canonical}' is currently held by Mini Mode"),
        },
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
    held_mini: &HeldMiniShortcut,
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

    if let Some((_, next_sc)) = &next_parsed {
        if held_mini.owns(*next_sc) {
            let reserved = reserved_mini_shortcut_label(*next_sc).unwrap_or("This shortcut");
            return Err(HotkeyUpdateError {
                error: AppError::user(
                    ErrorCode::ShortcutConflict,
                    format!(
                        "{reserved} is currently held by Mini Mode for click-through. Choose another shortcut"
                    ),
                ),
                updated_status: None,
            });
        }
        if let Some(reserved) = reserved_mini_shortcut_label(*next_sc)
            && prev_parsed
                .as_ref()
                .is_none_or(|(_, prev_sc)| prev_sc != next_sc)
        {
            return Err(HotkeyUpdateError {
                error: AppError::user(
                    ErrorCode::ShortcutConflict,
                    format!(
                        "{reserved} is reserved for clicking through Mini Mode. Choose another shortcut"
                    ),
                ),
                updated_status: None,
            });
        }
    }

    if let (Some((_, prev_sc)), Some((canonical, next_sc))) = (&prev_parsed, &next_parsed)
        && *prev_sc == *next_sc
        && !held_mini.owns(*prev_sc)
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
        && !held_mini.owns(*prev_sc)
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
            ("super+shift+alt+control+keyk", "Ctrl+Alt+Shift+Win+K"),
            ("win+alt+space", "Alt+Win+Space"),
            ("windows+shift+k", "Shift+Win+K"),
            ("ctrl+backquote", "Ctrl+Backquote"),
            ("alt+minus", "Alt+Minus"),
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

    fn mini_shortcuts() -> [Shortcut; 2] {
        [0, 1].map(|index| mini_click_through_shortcut(index).unwrap().1)
    }

    #[test]
    fn mini_hotkey_labels_name_the_keys_they_register() {
        for index in 0..MINI_CLICK_THROUGH_SHORTCUTS.len() {
            let (label, shortcut) = mini_click_through_shortcut(index).unwrap();
            let (canonical, parsed) = parse_and_validate_shortcut(label).unwrap().unwrap();
            assert_eq!(canonical, label);
            assert_eq!(parsed, shortcut);
        }
    }

    #[test]
    fn mini_hotkey_is_held_only_between_open_and_close() {
        let [preferred, fallback] = mini_shortcuts();
        let backend = MockShortcutBackend::new();
        let held = HeldMiniShortcut::new();

        register_mini_hotkey_with(&backend, &held);
        register_mini_hotkey_with(&backend, &held);
        assert!(backend.is_registered(preferred));
        assert!(!backend.is_registered(fallback));
        assert_eq!(backend.register_calls.lock().unwrap().len(), 1);
        assert_eq!(held.get().unwrap().0, "Ctrl+Alt+M");

        unregister_mini_hotkey_with(&backend, &held);
        assert!(!backend.is_registered(preferred));
        assert!(held.get().is_none());
    }

    #[test]
    fn mini_hotkey_falls_back_when_another_app_owns_the_preferred_keys() {
        let [preferred, fallback] = mini_shortcuts();
        let backend = MockShortcutBackend::new();
        let held = HeldMiniShortcut::new();
        backend.fail_register.lock().unwrap().insert(preferred);

        register_mini_hotkey_with(&backend, &held);
        assert_eq!(held.get().unwrap().0, "Alt+Shift+M");
        assert!(backend.is_registered(fallback));

        unregister_mini_hotkey_with(&backend, &held);
        assert_eq!(*backend.unregister_calls.lock().unwrap(), vec![fallback]);

        // The preferred keys are tried again on the next open.
        backend.fail_register.lock().unwrap().clear();
        register_mini_hotkey_with(&backend, &held);
        assert_eq!(held.get().unwrap().0, "Ctrl+Alt+M");
    }

    #[test]
    fn mini_hotkey_never_releases_keys_another_owner_registered() {
        let backend = MockShortcutBackend::new();
        let held = HeldMiniShortcut::new();
        for shortcut in mini_shortcuts() {
            backend.registered.lock().unwrap().insert(shortcut);
            backend.fail_register.lock().unwrap().insert(shortcut);
        }

        register_mini_hotkey_with(&backend, &held);
        assert!(held.get().is_none());

        unregister_mini_hotkey_with(&backend, &held);
        assert!(backend.unregister_calls.lock().unwrap().is_empty());
        assert!(mini_shortcuts().iter().all(|sc| backend.is_registered(*sc)));
    }

    #[test]
    fn palette_shortcut_cannot_take_the_mini_mode_keys_but_keeps_an_existing_choice() {
        let backend = MockShortcutBackend::new();
        let held_mini = HeldMiniShortcut::new();
        let (_, alt_space) = parse_and_validate_shortcut("Alt+Space").unwrap().unwrap();
        backend.registered.lock().unwrap().insert(alt_space);

        for reserved in ["ctrl+alt+m", "alt+shift+m"] {
            let err = update_registered_hotkey_with(&backend, &held_mini, "Alt+Space", reserved)
                .unwrap_err();
            assert_eq!(err.error.code, ErrorCode::ShortcutConflict);
        }
        assert!(backend.is_registered(alt_space));
        assert!(backend.unregister_calls.lock().unwrap().is_empty());

        let (canonical, _) =
            update_registered_hotkey_with(&backend, &held_mini, "Ctrl+Alt+M", "Ctrl+Alt+M")
                .unwrap();
        assert_eq!(canonical, "Ctrl+Alt+M");
    }

    #[test]
    fn palette_update_and_rollback_never_unregister_active_mini_click_through_hotkey() {
        let [mini_preferred, _] = mini_shortcuts();
        let (_, alt_space) = parse_and_validate_shortcut("Alt+Space").unwrap().unwrap();
        let backend = MockShortcutBackend::new();
        let held_mini = HeldMiniShortcut::new();

        // Mini Mode claims Ctrl+Alt+M while legacy palette config still names Ctrl+Alt+M.
        register_mini_hotkey_with(&backend, &held_mini);
        assert!(backend.is_registered(mini_preferred));
        assert!(held_mini.owns(mini_preferred));

        // Re-submitting the legacy Ctrl+Alt+M must fail with conflict and leave Mini Mode intact.
        let same_err =
            update_registered_hotkey_with(&backend, &held_mini, "Ctrl+Alt+M", "Ctrl+Alt+M")
                .unwrap_err();
        assert_eq!(same_err.error.code, ErrorCode::ShortcutConflict);
        assert!(backend.is_registered(mini_preferred));
        assert!(backend.unregister_calls.lock().unwrap().is_empty());

        // Rebinding palette to Alt+Space registers Alt+Space without unregistering Mini Mode's key.
        let (canonical, status) =
            update_registered_hotkey_with(&backend, &held_mini, "Ctrl+Alt+M", "Alt+Space").unwrap();
        assert_eq!(canonical, "Alt+Space");
        assert_eq!(
            status,
            HotkeyStatus::Registered {
                shortcut: "Alt+Space".to_string()
            }
        );
        assert!(backend.is_registered(alt_space));
        assert!(backend.is_registered(mini_preferred));
        assert!(backend.unregister_calls.lock().unwrap().is_empty());

        // Rolling back a failed save of Alt+Space unregisters Alt+Space, never touches Mini Mode's
        // Ctrl+Alt+M, and reports Conflict for the legacy palette shortcut.
        let rolled_back =
            rollback_registered_hotkey_with(&backend, &held_mini, "Alt+Space", "Ctrl+Alt+M");
        assert!(matches!(
            rolled_back,
            HotkeyStatus::Conflict { ref shortcut, .. } if shortcut == "Ctrl+Alt+M"
        ));
        assert!(!backend.is_registered(alt_space));
        assert!(backend.is_registered(mini_preferred));
        assert_eq!(*backend.unregister_calls.lock().unwrap(), vec![alt_space]);
    }

    #[test]
    fn update_registered_hotkey_short_circuits_when_same_shortcut_already_registered() {
        let backend = MockShortcutBackend::new();
        let held_mini = HeldMiniShortcut::new();
        let (_, alt_space) = parse_and_validate_shortcut("Alt+Space").unwrap().unwrap();
        backend.registered.lock().unwrap().insert(alt_space);

        let (canonical, status) =
            update_registered_hotkey_with(&backend, &held_mini, "Alt+Space", "  alt+space  ")
                .unwrap();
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
        let held_mini = HeldMiniShortcut::new();
        let (_, alt_space) = parse_and_validate_shortcut("Alt+Space").unwrap().unwrap();
        backend.registered.lock().unwrap().insert(alt_space);
        backend.fail_unregister.lock().unwrap().insert(alt_space);

        let err = update_registered_hotkey_with(&backend, &held_mini, "Alt+Space", "Ctrl+Alt+P")
            .unwrap_err();
        assert_eq!(err.error.code, ErrorCode::Unavailable);
        assert!(err.updated_status.is_none());
        assert!(backend.register_calls.lock().unwrap().is_empty());
        assert!(backend.is_registered(alt_space));
    }

    #[test]
    fn update_registered_hotkey_reports_rollback_failure_status_when_restore_also_fails() {
        let backend = MockShortcutBackend::new();
        let held_mini = HeldMiniShortcut::new();
        let (_, alt_space) = parse_and_validate_shortcut("Alt+Space").unwrap().unwrap();
        let (_, ctrl_alt_p) = parse_and_validate_shortcut("Ctrl+Alt+P").unwrap().unwrap();

        backend.registered.lock().unwrap().insert(alt_space);
        backend.fail_register.lock().unwrap().insert(ctrl_alt_p);
        backend.fail_register.lock().unwrap().insert(alt_space);

        let err = update_registered_hotkey_with(&backend, &held_mini, "Alt+Space", "Ctrl+Alt+P")
            .unwrap_err();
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
        let held_mini = HeldMiniShortcut::new();
        let (_, alt_space) = parse_and_validate_shortcut("Alt+Space").unwrap().unwrap();
        let (_, ctrl_alt_p) = parse_and_validate_shortcut("Ctrl+Alt+P").unwrap().unwrap();
        backend.registered.lock().unwrap().insert(ctrl_alt_p);

        let status =
            rollback_registered_hotkey_with(&backend, &held_mini, "Ctrl+Alt+P", "Alt+Space");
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
        let held_mini = HeldMiniShortcut::new();
        let (_, alt_space) = parse_and_validate_shortcut("Alt+Space").unwrap().unwrap();
        let (_, ctrl_alt_p) = parse_and_validate_shortcut("Ctrl+Alt+P").unwrap().unwrap();
        backend.registered.lock().unwrap().insert(ctrl_alt_p);
        backend.fail_register.lock().unwrap().insert(alt_space);

        let status =
            rollback_registered_hotkey_with(&backend, &held_mini, "Ctrl+Alt+P", "Alt+Space");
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
        let held_mini = HeldMiniShortcut::new();

        let empty_backend = MockShortcutBackend::new();
        empty_backend.registered.lock().unwrap().insert(ctrl_alt_p);
        let disabled_status =
            rollback_registered_hotkey_with(&empty_backend, &held_mini, "Ctrl+Alt+P", "   ");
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
            rollback_registered_hotkey_with(&invalid_backend, &held_mini, "Ctrl+Alt+P", "Space");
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
        let held_mini = HeldMiniShortcut::new();

        for previous in ["Alt+Space", "", "Space"] {
            let backend = MockShortcutBackend::new();
            backend.registered.lock().unwrap().insert(ctrl_alt_p);
            backend.fail_unregister.lock().unwrap().insert(ctrl_alt_p);

            let status =
                rollback_registered_hotkey_with(&backend, &held_mini, "Ctrl+Alt+P", previous);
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
        let held_mini = HeldMiniShortcut::new();
        let (_, alt_space) = parse_and_validate_shortcut("Alt+Space").unwrap().unwrap();
        backend.registered.lock().unwrap().insert(alt_space);

        let status =
            rollback_registered_hotkey_with(&backend, &held_mini, "Alt+Space", "  alt+space  ");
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
    fn runtime_update_palette_shortcut_persists_emits_events_and_audits_success_and_disable() {
        use tempfile::TempDir;

        use crate::core::config::ConfigStore;
        use crate::core::event_bus::CoreEvent;

        let dir = TempDir::new().unwrap();
        let runtime = AppRuntime::initialize(dir.path()).unwrap();
        let backend = MockShortcutBackend::new();
        let held_mini = HeldMiniShortcut::new();
        let (_, alt_space) = parse_and_validate_shortcut("Alt+Space").unwrap().unwrap();
        let (_, ctrl_alt_p) = parse_and_validate_shortcut("Ctrl+Alt+P").unwrap().unwrap();
        backend.registered.lock().unwrap().insert(alt_space);
        runtime.set_hotkey_status(HotkeyStatus::Registered {
            shortcut: "Alt+Space".to_string(),
        });

        let mut rx = runtime.event_bus().subscribe();
        let status = runtime
            .update_palette_shortcut_with(&backend, &held_mini, "  ctrl+alt+p ")
            .unwrap();
        assert_eq!(
            status,
            HotkeyStatus::Registered {
                shortcut: "Ctrl+Alt+P".to_string()
            }
        );
        assert!(!backend.is_registered(alt_space));
        assert!(backend.is_registered(ctrl_alt_p));
        assert_eq!(runtime.palette_shortcut(), "Ctrl+Alt+P");

        let on_disk = ConfigStore::new(dir.path().join("config.json"))
            .load_or_init()
            .unwrap()
            .config;
        assert_eq!(on_disk.palette_shortcut, "Ctrl+Alt+P");

        let mut saw_hotkey_ev = false;
        let mut saw_config_ev = false;
        while let Ok(ev) = rx.try_recv() {
            match ev {
                CoreEvent::HotkeyStatusChanged { status }
                    if status
                        == HotkeyStatus::Registered {
                            shortcut: "Ctrl+Alt+P".to_string(),
                        } =>
                {
                    saw_hotkey_ev = true;
                }
                CoreEvent::ConfigUpdated { config } if config.palette_shortcut == "Ctrl+Alt+P" => {
                    saw_config_ev = true;
                }
                _ => {}
            }
        }
        assert!(saw_hotkey_ev);
        assert!(saw_config_ev);

        let audit = runtime.list_audit_entries(5).unwrap();
        assert_eq!(audit[0].action, "hotkey.update");
        assert_eq!(audit[0].target, "Ctrl+Alt+P");
        assert_eq!(audit[0].outcome, AuditOutcome::Success);
        assert_eq!(
            audit[0].undo_hint.as_deref(),
            Some("Restore 'Alt+Space' in Settings")
        );

        // Clearing shortcut disables hotkey and records target "disabled".
        let disabled = runtime
            .update_palette_shortcut_with(&backend, &held_mini, "   ")
            .unwrap();
        assert_eq!(disabled, HotkeyStatus::Disabled);
        assert!(!backend.is_registered(ctrl_alt_p));
        assert_eq!(runtime.palette_shortcut(), "");
        let latest = runtime.list_audit_entries(1).unwrap().pop().unwrap();
        assert_eq!(latest.target, "disabled");
        assert_eq!(latest.outcome, AuditOutcome::Success);

        runtime.shutdown();
    }

    #[test]
    fn runtime_update_palette_shortcut_rolls_back_os_hotkey_when_config_save_fails() {
        use std::fs;
        use tempfile::TempDir;

        let dir = TempDir::new().unwrap();
        let runtime = AppRuntime::initialize(dir.path()).unwrap();
        let backend = MockShortcutBackend::new();
        let held_mini = HeldMiniShortcut::new();
        let (_, alt_space) = parse_and_validate_shortcut("Alt+Space").unwrap().unwrap();
        let (_, ctrl_alt_p) = parse_and_validate_shortcut("Ctrl+Alt+P").unwrap().unwrap();
        backend.registered.lock().unwrap().insert(alt_space);
        runtime.set_hotkey_status(HotkeyStatus::Registered {
            shortcut: "Alt+Space".to_string(),
        });

        let config_path = dir.path().join("config.json");
        fs::remove_file(&config_path).unwrap();
        fs::create_dir(&config_path).unwrap();

        let err = runtime
            .update_palette_shortcut_with(&backend, &held_mini, "Ctrl+Alt+P")
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::ConfigIo);
        assert!(!backend.is_registered(ctrl_alt_p));
        assert!(backend.is_registered(alt_space));
        assert_eq!(runtime.palette_shortcut(), "Alt+Space");
        assert_eq!(
            runtime.bootstrap().unwrap().hotkey_status,
            HotkeyStatus::Registered {
                shortcut: "Alt+Space".to_string()
            }
        );

        let audit = runtime.list_audit_entries(5).unwrap();
        assert_eq!(audit[0].action, "hotkey.update");
        assert_eq!(audit[0].outcome, AuditOutcome::Failed);
        assert_eq!(audit[0].error_code, Some(ErrorCode::ConfigIo));

        runtime.shutdown();
    }

    #[test]
    fn runtime_update_palette_shortcut_conflict_updates_status_and_records_failed_audit() {
        use tempfile::TempDir;

        let dir = TempDir::new().unwrap();
        let runtime = AppRuntime::initialize(dir.path()).unwrap();
        let backend = MockShortcutBackend::new();
        let held_mini = HeldMiniShortcut::new();
        let (_, alt_space) = parse_and_validate_shortcut("Alt+Space").unwrap().unwrap();
        let (_, ctrl_alt_p) = parse_and_validate_shortcut("Ctrl+Alt+P").unwrap().unwrap();
        backend.registered.lock().unwrap().insert(alt_space);
        backend.fail_register.lock().unwrap().insert(ctrl_alt_p);
        backend.fail_register.lock().unwrap().insert(alt_space);
        runtime.set_hotkey_status(HotkeyStatus::Registered {
            shortcut: "Alt+Space".to_string(),
        });

        let err = runtime
            .update_palette_shortcut_with(&backend, &held_mini, "Ctrl+Alt+P")
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::ShortcutConflict);
        assert_eq!(runtime.palette_shortcut(), "Alt+Space");
        assert!(matches!(
            runtime.bootstrap().unwrap().hotkey_status,
            HotkeyStatus::Conflict { ref shortcut, .. } if shortcut == "Alt+Space"
        ));

        let audit = runtime.list_audit_entries(5).unwrap();
        assert_eq!(audit[0].action, "hotkey.update");
        assert_eq!(audit[0].outcome, AuditOutcome::Failed);
        assert_eq!(audit[0].error_code, Some(ErrorCode::ShortcutConflict));

        runtime.shutdown();
    }
}
