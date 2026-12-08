//! Canonical path allowlist & symlink/NTFS-junction containment guards.
//!
//! Every cache scan and deletion path in `hygiene` passes through this module
//! to guarantee zero path-traversal or reparse-point escapes.

use std::fs;
use std::path::{Component, Path, PathBuf, Prefix};

use crate::core::error::{AppError, ErrorCode};
use crate::core::platform::strip_verbatim_prefix;

#[cfg(windows)]
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;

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
fn is_drive_relative(path: &Path) -> bool {
    let mut components = path.components();
    match (components.next(), components.next()) {
        (Some(Component::Prefix(prefix)), next) => {
            matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))
                && !matches!(next, Some(Component::RootDir))
        }
        _ => false,
    }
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

/// Checks whether a canonicalized path is a high-risk OS or profile root that must never be cleaned.
pub fn is_forbidden_root(canonical: &Path) -> bool {
    if is_drive_relative(canonical) || is_filesystem_or_share_root(canonical) {
        return true;
    }

    // Subtree-forbidden OS roots: neither the directory nor any descendant may be cleaned.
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
    if is_drive_relative(root) {
        return Err(AppError::user(
            ErrorCode::PathNotAllowed,
            format!(
                "Refused allowlisted root '{}': drive-relative paths are not allowed.",
                root.display()
            ),
        ));
    }

    // Check symlink/reparse metadata BEFORE `exists()` so broken symlinks are rejected as reparse points.
    if is_reparse_or_symlink(root)? {
        return Err(AppError::user(
            ErrorCode::PathNotAllowed,
            format!(
                "Refused allowlisted root '{}': symlinks and NTFS junctions are not allowed.",
                root.display()
            ),
        ));
    }

    if !root.exists() {
        return Err(AppError::user(
            ErrorCode::PathNotAllowed,
            format!("Allowlisted root '{}' does not exist.", root.display()),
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

fn strip_verbatim_any_case(path: &Path) -> String {
    let raw = path.to_string_lossy();
    if raw
        .get(..8)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(r"\\?\unc\"))
    {
        format!(r"\\{}", &raw[8..])
    } else {
        strip_verbatim_prefix(path)
    }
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
    let stripped = strip_verbatim_any_case(path);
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

fn paths_equal_comparable(a: &Path, b: &Path) -> bool {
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

fn path_is_same_or_under_comparable(candidate: &Path, root: &Path) -> bool {
    let cand = normalize_comparable(candidate);
    let base = normalize_comparable(root);
    !base.is_empty() && (cand == base || has_component_prefix(&cand, &base))
}

fn path_is_strict_descendant_comparable(candidate: &Path, root: &Path) -> bool {
    let cand = normalize_comparable(candidate);
    let base = normalize_comparable(root);
    has_component_prefix(&cand, &base)
}

fn normalize_comparable(path: &Path) -> String {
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
}
