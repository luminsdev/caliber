use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::AppHandle;
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut};

use crate::core::error::{AppError, ErrorCode};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum HotkeyStatus {
    Registered { shortcut: String },
    Conflict { shortcut: String, reason: String },
    Disabled,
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

    Ok(Some((trimmed.to_string(), parsed)))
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

/// Live-updates the global Command Palette shortcut with rollback if the new shortcut conflicts.
pub fn update_registered_hotkey(
    app: &AppHandle,
    previous_configured: &str,
    next_input: &str,
) -> Result<(String, HotkeyStatus), AppError> {
    let next_parsed = parse_and_validate_shortcut(next_input)?;
    let prev_parsed = parse_and_validate_shortcut(previous_configured)
        .ok()
        .flatten();

    let manager = app.global_shortcut();

    // Unregister previous shortcut first (in case the user is re-applying or changing bindings).
    if let Some((_, prev_sc)) = prev_parsed
        && manager.is_registered(prev_sc)
        && let Err(err) = manager.unregister(prev_sc)
    {
        tracing::warn!(error = %err, "Failed to unregister previous global shortcut");
    }

    match next_parsed {
        None => Ok((String::new(), HotkeyStatus::Disabled)),
        Some((canonical, next_sc)) => match manager.register(next_sc) {
            Ok(()) => Ok((
                canonical.clone(),
                HotkeyStatus::Registered {
                    shortcut: canonical,
                },
            )),
            Err(err) => {
                // Roll back to previous shortcut if possible.
                if let Some((_, prev_sc)) = prev_parsed {
                    let _ = manager.register(prev_sc);
                }
                Err(AppError::new(
                    ErrorCode::ShortcutConflict,
                    crate::core::error::ErrorCategory::Unavailable,
                    format!(
                        "Shortcut '{canonical}' is already claimed by another application. Try Ctrl+Alt+Space or Alt+Shift+Space."
                    ),
                    true,
                )
                .with_detail(err.to_string()))
            }
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
