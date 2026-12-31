//! Canonical path allowlist & symlink/NTFS-junction containment guards.
//!
//! Every cache scan and deletion path in `hygiene` passes through this module
//! to guarantee zero path-traversal or reparse-point escapes.

use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf, Prefix};

use crate::core::config::HygieneConfig;
use crate::core::error::{AppError, ErrorCode};
use crate::core::platform::hygiene::{KnownCacheSpec, RadarEnvRoots};
use crate::core::platform::{is_unc_or_device_path, strip_verbatim_prefix};
use crate::modules::hygiene::radar::{ZONE1_LOCAL_APPDATA_SKIP, ZONE2_APPDATA_SKIP};

#[cfg(windows)]
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
#[cfg(windows)]
const FILE_ATTRIBUTE_OFFLINE: u32 = 0x1000;
#[cfg(windows)]
const FILE_ATTRIBUTE_RECALL_ON_OPEN: u32 = 0x0004_0000;
#[cfg(windows)]
const FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS: u32 = 0x0040_0000;
#[cfg(windows)]
const CLOUD_OR_REPARSE_ATTRS: u32 = FILE_ATTRIBUTE_REPARSE_POINT
    | FILE_ATTRIBUTE_OFFLINE
    | FILE_ATTRIBUTE_RECALL_ON_OPEN
    | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS;

/// Returns `true` if the provided non-following metadata describes a symlink
/// or a Windows NTFS reparse point (junction/mount point).
pub fn metadata_is_reparse_or_symlink(meta: &fs::Metadata) -> bool {
    if meta.file_type().is_symlink() {
        return true;
    }

    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
            return true;
        }
    }

    false
}

/// Returns `true` if the provided non-following metadata describes a symlink,
/// a Windows NTFS reparse point, or a cloud placeholder / offline file
/// (`REPARSE_POINT`, `OFFLINE`, `RECALL_ON_OPEN`, `RECALL_ON_DATA_ACCESS`).
pub fn metadata_is_cloud_or_reparse(meta: &fs::Metadata) -> bool {
    if meta.file_type().is_symlink() {
        return true;
    }

    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if (meta.file_attributes() & CLOUD_OR_REPARSE_ATTRS) != 0 {
            return true;
        }
    }

    false
}

/// Returns `true` if `path` is a UNC, verbatim-UNC, device namespace, NT object
/// namespace (`\??\`), or raw `\\`/`//` network/special path (excluding local verbatim
/// drive paths `\\?\<Drive>:\...`).
pub fn is_unc_path(path: &Path) -> bool {
    is_unc_or_device_path(path)
}

/// Normalizes away trailing separators and trailing `.` components without
/// allocating lossy UTF-8, so Windows `symlink_metadata` inspects a junction
/// or symlink itself rather than traversing through a trailing backslash.
fn path_for_symlink_metadata(path: &Path) -> PathBuf {
    if path.as_os_str().is_empty() {
        return PathBuf::new();
    }
    path.components().collect()
}

/// Returns `true` if `path` is a symlink or a Windows NTFS reparse point (junction/mount point).
pub fn is_reparse_or_symlink(path: &Path) -> Result<bool, AppError> {
    let target = path_for_symlink_metadata(path);
    let meta = fs::symlink_metadata(&target).map_err(|err| {
        AppError::user(
            ErrorCode::PathNotAllowed,
            format!(
                "Unable to inspect filesystem metadata for '{}'",
                path.display()
            ),
        )
        .with_detail(err.to_string())
    })?;

    Ok(metadata_is_reparse_or_symlink(&meta))
}

/// Returns `true` for Windows drive-relative paths such as `C:` or `C:foo`
/// (a disk prefix without an immediately following root separator).
pub(crate) fn is_drive_relative(path: &Path) -> bool {
    let mut components = path.components();
    match (components.next(), components.next()) {
        (Some(Component::Prefix(prefix)), next) => {
            matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))
                && !matches!(next, Some(Component::RootDir))
        }
        _ => false,
    }
}

/// Returns `true` for `D:\` and for `D:`, the form in which the settings keep a drive root.
fn is_whole_drive(path: &Path) -> bool {
    let mut components = path.components();
    matches!(components.next(), Some(Component::Prefix(_)))
        && components.all(|component| matches!(component, Component::RootDir))
}

fn is_filesystem_or_share_root(path: &Path) -> bool {
    if path.as_os_str().is_empty() || path.parent().is_none() {
        return true;
    }

    let comps = comparable_components(path);
    if comps.is_empty() {
        return true;
    }
    if comps.len() == 1 {
        return comps[0] == "/" || comps[0] == r"\";
    }
    comps.len() == 2 && comps[1] == r"\"
}

