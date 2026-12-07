use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, Manager, WindowEvent};
use tauri_specta::Event;

use crate::core::error::{AppError, ErrorCode};
use crate::ipc::events::{MainNavigateEvent, PaletteOpenedEvent};

const VALID_MAIN_SECTIONS: [&str; 6] = [
    "monitor",
    "power",
    "processes",
    "hygiene",
    "audit",
    "settings",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum WindowLabel {
    Main,
    Mini,
    Palette,
}

impl WindowLabel {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Main => "main",
            Self::Mini => "mini",
            Self::Palette => "palette",
        }
    }
}

pub fn show_and_focus_main(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(WindowLabel::Main.as_str()) {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

pub fn navigate_main_view(
    app: &AppHandle,
    section: &str,
    query: Option<String>,
) -> Result<(), AppError> {
    let normalized = section.trim().to_ascii_lowercase();
    if !VALID_MAIN_SECTIONS.contains(&normalized.as_str()) {
        return Err(AppError::user(
            ErrorCode::InvalidInput,
            format!("Unknown navigation section '{section}'"),
        ));
    }

    let trimmed_query = query
        .map(|q| q.trim().to_string())
        .filter(|q| !q.is_empty());

    show_and_focus_main(app);
    let _ = MainNavigateEvent {
        section: normalized,
        query: trimmed_query,
    }
    .emit(app);
    Ok(())
}

pub fn toggle_window(app: &AppHandle, label: WindowLabel) -> Result<bool, AppError> {
    let window = app.get_webview_window(label.as_str()).ok_or_else(|| {
        AppError::unavailable(format!("Window '{}' is not available", label.as_str()))
            .with_detail(format!("code={:?}", ErrorCode::Unavailable))
    })?;

    let is_visible = window.is_visible().map_err(|err| {
        AppError::internal(ErrorCode::Internal, "Failed to query window visibility")
            .with_detail(err.to_string())
    })?;

    if is_visible {
        window.hide().map_err(|err| {
            AppError::internal(ErrorCode::Internal, "Failed to hide window")
                .with_detail(err.to_string())
        })?;
        Ok(false)
    } else {
        if label == WindowLabel::Palette {
            let _ = window.center();
        }
        let _ = window.unminimize();
        window.show().map_err(|err| {
            AppError::internal(ErrorCode::Internal, "Failed to show window")
                .with_detail(err.to_string())
        })?;
        let _ = window.set_focus();

        if label == WindowLabel::Palette {
            let ms = u32::try_from(
                chrono::Utc::now()
                    .timestamp_millis()
                    .rem_euclid(i64::from(u32::MAX)),
            )
            .unwrap_or(0);
            let _ = PaletteOpenedEvent { opened_at_ms: ms }.emit(app);
        }
        Ok(true)
    }
}

pub fn attach_window_handlers(app: &AppHandle) {
    if let Some(main_window) = app.get_webview_window(WindowLabel::Main.as_str()) {
        let main_clone = main_window.clone();
        main_window.on_window_event(move |event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = main_clone.hide();
            }
        });
    }

    if let Some(palette_window) = app.get_webview_window(WindowLabel::Palette.as_str()) {
        let palette_clone = palette_window.clone();
        palette_window.on_window_event(move |event| {
            if let WindowEvent::Focused(false) = event {
                let _ = palette_clone.hide();
            }
        });
    }
}
