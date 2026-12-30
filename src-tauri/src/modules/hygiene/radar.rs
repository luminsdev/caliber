//! Strictly read-only Space Radar engine (Tool-Managed Stores + Zones 1–5).
//!
//! This module inspects disk usage across tool-managed stores and user-scoped zones
//! without ever deleting, moving, or mutating any filesystem entry or spawning external CLIs.

use std::collections::HashSet;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, SystemTime};

use crate::core::config::HygieneConfig;
use crate::core::platform::hygiene::{HygienePlatform, KnownCacheSpec, RadarEnvRoots};
use crate::core::platform::strip_verbatim_prefix;
use crate::modules::hygiene::cache::map_bounded_parallel;
use crate::modules::hygiene::path_guard::{
    is_unc_path, metadata_is_cloud_or_reparse, normalize_comparable,
    path_is_same_or_under_comparable, validate_allowlisted_root,
};
use crate::modules::hygiene::types::{RadarItemKind, SpaceRadarItem};

pub const MAX_RADAR_DEPTH: usize = 16;
pub const MAX_RADAR_ENTRIES_PER_ITEM: usize = 150_000;
pub const MAX_RADAR_CONTAINER_ENTRIES: usize = 300_000;
pub const MAX_RADAR_PART_B_ITEMS: usize = 30;
pub const LARGE_INSTALLER_THRESHOLD_BYTES: u64 = 100 * 1024 * 1024;

const DOCKER_WSL_MAX_DEPTH: usize = 4;
const DOWNLOADS_MAX_DEPTH: usize = 2;

pub(crate) const ZONE1_LOCAL_APPDATA_SKIP: &[&str] = &[
    "Programs",
    "Packages",
    "Microsoft",
    "Temp",
    "ElevatedDiagnostics",
    "PlaceholderTileLogoFolder",
    "ConnectedDevicesPlatform",
    "Comms",
    "Publishers",
];

pub(crate) const ZONE2_APPDATA_SKIP: &[&str] = &["Microsoft"];

const ZONE3_CONTAINER_DOTFILES: &[&str] = &[".config", ".cache", ".local"];

const ZONE4_INSTALLER_EXTENSIONS: &[&str] =
    &["exe", "msi", "msix", "iso", "img", "zip", "7z", "rar"];

#[derive(Debug, Clone, Copy)]
struct RadarLimits {
    folder_threshold_bytes: u64,
    installer_threshold_bytes: u64,
    max_entries_per_item: usize,
    max_container_entries: usize,
    now: SystemTime,
}

#[derive(Debug, Default)]
struct DirWalkResult {
    bytes: u64,
    file_count: u32,
    entries_visited: usize,
    truncated: bool,
}

enum RadarWorkItem {
    Directory {
        name: String,
        path: PathBuf,
        kind: RadarItemKind,
        reason: &'static str,
        days_since_modified: u32,
    },
    DotfileContainer {
        container_name: String,
        container_path: PathBuf,
        days_since_modified: u32,
    },
    DownloadsRoot {
        downloads_path: PathBuf,
    },
    SingleFile {
        name: String,
        path: PathBuf,
        file_attributes: u32,
        logical_len: u64,
        days_since_modified: u32,
    },
}

pub fn scan_space_radar(
    platform: &dyn HygienePlatform,
    config: &HygieneConfig,
    covered_specs: &[KnownCacheSpec],
) -> (Vec<SpaceRadarItem>, Vec<String>) {
    let folder_threshold_bytes = u64::from(config.radar_threshold_mb)
        .saturating_mul(1024)
        .saturating_mul(1024);
    let installer_threshold_bytes = folder_threshold_bytes.min(LARGE_INSTALLER_THRESHOLD_BYTES);

    scan_space_radar_with_limits(
        platform,
        config,
        covered_specs,
        RadarLimits {
            folder_threshold_bytes,
            installer_threshold_bytes,
            max_entries_per_item: MAX_RADAR_ENTRIES_PER_ITEM,
            max_container_entries: MAX_RADAR_CONTAINER_ENTRIES,
            now: SystemTime::now(),
        },
    )
}

fn normalized_for_metadata(path: &Path) -> PathBuf {
    if path.as_os_str().is_empty() {
        return PathBuf::new();
    }
    path.components().collect()
}

fn file_attributes_from_meta(meta: &fs::Metadata) -> u32 {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        meta.file_attributes()
    }
    #[cfg(not(windows))]
    {
        let _ = meta;
        0
    }
}

fn physical_len(platform: &dyn HygienePlatform, path: &Path, meta: &fs::Metadata) -> u64 {
    let attrs = file_attributes_from_meta(meta);
    platform.physical_file_size(path, attrs, meta.len())
}

fn days_since_modified_meta(meta: &fs::Metadata, now: SystemTime) -> u32 {
    let modified = meta.modified().unwrap_or(now);
    let elapsed = now.duration_since(modified).unwrap_or(Duration::ZERO);
    u32::try_from(elapsed.as_secs() / 86_400).unwrap_or(u32::MAX)
}

fn days_since_modified_path(path: &Path, now: SystemTime) -> u32 {
    fs::symlink_metadata(path)
        .map(|meta| days_since_modified_meta(&meta, now))
        .unwrap_or(0)
}

fn canonicalize_non_reparse_dir(path: &Path) -> Option<PathBuf> {
    let clean = normalized_for_metadata(path);
    if clean.as_os_str().is_empty() {
        return None;
    }
    let meta = fs::symlink_metadata(&clean).ok()?;
    if metadata_is_cloud_or_reparse(&meta) || !meta.is_dir() {
        return None;
    }
    let canon = fs::canonicalize(&clean).ok()?;
    if canon.is_dir() { Some(canon) } else { None }
}

fn has_extension_ci(path: &Path, allowed: &[&str]) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            allowed
                .iter()
                .any(|candidate| ext.eq_ignore_ascii_case(candidate))
        })
}

fn is_same_or_under_normalized(cand: &str, base: &str) -> bool {
    if base.is_empty() {
        return false;
    }
    if cand == base {
        return true;
    }
    if base.ends_with(':') || cand.len() <= base.len() || !cand.starts_with(base) {
        return false;
    }
    if base.ends_with(['\\', '/']) {
        return true;
    }
    cand.as_bytes()
        .get(base.len())
        .is_some_and(|&byte| byte == b'\\' || byte == b'/')
}

fn insert_excluded_path(excluded: &mut HashSet<String>, path: &Path) {
    let norm = normalize_comparable(path);
    if !norm.is_empty() {
        excluded.insert(norm);
    }

    let clean = normalized_for_metadata(path);
    if !clean.as_os_str().is_empty()
        && let Ok(meta) = fs::symlink_metadata(&clean)
        && !metadata_is_cloud_or_reparse(&meta)
        && let Ok(canon) = fs::canonicalize(&clean)
    {
        let canon_norm = normalize_comparable(&canon);
        if !canon_norm.is_empty() {
            excluded.insert(canon_norm);
        }
    }
}

fn build_excluded_paths(covered_specs: &[KnownCacheSpec], env: &RadarEnvRoots) -> HashSet<String> {
    let mut excluded = HashSet::new();

    // Strictly build from `spec.roots` — NEVER `spec.display_path` — so parent app folders
    // like `%APPDATA%\Code` remain visible for their non-cache sibling data.
    for spec in covered_specs {
        for root in &spec.roots {
            insert_excluded_path(&mut excluded, root);
        }
    }

    for part_a_root in env.tool_managed_roots() {
        insert_excluded_path(&mut excluded, part_a_root);
    }

    excluded
}

fn is_excluded_exact(excluded: &HashSet<String>, path: &Path) -> bool {
    let norm = normalize_comparable(path);
    !norm.is_empty() && excluded.contains(&norm)
}

