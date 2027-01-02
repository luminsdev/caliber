//! Manifest-verified project build & dependency artifact discovery and clean validation.
//!
//! Supports all 7 safe-to-rebuild project artifact kinds (`node_modules`, `target`,
//! `.venv`/`venv`, `.next`, `.nuxt`, `bin`/`obj`, and project-local `.pnpm-store`) with
//! strict regular-file sibling manifest verification and global pnpm store exclusion.

use std::collections::HashSet;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use crate::core::error::{AppError, ErrorCode};
use crate::core::platform::strip_verbatim_prefix;
use crate::modules::hygiene::path_guard::{
    entry_is_cloud_or_reparse, is_drive_relative, is_unc_path, normalize_comparable,
    path_is_cloud_or_reparse, path_is_same_or_under_comparable, validate_allowlisted_root,
    validate_candidate_under_canonical_root,
};
use crate::modules::hygiene::types::{ProjectArtifactKind, ProjectArtifactSummary, ScanRow};
use crate::modules::hygiene::walker::{CancelToken, ScanUnit, UnitPlan, WalkFolder, WalkRules};

const MAX_PROJECT_SCAN_DEPTH: usize = 6;

/// VCS and generic non-manifest output directories skipped during project traversal.
/// Note: `.venv` and `.next` MUST NOT appear here because they are handled directly as
/// recognized manifest-verified artifact directories.
const SKIP_PROJECT_SUBDIRS: &[&str] = &[
    ".git",
    ".hg",
    ".svn",
    "dist",
    "build",
    "vendor",
    "__pycache__",
    ".gradle",
    ".vs",
];

/// Folder names that commonly hold projects, directly under the profile or its drive.
const COMMON_PROJECT_FOLDERS: &[&str] = &["Dev", "Projects", "Code", "Repos", "src"];

/// Project folders at other common places under the profile.
const COMMON_PROFILE_PROJECT_PATHS: &[&str] = &["source\\repos", "Documents\\GitHub"];

/// Returns `true` if `dir_name_lower` matches one of the recognized project artifact directory
/// names (case-insensitively).
pub fn is_recognized_artifact_dirname(dir_name_lower: &str) -> bool {
    [
        "node_modules",
        "target",
        ".venv",
        "venv",
        ".next",
        ".nuxt",
        "bin",
        "obj",
        ".pnpm-store",
    ]
    .iter()
    .any(|candidate| dir_name_lower.eq_ignore_ascii_case(candidate))
}

fn has_regular_manifest_file(parent_dir: &Path, filename: &str) -> bool {
    let candidate = parent_dir.join(filename);
    fs::symlink_metadata(&candidate)
        .is_ok_and(|meta| !path_is_cloud_or_reparse(&candidate, &meta) && meta.is_file())
}

fn is_dotnet_project_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            ext.eq_ignore_ascii_case("csproj")
                || ext.eq_ignore_ascii_case("fsproj")
                || ext.eq_ignore_ascii_case("vbproj")
        })
}

fn has_dotnet_project_manifest(parent_dir: &Path) -> bool {
    let Ok(entries) = fs::read_dir(parent_dir) else {
        return false;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !is_dotnet_project_extension(&path) {
            continue;
        }
        if fs::symlink_metadata(&path)
            .is_ok_and(|meta| !path_is_cloud_or_reparse(&path, &meta) && meta.is_file())
        {
            return true;
        }
    }
    false
}

/// Verifies whether `dir_name_lower` inside `parent_dir` corresponds to a manifest-verified
/// project artifact kind. Every manifest check requires a regular non-reparse, non-cloud file.
pub fn match_project_artifact_kind(
    dir_name_lower: &str,
    parent_dir: &Path,
) -> Option<ProjectArtifactKind> {
    let lower = dir_name_lower.to_ascii_lowercase();
    match lower.as_str() {
        "node_modules" if has_regular_manifest_file(parent_dir, "package.json") => {
            Some(ProjectArtifactKind::NodeModules)
        }
        "target" if has_regular_manifest_file(parent_dir, "Cargo.toml") => {
            Some(ProjectArtifactKind::CargoTarget)
        }
        ".venv" | "venv"
            if has_regular_manifest_file(parent_dir, "pyproject.toml")
                || has_regular_manifest_file(parent_dir, "requirements.txt")
                || has_regular_manifest_file(parent_dir, "Pipfile") =>
        {
            Some(ProjectArtifactKind::PythonVenv)
        }
        ".next" if has_regular_manifest_file(parent_dir, "package.json") => {
            Some(ProjectArtifactKind::NextBuild)
        }
        ".nuxt" if has_regular_manifest_file(parent_dir, "package.json") => {
            Some(ProjectArtifactKind::NuxtBuild)
        }
        "bin" | "obj" if has_dotnet_project_manifest(parent_dir) => {
            Some(ProjectArtifactKind::DotnetBuild)
        }
        ".pnpm-store" if has_regular_manifest_file(parent_dir, "package.json") => {
            Some(ProjectArtifactKind::LocalPnpmStore)
        }
        _ => None,
    }
}

fn expand_global_pnpm_stores(stores: &[PathBuf]) -> Vec<PathBuf> {
    let mut expanded = Vec::with_capacity(stores.len() * 2);
    for store in stores {
        if store.as_os_str().is_empty() {
            continue;
        }
        expanded.push(store.clone());
        if let Ok(canon) = fs::canonicalize(store) {
            expanded.push(canon);
        }
    }
    expanded
}

fn is_excluded_pnpm_store(candidate: &Path, expanded_stores: &[PathBuf]) -> bool {
    if expanded_stores.is_empty() {
        return false;
    }
    let canon_candidate = fs::canonicalize(candidate).ok();
    for store in expanded_stores {
        if path_is_same_or_under_comparable(candidate, store)
            || path_is_same_or_under_comparable(store, candidate)
        {
            return true;
        }
        if let Some(ref canon) = canon_candidate
            && (path_is_same_or_under_comparable(canon, store)
                || path_is_same_or_under_comparable(store, canon))
        {
            return true;
        }
    }
    false
}

