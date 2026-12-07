//! Canonical path allowlist & symlink/NTFS-junction containment guards.
//!
//! Every cache scan and deletion path in `hygiene` passes through this module
//! to guarantee zero path-traversal or reparse-point escapes.

use std::fs;
use std::path::{Component, Path, PathBuf};

use crate::core::error::{AppError, ErrorCode};

#[cfg(windows)]
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;

/// Returns `true` if `path` is a symlink or a Windows NTFS reparse point (junction/mount point).
pub fn is_reparse_or_symlink(path: &Path) -> Result<bool, AppError> {
    let meta = fs::symlink_metadata(path).map_err(|err| {
        AppError::user(
            ErrorCode::PathNotAllowed,
            format!(
                "Unable to inspect filesystem metadata for '{}'",
                path.display()
            ),
        )
        .with_detail(err.to_string())
    })?;

    if meta.file_type().is_symlink() {
        return Ok(true);
    }

    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
            return Ok(true);
        }
    }

    Ok(false)
}

/// Checks whether a canonicalized path is a high-risk OS or profile root that must never be cleaned.
pub fn is_forbidden_root(canonical: &Path) -> bool {
    // Reject filesystem/drive roots (e.g. `\\?\C:\`, `/`).
    if canonical.parent().is_none() {
        return true;
    }

    let normalized = normalize_comparable(canonical);

    // Reject drive roots like `c:` or `c:\`
    if normalized.len() <= 3 && normalized.ends_with(":\\") {
        return true;
    }

    for env_key in [
        "WINDIR",
        "SYSTEMROOT",
        "PROGRAMFILES",
        "PROGRAMFILES(X86)",
        "USERPROFILE",
    ] {
        if let Some(val) = std::env::var_os(env_key) {
            let env_path = PathBuf::from(val);
            if let Ok(canon_env) = fs::canonicalize(&env_path) {
                let norm_env = normalize_comparable(&canon_env);
                if normalized == norm_env {
                    return true;
                }
                if (env_key == "WINDIR" || env_key == "SYSTEMROOT")
                    && normalized.starts_with(&format!("{norm_env}\\"))
                {
                    return true;
                }
            }
        }
    }

    false
}

/// Validates and canonicalizes an allowlisted root directory before scanning or cleaning inside it.
pub fn validate_allowlisted_root(root: &Path) -> Result<PathBuf, AppError> {
    if !root.exists() {
        return Err(AppError::user(
            ErrorCode::PathNotAllowed,
            format!("Allowlisted root '{}' does not exist.", root.display()),
        ));
    }

    if is_reparse_or_symlink(root)? {
        return Err(AppError::user(
            ErrorCode::PathNotAllowed,
            format!(
                "Refused allowlisted root '{}': symlinks and NTFS junctions are not allowed.",
                root.display()
            ),
        ));
    }

    let canonical = fs::canonicalize(root).map_err(|err| {
        AppError::user(
            ErrorCode::PathNotAllowed,
            format!("Failed to canonicalize root '{}'", root.display()),
        )
        .with_detail(err.to_string())
    })?;

    if !canonical.is_dir() {
        return Err(AppError::user(
            ErrorCode::PathNotAllowed,
            format!("Allowlisted root '{}' must be a directory.", root.display()),
        ));
    }

    if is_forbidden_root(&canonical) {
        return Err(AppError::user(
            ErrorCode::PathNotAllowed,
            format!(
                "Refused root '{}': system, drive, or profile roots cannot be cleaned.",
                root.display()
            ),
        ));
    }

    Ok(canonical)
}

/// Validates that `candidate` is strictly contained within `allowlisted_root` with zero
/// `..` traversal components and zero symlinks/NTFS junctions at or above `candidate`.
pub fn validate_candidate_under_root(
    allowlisted_root: &Path,
    candidate: &Path,
) -> Result<PathBuf, AppError> {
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

    if !candidate.exists() {
        return Err(AppError::user(
            ErrorCode::PathNotAllowed,
            format!("Target path '{}' does not exist.", candidate.display()),
        ));
    }

    if is_reparse_or_symlink(candidate)? {
        return Err(AppError::user(
            ErrorCode::PathNotAllowed,
            format!(
                "Refused target '{}': symlinks and NTFS junctions are skipped for safety.",
                candidate.display()
            ),
        ));
    }

    let canon_candidate = fs::canonicalize(candidate).map_err(|err| {
        AppError::user(
            ErrorCode::PathNotAllowed,
            format!("Failed to canonicalize target '{}'", candidate.display()),
        )
        .with_detail(err.to_string())
    })?;

    if canon_candidate == canon_root {
        return Err(AppError::user(
            ErrorCode::PathNotAllowed,
            "Refused to delete the allowlisted root directory itself.",
        ));
    }

    if !canon_candidate.starts_with(&canon_root) {
        return Err(AppError::user(
            ErrorCode::PathNotAllowed,
            format!(
                "Refused target '{}': resolved path escapes allowlisted root.",
                candidate.display()
            ),
        ));
    }

    // Verify no ancestor between `canon_root` and `candidate` is a reparse point/symlink.
    let mut cursor = candidate.parent();
    while let Some(ancestor) = cursor {
        if let Ok(canon_anc) = fs::canonicalize(ancestor) {
            if canon_anc == canon_root {
                break;
            }
            if !canon_anc.starts_with(&canon_root) {
                break;
            }
        }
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
        cursor = ancestor.parent();
    }

    Ok(canon_candidate)
}

fn normalize_comparable(path: &Path) -> String {
    let raw = path.to_string_lossy();
    let stripped = raw
        .strip_prefix(r"\\?\")
        .unwrap_or(&raw)
        .trim_end_matches(['\\', '/']);
    stripped.to_ascii_lowercase()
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
    fn rejects_drive_root_as_allowlisted_root() {
        #[cfg(windows)]
        {
            let err = validate_allowlisted_root(Path::new(r"C:\")).unwrap_err();
            assert_eq!(err.code, ErrorCode::PathNotAllowed);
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
}
