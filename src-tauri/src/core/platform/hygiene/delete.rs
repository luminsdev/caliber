//! Safe Recycle Bin batching, iterative reparse-safe permanent deletion, and error classification.

use std::path::Path;
#[cfg(windows)]
use std::path::PathBuf;

use super::{DeleteStatus, PermanentDeleteOutcome};
#[cfg(windows)]
use crate::core::platform::reparse::{
    CLOUD_PLACEHOLDER_ATTRS, IO_REPARSE_TAG_MOUNT_POINT, IO_REPARSE_TAG_SYMLINK,
    is_cloud_or_reparse_path, read_reparse_tag,
};

#[cfg(windows)]
const RECYCLE_BIN_CHUNK_SIZE: usize = 256;
#[cfg(windows)]
const WIN32_ERROR_DIR_NOT_EMPTY: i32 = 145;
#[cfg(windows)]
const CANCEL_CHECK_STRIDE: usize = 64;

#[cfg(any(windows, test))]
fn metadata_result_may_exist<T>(res: &std::io::Result<T>) -> bool {
    !matches!(res, Err(err) if err.kind() == std::io::ErrorKind::NotFound)
}

#[cfg(any(windows, test))]
fn path_may_still_exist(path: &Path) -> bool {
    metadata_result_may_exist(&std::fs::symlink_metadata(path))
}

fn classify_io_delete_err(err: &std::io::Error) -> DeleteStatus {
    tracing::debug!(
        error = %err,
        raw_os_error = ?err.raw_os_error(),
        kind = ?err.kind(),
        "Filesystem deletion operation failed"
    );
    if matches!(err.raw_os_error(), Some(32 | 33)) {
        DeleteStatus::Locked("File is currently in use by another app.".to_string())
    } else if err.kind() == std::io::ErrorKind::PermissionDenied || err.raw_os_error() == Some(5) {
        DeleteStatus::Failed(
            "Permission denied. Close the app or run with elevated permissions.".to_string(),
        )
    } else if err.raw_os_error() == Some(145) {
        DeleteStatus::Failed(
            "Directory could not be removed because some items remained inside.".to_string(),
        )
    } else {
        DeleteStatus::Failed("Unable to delete item due to a filesystem error.".to_string())
    }
}

fn classify_trash_err(err: &trash::Error) -> DeleteStatus {
    let msg = err.to_string();
    tracing::debug!(error = %msg, "Recycle Bin deletion failed");
    if let trash::Error::Os { code, .. } = err {
        match *code as u32 {
            // COPYENGINE_E_SHARING_VIOLATION_SRC, COPYENGINE_E_SHARING_VIOLATION_DEST,
            // HRESULT_FROM_WIN32(ERROR_SHARING_VIOLATION), HRESULT_FROM_WIN32(ERROR_LOCK_VIOLATION)
            0x8027_000C | 0x8027_000D | 0x8007_0020 | 0x8007_0021 => {
                return DeleteStatus::Locked(
                    "File is currently in use by another app.".to_string(),
                );
            }
            // COPYENGINE_E_ACCESS_DENIED_SRC, E_ACCESSDENIED
            0x8027_0007 | 0x8007_0005 => {
                return DeleteStatus::Failed(
                    "Permission denied while moving item to the Recycle Bin.".to_string(),
                );
            }
            // COPYENGINE_E_RECYCLE_SIZE_TOO_BIG
            0x8027_0037 => {
                return DeleteStatus::Failed(
                    "Too large for the Recycle Bin, so it was left in place. Only permanent deletion can remove it."
                        .to_string(),
                );
            }
            // COPYENGINE_E_RECYCLE_FORCE_NUKE, COPYENGINE_E_RECYCLE_BIN_NOT_FOUND
            0x8027_0036 | 0x8027_003A => {
                return DeleteStatus::Failed(
                    "This drive has no Recycle Bin, or it is turned off, so the item was left in place. Only permanent deletion can remove it."
                        .to_string(),
                );
            }
            _ => {}
        }
    }

    let lower = msg.to_ascii_lowercase();
    if lower.contains("sharing")
        || lower.contains("being used")
        || lower.contains("in use")
        || lower.contains("0x8027000c")
        || lower.contains("0x8027000d")
        || lower.contains("0x80070020")
        || lower.contains("0x80070021")
    {
        DeleteStatus::Locked("File is currently in use by another app.".to_string())
    } else if lower.contains("access denied")
        || lower.contains("permission")
        || lower.contains("0x80270007")
        || lower.contains("0x80070005")
    {
        DeleteStatus::Failed("Permission denied while moving item to the Recycle Bin.".to_string())
    } else {
        DeleteStatus::Failed("Unable to move item to the Recycle Bin.".to_string())
    }
}

#[cfg(windows)]
#[expect(
    clippy::permissions_set_readonly_false,
    reason = "Windows-only module: clearing FILE_ATTRIBUTE_READONLY before delete does not alter NTFS ACLs, and Unix PermissionsExt does not exist on Windows"
)]
fn clear_readonly_if_set(path: &Path, meta: &std::fs::Metadata) {
    let mut perms = meta.permissions();
    if perms.readonly() {
        perms.set_readonly(false);
        let _ = std::fs::set_permissions(path, perms);
    }
}