/// Returns `true` when the artifact's files are hard-linked with a pnpm store or project, so
/// deleting it alone frees little space. Uses pnpm's own folder markers because opening every file
/// to count its links is far too slow for a scan.
pub(crate) fn has_shared_storage(kind: ProjectArtifactKind, artifact_dir: &Path) -> bool {
    match kind {
        ProjectArtifactKind::LocalPnpmStore => true,
        ProjectArtifactKind::NodeModules => {
            has_any_entry(artifact_dir, &[".modules.yaml", ".pnpm"])
                || is_pnpm_workspace_member(artifact_dir)
        }
        _ => false,
    }
}

fn has_any_entry(dir: &Path, names: &[&str]) -> bool {
    names
        .iter()
        .any(|name| fs::symlink_metadata(dir.join(name)).is_ok())
}

/// With `nodeLinker: hoisted`, pnpm writes its marker only in the workspace root's `node_modules`.
/// Folders that npm or Yarn installed inside the workspace carry their own marker instead.
fn is_pnpm_workspace_member(node_modules: &Path) -> bool {
    if has_any_entry(
        node_modules,
        &[".package-lock.json", ".yarn-integrity", ".yarn-state.yml"],
    ) {
        return false;
    }
    node_modules
        .ancestors()
        .skip(2)
        .find(|dir| has_regular_manifest_file(dir, "pnpm-workspace.yaml"))
        .is_some_and(|root| has_any_entry(&root.join("node_modules"), &[".modules.yaml"]))
}

fn days_since(change: SystemTime, now: SystemTime) -> u32 {
    let elapsed = now.duration_since(change).unwrap_or(Duration::ZERO);
    u32::try_from(elapsed.as_secs() / 86_400).unwrap_or(u32::MAX)
}

fn days_since_modified(path: &Path, now: SystemTime) -> u32 {
    match fs::symlink_metadata(path) {
        Ok(meta) if !path_is_cloud_or_reparse(path, &meta) => {
            days_since(meta.modified().unwrap_or(now), now)
        }
        _ => 0,
    }
}

/// A manifest-verified artifact folder that has not been measured yet.
struct FoundArtifact {
    project_dir: PathBuf,
    path: PathBuf,
    kind: ProjectArtifactKind,
    /// Newest change to the files of the project, without build output and dependencies.
    last_change: Option<SystemTime>,
}

impl FoundArtifact {
    fn project_name(&self) -> &str {
        self.project_dir
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("project")
    }

    fn days_untouched(&self, now: SystemTime) -> u32 {
        let artifact_age = days_since_modified(&self.path, now);
        self.last_change.map_or(artifact_age, |change| {
            artifact_age.min(days_since(change, now))
        })
    }

    fn into_unit<'a>(self, stale_days: u32, now: SystemTime) -> ScanUnit<'a, ScanRow> {
        let folder_name = self.path.file_name().unwrap_or_default().to_string_lossy();
        let label = format!("{} {folder_name}", self.project_name());
        ScanUnit::new(&label, move |_| {
            let folder = WalkFolder {
                path: self.path.clone(),
                rules: WalkRules::default(),
            };
            UnitPlan::measure(vec![folder], move |totals| {
                totals
                    .iter()
                    .filter(|folder| folder.bytes > 0)
                    .map(|folder| {
                        let days_since_modified = self.days_untouched(now);
                        let canonical =
                            fs::canonicalize(&self.path).unwrap_or_else(|_| self.path.clone());
                        ScanRow::Artifact(ProjectArtifactSummary {
                            path: strip_verbatim_prefix(&canonical),
                            project_name: self.project_name().to_string(),
                            kind: self.kind,
                            file_count: folder.file_count,
                            total_bytes: folder.bytes as f64,
                            days_since_modified,
                            is_stale: days_since_modified >= stale_days,
                            shared_storage: has_shared_storage(self.kind, &self.path),
                        })
                    })
                    .collect()
            })
        })
    }
}

