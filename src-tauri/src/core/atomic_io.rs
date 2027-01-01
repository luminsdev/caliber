use std::ffi::OsStr;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::Duration;

use serde::Serialize;

use crate::core::error::{AppError, ErrorCode};

static TMP_SEQUENCE: AtomicU64 = AtomicU64::new(1);
static RENAME_JITTER_SEQ: AtomicU64 = AtomicU64::new(0);

const MAX_TMP_CREATE_ATTEMPTS: usize = 64;
const RENAME_RETRY_DELAYS_MS: [u64; 5] = [10, 25, 50, 100, 200];
const RENAME_JITTER_MOD_MS: u64 = 8;
const WIN32_FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;

struct TempFileGuard {
    path: PathBuf,
    armed: bool,
}

impl TempFileGuard {
    fn new(path: PathBuf) -> Self {
        Self { path, armed: true }
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        if self.armed {
            let _ = fs::remove_file(&self.path);
        }
    }
}

pub(crate) fn ensure_not_reparse_metadata(
    is_symlink: bool,
    windows_attributes: Option<u32>,
    path: &Path,
) -> Result<(), AppError> {
    let is_reparse =
        windows_attributes.is_some_and(|attrs| (attrs & WIN32_FILE_ATTRIBUTE_REPARSE_POINT) != 0);
    if is_symlink || is_reparse {
        return Err(AppError::user(
            ErrorCode::PathNotAllowed,
            format!(
                "Refusing to overwrite symbolic link or reparse point at {}",
                path.display()
            ),
        ));
    }
    Ok(())
}

pub(crate) fn ensure_path_not_reparse(
    path: &Path,
    reject_dir: bool,
    io_err_code: ErrorCode,
) -> Result<(), AppError> {
    ensure_path_not_reparse_with(
        path,
        reject_dir,
        io_err_code,
        &RENAME_RETRY_DELAYS_MS,
        || fs::symlink_metadata(path),
    )
}

fn ensure_path_not_reparse_with<F>(
    path: &Path,
    reject_dir: bool,
    io_err_code: ErrorCode,
    retry_delays_ms: &[u64],
    inspect_metadata: F,
) -> Result<(), AppError>
where
    F: FnMut() -> io::Result<fs::Metadata>,
{
    match retry_transient_io_with_delays(retry_delays_ms, inspect_metadata) {
        Ok(meta) => {
            #[cfg(windows)]
            let win_attrs = {
                use std::os::windows::fs::MetadataExt;
                Some(meta.file_attributes())
            };
            #[cfg(not(windows))]
            let win_attrs = None;

            ensure_not_reparse_metadata(meta.file_type().is_symlink(), win_attrs, path)?;
            if reject_dir && meta.is_dir() {
                return Err(AppError::user(
                    ErrorCode::PathNotAllowed,
                    format!(
                        "Destination path is a directory, not a file: {}",
                        path.display()
                    ),
                ));
            }
            Ok(())
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(AppError::internal(
            io_err_code,
            format!("Failed to inspect path {}", path.display()),
        )
        .with_detail(err.to_string())),
    }
}

fn ensure_destination_not_reparse(path: &Path, reject_dir: bool) -> Result<(), AppError> {
    ensure_path_not_reparse(path, reject_dir, ErrorCode::Internal)
}

pub fn atomic_write_bytes(path: &Path, bytes: &[u8], err_code: ErrorCode) -> Result<(), AppError> {
    ensure_destination_not_reparse(path, false)?;

    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|err| {
            AppError::internal(
                err_code,
                format!("Failed to create parent directory for {}", path.display()),
            )
            .with_detail(err.to_string())
        })?;
    }

    let (tmp_path, file) = create_unique_temp_file(path, err_code)?;
    let mut guard = TempFileGuard::new(tmp_path.clone());

    // Keep the file handle in an inner scope so it is always closed before
    // renaming (or before TempFileGuard cleans up on error). Windows returns
    // ERROR_SHARING_VIOLATION if the source file handle is still open.
    {
        let mut file = file;
        file.write_all(bytes).map_err(|err| {
            AppError::internal(
                err_code,
                format!("Failed to write temporary file for {}", path.display()),
            )
            .with_detail(err.to_string())
        })?;

        file.sync_all().map_err(|err| {
            AppError::internal(
                err_code,
                format!("Failed to flush temporary file for {}", path.display()),
            )
            .with_detail(err.to_string())
        })?;
    }

    rename_with_retry(&tmp_path, path, err_code)?;
    guard.disarm();

    Ok(())
}