#[cfg(windows)]
fn delete_chunk_on_sta(chunk: &[(PathBuf, PathBuf)]) -> Vec<DeleteStatus> {
    let batch_err = match trash::delete_all(chunk.iter().map(|(_, clean)| clean)) {
        Ok(()) => return vec![DeleteStatus::Deleted; chunk.len()],
        Err(err) => err,
    };

    let mut statuses = vec![DeleteStatus::Deleted; chunk.len()];
    let survivors: Vec<usize> = chunk
        .iter()
        .enumerate()
        .filter(|(_, (orig, _))| path_may_still_exist(orig))
        .map(|(idx, _)| idx)
        .collect();

    if survivors.is_empty() {
        return statuses;
    }

    if chunk.len() == 1 {
        statuses[0] = classify_trash_err(&batch_err);
        return statuses;
    }

    // If some paths vanished concurrently (e.g. temp files deleted mid-batch) or were already
    // removed before an item error, retry `trash::delete_all` once on the surviving subset.
    let remaining: Vec<usize> = if survivors.len() < chunk.len() {
        match trash::delete_all(survivors.iter().map(|&idx| &chunk[idx].1)) {
            Ok(()) => return statuses,
            Err(retry_err) => {
                if survivors.len() == 1 {
                    let idx = survivors[0];
                    if path_may_still_exist(&chunk[idx].0) {
                        statuses[idx] = classify_trash_err(&retry_err);
                    }
                    return statuses;
                }
                survivors
                    .into_iter()
                    .filter(|&idx| path_may_still_exist(&chunk[idx].0))
                    .collect()
            }
        }
    } else {
        survivors
    };

    // Classify each remaining survivor individually so unlocked items still succeed and
    // every locked/inaccessible item gets its exact per-item HRESULT classification.
    for idx in remaining {
        if let Err(err) = trash::delete(&chunk[idx].1)
            && path_may_still_exist(&chunk[idx].0)
        {
            statuses[idx] = classify_trash_err(&err);
        }
    }

    statuses
}

#[cfg(windows)]
pub(super) fn delete_to_recycle_bin(path: &Path) -> DeleteStatus {
    delete_batch_to_recycle_bin(&[path.to_path_buf()])
        .into_iter()
        .next()
        .unwrap_or_else(|| {
            DeleteStatus::Failed("Recycle Bin worker returned no status".to_string())
        })
}

#[cfg(windows)]
pub(super) fn delete_batch_to_recycle_bin(paths: &[PathBuf]) -> Vec<DeleteStatus> {
    if paths.is_empty() {
        return Vec::new();
    }

    let item_count = paths.len();
    let pairs: Vec<(PathBuf, PathBuf)> = paths
        .iter()
        .map(|orig| {
            let clean = PathBuf::from(crate::core::platform::strip_verbatim_prefix(orig));
            (orig.clone(), clean)
        })
        .collect();

    // `trash` initializes COM with COINIT_APARTMENTTHREADED via thread-local storage
    // and panics if called from an already-MTA thread. Execute the entire batch on a
    // fresh uninitialized thread so STA initialization always succeeds.
    let handle = match std::thread::Builder::new()
        .name("caliber-recycle-sta".to_string())
        .spawn(move || {
            let mut out = Vec::with_capacity(pairs.len());
            for chunk in pairs.chunks(RECYCLE_BIN_CHUNK_SIZE) {
                out.extend(delete_chunk_on_sta(chunk));
            }
            out
        }) {
        Ok(handle) => handle,
        Err(err) => {
            return vec![
                DeleteStatus::Failed(format!(
                    "Failed to start Recycle Bin worker thread: {err}"
                ));
                item_count
            ];
        }
    };

    match handle.join() {
        Ok(statuses) if statuses.len() == item_count => statuses,
        Ok(mut statuses) => {
            statuses.resize(
                item_count,
                DeleteStatus::Failed("Recycle Bin worker returned incomplete results".to_string()),
            );
            statuses
        }
        Err(_) => vec![
            DeleteStatus::Failed(
                "Recycle Bin worker thread terminated unexpectedly".to_string()
            );
            item_count
        ],
    }
}

#[cfg(windows)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NestedReparseAction {
    UnlinkDir,
    UnlinkFile,
    Skip,
}