fn is_excluded_or_under(excluded: &HashSet<String>, path: &Path) -> bool {
    let norm = normalize_comparable(path);
    !norm.is_empty()
        && (excluded.contains(&norm)
            || excluded
                .iter()
                .any(|base| is_same_or_under_normalized(&norm, base)))
}

fn classify_dotfile_kind(name: &str) -> RadarItemKind {
    let lower = name.to_ascii_lowercase();
    if lower.contains("backup")
        || lower.contains(".bak")
        || lower.contains(".old")
        || lower.contains("-old")
    {
        RadarItemKind::BackupFolder
    } else {
        RadarItemKind::DotfileData
    }
}

fn dotfile_reason(kind: RadarItemKind) -> &'static str {
    match kind {
        RadarItemKind::BackupFolder => {
            "Large backup or archived configuration folder under user profile."
        }
        _ => "Large user profile configuration or tool data folder.",
    }
}

#[derive(Debug, Clone, Copy)]
struct WalkOptions<'a> {
    max_depth: usize,
    entry_budget: usize,
    excluded: Option<&'a HashSet<String>>,
    vhdx_only: bool,
}

fn walk_dir_bounded(
    platform: &dyn HygienePlatform,
    dir: &Path,
    depth: usize,
    opts: WalkOptions<'_>,
    result: &mut DirWalkResult,
) {
    if depth > opts.max_depth || result.truncated {
        return;
    }

    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };

    for entry in entries.flatten() {
        if result.entries_visited >= opts.entry_budget {
            result.truncated = true;
            return;
        }
        result.entries_visited = result.entries_visited.saturating_add(1);

        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if metadata_is_cloud_or_reparse(&meta) {
            continue;
        }

        let path = entry.path();
        if let Some(excl) = opts.excluded
            && is_excluded_exact(excl, &path)
        {
            continue;
        }

        if meta.is_dir() {
            if depth < opts.max_depth {
                walk_dir_bounded(platform, &path, depth + 1, opts, result);
                if result.truncated {
                    return;
                }
            }
        } else if meta.is_file() {
            if opts.vhdx_only && !has_extension_ci(&path, &["vhdx"]) {
                continue;
            }
            let size = physical_len(platform, &path, &meta);
            result.bytes = result.bytes.saturating_add(size);
            result.file_count = result.file_count.saturating_add(1);
        }
    }
}

struct LinkedStore<'a> {
    id: &'static str,
    name: &'static str,
    roots: [Option<&'a Path>; 2],
    reason: &'static str,
    command: &'static str,
}

fn scan_part_a_tool_managed(
    platform: &dyn HygienePlatform,
    env: &RadarEnvRoots,
    limits: RadarLimits,
) -> Vec<SpaceRadarItem> {
    let mut part_a = Vec::new();

    // 1. Package stores hard-linked into projects. pnpm uses the first root that exists.
    let linked_stores = [
        LinkedStore {
            id: "tool:pnpm_store",
            name: "pnpm Global Store",
            roots: [
                env.pnpm_store.as_deref(),
                env.local_pnpm_store_fallback.as_deref(),
            ],
            reason: "Shared via hard links. Prune unused packages with pnpm instead of deleting the folder directly.",
            command: "pnpm store prune",
        },
        LinkedStore {
            id: "tool:uv_cache",
            name: "uv Package Cache",
            roots: [env.uv_cache.as_deref(), None],
            reason: "Shared via hard links with Python environments. Prune unused entries with uv instead of deleting the folder directly.",
            command: "uv cache prune",
        },
        LinkedStore {
            id: "tool:bun_cache",
            name: "Bun Install Cache",
            roots: [env.bun_cache.as_deref(), None],
            reason: "Shared via hard links with node_modules. Run this command in a project folder to clear the whole cache. Projects that use Bun's global store then need bun install again.",
            command: "bun pm cache rm",
        },
    ];
    for store in linked_stores {
        let Some(canon_store) = store
            .roots
            .into_iter()
            .flatten()
            .find_map(canonicalize_non_reparse_dir)
        else {
            continue;
        };
        let mut walk = DirWalkResult::default();
        walk_dir_bounded(
            platform,
            &canon_store,
            0,
            WalkOptions {
                max_depth: MAX_RADAR_DEPTH,
                entry_budget: limits.max_entries_per_item,
                excluded: None,
                vhdx_only: false,
            },
            &mut walk,
        );
        if walk.bytes > 0 {
            part_a.push(SpaceRadarItem {
                id: store.id.to_string(),
                name: store.name.to_string(),
                path: strip_verbatim_prefix(&canon_store),
                bytes: walk.bytes as f64,
                file_count: walk.file_count,
                kind: RadarItemKind::ToolManaged,
                reason: store.reason.to_string(),
                recommended_command: Some(store.command.to_string()),
                days_since_modified: days_since_modified_path(&canon_store, limits.now),
                truncated: walk.truncated,
            });
        }
    }

    // 2. Docker Desktop WSL Virtual Disks (bounded depth 4, summing `.vhdx` physical sizes).
    if let Some(canon_docker) = env
        .docker_wsl
        .as_deref()
        .and_then(canonicalize_non_reparse_dir)
    {
        let mut walk = DirWalkResult::default();
        walk_dir_bounded(
            platform,
            &canon_docker,
            0,
            WalkOptions {
                max_depth: DOCKER_WSL_MAX_DEPTH,
                entry_budget: limits.max_entries_per_item,
                excluded: None,
                vhdx_only: true,
            },
            &mut walk,
        );
        if walk.bytes > 0 {
            part_a.push(SpaceRadarItem {
                id: "tool:docker_wsl".to_string(),
                name: "Docker Desktop WSL Disk".to_string(),
                path: strip_verbatim_prefix(&canon_docker),
                bytes: walk.bytes as f64,
                file_count: walk.file_count,
                kind: RadarItemKind::ToolManaged,
                reason:
                    "Docker Desktop WSL virtual disk. Compact or prune safely through Docker CLI."
                        .to_string(),
                recommended_command: Some("docker system prune".to_string()),
                days_since_modified: days_since_modified_path(&canon_docker, limits.now),
                truncated: walk.truncated,
            });
        }
    }

    // 3. WSL Distribution Disks (shallow `<packages_dir>\<pkg>\LocalState\*.vhdx` ONLY).
    if let Some(canon_packages) = env
        .packages_dir
        .as_deref()
        .and_then(canonicalize_non_reparse_dir)
        && let Ok(pkg_entries) = fs::read_dir(&canon_packages)
    {
        for pkg_entry in pkg_entries.flatten() {
            let Ok(pkg_meta) = pkg_entry.metadata() else {
                continue;
            };
            if metadata_is_cloud_or_reparse(&pkg_meta) || !pkg_meta.is_dir() {
                continue;
            }
            let pkg_name = pkg_entry.file_name().to_string_lossy().into_owned();
            let local_state = pkg_entry.path().join("LocalState");
            let Ok(ls_meta) = fs::symlink_metadata(&local_state) else {
                continue;
            };
            if metadata_is_cloud_or_reparse(&ls_meta) || !ls_meta.is_dir() {
                continue;
            }
            let Ok(ls_entries) = fs::read_dir(&local_state) else {
                continue;
            };
            for file_entry in ls_entries.flatten() {
                let Ok(file_meta) = file_entry.metadata() else {
                    continue;
                };
                if metadata_is_cloud_or_reparse(&file_meta) || !file_meta.is_file() {
                    continue;
                }
                let vhdx_path = file_entry.path();
                if !has_extension_ci(&vhdx_path, &["vhdx"]) {
                    continue;
                }
                let physical_size = physical_len(platform, &vhdx_path, &file_meta);
                if physical_size > 0 {
                    part_a.push(SpaceRadarItem {
                        id: format!("wsl:{}", normalize_comparable(&vhdx_path)),
                        name: format!("WSL Disk ({pkg_name})"),
                        path: strip_verbatim_prefix(&vhdx_path),
                        bytes: physical_size as f64,
                        file_count: 1,
                        kind: RadarItemKind::VirtualDisk,
                        reason: "WSL Linux virtual disk image. Manage or compact via WSL tools."
                            .to_string(),
                        recommended_command: Some("wsl --shutdown".to_string()),
                        days_since_modified: days_since_modified_meta(&file_meta, limits.now),
                        truncated: false,
                    });
                }
            }
        }
    }

    part_a.sort_by(|a, b| b.bytes.total_cmp(&a.bytes).then_with(|| a.id.cmp(&b.id)));

    part_a
}