/// Adds the artifacts at or below `dir` to `out` and returns the newest change to a project file
/// there. The dates come with the folder listing, so they cost no extra disk access.
fn find_project_artifacts(
    dir: &Path,
    depth: usize,
    expanded_pnpm_stores: &[PathBuf],
    cancel: &CancelToken,
    out: &mut Vec<FoundArtifact>,
) -> Option<SystemTime> {
    if depth > MAX_PROJECT_SCAN_DEPTH {
        return None;
    }
    let entries = fs::read_dir(dir).ok()?;

    let mut last_change = None;
    let mut artifacts_here = Vec::new();
    for entry in entries.flatten() {
        if cancel.is_cancelled() {
            return None;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if entry_is_cloud_or_reparse(&meta, || entry.path()) {
            continue;
        }
        if !meta.is_dir() {
            last_change = last_change.max(meta.modified().ok());
            continue;
        }

        let file_name = entry.file_name();
        let Some(dir_name) = file_name.to_str() else {
            continue;
        };
        let lower = dir_name.to_ascii_lowercase();

        if is_recognized_artifact_dirname(&lower) {
            if let Some(kind) = match_project_artifact_kind(&lower, dir) {
                let path = entry.path();
                let excluded = kind == ProjectArtifactKind::LocalPnpmStore
                    && is_excluded_pnpm_store(&path, expanded_pnpm_stores);
                if !excluded {
                    artifacts_here.push((path, kind));
                }
            }
            // NEVER recurse into recognized artifact directories (whether matched or unmarked).
            continue;
        }

        if SKIP_PROJECT_SUBDIRS.contains(&lower.as_str()) {
            continue;
        }

        // Removing or renaming a file changes only the date of its folder.
        if lower == "src" {
            last_change = last_change.max(meta.modified().ok());
        }
        let change_below =
            find_project_artifacts(&entry.path(), depth + 1, expanded_pnpm_stores, cancel, out);
        last_change = last_change.max(change_below);
    }

    out.extend(
        artifacts_here
            .into_iter()
            .map(|(path, kind)| FoundArtifact {
                project_dir: dir.to_path_buf(),
                path,
                kind,
                last_change,
            }),
    );
    last_change
}

fn deduplicate_nested_roots(mut roots: Vec<PathBuf>) -> Vec<PathBuf> {
    roots.sort_by_key(|p| normalize_comparable(p).len());
    let mut deduped: Vec<PathBuf> = Vec::with_capacity(roots.len());
    for root in roots {
        if deduped
            .iter()
            .any(|existing| path_is_same_or_under_comparable(&root, existing))
        {
            continue;
        }
        deduped.push(root);
    }
    deduped
}

/// Existing folders that commonly hold projects and that a scan would accept, as display paths.
/// Only these exact locations are looked up. Nothing is searched.
pub(crate) fn suggest_project_roots(user_profile: &Path, drive_root: &Path) -> Vec<String> {
    let common_places = [user_profile, drive_root]
        .into_iter()
        .flat_map(|place| COMMON_PROJECT_FOLDERS.iter().map(|name| place.join(name)));
    let profile_paths = COMMON_PROFILE_PROJECT_PATHS
        .iter()
        .map(|path| user_profile.join(path));

    let mut seen = HashSet::new();
    common_places
        .chain(profile_paths)
        .filter_map(|candidate| validate_allowlisted_root(&candidate).ok())
        .filter(|canonical| seen.insert(normalize_comparable(canonical)))
        .map(|canonical| strip_verbatim_prefix(&canonical))
        .collect()
}

/// Scan units that find every manifest-verified project artifact (stale and active) under
/// `scan_roots`, plus a warning for each root that was refused. Overlapping roots are scanned once
/// and any `.pnpm-store` overlapping `global_pnpm_stores` is excluded.
pub(crate) fn artifact_units<'a>(
    scan_roots: &[String],
    stale_days: u32,
    global_pnpm_stores: &[PathBuf],
    now: SystemTime,
) -> (Vec<ScanUnit<'a, ScanRow>>, Vec<String>) {
    let mut validated_roots: Vec<PathBuf> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();

    for raw_root in scan_roots {
        let trimmed = raw_root.trim();
        if trimmed.is_empty() {
            continue;
        }
        match validate_allowlisted_root(Path::new(trimmed)) {
            Ok(canon) => validated_roots.push(canon),
            Err(err) => warnings.push(format!("Skipped project folder: {}", err.message)),
        }
    }

    let expanded_pnpm_stores: Arc<[PathBuf]> = expand_global_pnpm_stores(global_pnpm_stores).into();
    let units = deduplicate_nested_roots(validated_roots)
        .into_iter()
        .map(|root| {
            let stores = Arc::clone(&expanded_pnpm_stores);
            ScanUnit::new(&strip_verbatim_prefix(&root), move |cancel| {
                let mut found = Vec::new();
                find_project_artifacts(&root, 0, &stores, cancel, &mut found);
                UnitPlan::discovered(
                    found
                        .into_iter()
                        .map(|artifact| artifact.into_unit(stale_days, now))
                        .collect(),
                )
            })
        })
        .collect();
    (units, warnings)
}

/// Removes duplicates and sorts the largest artifact first.
pub(crate) fn finalize_artifacts(
    mut artifacts: Vec<ProjectArtifactSummary>,
) -> Vec<ProjectArtifactSummary> {
    let mut seen: HashSet<String> = HashSet::new();
    artifacts.retain(|artifact| seen.insert(normalize_comparable(Path::new(&artifact.path))));
    artifacts.sort_by(|a, b| {
        b.total_bytes
            .total_cmp(&a.total_bytes)
            .then_with(|| a.path.cmp(&b.path))
    });
    artifacts
}

#[cfg(test)]
pub(crate) fn discover_project_artifacts(
    scan_roots: &[String],
    stale_days: u32,
    global_pnpm_stores: &[PathBuf],
    now: SystemTime,
) -> (Vec<ProjectArtifactSummary>, Vec<String>) {
    let (units, warnings) = artifact_units(scan_roots, stale_days, global_pnpm_stores, now);
    let outcome =
        crate::modules::hygiene::walker::run_units(units, &CancelToken::default(), &mut |_| true);
    let artifacts = outcome
        .rows
        .into_iter()
        .filter_map(|row| match row {
            ScanRow::Artifact(artifact) => Some(artifact),
            _ => None,
        })
        .collect();
    (finalize_artifacts(artifacts), warnings)
}

fn normalized_for_metadata(path: &Path) -> PathBuf {
    if path.as_os_str().is_empty() {
        return PathBuf::new();
    }
    path.components().collect()
}