fn non_empty_env_path(key: &str) -> Option<PathBuf> {
    std::env::var_os(key)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

fn matches_guard_root(candidate: &Path, guard_path: &Path, subtree: bool) -> bool {
    let check = |target: &Path| {
        if subtree {
            path_is_same_or_under_comparable(candidate, target)
        } else {
            paths_equal_comparable(candidate, target)
        }
    };

    match fs::canonicalize(guard_path) {
        Ok(canon_guard) => {
            if check(&canon_guard) {
                return true;
            }
            check(guard_path)
        }
        // When canonicalize fails (e.g. OneDrive-redirected Documents/Desktop returning
        // NotFound), fall back to normalized comparison instead of skipping the guard.
        Err(_) => check(guard_path),
    }
}

/// Checks whether a canonicalized path is a drive root, or is inside Windows or Program Files.
fn is_system_location(canonical: &Path) -> bool {
    if is_drive_relative(canonical) || is_filesystem_or_share_root(canonical) {
        return true;
    }

    // Neither the directory nor any descendant may be used.
    #[cfg(windows)]
    {
        let windir = non_empty_env_path("WINDIR");
        let systemroot = non_empty_env_path("SYSTEMROOT");
        // Fail closed when Windows directory env variables are missing.
        if windir.is_none() && systemroot.is_none() {
            return true;
        }
        for os_root in [windir, systemroot].into_iter().flatten() {
            if matches_guard_root(canonical, &os_root, true) {
                return true;
            }
        }
    }

    for env_key in ["PROGRAMFILES", "PROGRAMFILES(X86)"] {
        if let Some(env_path) = non_empty_env_path(env_key)
            && matches_guard_root(canonical, &env_path, true)
        {
            return true;
        }
    }

    false
}

/// Checks whether a canonicalized path is a high-risk OS or profile root that must never be cleaned.
pub fn is_forbidden_root(canonical: &Path) -> bool {
    if is_system_location(canonical) {
        return true;
    }

    // Exact-root-only protected roots: cleaning the directory itself is forbidden,
    // while allowlisted descendants (e.g. %TEMP%, %LOCALAPPDATA%\D3DSCache, Startup)
    // remain permitted.
    if let Some(sys_drive) = std::env::var_os("SystemDrive").filter(|v| !v.is_empty()) {
        let drive_raw = sys_drive.to_string_lossy();
        let drive = drive_raw.trim_end_matches(['\\', '/']);
        if !drive.is_empty() {
            let users_root = PathBuf::from(format!(r"{drive}\Users"));
            if matches_guard_root(canonical, &users_root, false) {
                return true;
            }
        }
    }

    for env_key in ["PROGRAMDATA", "USERPROFILE", "APPDATA", "LOCALAPPDATA"] {
        if let Some(env_path) = non_empty_env_path(env_key)
            && matches_guard_root(canonical, &env_path, false)
        {
            return true;
        }
    }

    if let Some(profile) = non_empty_env_path("USERPROFILE") {
        for protected_child in ["Documents", "Desktop", "AppData"] {
            let child_path = profile.join(protected_child);
            if matches_guard_root(canonical, &child_path, false) {
                return true;
            }
        }
    }

    false
}

/// Validates and canonicalizes an allowlisted root directory before scanning or cleaning inside it.
pub fn validate_allowlisted_root(root: &Path) -> Result<PathBuf, AppError> {
    let refuse = |reason: &str| {
        AppError::user(
            ErrorCode::PathNotAllowed,
            format!("Caliber cannot use '{}': {reason}", root.display()),
        )
    };

    if is_unc_path(root) {
        return Err(refuse("network and device paths are not supported."));
    }
    if is_whole_drive(root) {
        return Err(refuse(
            "it is a whole drive. Choose a folder on it instead.",
        ));
    }
    if is_drive_relative(root) {
        return Err(refuse("it is not a full path to a local folder."));
    }

    // The metadata of the link itself, so a broken symlink is refused as a link and not as missing.
    let clean_root = path_for_symlink_metadata(root);
    let meta = fs::symlink_metadata(&clean_root).map_err(|err| {
        refuse(if err.kind() == io::ErrorKind::NotFound {
            "it does not exist."
        } else {
            "it cannot be read."
        })
        .with_detail(err.to_string())
    })?;
    if metadata_is_reparse_or_symlink(&meta) {
        return Err(refuse("it is a symlink or junction."));
    }

    // Also inspect every ancestor directory of the configured root so a path nested inside
    // a junction or symlink cannot bypass root validation.
    let mut cursor = clean_root.parent();
    while let Some(ancestor) = cursor {
        if ancestor.as_os_str().is_empty() || is_filesystem_or_share_root(ancestor) {
            break;
        }
        if is_reparse_or_symlink(ancestor)? {
            return Err(refuse(&format!(
                "it is inside '{}', which is a symlink or junction.",
                ancestor.display()
            )));
        }
        cursor = ancestor.parent();
    }

    let canonical = fs::canonicalize(root)
        .map_err(|err| refuse("it cannot be read.").with_detail(err.to_string()))?;
    // A mapped network drive looks local until it is resolved.
    if is_unc_path(&canonical) {
        return Err(refuse("network and device paths are not supported."));
    }
    if !canonical.is_dir() {
        return Err(refuse("it is not a folder."));
    }
    if is_forbidden_root(&canonical) {
        return Err(refuse(
            "it belongs to Windows or installed programs, or holds a whole user profile.",
        ));
    }

    Ok(canonical)
}

/// Validates and canonicalizes a folder that the user opens in the read-only folder explorer.
///
/// Personal folders are accepted, because the explorer cannot modify anything. Never use this for a
/// path that will be cleaned; [`validate_allowlisted_root`] is the stricter check for that.
pub fn validate_explorer_root(root: &Path) -> Result<PathBuf, AppError> {
    let refuse = |reason: &str| {
        AppError::user(
            ErrorCode::PathNotAllowed,
            format!("Caliber cannot look into '{}': {reason}", root.display()),
        )
    };

    if is_unc_path(root) {
        return Err(refuse("network and device paths are not supported."));
    }
    if !root.is_absolute() || has_parent_traversal(root) {
        return Err(refuse("it is not a full path to a local folder."));
    }

    let clean_root = path_for_symlink_metadata(root);
    for folder in clean_root
        .ancestors()
        .take_while(|folder| !is_filesystem_or_share_root(folder))
    {
        let meta = fs::symlink_metadata(folder).map_err(|err| {
            refuse("it does not exist or cannot be read.").with_detail(err.to_string())
        })?;
        if metadata_is_cloud_or_reparse(&meta) {
            return Err(refuse("it is a link or cloud folder, or is inside one."));
        }
    }

    let canonical = fs::canonicalize(&clean_root).map_err(|err| {
        refuse("it does not exist or cannot be read.").with_detail(err.to_string())
    })?;
    // A mapped network drive looks local until it is resolved.
    if is_unc_path(&canonical) {
        return Err(refuse("network and device paths are not supported."));
    }
    if !canonical.is_dir() {
        return Err(refuse("it is not a folder."));
    }
    if is_system_location(&canonical) {
        return Err(refuse(
            "whole drives, Windows, and Program Files are left out.",
        ));
    }
    Ok(canonical)
}

/// Validates that `candidate` is strictly contained within an already-validated canonical root
/// `canon_root`, with zero `..` traversal components, zero drive-relative paths, and zero
/// symlinks/NTFS junctions at or above `candidate` up to `canon_root`.
pub fn validate_candidate_under_canonical_root(
    canon_root: &Path,
    candidate: &Path,
) -> Result<PathBuf, AppError> {
    if is_drive_relative(canon_root) || is_filesystem_or_share_root(canon_root) {
        return Err(AppError::user(
            ErrorCode::PathNotAllowed,
            format!(
                "Refused allowlisted root '{}': invalid or root path.",
                canon_root.display()
            ),
        ));
    }

    if is_drive_relative(candidate) {
        return Err(AppError::user(
            ErrorCode::PathNotAllowed,
            format!(
                "Refused path '{}': drive-relative paths are forbidden.",
                candidate.display()
            ),
        ));
    }

    for component in candidate.components() {
        if matches!(component, Component::ParentDir) {
            return Err(AppError::user(
                ErrorCode::PathNotAllowed,
                format!(
                    "Refused path '{}': parent traversal ('..') is forbidden.",
                    candidate.display()
                ),
            ));
        }
    }

    // Check symlink/reparse metadata BEFORE `exists()` so broken symlinks are rejected as reparse points.
    if is_reparse_or_symlink(candidate)? {
        return Err(AppError::user(
            ErrorCode::PathNotAllowed,
            format!(
                "Refused target '{}': symlinks and NTFS junctions are skipped for safety.",
                candidate.display()
            ),
        ));
    }

    if !candidate.exists() {
        return Err(AppError::user(
            ErrorCode::PathNotAllowed,
            format!("Target path '{}' does not exist.", candidate.display()),
        ));
    }

    let canon_candidate = fs::canonicalize(candidate).map_err(|err| {
        AppError::user(
            ErrorCode::PathNotAllowed,
            format!("Failed to canonicalize target '{}'", candidate.display()),
        )
        .with_detail(err.to_string())
    })?;

    if paths_equal_comparable(&canon_candidate, canon_root) {
        return Err(AppError::user(
            ErrorCode::PathNotAllowed,
            "Refused to delete the allowlisted root directory itself.",
        ));
    }

    if !path_is_strict_descendant_comparable(&canon_candidate, canon_root) {
        return Err(AppError::user(
            ErrorCode::PathNotAllowed,
            format!(
                "Refused target '{}': resolved path escapes allowlisted root.",
                candidate.display()
            ),
        ));
    }

    // Verify every ancestor between `candidate` and `canon_root` is non-reparse, canonicalizable,
    // stays within `canon_root`, and actually reaches `canon_root` (closing self-referencing and
    // bounce-back junction loops).
    let mut reached_root = false;
    let mut cursor = candidate.parent();
    while let Some(ancestor) = cursor {
        if is_reparse_or_symlink(ancestor)? {
            return Err(AppError::user(
                ErrorCode::PathNotAllowed,
                format!(
                    "Refused target '{}': intermediate directory '{}' is a symlink or junction.",
                    candidate.display(),
                    ancestor.display()
                ),
            ));
        }

        let canon_anc = fs::canonicalize(ancestor).map_err(|err| {
            AppError::user(
                ErrorCode::PathNotAllowed,
                format!(
                    "Failed to canonicalize intermediate directory '{}'",
                    ancestor.display()
                ),
            )
            .with_detail(err.to_string())
        })?;

        if paths_equal_comparable(&canon_anc, canon_root) {
            reached_root = true;
            break;
        }

        if !path_is_strict_descendant_comparable(&canon_anc, canon_root) {
            return Err(AppError::user(
                ErrorCode::PathNotAllowed,
                format!(
                    "Refused target '{}': intermediate directory '{}' escapes allowlisted root.",
                    candidate.display(),
                    ancestor.display()
                ),
            ));
        }

        cursor = ancestor.parent();
    }

    if !reached_root {
        return Err(AppError::user(
            ErrorCode::PathNotAllowed,
            format!(
                "Refused target '{}': ancestor walk did not reach allowlisted root.",
                candidate.display()
            ),
        ));
    }

    Ok(canon_candidate)
}

/// Validates that `candidate` is strictly contained within `allowlisted_root` with zero
/// `..` traversal components and zero symlinks/NTFS junctions at or above `candidate`.
pub fn validate_candidate_under_root(
    allowlisted_root: &Path,
    candidate: &Path,
) -> Result<PathBuf, AppError> {
    if is_drive_relative(candidate) {
        return Err(AppError::user(
            ErrorCode::PathNotAllowed,
            format!(
                "Refused path '{}': drive-relative paths are forbidden.",
                candidate.display()
            ),
        ));
    }

    for component in candidate.components() {
        if matches!(component, Component::ParentDir) {
            return Err(AppError::user(
                ErrorCode::PathNotAllowed,
                format!(
                    "Refused path '{}': parent traversal ('..') is forbidden.",
                    candidate.display()
                ),
            ));
        }
    }

    let canon_root = validate_allowlisted_root(allowlisted_root)?;
    validate_candidate_under_canonical_root(&canon_root, candidate)
}

/// Validates a direct child destination path (which may not yet exist, e.g. a startup shortcut
/// restore target) strictly under `root`.
///
/// Rejects `..` components, drive-relative paths, invalid/forbidden roots, reparse parents,
/// multi-level paths whose parent does not canonicalize equal to `root`, `desktop.ini`,
/// and any existing symlink/reparse destination.
pub fn validate_destination_under_root(root: &Path, dest: &Path) -> Result<PathBuf, AppError> {
    if is_drive_relative(dest) {
        return Err(AppError::user(
            ErrorCode::PathNotAllowed,
            format!(
                "Refused destination '{}': drive-relative paths are forbidden.",
                dest.display()
            ),
        ));
    }

    for component in dest.components() {
        if matches!(component, Component::ParentDir) {
            return Err(AppError::user(
                ErrorCode::PathNotAllowed,
                format!(
                    "Refused destination '{}': parent traversal ('..') is forbidden.",
                    dest.display()
                ),
            ));
        }
    }

    let canon_root = validate_allowlisted_root(root)?;

    let Some(Component::Normal(file_name)) = dest.components().next_back() else {
        return Err(AppError::user(
            ErrorCode::PathNotAllowed,
            format!(
                "Refused destination '{}': must end with a single normal filename.",
                dest.display()
            ),
        ));
    };

    let name_str = file_name.to_string_lossy();
    if name_str.trim().is_empty() || name_str.eq_ignore_ascii_case("desktop.ini") {
        return Err(AppError::user(
            ErrorCode::PathNotAllowed,
            format!(
                "Refused destination '{}': filename '{}' is not allowed.",
                dest.display(),
                name_str
            ),
        ));
    }

    let Some(parent) = dest.parent().filter(|p| !p.as_os_str().is_empty()) else {
        return Err(AppError::user(
            ErrorCode::PathNotAllowed,
            format!(
                "Refused destination '{}': parent directory is missing.",
                dest.display()
            ),
        ));
    };

    if is_reparse_or_symlink(parent)? {
        return Err(AppError::user(
            ErrorCode::PathNotAllowed,
            format!(
                "Refused destination '{}': parent directory '{}' is a symlink or junction.",
                dest.display(),
                parent.display()
            ),
        ));
    }

    let canon_parent = fs::canonicalize(parent).map_err(|err| {
        AppError::user(
            ErrorCode::PathNotAllowed,
            format!(
                "Failed to canonicalize destination parent '{}'",
                parent.display()
            ),
        )
        .with_detail(err.to_string())
    })?;

    if !paths_equal_comparable(&canon_parent, &canon_root) {
        return Err(AppError::user(
            ErrorCode::PathNotAllowed,
            format!(
                "Refused destination '{}': parent directory does not match allowlisted root.",
                dest.display()
            ),
        ));
    }

    let canon_dest = canon_root.join(file_name);
    match fs::symlink_metadata(&canon_dest) {
        Ok(meta) => {
            if metadata_is_reparse_or_symlink(&meta) {
                return Err(AppError::user(
                    ErrorCode::PathNotAllowed,
                    format!(
                        "Refused destination '{}': symlinks and NTFS junctions are not allowed.",
                        dest.display()
                    ),
                ));
            }
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => {
            return Err(AppError::user(
                ErrorCode::PathNotAllowed,
                format!("Unable to inspect destination '{}'", dest.display()),
            )
            .with_detail(err.to_string()));
        }
    }

    Ok(canon_dest)
}

/// Validates that `candidate` is safe to reveal in Explorer within `allowed_roots`
/// and outside every `denied_subtrees` entry, with zero UNC/drive-relative/`..`
/// escapes and zero reparse/cloud ancestors between `candidate` and the matched root.
///
/// Both equal-root directories (e.g. a `KnownCacheSpec::display_path`) and regular files
/// or subdirectories strictly inside an allowed root are permitted.
pub fn validate_reveal_path_in_scope(
    candidate: &Path,
    allowed_roots: &[PathBuf],
    denied_subtrees: &[PathBuf],
) -> Result<PathBuf, AppError> {
    if candidate.as_os_str().is_empty() || candidate.to_string_lossy().trim().is_empty() {
        return Err(AppError::user(
            ErrorCode::PathNotAllowed,
            "Refused reveal target: path is empty.",
        ));
    }

    if is_unc_path(candidate) {
        return Err(AppError::user(
            ErrorCode::PathNotAllowed,
            format!(
                "Refused reveal target '{}': UNC and device paths are not allowed.",
                candidate.display()
            ),
        ));
    }

    if is_drive_relative(candidate) {
        return Err(AppError::user(
            ErrorCode::PathNotAllowed,
            format!(
                "Refused reveal target '{}': drive-relative paths are forbidden.",
                candidate.display()
            ),
        ));
    }

    for component in candidate.components() {
        if matches!(component, Component::ParentDir) {
            return Err(AppError::user(
                ErrorCode::PathNotAllowed,
                format!(
                    "Refused reveal target '{}': parent traversal ('..') is forbidden.",
                    candidate.display()
                ),
            ));
        }
    }

    let cand_clean = path_for_symlink_metadata(candidate);
    let cand_meta = fs::symlink_metadata(&cand_clean).map_err(|err| {
        AppError::user(
            ErrorCode::PathNotAllowed,
            format!(
                "Unable to inspect filesystem metadata for reveal target '{}'",
                candidate.display()
            ),
        )
        .with_detail(err.to_string())
    })?;
    if metadata_is_cloud_or_reparse(&cand_meta) {
        return Err(AppError::user(
            ErrorCode::PathNotAllowed,
            format!(
                "Refused reveal target '{}': symlinks, junctions, and cloud placeholders are not allowed.",
                candidate.display()
            ),
        ));
    }

    let canon_candidate = fs::canonicalize(&cand_clean).map_err(|err| {
        AppError::user(
            ErrorCode::PathNotAllowed,
            format!(
                "Failed to canonicalize reveal target '{}'",
                candidate.display()
            ),
        )
        .with_detail(err.to_string())
    })?;

    if is_unc_path(&canon_candidate) {
        return Err(AppError::user(
            ErrorCode::PathNotAllowed,
            format!(
                "Refused reveal target '{}': resolved path is a UNC or device path.",
                candidate.display()
            ),
        ));
    }

    for denied in denied_subtrees {
        if denied.as_os_str().is_empty() {
            continue;
        }
        let is_denied = match fs::canonicalize(denied) {
            Ok(canon_denied) => {
                path_is_same_or_under_comparable(&canon_candidate, &canon_denied)
                    || path_is_same_or_under_comparable(&canon_candidate, denied)
            }
            Err(_) => path_is_same_or_under_comparable(&canon_candidate, denied),
        };
        if is_denied {
            return Err(AppError::user(
                ErrorCode::PathNotAllowed,
                format!(
                    "Refused reveal target '{}': path is inside a protected or denylisted subtree.",
                    candidate.display()
                ),
            ));
        }
    }

    for root in allowed_roots {
        if root.as_os_str().is_empty() || is_unc_path(root) || is_drive_relative(root) {
            continue;
        }

        let root_clean = path_for_symlink_metadata(root);
        let Ok(root_meta) = fs::symlink_metadata(&root_clean) else {
            continue;
        };
        if metadata_is_cloud_or_reparse(&root_meta) {
            continue;
        }

        let Ok(canon_root) = fs::canonicalize(&root_clean) else {
            continue;
        };
        if !path_is_same_or_under_comparable(&canon_candidate, &canon_root) {
            continue;
        }

        // Equal-root short-circuit: if candidate resolves to the validated non-reparse root itself,
        // succeed unless the lexical path descended through a junction bouncing back to the root.
        if paths_equal_comparable(&canon_candidate, &canon_root) {
            if paths_equal_comparable(&cand_clean, &canon_root)
                || paths_equal_comparable(&cand_clean, &root_clean)
            {
                return Ok(canon_candidate);
            }

            if !path_is_strict_descendant_comparable(&cand_clean, &canon_root)
                && !path_is_strict_descendant_comparable(&cand_clean, &root_clean)
            {
                let mut hit_reparse = false;
                for anc in cand_clean.ancestors().skip(1) {
                    if path_is_same_or_under_comparable(&canon_root, anc) {
                        break;
                    }
                    let anc_clean = path_for_symlink_metadata(anc);
                    match fs::symlink_metadata(&anc_clean) {
                        Ok(meta) if !metadata_is_cloud_or_reparse(&meta) => {}
                        _ => {
                            hit_reparse = true;
                            break;
                        }
                    }
                }
                if !hit_reparse {
                    return Ok(canon_candidate);
                }
                continue;
            }
        }

        // Strictly inside root (or lexical bounce-back): walk every intermediate ancestor from
        // `cand_clean` upward until reaching `canon_root`, rejecting any reparse/cloud ancestor.
        let mut reached_root = false;
        let mut cursor = cand_clean.parent();
        while let Some(ancestor) = cursor {
            let anc_clean = path_for_symlink_metadata(ancestor);
            let Ok(anc_meta) = fs::symlink_metadata(&anc_clean) else {
                break;
            };
            if metadata_is_cloud_or_reparse(&anc_meta) {
                break;
            }

            let Ok(canon_anc) = fs::canonicalize(&anc_clean) else {
                break;
            };
            if paths_equal_comparable(&canon_anc, &canon_root) {
                reached_root = true;
                break;
            }
            if !path_is_strict_descendant_comparable(&canon_anc, &canon_root) {
                break;
            }

            cursor = ancestor.parent();
        }

        if reached_root {
            return Ok(canon_candidate);
        }
    }

    Err(AppError::user(
        ErrorCode::PathNotAllowed,
        format!(
            "Refused reveal target '{}': path is outside allowed hygiene roots or traverses a symlink/junction.",
            candidate.display()
        ),
    ))
}

fn has_parent_traversal(path: &Path) -> bool {
    path.components()
        .any(|component| matches!(component, Component::ParentDir))
}

fn non_reparse_existing_dir(path: &Path) -> Option<PathBuf> {
    if path.as_os_str().is_empty() || is_unc_path(path) || is_drive_relative(path) {
        return None;
    }
    let clean: PathBuf = path.components().collect();
    let meta = fs::symlink_metadata(&clean).ok()?;
    if metadata_is_cloud_or_reparse(&meta) || !meta.is_dir() {
        return None;
    }
    let canon = fs::canonicalize(&clean).ok()?;
    if is_unc_path(&canon) || !canon.is_dir() {
        return None;
    }
    Some(canon)
}

fn canonicalize_non_reparse_candidate(candidate: &Path) -> Option<PathBuf> {
    if candidate.as_os_str().is_empty()
        || is_unc_path(candidate)
        || is_drive_relative(candidate)
        || has_parent_traversal(candidate)
    {
        return None;
    }
    let clean: PathBuf = candidate.components().collect();
    let meta = fs::symlink_metadata(&clean).ok()?;
    if metadata_is_cloud_or_reparse(&meta) {
        return None;
    }
    let canon = fs::canonicalize(&clean).ok()?;
    if is_unc_path(&canon) {
        return None;
    }
    Some(canon)
}

fn relative_normal_components_under(
    canon_candidate: &Path,
    canon_base: &Path,
) -> Option<Vec<std::ffi::OsString>> {
    if !path_is_same_or_under_comparable(canon_candidate, canon_base)
        || paths_equal_comparable(canon_candidate, canon_base)
    {
        return None;
    }

    let base_count = canon_base
        .components()
        .filter(|c| !matches!(c, Component::CurDir))
        .count();
    let mut rel = Vec::new();
    for comp in canon_candidate
        .components()
        .filter(|c| !matches!(c, Component::CurDir))
        .skip(base_count)
    {
        match comp {
            Component::Normal(seg) => rel.push(seg.to_os_string()),
            _ => return None,
        }
    }

    if rel.is_empty() { None } else { Some(rel) }
}

fn validate_lazy_zone3_dotfile(
    candidate: &Path,
    canon_candidate: &Path,
    user_profile: &Path,
) -> Option<PathBuf> {
    let canon_profile = non_reparse_existing_dir(user_profile)?;
    let rel = relative_normal_components_under(canon_candidate, &canon_profile)?;
    let first = rel.first()?;
    let first_str = first.to_string_lossy();
    if !first_str.starts_with('.') || first_str == "." || first_str == ".." {
        return None;
    }

    let dot_dir = canon_profile.join(first);
    let canon_dot_dir = non_reparse_existing_dir(&dot_dir)?;

    let validated = validate_reveal_path_in_scope(candidate, &[canon_dot_dir], &[]).ok()?;
    let _ = validate_reveal_path_in_scope(candidate, &[canon_profile], &[]).ok()?;
    Some(validated)
}

fn validate_lazy_wsl_local_state(
    candidate: &Path,
    canon_candidate: &Path,
    packages_dir: &Path,
) -> Option<PathBuf> {
    let canon_packages = non_reparse_existing_dir(packages_dir)?;
    let rel = relative_normal_components_under(canon_candidate, &canon_packages)?;
    if rel.len() < 2 {
        return None;
    }
    if !rel[1].to_string_lossy().eq_ignore_ascii_case("LocalState") {
        return None;
    }

    let pkg_dir = canon_packages.join(&rel[0]);
    let canon_pkg_dir = non_reparse_existing_dir(&pkg_dir)?;
    let local_state_dir = canon_pkg_dir.join(&rel[1]);
    let canon_local_state = non_reparse_existing_dir(&local_state_dir)?;

    let validated = validate_reveal_path_in_scope(candidate, &[canon_local_state], &[]).ok()?;
    let _ = validate_reveal_path_in_scope(candidate, &[canon_packages], &[]).ok()?;
    Some(validated)
}

/// Resolves and validates a Hygiene Explorer-reveal target across Tier A (explicit cache,
/// project, and Space Radar roots) and Tier B (user-scoped Space Radar zones).
pub fn resolve_hygiene_reveal_path(
    raw_path: &str,
    cfg: &HygieneConfig,
    all_specs: &[KnownCacheSpec],
    env: &RadarEnvRoots,
) -> Result<PathBuf, AppError> {
    if raw_path.trim().is_empty() {
        return Err(AppError::user(
            ErrorCode::PathNotAllowed,
            "Refused reveal target: path is empty.",
        ));
    }

    let candidate = Path::new(raw_path);

    // Tier A: explicit Hygiene roots (`denied_subtrees = &[]`).
    let mut tier_a_roots: Vec<PathBuf> = Vec::new();
    for spec in all_specs {
        tier_a_roots.push(spec.display_path.clone());
        tier_a_roots.extend(spec.roots.iter().cloned());
    }

    for raw_root in cfg
        .project_scan_roots
        .iter()
        .chain(cfg.radar_extra_roots.iter())
    {
        let trimmed = raw_root.trim();
        if trimmed.is_empty() {
            continue;
        }
        let root_path = Path::new(trimmed);
        if is_unc_path(root_path) || has_parent_traversal(root_path) {
            continue;
        }
        if let Ok(canon_root) = validate_allowlisted_root(root_path) {
            tier_a_roots.push(canon_root);
        }
    }

    tier_a_roots.extend(env.tool_managed_roots().map(Path::to_path_buf));
    tier_a_roots.extend(env.downloads.clone());

    if let Ok(canonical) = validate_reveal_path_in_scope(candidate, &tier_a_roots, &[]) {
        return Ok(canonical);
    }

    // Tier B, Zone 1: `%LOCALAPPDATA%` outside Space Radar's skipped system subdirs.
    if let Some(ref local_appdata) = env.local_appdata {
        let denied: Vec<PathBuf> = ZONE1_LOCAL_APPDATA_SKIP
            .iter()
            .map(|child| local_appdata.join(child))
            .collect();
        if let Ok(canonical) =
            validate_reveal_path_in_scope(candidate, std::slice::from_ref(local_appdata), &denied)
        {
            return Ok(canonical);
        }
    }

    // Tier B, Zone 2: `%APPDATA%` outside Space Radar's skipped system subdirs.
    if let Some(ref appdata) = env.appdata {
        let denied: Vec<PathBuf> = ZONE2_APPDATA_SKIP
            .iter()
            .map(|child| appdata.join(child))
            .collect();
        if let Ok(canonical) =
            validate_reveal_path_in_scope(candidate, std::slice::from_ref(appdata), &denied)
        {
            return Ok(canonical);
        }
    }

    // Tier B, Lazy Zone 3 (`%USERPROFILE%\.<dotfile>`) & Lazy WSL (`Packages\<pkg>\LocalState`),
    // without enumerating `%USERPROFILE%` or `Packages`.
    if let Some(canon_candidate) = canonicalize_non_reparse_candidate(candidate) {
        if let Some(ref user_profile) = env.user_profile
            && let Some(canonical) =
                validate_lazy_zone3_dotfile(candidate, &canon_candidate, user_profile)
        {
            return Ok(canonical);
        }

        if let Some(ref packages_dir) = env.packages_dir
            && let Some(canonical) =
                validate_lazy_wsl_local_state(candidate, &canon_candidate, packages_dir)
        {
            return Ok(canonical);
        }
    }

    Err(AppError::user(
        ErrorCode::PathNotAllowed,
        format!(
            "Refused reveal target '{}': path is outside allowed Hygiene scope.",
            candidate.display()
        ),
    ))
}

fn normalize_segment(segment: &str) -> String {
    #[cfg(windows)]
    {
        segment.to_lowercase()
    }
    #[cfg(not(windows))]
    {
        segment.to_string()
    }
}

fn comparable_components(path: &Path) -> Vec<String> {
    let stripped = strip_verbatim_prefix(path);
    let mut out = Vec::new();
    let mut is_unc_prefix = false;

    for comp in Path::new(&stripped).components() {
        match comp {
            Component::Prefix(prefix) => match prefix.kind() {
                Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => {
                    let drive = (letter as char).to_ascii_lowercase();
                    out.push(format!("{drive}:"));
                }
                Prefix::UNC(server, share) | Prefix::VerbatimUNC(server, share) => {
                    let server_s = normalize_segment(&server.to_string_lossy());
                    let share_s = normalize_segment(&share.to_string_lossy());
                    out.push(format!(r"\\{server_s}\{share_s}"));
                    out.push(r"\".to_string());
                    is_unc_prefix = true;
                }
                _ => {
                    out.push(normalize_segment(&prefix.as_os_str().to_string_lossy()));
                }
            },
            Component::RootDir => {
                if is_unc_prefix {
                    is_unc_prefix = false;
                } else {
                    #[cfg(windows)]
                    out.push(r"\".to_string());
                    #[cfg(not(windows))]
                    out.push("/".to_string());
                }
            }
            Component::CurDir => {}
            Component::ParentDir => {
                is_unc_prefix = false;
                out.push("..".to_string());
            }
            Component::Normal(seg) => {
                is_unc_prefix = false;
                out.push(normalize_segment(&seg.to_string_lossy()));
            }
        }
    }

    out
}

pub(crate) fn paths_equal_comparable(a: &Path, b: &Path) -> bool {
    let na = normalize_comparable(a);
    let nb = normalize_comparable(b);
    !na.is_empty() && na == nb
}

fn has_component_prefix(path: &str, base: &str) -> bool {
    if base.is_empty() || base.ends_with(':') || path.len() <= base.len() || !path.starts_with(base)
    {
        return false;
    }
    if base.ends_with(['\\', '/']) {
        return true;
    }
    path.as_bytes()
        .get(base.len())
        .is_some_and(|&byte| byte == b'\\' || byte == b'/')
}

pub(crate) fn path_is_same_or_under_comparable(candidate: &Path, root: &Path) -> bool {
    let cand = normalize_comparable(candidate);
    let base = normalize_comparable(root);
    !base.is_empty() && (cand == base || has_component_prefix(&cand, &base))
}

fn path_is_strict_descendant_comparable(candidate: &Path, root: &Path) -> bool {
    let cand = normalize_comparable(candidate);
    let base = normalize_comparable(root);
    has_component_prefix(&cand, &base)
}

pub(crate) fn normalize_comparable(path: &Path) -> String {
    let comps = comparable_components(path);
    if comps.is_empty() {
        return String::new();
    }

    let mut out = String::new();
    let mut iter = comps.iter().peekable();
    if let Some(first) = iter.next() {
        out.push_str(first);
        if first.starts_with(r"\\") {
            if iter.peek().is_some_and(|next| next.as_str() == r"\") {
                let _ = iter.next();
            }
            for seg in iter {
                out.push('\\');
                out.push_str(seg);
            }
            return out;
        }
    }

    let mut after_root = false;
    for seg in iter {
        if seg == r"\" || seg == "/" {
            out.push_str(seg);
            after_root = true;
        } else {
            if !after_root && !out.is_empty() && !out.ends_with(['\\', '/', ':']) {
                #[cfg(windows)]
                out.push('\\');
                #[cfg(not(windows))]
                out.push('/');
            }
            out.push_str(seg);
            after_root = false;
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;

    #[test]
    fn allows_valid_descendant_inside_allowlisted_root() {
        let dir = TempDir::new().unwrap();
        let root = dir.path().join("cache-root");
        let child = root.join("nested").join("entry.tmp");
        fs::create_dir_all(child.parent().unwrap()).unwrap();
        fs::write(&child, b"hello").unwrap();

        let validated = validate_candidate_under_root(&root, &child).unwrap();
        assert!(validated.ends_with("entry.tmp"));
    }

    #[test]
    #[cfg(windows)]
    fn explorer_root_refuses_system_locations_links_and_anything_but_a_local_folder() {
        let dir = TempDir::new().unwrap();
        let folder = dir.path().join("folder");
        let file = folder.join("file.bin");
        fs::create_dir_all(folder.join("inside")).unwrap();
        fs::write(&file, b"x").unwrap();
        let link = dir.path().join("link");
        let status = std::process::Command::new("cmd")
            .args([
                "/C",
                "mklink",
                "/J",
                &link.to_string_lossy(),
                &folder.to_string_lossy(),
            ])
            .stdout(std::process::Stdio::null())
            .status()
            .unwrap();
        assert!(status.success(), "mklink /J should succeed");

        assert_eq!(
            validate_explorer_root(&folder).unwrap(),
            fs::canonicalize(&folder).unwrap()
        );

        let windows = PathBuf::from(std::env::var_os("WINDIR").unwrap());
        let program_files = PathBuf::from(std::env::var_os("PROGRAMFILES").unwrap());
        let drive = windows.ancestors().last().unwrap().to_path_buf();
        for refused in [
            PathBuf::new(),
            drive,
            windows.join("System32"),
            windows,
            program_files.join("Common Files"),
            program_files,
            PathBuf::from("C:"),
            PathBuf::from("folder"),
            PathBuf::from(r"\\server\share\folder"),
            PathBuf::from(r"\\.\C:\folder"),
            folder.join("..").join("folder"),
            folder.join("missing"),
            file,
            link.join("inside"),
            link,
        ] {
            let err = validate_explorer_root(&refused).unwrap_err();
            assert_eq!(err.code, ErrorCode::PathNotAllowed, "{}", refused.display());
        }
    }

    #[test]
    fn personal_folders_can_be_explored_but_still_not_cleaned() {
        // Only looks at the location. The profile of the account that runs the tests is not read.
        let profile = PathBuf::from(std::env::var_os("USERPROFILE").unwrap());
        let documents = profile.join("Documents");
        for personal in [&profile, &documents] {
            assert!(!is_system_location(personal));
            assert!(is_forbidden_root(personal));
        }
    }

    #[test]
    fn rejects_parent_traversal_root_itself_and_outside_paths() {
        let dir = TempDir::new().unwrap();
        let root = dir.path().join("cache-root");
        let outside = dir.path().join("important.txt");
        fs::create_dir_all(&root).unwrap();
        fs::write(&outside, b"keep").unwrap();

        // Root itself refused
        let root_err = validate_candidate_under_root(&root, &root).unwrap_err();
        assert_eq!(root_err.code, ErrorCode::PathNotAllowed);

        // Parent traversal refused
        let traversal = root.join("..").join("important.txt");
        let trav_err = validate_candidate_under_root(&root, &traversal).unwrap_err();
        assert_eq!(trav_err.code, ErrorCode::PathNotAllowed);

        // Sibling outside root refused
        let out_err = validate_candidate_under_root(&root, &outside).unwrap_err();
        assert_eq!(out_err.code, ErrorCode::PathNotAllowed);
    }

    #[test]
    fn a_missing_root_and_a_file_are_refused_with_their_reason() {
        let dir = TempDir::new().unwrap();
        let file = dir.path().join("notes.txt");
        fs::write(&file, "x").unwrap();

        for (root, reason) in [
            (dir.path().join("deleted"), "it does not exist."),
            (
                dir.path().join("deleted").join("nested"),
                "it does not exist.",
            ),
            (file, "it is not a folder."),
        ] {
            let err = validate_allowlisted_root(&root).unwrap_err();
            assert_eq!(err.code, ErrorCode::PathNotAllowed);
            assert!(err.message.ends_with(reason), "got: {}", err.message);
        }
    }

    #[test]
    fn rejects_drive_root_as_allowlisted_root() {
        #[cfg(windows)]
        {
            // Settings drop the trailing separator, so a chosen `C:\` is read back as `C:`.
            for drive in [r"C:\", "C:/", "C:"] {
                let err = validate_allowlisted_root(Path::new(drive)).unwrap_err();
                assert_eq!(err.code, ErrorCode::PathNotAllowed);
                assert!(
                    err.message.contains("whole drive"),
                    "drive={drive} message={}",
                    err.message
                );
            }

            let err = validate_allowlisted_root(Path::new("C:projects")).unwrap_err();
            assert_eq!(err.code, ErrorCode::PathNotAllowed);
            assert!(!err.message.contains("whole drive"));
        }
    }

    #[cfg(windows)]
    #[test]
    fn rejects_ntfs_directory_junction_escape() {
        let dir = TempDir::new().unwrap();
        let root = dir.path().join("cache-root");
        let outside_dir = dir.path().join("user-docs");
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(&outside_dir).unwrap();
        fs::write(outside_dir.join("secret.txt"), b"do not delete").unwrap();

        let junction = root.join("linked-docs");
        // Create a real NTFS directory junction (works under Standard User without admin!).
        let status = std::process::Command::new("cmd")
            .args([
                "/C",
                "mklink",
                "/J",
                &junction.to_string_lossy(),
                &outside_dir.to_string_lossy(),
            ])
            .status()
            .unwrap();
        assert!(
            status.success(),
            "mklink /J should succeed under Standard User"
        );

        let err = validate_candidate_under_root(&root, &junction).unwrap_err();
        assert_eq!(err.code, ErrorCode::PathNotAllowed);

        let child_via_junction = junction.join("secret.txt");
        let child_err = validate_candidate_under_root(&root, &child_via_junction).unwrap_err();
        assert_eq!(child_err.code, ErrorCode::PathNotAllowed);
    }

    #[cfg(windows)]
    #[test]
    fn rejects_self_referencing_and_bounce_back_ancestor_junctions() {
        let dir = TempDir::new().unwrap();
        let root = dir.path().join("cache-root");
        let root_sub = root.join("sub");
        let outside = dir.path().join("outside");
        fs::create_dir_all(&root_sub).unwrap();
        fs::create_dir_all(&outside).unwrap();
        fs::write(root.join("direct.txt"), b"direct").unwrap();
        fs::write(root_sub.join("inside.txt"), b"inside").unwrap();

        let create_junction = |link: &Path, target: &Path| {
            let status = std::process::Command::new("cmd")
                .args([
                    "/C",
                    "mklink",
                    "/J",
                    &link.to_string_lossy(),
                    &target.to_string_lossy(),
                ])
                .status()
                .unwrap();
            assert!(
                status.success(),
                "mklink /J {} -> {} should succeed",
                link.display(),
                target.display()
            );
        };

        // 1. Self-referencing junction: root\loop -> root
        let loop_junction = root.join("loop");
        create_junction(&loop_junction, &root);

        // 2. Bounce-back junction chain: root\out -> outside, outside\back -> root\sub
        let out_junction = root.join("out");
        let back_junction = outside.join("back");
        create_junction(&out_junction, &outside);
        create_junction(&back_junction, &root_sub);

        let loop_candidate = loop_junction.join("direct.txt");
        let loop_err = validate_candidate_under_root(&root, &loop_candidate).unwrap_err();
        assert_eq!(loop_err.code, ErrorCode::PathNotAllowed);

        let bounce_candidate = out_junction.join("back").join("inside.txt");
        let bounce_err = validate_candidate_under_root(&root, &bounce_candidate).unwrap_err();
        assert_eq!(bounce_err.code, ErrorCode::PathNotAllowed);

        let _ = fs::remove_dir(&back_junction);
        let _ = fs::remove_dir(&out_junction);
        let _ = fs::remove_dir(&loop_junction);
    }

    #[cfg(windows)]
    #[test]
    fn forbids_subtree_os_roots_and_exact_profile_roots_while_allowing_temp_and_appdata_caches() {
        let system_drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".to_string());
        let drive = system_drive.trim_end_matches(['\\', '/']);
        let users_dir = PathBuf::from(format!("{drive}\\Users"));
        let program_data = PathBuf::from(
            std::env::var("ProgramData").unwrap_or_else(|_| format!("{drive}\\ProgramData")),
        );
        let program_files_common =
            PathBuf::from(std::env::var("ProgramFiles").unwrap()).join("Common Files");
        let user_profile = PathBuf::from(std::env::var("USERPROFILE").unwrap());
        let temp = PathBuf::from(std::env::var("TEMP").unwrap());
        let local_appdata = PathBuf::from(std::env::var("LOCALAPPDATA").unwrap());

        assert!(is_forbidden_root(&users_dir), "C:\\Users must be forbidden");
        assert!(
            is_forbidden_root(&program_data),
            "C:\\ProgramData must be forbidden"
        );
        assert!(
            is_forbidden_root(&program_files_common),
            "%ProgramFiles%\\Common Files must be forbidden"
        );
        assert!(
            is_forbidden_root(&user_profile.join("Documents")),
            "%UserProfile%\\Documents must be forbidden"
        );
        assert!(
            is_forbidden_root(&user_profile.join("AppData")),
            "%UserProfile%\\AppData must be forbidden"
        );
        assert!(
            is_forbidden_root(Path::new(r"\\?\UNC\server\share")),
            "UNC share root must be forbidden"
        );
        assert!(
            is_forbidden_root(Path::new("C:")),
            "drive-relative C: must be forbidden"
        );

        assert!(!is_forbidden_root(&temp), "%TEMP% must NOT be forbidden");
        assert!(
            !is_forbidden_root(&local_appdata.join("D3DSCache")),
            "%LOCALAPPDATA%\\D3DSCache must NOT be forbidden"
        );
    }

    #[cfg(windows)]
    #[test]
    fn normalize_comparable_handles_unc_and_mixed_case_drive_letters() {
        assert_eq!(
            normalize_comparable(Path::new(r"\\?\UNC\Server\Share")),
            r"\\server\share"
        );
        assert_eq!(
            normalize_comparable(Path::new(r"\\?\UNC\Server\Share\")),
            r"\\server\share"
        );
        assert_eq!(
            normalize_comparable(Path::new(r"\\?\UNC\Server\Share\Sub\Dir\")),
            r"\\server\share\sub\dir"
        );
        assert_eq!(
            normalize_comparable(Path::new(r"\\?\C:\Users\Demo\Cache\")),
            r"c:\users\demo\cache"
        );
        assert_eq!(
            normalize_comparable(Path::new(r"c:/USERS/Demo/cache/")),
            r"c:\users\demo\cache"
        );
        assert_eq!(
            normalize_comparable(Path::new(r"C:\")),
            normalize_comparable(Path::new(r"\\?\c:\"))
        );
        assert_ne!(
            normalize_comparable(Path::new("C:")),
            normalize_comparable(Path::new(r"C:\"))
        );
    }

    #[cfg(windows)]
    #[test]
    fn validates_mixed_case_and_trailing_slashes_while_rejecting_trailing_slash_and_broken_junctions()
     {
        let dir = TempDir::new().unwrap();
        let root = dir.path().join("cache-root");
        let nested_dir = root.join("nested");
        let child_file = nested_dir.join("entry.tmp");
        let outside = dir.path().join("outside");
        let broken_target = dir.path().join("vanishing-target");
        fs::create_dir_all(&nested_dir).unwrap();
        fs::create_dir_all(&outside).unwrap();
        fs::create_dir_all(&broken_target).unwrap();
        fs::write(&child_file, b"ok").unwrap();

        let canon_root = validate_allowlisted_root(&root).unwrap();

        // Mixed-case drive letter + forward slashes + trailing slash on valid subdir
        let raw_nested = nested_dir.to_string_lossy().replace('\\', "/");
        let mixed_case_nested = if let Some(first) = raw_nested.chars().next() {
            format!(
                "{}{}/",
                first.to_ascii_lowercase(),
                &raw_nested[first.len_utf8()..]
            )
        } else {
            raw_nested
        };
        let validated =
            validate_candidate_under_canonical_root(&canon_root, Path::new(&mixed_case_nested))
                .unwrap();
        assert!(validated.ends_with("nested"));

        // Drive-relative path rejected
        assert_eq!(
            validate_candidate_under_canonical_root(&canon_root, Path::new("C:entry.tmp"))
                .unwrap_err()
                .code,
            ErrorCode::PathNotAllowed
        );

        // NTFS junction with trailing backslash must still be rejected as a reparse point
        let junction = root.join("trailing-j");
        let status = std::process::Command::new("cmd")
            .args([
                "/C",
                "mklink",
                "/J",
                &junction.to_string_lossy(),
                &outside.to_string_lossy(),
            ])
            .status()
            .unwrap();
        assert!(status.success());

        let junction_trailing = PathBuf::from(format!("{}\\", junction.display()));
        let trailing_err =
            validate_candidate_under_canonical_root(&canon_root, &junction_trailing).unwrap_err();
        assert_eq!(trailing_err.code, ErrorCode::PathNotAllowed);
        assert!(
            trailing_err
                .message
                .to_ascii_lowercase()
                .contains("junction")
                || trailing_err
                    .message
                    .to_ascii_lowercase()
                    .contains("symlink"),
            "expected reparse rejection message, got: {}",
            trailing_err.message
        );

        // Broken junction (target removed so `exists()` is false) must still be rejected as reparse
        let broken_junction = root.join("broken-j");
        let status = std::process::Command::new("cmd")
            .args([
                "/C",
                "mklink",
                "/J",
                &broken_junction.to_string_lossy(),
                &broken_target.to_string_lossy(),
            ])
            .status()
            .unwrap();
        assert!(status.success());
        fs::remove_dir(&broken_target).unwrap();
        assert!(!broken_junction.exists());

        let broken_err =
            validate_candidate_under_canonical_root(&canon_root, &broken_junction).unwrap_err();
        assert_eq!(broken_err.code, ErrorCode::PathNotAllowed);
        assert!(
            broken_err.message.to_ascii_lowercase().contains("junction")
                || broken_err.message.to_ascii_lowercase().contains("symlink"),
            "broken junction must be rejected as reparse point, got: {}",
            broken_err.message
        );

        let broken_root_err = validate_allowlisted_root(&broken_junction).unwrap_err();
        assert_eq!(broken_root_err.code, ErrorCode::PathNotAllowed);
        assert!(
            broken_root_err
                .message
                .to_ascii_lowercase()
                .contains("junction")
                || broken_root_err
                    .message
                    .to_ascii_lowercase()
                    .contains("symlink")
        );

        let _ = fs::remove_dir(&junction);
        let _ = fs::remove_dir(&broken_junction);
    }

    #[test]
    fn validate_allowlisted_root_rejects_unc_device_and_ancestor_junctions_up_front() {
        for forbidden in [
            r"\\127.0.0.1\nonexistent_caliber_share\sub",
            "//server/share/sub",
            r"\\.\NUL",
            r"\??\C:\Temp",
            r"\\?\UNC\server\share\sub",
        ] {
            let err = validate_allowlisted_root(Path::new(forbidden))
                .expect_err(&format!("expected '{forbidden}' to be rejected"));
            assert_eq!(err.code, ErrorCode::PathNotAllowed, "path={forbidden}");
            assert!(
                err.message.to_ascii_lowercase().contains("unc")
                    || err.message.to_ascii_lowercase().contains("device"),
                "expected upfront UNC/device rejection without SMB stat for '{forbidden}', got: {}",
                err.message
            );
        }

        #[cfg(windows)]
        {
            let dir = TempDir::new().unwrap();
            let real_parent = dir.path().join("real-parent");
            let nested = real_parent.join("nested-root");
            fs::create_dir_all(&nested).unwrap();

            let junc_parent = dir.path().join("junc-parent");
            let status = std::process::Command::new("cmd")
                .args([
                    "/C",
                    "mklink",
                    "/J",
                    &junc_parent.to_string_lossy(),
                    &real_parent.to_string_lossy(),
                ])
                .status()
                .unwrap();
            assert!(status.success(), "mklink /J should succeed");

            let through_junction = junc_parent.join("nested-root");
            let err = validate_allowlisted_root(&through_junction)
                .expect_err("root beneath a junction ancestor must be rejected");
            assert_eq!(err.code, ErrorCode::PathNotAllowed);

            let _ = fs::remove_dir(&junc_parent);
        }
    }

    #[test]
    fn validate_destination_under_root_allows_nonexistent_and_rejects_unsafe_targets() {
        let dir = TempDir::new().unwrap();
        let root = dir.path().join("startup-root");
        let nested_sub = root.join("sub");
        fs::create_dir_all(&nested_sub).unwrap();

        // Non-existent direct child allowed (restore target)
        let missing_dest = root.join("MyApp.lnk");
        let validated = validate_destination_under_root(&root, &missing_dest).unwrap();
        assert!(validated.ends_with("MyApp.lnk"));

        // Existing regular file allowed
        let existing_dest = root.join("Existing.lnk");
        fs::write(&existing_dest, b"lnk").unwrap();
        assert!(validate_destination_under_root(&root, &existing_dest).is_ok());

        // `desktop.ini` refused case-insensitively
        for forbidden_name in ["desktop.ini", "DESKTOP.INI", "Desktop.Ini"] {
            assert_eq!(
                validate_destination_under_root(&root, &root.join(forbidden_name))
                    .unwrap_err()
                    .code,
                ErrorCode::PathNotAllowed
            );
        }

        // Parent traversal refused
        assert_eq!(
            validate_destination_under_root(&root, &root.join("..").join("escape.lnk"))
                .unwrap_err()
                .code,
            ErrorCode::PathNotAllowed
        );

        // Nested child whose parent != canon_root refused
        assert_eq!(
            validate_destination_under_root(&root, &nested_sub.join("nested.lnk"))
                .unwrap_err()
                .code,
            ErrorCode::PathNotAllowed
        );

        // Root itself (ending with `.` or bare root) refused
        assert_eq!(
            validate_destination_under_root(&root, &root.join("."))
                .unwrap_err()
                .code,
            ErrorCode::PathNotAllowed
        );

        #[cfg(windows)]
        {
            // Drive-relative destination refused
            assert_eq!(
                validate_destination_under_root(&root, Path::new("C:MyApp.lnk"))
                    .unwrap_err()
                    .code,
                ErrorCode::PathNotAllowed
            );

            // Reparse destination & reparse parent refused
            let outside = dir.path().join("outside");
            fs::create_dir_all(&outside).unwrap();

            let dest_junction = root.join("linked.lnk");
            let status = std::process::Command::new("cmd")
                .args([
                    "/C",
                    "mklink",
                    "/J",
                    &dest_junction.to_string_lossy(),
                    &outside.to_string_lossy(),
                ])
                .status()
                .unwrap();
            assert!(status.success());
            assert_eq!(
                validate_destination_under_root(&root, &dest_junction)
                    .unwrap_err()
                    .code,
                ErrorCode::PathNotAllowed
            );

            let loop_parent = root.join("loop-parent");
            let status = std::process::Command::new("cmd")
                .args([
                    "/C",
                    "mklink",
                    "/J",
                    &loop_parent.to_string_lossy(),
                    &root.to_string_lossy(),
                ])
                .status()
                .unwrap();
            assert!(status.success());
            assert_eq!(
                validate_destination_under_root(&root, &loop_parent.join("App.lnk"))
                    .unwrap_err()
                    .code,
                ErrorCode::PathNotAllowed
            );

            let _ = fs::remove_dir(&dest_junction);
            let _ = fs::remove_dir(&loop_parent);
        }
    }

    #[test]
    fn validate_reveal_path_rejects_unc_drive_relative_outside_scope_denied_and_junction_ancestors()
    {
        let dir = TempDir::new().unwrap();
        let allowed_root = dir.path().join("allowed");
        let nested_dir = allowed_root.join("sub");
        let nested_file = nested_dir.join("large.iso");
        let denied_microsoft = allowed_root.join("Microsoft");
        let denied_programs = allowed_root.join("Programs");
        let denied_file = denied_microsoft.join("Edge").join("state.db");
        let denied_prog_file = denied_programs.join("tool.exe");
        let outside_dir = dir.path().join("outside");
        let outside_file = outside_dir.join("secret.txt");

        fs::create_dir_all(&nested_dir).unwrap();
        fs::create_dir_all(denied_file.parent().unwrap()).unwrap();
        fs::create_dir_all(&denied_programs).unwrap();
        fs::create_dir_all(&outside_dir).unwrap();
        fs::write(&nested_file, b"iso-bytes").unwrap();
        fs::write(&denied_file, b"state").unwrap();
        fs::write(&denied_prog_file, b"exe").unwrap();
        fs::write(&outside_file, b"secret").unwrap();

        let allowed_roots = vec![allowed_root.clone()];
        let denied_subtrees = vec![denied_microsoft.clone(), denied_programs.clone()];

        // Equal-root directory (e.g. KnownCacheSpec display_path) succeeds — both raw and canonical forms
        let canon_allowed_root = fs::canonicalize(&allowed_root).unwrap();
        let ok_root =
            validate_reveal_path_in_scope(&allowed_root, &allowed_roots, &denied_subtrees).unwrap();
        assert!(paths_equal_comparable(&ok_root, &canon_allowed_root));
        let ok_root_cross = validate_reveal_path_in_scope(
            &allowed_root,
            std::slice::from_ref(&canon_allowed_root),
            &denied_subtrees,
        )
        .unwrap();
        assert!(paths_equal_comparable(&ok_root_cross, &canon_allowed_root));

        // Regular file strictly inside scope succeeds
        let ok_file =
            validate_reveal_path_in_scope(&nested_file, &allowed_roots, &denied_subtrees).unwrap();
        assert!(paths_equal_comparable(
            &ok_file,
            &fs::canonicalize(&nested_file).unwrap()
        ));

        // Empty path, parent traversal, UNC, Verbatim UNC, forward-slash UNC, DeviceNS, drive-relative rejected
        for invalid in [
            Path::new(""),
            Path::new("   "),
            &allowed_root.join("..").join("outside").join("secret.txt"),
            Path::new(r"\\server\share\x"),
            Path::new(r"\\?\UNC\server\share\x"),
            Path::new("//server/share/x"),
            Path::new(r"\\.\PhysicalDrive0"),
            Path::new("C:rel"),
        ] {
            let err = validate_reveal_path_in_scope(invalid, &allowed_roots, &denied_subtrees)
                .unwrap_err();
            assert_eq!(
                err.code,
                ErrorCode::PathNotAllowed,
                "expected PathNotAllowed for '{}'",
                invalid.display()
            );
        }

        // Verify is_unc_path helper directly
        assert!(is_unc_path(Path::new(r"\\server\share\x")));
        assert!(is_unc_path(Path::new(r"\\?\UNC\server\share\x")));
        assert!(is_unc_path(Path::new("//server/share/x")));
        assert!(is_unc_path(Path::new(r"\\.\PhysicalDrive0")));
        assert!(!is_unc_path(Path::new(r"\\?\C:\Windows\System32")));
        assert!(!is_unc_path(Path::new(r"C:\Windows\System32")));

        // Out-of-scope paths (sibling and system path) rejected
        assert_eq!(
            validate_reveal_path_in_scope(&outside_file, &allowed_roots, &denied_subtrees)
                .unwrap_err()
                .code,
            ErrorCode::PathNotAllowed
        );
        #[cfg(windows)]
        {
            assert_eq!(
                validate_reveal_path_in_scope(
                    Path::new(r"C:\Windows\System32"),
                    &allowed_roots,
                    &denied_subtrees
                )
                .unwrap_err()
                .code,
                ErrorCode::PathNotAllowed
            );
        }

        // Denylisted AppData subtrees (Microsoft / Programs) rejected
        for denied in [
            &denied_microsoft,
            &denied_file,
            &denied_programs,
            &denied_prog_file,
        ] {
            assert_eq!(
                validate_reveal_path_in_scope(denied, &allowed_roots, &denied_subtrees)
                    .unwrap_err()
                    .code,
                ErrorCode::PathNotAllowed,
                "expected denied subtree '{}' to be rejected",
                denied.display()
            );
        }

        // NTFS junctions inside allowed root (pointing outside OR bouncing back inside) rejected
        #[cfg(windows)]
        {
            let junc_outside = allowed_root.join("junc-outside");
            let junc_inside = allowed_root.join("junc-inside");
            let junc_parent = allowed_root.join("junc-parent");

            let mk_junction = |link: &Path, target: &Path| {
                let status = std::process::Command::new("cmd")
                    .args([
                        "/C",
                        "mklink",
                        "/J",
                        &link.to_string_lossy(),
                        &target.to_string_lossy(),
                    ])
                    .status()
                    .unwrap();
                assert!(status.success(), "mklink /J must succeed");
            };
            mk_junction(&junc_outside, &outside_dir);
            mk_junction(&junc_inside, &nested_dir);
            mk_junction(&junc_parent, dir.path());

            // Junction itself
            assert_eq!(
                validate_reveal_path_in_scope(&junc_outside, &allowed_roots, &denied_subtrees)
                    .unwrap_err()
                    .code,
                ErrorCode::PathNotAllowed
            );
            // File traversed via junction pointing outside
            assert_eq!(
                validate_reveal_path_in_scope(
                    &junc_outside.join("secret.txt"),
                    &allowed_roots,
                    &denied_subtrees
                )
                .unwrap_err()
                .code,
                ErrorCode::PathNotAllowed
            );
            // File traversed via intra-root junction pointing back inside allowed root
            assert_eq!(
                validate_reveal_path_in_scope(
                    &junc_inside.join("large.iso"),
                    &allowed_roots,
                    &denied_subtrees
                )
                .unwrap_err()
                .code,
                ErrorCode::PathNotAllowed
            );
            // Equal-root bounce-back via junction pointing to parent dir
            assert_eq!(
                validate_reveal_path_in_scope(
                    &junc_parent.join("allowed"),
                    &allowed_roots,
                    &denied_subtrees
                )
                .unwrap_err()
                .code,
                ErrorCode::PathNotAllowed
            );

            let _ = fs::remove_dir(&junc_parent);
            let _ = fs::remove_dir(&junc_inside);
            let _ = fs::remove_dir(&junc_outside);
        }
    }

    mod prop_tests {
        use proptest::prelude::*;

        use super::*;

        fn apply_ascii_case(input: &str, mask: u64) -> String {
            input
                .chars()
                .enumerate()
                .map(|(idx, ch)| {
                    if ch.is_ascii_alphabetic() {
                        if ((mask >> (idx % 64)) & 1) == 1 {
                            ch.to_ascii_uppercase()
                        } else {
                            ch.to_ascii_lowercase()
                        }
                    } else {
                        ch
                    }
                })
                .collect()
        }

        fn apply_slashes(input: &str, slash_mask: u64, allow_forward: bool) -> String {
            let mut sep_idx = 0_usize;
            input
                .chars()
                .map(|ch| {
                    if ch == '\\' || ch == '/' {
                        let out = if allow_forward && ((slash_mask >> (sep_idx % 64)) & 1) == 1 {
                            '/'
                        } else {
                            '\\'
                        };
                        sep_idx += 1;
                        out
                    } else {
                        ch
                    }
                })
                .collect()
        }

        fn format_path_variant(
            path: &Path,
            case_mask: u64,
            slash_mask: u64,
            verbatim: bool,
            trailing_slashes: usize,
        ) -> PathBuf {
            #[cfg(windows)]
            {
                let base = strip_verbatim_prefix(path);
                let cased = apply_ascii_case(&base, case_mask);
                // Windows verbatim `\\?\` paths bypass Win32 `/` normalization; use `\` with `\\?\`.
                let slashed = apply_slashes(&cased, slash_mask, !verbatim);
                let mut full = if verbatim && !slashed.starts_with(r"\\") {
                    format!(r"\\?\{slashed}")
                } else {
                    slashed
                };
                for i in 0..trailing_slashes {
                    let sep = if !verbatim && ((slash_mask >> ((i + 32) % 64)) & 1) == 1 {
                        '/'
                    } else {
                        '\\'
                    };
                    full.push(sep);
                }
                PathBuf::from(full)
            }
            #[cfg(not(windows))]
            {
                let _ = (case_mask, slash_mask, verbatim);
                let mut full = path.to_string_lossy().into_owned();
                for _ in 0..trailing_slashes {
                    full.push('/');
                }
                PathBuf::from(full)
            }
        }

        fn safe_segment_strategy() -> impl Strategy<Value = String> {
            prop::collection::vec(
                prop_oneof![
                    prop::char::range('a', 'z'),
                    prop::char::range('A', 'Z'),
                    prop::char::range('0', '9'),
                    Just('_'),
                    Just('-'),
                ],
                1..=10,
            )
            .prop_map(|chars| chars.into_iter().collect())
        }

        struct PathGuardFixture {
            _dir: TempDir,
            root: PathBuf,
            canon_root: PathBuf,
            sibling: PathBuf,
            sibling_underscore: PathBuf,
            outside: PathBuf,
            valid_targets: Vec<(PathBuf, bool)>,
            #[cfg(windows)]
            junc_out: PathBuf,
            #[cfg(windows)]
            junc_sib: PathBuf,
            #[cfg(windows)]
            junc_loop: PathBuf,
        }

        impl PathGuardFixture {
            fn new() -> Self {
                let dir = TempDir::new().unwrap();
                let root = dir.path().join("foo");
                let sibling = dir.path().join("foobar");
                let sibling_underscore = dir.path().join("foo_sibling");
                let outside = dir.path().join("outside");

                let dir_a_b = root.join("a").join("b");
                let dir_gamma = root.join("alpha").join("beta").join("gamma");
                let dir_one = root.join("dir_one");
                fs::create_dir_all(&dir_a_b).unwrap();
                fs::create_dir_all(&dir_gamma).unwrap();
                fs::create_dir_all(&dir_one).unwrap();
                fs::create_dir_all(sibling.join("nested")).unwrap();
                fs::create_dir_all(&sibling_underscore).unwrap();
                fs::create_dir_all(outside.join("sub")).unwrap();

                let ok_file = dir_a_b.join("ok.txt");
                let gamma_file = dir_gamma.join("item.tmp");
                let leaf_file = dir_one.join("leaf.dat");
                fs::write(&ok_file, b"ok").unwrap();
                fs::write(&gamma_file, b"tmp").unwrap();
                fs::write(&leaf_file, b"dat").unwrap();
                fs::write(sibling.join("trap.txt"), b"trap").unwrap();
                fs::write(sibling.join("nested").join("secret.txt"), b"secret").unwrap();
                fs::write(sibling_underscore.join("trap.txt"), b"trap2").unwrap();
                fs::write(outside.join("secret.txt"), b"outside").unwrap();
                fs::write(outside.join("sub").join("deep.txt"), b"deep").unwrap();

                let canon_root = validate_allowlisted_root(&root).unwrap();
                let valid_targets = vec![
                    (root.join("a"), true),
                    (dir_a_b, true),
                    (ok_file, false),
                    (gamma_file, false),
                    (leaf_file, false),
                ];

                #[cfg(windows)]
                let (junc_out, junc_sib, junc_loop) = {
                    let create_junction = |link: &Path, target: &Path| {
                        let output = std::process::Command::new("cmd")
                            .args([
                                "/C",
                                "mklink",
                                "/J",
                                &link.to_string_lossy(),
                                &target.to_string_lossy(),
                            ])
                            .output()
                            .unwrap();
                        assert!(
                            output.status.success(),
                            "mklink /J {} -> {} should succeed under Standard User",
                            link.display(),
                            target.display()
                        );
                    };
                    let junc_out = root.join("junc_out");
                    let junc_sib = root.join("junc_sib");
                    let junc_loop = root.join("junc_loop");
                    create_junction(&junc_out, &outside);
                    create_junction(&junc_sib, &sibling);
                    create_junction(&junc_loop, &root);
                    (junc_out, junc_sib, junc_loop)
                };

                Self {
                    _dir: dir,
                    root,
                    canon_root,
                    sibling,
                    sibling_underscore,
                    outside,
                    valid_targets,
                    #[cfg(windows)]
                    junc_out,
                    #[cfg(windows)]
                    junc_sib,
                    #[cfg(windows)]
                    junc_loop,
                }
            }
        }

        impl Drop for PathGuardFixture {
            fn drop(&mut self) {
                #[cfg(windows)]
                {
                    let _ = fs::remove_dir(&self.junc_out);
                    let _ = fs::remove_dir(&self.junc_sib);
                    let _ = fs::remove_dir(&self.junc_loop);
                }
            }
        }

        #[derive(Debug, Clone)]
        enum CandidateScenario {
            ValidDescendant {
                target_idx: usize,
                case_mask: u64,
                slash_mask: u64,
                verbatim: bool,
                trailing_sep: bool,
                insert_cur_dir: bool,
            },
            ParentTraversal {
                prefix_segs: Vec<String>,
                dotdot_count: usize,
                target_choice: u8,
                slash_mask: u64,
            },
            SiblingPrefixTrap {
                use_underscore: bool,
                nested: bool,
                case_mask: u64,
                slash_mask: u64,
                verbatim: bool,
            },
            RootItself {
                case_mask: u64,
                slash_mask: u64,
                verbatim: bool,
                trailing_slashes: usize,
            },
            VerbatimUncOrDriveRelative {
                is_unc: bool,
                lower_unc: bool,
                segs: Vec<String>,
                case_mask: u64,
            },
            RandomNested {
                under_root: bool,
                segs: Vec<String>,
                include_dotdot: bool,
                case_mask: u64,
                slash_mask: u64,
                verbatim: bool,
            },
            JunctionPath {
                variant: u8,
                case_mask: u64,
                slash_mask: u64,
                verbatim: bool,
                trailing_slashes: usize,
            },
        }

        fn candidate_scenario_strategy() -> impl Strategy<Value = CandidateScenario> {
            prop_oneof![
                3 => (
                    0_usize..5,
                    any::<u64>(),
                    any::<u64>(),
                    any::<bool>(),
                    any::<bool>(),
                    any::<bool>(),
                )
                    .prop_map(
                        |(
                            target_idx,
                            case_mask,
                            slash_mask,
                            verbatim,
                            trailing_sep,
                            insert_cur_dir,
                        )| CandidateScenario::ValidDescendant {
                            target_idx,
                            case_mask,
                            slash_mask,
                            verbatim,
                            trailing_sep,
                            insert_cur_dir,
                        },
                    ),
                3 => (
                    prop::collection::vec(safe_segment_strategy(), 0..=3),
                    1_usize..=4,
                    0_u8..4,
                    any::<u64>(),
                )
                    .prop_map(|(prefix_segs, dotdot_count, target_choice, slash_mask)| {
                        CandidateScenario::ParentTraversal {
                            prefix_segs,
                            dotdot_count,
                            target_choice,
                            slash_mask,
                        }
                    }),
                3 => (
                    any::<bool>(),
                    any::<bool>(),
                    any::<u64>(),
                    any::<u64>(),
                    any::<bool>(),
                )
                    .prop_map(|(use_underscore, nested, case_mask, slash_mask, verbatim)| {
                        CandidateScenario::SiblingPrefixTrap {
                            use_underscore,
                            nested,
                            case_mask,
                            slash_mask,
                            verbatim,
                        }
                    }),
                2 => (any::<u64>(), any::<u64>(), any::<bool>(), 0_usize..=2).prop_map(
                    |(case_mask, slash_mask, verbatim, trailing_slashes)| {
                        CandidateScenario::RootItself {
                            case_mask,
                            slash_mask,
                            verbatim,
                            trailing_slashes,
                        }
                    },
                ),
                2 => (
                    any::<bool>(),
                    any::<bool>(),
                    prop::collection::vec(safe_segment_strategy(), 0..=3),
                    any::<u64>(),
                )
                    .prop_map(|(is_unc, lower_unc, segs, case_mask)| {
                        CandidateScenario::VerbatimUncOrDriveRelative {
                            is_unc,
                            lower_unc,
                            segs,
                            case_mask,
                        }
                    }),
                2 => (
                    any::<bool>(),
                    prop::collection::vec(safe_segment_strategy(), 1..=4),
                    any::<bool>(),
                    any::<u64>(),
                    any::<u64>(),
                    any::<bool>(),
                )
                    .prop_map(
                        |(under_root, segs, include_dotdot, case_mask, slash_mask, verbatim)| {
                            CandidateScenario::RandomNested {
                                under_root,
                                segs,
                                include_dotdot,
                                case_mask,
                                slash_mask,
                                verbatim,
                            }
                        },
                    ),
                4 => (0_u8..8, any::<u64>(), any::<u64>(), any::<bool>(), 0_usize..=2).prop_map(
                    |(variant, case_mask, slash_mask, verbatim, trailing_slashes)| {
                        CandidateScenario::JunctionPath {
                            variant,
                            case_mask,
                            slash_mask,
                            verbatim,
                            trailing_slashes,
                        }
                    },
                ),
            ]
        }

        fn assert_no_reparse_along_path(
            candidate: &Path,
            canon_root: &Path,
        ) -> Result<(), TestCaseError> {
            prop_assert!(!is_reparse_or_symlink(candidate).unwrap_or(true));
            let mut cursor = candidate.parent();
            let mut reached = false;
            while let Some(ancestor) = cursor {
                prop_assert!(!is_reparse_or_symlink(ancestor).unwrap_or(true));
                let canon_anc = fs::canonicalize(ancestor).map_err(|e| {
                    TestCaseError::fail(format!("failed to canonicalize ancestor: {e}"))
                })?;
                if paths_equal_comparable(&canon_anc, canon_root) {
                    reached = true;
                    break;
                }
                cursor = ancestor.parent();
            }
            prop_assert!(reached, "ancestor walk must reach canon_root");
            Ok(())
        }

        #[test]
        fn prop_zero_escape_and_reparse_rejection() {
            let fixture = PathGuardFixture::new();
            let root_comps = comparable_components(&fixture.canon_root);

            let config = ProptestConfig {
                failure_persistence: None,
                cases: 48,
                ..ProptestConfig::default()
            };

            proptest!(config, |(scenario in candidate_scenario_strategy())| {
                let (candidate, must_accept, must_reject) = match scenario {
                    CandidateScenario::ValidDescendant {
                        target_idx,
                        case_mask,
                        slash_mask,
                        verbatim,
                        trailing_sep,
                        insert_cur_dir,
                    } => {
                        let (base_target, is_dir) = &fixture.valid_targets[target_idx % fixture.valid_targets.len()];
                        let mut built = if insert_cur_dir && !verbatim {
                            if let Some(parent) = base_target.parent()
                                && let Some(name) = base_target.file_name()
                            {
                                parent.join(".").join(name)
                            } else {
                                base_target.clone()
                            }
                        } else {
                            base_target.clone()
                        };
                        let trailing = usize::from(*is_dir && trailing_sep);
                        built = format_path_variant(&built, case_mask, slash_mask, verbatim, trailing);
                        (built, true, false)
                    }
                    CandidateScenario::ParentTraversal {
                        prefix_segs,
                        dotdot_count,
                        target_choice,
                        slash_mask,
                    } => {
                        let mut p = fixture.root.clone();
                        for seg in prefix_segs {
                            p.push(seg);
                        }
                        for _ in 0..dotdot_count {
                            p.push("..");
                        }
                        match target_choice {
                            0 => {
                                p.push("outside");
                                p.push("secret.txt");
                            }
                            1 => {
                                p.push("foobar");
                                p.push("trap.txt");
                            }
                            2 => {
                                p.push("a");
                                p.push("b");
                                p.push("ok.txt");
                            }
                            _ => {
                                p.push("foo_sibling");
                                p.push("trap.txt");
                            }
                        }
                        let formatted = PathBuf::from(apply_slashes(&p.to_string_lossy(), slash_mask, true));
                        (formatted, false, true)
                    }
                    CandidateScenario::SiblingPrefixTrap {
                        use_underscore,
                        nested,
                        case_mask,
                        slash_mask,
                        verbatim,
                    } => {
                        let target = if use_underscore {
                            fixture.sibling_underscore.join("trap.txt")
                        } else if nested {
                            fixture.sibling.join("nested").join("secret.txt")
                        } else {
                            fixture.sibling.join("trap.txt")
                        };
                        let formatted = format_path_variant(&target, case_mask, slash_mask, verbatim, 0);
                        (formatted, false, true)
                    }
                    CandidateScenario::RootItself {
                        case_mask,
                        slash_mask,
                        verbatim,
                        trailing_slashes,
                    } => {
                        let formatted = format_path_variant(
                            &fixture.root,
                            case_mask,
                            slash_mask,
                            verbatim,
                            trailing_slashes,
                        );
                        (formatted, false, true)
                    }
                    CandidateScenario::VerbatimUncOrDriveRelative {
                        is_unc,
                        lower_unc,
                        segs,
                        case_mask,
                    } => {
                        let raw = if is_unc {
                            let prefix = if lower_unc { r"\\?\unc\server\share" } else { r"\\?\UNC\Server\Share" };
                            let mut s = prefix.to_string();
                            for seg in segs {
                                s.push('\\');
                                s.push_str(&seg);
                            }
                            s
                        } else {
                            let mut s = "C:ok.txt".to_string();
                            for seg in segs {
                                s.push('\\');
                                s.push_str(&seg);
                            }
                            s
                        };
                        (PathBuf::from(apply_ascii_case(&raw, case_mask)), false, true)
                    }
                    CandidateScenario::RandomNested {
                        under_root,
                        segs,
                        include_dotdot,
                        case_mask,
                        slash_mask,
                        verbatim,
                    } => {
                        let mut p = if under_root {
                            fixture.root.clone()
                        } else {
                            fixture.outside.clone()
                        };
                        let mut has_dotdot = false;
                        for (idx, seg) in segs.into_iter().enumerate() {
                            if include_dotdot && idx == 1 {
                                p.push("..");
                                has_dotdot = true;
                            }
                            p.push(seg);
                        }
                        if include_dotdot && !has_dotdot {
                            p.push("..");
                            has_dotdot = true;
                        }
                        prop_assert_eq!(has_dotdot, include_dotdot);
                        let formatted = format_path_variant(&p, case_mask, slash_mask, verbatim, 0);
                        (formatted, false, !under_root || has_dotdot)
                    }
                    CandidateScenario::JunctionPath {
                        variant,
                        case_mask,
                        slash_mask,
                        verbatim,
                        trailing_slashes,
                    } => {
                        #[cfg(windows)]
                        let base = match variant % 8 {
                            0 => fixture.junc_out.clone(),
                            1 => fixture.junc_out.join("secret.txt"),
                            2 => fixture.junc_out.join("sub").join("deep.txt"),
                            3 => fixture.junc_sib.clone(),
                            4 => fixture.junc_sib.join("trap.txt"),
                            5 => fixture.junc_loop.clone(),
                            6 => fixture.junc_loop.join("a").join("b").join("ok.txt"),
                            _ => fixture.junc_loop.join("junc_loop").join("a").join("b").join("ok.txt"),
                        };
                        #[cfg(not(windows))]
                        let base = fixture.outside.join(format!("nonwin-{variant}"));

                        let formatted = format_path_variant(
                            &base,
                            case_mask,
                            slash_mask,
                            verbatim,
                            trailing_slashes,
                        );
                        (formatted, false, true)
                    }
                };

                let res_root = validate_candidate_under_root(&fixture.root, &candidate);
                let res_canon = validate_candidate_under_canonical_root(&fixture.canon_root, &candidate);
                prop_assert_eq!(res_root.is_ok(), res_canon.is_ok());

                if must_accept {
                    prop_assert!(
                        res_root.is_ok(),
                        "expected valid candidate '{}' to be accepted, got {:?}",
                        candidate.display(),
                        res_root
                    );
                }
                if must_reject {
                    prop_assert!(
                        res_root.is_err(),
                        "expected unsafe candidate '{}' to be rejected, got {:?}",
                        candidate.display(),
                        res_root
                    );
                }

                match (res_root, res_canon) {
                    (Ok(canon1), Ok(canon2)) => {
                        prop_assert!(paths_equal_comparable(&canon1, &canon2));
                        prop_assert!(path_is_strict_descendant_comparable(&canon1, &fixture.canon_root));

                        let canon_comps = comparable_components(&canon1);
                        prop_assert!(
                            canon_comps.len() > root_comps.len(),
                            "canonical candidate must be strictly deeper than root"
                        );
                        prop_assert_eq!(&canon_comps[..root_comps.len()], root_comps.as_slice());
                        prop_assert!(!candidate.components().any(|c| matches!(c, Component::ParentDir)));
                        prop_assert!(!is_drive_relative(&candidate));
                        prop_assert!(!is_reparse_or_symlink(&canon1).unwrap_or(true));
                        assert_no_reparse_along_path(&candidate, &fixture.canon_root)?;
                    }
                    (Err(err1), Err(err2)) => {
                        prop_assert_eq!(err1.code, ErrorCode::PathNotAllowed);
                        prop_assert_eq!(err2.code, ErrorCode::PathNotAllowed);
                    }
                    _ => unreachable!("is_ok equality already asserted"),
                }
            });
        }

        #[cfg(windows)]
        #[test]
        fn prop_forbidden_root_closure() {
            let subtree_roots: Vec<PathBuf> =
                ["WINDIR", "SYSTEMROOT", "PROGRAMFILES", "PROGRAMFILES(X86)"]
                    .into_iter()
                    .filter_map(non_empty_env_path)
                    .collect();
            assert!(
                !subtree_roots.is_empty(),
                "Windows environment must define at least one subtree-forbidden OS root"
            );

            let local_appdata = non_empty_env_path("LOCALAPPDATA");
            let temp_dir = TempDir::new().unwrap();
            let temp_root = temp_dir.path().to_path_buf();

            let config = ProptestConfig {
                failure_persistence: None,
                cases: 256,
                ..ProptestConfig::default()
            };

            proptest!(config, |(
                root_idx in 0_usize..subtree_roots.len(),
                forbidden_segs in prop::collection::vec(safe_segment_strategy(), 0..=4),
                allowed_segs in prop::collection::vec(safe_segment_strategy(), 1..=4),
                case_mask in any::<u64>(),
                slash_mask in any::<u64>(),
                trailing_slashes in 0_usize..=3,
                verbatim in any::<bool>(),
            )| {
                let mut forbidden_base = subtree_roots[root_idx].clone();
                for seg in forbidden_segs {
                    forbidden_base.push(seg);
                }
                let forbidden_variant = format_path_variant(
                    &forbidden_base,
                    case_mask,
                    slash_mask,
                    verbatim,
                    trailing_slashes,
                );
                prop_assert!(
                    is_forbidden_root(&forbidden_variant),
                    "subtree-forbidden subpath '{}' must always be forbidden",
                    forbidden_variant.display()
                );

                // Valid nested subdirs under TempDir must NOT be falsely rejected.
                let mut temp_sub = temp_root.clone();
                for seg in &allowed_segs {
                    temp_sub.push(seg);
                }
                let temp_variant = format_path_variant(
                    &temp_sub,
                    case_mask,
                    slash_mask,
                    verbatim,
                    trailing_slashes,
                );
                prop_assert!(
                    !is_forbidden_root(&temp_variant),
                    "valid TempDir subpath '{}' must NOT be falsely rejected as forbidden",
                    temp_variant.display()
                );

                // Valid nested cache subdirs under %LOCALAPPDATA% must NOT be falsely rejected.
                if let Some(ref local_root) = local_appdata {
                    let mut local_sub = local_root.clone();
                    for seg in &allowed_segs {
                        local_sub.push(seg);
                    }
                    let local_variant = format_path_variant(
                        &local_sub,
                        case_mask,
                        slash_mask,
                        verbatim,
                        trailing_slashes,
                    );
                    prop_assert!(
                        !is_forbidden_root(&local_variant),
                        "valid LOCALAPPDATA cache subdir '{}' must NOT be falsely rejected",
                        local_variant.display()
                    );
                }
            });
        }
    }
}