#[cfg(any(windows, test))]
fn is_volume_mount_target(target: &Path) -> bool {
    let raw = target.to_string_lossy();
    let stripped = raw
        .strip_prefix(r"\\?\")
        .or_else(|| raw.strip_prefix(r"\??\"))
        .unwrap_or(&raw);
    stripped
        .get(..7)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("volume{"))
}

#[cfg(windows)]
fn is_cloud_placeholder_meta(meta: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    (meta.file_attributes() & CLOUD_PLACEHOLDER_ATTRS) != 0
}

#[cfg(windows)]
fn classify_nested_reparse(path: &Path, meta: &std::fs::Metadata) -> NestedReparseAction {
    if is_cloud_placeholder_meta(meta) {
        return NestedReparseAction::Skip;
    }
    match read_reparse_tag(path) {
        Some(IO_REPARSE_TAG_SYMLINK) => {
            if meta.is_dir() {
                NestedReparseAction::UnlinkDir
            } else {
                NestedReparseAction::UnlinkFile
            }
        }
        Some(IO_REPARSE_TAG_MOUNT_POINT) => match std::fs::read_link(path) {
            Ok(target) if !is_volume_mount_target(&target) => NestedReparseAction::UnlinkDir,
            _ => NestedReparseAction::Skip,
        },
        _ => NestedReparseAction::Skip,
    }
}

#[cfg(windows)]
struct SkippedReparseSummary {
    count: u64,
    first_path: Option<PathBuf>,
}

#[cfg(windows)]
impl SkippedReparseSummary {
    fn new() -> Self {
        Self {
            count: 0,
            first_path: None,
        }
    }

    fn record(&mut self, path: &Path) {
        self.count = self.count.saturating_add(1);
        if self.first_path.is_none() {
            self.first_path = Some(path.to_path_buf());
        }
    }

    fn log_if_any(&self, root: &Path) {
        if let Some(first) = &self.first_path {
            tracing::warn!(
                count = self.count,
                root = %root.display(),
                sample_path = %first.display(),
                "Skipped protected symbolic links or reparse points during permanent delete"
            );
        }
    }
}

#[cfg(windows)]
struct DirDeleteFrame {
    path: PathBuf,
    parent_idx: Option<usize>,
    visited: bool,
    child_locked: bool,
    child_other_failure: bool,
}

#[cfg(windows)]
pub(super) fn delete_permanently_safe(path: &Path) -> DeleteStatus {
    delete_permanently_safe_cancellable(path, &|| false).status
}

#[cfg(windows)]
pub(super) fn delete_permanently_safe_cancellable(
    path: &Path,
    is_cancelled: &dyn Fn() -> bool,
) -> PermanentDeleteOutcome {
    delete_permanently_safe_with_hooks(path, is_cancelled, |_| {})
}

#[cfg(windows)]
fn delete_permanently_safe_with_hooks(
    path: &Path,
    is_cancelled: &dyn Fn() -> bool,
    mut before_read_dir: impl FnMut(&Path),
) -> PermanentDeleteOutcome {
    if is_cancelled() {
        return PermanentDeleteOutcome {
            status: DeleteStatus::Deleted,
            deleted_bytes: Some(0),
            cancelled: true,
        };
    }

    // Strip trailing separators / `.` so `symlink_metadata` inspects a junction itself
    // rather than traversing through a trailing backslash on Windows.
    let root: PathBuf = path.components().collect();
    let root_meta = match std::fs::symlink_metadata(&root) {
        Ok(meta) => meta,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return PermanentDeleteOutcome {
                status: DeleteStatus::Deleted,
                deleted_bytes: Some(0),
                cancelled: false,
            };
        }
        Err(err) => {
            return PermanentDeleteOutcome {
                status: classify_io_delete_err(&err),
                deleted_bytes: Some(0),
                cancelled: false,
            };
        }
    };

    if is_cloud_or_reparse_path(&root, &root_meta) {
        tracing::warn!(
            path = %path.display(),
            "Refused to permanently delete symbolic link or reparse point"
        );
        return PermanentDeleteOutcome {
            status: DeleteStatus::Failed(
                "Skipped protected link or shortcut for safety.".to_string(),
            ),
            deleted_bytes: Some(0),
            cancelled: false,
        };
    }

    if !root_meta.is_dir() {
        let file_bytes = root_meta.len();
        clear_readonly_if_set(&root, &root_meta);
        return match std::fs::remove_file(&root) {
            Ok(()) => PermanentDeleteOutcome {
                status: DeleteStatus::Deleted,
                deleted_bytes: Some(file_bytes),
                cancelled: false,
            },
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => PermanentDeleteOutcome {
                status: DeleteStatus::Deleted,
                deleted_bytes: Some(0),
                cancelled: false,
            },
            Err(err) => PermanentDeleteOutcome {
                status: classify_io_delete_err(&err),
                deleted_bytes: Some(0),
                cancelled: false,
            },
        };
    }

    let mut stack = vec![DirDeleteFrame {
        path: root,
        parent_idx: None,
        visited: false,
        child_locked: false,
        child_other_failure: false,
    }];
    let mut first_locked: Option<String> = None;
    let mut first_failure: Option<String> = None;
    let mut deleted_bytes: u64 = 0;
    let mut skipped_reparse = SkippedReparseSummary::new();

    while let Some(top_idx) = stack.len().checked_sub(1) {
        if is_cancelled() {
            skipped_reparse.log_if_any(path);
            return PermanentDeleteOutcome {
                status: DeleteStatus::Deleted,
                deleted_bytes: Some(deleted_bytes),
                cancelled: true,
            };
        }

        if !stack[top_idx].visited {
            stack[top_idx].visited = true;
            let dir_path = stack[top_idx].path.clone();

            before_read_dir(&dir_path);

            // Re-verify immediately before `read_dir` to close the TOCTOU window where
            // a queued subdirectory is replaced by a junction or symlink before traversal.
            match std::fs::symlink_metadata(&dir_path) {
                Ok(dir_meta) => {
                    if is_cloud_or_reparse_path(&dir_path, &dir_meta) {
                        skipped_reparse.record(&dir_path);
                        stack[top_idx].child_other_failure = true;
                        first_failure.get_or_insert_with(|| {
                            "Skipped protected link or shortcut for safety.".to_string()
                        });
                        continue;
                    }
                    if !dir_meta.is_dir() {
                        stack[top_idx].child_other_failure = true;
                        first_failure.get_or_insert_with(|| {
                            "Directory changed unexpectedly during permanent deletion.".to_string()
                        });
                        continue;
                    }
                }
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
                Err(err) => {
                    match classify_io_delete_err(&err) {
                        DeleteStatus::Locked(msg) => {
                            stack[top_idx].child_locked = true;
                            first_locked.get_or_insert(msg);
                        }
                        DeleteStatus::Failed(msg) => {
                            stack[top_idx].child_other_failure = true;
                            first_failure.get_or_insert(msg);
                        }
                        DeleteStatus::Deleted => {}
                    }
                    continue;
                }
            }

            let entries = match std::fs::read_dir(&dir_path) {
                Ok(entries) => entries,
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
                Err(err) => {
                    match classify_io_delete_err(&err) {
                        DeleteStatus::Locked(msg) => {
                            stack[top_idx].child_locked = true;
                            first_locked.get_or_insert(msg);
                        }
                        DeleteStatus::Failed(msg) => {
                            stack[top_idx].child_other_failure = true;
                            first_failure.get_or_insert(msg);
                        }
                        DeleteStatus::Deleted => {}
                    }
                    continue;
                }
            };

            let mut child_dirs: Vec<PathBuf> = Vec::new();
            for (entry_idx, entry_res) in entries.enumerate() {
                if entry_idx % CANCEL_CHECK_STRIDE == 0 && is_cancelled() {
                    skipped_reparse.log_if_any(path);
                    return PermanentDeleteOutcome {
                        status: DeleteStatus::Deleted,
                        deleted_bytes: Some(deleted_bytes),
                        cancelled: true,
                    };
                }

                let entry = match entry_res {
                    Ok(entry) => entry,
                    Err(err) => {
                        match classify_io_delete_err(&err) {
                            DeleteStatus::Locked(msg) => {
                                stack[top_idx].child_locked = true;
                                first_locked.get_or_insert(msg);
                            }
                            DeleteStatus::Failed(msg) => {
                                stack[top_idx].child_other_failure = true;
                                first_failure.get_or_insert(msg);
                            }
                            DeleteStatus::Deleted => {}
                        }
                        continue;
                    }
                };

                let child_path = entry.path();
                let child_meta = match std::fs::symlink_metadata(&child_path) {
                    Ok(meta) => meta,
                    Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
                    Err(err) => {
                        match classify_io_delete_err(&err) {
                            DeleteStatus::Locked(msg) => {
                                stack[top_idx].child_locked = true;
                                first_locked.get_or_insert(msg);
                            }
                            DeleteStatus::Failed(msg) => {
                                stack[top_idx].child_other_failure = true;
                                first_failure.get_or_insert(msg);
                            }
                            DeleteStatus::Deleted => {}
                        }
                        continue;
                    }
                };

                if is_cloud_or_reparse_path(&child_path, &child_meta) {
                    // Never traverse a nested link. Safe symlinks and non-volume directory
                    // junctions (e.g. pnpm `node_modules/.pnpm`) are unlinked directly so only
                    // the link itself is removed and the target remains untouched.
                    let unlink_res = match classify_nested_reparse(&child_path, &child_meta) {
                        NestedReparseAction::UnlinkDir => std::fs::remove_dir(&child_path),
                        NestedReparseAction::UnlinkFile => std::fs::remove_file(&child_path),
                        NestedReparseAction::Skip => {
                            skipped_reparse.record(&child_path);
                            stack[top_idx].child_other_failure = true;
                            first_failure.get_or_insert_with(|| {
                                "Skipped protected link or shortcut for safety.".to_string()
                            });
                            continue;
                        }
                    };
                    if let Err(err) = unlink_res
                        && err.kind() != std::io::ErrorKind::NotFound
                    {
                        match classify_io_delete_err(&err) {
                            DeleteStatus::Locked(msg) => {
                                stack[top_idx].child_locked = true;
                                first_locked.get_or_insert(msg);
                            }
                            DeleteStatus::Failed(msg) => {
                                stack[top_idx].child_other_failure = true;
                                first_failure.get_or_insert(msg);
                            }
                            DeleteStatus::Deleted => {}
                        }
                    }
                    continue;
                }

                if child_meta.is_dir() {
                    child_dirs.push(child_path);
                } else {
                    let file_bytes = child_meta.len();
                    clear_readonly_if_set(&child_path, &child_meta);
                    match std::fs::remove_file(&child_path) {
                        Ok(()) => {
                            deleted_bytes = deleted_bytes.saturating_add(file_bytes);
                        }
                        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                        Err(err) => match classify_io_delete_err(&err) {
                            DeleteStatus::Locked(msg) => {
                                stack[top_idx].child_locked = true;
                                first_locked.get_or_insert(msg);
                            }
                            DeleteStatus::Failed(msg) => {
                                stack[top_idx].child_other_failure = true;
                                first_failure.get_or_insert(msg);
                            }
                            DeleteStatus::Deleted => {}
                        },
                    }
                }
            }

            for child_dir in child_dirs {
                stack.push(DirDeleteFrame {
                    path: child_dir,
                    parent_idx: Some(top_idx),
                    visited: false,
                    child_locked: false,
                    child_other_failure: false,
                });
            }
        } else if let Some(frame) = stack.pop() {
            let mut frame_locked = frame.child_locked;
            let mut frame_other = frame.child_other_failure;
            let mut remove_err: Option<std::io::Error> = None;

            match std::fs::symlink_metadata(&frame.path) {
                Ok(meta) => {
                    if is_cloud_or_reparse_path(&frame.path, &meta) {
                        skipped_reparse.record(&frame.path);
                        frame_other = true;
                        first_failure.get_or_insert_with(|| {
                            "Skipped protected link or shortcut for safety.".to_string()
                        });
                    } else {
                        clear_readonly_if_set(&frame.path, &meta);
                        if let Err(err) = std::fs::remove_dir(&frame.path)
                            && err.kind() != std::io::ErrorKind::NotFound
                        {
                            remove_err = Some(err);
                        }
                    }
                }
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                Err(err) => {
                    remove_err = Some(err);
                }
            }

            if let Some(err) = remove_err {
                if err.raw_os_error() == Some(WIN32_ERROR_DIR_NOT_EMPTY) {
                    if !frame_locked && !frame_other {
                        tracing::debug!(
                            path = %frame.path.display(),
                            error = %err,
                            "Directory remained non-empty during permanent delete"
                        );
                        frame_other = true;
                        first_failure.get_or_insert_with(|| {
                            "Directory could not be removed because some items remained inside."
                                .to_string()
                        });
                    }
                } else {
                    match classify_io_delete_err(&err) {
                        DeleteStatus::Locked(msg) => {
                            frame_locked = true;
                            first_locked.get_or_insert(msg);
                        }
                        DeleteStatus::Failed(msg) => {
                            frame_other = true;
                            first_failure.get_or_insert(msg);
                        }
                        DeleteStatus::Deleted => {}
                    }
                }

                if let Some(parent) = frame.parent_idx.and_then(|idx| stack.get_mut(idx)) {
                    parent.child_locked |= frame_locked;
                    parent.child_other_failure |= frame_other;
                } else {
                    skipped_reparse.log_if_any(path);
                    let status = if frame_other {
                        DeleteStatus::Failed(first_failure.unwrap_or_else(|| {
                            "Unable to permanently delete directory.".to_string()
                        }))
                    } else if frame_locked {
                        DeleteStatus::Locked(first_locked.unwrap_or_else(|| {
                            "Directory contains files currently in use by another app.".to_string()
                        }))
                    } else {
                        DeleteStatus::Failed("Unable to permanently delete directory.".to_string())
                    };
                    return PermanentDeleteOutcome {
                        status,
                        deleted_bytes: Some(deleted_bytes),
                        cancelled: false,
                    };
                }
            } else if frame_other || frame_locked {
                // Propagate reparse refusal if directory itself was turned into a reparse point.
                if let Some(parent) = frame.parent_idx.and_then(|idx| stack.get_mut(idx)) {
                    parent.child_locked |= frame_locked;
                    parent.child_other_failure |= frame_other;
                } else if path_may_still_exist(&frame.path) {
                    skipped_reparse.log_if_any(path);
                    let status = if frame_other {
                        DeleteStatus::Failed(first_failure.unwrap_or_else(|| {
                            "Unable to permanently delete directory.".to_string()
                        }))
                    } else {
                        DeleteStatus::Locked(first_locked.unwrap_or_else(|| {
                            "Directory contains files currently in use by another app.".to_string()
                        }))
                    };
                    return PermanentDeleteOutcome {
                        status,
                        deleted_bytes: Some(deleted_bytes),
                        cancelled: false,
                    };
                }
            }
        }
    }

    skipped_reparse.log_if_any(path);
    PermanentDeleteOutcome {
        status: DeleteStatus::Deleted,
        deleted_bytes: Some(deleted_bytes),
        cancelled: false,
    }
}

#[cfg(test)]
mod tests {
    #[cfg(windows)]
    use super::super::{HygienePlatform, Win32HygienePlatform};
    use super::*;

    #[cfg(windows)]
    #[test]
    fn delete_permanently_clears_readonly_file_and_dir_and_refuses_junction_without_deleting_outside_target()
     {
        use std::fs;
        use tempfile::TempDir;

        let dir = TempDir::new().unwrap();
        let outside_dir = dir.path().join("outside");
        fs::create_dir_all(&outside_dir).unwrap();
        let keep_file = outside_dir.join("keep.txt");
        fs::write(&keep_file, b"preserve me").unwrap();

        // 1. Read-only standalone file
        let ro_file = dir.path().join("readonly.txt");
        fs::write(&ro_file, b"ro-file").unwrap();
        let mut file_perms = fs::metadata(&ro_file).unwrap().permissions();
        file_perms.set_readonly(true);
        fs::set_permissions(&ro_file, file_perms).unwrap();

        // 2. Read-only standalone subdirectory with read-only child
        let ro_dir = dir.path().join("readonly-dir");
        fs::create_dir_all(&ro_dir).unwrap();
        let ro_inner = ro_dir.join("inner.txt");
        fs::write(&ro_inner, b"ro-inner").unwrap();
        let mut inner_perms = fs::metadata(&ro_inner).unwrap().permissions();
        inner_perms.set_readonly(true);
        fs::set_permissions(&ro_inner, inner_perms).unwrap();
        let mut dir_perms = fs::metadata(&ro_dir).unwrap().permissions();
        dir_perms.set_readonly(true);
        fs::set_permissions(&ro_dir, dir_perms).unwrap();

        // 3. Standalone NTFS junction pointing to outside_dir
        let standalone_junction = dir.path().join("standalone-junction");
        let status = std::process::Command::new("cmd")
            .args([
                "/C",
                "mklink",
                "/J",
                &standalone_junction.to_string_lossy(),
                &outside_dir.to_string_lossy(),
            ])
            .status()
            .unwrap();
        assert!(status.success(), "mklink /J should succeed");

        // 4. Container directory holding read-only file, read-only subdir, and nested junction
        let mixed_dir = dir.path().join("mixed");
        let mixed_ro_sub = mixed_dir.join("ro-sub");
        fs::create_dir_all(&mixed_ro_sub).unwrap();
        let mixed_ro_file = mixed_dir.join("ro.txt");
        fs::write(&mixed_ro_file, b"ro").unwrap();
        let mut p = fs::metadata(&mixed_ro_file).unwrap().permissions();
        p.set_readonly(true);
        fs::set_permissions(&mixed_ro_file, p).unwrap();

        let mixed_sub_file = mixed_ro_sub.join("sub.txt");
        fs::write(&mixed_sub_file, b"sub").unwrap();
        let mut p = fs::metadata(&mixed_sub_file).unwrap().permissions();
        p.set_readonly(true);
        fs::set_permissions(&mixed_sub_file, p).unwrap();
        let mut p = fs::metadata(&mixed_ro_sub).unwrap().permissions();
        p.set_readonly(true);
        fs::set_permissions(&mixed_ro_sub, p).unwrap();

        let nested_junction = mixed_dir.join("nested-junction");
        let status = std::process::Command::new("cmd")
            .args([
                "/C",
                "mklink",
                "/J",
                &nested_junction.to_string_lossy(),
                &outside_dir.to_string_lossy(),
            ])
            .status()
            .unwrap();
        assert!(status.success(), "nested mklink /J should succeed");

        let platform = Win32HygienePlatform::new();

        assert_eq!(platform.delete_permanently(&ro_file), DeleteStatus::Deleted);
        assert!(!ro_file.exists());

        assert_eq!(platform.delete_permanently(&ro_dir), DeleteStatus::Deleted);
        assert!(!ro_dir.exists());

        assert!(matches!(
            platform.delete_permanently(&standalone_junction),
            DeleteStatus::Failed(_)
        ));
        assert!(fs::symlink_metadata(&standalone_junction).is_ok());
        assert_eq!(fs::read(&keep_file).unwrap(), b"preserve me");

        // Nested directory junction (e.g. pnpm `node_modules/.pnpm`) is unlinked cleanly
        // without ever descending into or modifying `outside_dir`.
        assert_eq!(
            platform.delete_permanently(&mixed_dir),
            DeleteStatus::Deleted
        );
        assert!(!mixed_dir.exists());
        assert!(!mixed_ro_file.exists());
        assert!(!mixed_ro_sub.exists());
        assert!(fs::symlink_metadata(&nested_junction).is_err());
        assert_eq!(fs::read(&keep_file).unwrap(), b"preserve me");

        // Trailing-backslash junction must also be refused without touching target
        let trailing_junction = PathBuf::from(format!("{}\\", standalone_junction.display()));
        assert!(matches!(
            platform.delete_permanently(&trailing_junction),
            DeleteStatus::Failed(_)
        ));
        assert!(fs::symlink_metadata(&standalone_junction).is_ok());
        assert_eq!(fs::read(&keep_file).unwrap(), b"preserve me");

        // Clean up remaining root junction cleanly before TempDir drops.
        let _ = fs::remove_dir(&standalone_junction);
    }

    #[cfg(windows)]
    #[test]
    fn delete_permanently_unlinks_dangling_nested_junction_and_counts_partial_bytes_and_cancels() {
        use std::fs::{self, OpenOptions};
        use std::os::windows::fs::OpenOptionsExt;
        use std::sync::atomic::{AtomicBool, Ordering};
        use tempfile::TempDir;

        let dir = TempDir::new().unwrap();

        // 1. Dangling nested junction (target removed first, as happens inside `.pnpm`)
        let temp_target = dir.path().join("ephemeral-target");
        fs::create_dir_all(&temp_target).unwrap();
        let pnpm_like = dir.path().join("pnpm-like");
        fs::create_dir_all(&pnpm_like).unwrap();
        let dangling_junction = pnpm_like.join("linked-pkg");
        let status = std::process::Command::new("cmd")
            .args([
                "/C",
                "mklink",
                "/J",
                &dangling_junction.to_string_lossy(),
                &temp_target.to_string_lossy(),
            ])
            .status()
            .unwrap();
        assert!(status.success(), "mklink /J should succeed");
        fs::remove_dir(&temp_target).unwrap();

        let outcome = delete_permanently_safe_cancellable(&pnpm_like, &|| false);
        assert_eq!(outcome.status, DeleteStatus::Deleted);
        assert!(!outcome.cancelled);
        assert!(!pnpm_like.exists());

        // 2. Partial failure still reports exact bytes removed for unlocked siblings
        let partial_dir = dir.path().join("partial");
        fs::create_dir_all(&partial_dir).unwrap();
        let unlocked = partial_dir.join("unlocked.bin");
        let locked = partial_dir.join("locked.bin");
        fs::write(&unlocked, vec![7_u8; 4096]).unwrap();
        fs::write(&locked, vec![9_u8; 1024]).unwrap();
        let _lock = OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(0)
            .open(&locked)
            .unwrap();

        let partial = delete_permanently_safe_cancellable(&partial_dir, &|| false);
        assert!(matches!(partial.status, DeleteStatus::Locked(_)));
        assert_eq!(partial.deleted_bytes, Some(4096));
        assert!(!unlocked.exists());
        assert!(locked.exists());

        // 3. Cancellation mid-tree stops early and preserves remaining subtrees
        let cancel_root = dir.path().join("cancel-root");
        let sub_a = cancel_root.join("a");
        let sub_b = cancel_root.join("b");
        fs::create_dir_all(&sub_a).unwrap();
        fs::create_dir_all(&sub_b).unwrap();
        fs::write(sub_a.join("one.bin"), vec![1_u8; 128]).unwrap();
        fs::write(sub_b.join("two.bin"), vec![2_u8; 256]).unwrap();

        let cancel_flag = AtomicBool::new(false);
        let cancel_on = cancel_root.clone();
        let cancelled = delete_permanently_safe_with_hooks(
            &cancel_root,
            &|| cancel_flag.load(Ordering::Acquire),
            |visiting| {
                if visiting != cancel_on {
                    cancel_flag.store(true, Ordering::Release);
                }
            },
        );
        assert!(cancelled.cancelled);
        assert!(
            sub_a.join("one.bin").exists() || sub_b.join("two.bin").exists(),
            "cancellation should leave at least one subtree untouched"
        );
    }

    #[test]
    fn volume_mount_target_detection_distinguishes_volume_guids_from_drive_junctions() {
        assert!(is_volume_mount_target(Path::new(
            r"\\?\Volume{01234567-89ab-cdef-0123-456789abcdef}\"
        )));
        assert!(is_volume_mount_target(Path::new(
            r"\??\VOLUME{01234567-89ab-cdef-0123-456789abcdef}\"
        )));
        assert!(!is_volume_mount_target(Path::new(
            r"\\?\C:\Users\dev\node_modules\.pnpm\pkg"
        )));
        assert!(!is_volume_mount_target(Path::new(r"C:\Temp\folder")));
    }

    #[cfg(windows)]
    #[test]
    fn delete_permanently_preserves_locked_on_dir_not_empty_from_locked_child_while_deleting_unlocked_siblings()
     {
        use std::fs::{self, OpenOptions};
        use std::os::windows::fs::OpenOptionsExt;
        use tempfile::TempDir;

        let dir = TempDir::new().unwrap();
        let container = dir.path().join("container");
        let sub = container.join("sub");
        fs::create_dir_all(&sub).unwrap();

        let unlocked_top = container.join("unlocked.tmp");
        let unlocked_nested = sub.join("unlocked-nested.tmp");
        let locked_nested = sub.join("locked.tmp");
        fs::write(&unlocked_top, b"delete-me").unwrap();
        fs::write(&unlocked_nested, b"delete-me-too").unwrap();
        fs::write(&locked_nested, b"keep-locked").unwrap();

        // Hold exclusive handle (`share_mode(0)`) to trigger genuine ERROR_SHARING_VIOLATION (32).
        let _lock_guard = OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(0)
            .open(&locked_nested)
            .unwrap();

        let platform = Win32HygienePlatform::new();
        let status = platform.delete_permanently(&container);

        assert!(
            matches!(status, DeleteStatus::Locked(_)),
            "expected DeleteStatus::Locked when ERROR_DIR_NOT_EMPTY is caused solely by locked child, got: {status:?}"
        );
        assert!(
            !unlocked_top.exists(),
            "unlocked top sibling must be deleted"
        );
        assert!(
            !unlocked_nested.exists(),
            "unlocked nested sibling must be deleted"
        );
        assert!(locked_nested.exists(), "locked child remains intact");
    }

    #[cfg(windows)]
    #[test]
    fn delete_permanently_rechecks_reparse_immediately_before_read_dir() {
        use std::fs;
        use tempfile::TempDir;

        let dir = TempDir::new().unwrap();
        let outside_dir = dir.path().join("outside");
        fs::create_dir_all(&outside_dir).unwrap();
        let keep_file = outside_dir.join("keep.txt");
        fs::write(&keep_file, b"must survive").unwrap();

        let target_root = dir.path().join("target");
        let queued_sub = target_root.join("sub");
        fs::create_dir_all(&queued_sub).unwrap();

        let swapped_sub = queued_sub.clone();
        let outside_clone = outside_dir.clone();
        let status = delete_permanently_safe_with_hooks(&target_root, &|| false, |dir_path| {
            if dir_path == swapped_sub {
                fs::remove_dir(&swapped_sub).expect("remove queued empty subdir");
                let mk = std::process::Command::new("cmd")
                    .args([
                        "/C",
                        "mklink",
                        "/J",
                        &swapped_sub.to_string_lossy(),
                        &outside_clone.to_string_lossy(),
                    ])
                    .status()
                    .expect("spawn mklink /J");
                assert!(mk.success(), "mklink /J should succeed");
            }
        })
        .status;

        assert!(
            keep_file.exists(),
            "outside target file must survive when a queued subdir becomes a junction before read_dir"
        );
        match status {
            DeleteStatus::Failed(reason) => {
                assert!(
                    !reason.contains("reparse point") && !reason.contains("os error"),
                    "unexpected raw error text: {reason}"
                );
            }
            other => panic!("expected DeleteStatus::Failed, got {other:?}"),
        }

        let _ = fs::remove_dir(&queued_sub);
    }

    #[test]
    fn classify_trash_err_distinguishes_sharing_locks_from_access_denied() {
        for locked_hr in [0x8027_000C_u32, 0x8027_000D, 0x8007_0020, 0x8007_0021] {
            let err = trash::Error::Os {
                code: locked_hr as i32,
                description: format!("hr={locked_hr:#010x}"),
            };
            assert!(
                matches!(classify_trash_err(&err), DeleteStatus::Locked(_)),
                "expected Locked for HRESULT {locked_hr:#010x}"
            );
        }

        for failed_hr in [0x8027_0007_u32, 0x8007_0005] {
            let err = trash::Error::Os {
                code: failed_hr as i32,
                description: format!("access denied ({failed_hr:#010x})"),
            };
            assert!(
                matches!(classify_trash_err(&err), DeleteStatus::Failed(_)),
                "expected Failed for HRESULT {failed_hr:#010x}"
            );
        }

        assert!(matches!(
            classify_io_delete_err(&std::io::Error::from_raw_os_error(32)),
            DeleteStatus::Locked(_)
        ));
        assert!(matches!(
            classify_io_delete_err(&std::io::Error::from_raw_os_error(33)),
            DeleteStatus::Locked(_)
        ));
        assert!(matches!(
            classify_io_delete_err(&std::io::Error::from_raw_os_error(5)),
            DeleteStatus::Failed(_)
        ));
    }

    #[test]
    fn an_item_that_windows_cannot_recycle_is_reported_as_left_in_place() {
        for (code, expected) in [
            (0x8027_0037_u32, "Too large for the Recycle Bin"),
            (0x8027_0036, "no Recycle Bin"),
            (0x8027_003A, "no Recycle Bin"),
        ] {
            let err = trash::Error::Os {
                code: code as i32,
                description: format!("windows error: C:\\target: refused ({code:#010x})"),
            };
            let DeleteStatus::Failed(reason) = classify_trash_err(&err) else {
                panic!("expected Failed for {code:#010x}");
            };
            assert!(reason.contains(expected), "{reason}");
            assert!(reason.contains("left in place"), "{reason}");
        }
    }

    #[test]
    fn classify_delete_errors_hide_raw_os_codes_and_hresults() {
        for locked_hr in [0x8027_000C_u32, 0x8027_000D, 0x8007_0020, 0x8007_0021] {
            let err = trash::Error::Os {
                code: locked_hr as i32,
                description: format!("HRESULT({locked_hr:#010X}) sharing violation"),
            };
            match classify_trash_err(&err) {
                DeleteStatus::Locked(reason) => {
                    assert!(!reason.is_empty());
                    assert!(
                        !reason.contains("0x80")
                            && !reason.contains("HRESULT")
                            && !reason.contains("os error"),
                        "leaked raw trash lock error: {reason}"
                    );
                }
                other => panic!("expected Locked, got {other:?}"),
            }
        }

        for failed_hr in [0x8027_0007_u32, 0x8007_0005, 0x8000_4005] {
            let err = trash::Error::Os {
                code: failed_hr as i32,
                description: format!("HRESULT({failed_hr:#010X}) failure"),
            };
            match classify_trash_err(&err) {
                DeleteStatus::Failed(reason) => {
                    assert!(!reason.is_empty());
                    assert!(
                        !reason.contains("0x80")
                            && !reason.contains("HRESULT")
                            && !reason.contains("os error"),
                        "leaked raw trash failure: {reason}"
                    );
                }
                other => panic!("expected Failed, got {other:?}"),
            }
        }

        for raw_code in [32, 33, 5, 145] {
            let status = classify_io_delete_err(&std::io::Error::from_raw_os_error(raw_code));
            let reason = match status {
                DeleteStatus::Locked(msg) | DeleteStatus::Failed(msg) => msg,
                DeleteStatus::Deleted => panic!("expected error status for os code {raw_code}"),
            };
            assert!(
                !reason.contains("os error") && !reason.contains(&raw_code.to_string()),
                "leaked raw os error {raw_code} in: {reason}"
            );
        }
    }

    #[test]
    fn path_may_still_exist_treats_only_not_found_as_vanished() {
        use tempfile::TempDir;

        assert!(metadata_result_may_exist(&Ok(())));
        assert!(metadata_result_may_exist::<()>(&Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "access denied",
        ))));
        assert!(!metadata_result_may_exist::<()>(&Err(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "missing",
        ))));

        let dir = TempDir::new().unwrap();
        let existing = dir.path().join("present.tmp");
        std::fs::write(&existing, b"data").unwrap();
        let missing = dir.path().join("vanished.tmp");

        assert!(path_may_still_exist(&existing));
        assert!(!path_may_still_exist(&missing));
    }

    #[cfg(windows)]
    #[test]
    fn delete_permanently_safe_removes_wof_compressed_root_and_nested_files() {
        use tempfile::TempDir;

        let dir = TempDir::new().unwrap();
        let root_file = dir.path().join("wof-root.bin");
        if !crate::core::platform::reparse::try_create_wof_compressed_file(&root_file, 65_536) {
            return;
        }

        let root_outcome = delete_permanently_safe_cancellable(&root_file, &|| false);
        assert_eq!(root_outcome.status, DeleteStatus::Deleted);
        assert_eq!(root_outcome.deleted_bytes, Some(65_536));
        assert!(!root_file.exists());

        let nested_dir = dir.path().join("cache-dir");
        std::fs::create_dir(&nested_dir).unwrap();
        let nested_file = nested_dir.join("wof-nested.bin");
        assert!(
            crate::core::platform::reparse::try_create_wof_compressed_file(&nested_file, 65_536)
        );

        let dir_outcome = delete_permanently_safe_cancellable(&nested_dir, &|| false);
        assert_eq!(dir_outcome.status, DeleteStatus::Deleted);
        assert_eq!(dir_outcome.deleted_bytes, Some(65_536));
        assert!(!nested_dir.exists());
    }
}
