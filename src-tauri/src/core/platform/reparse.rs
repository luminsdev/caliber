//! Isolated Win32 reparse-tag inspection and safe reparse/cloud classification.
//!
//! Regular files compressed by Windows Overlay Filter (CompactOS / `IO_REPARSE_TAG_WOF`)
//! carry `FILE_ATTRIBUTE_REPARSE_POINT` on Windows even though they are normal local files.
//! All other reparse points (symlinks, directory junctions, volume mount points, AppExecLink
//! stubs, cloud filter tags, and unreadable tags) and any offline/recall cloud placeholder
//! attributes fail closed.

#![allow(
    unsafe_code,
    reason = "Isolated Win32 FindFirstFileW reparse-tag query for discriminating WOF-compressed regular files from links and cloud placeholders"
)]

use std::fs;
use std::path::Path;

pub const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x0000_0010;
pub const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0000_0400;
pub const FILE_ATTRIBUTE_OFFLINE: u32 = 0x0000_1000;
pub const FILE_ATTRIBUTE_RECALL_ON_OPEN: u32 = 0x0004_0000;
pub const FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS: u32 = 0x0040_0000;

pub const CLOUD_PLACEHOLDER_ATTRS: u32 =
    FILE_ATTRIBUTE_OFFLINE | FILE_ATTRIBUTE_RECALL_ON_OPEN | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS;

/// NTFS directory junction or volume mount point.
#[cfg_attr(not(windows), allow(dead_code))]
pub const IO_REPARSE_TAG_MOUNT_POINT: u32 = 0xA000_0003;
/// NTFS symbolic link (file or directory).
#[cfg_attr(not(windows), allow(dead_code))]
pub const IO_REPARSE_TAG_SYMLINK: u32 = 0xA000_000C;
/// Windows Overlay Filter (CompactOS / WOF-compressed regular file).
pub const IO_REPARSE_TAG_WOF: u32 = 0x8000_0017;

/// Reads the Win32 reparse tag (`WIN32_FIND_DATAW.dwReserved0`) for `path` without following
/// the reparse point or hydrating cloud placeholders.
///
/// Returns `None` when the path cannot be queried or does not carry `FILE_ATTRIBUTE_REPARSE_POINT`.
#[cfg(windows)]
pub fn read_reparse_tag(path: &Path) -> Option<u32> {
    use std::os::windows::ffi::OsStrExt;
    use std::path::PathBuf;

    use windows::Win32::Foundation::{HANDLE, INVALID_HANDLE_VALUE};
    use windows::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_REPARSE_POINT as WIN32_FILE_ATTRIBUTE_REPARSE_POINT, FindClose,
        FindFirstFileW, WIN32_FIND_DATAW,
    };
    use windows::core::PCWSTR;

    struct FindHandleGuard(HANDLE);

    impl Drop for FindHandleGuard {
        fn drop(&mut self) {
            if !self.0.is_invalid() && self.0 != INVALID_HANDLE_VALUE {
                // SAFETY: `self.0` was opened by `FindFirstFileW` and is closed once on drop.
                unsafe {
                    let _ = FindClose(self.0);
                }
            }
        }
    }

    let normalized: PathBuf = path.components().collect();
    let wide: Vec<u16> = normalized
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut data = WIN32_FIND_DATAW::default();
    // SAFETY: `wide` is a valid NUL-terminated UTF-16 path and `data` is a writable stack struct.
    // `FindFirstFileW` inspects directory-entry metadata without following the reparse point or
    // hydrating cloud placeholders.
    let handle = unsafe { FindFirstFileW(PCWSTR(wide.as_ptr()), &mut data) }.ok()?;
    let _guard = FindHandleGuard(handle);
    if (data.dwFileAttributes & WIN32_FILE_ATTRIBUTE_REPARSE_POINT.0) == 0 {
        return None;
    }
    Some(data.dwReserved0)
}

/// Returns `true` when non-following attributes represent a symlink or non-WOF reparse point.
///
/// `read_tag` is invoked only when `FILE_ATTRIBUTE_REPARSE_POINT` is set on a non-symlink,
/// non-directory entry that has no cloud-placeholder attributes. Only `Some(IO_REPARSE_TAG_WOF)`
/// is treated as a regular file; all other tags and failed lookups fail closed (`true`).
pub fn is_reparse_or_symlink_with_tag(
    is_symlink: bool,
    is_dir: bool,
    file_attributes: u32,
    read_tag: impl FnOnce() -> Option<u32>,
) -> bool {
    if is_symlink {
        return true;
    }
    if (file_attributes & FILE_ATTRIBUTE_REPARSE_POINT) == 0 {
        return false;
    }
    if is_dir
        || (file_attributes & FILE_ATTRIBUTE_DIRECTORY) != 0
        || (file_attributes & CLOUD_PLACEHOLDER_ATTRS) != 0
    {
        return true;
    }
    !matches!(read_tag(), Some(IO_REPARSE_TAG_WOF))
}