pub fn atomic_write_str(path: &Path, content: &str, err_code: ErrorCode) -> Result<(), AppError> {
    ensure_destination_not_reparse(path, true)?;
    atomic_write_bytes(path, content.as_bytes(), err_code)
}

pub fn atomic_write_json<T: Serialize>(
    path: &Path,
    value: &T,
    err_code: ErrorCode,
) -> Result<(), AppError> {
    let payload = serde_json::to_string_pretty(value).map_err(|err| {
        AppError::internal(
            err_code,
            format!("Failed to serialize JSON for {}", path.display()),
        )
        .with_detail(err.to_string())
    })?;

    atomic_write_bytes(path, payload.as_bytes(), err_code)
}

pub fn rename_with_retry(src: &Path, dst: &Path, err_code: ErrorCode) -> Result<(), AppError> {
    retry_transient_io_with_delays(&RENAME_RETRY_DELAYS_MS, || fs::rename(src, dst)).map_err(
        |last_err| {
            AppError::internal(
                err_code,
                format!("Failed to atomically replace {}", dst.display()),
            )
            .with_detail(last_err.to_string())
        },
    )
}

fn retry_transient_io_with_delays<T, F>(delays_ms: &[u64], mut op: F) -> io::Result<T>
where
    F: FnMut() -> io::Result<T>,
{
    let mut last_err = match op() {
        Ok(value) => return Ok(value),
        Err(err) => err,
    };

    for &delay_ms in delays_ms {
        if !is_retryable_io_error(&last_err) {
            break;
        }
        if delay_ms > 0 {
            let jitter_ms =
                RENAME_JITTER_SEQ.fetch_add(1, Ordering::Relaxed) % RENAME_JITTER_MOD_MS;
            thread::sleep(Duration::from_millis(delay_ms.saturating_add(jitter_ms)));
        }
        match op() {
            Ok(value) => return Ok(value),
            Err(err) => last_err = err,
        }
    }

    Err(last_err)
}

fn create_unique_temp_file(path: &Path, err_code: ErrorCode) -> Result<(PathBuf, File), AppError> {
    let pid = std::process::id();
    let base_name = path.file_name().unwrap_or_else(|| OsStr::new("file"));

    for _ in 0..MAX_TMP_CREATE_ATTEMPTS {
        let seq = TMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let mut tmp_name = base_name.to_os_string();
        tmp_name.push(format!(".{pid}.{seq}.tmp"));
        let tmp_path = path.with_file_name(tmp_name);

        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp_path)
        {
            Ok(file) => return Ok((tmp_path, file)),
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(err) => {
                return Err(AppError::internal(
                    err_code,
                    format!("Failed to create temporary file for {}", path.display()),
                )
                .with_detail(err.to_string()));
            }
        }
    }

    Err(AppError::internal(
        err_code,
        format!(
            "Failed to allocate unique temporary file for {} after {MAX_TMP_CREATE_ATTEMPTS} attempts",
            path.display()
        ),
    ))
}

