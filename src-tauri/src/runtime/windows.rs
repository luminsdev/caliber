use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering};
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{
    AppHandle, LogicalSize, Manager, Monitor, PhysicalPosition, Position, Size, Webview,
    WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent, window::Color,
};
use tauri_specta::Event;

use crate::core::atomic_io::{atomic_write_json, ensure_path_not_reparse};
use crate::core::config::ThemeMode;
use crate::core::error::{AppError, ErrorCode};
use crate::ipc::events::{
    AuditLogSnapshotEvent, ConfigUpdatedEvent, HotkeyStatusUpdatedEvent, MainNavigateEvent,
    MiniOverlayStateEvent, ModuleHealthEvent, MonitorIncidentsEvent, PaletteOpenedEvent,
    PowerStateEvent, SessionStateEvent, WindowVisibilityEvent,
};
use crate::runtime::hotkeys::{
    mini_click_through_hotkey_label, register_mini_click_through_hotkey,
    unregister_mini_click_through_hotkey,
};
use crate::runtime::state::AppRuntime;

const PALETTE_BLUR_DEBOUNCE_MS: u64 = 200;
const PALETTE_IDLE_DESTROY_TIMEOUT: Duration = Duration::from_secs(5 * 60);
const MAIN_SUSPEND_DELAY: Duration = Duration::from_secs(10);
const WINDOW_DESTROY_WAIT_TIMEOUT: Duration = Duration::from_secs(2);
const PALETTE_LOGICAL_WIDTH: f64 = 640.0;
const PALETTE_LOGICAL_HEIGHT: f64 = 420.0;
const MAIN_DEFAULT_WIDTH: f64 = 1200.0;
const MAIN_DEFAULT_HEIGHT: f64 = 720.0;
const MAIN_MIN_WIDTH: f64 = 720.0;
const MAIN_MIN_HEIGHT: f64 = 480.0;
const MINI_DEFAULT_WIDTH: f64 = 664.0;
const MINI_DEFAULT_HEIGHT: f64 = 64.0;
/// Default width before Mini Mode showed power and used/total memory. A saved width equal to it
/// means the pill was never resized, so it follows the current default.
const MINI_PREVIOUS_DEFAULT_WIDTH: u32 = 560;
const MINI_MIN_WIDTH: f64 = 500.0;
const MINI_MAX_WIDTH: f64 = 820.0;
const MINI_MIN_HEIGHT: f64 = 56.0;
const MINI_MAX_HEIGHT: f64 = 64.0;
const MINI_DEFAULT_OFFSET: f64 = 24.0;
const MINI_BOUNDS_SAVE_DEBOUNCE_MS: u64 = 400;
const WORK_AREA_MARGIN: f64 = 24.0;

const DARK_CHASSIS_COLOR: Color = Color(10, 10, 12, 255);
const LIGHT_CHASSIS_COLOR: Color = Color(242, 242, 244, 255);

#[derive(Debug, Clone, Copy, PartialEq)]
struct MonitorRect {
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    work_x: i32,
    work_y: i32,
    work_width: u32,
    work_height: u32,
    scale_factor: f64,
}

impl MonitorRect {
    fn from_tauri(monitor: &Monitor) -> Option<Self> {
        let scale_factor = monitor.scale_factor();
        if !scale_factor.is_finite() || scale_factor <= 0.0 {
            return None;
        }
        let pos = monitor.position();
        let size = monitor.size();
        let work = monitor.work_area();
        if size.width == 0 || size.height == 0 || work.size.width == 0 || work.size.height == 0 {
            return None;
        }
        Some(Self {
            x: pos.x,
            y: pos.y,
            width: size.width,
            height: size.height,
            work_x: work.position.x,
            work_y: work.position.y,
            work_width: work.size.width,
            work_height: work.size.height,
            scale_factor,
        })
    }

    fn contains_point(&self, px: f64, py: f64) -> bool {
        let left = f64::from(self.x);
        let top = f64::from(self.y);
        let right = left + f64::from(self.width);
        let bottom = top + f64::from(self.height);
        px >= left && px < right && py >= top && py < bottom
    }