fn push_with_canonical(list: &mut Vec<PathBuf>, path: PathBuf) {
    let clean = normalized_for_metadata(&path);
    if !clean.as_os_str().is_empty()
        && let Ok(meta) = fs::symlink_metadata(&clean)
        && !metadata_is_cloud_or_reparse(&meta)
        && let Ok(canon) = fs::canonicalize(&clean)
    {
        list.push(canon);
    }
    list.push(path);
}

fn build_personal_denylists(env: &RadarEnvRoots) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let mut subtree_denied = Vec::new();
    for od in &env.onedrive_roots {
        push_with_canonical(&mut subtree_denied, od.clone());
    }
    if let Some(ref profile) = env.user_profile {
        for media_folder in ["Pictures", "Videos", "Music"] {
            push_with_canonical(&mut subtree_denied, profile.join(media_folder));
        }
    }

    let mut exact_denied = Vec::new();
    if let Some(ref profile) = env.user_profile {
        push_with_canonical(&mut exact_denied, profile.clone());
        for personal_root in ["Documents", "Desktop", "AppData"] {
            push_with_canonical(&mut exact_denied, profile.join(personal_root));
        }
    }

    (subtree_denied, exact_denied)
}

fn matches_personal_denylist(
    candidate: &Path,
    subtree_denied: &[PathBuf],
    exact_denied: &[PathBuf],
) -> bool {
    let cand_norm = normalize_comparable(candidate);
    if cand_norm.is_empty() {
        return true;
    }

    if subtree_denied
        .iter()
        .any(|denied| path_is_same_or_under_comparable(candidate, denied))
    {
        return true;
    }

    exact_denied.iter().any(|denied| {
        let denied_norm = normalize_comparable(denied);
        !denied_norm.is_empty() && cand_norm == denied_norm
    })
}

fn is_under_dotfile_in_profile(candidate: &Path, canon_profile: &Path) -> bool {
    if !path_is_same_or_under_comparable(candidate, canon_profile) {
        return false;
    }
    let cand_norm = normalize_comparable(candidate);
    let profile_norm = normalize_comparable(canon_profile);
    if cand_norm == profile_norm {
        return false;
    }

    let suffix = cand_norm
        .strip_prefix(&profile_norm)
        .unwrap_or("")
        .trim_start_matches(['\\', '/']);
    let first_segment = suffix.split(['\\', '/']).next().unwrap_or("");
    first_segment.starts_with('.')
}

fn is_covered_by_zones_1_to_4(
    canon_candidate: &Path,
    canon_local: Option<&Path>,
    canon_appdata: Option<&Path>,
    canon_profile: Option<&Path>,
    canon_downloads: Option<&Path>,
) -> bool {
    if let Some(local) = canon_local
        && path_is_same_or_under_comparable(canon_candidate, local)
    {
        return true;
    }
    if let Some(appdata) = canon_appdata
        && path_is_same_or_under_comparable(canon_candidate, appdata)
    {
        return true;
    }
    if let Some(downloads) = canon_downloads
        && path_is_same_or_under_comparable(canon_candidate, downloads)
    {
        return true;
    }
    if let Some(profile) = canon_profile
        && is_under_dotfile_in_profile(canon_candidate, profile)
    {
        return true;
    }
    false
}

fn has_parent_traversal(path: &Path) -> bool {
    path.components()
        .any(|component| matches!(component, Component::ParentDir))
}

fn collect_part_b_work_items(
    config: &HygieneConfig,
    env: &RadarEnvRoots,
    excluded: &HashSet<String>,
    now: SystemTime,
    warnings: &mut Vec<String>,
) -> Vec<RadarWorkItem> {
    let mut work_items = Vec::new();

    // Canonicalize Zone 1–4 roots ONCE before walking so 8.3 short paths match `excluded_paths`.
    let canon_local = env
        .local_appdata
        .as_deref()
        .and_then(canonicalize_non_reparse_dir);
    let canon_appdata = env
        .appdata
        .as_deref()
        .and_then(canonicalize_non_reparse_dir);
    let canon_profile = env
        .user_profile
        .as_deref()
        .and_then(canonicalize_non_reparse_dir);
    let canon_downloads = env
        .downloads
        .as_deref()
        .and_then(canonicalize_non_reparse_dir);

    // Zone 1: %LOCALAPPDATA% immediate non-reparse child directories.
    if let Some(ref local_dir) = canon_local
        && let Ok(entries) = fs::read_dir(local_dir)
    {
        for entry in entries.flatten() {
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if metadata_is_cloud_or_reparse(&meta) || !meta.is_dir() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if ZONE1_LOCAL_APPDATA_SKIP
                .iter()
                .any(|skip| name.eq_ignore_ascii_case(skip))
            {
                continue;
            }
            let child_path = entry.path();
            if is_excluded_or_under(excluded, &child_path) {
                continue;
            }
            work_items.push(RadarWorkItem::Directory {
                name,
                path: child_path,
                kind: RadarItemKind::AppData,
                reason: "Large application data folder under Local AppData.",
                days_since_modified: days_since_modified_meta(&meta, now),
            });
        }
    }

    // Zone 2: %APPDATA% immediate non-reparse child directories.
    if let Some(ref appdata_dir) = canon_appdata
        && let Ok(entries) = fs::read_dir(appdata_dir)
    {
        for entry in entries.flatten() {
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if metadata_is_cloud_or_reparse(&meta) || !meta.is_dir() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if ZONE2_APPDATA_SKIP
                .iter()
                .any(|skip| name.eq_ignore_ascii_case(skip))
            {
                continue;
            }
            let child_path = entry.path();
            if is_excluded_or_under(excluded, &child_path) {
                continue;
            }
            work_items.push(RadarWorkItem::Directory {
                name,
                path: child_path,
                kind: RadarItemKind::AppData,
                reason: "Large application data folder under Roaming AppData.",
                days_since_modified: days_since_modified_meta(&meta, now),
            });
        }
    }

    // Zone 3: %USERPROFILE%\.* dotfiles (with 1-level drill-down for `.config`, `.cache`, `.local`).
    if let Some(ref profile_dir) = canon_profile
        && let Ok(entries) = fs::read_dir(profile_dir)
    {
        for entry in entries.flatten() {
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if metadata_is_cloud_or_reparse(&meta) || !meta.is_dir() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if !name.starts_with('.') {
                continue;
            }
            let child_path = entry.path();
            if is_excluded_or_under(excluded, &child_path) {
                continue;
            }
            let days_since_modified = days_since_modified_meta(&meta, now);
            if ZONE3_CONTAINER_DOTFILES
                .iter()
                .any(|container| name.eq_ignore_ascii_case(container))
            {
                work_items.push(RadarWorkItem::DotfileContainer {
                    container_name: name,
                    container_path: child_path,
                    days_since_modified,
                });
            } else {
                let kind = classify_dotfile_kind(&name);
                work_items.push(RadarWorkItem::Directory {
                    name,
                    path: child_path,
                    kind,
                    reason: dotfile_reason(kind),
                    days_since_modified,
                });
            }
        }
    }

    // Zone 4: Downloads large installers and archives (shallow depth <= 2).
    if let Some(ref downloads_dir) = canon_downloads
        && !is_excluded_or_under(excluded, downloads_dir)
    {
        work_items.push(RadarWorkItem::DownloadsRoot {
            downloads_path: downloads_dir.clone(),
        });
    }

    // Zone 5: User-configured `config.radar_extra_roots`.
    let (subtree_denied, exact_denied) = build_personal_denylists(env);
    let mut validated_extra_roots: Vec<PathBuf> = Vec::new();

    for raw_root in &config.radar_extra_roots {
        let trimmed = raw_root.trim();
        if trimmed.is_empty() {
            continue;
        }
        let raw_path = Path::new(trimmed);

        if is_unc_path(raw_path) || has_parent_traversal(raw_path) {
            warnings.push(format!(
                "Skipped Space Radar root '{trimmed}': network and parent-traversal paths are not allowed."
            ));
            continue;
        }

        if matches_personal_denylist(raw_path, &subtree_denied, &exact_denied) {
            warnings.push(format!(
                "Skipped Space Radar root '{trimmed}': personal media, Documents, Desktop, and OneDrive folders are excluded."
            ));
            continue;
        }

        let clean_raw = normalized_for_metadata(raw_path);
        if let Ok(meta) = fs::symlink_metadata(&clean_raw)
            && metadata_is_cloud_or_reparse(&meta)
        {
            warnings.push(format!(
                "Skipped Space Radar root '{trimmed}': symlinks, junctions, and cloud placeholders are not allowed."
            ));
            continue;
        }

        let canon_root = match validate_allowlisted_root(raw_path) {
            Ok(canon) => canon,
            Err(err) => {
                warnings.push(format!(
                    "Skipped Space Radar root '{trimmed}': {}",
                    err.message
                ));
                continue;
            }
        };

        if is_unc_path(&canon_root) {
            warnings.push(format!(
                "Skipped Space Radar root '{trimmed}': resolved path is a network or device path."
            ));
            continue;
        }

        if matches_personal_denylist(&canon_root, &subtree_denied, &exact_denied) {
            warnings.push(format!(
                "Skipped Space Radar root '{trimmed}': personal media, Documents, Desktop, and OneDrive folders are excluded."
            ));
            continue;
        }

        if is_covered_by_zones_1_to_4(
            &canon_root,
            canon_local.as_deref(),
            canon_appdata.as_deref(),
            canon_profile.as_deref(),
            canon_downloads.as_deref(),
        ) || is_excluded_or_under(excluded, &canon_root)
        {
            continue;
        }

        validated_extra_roots.push(canon_root);
    }

    // Prune redundant nested validated extra roots (shorter parent roots win).
    validated_extra_roots.sort_by(|a, b| {
        let na = normalize_comparable(a);
        let nb = normalize_comparable(b);
        na.len().cmp(&nb.len()).then_with(|| na.cmp(&nb))
    });
    let mut surviving_extra_roots: Vec<PathBuf> = Vec::new();
    for root in validated_extra_roots {
        if surviving_extra_roots
            .iter()
            .any(|existing| path_is_same_or_under_comparable(&root, existing))
        {
            continue;
        }
        surviving_extra_roots.push(root);
    }

    for extra_root in surviving_extra_roots {
        let Ok(entries) = fs::read_dir(&extra_root) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if metadata_is_cloud_or_reparse(&meta) {
                continue;
            }
            let child_path = entry.path();
            if is_excluded_or_under(excluded, &child_path) {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            let days_since_modified = days_since_modified_meta(&meta, now);
            if meta.is_dir() {
                work_items.push(RadarWorkItem::Directory {
                    name,
                    path: child_path,
                    kind: RadarItemKind::CustomRootItem,
                    reason: "Large folder inside a user-configured Space Radar root.",
                    days_since_modified,
                });
            } else if meta.is_file() {
                work_items.push(RadarWorkItem::SingleFile {
                    name,
                    path: child_path,
                    file_attributes: file_attributes_from_meta(&meta),
                    logical_len: meta.len(),
                    days_since_modified,
                });
            }
        }
    }

    work_items
}