/// Returns `true` when non-following attributes represent a symlink, cloud placeholder,
/// or non-WOF reparse point.
///
/// `read_tag` is invoked only on the rare path where a non-symlink, non-directory,
/// non-cloud entry carries `FILE_ATTRIBUTE_REPARSE_POINT`.
pub fn is_cloud_or_reparse_with_tag(
    is_symlink: bool,
    is_dir: bool,
    file_attributes: u32,
    read_tag: impl FnOnce() -> Option<u32>,
) -> bool {
    if is_symlink || (file_attributes & CLOUD_PLACEHOLDER_ATTRS) != 0 {
        return true;
    }
    is_reparse_or_symlink_with_tag(false, is_dir, file_attributes, read_tag)
}

#[cfg(windows)]
fn windows_file_attributes(meta: &fs::Metadata) -> u32 {
    use std::os::windows::fs::MetadataExt;
    meta.file_attributes()
}

/// Returns `true` if `meta` for `path` describes a symlink or a non-WOF NTFS reparse point.
pub fn is_reparse_or_symlink_path(path: &Path, meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        is_reparse_or_symlink_with_tag(
            meta.file_type().is_symlink(),
            meta.is_dir(),
            windows_file_attributes(meta),
            || read_reparse_tag(path),
        )
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        meta.file_type().is_symlink()
    }
}

/// Returns `true` if `meta` for `path` describes a symlink, cloud placeholder, or non-WOF
/// NTFS reparse point.
pub fn is_cloud_or_reparse_path(path: &Path, meta: &fs::Metadata) -> bool {
    is_cloud_or_reparse_lazy(meta, || path)
}

/// Like [`is_cloud_or_reparse_path`], but constructs the entry path lazily so directory-walk
/// hot paths avoid allocating a `PathBuf` unless `FILE_ATTRIBUTE_REPARSE_POINT` is set on a
/// regular-file candidate.
pub fn is_cloud_or_reparse_lazy<P: AsRef<Path>>(
    meta: &fs::Metadata,
    get_path: impl FnOnce() -> P,
) -> bool {
    #[cfg(windows)]
    {
        is_cloud_or_reparse_with_tag(
            meta.file_type().is_symlink(),
            meta.is_dir(),
            windows_file_attributes(meta),
            || {
                let path = get_path();
                read_reparse_tag(path.as_ref())
            },
        )
    }
    #[cfg(not(windows))]
    {
        let _ = get_path;
        meta.file_type().is_symlink()
    }
}

