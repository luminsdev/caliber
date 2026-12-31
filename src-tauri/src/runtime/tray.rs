use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use jiff::{SignedDuration, Timestamp};
use tauri::menu::{CheckMenuItem, IsMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager};

use crate::core::error::AppError;
use crate::ipc::events::TrayActionErrorEvent;
use crate::modules::power::types::{KeepAwakeMode, KeepAwakeState};
use crate::runtime::session::{SessionModeId, SessionState, SessionStatus};
use crate::runtime::state::AppRuntime;
use crate::runtime::windows::{
    MiniOverlayState, WindowLabel, is_window_actively_visible, mini_overlay_state,
    show_and_focus_main, toggle_mini_click_through, toggle_window,
};
use tauri_specta::Event;

const TRAY_ID: &str = "caliber-tray";
const BASELINE_TOOLTIP: &str = "Caliber — Windows System Workbench";
const MAX_TOOLTIP_UTF16: usize = 127;

const TRAY_STATUS_ID: &str = "tray-status-header";
const TRAY_SESSION_SUBMENU_ID: &str = "tray-session-submenu";
const TRAY_SESSION_FOCUS_ID: &str = "tray-session-focus";
const TRAY_SESSION_GAME_ID: &str = "tray-session-game";
const TRAY_SESSION_BATTERY_ID: &str = "tray-session-battery";
const TRAY_SESSION_PRESENT_ID: &str = "tray-session-present";
const TRAY_SESSION_END_ID: &str = "tray-session-end";
const TRAY_SESSION_RESTORE_ID: &str = "tray-session-restore";
const TRAY_SESSION_DISMISS_ID: &str = "tray-session-dismiss";
const TRAY_KEEP_AWAKE_SUBMENU_ID: &str = "tray-keep-awake-submenu";
const TRAY_KEEP_AWAKE_STATUS_ID: &str = "tray-keep-awake-status";
const TRAY_KEEP_AWAKE_30M_ID: &str = "tray-keep-awake-30m";
const TRAY_KEEP_AWAKE_1H_ID: &str = "tray-keep-awake-1h";
const TRAY_KEEP_AWAKE_2H_ID: &str = "tray-keep-awake-2h";
const TRAY_KEEP_AWAKE_INDEF_ID: &str = "tray-keep-awake-indefinite";
const TRAY_KEEP_AWAKE_STOP_ID: &str = "tray-keep-awake-stop";

const TRAY_SHOW_ID: &str = "tray-show-main";
const TRAY_MINI_ID: &str = "tray-toggle-mini";
const TRAY_MINI_CLICK_THROUGH_ID: &str = "tray-mini-click-through";
const TRAY_PALETTE_ID: &str = "tray-toggle-palette";
const TRAY_QUIT_ID: &str = "tray-quit";