    fn distance_sq_to_center(&self, px: f64, py: f64) -> f64 {
        let cx = f64::from(self.x) + f64::from(self.width) / 2.0;
        let cy = f64::from(self.y) + f64::from(self.height) / 2.0;
        let dx = px - cx;
        let dy = py - cy;
        dx * dx + dy * dy
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct MiniWindowBounds {
    x: i32,
    y: i32,
    width: u32,
}

fn find_monitor_for_point(px: f64, py: f64, monitors: &[MonitorRect]) -> Option<&MonitorRect> {
    monitors
        .iter()
        .find(|m| m.contains_point(px, py))
        .or_else(|| {
            monitors.iter().min_by(|a, b| {
                a.distance_sq_to_center(px, py)
                    .total_cmp(&b.distance_sq_to_center(px, py))
            })
        })
}

fn compute_centered_palette_position(
    cursor_x: f64,
    cursor_y: f64,
    monitors: &[MonitorRect],
) -> Option<(i32, i32)> {
    let monitor = find_monitor_for_point(cursor_x, cursor_y, monitors)?;
    let scale = monitor.scale_factor;
    if !scale.is_finite() || scale <= 0.0 {
        return None;
    }

    let palette_w = (PALETTE_LOGICAL_WIDTH * scale).round() as i64;
    let palette_h = (PALETTE_LOGICAL_HEIGHT * scale).round() as i64;
    let work_x = i64::from(monitor.work_x);
    let work_y = i64::from(monitor.work_y);
    let work_w = i64::from(monitor.work_width);
    let work_h = i64::from(monitor.work_height);

    let max_x = work_x + (work_w - palette_w).max(0);
    let max_y = work_y + (work_h - palette_h).max(0);
    let centered_x = work_x + (work_w - palette_w) / 2;
    let centered_y = work_y + (work_h - palette_h) / 2;

    let clamped_x = centered_x.clamp(work_x, max_x);
    let clamped_y = centered_y.clamp(work_y, max_y);
    Some((
        i32::try_from(clamped_x).unwrap_or(monitor.work_x),
        i32::try_from(clamped_y).unwrap_or(monitor.work_y),
    ))
}

fn clamp_mini_window_bounds(
    saved: Option<MiniWindowBounds>,
    monitors: &[MonitorRect],
) -> Option<(i32, i32, f64)> {
    // The top left corner of the main display is always the origin of the desktop.
    let (x, y) = saved.map_or((0, 0), |bounds| (bounds.x, bounds.y));
    let monitor = find_monitor_for_point(f64::from(x), f64::from(y), monitors)?;
    let scale = monitor.scale_factor;
    if !scale.is_finite() || scale <= 0.0 {
        return None;
    }

    let work_logical_w = (f64::from(monitor.work_width) / scale).max(1.0);
    let min_allowed_w = MINI_MIN_WIDTH.min(work_logical_w);
    let max_allowed_w = MINI_MAX_WIDTH.min(work_logical_w).max(min_allowed_w);
    let requested_w = saved
        .filter(|b| b.width != MINI_PREVIOUS_DEFAULT_WIDTH)
        .map_or(MINI_DEFAULT_WIDTH, |b| f64::from(b.width));
    let logical_w = requested_w.clamp(min_allowed_w, max_allowed_w).round();

    let phys_w = (logical_w * scale).round() as i64;
    let phys_h = (MINI_DEFAULT_HEIGHT * scale).round() as i64;
    let work_x = i64::from(monitor.work_x);
    let work_y = i64::from(monitor.work_y);
    let work_w = i64::from(monitor.work_width);
    let work_h = i64::from(monitor.work_height);

    let default_offset_px = (MINI_DEFAULT_OFFSET * scale).round() as i64;
    let desired_x = saved.map_or(work_x + default_offset_px, |b| i64::from(b.x));
    let desired_y = saved.map_or(work_y + default_offset_px, |b| i64::from(b.y));

    let max_x = work_x + (work_w - phys_w).max(0);
    let max_y = work_y + (work_h - phys_h).max(0);
    let clamped_x = desired_x.clamp(work_x, max_x);
    let clamped_y = desired_y.clamp(work_y, max_y);

    Some((
        i32::try_from(clamped_x).unwrap_or(monitor.work_x),
        i32::try_from(clamped_y).unwrap_or(monitor.work_y),
        logical_w,
    ))
}

fn load_mini_window_bounds(path: &Path) -> Option<MiniWindowBounds> {
    if ensure_path_not_reparse(path, true, ErrorCode::ConfigIo).is_err() {
        return None;
    }
    let raw = fs::read_to_string(path).ok()?;
    let parsed: MiniWindowBounds = serde_json::from_str(&raw).ok()?;
    Some(parsed)
}

fn save_mini_window_bounds(path: &Path, bounds: MiniWindowBounds) {
    if let Err(err) = ensure_path_not_reparse(path, true, ErrorCode::ConfigIo) {
        tracing::warn!(error = %err, "Refusing to save Mini Mode bounds to non-regular path");
        return;
    }
    if let Err(err) = atomic_write_json(path, &bounds, ErrorCode::ConfigIo) {
        tracing::warn!(error = %err, "Failed to persist Mini Mode window bounds");
    }
}

fn collect_monitor_rects(app: &AppHandle) -> Vec<MonitorRect> {
    let mut rects: Vec<MonitorRect> = app
        .available_monitors()
        .unwrap_or_default()
        .iter()
        .filter_map(MonitorRect::from_tauri)
        .collect();
    if rects.is_empty()
        && let Some(primary) = app.primary_monitor().ok().flatten()
        && let Some(rect) = MonitorRect::from_tauri(&primary)
    {
        rects.push(rect);
    }
    rects
}

fn center_palette_on_cursor_monitor(window: &WebviewWindow) {
    let monitors = collect_monitor_rects(window.app_handle());
    let cursor = window.cursor_position().ok();
    if let Some(pos) = cursor
        && let Some((x, y)) = compute_centered_palette_position(pos.x, pos.y, &monitors)
        && window
            .set_position(Position::Physical(PhysicalPosition::new(x, y)))
            .is_ok()
    {
        return;
    }
    let _ = window.center();
}

fn chassis_color_for_tauri_theme(theme: Option<tauri::Theme>) -> Color {
    match theme {
        Some(tauri::Theme::Light) => LIGHT_CHASSIS_COLOR,
        _ => DARK_CHASSIS_COLOR,
    }
}

pub fn apply_main_window_theme(app: &AppHandle, theme: ThemeMode) {
    let Some(window) = app.get_webview_window(WindowLabel::Main.as_str()) else {
        return;
    };
    let bg_color = match theme {
        ThemeMode::Dark => {
            let _ = window.set_theme(Some(tauri::Theme::Dark));
            DARK_CHASSIS_COLOR
        }
        ThemeMode::Light => {
            let _ = window.set_theme(Some(tauri::Theme::Light));
            LIGHT_CHASSIS_COLOR
        }
        ThemeMode::System => {
            let _ = window.set_theme(None);
            chassis_color_for_tauri_theme(window.theme().ok())
        }
    };
    if let Err(err) = window.set_background_color(Some(bg_color)) {
        tracing::debug!(error = %err, "Failed to apply main window background color");
    }
}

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

struct DestroyBarrier {
    destroying: Mutex<bool>,
    cvar: Condvar,
}

impl DestroyBarrier {
    const fn new() -> Self {
        Self {
            destroying: Mutex::new(false),
            cvar: Condvar::new(),
        }
    }

    fn begin_destroy(&self) -> bool {
        let mut destroying = self.destroying.lock().unwrap_or_else(|poisoned| {
            tracing::error!("DestroyBarrier lock poisoned; recovering");
            poisoned.into_inner()
        });
        if *destroying {
            return false;
        }
        *destroying = true;
        true
    }

    fn finish_destroy(&self) {
        let mut destroying = self.destroying.lock().unwrap_or_else(|poisoned| {
            tracing::error!("DestroyBarrier lock poisoned; recovering");
            poisoned.into_inner()
        });
        *destroying = false;
        self.cvar.notify_all();
    }

    fn is_destroying(&self) -> bool {
        let destroying = self.destroying.lock().unwrap_or_else(|poisoned| {
            tracing::error!("DestroyBarrier lock poisoned; recovering");
            poisoned.into_inner()
        });
        *destroying
    }

    fn wait_until_idle(&self, timeout: Duration) -> bool {
        let destroying = self.destroying.lock().unwrap_or_else(|poisoned| {
            tracing::error!("DestroyBarrier lock poisoned; recovering");
            poisoned.into_inner()
        });
        match self
            .cvar
            .wait_timeout_while(destroying, timeout, |in_flight| *in_flight)
        {
            Ok((guard, _)) => !*guard,
            Err(poisoned) => {
                tracing::error!("DestroyBarrier condvar lock poisoned; recovering");
                let (guard, _) = poisoned.into_inner();
                !*guard
            }
        }
    }
}

/// Serializes lazy creation and teardown of the `"mini"` WebviewWindow so concurrent
/// toggles never collide with `WebviewLabelAlreadyExists`. Never lock this on the
/// Windows main UI thread or inside `WindowEvent` handlers.
static MINI_WINDOW_LOCK: Mutex<()> = Mutex::new(());

/// Serializes lazy creation, show/hide, and idle teardown of the `"palette"`
/// WebviewWindow. Never lock this on the Windows main UI thread or inside
/// `WindowEvent` handlers.
static PALETTE_WINDOW_LOCK: Mutex<()> = Mutex::new(());

/// Whether clicks currently pass through Mini Mode. Each opening of the window starts with
/// `false`, so the pill can always be moved and closed first.
static MINI_CLICK_THROUGH: AtomicBool = AtomicBool::new(false);

static MINI_DESTROY_BARRIER: DestroyBarrier = DestroyBarrier::new();
static PALETTE_DESTROY_BARRIER: DestroyBarrier = DestroyBarrier::new();

static MONOTONIC_EPOCH: OnceLock<Instant> = OnceLock::new();

/// Monotonic timestamp (ms + 1; `0` means no active blur-hide) recorded when a
/// visible Command Palette loses focus and hides itself.
static LAST_PALETTE_BLUR_MS: AtomicU64 = AtomicU64::new(0);

/// Monotonic generation counter invalidating stale Command Palette idle-teardown timers.
static PALETTE_IDLE_GEN: AtomicU64 = AtomicU64::new(0);
static PALETTE_IDLE_TASK: Mutex<Option<tauri::async_runtime::JoinHandle<()>>> = Mutex::new(None);

/// Monotonic generation counter invalidating stale `main` WebView2 tray-suspend timers.
static MAIN_SUSPEND_GEN: AtomicU64 = AtomicU64::new(0);
static MAIN_SUSPEND_TASK: Mutex<Option<tauri::async_runtime::JoinHandle<()>>> = Mutex::new(None);

/// Monotonic sequence counter for `PaletteOpenedEvent`.
static PALETTE_OPEN_SEQ: AtomicU32 = AtomicU32::new(0);

/// Pending debounced Mini Mode window bounds awaiting persistence.
static PENDING_MINI_BOUNDS: Mutex<Option<(u64, MiniWindowBounds)>> = Mutex::new(None);
static MINI_BOUNDS_WRITE_LOCK: Mutex<()> = Mutex::new(());
static MINI_BOUNDS_SAVE_GEN: AtomicU64 = AtomicU64::new(0);
static MINI_BOUNDS_LAST_WRITTEN_GEN: AtomicU64 = AtomicU64::new(0);
static MINI_BOUNDS_FLUSH_SCHEDULED: AtomicBool = AtomicBool::new(false);

/// Tracks whether the `main` and `mini` windows were actively visible on the previous
/// visibility sync so hidden/minimized <-> restored transitions emit `WindowVisibilityEvent`
/// (pausing background polling reliably on WebView2 where `ShowWindow(SW_HIDE)` may not
/// flip `document.visibilityState`) and resync missed state to `main`.
static MAIN_ACTIVELY_VISIBLE: AtomicBool = AtomicBool::new(false);
static MINI_ACTIVELY_VISIBLE: AtomicBool = AtomicBool::new(false);

/// Bitmask of event categories skipped while `main` was hidden or minimized so
/// restoring `main` resynchronizes only stale state without spamming hidden renderers.
pub(crate) const MAIN_MISSED_BOOTSTRAP: u8 = 1 << 0;
pub(crate) const MAIN_MISSED_POWER: u8 = 1 << 1;
pub(crate) const MAIN_MISSED_AUDIT: u8 = 1 << 2;
pub(crate) const MAIN_MISSED_INCIDENTS: u8 = 1 << 3;
pub(crate) const MAIN_MISSED_ALL: u8 =
    MAIN_MISSED_BOOTSTRAP | MAIN_MISSED_POWER | MAIN_MISSED_AUDIT | MAIN_MISSED_INCIDENTS;

#[derive(Debug, Default)]
struct MissedEventMask {
    bits: AtomicU8,
}

impl MissedEventMask {
    const fn new() -> Self {
        Self {
            bits: AtomicU8::new(0),
        }
    }

    fn mark(&self, mask: u8) {
        if mask != 0 {
            self.bits.fetch_or(mask, Ordering::AcqRel);
        }
    }

    fn take(&self) -> u8 {
        self.bits.swap(0, Ordering::AcqRel)
    }
}

static MAIN_MISSED_EVENTS: MissedEventMask = MissedEventMask::new();

pub(crate) fn mark_main_missed_events(mask: u8) {
    MAIN_MISSED_EVENTS.mark(mask);
}

fn take_main_missed_events() -> u8 {
    MAIN_MISSED_EVENTS.take()
}

fn resync_main_window_state(app: &AppHandle, missed_mask: u8) {
    if missed_mask == 0 {
        return;
    }
    if !is_window_actively_visible(app, WindowLabel::Main) {
        mark_main_missed_events(missed_mask);
        return;
    }
    let Some(runtime) = app.try_state::<AppRuntime>() else {
        return;
    };

    if missed_mask & MAIN_MISSED_BOOTSTRAP != 0
        && let Ok(snapshot) = runtime.bootstrap()
    {
        let _ = ConfigUpdatedEvent {
            config: snapshot.config,
        }
        .emit_to(app, WindowLabel::Main.as_str());
        let _ = HotkeyStatusUpdatedEvent {
            status: snapshot.hotkey_status,
        }
        .emit_to(app, WindowLabel::Main.as_str());
        let _ = SessionStateEvent {
            session: snapshot.session,
        }
        .emit_to(app, WindowLabel::Main.as_str());
        for status in snapshot.modules {
            let _ = ModuleHealthEvent {
                module: status.id,
                health: status.health,
            }
            .emit_to(app, WindowLabel::Main.as_str());
        }
    }

    if missed_mask & MAIN_MISSED_POWER != 0
        && let Some(power_snapshot) = runtime.cached_power_snapshot()
    {
        let _ = PowerStateEvent {
            snapshot: power_snapshot,
        }
        .emit_to(app, WindowLabel::Main.as_str());
    }

    if missed_mask & MAIN_MISSED_INCIDENTS != 0 {
        let incidents = runtime.cached_monitor_incidents();
        let _ = MonitorIncidentsEvent { incidents }.emit_to(app, WindowLabel::Main.as_str());
    }

    if missed_mask & MAIN_MISSED_AUDIT != 0
        && let Ok(entries) = runtime.list_audit_entries(100)
    {
        let _ = AuditLogSnapshotEvent { entries }.emit_to(app, WindowLabel::Main.as_str());
    }
}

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

fn should_destroy_idle_palette(current_gen: u64, expected_gen: u64, is_visible: bool) -> bool {
    current_gen == expected_gen && !is_visible
}

fn should_suspend_hidden_main(
    current_gen: u64,
    expected_gen: u64,
    is_actively_visible: bool,
) -> bool {
    current_gen == expected_gen && !is_actively_visible
}

pub(crate) fn cancel_main_suspend() {
    let mut task = MAIN_SUSPEND_TASK.lock().unwrap_or_else(|poisoned| {
        tracing::error!("MAIN_SUSPEND_TASK lock poisoned; recovering");
        poisoned.into_inner()
    });
    MAIN_SUSPEND_GEN.fetch_add(1, Ordering::AcqRel);
    if let Some(handle) = task.take() {
        handle.abort();
    }
}

fn schedule_main_suspend(app: &AppHandle) {
    let mut task = MAIN_SUSPEND_TASK.lock().unwrap_or_else(|poisoned| {
        tracing::error!("MAIN_SUSPEND_TASK lock poisoned; recovering");
        poisoned.into_inner()
    });
    let expected_gen = MAIN_SUSPEND_GEN
        .fetch_add(1, Ordering::AcqRel)
        .wrapping_add(1);
    let app_handle = app.clone();
    let handle = tauri::async_runtime::spawn(async move {
        tokio::time::sleep(MAIN_SUSPEND_DELAY).await;
        if MAIN_SUSPEND_GEN.load(Ordering::Acquire) != expected_gen {
            return;
        }
        let ui_handle = app_handle.clone();
        let _ = app_handle.run_on_main_thread(move || {
            let visible = is_window_actively_visible(&ui_handle, WindowLabel::Main);
            if !should_suspend_hidden_main(
                MAIN_SUSPEND_GEN.load(Ordering::Acquire),
                expected_gen,
                visible,
            ) {
                return;
            }
            if let Some(main_win) = ui_handle.get_webview_window(WindowLabel::Main.as_str()) {
                crate::core::platform::webview::try_suspend_webview(&main_win);
            }
        });
    });

    if let Some(previous) = task.replace(handle) {
        previous.abort();
    }
}

fn set_webview_visibility(window: &WebviewWindow, visible: bool) {
    let webview: &Webview = window.as_ref();
    let result = if visible {
        webview.show()
    } else {
        webview.hide()
    };
    if let Err(err) = result {
        tracing::debug!(
            window = window.label(),
            visible,
            error = %err,
            "Failed to synchronize WebView2 controller visibility"
        );
    }
}

fn show_webview_window(window: &WebviewWindow) -> tauri::Result<()> {
    if window.label() == WindowLabel::Main.as_str() {
        cancel_main_suspend();
    }
    let _ = window.unminimize();
    // Resume and reveal the WebView2 controller before the parent HWND so restoration never flashes blank.
    crate::core::platform::webview::resume_webview(window);
    set_webview_visibility(window, true);
    window.show()
}

fn hide_webview_window(window: &WebviewWindow) -> tauri::Result<()> {
    // Hide the parent HWND before the WebView2 child so dismissal never exposes an empty frame.
    let result = window.hide();
    set_webview_visibility(window, false);
    result
}

pub fn hide_main_webview_if_hidden(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(WindowLabel::Main.as_str())
        && !is_window_actively_visible(app, WindowLabel::Main)
    {
        set_webview_visibility(&window, false);
        schedule_main_suspend(app);
    }
}

pub(crate) fn hide_window_for_quit(window: &WebviewWindow) {
    let _ = hide_webview_window(window);
}

pub(crate) fn cancel_palette_idle_destroy() {
    let mut task = PALETTE_IDLE_TASK.lock().unwrap_or_else(|poisoned| {
        tracing::error!("PALETTE_IDLE_TASK lock poisoned; recovering");
        poisoned.into_inner()
    });
    PALETTE_IDLE_GEN.fetch_add(1, Ordering::AcqRel);
    if let Some(handle) = task.take() {
        handle.abort();
    }
}

fn destroy_palette_if_idle(app: &AppHandle, expected_gen: u64) {
    let _guard = PALETTE_WINDOW_LOCK.lock().unwrap_or_else(|poisoned| {
        tracing::error!("PALETTE_WINDOW_LOCK poisoned; recovering");
        poisoned.into_inner()
    });
    if PALETTE_IDLE_GEN.load(Ordering::Acquire) != expected_gen {
        return;
    }
    let Some(window) = app.get_webview_window(WindowLabel::Palette.as_str()) else {
        return;
    };
    let is_visible = window.is_visible().unwrap_or(false);
    if !should_destroy_idle_palette(
        PALETTE_IDLE_GEN.load(Ordering::Acquire),
        expected_gen,
        is_visible,
    ) {
        return;
    }
    if !PALETTE_DESTROY_BARRIER.begin_destroy() {
        return;
    }
    set_webview_visibility(&window, false);
    if let Err(err) = window.destroy() {
        PALETTE_DESTROY_BARRIER.finish_destroy();
        tracing::warn!(error = %err, "Failed to destroy idle Command Palette window");
    } else {
        tracing::debug!("Destroyed idle Command Palette window after inactivity");
    }
}

fn schedule_palette_idle_destroy(app: &AppHandle) {
    let mut task = PALETTE_IDLE_TASK.lock().unwrap_or_else(|poisoned| {
        tracing::error!("PALETTE_IDLE_TASK lock poisoned; recovering");
        poisoned.into_inner()
    });
    let expected_gen = PALETTE_IDLE_GEN
        .fetch_add(1, Ordering::AcqRel)
        .wrapping_add(1);
    let app_handle = app.clone();
    let handle = tauri::async_runtime::spawn(async move {
        tokio::time::sleep(PALETTE_IDLE_DESTROY_TIMEOUT).await;
        if PALETTE_IDLE_GEN.load(Ordering::Acquire) != expected_gen {
            return;
        }
        let blocking_handle = app_handle.clone();
        let _ = tauri::async_runtime::spawn_blocking(move || {
            destroy_palette_if_idle(&blocking_handle, expected_gen);
        })
        .await;
    });

    if let Some(previous) = task.replace(handle) {
        previous.abort();
    }
}

pub fn is_window_actively_visible(app: &AppHandle, label: WindowLabel) -> bool {
    if (label == WindowLabel::Mini && MINI_DESTROY_BARRIER.is_destroying())
        || (label == WindowLabel::Palette && PALETTE_DESTROY_BARRIER.is_destroying())
    {
        return false;
    }
    app.get_webview_window(label.as_str())
        .is_some_and(|w| w.is_visible().unwrap_or(false) && !w.is_minimized().unwrap_or(false))
}

/// Visibility of `main` at the last sync. Unlike [`is_window_actively_visible`] this never waits
/// for the main thread, so work that the main thread may be waiting for can call it.
pub(crate) fn main_was_actively_visible() -> bool {
    MAIN_ACTIVELY_VISIBLE.load(Ordering::Acquire)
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
        if main_visible {
            cancel_main_suspend();
            if let Some(main_win) = app.get_webview_window(WindowLabel::Main.as_str()) {
                crate::core::platform::webview::resume_webview(&main_win);
                set_webview_visibility(&main_win, true);
            }
            let _ =
                WindowVisibilityEvent { visible: true }.emit_to(app, WindowLabel::Main.as_str());
        } else {
            let _ =
                WindowVisibilityEvent { visible: false }.emit_to(app, WindowLabel::Main.as_str());
            if let Some(main_win) = app.get_webview_window(WindowLabel::Main.as_str()) {
                set_webview_visibility(&main_win, false);
            }
            schedule_main_suspend(app);
        }
    }
    if mini_visible != was_mini_visible {
        if mini_visible {
            let _ =
                WindowVisibilityEvent { visible: true }.emit_to(app, WindowLabel::Mini.as_str());
        } else if app.get_webview_window(WindowLabel::Mini.as_str()).is_some()
            && !MINI_DESTROY_BARRIER.is_destroying()
        {
            let _ =
                WindowVisibilityEvent { visible: false }.emit_to(app, WindowLabel::Mini.as_str());
        }
        crate::runtime::tray::sync_tray_state(app);
    }

    let any_visible = main_visible || mini_visible;
    if let Some(runtime) = app.try_state::<AppRuntime>() {
        runtime.monitor().set_ui_consumers_visible(any_visible);
    }

    if main_visible && !was_main_visible {
        let missed = take_main_missed_events();
        if missed != 0 {
            let resync_handle = app.clone();
            tauri::async_runtime::spawn_blocking(move || {
                resync_main_window_state(&resync_handle, missed);
            });
        }
    }
}

fn attach_main_window_handlers(window: &WebviewWindow) {
    let window_clone = window.clone();
    window.on_window_event(move |event| match event {
        WindowEvent::CloseRequested { api, .. } => {
            api.prevent_close();
            let _ = hide_webview_window(&window_clone);
            sync_monitor_visibility(window_clone.app_handle());
        }
        WindowEvent::Resized(_) => {
            sync_monitor_visibility(window_clone.app_handle());
        }
        WindowEvent::ThemeChanged(os_theme) => {
            if let Some(runtime) = window_clone.app_handle().try_state::<AppRuntime>()
                && runtime.current_theme() == ThemeMode::System
                && let Err(err) = window_clone
                    .set_background_color(Some(chassis_color_for_tauri_theme(Some(*os_theme))))
            {
                tracing::debug!(
                    error = %err,
                    "Failed to update main window background color on OS theme change"
                );
            }
        }
        _ => {}
    });
}

fn write_mini_window_bounds_serialized(path: &Path, gen_id: u64, bounds: MiniWindowBounds) {
    let _write_guard = MINI_BOUNDS_WRITE_LOCK.lock().unwrap_or_else(|poisoned| {
        tracing::error!("MINI_BOUNDS_WRITE_LOCK poisoned; recovering");
        poisoned.into_inner()
    });
    if gen_id < MINI_BOUNDS_LAST_WRITTEN_GEN.load(Ordering::Acquire) {
        return;
    }
    save_mini_window_bounds(path, bounds);
    MINI_BOUNDS_LAST_WRITTEN_GEN.store(gen_id, Ordering::Release);
}

fn queue_mini_window_bounds(window: &WebviewWindow) -> Option<u64> {
    if !window.is_visible().unwrap_or(false) || window.is_minimized().unwrap_or(false) {
        return None;
    }
    let Ok(pos) = window.outer_position() else {
        return None;
    };
    if pos.x <= -30_000 || pos.y <= -30_000 {
        return None;
    }
    let Ok(size) = window.inner_size() else {
        return None;
    };
    let scale = window.scale_factor().unwrap_or(1.0);
    if !scale.is_finite() || scale <= 0.0 {
        return None;
    }
    let logical_w = (f64::from(size.width) / scale)
        .clamp(MINI_MIN_WIDTH, MINI_MAX_WIDTH)
        .round() as u32;
    let bounds = MiniWindowBounds {
        x: pos.x,
        y: pos.y,
        width: logical_w,
    };

    let gen_id = {
        let mut pending = PENDING_MINI_BOUNDS.lock().unwrap_or_else(|poisoned| {
            tracing::error!("PENDING_MINI_BOUNDS poisoned; recovering");
            poisoned.into_inner()
        });
        let next_gen = MINI_BOUNDS_SAVE_GEN
            .fetch_add(1, Ordering::AcqRel)
            .wrapping_add(1);
        *pending = Some((next_gen, bounds));
        next_gen
    };
    Some(gen_id)
}

pub(crate) fn capture_mini_window_bounds_if_open(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(WindowLabel::Mini.as_str()) {
        let _ = queue_mini_window_bounds(&window);
    }
}

fn record_mini_window_bounds(window: &WebviewWindow) {
    if queue_mini_window_bounds(window).is_none() {
        return;
    }
    if MINI_BOUNDS_FLUSH_SCHEDULED
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_ok()
    {
        let app = window.app_handle().clone();
        tauri::async_runtime::spawn_blocking(move || {
            loop {
                let target_gen = MINI_BOUNDS_SAVE_GEN.load(Ordering::Acquire);
                std::thread::sleep(Duration::from_millis(MINI_BOUNDS_SAVE_DEBOUNCE_MS));
                if MINI_BOUNDS_SAVE_GEN.load(Ordering::Acquire) != target_gen {
                    continue;
                }
                flush_pending_mini_bounds_sync(&app);
                MINI_BOUNDS_FLUSH_SCHEDULED.store(false, Ordering::Release);
                if MINI_BOUNDS_SAVE_GEN.load(Ordering::Acquire) != target_gen
                    && MINI_BOUNDS_FLUSH_SCHEDULED
                        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                        .is_ok()
                {
                    continue;
                }
                break;
            }
        });
    }
}

pub(crate) fn flush_pending_mini_bounds_sync(app: &AppHandle) {
    let entry = {
        let mut pending = PENDING_MINI_BOUNDS.lock().unwrap_or_else(|poisoned| {
            tracing::error!("PENDING_MINI_BOUNDS poisoned; recovering");
            poisoned.into_inner()
        });
        pending.take()
    };
    let Some((gen_id, bounds)) = entry else {
        return;
    };
    let Some(runtime) = app.try_state::<AppRuntime>() else {
        return;
    };
    let path = runtime.mini_window_state_path().to_path_buf();
    write_mini_window_bounds_serialized(&path, gen_id, bounds);
}

fn flush_pending_mini_bounds(app: &AppHandle) {
    let entry = {
        let mut pending = PENDING_MINI_BOUNDS.lock().unwrap_or_else(|poisoned| {
            tracing::error!("PENDING_MINI_BOUNDS poisoned; recovering");
            poisoned.into_inner()
        });
        pending.take()
    };
    let Some((gen_id, bounds)) = entry else {
        return;
    };
    let Some(runtime) = app.try_state::<AppRuntime>() else {
        return;
    };
    let path = runtime.mini_window_state_path().to_path_buf();
    tauri::async_runtime::spawn_blocking(move || {
        write_mini_window_bounds_serialized(&path, gen_id, bounds);
    });
}

fn clamp_existing_mini_window(app: &AppHandle, window: &WebviewWindow) {
    let monitors = collect_monitor_rects(app);
    if monitors.is_empty() {
        return;
    }
    let current_bounds = match (window.outer_position().ok(), window.inner_size().ok()) {
        (Some(pos), Some(size)) if pos.x > -30_000 && pos.y > -30_000 => {
            let scale = window.scale_factor().unwrap_or(1.0);
            if scale.is_finite() && scale > 0.0 {
                let width = (f64::from(size.width) / scale)
                    .clamp(MINI_MIN_WIDTH, MINI_MAX_WIDTH)
                    .round() as u32;
                Some(MiniWindowBounds {
                    x: pos.x,
                    y: pos.y,
                    width,
                })
            } else {
                None
            }
        }
        _ => None,
    };
    let saved = current_bounds.or_else(|| {
        app.try_state::<AppRuntime>()
            .and_then(|rt| load_mini_window_bounds(rt.mini_window_state_path()))
    });
    if let Some((x, y, width)) = clamp_mini_window_bounds(saved, &monitors) {
        let _ = window.set_size(Size::Logical(LogicalSize::new(width, MINI_DEFAULT_HEIGHT)));
        let _ = window.set_position(Position::Physical(PhysicalPosition::new(x, y)));
    }
}

fn attach_mini_window_handlers(window: &WebviewWindow) {
    let window_clone = window.clone();
    window.on_window_event(move |event| match event {
        WindowEvent::CloseRequested { .. } => {
            // Allow native destruction so the Mini Mode WebView2 renderer and transparent
            // swap chain are immediately reclaimed when dismissed.
            record_mini_window_bounds(&window_clone);
            flush_pending_mini_bounds(window_clone.app_handle());
            let _ = MINI_DESTROY_BARRIER.begin_destroy();
            let _ = hide_webview_window(&window_clone);
            sync_monitor_visibility(window_clone.app_handle());
        }
        WindowEvent::Destroyed => {
            // Before the barrier opens, so a waiting toggle registers the shortcut afterwards.
            MINI_CLICK_THROUGH.store(false, Ordering::Release);
            unregister_mini_click_through_hotkey(window_clone.app_handle());
            MINI_DESTROY_BARRIER.finish_destroy();
            sync_monitor_visibility(window_clone.app_handle());
        }
        WindowEvent::Moved(_) => {
            record_mini_window_bounds(&window_clone);
        }
        WindowEvent::Resized(_) => {
            record_mini_window_bounds(&window_clone);
            sync_monitor_visibility(window_clone.app_handle());
        }
        _ => {}
    });
}

fn destroy_mini_window(app: &AppHandle, window: &WebviewWindow) -> Result<(), AppError> {
    record_mini_window_bounds(window);
    flush_pending_mini_bounds(app);
    if !MINI_DESTROY_BARRIER.begin_destroy() {
        let _ = hide_webview_window(window);
        sync_monitor_visibility(app);
        return Ok(());
    }
    let _ = hide_webview_window(window);
    if let Err(err) = window.destroy() {
        MINI_DESTROY_BARRIER.finish_destroy();
        return Err(
            AppError::internal(ErrorCode::Internal, "Failed to close Mini Mode window")
                .with_detail(err.to_string()),
        );
    }
    sync_monitor_visibility(app);
    Ok(())
}

fn build_mini_window(app: &AppHandle) -> Result<WebviewWindow, AppError> {
    let saved_bounds = app
        .try_state::<AppRuntime>()
        .and_then(|runtime| load_mini_window_bounds(runtime.mini_window_state_path()));
    let monitors = collect_monitor_rects(app);
    let clamped = clamp_mini_window_bounds(saved_bounds, &monitors);
    let initial_width = clamped.map_or(MINI_DEFAULT_WIDTH, |(_, _, w)| w);

    let mini_window = WebviewWindowBuilder::new(
        app,
        WindowLabel::Mini.as_str(),
        WebviewUrl::App("index.html?window=mini".into()),
    )
    .title("Caliber Mini")
    .inner_size(initial_width, MINI_DEFAULT_HEIGHT)
    .min_inner_size(MINI_MIN_WIDTH, MINI_MIN_HEIGHT)
    .max_inner_size(MINI_MAX_WIDTH, MINI_MAX_HEIGHT)
    .resizable(true)
    .position(MINI_DEFAULT_OFFSET, MINI_DEFAULT_OFFSET)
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

    if let Some((x, y, _)) = clamped {
        let _ = mini_window.set_position(Position::Physical(PhysicalPosition::new(x, y)));
    }

    attach_mini_window_handlers(&mini_window);
    Ok(mini_window)
}

fn lock_mini_window() -> std::sync::MutexGuard<'static, ()> {
    MINI_WINDOW_LOCK.lock().unwrap_or_else(|poisoned| {
        tracing::error!("MINI_WINDOW_LOCK poisoned; recovering");
        poisoned.into_inner()
    })
}

