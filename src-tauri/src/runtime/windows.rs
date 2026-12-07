use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, Manager, WindowEvent};

use crate::core::error::{AppError, ErrorCode};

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
        let _ = window.unminimize();
        window.show().map_err(|err| {
            AppError::internal(ErrorCode::Internal, "Failed to show window")
                .with_detail(err.to_string())
        })?;
        let _ = window.set_focus();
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
