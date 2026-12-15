use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{
    AppHandle, LogicalSize, Manager, Size, WebviewUrl, WebviewWindow, WebviewWindowBuilder,
    WindowEvent,
};
use tauri_specta::Event;

use crate::core::error::{AppError, ErrorCode};
use crate::ipc::events::{
    MainNavigateEvent, MonitorIncidentsEvent, PaletteOpenedEvent, WindowVisibilityEvent,
};
use crate::runtime::state::AppRuntime;

const PALETTE_BLUR_DEBOUNCE_MS: u64 = 200;
const MAIN_DEFAULT_WIDTH: f64 = 1200.0;
const MAIN_DEFAULT_HEIGHT: f64 = 720.0;
const MAIN_MIN_WIDTH: f64 = 720.0;
const MAIN_MIN_HEIGHT: f64 = 480.0;
const WORK_AREA_MARGIN: f64 = 24.0;

fn compute_clamped_window_size(
    desired_w: f64,
    desired_h: f64,
    min_w: f64,
    min_h: f64,
    work_w: f64,
    work_h: f64,
) -> (f64, f64) {
    let max_w = if work_w > WORK_AREA_MARGIN {
        (work_w - WORK_AREA_MARGIN).max(min_w.min(work_w))
    } else {
        work_w.max(min_w)
    };
    let max_h = if work_h > WORK_AREA_MARGIN {
        (work_h - WORK_AREA_MARGIN).max(min_h.min(work_h))
    } else {
        work_h.max(min_h)
    };
    (desired_w.min(max_w).floor(), desired_h.min(max_h).floor())
}

fn clamp_main_window_to_work_area(window: &WebviewWindow) {
    let monitor = window
        .current_monitor()
        .ok()
        .flatten()
        .or_else(|| window.primary_monitor().ok().flatten());
    let Some(monitor) = monitor else {
        return;
    };

    let scale = monitor.scale_factor();
    if !scale.is_finite() || scale <= 0.0 {
        return;
    }

    let work_size = monitor.work_area().size;
    let work_w = f64::from(work_size.width) / scale;
    let work_h = f64::from(work_size.height) / scale;
    if work_w <= 0.0 || work_h <= 0.0 {
        return;
    }

    let (clamped_w, clamped_h) = compute_clamped_window_size(
        MAIN_DEFAULT_WIDTH,
        MAIN_DEFAULT_HEIGHT,
        MAIN_MIN_WIDTH,
        MAIN_MIN_HEIGHT,
        work_w,
        work_h,
    );

    if (clamped_w - MAIN_DEFAULT_WIDTH).abs() >= 1.0
        || (clamped_h - MAIN_DEFAULT_HEIGHT).abs() >= 1.0
    {
        let _ = window.set_size(Size::Logical(LogicalSize::new(clamped_w, clamped_h)));
        let _ = window.center();
    }
}

/// Serializes lazy creation of the `"mini"` WebviewWindow so concurrent clicks
/// never collide with `WebviewLabelAlreadyExists`. Never lock this on the Windows
/// main UI thread or inside `WindowEvent::CloseRequested`.
static MINI_WINDOW_LOCK: Mutex<()> = Mutex::new(());

static MONOTONIC_EPOCH: OnceLock<Instant> = OnceLock::new();

/// Monotonic timestamp (ms + 1; `0` means no active blur-hide) recorded when a
/// visible Command Palette loses focus and hides itself.
static LAST_PALETTE_BLUR_MS: AtomicU64 = AtomicU64::new(0);

/// Monotonic sequence counter for `PaletteOpenedEvent`.
static PALETTE_OPEN_SEQ: AtomicU32 = AtomicU32::new(0);

/// Tracks whether the `main` and `mini` windows were actively visible on the previous
/// visibility sync so hidden/minimized <-> restored transitions emit `WindowVisibilityEvent`
/// (pausing background polling reliably on WebView2 where `ShowWindow(SW_HIDE)` may not
/// flip `document.visibilityState`) and resync missed Flight Recorder incidents to `main`.
static MAIN_ACTIVELY_VISIBLE: AtomicBool = AtomicBool::new(false);
static MINI_ACTIVELY_VISIBLE: AtomicBool = AtomicBool::new(false);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "kebab-case")]
pub enum MainSection {
    Monitor,
    Power,
    Processes,
    Hygiene,
    Audit,
    Settings,
    Calibration,
}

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