/// Validates that `raw_artifact` is a cleanable, manifest-verified project artifact strictly
/// contained inside at least one `valid_project_roots` directory and not excluded by
/// `global_pnpm_stores`.
pub fn validate_artifact_for_clean(
    raw_artifact: &str,
    valid_project_roots: &[PathBuf],
    global_pnpm_stores: &[PathBuf],
) -> Result<(PathBuf, PathBuf, ProjectArtifactKind), AppError> {
    let trimmed = raw_artifact.trim();
    if trimmed.is_empty() {
        return Err(AppError::user(
            ErrorCode::PathNotAllowed,
            "Refused artifact: path is empty.",
        ));
    }

    let artifact = PathBuf::from(trimmed);
    if is_unc_path(&artifact) {
        return Err(AppError::user(
            ErrorCode::PathNotAllowed,
            format!(
                "Refused artifact '{}': UNC and device paths are forbidden.",
                artifact.display()
            ),
        ));
    }
    if is_drive_relative(&artifact) {
        return Err(AppError::user(
            ErrorCode::PathNotAllowed,
            format!(
                "Refused artifact '{}': drive-relative paths are forbidden.",
                artifact.display()
            ),
        ));
    }
    for comp in artifact.components() {
        if matches!(comp, Component::ParentDir) {
            return Err(AppError::user(
                ErrorCode::PathNotAllowed,
                format!(
                    "Refused artifact '{}': parent traversal ('..') is forbidden.",
                    artifact.display()
                ),
            ));
        }
    }

    let raw_dir_name_lower = artifact
        .file_name()
        .and_then(|n| n.to_str())
        .map(str::to_ascii_lowercase)
        .filter(|name| is_recognized_artifact_dirname(name))
        .ok_or_else(|| {
            AppError::user(
                ErrorCode::PathNotAllowed,
                format!(
                    "Refused artifact '{}': directory name is not a recognized project artifact.",
                    artifact.display()
                ),
            )
        })?;

    let meta_target = normalized_for_metadata(&artifact);
    let raw_meta = fs::symlink_metadata(&meta_target).map_err(|err| {
        AppError::user(
            ErrorCode::PathNotAllowed,
            format!(
                "Refused artifact '{}': unable to inspect filesystem metadata.",
                artifact.display()
            ),
        )
        .with_detail(err.to_string())
    })?;
    if path_is_cloud_or_reparse(&meta_target, &raw_meta) {
        return Err(AppError::user(
            ErrorCode::PathNotAllowed,
            format!(
                "Refused artifact '{}': symlinks, junctions, and cloud placeholders are not allowed.",
                artifact.display()
            ),
        ));
    }

    let mut matched: Option<(PathBuf, PathBuf)> = None;
    for root in valid_project_roots {
        let Ok(canon_root) = validate_allowlisted_root(root) else {
            continue;
        };
        if let Ok(canon_artifact) = validate_candidate_under_canonical_root(&canon_root, &artifact)
        {
            matched = Some((canon_root, canon_artifact));
            break;
        }
    }

    let (matched_root, canon_artifact) = matched.ok_or_else(|| {
        AppError::user(
            ErrorCode::PathNotAllowed,
            format!(
                "Refused artifact '{}': path is outside configured project scan roots or traverses a symlink/junction.",
                artifact.display()
            ),
        )
    })?;

    let canon_meta = fs::symlink_metadata(&canon_artifact).map_err(|err| {
        AppError::user(
            ErrorCode::PathNotAllowed,
            format!(
                "Refused artifact '{}': unable to inspect canonical metadata.",
                artifact.display()
            ),
        )
        .with_detail(err.to_string())
    })?;
    if path_is_cloud_or_reparse(&canon_artifact, &canon_meta) || !canon_meta.is_dir() {
        return Err(AppError::user(
            ErrorCode::PathNotAllowed,
            format!(
                "Refused artifact '{}': target must be a local non-reparse directory.",
                artifact.display()
            ),
        ));
    }

    let canon_dir_name_lower = canon_artifact
        .file_name()
        .and_then(|n| n.to_str())
        .map(str::to_ascii_lowercase)
        .filter(|name| name == &raw_dir_name_lower)
        .ok_or_else(|| {
            AppError::user(
                ErrorCode::PathNotAllowed,
                format!(
                    "Refused artifact '{}': canonical directory name mismatch.",
                    artifact.display()
                ),
            )
        })?;

    let parent_dir = canon_artifact.parent().ok_or_else(|| {
        AppError::user(
            ErrorCode::PathNotAllowed,
            format!(
                "Refused artifact '{}': parent directory is missing.",
                artifact.display()
            ),
        )
    })?;

    let kind = match_project_artifact_kind(&canon_dir_name_lower, parent_dir).ok_or_else(|| {
        AppError::user(
            ErrorCode::PathNotAllowed,
            format!(
                "Refused artifact '{}': parent directory is missing a regular sibling project manifest.",
                artifact.display()
            ),
        )
    })?;

    if kind == ProjectArtifactKind::LocalPnpmStore {
        let expanded_stores = expand_global_pnpm_stores(global_pnpm_stores);
        if is_excluded_pnpm_store(&canon_artifact, &expanded_stores)
            || is_excluded_pnpm_store(&artifact, &expanded_stores)
        {
            return Err(AppError::user(
                ErrorCode::PathNotAllowed,
                format!(
                    "Refused artifact '{}': global pnpm store paths cannot be cleaned as project artifacts.",
                    artifact.display()
                ),
            ));
        }
    }

    Ok((matched_root, canon_artifact, kind))
}