/// Live state of the Mini Mode overlay, shared by the pill and the tray menu.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct MiniOverlayState {
    pub click_through: bool,
    /// The shortcut Caliber holds now. `None` when other apps own every candidate; the tray item
    /// still works.
    pub shortcut: Option<String>,
}

fn build_mini_overlay_state(click_through: bool, hotkey: Option<&str>) -> MiniOverlayState {
    MiniOverlayState {
        click_through,
        shortcut: hotkey.map(str::to_string),
    }
}

pub fn mini_overlay_state() -> MiniOverlayState {
    build_mini_overlay_state(
        MINI_CLICK_THROUGH.load(Ordering::Acquire),
        mini_click_through_hotkey_label(),
    )
}

/// Prepares a Mini Mode window that is about to be shown: clicks land on it, and the global
/// shortcut works for as long as the window lives.
fn prepare_mini_overlay(app: &AppHandle, window: &WebviewWindow) {
    if MINI_CLICK_THROUGH.swap(false, Ordering::AcqRel) {
        let _ = window.set_ignore_cursor_events(false);
    }
    register_mini_click_through_hotkey(app);
}

fn apply_mini_click_through(
    app: &AppHandle,
    decide: impl FnOnce(bool) -> bool,
) -> Result<MiniOverlayState, AppError> {
    let _guard = lock_mini_window();
    let window = app
        .get_webview_window(WindowLabel::Mini.as_str())
        .filter(|window| {
            !MINI_DESTROY_BARRIER.is_destroying() && window.is_visible().unwrap_or(false)
        })
        .ok_or_else(|| AppError::unavailable("Mini Mode is not open"))?;

    let enabled = decide(MINI_CLICK_THROUGH.load(Ordering::Acquire));
    window.set_ignore_cursor_events(enabled).map_err(|err| {
        AppError::internal(
            ErrorCode::Internal,
            "Failed to change how Mini Mode handles clicks",
        )
        .with_detail(err.to_string())
    })?;
    MINI_CLICK_THROUGH.store(enabled, Ordering::Release);

    let state = mini_overlay_state();
    let _ = MiniOverlayStateEvent {
        state: state.clone(),
    }
    .emit_to(app, WindowLabel::Mini.as_str());
    crate::runtime::tray::sync_tray_state(app);
    Ok(state)
}