fn monotonic_stamp_ms() -> u64 {
    let epoch = MONOTONIC_EPOCH.get_or_init(Instant::now);
    let elapsed_ms = u64::try_from(epoch.elapsed().as_millis()).unwrap_or(u64::MAX - 1);
    // Reserve 0 for "none" so the first 200ms after boot never suppress Alt+Space.
    elapsed_ms.saturating_add(1)
}

fn next_palette_open_seq() -> u32 {
    PALETTE_OPEN_SEQ
        .fetch_add(1, Ordering::Relaxed)
        .wrapping_add(1)
}

fn is_within_palette_blur_debounce(last_blur_stamp: u64, now_stamp: u64) -> bool {
    last_blur_stamp != 0 && now_stamp.saturating_sub(last_blur_stamp) < PALETTE_BLUR_DEBOUNCE_MS
}

pub fn is_window_actively_visible(app: &AppHandle, label: WindowLabel) -> bool {
    app.get_webview_window(label.as_str())
        .is_some_and(|w| w.is_visible().unwrap_or(false) && !w.is_minimized().unwrap_or(false))
}

pub fn sync_monitor_visibility(app: &AppHandle) {
    // Dispatch onto the single Windows main UI thread so `is_visible()`/`is_minimized()`,
    // transition swaps, `WindowVisibilityEvent` emissions, and `set_ui_consumers_visible`
    // are strictly serialized across UI callbacks and `spawn_blocking` window toggles.
    let app_handle = app.clone();
    if let Err(err) = app.run_on_main_thread(move || {
        sync_monitor_visibility_on_main(&app_handle);
    }) {
        tracing::debug!(error = %err, "Failed to dispatch monitor visibility sync onto main thread");
    }
}

fn sync_monitor_visibility_on_main(app: &AppHandle) {
    let main_visible = is_window_actively_visible(app, WindowLabel::Main);
    let was_main_visible = MAIN_ACTIVELY_VISIBLE.swap(main_visible, Ordering::AcqRel);
    let mini_visible = is_window_actively_visible(app, WindowLabel::Mini);
    let was_mini_visible = MINI_ACTIVELY_VISIBLE.swap(mini_visible, Ordering::AcqRel);

    if main_visible != was_main_visible {
        let _ = WindowVisibilityEvent {
            visible: main_visible,
        }
        .emit_to(app, WindowLabel::Main.as_str());
    }
    if mini_visible != was_mini_visible {
        let _ = WindowVisibilityEvent {
            visible: mini_visible,
        }
        .emit_to(app, WindowLabel::Mini.as_str());
        crate::runtime::tray::sync_tray_state(app);
    }

    let any_visible = main_visible || mini_visible;
    if let Some(runtime) = app.try_state::<AppRuntime>() {
        runtime.monitor().set_ui_consumers_visible(any_visible);
        if main_visible && !was_main_visible {
            let incidents = runtime.cached_monitor_incidents();
            let _ = MonitorIncidentsEvent { incidents }.emit_to(app, WindowLabel::Main.as_str());
        }
    }
}

fn attach_hide_on_close(window: &WebviewWindow) {
    let window_clone = window.clone();
    window.on_window_event(move |event| match event {
        WindowEvent::CloseRequested { api, .. } => {
            api.prevent_close();
            let _ = window_clone.hide();
            sync_monitor_visibility(window_clone.app_handle());
        }
        WindowEvent::Resized(_) => {
            sync_monitor_visibility(window_clone.app_handle());
        }
        _ => {}
    });
}

fn ensure_mini_window(app: &AppHandle) -> Result<WebviewWindow, AppError> {
    if let Some(existing) = app.get_webview_window(WindowLabel::Mini.as_str()) {
        return Ok(existing);
    }

    let _guard = MINI_WINDOW_LOCK.lock().unwrap_or_else(|poisoned| {
        tracing::error!("MINI_WINDOW_LOCK poisoned; recovering");
        poisoned.into_inner()
    });

    if let Some(existing) = app.get_webview_window(WindowLabel::Mini.as_str()) {
        return Ok(existing);
    }

    let mini_window = WebviewWindowBuilder::new(
        app,
        WindowLabel::Mini.as_str(),
        WebviewUrl::App("index.html?window=mini".into()),
    )
    .title("Caliber Mini")
    .inner_size(560.0, 64.0)
    .min_inner_size(420.0, 56.0)
    .max_inner_size(820.0, 140.0)
    .resizable(true)
    .position(24.0, 24.0)
    .decorations(false)
    .transparent(true)
    .shadow(false)
    .always_on_top(true)
    .skip_taskbar(true)
    .visible(false)
    .build()
    .map_err(|err| {
        AppError::internal(ErrorCode::Internal, "Failed to create Mini Mode window")
            .with_detail(err.to_string())
    })?;

    attach_hide_on_close(&mini_window);
    Ok(mini_window)
}