fn evaluate_dotfile_container(
    platform: &dyn HygienePlatform,
    container_name: &str,
    container_path: &Path,
    container_days_since_modified: u32,
    excluded: &HashSet<String>,
    limits: RadarLimits,
) -> Vec<SpaceRadarItem> {
    let Ok(read_dir) = fs::read_dir(container_path) else {
        return Vec::new();
    };

    let mut entries: Vec<(String, fs::DirEntry)> = read_dir
        .flatten()
        .map(|entry| {
            let key = entry.file_name().to_string_lossy().to_ascii_lowercase();
            (key, entry)
        })
        .collect();
    entries.sort_by(|a, b| a.0.cmp(&b.0));

    let mut emitted = Vec::new();
    let mut container_remaining = limits.max_container_entries;
    let mut residual_bytes: u64 = 0;
    let mut residual_files: u32 = 0;
    let mut residual_truncated = false;

    for (_, entry) in entries {
        if container_remaining == 0 {
            residual_truncated = true;
            break;
        }

        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if metadata_is_cloud_or_reparse(&meta) {
            continue;
        }

        let child_path = entry.path();
        if is_excluded_exact(excluded, &child_path) {
            continue;
        }

        container_remaining = container_remaining.saturating_sub(1);

        if meta.is_file() {
            let size = physical_len(platform, &child_path, &meta);
            residual_bytes = residual_bytes.saturating_add(size);
            residual_files = residual_files.saturating_add(1);
        } else if meta.is_dir() {
            let child_budget = limits.max_entries_per_item.min(container_remaining);
            let mut walk = DirWalkResult::default();
            walk_dir_bounded(
                platform,
                &child_path,
                0,
                WalkOptions {
                    max_depth: MAX_RADAR_DEPTH,
                    entry_budget: child_budget,
                    excluded: Some(excluded),
                    vhdx_only: false,
                },
                &mut walk,
            );
            container_remaining = container_remaining.saturating_sub(walk.entries_visited);

            if walk.bytes >= limits.folder_threshold_bytes {
                let child_name = entry.file_name().to_string_lossy().into_owned();
                let kind = classify_dotfile_kind(&child_name);
                emitted.push(SpaceRadarItem {
                    id: format!("radar:{}", normalize_comparable(&child_path)),
                    name: format!("{container_name}/{child_name}"),
                    path: strip_verbatim_prefix(&child_path),
                    bytes: walk.bytes as f64,
                    file_count: walk.file_count,
                    kind,
                    reason: dotfile_reason(kind).to_string(),
                    recommended_command: None,
                    days_since_modified: days_since_modified_meta(&meta, limits.now),
                    truncated: walk.truncated,
                });
            } else {
                residual_bytes = residual_bytes.saturating_add(walk.bytes);
                residual_files = residual_files.saturating_add(walk.file_count);
                residual_truncated |= walk.truncated;
            }
        }
    }

    if residual_bytes >= limits.folder_threshold_bytes {
        emitted.push(SpaceRadarItem {
            id: format!("radar:other:{}", normalize_comparable(container_path)),
            name: format!("{container_name} (other)"),
            path: strip_verbatim_prefix(container_path),
            bytes: residual_bytes as f64,
            file_count: residual_files,
            kind: RadarItemKind::DotfileData,
            reason: "Combined remaining files and smaller subfolders under this user configuration directory.".to_string(),
            recommended_command: None,
            days_since_modified: container_days_since_modified,
            truncated: residual_truncated,
        });
    }

    emitted
}