/// Re-validates a previously validated project artifact immediately before deletion to defend
/// against TOCTOU swaps, manifest removal, or global pnpm store overlap.
pub fn revalidate_artifact_for_clean(
    matched_root: &Path,
    artifact: &Path,
    kind: ProjectArtifactKind,
    global_pnpm_stores: &[PathBuf],
) -> Result<PathBuf, AppError> {
    if is_unc_path(artifact) || is_drive_relative(artifact) {
        return Err(AppError::user(
            ErrorCode::PathNotAllowed,
            format!(
                "Refused artifact '{}': UNC or drive-relative paths are forbidden.",
                artifact.display()
            ),
        ));
    }

    let canon_root = validate_allowlisted_root(matched_root)?;

    let meta_target = normalized_for_metadata(artifact);
    let raw_meta = fs::symlink_metadata(&meta_target).map_err(|err| {
        AppError::user(
            ErrorCode::PathNotAllowed,
            format!(
                "Refused artifact '{}': unable to re-inspect metadata before deletion.",
                artifact.display()
            ),
        )
        .with_detail(err.to_string())
    })?;
    if path_is_cloud_or_reparse(&meta_target, &raw_meta) {
        return Err(AppError::user(
            ErrorCode::PathNotAllowed,
            format!(
                "Refused artifact '{}': symlinks, junctions, and cloud placeholders are not allowed.",
                artifact.display()
            ),
        ));
    }

    let canon_artifact = validate_candidate_under_canonical_root(&canon_root, artifact)?;
    let canon_meta = fs::symlink_metadata(&canon_artifact).map_err(|err| {
        AppError::user(
            ErrorCode::PathNotAllowed,
            format!(
                "Refused artifact '{}': unable to inspect canonical metadata before deletion.",
                artifact.display()
            ),
        )
        .with_detail(err.to_string())
    })?;
    if path_is_cloud_or_reparse(&canon_artifact, &canon_meta) || !canon_meta.is_dir() {
        return Err(AppError::user(
            ErrorCode::PathNotAllowed,
            format!(
                "Refused artifact '{}': target is no longer a local non-reparse directory.",
                artifact.display()
            ),
        ));
    }

    let dir_name_lower = canon_artifact
        .file_name()
        .and_then(|n| n.to_str())
        .map(str::to_ascii_lowercase)
        .ok_or_else(|| {
            AppError::user(
                ErrorCode::PathNotAllowed,
                format!(
                    "Refused artifact '{}': invalid directory name.",
                    artifact.display()
                ),
            )
        })?;

    let parent_dir = canon_artifact.parent().ok_or_else(|| {
        AppError::user(
            ErrorCode::PathNotAllowed,
            format!(
                "Refused artifact '{}': parent directory is missing.",
                artifact.display()
            ),
        )
    })?;

    let rechecked_kind = match_project_artifact_kind(&dir_name_lower, parent_dir);
    if rechecked_kind != Some(kind) {
        return Err(AppError::user(
            ErrorCode::PathNotAllowed,
            format!(
                "Refused artifact '{}': sibling project manifest is missing or changed before deletion.",
                artifact.display()
            ),
        ));
    }

    if kind == ProjectArtifactKind::LocalPnpmStore {
        let expanded_stores = expand_global_pnpm_stores(global_pnpm_stores);
        if is_excluded_pnpm_store(&canon_artifact, &expanded_stores)
            || is_excluded_pnpm_store(artifact, &expanded_stores)
        {
            return Err(AppError::user(
                ErrorCode::PathNotAllowed,
                format!(
                    "Refused artifact '{}': global pnpm store paths cannot be cleaned as project artifacts.",
                    artifact.display()
                ),
            ));
        }
    }

    Ok(canon_artifact)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::time::Duration;

    use tempfile::TempDir;

    use super::*;

    fn set_file_mtime(path: &Path, mtime: SystemTime) {
        fs::OpenOptions::new()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(mtime)
            .unwrap();
    }

    #[test]
    fn project_root_suggestions_list_only_existing_folders_once() {
        let dir = TempDir::new().unwrap();
        let drive = dir.path().join("drive");
        let profile = drive.join("Users").join("me");
        for folder in ["Projects", "Dev"] {
            fs::create_dir_all(drive.join(folder)).unwrap();
        }
        fs::create_dir_all(profile.join("source").join("repos")).unwrap();
        fs::write(profile.join("Code"), "a file, not a folder").unwrap();

        let names = |roots: Vec<String>| -> Vec<String> {
            roots
                .iter()
                .map(|root| {
                    let canonical = strip_verbatim_prefix(&fs::canonicalize(&drive).unwrap());
                    root.strip_prefix(&canonical).unwrap().to_string()
                })
                .collect()
        };
        assert_eq!(
            names(suggest_project_roots(&profile, &drive)),
            [r"\Dev", r"\Projects", r"\Users\me\source\repos"]
        );
        // A profile that is its own drive root offers each folder once.
        assert_eq!(
            names(suggest_project_roots(&drive, &drive)),
            [r"\Dev", r"\Projects"]
        );
    }

    #[test]
    fn discovers_all_seven_manifest_verified_kinds_with_stale_and_active_flags_and_deduplicates_nested_roots()
     {
        let dir = TempDir::new().unwrap();
        let workspace = dir.path().join("workspace");
        let base_now = SystemTime::now();
        let future_now = base_now + Duration::from_secs(45 * 86_400);
        let recent_mtime = future_now - Duration::from_secs(2 * 86_400);

        // 1. NodeModules (stale: untouched since base_now => ~45 days old >= 14)
        let web_dir = workspace.join("web");
        let nm_dir = web_dir.join("node_modules");
        fs::create_dir_all(&nm_dir).unwrap();
        fs::write(web_dir.join("package.json"), b"{}").unwrap();
        fs::write(nm_dir.join("pkg.js"), vec![1_u8; 700]).unwrap();

        // 2. CargoTarget (active: Cargo.lock modified 2 days before future_now)
        let rust_dir = workspace.join("crate-app");
        let target_dir = rust_dir.join("target");
        fs::create_dir_all(&target_dir).unwrap();
        fs::write(
            rust_dir.join("Cargo.toml"),
            b"[package]\nname = \"crate-app\"\nversion = \"0.1.0\"\n",
        )
        .unwrap();
        let cargo_lock = rust_dir.join("Cargo.lock");
        fs::write(&cargo_lock, b"# lock").unwrap();
        set_file_mtime(&cargo_lock, recent_mtime);
        fs::write(target_dir.join("app.rlib"), vec![2_u8; 600]).unwrap();

        // 3. PythonVenv (stale, verified via pyproject.toml)
        let py_dir = workspace.join("py-service");
        let venv_dir = py_dir.join(".venv");
        fs::create_dir_all(&venv_dir).unwrap();
        fs::write(py_dir.join("pyproject.toml"), b"[project]\nname = \"py\"\n").unwrap();
        fs::write(venv_dir.join("site.py"), vec![3_u8; 500]).unwrap();

        // 4. NextBuild (active: pnpm-lock.yaml modified recently)
        let next_dir = workspace.join("next-site");
        let next_build = next_dir.join(".next");
        fs::create_dir_all(&next_build).unwrap();
        fs::write(next_dir.join("package.json"), b"{}").unwrap();
        let pnpm_lock = next_dir.join("pnpm-lock.yaml");
        fs::write(&pnpm_lock, b"lockfileVersion: '9.0'").unwrap();
        set_file_mtime(&pnpm_lock, recent_mtime);
        fs::write(next_build.join("chunk.js"), vec![4_u8; 400]).unwrap();

        // 5. NuxtBuild (stale)
        let nuxt_dir = workspace.join("nuxt-site");
        let nuxt_build = nuxt_dir.join(".nuxt");
        fs::create_dir_all(&nuxt_build).unwrap();
        fs::write(nuxt_dir.join("package.json"), b"{}").unwrap();
        fs::write(nuxt_build.join("nitro.mjs"), vec![5_u8; 300]).unwrap();

        // 6. DotnetBuild (stale, verified via *.csproj)
        let dotnet_dir = workspace.join("dotnet-svc");
        let dotnet_obj = dotnet_dir.join("obj");
        fs::create_dir_all(&dotnet_obj).unwrap();
        fs::write(dotnet_dir.join("Service.csproj"), b"<Project />").unwrap();
        fs::write(dotnet_obj.join("Service.dll"), vec![6_u8; 200]).unwrap();

        // 7. LocalPnpmStore (stale, verified via sibling package.json)
        let pnpm_local_dir = workspace.join("worktree-app");
        let local_store = pnpm_local_dir.join(".pnpm-store");
        fs::create_dir_all(&local_store).unwrap();
        fs::write(pnpm_local_dir.join("package.json"), b"{}").unwrap();
        fs::write(local_store.join("v3.tar"), vec![7_u8; 100]).unwrap();

        // 8. Empty artifact dir (valid manifest, 0 bytes) MUST be omitted
        let empty_dir = workspace.join("empty-app");
        let empty_nm = empty_dir.join("node_modules");
        fs::create_dir_all(&empty_nm).unwrap();
        fs::write(empty_dir.join("package.json"), b"{}").unwrap();

        // Pass overlapping roots: [workspace/web, workspace] (child before parent AND parent)
        let scan_roots = vec![
            web_dir.to_string_lossy().into_owned(),
            workspace.to_string_lossy().into_owned(),
        ];

        let (artifacts, warnings) = discover_project_artifacts(&scan_roots, 14, &[], future_now);
        assert!(warnings.is_empty(), "unexpected warnings: {warnings:?}");
        assert_eq!(
            artifacts.len(),
            7,
            "expected all 7 kinds exactly once (empty omitted, nested root deduped), got: {artifacts:?}"
        );

        // Verify descending byte order
        let expected_kinds = [
            ProjectArtifactKind::NodeModules,
            ProjectArtifactKind::CargoTarget,
            ProjectArtifactKind::PythonVenv,
            ProjectArtifactKind::NextBuild,
            ProjectArtifactKind::NuxtBuild,
            ProjectArtifactKind::DotnetBuild,
            ProjectArtifactKind::LocalPnpmStore,
        ];
        let actual_kinds: Vec<ProjectArtifactKind> = artifacts.iter().map(|a| a.kind).collect();
        assert_eq!(actual_kinds, expected_kinds);

        // Verify stale vs active flags
        assert!(artifacts[0].is_stale, "NodeModules should be stale");
        assert!(!artifacts[1].is_stale, "CargoTarget should be active");
        assert_eq!(artifacts[1].days_since_modified, 2);
        assert!(artifacts[2].is_stale, "PythonVenv should be stale");
        assert!(!artifacts[3].is_stale, "NextBuild should be active");
        assert_eq!(artifacts[3].days_since_modified, 2);
        assert!(artifacts[4].is_stale, "NuxtBuild should be stale");
        assert!(artifacts[5].is_stale, "DotnetBuild should be stale");
        assert!(artifacts[6].is_stale, "LocalPnpmStore should be stale");

        // Verify validate_artifact_for_clean + revalidate_artifact_for_clean succeed for all 7
        let valid_roots = vec![fs::canonicalize(&workspace).unwrap()];
        for artifact in &artifacts {
            let (matched_root, canon, kind) =
                validate_artifact_for_clean(&artifact.path, &valid_roots, &[]).unwrap();
            assert_eq!(kind, artifact.kind);
            let revalidated =
                revalidate_artifact_for_clean(&matched_root, &canon, kind, &[]).unwrap();
            assert_eq!(revalidated, canon);
        }
    }

    #[test]
    fn a_project_with_a_recently_edited_file_is_not_stale() {
        let dir = TempDir::new().unwrap();
        let workspace = dir.path().join("workspace");
        let now = SystemTime::now() + Duration::from_secs(45 * 86_400 + 3_600);
        let write = |relative: &str, days_ago: u64| {
            let path = workspace.join(relative);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, b"content").unwrap();
            set_file_mtime(&path, now - Duration::from_secs(days_ago * 86_400));
        };

        // Editing a file changes neither the manifest nor the date of any folder above it.
        write("edited/package.json", 60);
        write("edited/node_modules/dep.js", 60);
        write("edited/app/pages/index.tsx", 3);
        // A change inside a package also counts for the workspace, but not for other packages.
        write("mono/package.json", 60);
        write("mono/node_modules/dep.js", 60);
        write("mono/packages/active/package.json", 60);
        write("mono/packages/active/node_modules/dep.js", 60);
        write("mono/packages/active/lib/index.ts", 5);
        write("mono/packages/idle/package.json", 60);
        write("mono/packages/idle/node_modules/dep.js", 60);
        // New build output or dependencies do not mean that somebody works on the project.
        write("built/package.json", 60);
        write("built/node_modules/dep.js", 1);
        write("built/dist/bundle.js", 1);

        let (artifacts, warnings) =
            discover_project_artifacts(&[workspace.to_string_lossy().into_owned()], 14, &[], now);
        assert!(warnings.is_empty(), "unexpected warnings: {warnings:?}");

        let mut activity: Vec<(&str, u32, bool)> = artifacts
            .iter()
            .map(|a| (a.project_name.as_str(), a.days_since_modified, a.is_stale))
            .collect();
        activity.sort_unstable();
        // The folders themselves are 45 days old here.
        assert_eq!(
            activity,
            [
                ("active", 5, false),
                ("built", 45, true),
                ("edited", 3, false),
                ("idle", 45, true),
                ("mono", 5, false),
            ]
        );
    }

    #[test]
    fn marks_only_pnpm_managed_folders_as_shared_storage() {
        let dir = TempDir::new().unwrap();
        let workspace = dir.path().join("workspace");
        let make_project = |name: &str, artifact: &str| {
            let artifact_dir = workspace.join(name).join(artifact);
            fs::create_dir_all(&artifact_dir).unwrap();
            fs::write(workspace.join(name).join("package.json"), b"{}").unwrap();
            fs::write(artifact_dir.join("dep.js"), vec![1_u8; 64]).unwrap();
            artifact_dir
        };

        let isolated = make_project("pnpm-isolated", "node_modules");
        fs::create_dir_all(isolated.join(".pnpm")).unwrap();
        // `nodeLinker: hoisted` has no `.pnpm` folder but still links files from the store.
        let hoisted = make_project("pnpm-hoisted", "node_modules");
        fs::write(hoisted.join(".modules.yaml"), b"{}").unwrap();
        make_project("pnpm-local-store", ".pnpm-store");
        // npm copies files. A leftover pnpm lockfile must not hide space that can be freed.
        let npm = make_project("npm-app", "node_modules");
        fs::write(npm.join(".package-lock.json"), b"{}").unwrap();
        fs::write(workspace.join("npm-app").join("pnpm-lock.yaml"), b"").unwrap();
        // In a hoisted workspace only the root `node_modules` has pnpm's marker, while members
        // still hold linked files. A tool folder that npm installed there is not shared.
        let hoisted_root = workspace.join("pnpm-hoisted");
        fs::write(hoisted_root.join("pnpm-workspace.yaml"), b"").unwrap();
        make_project("pnpm-hoisted/packages/member", "node_modules");
        let npm_tool = make_project("pnpm-hoisted/npm-tool", "node_modules");
        fs::write(npm_tool.join(".package-lock.json"), b"{}").unwrap();

        let (artifacts, warnings) = discover_project_artifacts(
            &[workspace.to_string_lossy().into_owned()],
            14,
            &[],
            SystemTime::now(),
        );
        assert!(warnings.is_empty(), "unexpected warnings: {warnings:?}");

        let mut shared: Vec<(&str, bool)> = artifacts
            .iter()
            .map(|a| (a.project_name.as_str(), a.shared_storage))
            .collect();
        shared.sort_unstable();
        assert_eq!(
            shared,
            [
                ("member", true),
                ("npm-app", false),
                ("npm-tool", false),
                ("pnpm-hoisted", true),
                ("pnpm-isolated", true),
                ("pnpm-local-store", true),
            ]
        );
    }

    #[test]
    fn ignores_and_refuses_unmarked_artifacts_shared_pnpm_store_and_global_pnpm_store() {
        let dir = TempDir::new().unwrap();
        let workspace = dir.path().join("workspace");

        // Unmarked artifact dirs — each also contains a nested marked project inside it
        // to prove we NEVER recurse into unmarked recognized artifact dirs!
        let unmarked_names = [
            "bin",
            "obj",
            ".venv",
            "venv",
            "node_modules",
            "target",
            ".next",
            ".nuxt",
        ];
        let mut unmarked_paths = Vec::new();
        for name in unmarked_names {
            let unmarked = workspace.join(format!("plain-{name}")).join(name);
            let nested_inner = unmarked.join("nested-app").join("node_modules");
            fs::create_dir_all(&nested_inner).unwrap();
            fs::write(unmarked.join("data.bin"), vec![9_u8; 256]).unwrap();
            fs::write(unmarked.join("nested-app").join("package.json"), b"{}").unwrap();
            fs::write(nested_inner.join("inner.js"), vec![9_u8; 256]).unwrap();
            unmarked_paths.push(unmarked);
        }

        // Manifest-less shared workspace .pnpm-store (no sibling package.json), with nested app inside
        let shared_pnpm_store = workspace.join(".pnpm-store");
        let nested_in_pnpm = shared_pnpm_store.join("nested-pkg").join("node_modules");
        fs::create_dir_all(&nested_in_pnpm).unwrap();
        fs::write(shared_pnpm_store.join("index.json"), vec![1_u8; 512]).unwrap();
        fs::write(
            shared_pnpm_store.join("nested-pkg").join("package.json"),
            b"{}",
        )
        .unwrap();
        fs::write(nested_in_pnpm.join("dep.js"), vec![1_u8; 512]).unwrap();

        // Fake global pnpm store that ALSO happens to have a sibling package.json — MUST still be excluded!
        let global_pnpm_parent = workspace.join("global-pnpm-home");
        let fake_global_pnpm_store = global_pnpm_parent.join(".pnpm-store");
        fs::create_dir_all(&fake_global_pnpm_store).unwrap();
        fs::write(global_pnpm_parent.join("package.json"), b"{}").unwrap();
        fs::write(fake_global_pnpm_store.join("store.bin"), vec![2_u8; 512]).unwrap();

        // Fake directory named `package.json` (not a regular file!) must NOT satisfy manifest check
        let dir_manifest_app = workspace.join("dir-manifest-app");
        let dir_manifest_nm = dir_manifest_app.join("node_modules");
        fs::create_dir_all(&dir_manifest_nm).unwrap();
        fs::create_dir_all(dir_manifest_app.join("package.json")).unwrap();
        fs::write(dir_manifest_nm.join("x.js"), vec![3_u8; 256]).unwrap();

        let global_stores = vec![fake_global_pnpm_store.clone()];
        let scan_roots = vec![workspace.to_string_lossy().into_owned()];

        let (artifacts, warnings) =
            discover_project_artifacts(&scan_roots, 0, &global_stores, SystemTime::now());
        assert!(warnings.is_empty(), "unexpected warnings: {warnings:?}");
        assert!(
            artifacts.is_empty(),
            "expected 0 discovered artifacts for unmarked/shared/global stores, found: {artifacts:?}"
        );

        let valid_roots = vec![fs::canonicalize(&workspace).unwrap()];

        // Every unmarked path must be rejected with ErrorCode::PathNotAllowed
        for unmarked in &unmarked_paths {
            let err = validate_artifact_for_clean(
                &unmarked.to_string_lossy(),
                &valid_roots,
                &global_stores,
            )
            .unwrap_err();
            assert_eq!(
                err.code,
                ErrorCode::PathNotAllowed,
                "expected PathNotAllowed for unmarked '{}'",
                unmarked.display()
            );
        }

        // Directory masquerading as package.json must be rejected
        assert_eq!(
            validate_artifact_for_clean(
                &dir_manifest_nm.to_string_lossy(),
                &valid_roots,
                &global_stores
            )
            .unwrap_err()
            .code,
            ErrorCode::PathNotAllowed
        );

        // Manifest-less shared .pnpm-store must be rejected
        let shared_err = validate_artifact_for_clean(
            &shared_pnpm_store.to_string_lossy(),
            &valid_roots,
            &global_stores,
        )
        .unwrap_err();
        assert_eq!(shared_err.code, ErrorCode::PathNotAllowed);

        // Global pnpm store must be rejected even with sibling package.json
        let global_err = validate_artifact_for_clean(
            &fake_global_pnpm_store.to_string_lossy(),
            &valid_roots,
            &global_stores,
        )
        .unwrap_err();
        assert_eq!(global_err.code, ErrorCode::PathNotAllowed);

        // NTFS junction masquerading as `node_modules` next to real `package.json` must be ignored & refused
        #[cfg(windows)]
        {
            let outside_target = dir.path().join("outside-keep");
            fs::create_dir_all(&outside_target).unwrap();
            fs::write(outside_target.join("keep.txt"), vec![7_u8; 256]).unwrap();

            let junc_app = workspace.join("junction-app");
            fs::create_dir_all(&junc_app).unwrap();
            fs::write(junc_app.join("package.json"), b"{}").unwrap();
            let junc_nm = junc_app.join("node_modules");
            let status = std::process::Command::new("cmd")
                .args([
                    "/C",
                    "mklink",
                    "/J",
                    &junc_nm.to_string_lossy(),
                    &outside_target.to_string_lossy(),
                ])
                .status()
                .unwrap();
            assert!(status.success(), "mklink /J must succeed");

            let (junc_artifacts, _) =
                discover_project_artifacts(&scan_roots, 0, &global_stores, SystemTime::now());
            assert!(
                junc_artifacts.is_empty(),
                "junction node_modules must never be discovered: {junc_artifacts:?}"
            );
            let junc_err =
                validate_artifact_for_clean(&junc_nm.to_string_lossy(), &valid_roots, &[])
                    .unwrap_err();
            assert_eq!(junc_err.code, ErrorCode::PathNotAllowed);

            let _ = fs::remove_dir(&junc_nm);
        }
    }

    #[test]
    fn supports_alternate_manifests_future_timestamps_and_revalidation_manifest_removal() {
        let dir = TempDir::new().unwrap();
        let workspace = dir.path().join("workspace");

        // venv + requirements.txt
        let py_req = workspace.join("py-req");
        let venv = py_req.join("venv");
        fs::create_dir_all(&venv).unwrap();
        fs::write(py_req.join("requirements.txt"), b"flask==3.0\n").unwrap();
        fs::write(venv.join("pyvenv.cfg"), vec![1_u8; 64]).unwrap();

        // bin + *.fsproj
        let fsharp = workspace.join("fsharp-app");
        let bin = fsharp.join("bin");
        fs::create_dir_all(&bin).unwrap();
        let fsproj = fsharp.join("App.fsproj");
        fs::write(&fsproj, b"<Project />").unwrap();
        fs::write(bin.join("App.dll"), vec![2_u8; 128]).unwrap();

        // Set mtime in the future relative to `now` -> days_since_modified clamps to 0
        let now = SystemTime::now();
        set_file_mtime(&fsproj, now + Duration::from_secs(7 * 86_400));

        // Missing scan root produces a calm warning without failing valid root
        let missing = dir.path().join("does-not-exist");
        let (artifacts, warnings) = discover_project_artifacts(
            &[
                workspace.to_string_lossy().into_owned(),
                missing.to_string_lossy().into_owned(),
            ],
            14,
            &[],
            now,
        );
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].contains("does-not-exist"));
        assert_eq!(artifacts.len(), 2);

        let fsharp_art = artifacts
            .iter()
            .find(|a| a.kind == ProjectArtifactKind::DotnetBuild)
            .unwrap();
        assert_eq!(fsharp_art.days_since_modified, 0);
        assert!(!fsharp_art.is_stale);

        let py_art = artifacts
            .iter()
            .find(|a| a.kind == ProjectArtifactKind::PythonVenv)
            .unwrap();
        assert_eq!(py_art.project_name, "py-req");

        // Validate, then delete manifest -> revalidate_artifact_for_clean MUST reject!
        let valid_roots = vec![workspace.clone()];
        let (matched_root, canon_bin, kind) =
            validate_artifact_for_clean(&fsharp_art.path, &valid_roots, &[]).unwrap();
        assert_eq!(kind, ProjectArtifactKind::DotnetBuild);

        fs::remove_file(&fsproj).unwrap();
        let reval_err =
            revalidate_artifact_for_clean(&matched_root, &canon_bin, kind, &[]).unwrap_err();
        assert_eq!(reval_err.code, ErrorCode::PathNotAllowed);
    }
}
