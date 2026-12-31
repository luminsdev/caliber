//! Native message box for the moments when Caliber has no window of its own.

#![allow(unsafe_code, reason = "Isolated Win32 MessageBoxW FFI adapter")]

/// Shows an error with an OK button and waits until the user closes it.
#[cfg(windows)]
pub fn show_error(title: &str, text: &str) {
    use windows::Win32::UI::WindowsAndMessaging::{
        MB_ICONERROR, MB_OK, MB_SETFOREGROUND, MessageBoxW,
    };
    use windows::core::PCWSTR;

    use crate::core::platform::to_wide_null;

    let title = to_wide_null(title);
    let text = to_wide_null(text);
    // SAFETY: Both buffers are NUL-terminated UTF-16 and outlive this blocking call. No owner
    // window is passed.
    unsafe {
        MessageBoxW(
            None,
            PCWSTR(text.as_ptr()),
            PCWSTR(title.as_ptr()),
            MB_OK | MB_ICONERROR | MB_SETFOREGROUND,
        );
    }
}

#[cfg(not(windows))]
pub fn show_error(_title: &str, _text: &str) {}