fn walk_downloads_bounded(
    platform: &dyn HygienePlatform,
    dir: &Path,
    depth: usize,
    excluded: &HashSet<String>,
    limits: RadarLimits,
    entries_visited: &mut usize,
    out: &mut Vec<SpaceRadarItem>,
) {
    if depth > DOWNLOADS_MAX_DEPTH || *entries_visited >= limits.max_entries_per_item {
        return;
    }

    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };

    for entry in entries.flatten() {
        if *entries_visited >= limits.max_entries_per_item {
            return;
        }
        *entries_visited = entries_visited.saturating_add(1);

        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if metadata_is_cloud_or_reparse(&meta) {
            continue;
        }

        let path = entry.path();
        if is_excluded_exact(excluded, &path) {
            continue;
        }

        if meta.is_dir() {
            if depth < DOWNLOADS_MAX_DEPTH {
                walk_downloads_bounded(
                    platform,
                    &path,
                    depth + 1,
                    excluded,
                    limits,
                    entries_visited,
                    out,
                );
            }
        } else if meta.is_file() && has_extension_ci(&path, ZONE4_INSTALLER_EXTENSIONS) {
            let size = physical_len(platform, &path, &meta);
            if size >= limits.installer_threshold_bytes {
                out.push(SpaceRadarItem {
                    id: format!("radar:{}", normalize_comparable(&path)),
                    name: entry.file_name().to_string_lossy().into_owned(),
                    path: strip_verbatim_prefix(&path),
                    bytes: size as f64,
                    file_count: 1,
                    kind: RadarItemKind::LargeInstaller,
                    reason: "Large installer or archive in Downloads.".to_string(),
                    recommended_command: None,
                    days_since_modified: days_since_modified_meta(&meta, limits.now),
                    truncated: false,
                });
            }
        }
    }
}

fn evaluate_work_item(
    platform: &dyn HygienePlatform,
    work: &RadarWorkItem,
    excluded: &HashSet<String>,
    limits: RadarLimits,
) -> Vec<SpaceRadarItem> {
    match work {
        RadarWorkItem::Directory {
            name,
            path,
            kind,
            reason,
            days_since_modified,
        } => {
            let mut walk = DirWalkResult::default();
            walk_dir_bounded(
                platform,
                path,
                0,
                WalkOptions {
                    max_depth: MAX_RADAR_DEPTH,
                    entry_budget: limits.max_entries_per_item,
                    excluded: Some(excluded),
                    vhdx_only: false,
                },
                &mut walk,
            );
            if walk.bytes >= limits.folder_threshold_bytes {
                vec![SpaceRadarItem {
                    id: format!("radar:{}", normalize_comparable(path)),
                    name: name.clone(),
                    path: strip_verbatim_prefix(path),
                    bytes: walk.bytes as f64,
                    file_count: walk.file_count,
                    kind: *kind,
                    reason: (*reason).to_string(),
                    recommended_command: None,
                    days_since_modified: *days_since_modified,
                    truncated: walk.truncated,
                }]
            } else {
                Vec::new()
            }
        }
        RadarWorkItem::DotfileContainer {
            container_name,
            container_path,
            days_since_modified,
        } => evaluate_dotfile_container(
            platform,
            container_name,
            container_path,
            *days_since_modified,
            excluded,
            limits,
        ),
        RadarWorkItem::DownloadsRoot { downloads_path } => {
            let mut items = Vec::new();
            let mut entries_visited = 0;
            walk_downloads_bounded(
                platform,
                downloads_path,
                0,
                excluded,
                limits,
                &mut entries_visited,
                &mut items,
            );
            items
        }
        RadarWorkItem::SingleFile {
            name,
            path,
            file_attributes,
            logical_len,
            days_since_modified,
        } => {
            let size = platform.physical_file_size(path, *file_attributes, *logical_len);
            if size >= limits.folder_threshold_bytes {
                vec![SpaceRadarItem {
                    id: format!("radar:{}", normalize_comparable(path)),
                    name: name.clone(),
                    path: strip_verbatim_prefix(path),
                    bytes: size as f64,
                    file_count: 1,
                    kind: RadarItemKind::CustomRootItem,
                    reason: "Large file inside a user-configured Space Radar root.".to_string(),
                    recommended_command: None,
                    days_since_modified: *days_since_modified,
                    truncated: false,
                }]
            } else {
                Vec::new()
            }
        }
    }
}