static QUIT_IN_PROGRESS: AtomicBool = AtomicBool::new(false);
static LAST_TRAY_VIEW_MODEL: Mutex<TraySyncCache> = Mutex::new(TraySyncCache::new());

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TraySnapshotInput {
    pub session: SessionState,
    pub keep_awake: Option<KeepAwakeState>,
    pub power_enabled: bool,
    /// `None` while Mini Mode is closed.
    pub mini: Option<MiniOverlayState>,
    pub palette_shortcut: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TraySessionAction {
    None,
    ActiveEnd,
    Recovered,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TraySessionClickAction {
    Start(SessionModeId),
    End,
}

pub(crate) fn decide_session_mode_click(
    current: &SessionState,
    target: SessionModeId,
) -> TraySessionClickAction {
    if current.status == SessionStatus::Active && current.mode == Some(target) {
        TraySessionClickAction::End
    } else {
        TraySessionClickAction::Start(target)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TrayMiniClickThrough {
    pub label: String,
    pub checked: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TrayViewModel {
    pub tooltip: String,
    pub status_label: String,
    pub active_mode: Option<SessionModeId>,
    pub session_action: TraySessionAction,
    pub show_keep_awake_menu: bool,
    pub keep_awake_label: Option<String>,
    pub keep_awake_active_mode: Option<KeepAwakeMode>,
    pub keep_awake_duration_minutes: Option<u32>,
    pub mini_toggle_label: &'static str,
    pub mini_click_through: Option<TrayMiniClickThrough>,
    pub palette_label: String,
}

#[derive(Debug, Default)]
pub(crate) struct TraySyncCache {
    last: Option<TrayViewModel>,
}

impl TraySyncCache {
    pub(crate) const fn new() -> Self {
        Self { last: None }
    }

    pub(crate) fn should_apply(&self, next: &TrayViewModel, force: bool) -> bool {
        if force {
            return true;
        }
        self.last.as_ref() != Some(next)
    }

    pub(crate) fn record(&mut self, next: TrayViewModel) {
        self.last = Some(next);
    }
}

pub(crate) fn format_keep_awake_remaining(expires_at: Option<&str>, now: Timestamp) -> String {
    let Some(expires) = expires_at.and_then(|raw| raw.parse::<Timestamp>().ok()) else {
        return "Timed".to_string();
    };
    let remaining = expires.duration_since(now);
    if remaining <= SignedDuration::ZERO || remaining < SignedDuration::from_secs(60) {
        return "< 1m left".to_string();
    }

    let whole_secs = remaining.as_secs();
    let effective_secs = if remaining.subsec_nanos() > 0 {
        whole_secs.saturating_add(1)
    } else {
        whole_secs
    };
    let total_minutes = effective_secs.saturating_add(59) / 60;
    let hours = total_minutes / 60;
    let minutes = total_minutes % 60;

    if hours == 0 {
        format!("~{minutes}m left")
    } else if minutes == 0 {
        format!("~{hours}h left")
    } else {
        format!("~{hours}h {minutes}m left")
    }
}

pub(crate) fn truncate_tooltip_utf16(text: &str) -> String {
    if text.encode_utf16().count() <= MAX_TOOLTIP_UTF16 {
        return text.to_string();
    }

    const ELLIPSIS: &str = "...";
    let budget = MAX_TOOLTIP_UTF16.saturating_sub(ELLIPSIS.len());
    let mut out = String::new();
    let mut used_utf16 = 0usize;

    for ch in text.chars() {
        let len = ch.len_utf16();
        if used_utf16.saturating_add(len) > budget {
            break;
        }
        out.push(ch);
        used_utf16 = used_utf16.saturating_add(len);
    }
    out.push_str(ELLIPSIS);
    out
}

pub(crate) fn build_tray_view_model(input: &TraySnapshotInput, now: Timestamp) -> TrayViewModel {
    let (status_label, tooltip_session, active_mode, session_action) =
        match (input.session.status, input.session.mode) {
            (SessionStatus::Active, Some(mode)) => (
                format!("Session: {} Mode", mode.display_name()),
                Some(format!("{} Mode", mode.display_name())),
                Some(mode),
                TraySessionAction::ActiveEnd,
            ),
            (SessionStatus::Recovered, Some(mode)) => (
                format!("Session: {} (Interrupted)", mode.display_name()),
                Some(format!("Recovered: {}", mode.display_name())),
                None,
                TraySessionAction::Recovered,
            ),
            (SessionStatus::Recovered, None) => (
                "Session: Interrupted".to_string(),
                Some("Recovered Session".to_string()),
                None,
                TraySessionAction::Recovered,
            ),
            _ => (
                "Session: Idle".to_string(),
                None,
                None,
                TraySessionAction::None,
            ),
        };

    let (keep_awake_label, tooltip_awake, keep_awake_active_mode, keep_awake_duration_minutes) =
        match (input.power_enabled, input.keep_awake.as_ref()) {
            (true, Some(state)) if state.active => match state.mode {
                KeepAwakeMode::Indefinite => (
                    Some("Keep Awake: Indefinite".to_string()),
                    Some("Awake (Indefinite)".to_string()),
                    Some(KeepAwakeMode::Indefinite),
                    None,
                ),
                KeepAwakeMode::Timed => {
                    let remaining = format_keep_awake_remaining(state.expires_at.as_deref(), now);
                    (
                        Some(format!("Keep Awake: {remaining}")),
                        Some(format!("Awake ({remaining})")),
                        Some(KeepAwakeMode::Timed),
                        state.duration_minutes,
                    )
                }
                KeepAwakeMode::Off => (None, None, None, None),
            },
            _ => (None, None, None, None),
        };

    let tooltip = if tooltip_session.is_none() && tooltip_awake.is_none() {
        BASELINE_TOOLTIP.to_string()
    } else {
        let mut parts = vec!["Caliber".to_string()];
        if let Some(session_part) = tooltip_session {
            parts.push(session_part);
        }
        if let Some(awake_part) = tooltip_awake {
            parts.push(awake_part);
        }
        truncate_tooltip_utf16(&parts.join(" · "))
    };

    let mini_click_through = input.mini.as_ref().map(|mini| TrayMiniClickThrough {
        label: match &mini.shortcut {
            Some(shortcut) => format!("Click Through Mini Mode ({shortcut})"),
            None => "Click Through Mini Mode".to_string(),
        },
        checked: mini.click_through,
    });
    let mini_toggle_label = if input.mini.is_some() {
        "Hide Mini Mode"
    } else {
        "Show Mini Mode"
    };

    let trimmed_shortcut = input.palette_shortcut.trim();
    let palette_label = if trimmed_shortcut.is_empty() {
        "Command Palette".to_string()
    } else {
        format!("Command Palette ({trimmed_shortcut})")
    };

    TrayViewModel {
        tooltip,
        status_label,
        active_mode,
        session_action,
        show_keep_awake_menu: input.power_enabled,
        keep_awake_label,
        keep_awake_active_mode,
        keep_awake_duration_minutes,
        mini_toggle_label,
        mini_click_through,
        palette_label,
    }
}

fn snapshot_input_from_app(app: &AppHandle) -> TraySnapshotInput {
    let mini = is_window_actively_visible(app, WindowLabel::Mini).then(mini_overlay_state);
    if let Some(runtime) = app.try_state::<AppRuntime>() {
        TraySnapshotInput {
            session: runtime.session_state(),
            keep_awake: runtime.cached_keep_awake_state(),
            power_enabled: runtime.is_power_enabled(),
            mini,
            palette_shortcut: runtime.palette_shortcut(),
        }
    } else {
        TraySnapshotInput {
            session: SessionState::idle(),
            keep_awake: None,
            power_enabled: false,
            mini,
            palette_shortcut: String::new(),
        }
    }
}

fn build_tray_menu(app: &AppHandle, vm: &TrayViewModel) -> tauri::Result<Menu<tauri::Wry>> {
    let status_item =
        MenuItem::with_id(app, TRAY_STATUS_ID, &vm.status_label, false, None::<&str>)?;

    let focus_item = CheckMenuItem::with_id(
        app,
        TRAY_SESSION_FOCUS_ID,
        SessionModeId::Focus.display_name(),
        true,
        vm.active_mode == Some(SessionModeId::Focus),
        None::<&str>,
    )?;
    let game_item = CheckMenuItem::with_id(
        app,
        TRAY_SESSION_GAME_ID,
        SessionModeId::Game.display_name(),
        true,
        vm.active_mode == Some(SessionModeId::Game),
        None::<&str>,
    )?;
    let battery_item = CheckMenuItem::with_id(
        app,
        TRAY_SESSION_BATTERY_ID,
        SessionModeId::Battery.display_name(),
        true,
        vm.active_mode == Some(SessionModeId::Battery),
        None::<&str>,
    )?;
    let present_item = CheckMenuItem::with_id(
        app,
        TRAY_SESSION_PRESENT_ID,
        SessionModeId::Present.display_name(),
        true,
        vm.active_mode == Some(SessionModeId::Present),
        None::<&str>,
    )?;

    let session_action_sep = match vm.session_action {
        TraySessionAction::None => None,
        TraySessionAction::ActiveEnd | TraySessionAction::Recovered => {
            Some(PredefinedMenuItem::separator(app)?)
        }
    };
    let end_item = if vm.session_action == TraySessionAction::ActiveEnd {
        Some(MenuItem::with_id(
            app,
            TRAY_SESSION_END_ID,
            "End Session",
            true,
            None::<&str>,
        )?)
    } else {
        None
    };
    let restore_item = if vm.session_action == TraySessionAction::Recovered {
        Some(MenuItem::with_id(
            app,
            TRAY_SESSION_RESTORE_ID,
            "Restore Baseline",
            true,
            None::<&str>,
        )?)
    } else {
        None
    };
    let dismiss_item = if vm.session_action == TraySessionAction::Recovered {
        Some(MenuItem::with_id(
            app,
            TRAY_SESSION_DISMISS_ID,
            "Keep Current State",
            true,
            None::<&str>,
        )?)
    } else {
        None
    };

    let mut session_items: Vec<&dyn IsMenuItem<tauri::Wry>> =
        vec![&focus_item, &game_item, &battery_item, &present_item];
    if let Some(sep) = &session_action_sep {
        session_items.push(sep);
    }
    if let Some(item) = &end_item {
        session_items.push(item);
    }
    if let Some(item) = &restore_item {
        session_items.push(item);
    }
    if let Some(item) = &dismiss_item {
        session_items.push(item);
    }

    let session_submenu = Submenu::with_id_and_items(
        app,
        TRAY_SESSION_SUBMENU_ID,
        "Session Mode",
        true,
        &session_items,
    )?;

    let keep_awake_submenu = if vm.show_keep_awake_menu {
        let status_hdr = match &vm.keep_awake_label {
            Some(label) => Some(MenuItem::with_id(
                app,
                TRAY_KEEP_AWAKE_STATUS_ID,
                label,
                false,
                None::<&str>,
            )?),
            None => None,
        };
        let status_sep = if status_hdr.is_some() {
            Some(PredefinedMenuItem::separator(app)?)
        } else {
            None
        };
        let ka_30m = CheckMenuItem::with_id(
            app,
            TRAY_KEEP_AWAKE_30M_ID,
            "30 Minutes",
            true,
            vm.keep_awake_active_mode == Some(KeepAwakeMode::Timed)
                && vm.keep_awake_duration_minutes == Some(30),
            None::<&str>,
        )?;
        let ka_1h = CheckMenuItem::with_id(
            app,
            TRAY_KEEP_AWAKE_1H_ID,
            "1 Hour",
            true,
            vm.keep_awake_active_mode == Some(KeepAwakeMode::Timed)
                && vm.keep_awake_duration_minutes == Some(60),
            None::<&str>,
        )?;
        let ka_2h = CheckMenuItem::with_id(
            app,
            TRAY_KEEP_AWAKE_2H_ID,
            "2 Hours",
            true,
            vm.keep_awake_active_mode == Some(KeepAwakeMode::Timed)
                && vm.keep_awake_duration_minutes == Some(120),
            None::<&str>,
        )?;
        let ka_indef = CheckMenuItem::with_id(
            app,
            TRAY_KEEP_AWAKE_INDEF_ID,
            "Indefinite",
            true,
            vm.keep_awake_active_mode == Some(KeepAwakeMode::Indefinite),
            None::<&str>,
        )?;
        let stop_sep = if vm.keep_awake_label.is_some() {
            Some(PredefinedMenuItem::separator(app)?)
        } else {
            None
        };
        let stop_item = if vm.keep_awake_label.is_some() {
            Some(MenuItem::with_id(
                app,
                TRAY_KEEP_AWAKE_STOP_ID,
                "Stop Keep Awake",
                true,
                None::<&str>,
            )?)
        } else {
            None
        };

        let mut ka_items: Vec<&dyn IsMenuItem<tauri::Wry>> = Vec::with_capacity(8);
        if let Some(hdr) = &status_hdr {
            ka_items.push(hdr);
        }
        if let Some(sep) = &status_sep {
            ka_items.push(sep);
        }
        ka_items.push(&ka_30m);
        ka_items.push(&ka_1h);
        ka_items.push(&ka_2h);
        ka_items.push(&ka_indef);
        if let Some(sep) = &stop_sep {
            ka_items.push(sep);
        }
        if let Some(item) = &stop_item {
            ka_items.push(item);
        }

        Some(Submenu::with_id_and_items(
            app,
            TRAY_KEEP_AWAKE_SUBMENU_ID,
            "Keep Awake",
            true,
            &ka_items,
        )?)
    } else {
        None
    };

    let nav_sep = PredefinedMenuItem::separator(app)?;
    let show_item = MenuItem::with_id(app, TRAY_SHOW_ID, "Show Caliber", true, None::<&str>)?;
    let mini_item = MenuItem::with_id(app, TRAY_MINI_ID, vm.mini_toggle_label, true, None::<&str>)?;
    let mini_click_through_item = match &vm.mini_click_through {
        Some(item) => Some(CheckMenuItem::with_id(
            app,
            TRAY_MINI_CLICK_THROUGH_ID,
            &item.label,
            true,
            item.checked,
            None::<&str>,
        )?),
        None => None,
    };
    let palette_item =
        MenuItem::with_id(app, TRAY_PALETTE_ID, &vm.palette_label, true, None::<&str>)?;
    let quit_sep = PredefinedMenuItem::separator(app)?;
    let quit_item = MenuItem::with_id(app, TRAY_QUIT_ID, "Quit Caliber", true, None::<&str>)?;

    let mut top_items: Vec<&dyn IsMenuItem<tauri::Wry>> = vec![&status_item, &session_submenu];
    if let Some(submenu) = &keep_awake_submenu {
        top_items.push(submenu);
    }
    top_items.push(&nav_sep);
    top_items.push(&show_item);
    top_items.push(&mini_item);
    if let Some(item) = &mini_click_through_item {
        top_items.push(item);
    }
    top_items.push(&palette_item);
    top_items.push(&quit_sep);
    top_items.push(&quit_item);

    Menu::with_items(app, &top_items)
}

fn lock_tray_cache() -> std::sync::MutexGuard<'static, TraySyncCache> {
    LAST_TRAY_VIEW_MODEL.lock().unwrap_or_else(|poisoned| {
        tracing::error!("LAST_TRAY_VIEW_MODEL lock poisoned; recovering");
        poisoned.into_inner()
    })
}

fn sync_tray_state_inner(app: &AppHandle, force: bool) {
    if QUIT_IN_PROGRESS.load(Ordering::Acquire) {
        return;
    }
    let handle = app.clone();
    if let Err(err) = app.run_on_main_thread(move || {
        if QUIT_IN_PROGRESS.load(Ordering::Acquire) {
            return;
        }
        let input = snapshot_input_from_app(&handle);
        let vm = build_tray_view_model(&input, Timestamp::now());

        let should_apply = {
            let cache = lock_tray_cache();
            cache.should_apply(&vm, force)
        };
        if !should_apply {
            return;
        }

        let Some(tray) = handle.tray_by_id(TRAY_ID) else {
            return;
        };

        let menu = match build_tray_menu(&handle, &vm) {
            Ok(menu) => menu,
            Err(err) => {
                tracing::warn!(error = %err, "Failed to build tray menu");
                return;
            }
        };

        if let Err(err) = tray.set_tooltip(Some(vm.tooltip.as_str())) {
            tracing::warn!(error = %err, "Failed to update tray tooltip");
            return;
        }
        if let Err(err) = tray.set_menu(Some(menu)) {
            tracing::warn!(error = %err, "Failed to update tray menu");
            return;
        }

        let mut cache = lock_tray_cache();
        cache.record(vm);
    }) {
        tracing::debug!(error = %err, "Failed to dispatch tray sync onto main thread");
    }
}

pub fn sync_tray_state(app: &AppHandle) {
    sync_tray_state_inner(app, false);
}

pub fn force_sync_tray_state(app: &AppHandle) {
    sync_tray_state_inner(app, true);
}

fn session_mode_from_menu_id(id: &str) -> Option<SessionModeId> {
    match id {
        TRAY_SESSION_FOCUS_ID => Some(SessionModeId::Focus),
        TRAY_SESSION_GAME_ID => Some(SessionModeId::Game),
        TRAY_SESSION_BATTERY_ID => Some(SessionModeId::Battery),
        TRAY_SESSION_PRESENT_ID => Some(SessionModeId::Present),
        _ => None,
    }
}

fn emit_tray_error(app: &AppHandle, error: AppError) {
    show_and_focus_main(app);
    if let Err(emit_err) = (TrayActionErrorEvent { error }).emit_to(app, WindowLabel::Main.as_str())
    {
        tracing::warn!(error = %emit_err, "Failed to emit tray action error event to main window");
    }
}

pub fn request_app_quit(app_handle: &AppHandle) {
    if QUIT_IN_PROGRESS.swap(true, Ordering::AcqRel) {
        return;
    }
    crate::runtime::windows::cancel_main_suspend();
    crate::runtime::windows::cancel_palette_idle_destroy();
    crate::runtime::windows::capture_mini_window_bounds_if_open(app_handle);
    for label in [WindowLabel::Main, WindowLabel::Mini, WindowLabel::Palette] {
        if let Some(window) = app_handle.get_webview_window(label.as_str()) {
            crate::runtime::windows::hide_window_for_quit(&window);
        }
    }
    // Offload blocking module teardown off the Windows main UI thread so
    // quit never freezes the message pump behind in-flight I/O or joins.
    let handle = app_handle.clone();
    let requested = std::time::Instant::now();
    tauri::async_runtime::spawn_blocking(move || {
        crate::runtime::windows::flush_pending_mini_bounds_sync(&handle);
        if let Some(runtime) = handle.try_state::<AppRuntime>() {
            runtime.shutdown();
        }
        tracing::info!(
            elapsed_ms = requested.elapsed().as_millis(),
            "Modules stopped, closing the app"
        );
        handle.exit(0);
    });
}

fn keep_awake_duration_from_menu_id(id: &str) -> Option<Option<u32>> {
    match id {
        TRAY_KEEP_AWAKE_30M_ID => Some(Some(30)),
        TRAY_KEEP_AWAKE_1H_ID => Some(Some(60)),
        TRAY_KEEP_AWAKE_2H_ID => Some(Some(120)),
        TRAY_KEEP_AWAKE_INDEF_ID => Some(None),
        _ => None,
    }
}

fn spawn_keep_awake_start(app_handle: &AppHandle, duration_minutes: Option<u32>) {
    let handle = app_handle.clone();
    tauri::async_runtime::spawn_blocking(move || {
        if QUIT_IN_PROGRESS.load(Ordering::Acquire) {
            return;
        }
        let Some(runtime) = handle.try_state::<AppRuntime>() else {
            return;
        };
        let keep_display_on = runtime
            .current_config()
            .map(|cfg| cfg.power.keep_display_on)
            .unwrap_or(true);
        if let Err(err) = runtime.start_keep_awake(duration_minutes, keep_display_on) {
            tracing::warn!(duration = ?duration_minutes, error = %err, "Failed to start Keep Awake from tray");
            emit_tray_error(&handle, err);
        }
        // Windows/muda natively unchecks a checked CheckMenuItem on re-click;
        // always rebuild the tray menu to reconcile back to true active state.
        force_sync_tray_state(&handle);
    });
}

fn spawn_session_mode_click(app_handle: &AppHandle, target_mode: SessionModeId) {
    let handle = app_handle.clone();
    tauri::async_runtime::spawn_blocking(move || {
        if QUIT_IN_PROGRESS.load(Ordering::Acquire) {
            return;
        }
        let Some(runtime) = handle.try_state::<AppRuntime>() else {
            return;
        };
        let current = runtime.session_state();
        match decide_session_mode_click(&current, target_mode) {
            TraySessionClickAction::End => {
                if let Err(err) = runtime.end_session_mode() {
                    tracing::warn!(
                        mode = ?target_mode,
                        error = %err,
                        "Failed to end Session Mode from tray"
                    );
                    emit_tray_error(&handle, err);
                    force_sync_tray_state(&handle);
                }
            }
            TraySessionClickAction::Start(mode) => {
                if let Err(err) = runtime.start_session_mode(mode) {
                    tracing::warn!(
                        mode = ?mode,
                        error = %err,
                        "Failed to start Session Mode from tray"
                    );
                    emit_tray_error(&handle, err);
                    force_sync_tray_state(&handle);
                }
            }
        }
    });
}

pub fn setup_tray(app: &AppHandle) -> Result<(), Box<dyn std::error::Error>> {
    let initial_input = snapshot_input_from_app(app);
    let initial_vm = build_tray_view_model(&initial_input, Timestamp::now());
    let menu = build_tray_menu(app, &initial_vm)?;

    let mut builder = TrayIconBuilder::with_id(TRAY_ID)
        .tooltip(&initial_vm.tooltip)
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app_handle, event| {
            if QUIT_IN_PROGRESS.load(Ordering::Acquire) {
                return;
            }
            let id = event.id().as_ref();
            if let Some(mode) = session_mode_from_menu_id(id) {
                spawn_session_mode_click(app_handle, mode);
                return;
            }
            if let Some(duration) = keep_awake_duration_from_menu_id(id) {
                spawn_keep_awake_start(app_handle, duration);
                return;
            }
            match id {
                TRAY_SESSION_END_ID | TRAY_SESSION_RESTORE_ID => {
                    let handle = app_handle.clone();
                    tauri::async_runtime::spawn_blocking(move || {
                        if QUIT_IN_PROGRESS.load(Ordering::Acquire) {
                            return;
                        }
                        if let Some(runtime) = handle.try_state::<AppRuntime>()
                            && let Err(err) = runtime.end_session_mode()
                        {
                            tracing::warn!(error = %err, "Failed to end Session Mode from tray");
                            emit_tray_error(&handle, err);
                            force_sync_tray_state(&handle);
                        }
                    });
                }
                TRAY_SESSION_DISMISS_ID => {
                    let handle = app_handle.clone();
                    tauri::async_runtime::spawn_blocking(move || {
                        if QUIT_IN_PROGRESS.load(Ordering::Acquire) {
                            return;
                        }
                        if let Some(runtime) = handle.try_state::<AppRuntime>()
                            && let Err(err) = runtime.dismiss_recovered_session()
                        {
                            tracing::warn!(
                                error = %err,
                                "Failed to dismiss recovered session from tray"
                            );
                            emit_tray_error(&handle, err);
                            force_sync_tray_state(&handle);
                        }
                    });
                }
                TRAY_KEEP_AWAKE_STOP_ID => {
                    let handle = app_handle.clone();
                    tauri::async_runtime::spawn_blocking(move || {
                        if QUIT_IN_PROGRESS.load(Ordering::Acquire) {
                            return;
                        }
                        if let Some(runtime) = handle.try_state::<AppRuntime>()
                            && let Err(err) = runtime.stop_keep_awake()
                        {
                            tracing::warn!(error = %err, "Failed to stop Keep Awake from tray");
                            emit_tray_error(&handle, err);
                            force_sync_tray_state(&handle);
                        }
                    });
                }
                TRAY_SHOW_ID => show_and_focus_main(app_handle),
                TRAY_MINI_ID => {
                    let handle = app_handle.clone();
                    tauri::async_runtime::spawn_blocking(move || {
                        if QUIT_IN_PROGRESS.load(Ordering::Acquire) {
                            return;
                        }
                        if let Err(err) = toggle_window(&handle, WindowLabel::Mini) {
                            tracing::warn!(error = %err, "Failed to toggle Mini Mode from tray");
                            emit_tray_error(&handle, err);
                        }
                    });
                }
                TRAY_MINI_CLICK_THROUGH_ID => {
                    let handle = app_handle.clone();
                    tauri::async_runtime::spawn_blocking(move || {
                        if QUIT_IN_PROGRESS.load(Ordering::Acquire) {
                            return;
                        }
                        if let Err(err) = toggle_mini_click_through(&handle) {
                            tracing::warn!(
                                error = %err,
                                "Failed to toggle Mini Mode click-through from tray"
                            );
                            emit_tray_error(&handle, err);
                            force_sync_tray_state(&handle);
                        }
                    });
                }
                TRAY_PALETTE_ID => {
                    let handle = app_handle.clone();
                    tauri::async_runtime::spawn_blocking(move || {
                        if QUIT_IN_PROGRESS.load(Ordering::Acquire) {
                            return;
                        }
                        if let Err(err) = toggle_window(&handle, WindowLabel::Palette) {
                            tracing::warn!(error = %err, "Failed to toggle Command Palette from tray");
                            emit_tray_error(&handle, err);
                        }
                    });
                }
                TRAY_QUIT_ID => request_app_quit(app_handle),
                _ => {}
            }
        })
        .on_tray_icon_event(|tray, event| {
            if QUIT_IN_PROGRESS.load(Ordering::Acquire) {
                return;
            }
            match event {
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                } => {
                    show_and_focus_main(tray.app_handle());
                }
                TrayIconEvent::Enter { .. }
                | TrayIconEvent::Click {
                    button: MouseButton::Right,
                    button_state: MouseButtonState::Down,
                    ..
                } => {
                    let app_handle = tray.app_handle();
                    if app_handle.try_state::<AppRuntime>().is_some_and(|runtime| {
                        runtime.is_power_enabled()
                            && runtime.cached_keep_awake_state().is_some_and(|state| {
                                state.active && state.mode == KeepAwakeMode::Timed
                            })
                    }) {
                        sync_tray_state(app_handle);
                    }
                }
                _ => {}
            }
        });

    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }

    builder.build(app)?;
    let mut cache = lock_tray_cache();
    cache.record(initial_vm);
    Ok(())
}

#[cfg(test)]
mod tests {
    use jiff::{SignedDuration, Timestamp};

    use crate::modules::power::types::{KeepAwakeMode, KeepAwakeState};
    use crate::runtime::session::{SessionModeId, SessionState, SessionStatus};

    use super::*;

    fn open_mini(click_through: bool) -> MiniOverlayState {
        MiniOverlayState {
            click_through,
            shortcut: Some("Ctrl+Alt+M".to_string()),
        }
    }

    fn fixed_now() -> Timestamp {
        "2026-12-15T12:00:00Z".parse().unwrap()
    }

    #[test]
    fn idle_view_model_uses_baseline_tooltip_and_compact_menu() {
        let input = TraySnapshotInput {
            session: SessionState::idle(),
            keep_awake: None,
            power_enabled: true,
            mini: None,
            palette_shortcut: "Alt+Space".to_string(),
        };

        let vm = build_tray_view_model(&input, fixed_now());

        assert_eq!(vm.tooltip, "Caliber — Windows System Workbench");
        assert_eq!(vm.status_label, "Session: Idle");
        assert_eq!(vm.active_mode, None);
        assert_eq!(vm.session_action, TraySessionAction::None);
        assert_eq!(vm.keep_awake_label, None);
        assert!(vm.show_keep_awake_menu);
        assert_eq!(vm.keep_awake_active_mode, None);
        assert_eq!(vm.keep_awake_duration_minutes, None);
        assert_eq!(vm.mini_toggle_label, "Show Mini Mode");
        assert_eq!(vm.mini_click_through, None);
        assert_eq!(vm.palette_label, "Command Palette (Alt+Space)");
    }

    #[test]
    fn click_through_item_follows_mini_mode_and_survives_a_shortcut_conflict() {
        let view_for = |mini| {
            build_tray_view_model(
                &TraySnapshotInput {
                    session: SessionState::idle(),
                    keep_awake: None,
                    power_enabled: true,
                    mini,
                    palette_shortcut: String::new(),
                },
                fixed_now(),
            )
        };

        assert_eq!(
            view_for(Some(open_mini(true))).mini_click_through,
            Some(TrayMiniClickThrough {
                label: "Click Through Mini Mode (Ctrl+Alt+M)".to_string(),
                checked: true,
            })
        );
        assert_eq!(
            view_for(Some(MiniOverlayState {
                click_through: false,
                shortcut: None,
            }))
            .mini_click_through,
            Some(TrayMiniClickThrough {
                label: "Click Through Mini Mode".to_string(),
                checked: false,
            })
        );
    }

    #[test]
    fn active_session_and_timed_keep_awake_build_live_tooltip_and_actions() {
        let now = fixed_now();
        let expires_at = (now + SignedDuration::from_secs(42 * 60 + 10)).to_string();
        let input = TraySnapshotInput {
            session: SessionState {
                status: SessionStatus::Active,
                mode: Some(SessionModeId::Focus),
                started_at: Some(now.to_string()),
                knobs: Vec::new(),
                notice: None,
            },
            keep_awake: Some(KeepAwakeState {
                active: true,
                mode: KeepAwakeMode::Timed,
                keep_display_on: true,
                duration_minutes: Some(60),
                started_at: Some(now.to_string()),
                expires_at: Some(expires_at),
            }),
            power_enabled: true,
            mini: Some(open_mini(false)),
            palette_shortcut: "   ".to_string(),
        };

        let vm = build_tray_view_model(&input, now);

        assert_eq!(vm.tooltip, "Caliber · Focus Mode · Awake (~43m left)");
        assert_eq!(vm.status_label, "Session: Focus Mode");
        assert_eq!(vm.active_mode, Some(SessionModeId::Focus));
        assert_eq!(vm.session_action, TraySessionAction::ActiveEnd);
        assert_eq!(
            vm.keep_awake_label.as_deref(),
            Some("Keep Awake: ~43m left")
        );
        assert!(vm.show_keep_awake_menu);
        assert_eq!(vm.keep_awake_active_mode, Some(KeepAwakeMode::Timed));
        assert_eq!(vm.keep_awake_duration_minutes, Some(60));
        assert_eq!(vm.mini_toggle_label, "Hide Mini Mode");
        assert_eq!(vm.palette_label, "Command Palette");
    }

    #[test]
    fn recovered_session_exposes_restore_and_dismiss_actions() {
        let now = fixed_now();
        let input = TraySnapshotInput {
            session: SessionState {
                status: SessionStatus::Recovered,
                mode: Some(SessionModeId::Game),
                started_at: Some(now.to_string()),
                knobs: Vec::new(),
                notice: None,
            },
            keep_awake: Some(KeepAwakeState {
                active: true,
                mode: KeepAwakeMode::Indefinite,
                keep_display_on: false,
                duration_minutes: None,
                started_at: Some(now.to_string()),
                expires_at: None,
            }),
            power_enabled: true,
            mini: None,
            palette_shortcut: "Alt+Space".to_string(),
        };

        let vm = build_tray_view_model(&input, now);

        assert_eq!(vm.tooltip, "Caliber · Recovered: Game · Awake (Indefinite)");
        assert_eq!(vm.status_label, "Session: Game (Interrupted)");
        assert_eq!(vm.active_mode, None);
        assert_eq!(vm.session_action, TraySessionAction::Recovered);
        assert_eq!(
            vm.keep_awake_label.as_deref(),
            Some("Keep Awake: Indefinite")
        );

        let recovered_only = TraySnapshotInput {
            keep_awake: None,
            ..input
        };
        let vm_no_awake = build_tray_view_model(&recovered_only, now);
        assert_eq!(vm_no_awake.tooltip, "Caliber · Recovered: Game");
    }

    #[test]
    fn power_disabled_hides_keep_awake_even_if_stale_state_passed() {
        let now = fixed_now();
        let input = TraySnapshotInput {
            session: SessionState::idle(),
            keep_awake: Some(KeepAwakeState {
                active: true,
                mode: KeepAwakeMode::Indefinite,
                keep_display_on: true,
                duration_minutes: None,
                started_at: Some(now.to_string()),
                expires_at: None,
            }),
            power_enabled: false,
            mini: None,
            palette_shortcut: "Alt+Space".to_string(),
        };

        let vm = build_tray_view_model(&input, now);

        assert_eq!(vm.keep_awake_label, None);
        assert!(!vm.show_keep_awake_menu);
        assert_eq!(vm.keep_awake_active_mode, None);
        assert!(!vm.tooltip.contains("Awake"));
        assert_eq!(vm.tooltip, "Caliber — Windows System Workbench");
    }

    #[test]
    fn format_keep_awake_remaining_handles_hours_minutes_subminute_past_and_invalid() {
        let now = fixed_now();
        let plus_90m = (now + SignedDuration::from_secs(90 * 60)).to_string();
        let plus_120m = (now + SignedDuration::from_secs(120 * 60)).to_string();
        let plus_45s = (now + SignedDuration::from_secs(45)).to_string();
        let minus_5s = (now - SignedDuration::from_secs(5)).to_string();

        assert_eq!(
            format_keep_awake_remaining(Some(&plus_90m), now),
            "~1h 30m left"
        );
        assert_eq!(
            format_keep_awake_remaining(Some(&plus_120m), now),
            "~2h left"
        );
        assert_eq!(
            format_keep_awake_remaining(Some(&plus_45s), now),
            "< 1m left"
        );
        assert_eq!(
            format_keep_awake_remaining(Some(&minus_5s), now),
            "< 1m left"
        );
        assert_eq!(format_keep_awake_remaining(None, now), "Timed");
        assert_eq!(
            format_keep_awake_remaining(Some("not-a-timestamp"), now),
            "Timed"
        );
    }

    #[test]
    fn truncate_tooltip_utf16_respects_127_unit_win32_limit_with_multibyte_chars() {
        let short = "Caliber · Focus Mode";
        assert_eq!(truncate_tooltip_utf16(short), short);

        let long = format!("Caliber · {}", "🔥·".repeat(80));
        assert!(long.encode_utf16().count() > 127);

        let truncated = truncate_tooltip_utf16(&long);
        assert!(truncated.ends_with("..."));
        assert!(truncated.encode_utf16().count() <= 127);
        assert!(truncated.encode_utf16().count() >= 125);
    }

    #[test]
    fn should_apply_tray_update_skips_identical_unless_forced() {
        let mut cache = TraySyncCache::default();
        let input = TraySnapshotInput {
            session: SessionState::idle(),
            keep_awake: None,
            power_enabled: true,
            mini: None,
            palette_shortcut: "Alt+Space".to_string(),
        };
        let vm1 = build_tray_view_model(&input, fixed_now());
        let vm2 = build_tray_view_model(
            &TraySnapshotInput {
                mini: Some(open_mini(false)),
                ..input
            },
            fixed_now(),
        );

        assert!(cache.should_apply(&vm1, false));
        cache.record(vm1.clone());
        assert!(!cache.should_apply(&vm1, false));
        assert!(cache.should_apply(&vm1, true));
        assert!(cache.should_apply(&vm2, false));
    }

    #[test]
    fn decide_session_mode_click_ends_active_same_mode_and_starts_otherwise() {
        let active_focus = SessionState {
            status: SessionStatus::Active,
            mode: Some(SessionModeId::Focus),
            started_at: None,
            knobs: Vec::new(),
            notice: None,
        };
        assert_eq!(
            decide_session_mode_click(&active_focus, SessionModeId::Focus),
            TraySessionClickAction::End
        );
        assert_eq!(
            decide_session_mode_click(&active_focus, SessionModeId::Game),
            TraySessionClickAction::Start(SessionModeId::Game)
        );
        assert_eq!(
            decide_session_mode_click(&SessionState::idle(), SessionModeId::Focus),
            TraySessionClickAction::Start(SessionModeId::Focus)
        );
        let recovered_game = SessionState {
            status: SessionStatus::Recovered,
            mode: Some(SessionModeId::Game),
            started_at: None,
            knobs: Vec::new(),
            notice: None,
        };
        assert_eq!(
            decide_session_mode_click(&recovered_game, SessionModeId::Game),
            TraySessionClickAction::Start(SessionModeId::Game)
        );
    }

    #[test]
    fn keep_awake_menu_id_maps_presets_accurately() {
        assert_eq!(
            keep_awake_duration_from_menu_id(TRAY_KEEP_AWAKE_30M_ID),
            Some(Some(30))
        );
        assert_eq!(
            keep_awake_duration_from_menu_id(TRAY_KEEP_AWAKE_1H_ID),
            Some(Some(60))
        );
        assert_eq!(
            keep_awake_duration_from_menu_id(TRAY_KEEP_AWAKE_2H_ID),
            Some(Some(120))
        );
        assert_eq!(
            keep_awake_duration_from_menu_id(TRAY_KEEP_AWAKE_INDEF_ID),
            Some(None)
        );
        assert_eq!(keep_awake_duration_from_menu_id(TRAY_QUIT_ID), None);
    }
}