pub fn set_mini_click_through(
    app: &AppHandle,
    enabled: bool,
) -> Result<MiniOverlayState, AppError> {
    apply_mini_click_through(app, |_| enabled)
}

pub fn toggle_mini_click_through(app: &AppHandle) -> Result<MiniOverlayState, AppError> {
    apply_mini_click_through(app, |current| !current)
}

fn show_prepared_mini_window_with<FShow, FUnregister, FDestroy, FFocus, FSync>(
    show: FShow,
    unregister_hotkey: FUnregister,
    destroy_window: FDestroy,
    focus_window: FFocus,
    sync_visibility: FSync,
) -> Result<bool, AppError>
where
    FShow: FnOnce() -> Result<(), String>,
    FUnregister: FnOnce(),
    FDestroy: FnOnce(),
    FFocus: FnOnce(),
    FSync: FnOnce(),
{
    if let Err(err) = show() {
        unregister_hotkey();
        destroy_window();
        return Err(
            AppError::internal(ErrorCode::Internal, "Failed to show Mini Mode window")
                .with_detail(err),
        );
    }
    focus_window();
    sync_visibility();
    Ok(true)
}

fn show_prepared_mini_window(app: &AppHandle, window: &WebviewWindow) -> Result<bool, AppError> {
    show_prepared_mini_window_with(
        || show_webview_window(window).map_err(|err| err.to_string()),
        || unregister_mini_click_through_hotkey(app),
        || {
            let _ = destroy_mini_window(app, window);
        },
        || {
            let _ = window.set_focus();
        },
        || sync_monitor_visibility(app),
    )
}

