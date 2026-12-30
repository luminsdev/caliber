//! Finds the windows a user could close with their close button, and asks them to close.
//!
//! Asking is all this does: an app may prompt, stay in the tray, or ignore the request.

#![allow(
    unsafe_code,
    reason = "Isolated Win32 window enumeration and WM_CLOSE FFI adapter"
)]

/// Windows classes whose windows belong to the shell or to other apps. Closing the desktop
/// opens the Shut Down dialog, and one process hosts the frames of every Store app.
const HOSTED_WINDOW_CLASSES: [&str; 6] = [
    "Progman",
    "WorkerW",
    "Shell_TrayWnd",
    "Shell_SecondaryTrayWnd",
    "ApplicationFrameWindow",
    "Windows.UI.Core.CoreWindow",
];

/// What the window manager reports about one top-level window.
#[derive(Debug, Clone, Default)]
struct WindowTraits {
    visible: bool,
    owned: bool,
    tool_window: bool,
    titled: bool,
    class_name: String,
}

fn is_app_window(window: &WindowTraits) -> bool {
    window.visible
        && !window.owned
        && !window.tool_window
        && window.titled
        && !HOSTED_WINDOW_CLASSES.contains(&window.class_name.as_str())
}

/// Outcome of asking the windows of one process to close.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CloseRequest {
    /// At least one window received the request.
    Sent,
    /// Every window waits for a dialog, so a close request would skip that dialog.
    BlockedByDialog,
    /// The process has no window that a user could close.
    NoWindow,
}

#[cfg(windows)]
pub(crate) use win32_impl::{app_window_pids, request_close};

#[cfg(windows)]
mod win32_impl {
    use std::collections::HashSet;

    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GW_OWNER, GWL_EXSTYLE, GetClassNameW, GetWindow, GetWindowLongPtrW,
        GetWindowTextLengthW, GetWindowThreadProcessId, IsWindowVisible, PostMessageW, WM_CLOSE,
        WS_EX_TOOLWINDOW,
    };
    use windows::core::BOOL;

    use super::{CloseRequest, WindowTraits, is_app_window};

    const MAX_CLASS_NAME: usize = 256;

    struct AppWindow {
        hwnd: HWND,
        pid: u32,
    }

    /// # Safety
    /// `lparam` must point to a live `Vec<HWND>` that nothing else borrows during the call.
    unsafe extern "system" fn collect_window(hwnd: HWND, lparam: LPARAM) -> BOOL {
        // SAFETY: Upheld by `list_app_windows`, the only caller, which passes its own local `Vec`.
        let windows = unsafe { &mut *(lparam.0 as *mut Vec<HWND>) };
        windows.push(hwnd);
        true.into()
    }

    fn read_traits(hwnd: HWND) -> WindowTraits {
        let mut class_name = [0_u16; MAX_CLASS_NAME];
        // SAFETY: These calls only read window state. A handle that closed meanwhile makes them
        // return zero, `false`, or an error, and `class_name` is a writable stack buffer.
        unsafe {
            let class_len = GetClassNameW(hwnd, &mut class_name);
            let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            WindowTraits {
                visible: IsWindowVisible(hwnd).as_bool(),
                owned: GetWindow(hwnd, GW_OWNER).is_ok_and(|owner| !owner.is_invalid()),
                tool_window: ex_style & (WS_EX_TOOLWINDOW.0 as isize) != 0,
                // For another process this reads the stored caption and never waits for the app.
                titled: GetWindowTextLengthW(hwnd) > 0,
                class_name: String::from_utf16_lossy(
                    &class_name[..usize::try_from(class_len).unwrap_or(0).min(MAX_CLASS_NAME)],
                ),
            }
        }
    }

    fn list_app_windows() -> Vec<AppWindow> {
        let mut handles: Vec<HWND> = Vec::with_capacity(256);
        // SAFETY: `EnumWindows` calls `collect_window` synchronously on this thread, and `handles`
        // outlives the call. A partial result after an error is still valid.
        let _ = unsafe {
            EnumWindows(
                Some(collect_window),
                LPARAM(std::ptr::from_mut(&mut handles) as isize),
            )
        };
        handles
            .into_iter()
            .filter(|&hwnd| is_app_window(&read_traits(hwnd)))
            .filter_map(|hwnd| {
                let mut pid = 0_u32;
                // SAFETY: `pid` is a valid out-pointer. A closed window leaves it at zero.
                unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
                (pid != 0).then_some(AppWindow { hwnd, pid })
            })
            .collect()
    }

    /// PIDs that own at least one window a user could close.
    pub(crate) fn app_window_pids() -> HashSet<u32> {
        list_app_windows()
            .into_iter()
            .map(|window| window.pid)
            .collect()
    }

    /// Asks every app window of `pid` to close. The caller must hold a handle to the process,
    /// so that Windows cannot give the PID to another process meanwhile.
    pub(crate) fn request_close(pid: u32) -> windows::core::Result<CloseRequest> {
        let windows: Vec<AppWindow> = list_app_windows()
            .into_iter()
            .filter(|window| window.pid == pid)
            .collect();
        if windows.is_empty() {
            return Ok(CloseRequest::NoWindow);
        }

        let mut outcome = CloseRequest::BlockedByDialog;
        let mut last_error = None;
        for window in windows {
            // SAFETY: Reads the enabled state only. A window is disabled while its dialog is open.
            if !unsafe { IsWindowEnabled(window.hwnd) }.as_bool() {
                continue;
            }
            // SAFETY: `WM_CLOSE` carries no pointers and is queued without waiting for the app.
            match unsafe { PostMessageW(Some(window.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) } {
                Ok(()) => outcome = CloseRequest::Sent,
                Err(err) => last_error = Some(err),
            }
        }
        match (outcome, last_error) {
            (CloseRequest::Sent, _) | (_, None) => Ok(outcome),
            (_, Some(err)) => Err(err),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn main_window() -> WindowTraits {
        WindowTraits {
            visible: true,
            titled: true,
            class_name: "Chrome_WidgetWin_1".to_string(),
            ..WindowTraits::default()
        }
    }

    #[test]
    fn accepts_only_windows_a_user_could_close() {
        assert!(is_app_window(&main_window()));
        for rejected in [
            WindowTraits {
                visible: false,
                ..main_window()
            },
            WindowTraits {
                owned: true,
                ..main_window()
            },
            WindowTraits {
                tool_window: true,
                ..main_window()
            },
            WindowTraits {
                titled: false,
                ..main_window()
            },
        ] {
            assert!(!is_app_window(&rejected), "{rejected:?}");
        }
    }

    #[test]
    fn never_offers_shell_windows_or_the_shared_store_app_frame() {
        for class_name in HOSTED_WINDOW_CLASSES {
            assert!(!is_app_window(&WindowTraits {
                class_name: class_name.to_string(),
                ..main_window()
            }));
        }
        // File Explorer folder windows are ordinary windows of `explorer.exe`.
        assert!(is_app_window(&WindowTraits {
            class_name: "CabinetWClass".to_string(),
            ..main_window()
        }));
    }
}
