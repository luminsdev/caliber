//! Win32 Job Object containment with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`.
//!
//! Ensures child processes (such as `PresentMon-2.4.1-x64.exe`) are automatically
//! terminated by the Windows kernel if Caliber exits or crashes.

#![allow(
    unsafe_code,
    reason = "Isolated Win32 Job Object containment FFI adapter"
)]

#[cfg(windows)]
mod win32_impl {
    use std::ffi::c_void;
    use std::mem::size_of;
    use std::os::windows::io::AsRawHandle;
    use std::process::Child;

    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
        SetInformationJobObject,
    };
    use windows::core::PCWSTR;

    use crate::core::error::{AppError, ErrorCode};

    /// RAII wrapper around a Win32 Job Object configured with
    /// `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`.
    pub struct Win32JobObject {
        handle: HANDLE,
    }

    // SAFETY: A Win32 Job Object kernel handle is thread-safe to move across threads
    // and is closed once in `Drop`.
    unsafe impl Send for Win32JobObject {}

    // SAFETY: Win32 Job Object kernel APIs (`AssignProcessToJobObject`) serialize
    // kernel-side access to the job object safely across concurrent callers sharing `&self`.
    unsafe impl Sync for Win32JobObject {}

    pub(super) fn job_object_create_error(detail: impl Into<String>) -> AppError {
        AppError::internal(
            ErrorCode::Internal,
            "Failed to initialize background process containment.",
        )
        .with_detail(detail)
    }

    pub(super) fn job_object_limit_error(detail: impl Into<String>) -> AppError {
        AppError::internal(
            ErrorCode::Internal,
            "Failed to configure background process cleanup policy.",
        )
        .with_detail(detail)
    }

    pub(super) fn job_object_assign_error(detail: impl Into<String>) -> AppError {
        AppError::internal(
            ErrorCode::Internal,
            "Failed to attach background helper process for automatic cleanup.",
        )
        .with_detail(detail)
    }

    impl Win32JobObject {
        /// Creates a new anonymous Job Object that terminates all assigned
        /// processes when the last handle to the job is closed.
        pub fn new_kill_on_close() -> Result<Self, AppError> {
            // SAFETY: Passing `None` security attributes and a null name creates an
            // anonymous Job Object with default security; on success Windows returns an
            // owned handle that is immediately wrapped in `Self` for RAII cleanup.
            let handle = unsafe { CreateJobObjectW(None, PCWSTR::null()) }
                .map_err(|err| job_object_create_error(format!("CreateJobObjectW: {err}")))?;

            if handle.is_invalid() {
                return Err(job_object_create_error(
                    "CreateJobObjectW returned an invalid handle",
                ));
            }

            // Wrap immediately so any error in `SetInformationJobObject` closes `handle` via `Drop`.
            let job = Self { handle };

            let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;

            // SAFETY: `job.handle` is a valid Job Object handle, and `info` is a properly
            // initialized stack struct whose exact byte size is passed to `SetInformationJobObject`.
            unsafe {
                SetInformationJobObject(
                    job.handle,
                    JobObjectExtendedLimitInformation,
                    (&info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast::<c_void>(),
                    size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                )
            }
            .map_err(|err| {
                job_object_limit_error(format!(
                    "SetInformationJobObject(JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE): {err}"
                ))
            })?;

            Ok(job)
        }

        /// Assigns an already-spawned child process to this Job Object.
        pub fn assign_child(&self, child: &Child) -> Result<(), AppError> {
            let process_handle = HANDLE(child.as_raw_handle());
            if process_handle.is_invalid() {
                return Err(job_object_assign_error("child process handle is invalid"));
            }

            // SAFETY: `self.handle` is a valid Job Object handle owned by `self`, and
            // `process_handle` is a borrowed valid process handle owned by `child` for
            // the duration of this call.
            unsafe { AssignProcessToJobObject(self.handle, process_handle) }.map_err(|err| {
                job_object_assign_error(format!(
                    "AssignProcessToJobObject: pid={}, error={err}",
                    child.id()
                ))
            })
        }
    }

    impl Drop for Win32JobObject {
        fn drop(&mut self) {
            if !self.handle.is_invalid() {
                // SAFETY: `self.handle` is uniquely owned by this `Win32JobObject` and
                // has not been closed yet; `Drop` runs at most once.
                unsafe {
                    let _ = CloseHandle(self.handle);
                }
                self.handle = HANDLE::default();
            }
        }
    }
}

#[cfg(not(windows))]
mod fallback_impl {
    use std::process::Child;

    use crate::core::error::AppError;

    /// Non-Windows stub for `Win32JobObject`.
    pub struct Win32JobObject {
        _private: (),
    }

    impl Win32JobObject {
        pub fn new_kill_on_close() -> Result<Self, AppError> {
            Err(AppError::unavailable(
                "Background process containment is only supported on Windows.",
            ))
        }

        pub fn assign_child(&self, _child: &Child) -> Result<(), AppError> {
            Err(AppError::unavailable(
                "Background process containment is only supported on Windows.",
            ))
        }
    }
}

#[cfg(windows)]
pub use win32_impl::Win32JobObject;

#[cfg(not(windows))]
pub use fallback_impl::Win32JobObject;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn win32_job_object_is_send_and_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<Win32JobObject>();
    }

    #[cfg(windows)]
    #[test]
    fn job_object_errors_hide_win32_identifiers_and_preserve_detail() {
        let errs = [
            win32_impl::job_object_create_error("CreateJobObjectW returned an invalid handle"),
            win32_impl::job_object_limit_error(
                "SetInformationJobObject(JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE): os error 5",
            ),
            win32_impl::job_object_assign_error(
                "AssignProcessToJobObject: pid=42, error=os error 5",
            ),
        ];

        for err in errs {
            assert!(
                !err.message.contains("CreateJobObjectW")
                    && !err.message.contains("JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE")
                    && !err.message.contains("Win32")
                    && !err.message.contains("os error"),
                "Win32 detail leaked into user message: {}",
                err.message
            );
            assert!(
                err.detail.as_deref().is_some_and(|d| !d.is_empty()),
                "expected technical detail to be preserved"
            );
        }
    }

    #[cfg(windows)]
    #[test]
    fn new_kill_on_close_creates_and_drops_cleanly() {
        let job = Win32JobObject::new_kill_on_close().expect("create job object");
        drop(job);
    }

    #[cfg(windows)]
    #[test]
    fn dropping_job_object_terminates_assigned_child_process() {
        use std::os::windows::process::CommandExt;
        use std::process::{Command, Stdio};
        use std::time::{Duration, Instant};

        const CREATE_NO_WINDOW: u32 = 0x0800_0000;

        let job = Win32JobObject::new_kill_on_close().expect("create kill-on-close job object");
        let mut child = Command::new("cmd")
            .args(["/C", "ping -n 30 127.0.0.1 >nul"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .expect("spawn sleeping child process");

        job.assign_child(&child)
            .expect("assign child process to job object");

        // Prove the child process is still running before closing the job handle.
        assert!(
            child
                .try_wait()
                .expect("poll child status before job drop")
                .is_none(),
            "expected assigned child process to still be alive before dropping job object"
        );

        let started = Instant::now();
        drop(job);

        let status = child
            .wait()
            .expect("wait for child terminated by job close");
        let elapsed = started.elapsed();
        assert!(
            status.code().is_some(),
            "expected deterministic Windows termination exit code"
        );
        assert!(
            elapsed < Duration::from_secs(2),
            "expected child to terminate within 2s after job drop, took {elapsed:?}"
        );
    }
}