fn toggle_mini_window(app: &AppHandle) -> Result<bool, AppError> {
    let _guard = lock_mini_window();

    if !MINI_DESTROY_BARRIER.wait_until_idle(WINDOW_DESTROY_WAIT_TIMEOUT) {
        return Err(
            AppError::unavailable("Mini Mode is still closing; try again in a moment")
                .with_detail(format!("code={:?}", ErrorCode::Unavailable)),
        );
    }

    if let Some(existing) = app.get_webview_window(WindowLabel::Mini.as_str()) {
        if existing.is_visible().unwrap_or(false) {
            destroy_mini_window(app, &existing)?;
            return Ok(false);
        }
        clamp_existing_mini_window(app, &existing);
        prepare_mini_overlay(app, &existing);
        return show_prepared_mini_window(app, &existing);
    }

    let mini_window = build_mini_window(app)?;
    prepare_mini_overlay(app, &mini_window);
    show_prepared_mini_window(app, &mini_window)
}

fn attach_palette_window_handlers(palette_window: &WebviewWindow) {
    let palette_clone = palette_window.clone();
    palette_window.on_window_event(move |event| match event {
        WindowEvent::CloseRequested { api, .. } => {
            api.prevent_close();
            let _ = hide_webview_window(&palette_clone);
            LAST_PALETTE_BLUR_MS.store(0, Ordering::Release);
            schedule_palette_idle_destroy(palette_clone.app_handle());
        }
        WindowEvent::Focused(false) if palette_clone.is_visible().unwrap_or(false) => {
            LAST_PALETTE_BLUR_MS.store(monotonic_stamp_ms(), Ordering::Release);
            let _ = hide_webview_window(&palette_clone);
            schedule_palette_idle_destroy(palette_clone.app_handle());
        }
        WindowEvent::Destroyed => {
            cancel_palette_idle_destroy();
            PALETTE_DESTROY_BARRIER.finish_destroy();
        }
        _ => {}
    });
}

