use std::sync::atomic::{AtomicBool, Ordering};

use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager};

use crate::runtime::state::AppRuntime;
use crate::runtime::windows::{WindowLabel, show_and_focus_main, toggle_window};

const TRAY_SHOW_ID: &str = "tray-show-main";
const TRAY_MINI_ID: &str = "tray-toggle-mini";
const TRAY_PALETTE_ID: &str = "tray-toggle-palette";
const TRAY_QUIT_ID: &str = "tray-quit";

static QUIT_IN_PROGRESS: AtomicBool = AtomicBool::new(false);

pub fn setup_tray(app: &AppHandle) -> Result<(), Box<dyn std::error::Error>> {
    let show_item = MenuItem::with_id(app, TRAY_SHOW_ID, "Show Caliber", true, None::<&str>)?;
    let mini_item = MenuItem::with_id(app, TRAY_MINI_ID, "Toggle Mini Mode", true, None::<&str>)?;
    let palette_item = MenuItem::with_id(
        app,
        TRAY_PALETTE_ID,
        "Toggle Command Palette",
        true,
        None::<&str>,
    )?;
    let quit_item = MenuItem::with_id(app, TRAY_QUIT_ID, "Quit Caliber", true, None::<&str>)?;

    let menu = Menu::with_items(app, &[&show_item, &mini_item, &palette_item, &quit_item])?;

    let mut builder = TrayIconBuilder::with_id("caliber-tray")
        .tooltip("Caliber — Windows System Workbench")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app_handle, event| {
            if QUIT_IN_PROGRESS.load(Ordering::Acquire) {
                return;
            }
            match event.id().as_ref() {
                TRAY_SHOW_ID => show_and_focus_main(app_handle),
                TRAY_MINI_ID => {
                    let handle = app_handle.clone();
                    tauri::async_runtime::spawn_blocking(move || {
                        if QUIT_IN_PROGRESS.load(Ordering::Acquire) {
                            return;
                        }
                        if let Err(err) = toggle_window(&handle, WindowLabel::Mini) {
                            tracing::warn!(error = %err, "Failed to toggle Mini Mode from tray");
                        }
                    });
                }
                TRAY_PALETTE_ID => {
                    if let Err(err) = toggle_window(app_handle, WindowLabel::Palette) {
                        tracing::warn!(error = %err, "Failed to toggle Command Palette from tray");
                    }
                }
                TRAY_QUIT_ID => {
                    if QUIT_IN_PROGRESS.swap(true, Ordering::AcqRel) {
                        return;
                    }
                    for label in [WindowLabel::Main, WindowLabel::Mini, WindowLabel::Palette] {
                        if let Some(window) = app_handle.get_webview_window(label.as_str()) {
                            let _ = window.hide();
                        }
                    }
                    // Offload blocking module teardown off the Windows main UI thread so
                    // tray quit never freezes the message pump behind in-flight I/O or joins.
                    let handle = app_handle.clone();
                    tauri::async_runtime::spawn_blocking(move || {
                        if let Some(runtime) = handle.try_state::<AppRuntime>() {
                            runtime.shutdown();
                        }
                        handle.exit(0);
                    });
                }
                _ => {}
            }
        })
        .on_tray_icon_event(|tray, event| {
            if QUIT_IN_PROGRESS.load(Ordering::Acquire) {
                return;
            }
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_and_focus_main(tray.app_handle());
            }
        });

    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }

    builder.build(app)?;
    Ok(())
}