fn scan_space_radar_with_limits(
    platform: &dyn HygienePlatform,
    config: &HygieneConfig,
    covered_specs: &[KnownCacheSpec],
    limits: RadarLimits,
) -> (Vec<SpaceRadarItem>, Vec<String>) {
    let env = platform.resolve_radar_env_roots();
    let excluded_paths = build_excluded_paths(covered_specs, &env);
    let mut warnings = Vec::new();

    // Part A: Tool-Managed Stores (exempt from threshold and top-30 Part B cap).
    let part_a = scan_part_a_tool_managed(platform, &env, limits);

    // Part B: Collect all candidate work items across Zones 1–5 first, then evaluate in a
    // SINGLE bounded parallel pool (zero nested thread pools).
    let work_items =
        collect_part_b_work_items(config, &env, &excluded_paths, limits.now, &mut warnings);
    let evaluated = map_bounded_parallel(&work_items, |work| {
        evaluate_work_item(platform, work, &excluded_paths, limits)
    });

    let mut part_b: Vec<SpaceRadarItem> = evaluated.into_iter().flatten().collect();
    part_b.sort_by(|a, b| {
        b.bytes
            .total_cmp(&a.bytes)
            .then_with(|| a.path.cmp(&b.path))
            .then_with(|| a.id.cmp(&b.id))
    });

    // Deduplicate Part B by normalized path while keeping `<container> (other)` distinct.
    let mut seen_part_b: HashSet<(bool, String)> = HashSet::new();
    part_b.retain(|item| {
        let is_other = item.id.starts_with("radar:other:");
        let key = normalize_comparable(Path::new(&item.path));
        !key.is_empty() && seen_part_b.insert((is_other, key))
    });

    part_b.truncate(MAX_RADAR_PART_B_ITEMS);

    let combined = part_a.into_iter().chain(part_b).collect();
    (combined, warnings)
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::fs;
    use std::path::{Path, PathBuf};

    use tempfile::TempDir;

    use crate::core::error::AppError;
    use crate::core::platform::hygiene::{
        DeleteStatus, RadarEnvRoots, RawRegistryStartupEntry, StartupFolders,
    };
    use crate::modules::hygiene::types::{CacheCategory, CacheSafetyTier, RadarItemKind};

    use super::*;

    struct MockRadarPlatform {
        env_roots: RadarEnvRoots,
        physical_size_overrides: HashMap<String, u64>,
    }

    impl MockRadarPlatform {
        fn new(env_roots: RadarEnvRoots) -> Self {
            Self {
                env_roots,
                physical_size_overrides: HashMap::new(),
            }
        }

        fn with_physical_override(mut self, file_name_lower: &str, bytes: u64) -> Self {
            self.physical_size_overrides
                .insert(file_name_lower.to_ascii_lowercase(), bytes);
            self
        }
    }

    impl HygienePlatform for MockRadarPlatform {
        fn resolve_known_cache_targets(&self, _temp_min_age_hours: u32) -> Vec<KnownCacheSpec> {
            Vec::new()
        }

        fn delete_to_recycle_bin(&self, _path: &Path) -> DeleteStatus {
            DeleteStatus::Failed("Space Radar must never delete".to_string())
        }

        fn delete_batch_to_recycle_bin(&self, paths: &[PathBuf]) -> Vec<DeleteStatus> {
            vec![DeleteStatus::Failed("Space Radar must never delete".to_string()); paths.len()]
        }

        fn delete_permanently(&self, _path: &Path) -> DeleteStatus {
            DeleteStatus::Failed("Space Radar must never delete".to_string())
        }

        fn list_registry_run_entries(&self) -> Result<Vec<RawRegistryStartupEntry>, AppError> {
            Ok(Vec::new())
        }

        fn set_hkcu_run_value(
            &self,
            _name: &str,
            _command: &str,
            _expand_env: bool,
        ) -> Result<(), AppError> {
            Ok(())
        }

        fn delete_hkcu_run_value(&self, _name: &str) -> Result<(), AppError> {
            Ok(())
        }

        fn startup_folders(&self) -> StartupFolders {
            StartupFolders {
                user_folder: None,
                common_folder: None,
            }
        }

        fn physical_file_size(&self, path: &Path, _file_attributes: u32, logical_len: u64) -> u64 {
            if let Some(name) = path.file_name().and_then(|n| n.to_str())
                && let Some(&override_bytes) =
                    self.physical_size_overrides.get(&name.to_ascii_lowercase())
            {
                return override_bytes;
            }
            logical_len
        }

        fn resolve_radar_env_roots(&self) -> RadarEnvRoots {
            self.env_roots.clone()
        }
    }

    fn write_bytes(path: &Path, len: usize) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, vec![0xAB_u8; len]).unwrap();
    }

    fn make_spec(id: &str, display_path: PathBuf, roots: Vec<PathBuf>) -> KnownCacheSpec {
        KnownCacheSpec {
            id: id.to_string(),
            name: id.to_string(),
            description: "test".to_string(),
            impact: "test".to_string(),
            tier: CacheSafetyTier::Safe,
            category: CacheCategory::Developer,
            display_path,
            roots,
            min_age_hours: None,
        }
    }

    #[test]
    fn tool_managed_stores_are_exempt_from_threshold_and_top_30_cap() {
        let dir = TempDir::new().unwrap();
        let local_appdata = dir.path().join("local");
        let pnpm_store = dir.path().join("pnpm-global-store");
        let docker_wsl = local_appdata.join("Docker").join("wsl");
        let packages_dir = local_appdata.join("Packages");

        // All 3 Part A stores are well below the 2048-byte folder threshold.
        write_bytes(&pnpm_store.join("v3").join("pkg.bin"), 128);
        write_bytes(&docker_wsl.join("data").join("docker_ext4.vhdx"), 512);
        write_bytes(&docker_wsl.join("data").join("ignore_me.txt"), 9_000);
        write_bytes(
            &packages_dir
                .join("Ubuntu")
                .join("LocalState")
                .join("ubuntu_ext4.vhdx"),
            300,
        );

        // Create 35 heavy Part B folders under LocalAppData (exceeds MAX_RADAR_PART_B_ITEMS = 30).
        for idx in 0..35_usize {
            write_bytes(
                &local_appdata
                    .join(format!("HeavyApp{idx:02}"))
                    .join("blob.bin"),
                2_048 + idx * 64,
            );
        }

        let platform = MockRadarPlatform::new(RadarEnvRoots {
            local_appdata: Some(local_appdata),
            pnpm_store: Some(pnpm_store),
            docker_wsl: Some(docker_wsl),
            packages_dir: Some(packages_dir),
            ..RadarEnvRoots::default()
        })
        .with_physical_override("docker_ext4.vhdx", 200);

        let (items, warnings) = scan_space_radar_with_limits(
            &platform,
            &HygieneConfig::default(),
            &[],
            RadarLimits {
                folder_threshold_bytes: 2_048,
                installer_threshold_bytes: 2_048,
                max_entries_per_item: MAX_RADAR_ENTRIES_PER_ITEM,
                max_container_entries: MAX_RADAR_CONTAINER_ENTRIES,
                now: SystemTime::now(),
            },
        );

        assert!(warnings.is_empty(), "unexpected warnings: {warnings:?}");
        assert_eq!(items.len(), 3 + MAX_RADAR_PART_B_ITEMS);

        // Part A comes first, sorted descending by bytes: WSL (300) > Docker (200) > pnpm (128).
        assert_eq!(items[0].name, "WSL Disk (Ubuntu)");
        assert_eq!(items[0].kind, RadarItemKind::VirtualDisk);
        assert_eq!(items[0].bytes, 300.0);
        assert_eq!(items[0].file_count, 1);
        assert_eq!(
            items[0].recommended_command.as_deref(),
            Some("wsl --shutdown")
        );

        assert_eq!(items[1].id, "tool:docker_wsl");
        assert_eq!(items[1].name, "Docker Desktop WSL Disk");
        assert_eq!(items[1].kind, RadarItemKind::ToolManaged);
        assert_eq!(items[1].bytes, 200.0);
        assert_eq!(items[1].file_count, 1);
        assert_eq!(
            items[1].recommended_command.as_deref(),
            Some("docker system prune")
        );

        assert_eq!(items[2].id, "tool:pnpm_store");
        assert_eq!(items[2].name, "pnpm Global Store");
        assert_eq!(items[2].kind, RadarItemKind::ToolManaged);
        assert_eq!(items[2].bytes, 128.0);
        assert_eq!(
            items[2].recommended_command.as_deref(),
            Some("pnpm store prune")
        );

        // Part B is capped at 30 and sorted descending (HeavyApp34 down to HeavyApp05).
        assert_eq!(items[3].name, "HeavyApp34");
        assert_eq!(items[32].name, "HeavyApp05");
        assert!(items[3..].iter().all(|i| i.kind == RadarItemKind::AppData));
    }

    #[test]
    fn uv_and_bun_caches_are_tool_managed_and_not_counted_again_in_parent_folders() {
        let dir = TempDir::new().unwrap();
        let local_appdata = dir.path().join("local");
        let user_profile = dir.path().join("profile");
        let uv_cache = local_appdata.join("uv").join("cache");
        let bun_cache = user_profile.join(".bun").join("install").join("cache");
        write_bytes(&uv_cache.join("archive-v0").join("wheel.py"), 5_000);
        write_bytes(&local_appdata.join("uv").join("other.bin"), 2_100);
        write_bytes(&bun_cache.join("zod@4.3.6").join("index.js"), 4_000);
        write_bytes(
            &user_profile.join(".bun").join("bin").join("bun.exe"),
            2_200,
        );

        let platform = MockRadarPlatform::new(RadarEnvRoots {
            local_appdata: Some(local_appdata),
            user_profile: Some(user_profile),
            uv_cache: Some(uv_cache),
            bun_cache: Some(bun_cache),
            ..RadarEnvRoots::default()
        });

        let (items, warnings) = scan_space_radar_with_limits(
            &platform,
            &HygieneConfig::default(),
            &[],
            RadarLimits {
                folder_threshold_bytes: 2_048,
                installer_threshold_bytes: 2_048,
                max_entries_per_item: MAX_RADAR_ENTRIES_PER_ITEM,
                max_container_entries: MAX_RADAR_CONTAINER_ENTRIES,
                now: SystemTime::now(),
            },
        );

        assert!(warnings.is_empty(), "unexpected warnings: {warnings:?}");
        let summary: Vec<(&str, f64, Option<&str>)> = items
            .iter()
            .map(|i| (i.name.as_str(), i.bytes, i.recommended_command.as_deref()))
            .collect();
        assert_eq!(
            summary,
            [
                ("uv Package Cache", 5_000.0, Some("uv cache prune")),
                ("Bun Install Cache", 4_000.0, Some("bun pm cache rm")),
                (".bun", 2_200.0, None),
                ("uv", 2_100.0, None),
            ]
        );
        assert_eq!(items[0].id, "tool:uv_cache");
        assert_eq!(items[1].id, "tool:bun_cache");
        assert!(
            items[..2]
                .iter()
                .all(|i| i.kind == RadarItemKind::ToolManaged)
        );
    }

    #[test]
    fn deduplicates_tier_1_2_roots_without_hiding_remaining_sibling_data() {
        let dir = TempDir::new().unwrap();
        let local_appdata = dir.path().join("local");
        let appdata = dir.path().join("roaming");
        let user_profile = dir.path().join("profile");

        // Overlapping IDE root: display_path is %APPDATA%\Code, but only CachedData and
        // CachedExtensionVSIXs are Tier 1 roots. Remaining User/globalStorage MUST still show up!
        let code_dir = appdata.join("Code");
        let code_vsix = code_dir.join("CachedExtensionVSIXs");
        let code_cached_data = code_dir.join("CachedData");
        write_bytes(&code_vsix.join("ext.vsix"), 5_000);
        write_bytes(&code_cached_data.join("bytecode.bin"), 4_000);
        write_bytes(
            &code_dir
                .join("User")
                .join("globalStorage")
                .join("state.vscdb"),
            3_000,
        );

        // Fully covered Tier 1 cache root under LocalAppData -> must not appear in Radar.
        let npm_cache = local_appdata.join("npm-cache");
        write_bytes(&npm_cache.join("pkg.tgz"), 6_000);

        // Docker WSL is Part A; sibling logs under LocalAppData\Docker still measure without double-counting wsl.
        let docker_wsl = local_appdata.join("Docker").join("wsl");
        write_bytes(&docker_wsl.join("data").join("ext4.vhdx"), 7_000);
        write_bytes(
            &local_appdata.join("Docker").join("logs").join("engine.log"),
            2_500,
        );

        // Overlapping Zone 3 dotfile: .cargo/registry/cache is Tier 2, .cargo/bin is sibling data.
        let cargo_cache = user_profile.join(".cargo").join("registry").join("cache");
        write_bytes(&cargo_cache.join("crate.crate"), 8_000);
        write_bytes(
            &user_profile.join(".cargo").join("bin").join("tool.exe"),
            2_200,
        );

        let covered_specs = vec![
            make_spec("ide_cache_code", code_dir.clone(), vec![code_cached_data]),
            make_spec("ide_vsix_code", code_vsix.clone(), vec![code_vsix]),
            make_spec("npm_cache", npm_cache.clone(), vec![npm_cache]),
            make_spec("cargo_cache", cargo_cache.clone(), vec![cargo_cache]),
        ];

        let platform = MockRadarPlatform::new(RadarEnvRoots {
            local_appdata: Some(local_appdata),
            appdata: Some(appdata),
            user_profile: Some(user_profile),
            docker_wsl: Some(docker_wsl),
            ..RadarEnvRoots::default()
        });

        let (items, warnings) = scan_space_radar_with_limits(
            &platform,
            &HygieneConfig::default(),
            &covered_specs,
            RadarLimits {
                folder_threshold_bytes: 2_000,
                installer_threshold_bytes: 2_000,
                max_entries_per_item: MAX_RADAR_ENTRIES_PER_ITEM,
                max_container_entries: MAX_RADAR_CONTAINER_ENTRIES,
                now: SystemTime::now(),
            },
        );

        assert!(warnings.is_empty(), "unexpected warnings: {warnings:?}");

        let code = items
            .iter()
            .find(|i| i.name == "Code")
            .expect("Code sibling data must not be hidden by spec.display_path");
        assert_eq!(code.kind, RadarItemKind::AppData);
        assert_eq!(code.bytes, 3_000.0);
        assert_eq!(code.file_count, 1);

        assert!(
            !items
                .iter()
                .any(|i| i.name.eq_ignore_ascii_case("npm-cache")),
            "fully covered npm-cache must not appear in Space Radar"
        );

        let docker_part_a = items
            .iter()
            .find(|i| i.id == "tool:docker_wsl")
            .expect("Docker WSL must appear in Part A");
        assert_eq!(docker_part_a.bytes, 7_000.0);

        let docker_sibling = items
            .iter()
            .find(|i| i.name == "Docker")
            .expect("remaining sibling logs under LocalAppData\\Docker must appear");
        assert_eq!(docker_sibling.bytes, 2_500.0);

        let cargo_dot = items
            .iter()
            .find(|i| i.name == ".cargo")
            .expect("remaining sibling data under .cargo must appear");
        assert_eq!(cargo_dot.kind, RadarItemKind::DotfileData);
        assert_eq!(cargo_dot.bytes, 2_200.0);
    }

    #[test]
    fn zone_3_drills_container_dotfiles_one_level_and_emits_residual_other_without_double_counting()
    {
        let dir = TempDir::new().unwrap();
        let user_profile = dir.path().join("profile");

        // Container `.config` with two above-threshold children, two sub-threshold children, and one loose file.
        let dot_config = user_profile.join(".config");
        write_bytes(
            &dot_config.join("old-app.backup-2026").join("data.bin"),
            5_000,
        );
        write_bytes(&dot_config.join("my-tool").join("state.bin"), 3_000);
        write_bytes(&dot_config.join("tiny-a").join("a.bin"), 900);
        write_bytes(&dot_config.join("tiny-b").join("b.bin"), 800);
        write_bytes(&dot_config.join("loose.cfg"), 600);

        // Container `.cache` with an excluded Tier 2 child and one tiny sibling below threshold.
        let hf_cache = user_profile.join(".cache").join("huggingface");
        write_bytes(&hf_cache.join("weights.bin"), 9_000);
        write_bytes(
            &user_profile.join(".cache").join("small-x").join("x.bin"),
            500,
        );

        // Non-container dotfiles evaluated at root level.
        write_bytes(&user_profile.join(".ollama").join("models.bin"), 4_000);
        write_bytes(
            &user_profile.join(".profile-old").join("archive.bin"),
            3_500,
        );

        let covered_specs = vec![make_spec(
            "ai_model_caches",
            hf_cache.clone(),
            vec![hf_cache],
        )];
        let platform = MockRadarPlatform::new(RadarEnvRoots {
            user_profile: Some(user_profile.clone()),
            ..RadarEnvRoots::default()
        });

        let (items, warnings) = scan_space_radar_with_limits(
            &platform,
            &HygieneConfig::default(),
            &covered_specs,
            RadarLimits {
                folder_threshold_bytes: 2_000,
                installer_threshold_bytes: 2_000,
                max_entries_per_item: MAX_RADAR_ENTRIES_PER_ITEM,
                max_container_entries: MAX_RADAR_CONTAINER_ENTRIES,
                now: SystemTime::now(),
            },
        );

        assert!(warnings.is_empty(), "unexpected warnings: {warnings:?}");

        let backup_child = items
            .iter()
            .find(|i| i.name == ".config/old-app.backup-2026")
            .expect("backup child under .config must be drilled and emitted");
        assert_eq!(backup_child.kind, RadarItemKind::BackupFolder);
        assert_eq!(backup_child.bytes, 5_000.0);

        let tool_child = items
            .iter()
            .find(|i| i.name == ".config/my-tool")
            .expect("heavy child under .config must be drilled and emitted");
        assert_eq!(tool_child.kind, RadarItemKind::DotfileData);
        assert_eq!(tool_child.bytes, 3_000.0);

        let residual = items
            .iter()
            .find(|i| i.name == ".config (other)")
            .expect(".config (other) residual must be emitted");
        assert!(residual.id.starts_with("radar:other:"));
        assert_eq!(residual.kind, RadarItemKind::DotfileData);
        assert_eq!(residual.bytes, 2_300.0);
        assert_eq!(residual.file_count, 3);
        assert!(!residual.truncated);

        assert!(
            !items
                .iter()
                .any(|i| i.name.contains("huggingface") || i.name == ".cache (other)"),
            "excluded .cache/huggingface must not appear or inflate .cache (other)"
        );

        let ollama = items
            .iter()
            .find(|i| i.name == ".ollama")
            .expect("non-container .ollama must be emitted at root level");
        assert_eq!(ollama.kind, RadarItemKind::DotfileData);
        assert_eq!(ollama.bytes, 4_000.0);

        let old_dot = items
            .iter()
            .find(|i| i.name == ".profile-old")
            .expect("backup-named dotfile must be classified as BackupFolder");
        assert_eq!(old_dot.kind, RadarItemKind::BackupFolder);
        assert_eq!(old_dot.bytes, 3_500.0);

        // Verify truncated propagation into `<container> (other)` when a sub-threshold child or
        // container entry budget is exhausted.
        for idx in 0..10_usize {
            write_bytes(
                &dot_config
                    .join("tiny-a")
                    .join(format!("extra_{idx:02}.bin")),
                100,
            );
        }
        let (budget_items, _) = scan_space_radar_with_limits(
            &platform,
            &HygieneConfig::default(),
            &covered_specs,
            RadarLimits {
                folder_threshold_bytes: 1_500,
                installer_threshold_bytes: 1_500,
                max_entries_per_item: 4,
                max_container_entries: 12,
                now: SystemTime::now(),
            },
        );
        let truncated_other = budget_items
            .iter()
            .find(|i| i.name == ".config (other)")
            .expect(".config (other) should still be emitted under tight container budget");
        assert!(
            truncated_other.truncated,
            "container budget exhaustion must propagate truncated=true to .config (other)"
        );
    }

    #[test]
    fn denylist_skips_programs_packages_and_subtree_blocks_personal_extra_roots_while_finding_wsl_vhdx()
     {
        let dir = TempDir::new().unwrap();
        let local_appdata = dir.path().join("local");
        let appdata = dir.path().join("roaming");
        let user_profile = dir.path().join("profile");
        let onedrive = dir.path().join("OneDriveCustom");
        let extra_root = dir.path().join("custom-scratch");

        // Zone 1 denylisted folders
        write_bytes(
            &local_appdata.join("Programs").join("Ide").join("app.bin"),
            10_000,
        );
        write_bytes(
            &local_appdata
                .join("Packages")
                .join("StoreApp")
                .join("LocalCache")
                .join("blob.bin"),
            10_000,
        );
        write_bytes(
            &local_appdata
                .join("Microsoft")
                .join("Edge")
                .join("data.bin"),
            10_000,
        );
        // WSL VHDX inside Packages\<pkg>\LocalState (immediate file only!)
        write_bytes(
            &local_appdata
                .join("Packages")
                .join("Canonical.Ubuntu")
                .join("LocalState")
                .join("ext4.vhdx"),
            1_500,
        );
        write_bytes(
            &local_appdata
                .join("Packages")
                .join("Canonical.Ubuntu")
                .join("LocalState")
                .join("nested")
                .join("ignored.vhdx"),
            9_000,
        );

        // Zone 2 denylisted folder
        write_bytes(
            &appdata.join("Microsoft").join("Teams").join("blob.bin"),
            10_000,
        );

        // Personal roots (must be subtree-blocked in Zone 5)
        let onedrive_sub = onedrive.join("Photos");
        let pictures_sub = user_profile.join("Pictures").join("2026");
        let videos_sub = user_profile.join("Videos").join("clips");
        let music_sub = user_profile.join("Music").join("albums");
        let documents_root = user_profile.join("Documents");
        write_bytes(&onedrive_sub.join("img.bin"), 10_000);
        write_bytes(&pictures_sub.join("pic.bin"), 10_000);
        write_bytes(&videos_sub.join("vid.bin"), 10_000);
        write_bytes(&music_sub.join("song.bin"), 10_000);
        write_bytes(&documents_root.join("doc.bin"), 10_000);

        // Valid custom extra root (with both child directory, child regular file, and redundant nested root)
        let nested_sub = extra_root.join("nested_sub");
        write_bytes(&extra_root.join("big-folder").join("data.bin"), 4_000);
        write_bytes(&extra_root.join("big-file.bin"), 3_000);
        write_bytes(&nested_sub.join("sub.bin"), 5_000);

        let missing_root = dir.path().join("does-not-exist");

        let config = HygieneConfig {
            radar_extra_roots: vec![
                onedrive_sub.to_string_lossy().into_owned(),
                pictures_sub.to_string_lossy().into_owned(),
                videos_sub.to_string_lossy().into_owned(),
                music_sub.to_string_lossy().into_owned(),
                documents_root.to_string_lossy().into_owned(),
                nested_sub.to_string_lossy().into_owned(),
                extra_root.to_string_lossy().into_owned(),
                missing_root.to_string_lossy().into_owned(),
            ],
            ..HygieneConfig::default()
        };

        let platform = MockRadarPlatform::new(RadarEnvRoots {
            local_appdata: Some(local_appdata.clone()),
            appdata: Some(appdata),
            user_profile: Some(user_profile),
            packages_dir: Some(local_appdata.join("Packages")),
            onedrive_roots: vec![onedrive],
            ..RadarEnvRoots::default()
        });

        let (items, warnings) = scan_space_radar_with_limits(
            &platform,
            &config,
            &[],
            RadarLimits {
                folder_threshold_bytes: 2_000,
                installer_threshold_bytes: 2_000,
                max_entries_per_item: MAX_RADAR_ENTRIES_PER_ITEM,
                max_container_entries: MAX_RADAR_CONTAINER_ENTRIES,
                now: SystemTime::now(),
            },
        );

        // Expect 1 WSL VHDX + 3 CustomRootItems (`nested_sub`, `big-folder`, `big-file.bin`).
        assert_eq!(items.len(), 4, "unexpected items: {items:#?}");

        assert_eq!(items[0].name, "WSL Disk (Canonical.Ubuntu)");
        assert_eq!(items[0].kind, RadarItemKind::VirtualDisk);
        assert_eq!(items[0].bytes, 1_500.0);

        let custom_names: Vec<&str> = items[1..].iter().map(|i| i.name.as_str()).collect();
        assert_eq!(
            custom_names,
            vec!["nested_sub", "big-folder", "big-file.bin"]
        );
        assert!(
            items[1..]
                .iter()
                .all(|i| i.kind == RadarItemKind::CustomRootItem)
        );
        assert_eq!(items[3].file_count, 1);

        // Personal roots (5) + missing root (1) = 6 calm warnings.
        assert_eq!(warnings.len(), 6, "unexpected warnings: {warnings:?}");
    }

    #[test]
    fn downloads_detects_large_installers_only_and_entry_budget_sets_truncated() {
        let dir = TempDir::new().unwrap();
        let local_appdata = dir.path().join("local");
        let downloads = dir.path().join("Downloads");

        write_bytes(&downloads.join("installer.EXE"), 1_500);
        write_bytes(&downloads.join("sub1").join("archive.7z"), 1_200);
        write_bytes(&downloads.join("sub1").join("sub2").join("disk.iso"), 1_100);
        write_bytes(
            &downloads
                .join("sub1")
                .join("sub2")
                .join("sub3")
                .join("too-deep.msi"),
            5_000,
        );
        write_bytes(&downloads.join("movie.mp4"), 5_000);
        write_bytes(&downloads.join("tiny.zip"), 500);

        // Heavy folder with 25 files of 200 bytes each; entry budget of 10 must truncate at 10 files (2000 bytes).
        let many_files = local_appdata.join("ManyFiles");
        for idx in 0..25_usize {
            write_bytes(&many_files.join(format!("f_{idx:02}.dat")), 200);
        }

        let platform = MockRadarPlatform::new(RadarEnvRoots {
            local_appdata: Some(local_appdata),
            downloads: Some(downloads),
            ..RadarEnvRoots::default()
        });

        let (items, warnings) = scan_space_radar_with_limits(
            &platform,
            &HygieneConfig::default(),
            &[],
            RadarLimits {
                folder_threshold_bytes: 2_000,
                installer_threshold_bytes: 1_000,
                max_entries_per_item: 10,
                max_container_entries: 100,
                now: SystemTime::now(),
            },
        );

        assert!(warnings.is_empty(), "unexpected warnings: {warnings:?}");

        let installers: Vec<&SpaceRadarItem> = items
            .iter()
            .filter(|i| i.kind == RadarItemKind::LargeInstaller)
            .collect();
        let installer_names: Vec<&str> = installers.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(
            installer_names,
            vec!["installer.EXE", "archive.7z", "disk.iso"]
        );
        assert!(installers.iter().all(|i| i.file_count == 1));

        let many = items
            .iter()
            .find(|i| i.name == "ManyFiles")
            .expect("ManyFiles should be emitted once accumulated bytes hit threshold");
        assert_eq!(many.kind, RadarItemKind::AppData);
        assert!(many.truncated, "entry budget hit must set truncated=true");
        assert_eq!(many.file_count, 10);
        assert_eq!(many.bytes, 2_000.0);
    }
}