fn build_palette_window(app: &AppHandle) -> Result<WebviewWindow, AppError> {
    let palette_window = WebviewWindowBuilder::new(
        app,
        WindowLabel::Palette.as_str(),
        WebviewUrl::App("index.html?window=palette".into()),
    )
    .title("Caliber Command Palette")
    .inner_size(PALETTE_LOGICAL_WIDTH, PALETTE_LOGICAL_HEIGHT)
    .center()
    .resizable(false)
    .decorations(false)
    .transparent(true)
    .always_on_top(true)
    .skip_taskbar(true)
    .visible(false)
    .build()
    .map_err(|err| {
        AppError::internal(
            ErrorCode::Internal,
            "Failed to create Command Palette window",
        )
        .with_detail(err.to_string())
    })?;

    attach_palette_window_handlers(&palette_window);
    Ok(palette_window)
}

fn toggle_palette_window(app: &AppHandle) -> Result<bool, AppError> {
    let _guard = PALETTE_WINDOW_LOCK.lock().unwrap_or_else(|poisoned| {
        tracing::error!("PALETTE_WINDOW_LOCK poisoned; recovering");
        poisoned.into_inner()
    });

    if !PALETTE_DESTROY_BARRIER.wait_until_idle(WINDOW_DESTROY_WAIT_TIMEOUT) {
        return Err(
            AppError::unavailable("Command Palette is resetting; try again in a moment")
                .with_detail(format!("code={:?}", ErrorCode::Unavailable)),
        );
    }

    if let Some(existing) = app.get_webview_window(WindowLabel::Palette.as_str()) {
        let is_visible = existing.is_visible().map_err(|err| {
            AppError::internal(ErrorCode::Internal, "Failed to query window visibility")
                .with_detail(err.to_string())
        })?;
        if is_visible {
            hide_webview_window(&existing).map_err(|err| {
                AppError::internal(ErrorCode::Internal, "Failed to hide window")
                    .with_detail(err.to_string())
            })?;
            LAST_PALETTE_BLUR_MS.store(0, Ordering::Release);
            schedule_palette_idle_destroy(app);
            return Ok(false);
        }

        let last_blur = LAST_PALETTE_BLUR_MS.load(Ordering::Acquire);
        if is_within_palette_blur_debounce(last_blur, monotonic_stamp_ms()) {
            LAST_PALETTE_BLUR_MS.store(0, Ordering::Release);
            return Ok(false);
        }
        LAST_PALETTE_BLUR_MS.store(0, Ordering::Release);
        cancel_palette_idle_destroy();
        center_palette_on_cursor_monitor(&existing);
        if let Err(err) = show_webview_window(&existing) {
            schedule_palette_idle_destroy(app);
            return Err(
                AppError::internal(ErrorCode::Internal, "Failed to show window")
                    .with_detail(err.to_string()),
            );
        }
        let _ = existing.set_focus();
        let seq = next_palette_open_seq();
        let _ = PaletteOpenedEvent { seq }.emit_to(app, WindowLabel::Palette.as_str());
        return Ok(true);
    }

    let last_blur = LAST_PALETTE_BLUR_MS.load(Ordering::Acquire);
    if is_within_palette_blur_debounce(last_blur, monotonic_stamp_ms()) {
        LAST_PALETTE_BLUR_MS.store(0, Ordering::Release);
        return Ok(false);
    }
    LAST_PALETTE_BLUR_MS.store(0, Ordering::Release);
    cancel_palette_idle_destroy();

    let palette_window = build_palette_window(app)?;
    center_palette_on_cursor_monitor(&palette_window);
    if let Err(err) = show_webview_window(&palette_window) {
        schedule_palette_idle_destroy(app);
        return Err(AppError::internal(
            ErrorCode::Internal,
            "Failed to show Command Palette window",
        )
        .with_detail(err.to_string()));
    }
    let _ = palette_window.set_focus();
    let seq = next_palette_open_seq();
    let _ = PaletteOpenedEvent { seq }.emit_to(app, WindowLabel::Palette.as_str());
    Ok(true)
}