#[cfg(all(windows, test))]
pub(crate) fn try_create_wof_compressed_file(path: &Path, byte_len: usize) -> bool {
    use std::process::Command;

    if fs::write(path, vec![b'C'; byte_len]).is_err() {
        return false;
    }
    let Ok(output) = Command::new("compact.exe")
        .args(["/c", "/exe:xpress4k"])
        .arg(path)
        .output()
    else {
        return false;
    };
    output.status.success()
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    const IO_REPARSE_TAG_APPEXECLINK: u32 = 0x8000_001B;
    const IO_REPARSE_TAG_CLOUD: u32 = 0x9000_001A;
    const FILE_ATTRIBUTE_ARCHIVE: u32 = 0x0020;

    #[test]
    fn regular_file_without_reparse_attr_skips_tag_lookup() {
        let called = Cell::new(false);
        assert!(!is_reparse_or_symlink_with_tag(
            false,
            false,
            FILE_ATTRIBUTE_ARCHIVE,
            || {
                called.set(true);
                None
            }
        ));
        assert!(!is_cloud_or_reparse_with_tag(
            false,
            false,
            FILE_ATTRIBUTE_ARCHIVE,
            || {
                called.set(true);
                None
            }
        ));
        assert!(!called.get());
    }

    #[test]
    fn wof_compressed_regular_file_is_treated_as_normal_file() {
        let attrs = FILE_ATTRIBUTE_ARCHIVE | FILE_ATTRIBUTE_REPARSE_POINT;
        assert!(!is_reparse_or_symlink_with_tag(false, false, attrs, || {
            Some(IO_REPARSE_TAG_WOF)
        }));
        assert!(!is_cloud_or_reparse_with_tag(false, false, attrs, || {
            Some(IO_REPARSE_TAG_WOF)
        }));
    }

    #[test]
    fn wof_tag_is_never_exempted_for_directories_symlinks_or_cloud_placeholders() {
        let called = Cell::new(false);
        let dir_reparse = FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT;
        assert!(is_cloud_or_reparse_with_tag(
            false,
            true,
            dir_reparse,
            || {
                called.set(true);
                Some(IO_REPARSE_TAG_WOF)
            }
        ));
        assert!(is_cloud_or_reparse_with_tag(
            false,
            false,
            dir_reparse,
            || {
                called.set(true);
                Some(IO_REPARSE_TAG_WOF)
            }
        ));
        assert!(is_cloud_or_reparse_with_tag(
            true,
            false,
            FILE_ATTRIBUTE_REPARSE_POINT,
            || {
                called.set(true);
                Some(IO_REPARSE_TAG_WOF)
            }
        ));
        for cloud_attr in [
            FILE_ATTRIBUTE_OFFLINE,
            FILE_ATTRIBUTE_RECALL_ON_OPEN,
            FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS,
        ] {
            let attrs = FILE_ATTRIBUTE_REPARSE_POINT | cloud_attr;
            assert!(is_reparse_or_symlink_with_tag(false, false, attrs, || {
                called.set(true);
                Some(IO_REPARSE_TAG_WOF)
            }));
            assert!(is_cloud_or_reparse_with_tag(false, false, attrs, || {
                called.set(true);
                Some(IO_REPARSE_TAG_WOF)
            }));
        }
        assert!(
            !called.get(),
            "directory, symlink, and cloud checks must short-circuit without calling read_tag"
        );
    }

    #[test]
    fn non_wof_and_unreadable_reparse_tags_fail_closed() {
        let attrs = FILE_ATTRIBUTE_REPARSE_POINT;
        for tag in [
            None,
            Some(IO_REPARSE_TAG_SYMLINK),
            Some(IO_REPARSE_TAG_MOUNT_POINT),
            Some(IO_REPARSE_TAG_APPEXECLINK),
            Some(IO_REPARSE_TAG_CLOUD),
            Some(0xDEAD_BEEF),
        ] {
            assert!(
                is_reparse_or_symlink_with_tag(false, false, attrs, || tag),
                "expected tag {tag:#x?} to fail closed in is_reparse_or_symlink_with_tag"
            );
            assert!(
                is_cloud_or_reparse_with_tag(false, false, attrs, || tag),
                "expected tag {tag:#x?} to fail closed in is_cloud_or_reparse_with_tag"
            );
        }
    }

    #[test]
    fn cloud_placeholder_without_reparse_attr_is_still_detected() {
        for cloud_attr in [
            FILE_ATTRIBUTE_OFFLINE,
            FILE_ATTRIBUTE_RECALL_ON_OPEN,
            FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS,
        ] {
            assert!(is_cloud_or_reparse_with_tag(
                false,
                false,
                cloud_attr,
                || { unreachable!("read_tag must not be called for cloud attributes") }
            ));
        }
    }

    #[cfg(windows)]
    #[test]
    fn real_wof_compressed_file_is_classified_as_regular_file() {
        use std::os::windows::fs::MetadataExt;

        let dir = tempfile::TempDir::new().unwrap();
        let file_path = dir.path().join("compact-sample.bin");
        assert!(
            try_create_wof_compressed_file(&file_path, 65_536),
            "compact.exe /c /exe:xpress4k should compress a 64 KiB file on NTFS"
        );

        let meta = fs::symlink_metadata(&file_path).unwrap();
        // When the volume/filter exposes `FILE_ATTRIBUTE_REPARSE_POINT` for WOF files,
        // `read_reparse_tag` must report `IO_REPARSE_TAG_WOF`.
        if (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
            assert_eq!(read_reparse_tag(&file_path), Some(IO_REPARSE_TAG_WOF));
        }
        assert!(!is_reparse_or_symlink_path(&file_path, &meta));
        assert!(!is_cloud_or_reparse_path(&file_path, &meta));
    }

    #[cfg(windows)]
    #[test]
    fn real_directory_junction_reports_mount_point_tag_and_is_rejected() {
        use std::process::Command;

        let dir = tempfile::TempDir::new().unwrap();
        let target = dir.path().join("target-dir");
        let junction = dir.path().join("junction-dir");
        fs::create_dir(&target).unwrap();

        let status = Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&junction)
            .arg(&target)
            .status()
            .unwrap();
        assert!(
            status.success(),
            "mklink /J should succeed without elevation"
        );

        let meta = fs::symlink_metadata(&junction).unwrap();
        assert_eq!(
            read_reparse_tag(&junction),
            Some(IO_REPARSE_TAG_MOUNT_POINT)
        );
        assert!(is_reparse_or_symlink_path(&junction, &meta));
        assert!(is_cloud_or_reparse_path(&junction, &meta));
    }
}