pub fn show_and_focus_main(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(WindowLabel::Main.as_str()) {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
    sync_monitor_visibility(app);
}

pub fn navigate_main_view(
    app: &AppHandle,
    section: MainSection,
    query: Option<String>,
) -> Result<(), AppError> {
    let trimmed_query = query
        .map(|q| q.trim().to_string())
        .filter(|q| !q.is_empty());

    let main_window = app
        .get_webview_window(WindowLabel::Main.as_str())
        .ok_or_else(|| {
            AppError::unavailable("Window 'main' is not available")
                .with_detail(format!("code={:?}", ErrorCode::Unavailable))
        })?;

    let _ = main_window.unminimize();
    main_window.show().map_err(|err| {
        AppError::internal(ErrorCode::Internal, "Failed to show main window")
            .with_detail(err.to_string())
    })?;
    let _ = main_window.set_focus();
    sync_monitor_visibility(app);

    MainNavigateEvent {
        section,
        query: trimmed_query,
    }
    .emit_to(app, WindowLabel::Main.as_str())
    .map_err(|err| {
        AppError::internal(ErrorCode::Internal, "Failed to emit main navigation event")
            .with_detail(err.to_string())
    })
}

pub fn hide_window(app: &AppHandle, label: WindowLabel) -> Result<(), AppError> {
    if label == WindowLabel::Palette {
        LAST_PALETTE_BLUR_MS.store(0, Ordering::Release);
    }

    let Some(window) = app.get_webview_window(label.as_str()) else {
        if label == WindowLabel::Mini {
            sync_monitor_visibility(app);
            return Ok(());
        }
        return Err(
            AppError::unavailable(format!("Window '{}' is not available", label.as_str()))
                .with_detail(format!("code={:?}", ErrorCode::Unavailable)),
        );
    };

    window.hide().map_err(|err| {
        AppError::internal(ErrorCode::Internal, "Failed to hide window")
            .with_detail(err.to_string())
    })?;

    if label == WindowLabel::Palette {
        LAST_PALETTE_BLUR_MS.store(0, Ordering::Release);
    }
    sync_monitor_visibility(app);

    Ok(())
}

pub fn toggle_window(app: &AppHandle, label: WindowLabel) -> Result<bool, AppError> {
    let window = match label {
        WindowLabel::Mini => ensure_mini_window(app)?,
        WindowLabel::Main | WindowLabel::Palette => {
            app.get_webview_window(label.as_str()).ok_or_else(|| {
                AppError::unavailable(format!("Window '{}' is not available", label.as_str()))
                    .with_detail(format!("code={:?}", ErrorCode::Unavailable))
            })?
        }
    };

    if label == WindowLabel::Main && window.is_minimized().unwrap_or(false) {
        let _ = window.unminimize();
        window.show().map_err(|err| {
            AppError::internal(ErrorCode::Internal, "Failed to show window")
                .with_detail(err.to_string())
        })?;
        let _ = window.set_focus();
        sync_monitor_visibility(app);
        return Ok(true);
    }

    let is_visible = window.is_visible().map_err(|err| {
        AppError::internal(ErrorCode::Internal, "Failed to query window visibility")
            .with_detail(err.to_string())
    })?;

    if is_visible {
        window.hide().map_err(|err| {
            AppError::internal(ErrorCode::Internal, "Failed to hide window")
                .with_detail(err.to_string())
        })?;
        if label == WindowLabel::Palette {
            LAST_PALETTE_BLUR_MS.store(0, Ordering::Release);
        }
        sync_monitor_visibility(app);
        Ok(false)
    } else {
        if label == WindowLabel::Palette {
            let last_blur = LAST_PALETTE_BLUR_MS.load(Ordering::Acquire);
            if is_within_palette_blur_debounce(last_blur, monotonic_stamp_ms()) {
                LAST_PALETTE_BLUR_MS.store(0, Ordering::Release);
                return Ok(false);
            }
            LAST_PALETTE_BLUR_MS.store(0, Ordering::Release);
            let _ = window.center();
        }
        let _ = window.unminimize();
        window.show().map_err(|err| {
            AppError::internal(ErrorCode::Internal, "Failed to show window")
                .with_detail(err.to_string())
        })?;
        let _ = window.set_focus();

        if label == WindowLabel::Palette {
            let seq = next_palette_open_seq();
            let _ = PaletteOpenedEvent { seq }.emit_to(app, WindowLabel::Palette.as_str());
        }
        sync_monitor_visibility(app);
        Ok(true)
    }
}

pub fn attach_window_handlers(app: &AppHandle) {
    if let Some(main_window) = app.get_webview_window(WindowLabel::Main.as_str()) {
        clamp_main_window_to_work_area(&main_window);
        attach_hide_on_close(&main_window);
    }

    if let Some(mini_window) = app.get_webview_window(WindowLabel::Mini.as_str()) {
        attach_hide_on_close(&mini_window);
    }

    if let Some(palette_window) = app.get_webview_window(WindowLabel::Palette.as_str()) {
        let palette_clone = palette_window.clone();
        palette_window.on_window_event(move |event| match event {
            WindowEvent::CloseRequested { api, .. } => {
                api.prevent_close();
                let _ = palette_clone.hide();
                LAST_PALETTE_BLUR_MS.store(0, Ordering::Release);
            }
            WindowEvent::Focused(false) if palette_clone.is_visible().unwrap_or(false) => {
                LAST_PALETTE_BLUR_MS.store(monotonic_stamp_ms(), Ordering::Release);
                let _ = palette_clone.hide();
            }
            _ => {}
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palette_blur_debounce_ignores_unset_zero_sentinel_even_at_boot() {
        assert!(!is_within_palette_blur_debounce(0, 1));
        assert!(!is_within_palette_blur_debounce(0, 50));
        assert!(!is_within_palette_blur_debounce(0, 199));
        assert!(!is_within_palette_blur_debounce(0, 5_000));
    }

    #[test]
    fn palette_blur_debounce_suppresses_within_window_and_allows_after_threshold() {
        assert!(is_within_palette_blur_debounce(1, 1));
        assert!(is_within_palette_blur_debounce(1, 100));
        assert!(is_within_palette_blur_debounce(1, 200));
        assert!(!is_within_palette_blur_debounce(1, 201));
        assert!(!is_within_palette_blur_debounce(1_000, 1_200));
        assert!(is_within_palette_blur_debounce(1_000, 1_199));
    }

    #[test]
    fn monotonic_stamp_is_always_nonzero_and_monotonic() {
        let first = monotonic_stamp_ms();
        let second = monotonic_stamp_ms();
        assert!(first >= 1);
        assert!(second >= first);
    }

    #[test]
    fn palette_open_seq_increments_monotonically() {
        let first = next_palette_open_seq();
        let second = next_palette_open_seq();
        assert_eq!(second, first.wrapping_add(1));
    }

    #[test]
    fn main_section_serializes_in_kebab_case() {
        let pairs = [
            (MainSection::Monitor, "\"monitor\""),
            (MainSection::Power, "\"power\""),
            (MainSection::Processes, "\"processes\""),
            (MainSection::Hygiene, "\"hygiene\""),
            (MainSection::Audit, "\"audit\""),
            (MainSection::Settings, "\"settings\""),
        ];

        for (section, expected_json) in pairs {
            let serialized = serde_json::to_string(&section).unwrap();
            assert_eq!(serialized, expected_json);
            let parsed: MainSection = serde_json::from_str(&serialized).unwrap();
            assert_eq!(parsed, section);
        }
    }

    #[test]
    fn clamped_window_size_preserves_default_at_125_percent_and_fits_150_percent_work_area() {
        // 15.6" 1080p @ 125% scaling -> 1536x816 logical work area: keeps full 1200x720.
        assert_eq!(
            compute_clamped_window_size(1200.0, 720.0, 720.0, 480.0, 1536.0, 816.0),
            (1200.0, 720.0)
        );
        // 15.6" 1080p @ 100% scaling -> 1920x1032 logical work area: keeps full 1200x720.
        assert_eq!(
            compute_clamped_window_size(1200.0, 720.0, 720.0, 480.0, 1920.0, 1032.0),
            (1200.0, 720.0)
        );
        // 15.6" 1080p @ 150% scaling -> 1280x672 logical work area: fits comfortably above taskbar.
        assert_eq!(
            compute_clamped_window_size(1200.0, 720.0, 720.0, 480.0, 1280.0, 672.0),
            (1200.0, 648.0)
        );
        // Very compact display -> clamps smoothly down to minimum bounds.
        assert_eq!(
            compute_clamped_window_size(1200.0, 720.0, 720.0, 480.0, 800.0, 500.0),
            (776.0, 480.0)
        );
    }
}