pub fn show_and_focus_main(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(WindowLabel::Main.as_str()) {
        let _ = show_webview_window(&window);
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

    show_webview_window(&main_window).map_err(|err| {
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
    match label {
        WindowLabel::Mini => {
            let _guard = lock_mini_window();
            let Some(window) = app.get_webview_window(WindowLabel::Mini.as_str()) else {
                sync_monitor_visibility(app);
                return Ok(());
            };
            destroy_mini_window(app, &window)
        }
        WindowLabel::Palette => {
            let _guard = PALETTE_WINDOW_LOCK.lock().unwrap_or_else(|poisoned| {
                tracing::error!("PALETTE_WINDOW_LOCK poisoned; recovering");
                poisoned.into_inner()
            });
            LAST_PALETTE_BLUR_MS.store(0, Ordering::Release);
            let Some(window) = app.get_webview_window(WindowLabel::Palette.as_str()) else {
                return Ok(());
            };
            hide_webview_window(&window).map_err(|err| {
                AppError::internal(ErrorCode::Internal, "Failed to hide window")
                    .with_detail(err.to_string())
            })?;
            LAST_PALETTE_BLUR_MS.store(0, Ordering::Release);
            schedule_palette_idle_destroy(app);
            Ok(())
        }
        WindowLabel::Main => {
            let Some(window) = app.get_webview_window(WindowLabel::Main.as_str()) else {
                return Err(AppError::unavailable("Window 'main' is not available")
                    .with_detail(format!("code={:?}", ErrorCode::Unavailable)));
            };
            hide_webview_window(&window).map_err(|err| {
                AppError::internal(ErrorCode::Internal, "Failed to hide window")
                    .with_detail(err.to_string())
            })?;
            sync_monitor_visibility(app);
            Ok(())
        }
    }
}

pub fn toggle_window(app: &AppHandle, label: WindowLabel) -> Result<bool, AppError> {
    match label {
        WindowLabel::Mini => toggle_mini_window(app),
        WindowLabel::Palette => toggle_palette_window(app),
        WindowLabel::Main => {
            let window = app
                .get_webview_window(WindowLabel::Main.as_str())
                .ok_or_else(|| {
                    AppError::unavailable("Window 'main' is not available")
                        .with_detail(format!("code={:?}", ErrorCode::Unavailable))
                })?;

            if window.is_minimized().unwrap_or(false) {
                show_webview_window(&window).map_err(|err| {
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
                hide_webview_window(&window).map_err(|err| {
                    AppError::internal(ErrorCode::Internal, "Failed to hide window")
                        .with_detail(err.to_string())
                })?;
                sync_monitor_visibility(app);
                Ok(false)
            } else {
                show_webview_window(&window).map_err(|err| {
                    AppError::internal(ErrorCode::Internal, "Failed to show window")
                        .with_detail(err.to_string())
                })?;
                let _ = window.set_focus();
                sync_monitor_visibility(app);
                Ok(true)
            }
        }
    }
}

pub fn attach_window_handlers(app: &AppHandle) {
    if let Some(main_window) = app.get_webview_window(WindowLabel::Main.as_str()) {
        clamp_main_window_to_work_area(&main_window);
        attach_main_window_handlers(&main_window);
    }

    if let Some(mini_window) = app.get_webview_window(WindowLabel::Mini.as_str()) {
        attach_mini_window_handlers(&mini_window);
    }

    if let Some(palette_window) = app.get_webview_window(WindowLabel::Palette.as_str()) {
        attach_palette_window_handlers(&palette_window);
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

    #[test]
    fn centered_palette_position_targets_cursor_monitor_across_dpi_and_offsets() {
        let monitors = vec![
            MonitorRect {
                x: -1920,
                y: 0,
                width: 1920,
                height: 1080,
                work_x: -1920,
                work_y: 0,
                work_width: 1920,
                work_height: 1032,
                scale_factor: 1.0,
            },
            MonitorRect {
                x: 0,
                y: 0,
                width: 1920,
                height: 1080,
                work_x: 0,
                work_y: 40,
                work_width: 1920,
                work_height: 1040,
                scale_factor: 1.5,
            },
        ];

        // Cursor on left negative-X monitor @ 100%: 640x420 inside 1920x1032 work area.
        assert_eq!(
            compute_centered_palette_position(-900.0, 300.0, &monitors),
            Some((-1280, 306))
        );

        // Cursor on right monitor @ 150% with top taskbar: 960x630 inside 1920x1040 at y=40.
        assert_eq!(
            compute_centered_palette_position(400.0, 500.0, &monitors),
            Some((480, 245))
        );

        // Cursor outside all monitor rects falls back to nearest monitor center.
        assert_eq!(
            compute_centered_palette_position(-2500.0, 400.0, &monitors),
            Some((-1280, 306))
        );

        assert_eq!(compute_centered_palette_position(100.0, 100.0, &[]), None);
    }

    #[test]
    fn clamp_mini_window_bounds_clamps_width_and_recovers_offscreen_coordinates() {
        let monitors = vec![
            MonitorRect {
                x: 0,
                y: 0,
                width: 1920,
                height: 1080,
                work_x: 0,
                work_y: 0,
                work_width: 1920,
                work_height: 1032,
                scale_factor: 1.0,
            },
            MonitorRect {
                x: 1920,
                y: 0,
                width: 1280,
                height: 720,
                work_x: 1920,
                work_y: 0,
                work_width: 1280,
                work_height: 672,
                scale_factor: 1.25,
            },
        ];

        // No saved bounds uses default width & 24px margin on the main display, which Windows does
        // not always list first.
        let reversed: Vec<MonitorRect> = monitors.iter().rev().copied().collect();
        for listed in [&monitors, &reversed] {
            assert_eq!(
                clamp_mini_window_bounds(None, listed),
                Some((24, 24, 664.0))
            );
        }

        // Width below minimum clamps to 500; disconnected far-left monitor clamps to x=0.
        assert_eq!(
            clamp_mini_window_bounds(
                Some(MiniWindowBounds {
                    x: -3500,
                    y: -200,
                    width: 200,
                }),
                &monitors,
            ),
            Some((0, 0, 500.0))
        );

        // Width above maximum clamps to 820 and keeps right edge inside secondary monitor.
        assert_eq!(
            clamp_mini_window_bounds(
                Some(MiniWindowBounds {
                    x: 3100,
                    y: 700,
                    width: 1400,
                }),
                &monitors,
            ),
            Some((2175, 592, 820.0))
        );

        // A pill saved at the previous default was never resized: it keeps its place and widens.
        assert_eq!(
            clamp_mini_window_bounds(
                Some(MiniWindowBounds {
                    x: 200,
                    y: 90,
                    width: MINI_PREVIOUS_DEFAULT_WIDTH,
                }),
                &monitors,
            ),
            Some((200, 90, 664.0))
        );
    }

    #[test]
    fn mini_overlay_state_names_the_shortcut_only_while_it_is_registered() {
        assert_eq!(
            build_mini_overlay_state(true, Some("Ctrl+Alt+M")),
            MiniOverlayState {
                click_through: true,
                shortcut: Some("Ctrl+Alt+M".to_string()),
            }
        );
        assert_eq!(build_mini_overlay_state(false, None).shortcut, None);
    }

    #[test]
    fn mini_window_bounds_round_trip_and_ignore_corrupt_file() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("mini-window.json");

        assert_eq!(load_mini_window_bounds(&path), None);

        let bounds = MiniWindowBounds {
            x: 120,
            y: 48,
            width: 620,
        };
        save_mini_window_bounds(&path, bounds);
        assert_eq!(load_mini_window_bounds(&path), Some(bounds));

        fs::write(&path, "{not-valid-json").unwrap();
        assert_eq!(load_mini_window_bounds(&path), None);
    }

    #[test]
    fn write_mini_window_bounds_serialized_drops_stale_generation() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("mini-window.json");

        let newer = MiniWindowBounds {
            x: 300,
            y: 80,
            width: 600,
        };
        let older = MiniWindowBounds {
            x: 10,
            y: 10,
            width: 480,
        };

        let base = MINI_BOUNDS_LAST_WRITTEN_GEN.load(Ordering::Acquire);
        write_mini_window_bounds_serialized(&path, base + 2, newer);
        write_mini_window_bounds_serialized(&path, base + 1, older);
        assert_eq!(load_mini_window_bounds(&path), Some(newer));
    }

    #[test]
    fn chassis_color_matches_tauri_theme_with_dark_fallback() {
        assert_eq!(
            chassis_color_for_tauri_theme(Some(tauri::Theme::Light)),
            LIGHT_CHASSIS_COLOR
        );
        assert_eq!(
            chassis_color_for_tauri_theme(Some(tauri::Theme::Dark)),
            DARK_CHASSIS_COLOR
        );
        assert_eq!(chassis_color_for_tauri_theme(None), DARK_CHASSIS_COLOR);
    }

    #[test]
    fn destroy_barrier_is_idempotent_and_wakes_waiters_on_finish() {
        use std::sync::Arc;

        let barrier = Arc::new(DestroyBarrier::new());
        assert!(!barrier.is_destroying());
        assert!(barrier.wait_until_idle(Duration::from_millis(5)));

        assert!(barrier.begin_destroy());
        assert!(!barrier.begin_destroy());
        assert!(barrier.is_destroying());
        assert!(!barrier.wait_until_idle(Duration::from_millis(10)));

        let notifier = Arc::clone(&barrier);
        let handle = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(15));
            notifier.finish_destroy();
        });

        assert!(barrier.wait_until_idle(Duration::from_secs(1)));
        assert!(!barrier.is_destroying());
        handle.join().unwrap();

        // Subsequent destroy cycle works cleanly after completion.
        assert!(barrier.begin_destroy());
        barrier.finish_destroy();
        assert!(!barrier.is_destroying());
    }

    #[test]
    fn idle_palette_teardown_requires_matching_generation_and_hidden_state() {
        assert!(should_destroy_idle_palette(4, 4, false));
        assert!(!should_destroy_idle_palette(5, 4, false));
        assert!(!should_destroy_idle_palette(4, 4, true));
        assert!(!should_destroy_idle_palette(0, 1, false));
    }

    #[test]
    fn hidden_main_suspend_requires_matching_generation_and_hidden_state() {
        assert!(should_suspend_hidden_main(7, 7, false));
        assert!(!should_suspend_hidden_main(8, 7, false));
        assert!(!should_suspend_hidden_main(7, 7, true));
    }

    #[test]
    fn missed_event_mask_coalesces_bits_and_clears_atomically_on_take() {
        let mask = MissedEventMask::default();
        assert_eq!(mask.take(), 0);

        mask.mark(0);
        assert_eq!(mask.take(), 0);

        mask.mark(MAIN_MISSED_BOOTSTRAP);
        mask.mark(MAIN_MISSED_AUDIT);
        mask.mark(MAIN_MISSED_BOOTSTRAP);
        assert_eq!(mask.take(), MAIN_MISSED_BOOTSTRAP | MAIN_MISSED_AUDIT);
        assert_eq!(mask.take(), 0);

        mask.mark(MAIN_MISSED_ALL);
        assert_eq!(
            mask.take(),
            MAIN_MISSED_BOOTSTRAP | MAIN_MISSED_POWER | MAIN_MISSED_AUDIT | MAIN_MISSED_INCIDENTS
        );
    }

    #[test]
    fn show_prepared_mini_window_releases_hotkey_and_destroys_window_on_show_failure() {
        use std::cell::RefCell;

        let events = RefCell::new(Vec::new());
        let err = show_prepared_mini_window_with(
            || Err("window handle invalid".to_string()),
            || events.borrow_mut().push("unregister"),
            || events.borrow_mut().push("destroy"),
            || events.borrow_mut().push("focus"),
            || events.borrow_mut().push("sync"),
        )
        .unwrap_err();
        assert_eq!(err.code, ErrorCode::Internal);
        assert_eq!(*events.borrow(), vec!["unregister", "destroy"]);

        let ok_events = RefCell::new(Vec::new());
        let shown = show_prepared_mini_window_with(
            || Ok(()),
            || ok_events.borrow_mut().push("unregister"),
            || ok_events.borrow_mut().push("destroy"),
            || ok_events.borrow_mut().push("focus"),
            || ok_events.borrow_mut().push("sync"),
        )
        .unwrap();
        assert!(shown);
        assert_eq!(*ok_events.borrow(), vec!["focus", "sync"]);
    }
}