fn is_retryable_io_error(err: &io::Error) -> bool {
    if err.kind() == io::ErrorKind::PermissionDenied {
        return true;
    }

    #[cfg(windows)]
    {
        // ERROR_ACCESS_DENIED (5), ERROR_SHARING_VIOLATION (32), ERROR_LOCK_VIOLATION (33)
        matches!(err.raw_os_error(), Some(5 | 32 | 33))
    }

    #[cfg(not(windows))]
    {
        false
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::Arc;
    use std::thread;

    use serde::{Deserialize, Serialize};
    use serde_json::{Value, json};
    use tempfile::TempDir;

    use super::*;

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    struct SamplePayload {
        version: u32,
        label: String,
    }

    fn count_tmp_files(dir: &Path) -> usize {
        fs::read_dir(dir)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| {
                entry
                    .path()
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("tmp"))
            })
            .count()
    }

    #[test]
    fn atomic_write_json_creates_and_replaces_without_leaving_tmp_files() {
        let dir = TempDir::new().unwrap();
        let target_dir = dir.path().join("nested");
        let path = target_dir.join("state.json");

        let first = SamplePayload {
            version: 1,
            label: "initial".to_string(),
        };
        atomic_write_json(&path, &first, ErrorCode::ConfigIo).unwrap();

        let parsed_first: SamplePayload =
            serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(parsed_first, first);
        assert_eq!(count_tmp_files(&target_dir), 0);

        let second = SamplePayload {
            version: 2,
            label: "replaced".to_string(),
        };
        atomic_write_json(&path, &second, ErrorCode::ConfigIo).unwrap();

        let parsed_second: SamplePayload =
            serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(parsed_second, second);
        assert_eq!(count_tmp_files(&target_dir), 0);
    }

    #[test]
    fn concurrent_atomic_write_json_never_collides_on_tmp_path() {
        let dir = TempDir::new().unwrap();
        let target = Arc::new(dir.path().join("concurrent.json"));

        let handles: Vec<_> = (0..8_u32)
            .map(|thread_id| {
                let target = Arc::clone(&target);
                thread::spawn(move || {
                    for iter in 0..20_u32 {
                        let payload = json!({
                            "thread": thread_id,
                            "iter": iter,
                        });
                        atomic_write_json(&target, &payload, ErrorCode::ConfigIo).unwrap_or_else(
                            |err| panic!("thread {thread_id} iter {iter} failed: {err:?}"),
                        );
                    }
                })
            })
            .collect();

        for handle in handles {
            handle.join().unwrap();
        }

        let final_raw = fs::read_to_string(target.as_ref()).unwrap();
        let final_json: Value = serde_json::from_str(&final_raw).unwrap();
        assert!(final_json.get("thread").and_then(Value::as_u64).is_some());
        assert!(final_json.get("iter").and_then(Value::as_u64).is_some());
        assert_eq!(count_tmp_files(dir.path()), 0);
    }

    #[test]
    fn rename_with_retry_moves_file_and_maps_missing_source_error_code() {
        let dir = TempDir::new().unwrap();
        let src = dir.path().join("src.json");
        let dst = dir.path().join("dst.json");

        fs::write(&src, b"{\"ok\":true}").unwrap();
        rename_with_retry(&src, &dst, ErrorCode::AuditIo).unwrap();
        assert!(!src.exists());
        assert_eq!(fs::read_to_string(&dst).unwrap(), "{\"ok\":true}");

        let missing_err =
            rename_with_retry(&dir.path().join("missing.json"), &dst, ErrorCode::AuditIo)
                .unwrap_err();
        assert_eq!(missing_err.code, ErrorCode::AuditIo);
    }

    #[test]
    fn atomic_write_json_cleans_up_temp_file_when_rename_fails() {
        let dir = TempDir::new().unwrap();
        let target_is_dir = dir.path().join("occupied_dir");
        fs::create_dir(&target_is_dir).unwrap();

        let payload = SamplePayload {
            version: 1,
            label: "should-fail".to_string(),
        };
        let err = atomic_write_json(&target_is_dir, &payload, ErrorCode::ConfigIo).unwrap_err();
        assert_eq!(err.code, ErrorCode::ConfigIo);
        assert_eq!(count_tmp_files(dir.path()), 0);
    }

    #[test]
    fn atomic_write_str_writes_utf8_and_replaces_existing_file() {
        let dir = TempDir::new().unwrap();
        let target = dir.path().join("reports").join("incident.md");

        atomic_write_str(&target, "# First Report\n", ErrorCode::Internal).unwrap();
        assert_eq!(fs::read_to_string(&target).unwrap(), "# First Report\n");
        assert_eq!(count_tmp_files(target.parent().unwrap()), 0);

        atomic_write_str(&target, "# Updated Report — UTF-8\n", ErrorCode::Internal).unwrap();
        assert_eq!(
            fs::read_to_string(&target).unwrap(),
            "# Updated Report — UTF-8\n"
        );
        assert_eq!(count_tmp_files(target.parent().unwrap()), 0);
    }

    #[test]
    fn atomic_write_str_refuses_existing_symlink_or_reparse_destination() {
        let dir = TempDir::new().unwrap();
        let occupied_dir = dir.path().join("existing_dir");
        fs::create_dir(&occupied_dir).unwrap();
        let dir_err = atomic_write_str(&occupied_dir, "blocked", ErrorCode::Internal).unwrap_err();
        assert_eq!(dir_err.code, ErrorCode::PathNotAllowed);

        // Exercise the pure reparse/symlink attribute guard unconditionally (even without
        // Windows symlink creation privilege).
        let symlink_err = ensure_not_reparse_metadata(true, None, Path::new("report.md"))
            .expect_err("symlinks must be refused");
        assert_eq!(symlink_err.code, ErrorCode::PathNotAllowed);

        let reparse_err = ensure_not_reparse_metadata(false, Some(0x0400), Path::new("report.md"))
            .expect_err("Windows FILE_ATTRIBUTE_REPARSE_POINT must be refused");
        assert_eq!(reparse_err.code, ErrorCode::PathNotAllowed);

        assert!(ensure_not_reparse_metadata(false, Some(0x0020), Path::new("report.md")).is_ok());

        // When the OS grants symlink creation privilege, also verify end-to-end rejection.
        let real_file = dir.path().join("real.md");
        fs::write(&real_file, "original").unwrap();
        let link_path = dir.path().join("link.md");
        #[cfg(windows)]
        let link_created = std::os::windows::fs::symlink_file(&real_file, &link_path).is_ok();
        #[cfg(not(windows))]
        let link_created = std::os::unix::fs::symlink(&real_file, &link_path).is_ok();

        if link_created {
            let err =
                atomic_write_str(&link_path, "overwrite attempt", ErrorCode::Internal).unwrap_err();
            assert_eq!(err.code, ErrorCode::PathNotAllowed);
            assert_eq!(fs::read_to_string(&real_file).unwrap(), "original");
        }
    }

    #[test]
    fn ensure_path_not_reparse_retries_transient_permission_and_sharing_errors() {
        let dir = TempDir::new().unwrap();
        let file_path = dir.path().join("state.json");
        fs::write(&file_path, b"{}").unwrap();

        let mut attempts = 0usize;
        ensure_path_not_reparse_with(&file_path, false, ErrorCode::ConfigIo, &[0, 0, 0], || {
            attempts += 1;
            if attempts == 1 {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "STATUS_DELETE_PENDING",
                ));
            }
            #[cfg(windows)]
            if attempts == 2 {
                return Err(io::Error::from_raw_os_error(32));
            }
            fs::symlink_metadata(&file_path)
        })
        .unwrap();
        #[cfg(windows)]
        assert_eq!(attempts, 3);
        #[cfg(not(windows))]
        assert_eq!(attempts, 2);

        // Non-retryable NotFound returns Ok on the first attempt without retrying.
        let mut not_found_attempts = 0usize;
        ensure_path_not_reparse_with(&file_path, false, ErrorCode::ConfigIo, &[0, 0, 0], || {
            not_found_attempts += 1;
            Err(io::Error::new(io::ErrorKind::NotFound, "gone"))
        })
        .unwrap();
        assert_eq!(not_found_attempts, 1);

        // Non-retryable error fails immediately without retrying.
        let mut non_retryable_attempts = 0usize;
        let non_retryable_err = ensure_path_not_reparse_with(
            &file_path,
            false,
            ErrorCode::ConfigIo,
            &[0, 0, 0],
            || {
                non_retryable_attempts += 1;
                Err(io::Error::new(io::ErrorKind::InvalidInput, "bad path"))
            },
        )
        .unwrap_err();
        assert_eq!(non_retryable_attempts, 1);
        assert_eq!(non_retryable_err.code, ErrorCode::ConfigIo);

        // Exhausting all retry delays maps to the caller's error code.
        let mut exhausted_attempts = 0usize;
        let exhausted_err =
            ensure_path_not_reparse_with(&file_path, false, ErrorCode::AuditIo, &[0, 0], || {
                exhausted_attempts += 1;
                Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "still locked",
                ))
            })
            .unwrap_err();
        assert_eq!(exhausted_attempts, 3);
        assert_eq!(exhausted_err.code, ErrorCode::AuditIo);
    }
}
