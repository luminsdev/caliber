#![allow(
    unsafe_code,
    reason = "WebView2 COM TrySuspend and Resume live strictly inside core/platform"
)]

//! Isolated Windows WebView2 power/memory lifecycle helpers (`ICoreWebView2_3`).
//!
//! Uses `TrySuspend` / `Resume` exclusively (never combined with
//! `SetMemoryUsageTargetLevel`, per Microsoft WebView2 guidance) so hidden windows
//! sitting in the system tray release renderer and compositor resources cleanly.

#[cfg(windows)]
use tauri::WebviewWindow;
#[cfg(windows)]
use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2_3;
#[cfg(windows)]
use webview2_com::TrySuspendCompletedHandler;
#[cfg(windows)]
use windows::core::{BOOL, Interface};

/// Attempts to suspend a hidden WebView2 controller so Chromium freezes timers
/// and trims renderer/GPU memory while Caliber sits in the system tray.
///
/// Precondition enforced at runtime: `controller.IsVisible()` must be `FALSE`.
/// If the controller has already become visible again or is already suspended,
/// this is a safe no-op.
#[cfg(windows)]
pub fn try_suspend_webview(window: &WebviewWindow) {
    let label = window.label().to_string();
    if let Err(err) = window.with_webview(move |platform_webview| {
        let controller = platform_webview.controller();
        let mut visible = BOOL(1);
        // SAFETY: `controller` is a valid live `ICoreWebView2Controller` COM pointer
        // owned by Wry on the Windows UI thread, and `visible` is a valid aligned out-param.
        if unsafe { controller.IsVisible(&mut visible) }.is_err() || visible.as_bool() {
            return;
        }

        // SAFETY: `controller` is valid on the UI thread; `CoreWebView2` returns an
        // owned AddRef'd `ICoreWebView2` interface pointer wrapped in RAII.
        let Ok(core) = (unsafe { controller.CoreWebView2() }) else {
            return;
        };
        let Ok(webview3) = core.cast::<ICoreWebView2_3>() else {
            return;
        };

        let mut suspended = BOOL(0);
        // SAFETY: `webview3` is a valid `ICoreWebView2_3` COM pointer on the UI thread,
        // and `suspended` is a valid aligned out-param.
        if unsafe { webview3.IsSuspended(&mut suspended) }.is_ok() && suspended.as_bool() {
            return;
        }

        let log_label = label.clone();
        let handler = TrySuspendCompletedHandler::create(Box::new(move |error_code, ok| {
            if let Err(err) = error_code {
                tracing::debug!(
                    window = %log_label,
                    error = %err,
                    "WebView2 TrySuspend completion returned error"
                );
            } else {
                tracing::debug!(
                    window = %log_label,
                    suspended = ok,
                    "WebView2 TrySuspend completed"
                );
            }
            Ok(())
        }));

        // SAFETY: `webview3` is valid on the UI thread and `handler` implements
        // `ICoreWebView2TrySuspendCompletedHandler` with COM reference counting.
        if let Err(err) = unsafe { webview3.TrySuspend(&handler) } {
            tracing::debug!(
                window = %label,
                error = %err,
                "WebView2 TrySuspend call failed"
            );
        }
    }) {
        tracing::debug!(error = %err, "Failed to dispatch WebView2 TrySuspend onto UI thread");
    }
}

/// Resumes a suspended WebView2 controller before revealing the window.
/// Safe no-op when the WebView2 instance is not currently suspended.
#[cfg(windows)]
pub fn resume_webview(window: &WebviewWindow) {
    let label = window.label().to_string();
    if let Err(err) = window.with_webview(move |platform_webview| {
        let controller = platform_webview.controller();
        // SAFETY: `controller` is a valid live `ICoreWebView2Controller` on the UI thread.
        let Ok(core) = (unsafe { controller.CoreWebView2() }) else {
            return;
        };
        let Ok(webview3) = core.cast::<ICoreWebView2_3>() else {
            return;
        };

        let mut suspended = BOOL(0);
        // SAFETY: `webview3` is valid on the UI thread and `suspended` is a valid out-param.
        if unsafe { webview3.IsSuspended(&mut suspended) }.is_ok() && !suspended.as_bool() {
            return;
        }

        // SAFETY: `webview3` is a valid `ICoreWebView2_3` COM pointer on the UI thread.
        if let Err(err) = unsafe { webview3.Resume() } {
            tracing::debug!(
                window = %label,
                error = %err,
                "WebView2 Resume call failed"
            );
        }
    }) {
        tracing::debug!(error = %err, "Failed to dispatch WebView2 Resume onto UI thread");
    }
}

#[cfg(not(windows))]
pub fn try_suspend_webview(_window: &tauri::WebviewWindow) {}

#[cfg(not(windows))]
pub fn resume_webview(_window: &tauri::WebviewWindow) {}
