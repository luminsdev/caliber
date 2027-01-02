//! Strictly read-only Space Radar engine (Tool-Managed Stores + Zones 1–5).
//!
//! This module inspects disk usage across tool-managed stores and user-scoped zones
//! without ever deleting, moving, or mutating any filesystem entry or spawning external CLIs.

use std::collections::HashSet;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, SystemTime};

use crate::core::config::HygieneConfig;
use crate::core::platform::hygiene::{HygienePlatform, KnownCacheSpec, RadarEnvRoots};
use crate::core::platform::strip_verbatim_prefix;
use crate::modules::hygiene::path_guard::{
    entry_is_cloud_or_reparse, is_unc_path, normalize_comparable, path_is_cloud_or_reparse,
    path_is_same_or_under_comparable, validate_allowlisted_root,
};
use crate::modules::hygiene::space_history::MeasuredSizes;
use crate::modules::hygiene::types::{
    RadarItemKind, ScanRow, SkippedLocation, SpaceCoverage, SpaceRadarItem,
};
use crate::modules::hygiene::walker::{
    CancelToken, FolderTotals, ScanUnit, UnitPlan, WalkFolder, WalkRules, physical_len,
};

/// Safety cap per measured folder. Reaching it marks the item as `truncated`.
pub const MAX_RADAR_ENTRIES_PER_ITEM: u64 = 2_000_000;
pub const MAX_RADAR_PART_B_ITEMS: usize = 30;
pub const LARGE_INSTALLER_THRESHOLD_BYTES: u64 = 100 * 1024 * 1024;

/// Smaller files are not remembered for the next scan. A custom root can hold many thousands of
/// them, which would make the history file too large to read.
const MIN_REMEMBERED_FILE_BYTES: u64 = 1024 * 1024;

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

/// Folders under Local AppData, Roaming AppData, and the user profile that the zones leave out
/// although they can be large. [`SpaceCoverage`] names them, and the explorer can open them.
const LARGE_SKIPPED_FOLDERS: [(&str, &[&str]); 3] = [
    ("Local AppData", &["Programs", "Packages", "Microsoft"]),
    ("Roaming AppData", &["Microsoft"]),
    ("", &["Documents", "Desktop", "Pictures", "Videos", "Music"]),
];

const ZONE3_CONTAINER_DOTFILES: &[&str] = &[".config", ".cache", ".local"];

const ZONE4_INSTALLER_EXTENSIONS: &[&str] =
    &["exe", "msi", "msix", "iso", "img", "zip", "7z", "rar"];

#[derive(Debug, Clone, Copy)]
struct RadarLimits {
    folder_threshold_bytes: u64,
    installer_threshold_bytes: u64,
    max_entries_per_item: u64,
    now: SystemTime,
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
        meta: fs::Metadata,
        days_since_modified: u32,
    },
}

/// Everything the Space Radar scan units borrow, prepared once per scan.
pub(crate) struct RadarScan<'a> {
    platform: &'a dyn HygienePlatform,
    env: RadarEnvRoots,
    excluded: HashSet<String>,
    limits: RadarLimits,
    /// Sizes of locations that are too small for a row. They tell a later scan how much one grew.
    small_locations: Mutex<Vec<(String, FolderTotals)>>,
    unreadable_folders: AtomicU32,
}

impl<'a> RadarScan<'a> {
    pub fn new(
        platform: &'a dyn HygienePlatform,
        config: &HygieneConfig,
        covered_specs: &[KnownCacheSpec],
        now: SystemTime,
    ) -> Self {
        let folder_threshold_bytes = u64::from(config.radar_threshold_mb)
            .saturating_mul(1024)
            .saturating_mul(1024);
        Self::with_limits(
            platform,
            covered_specs,
            RadarLimits {
                folder_threshold_bytes,
                installer_threshold_bytes: folder_threshold_bytes
                    .min(LARGE_INSTALLER_THRESHOLD_BYTES),
                max_entries_per_item: MAX_RADAR_ENTRIES_PER_ITEM,
                now,
            },
        )
    }

    fn with_limits(
        platform: &'a dyn HygienePlatform,
        covered_specs: &[KnownCacheSpec],
        limits: RadarLimits,
    ) -> Self {
        let env = platform.resolve_radar_env_roots();
        Self {
            excluded: build_excluded_paths(covered_specs, &env),
            platform,
            env,
            limits,
            small_locations: Mutex::default(),
            unreadable_folders: AtomicU32::new(0),
        }
    }

    /// One scan unit per tool-managed store and per folder found in Zones 1-5, plus a warning for
    /// each configured root that was refused.
    pub fn units(&self, config: &HygieneConfig) -> (Vec<ScanUnit<'_, ScanRow>>, Vec<String>) {
        let mut warnings = Vec::new();
        let mut units = self.tool_managed_units();
        units.extend(
            collect_part_b_work_items(
                config,
                &self.env,
                &self.excluded,
                self.limits.now,
                &mut warnings,
            )
            .into_iter()
            .map(|work| self.work_item_unit(work)),
        );
        (units, warnings)
    }

    /// Sizes of everything that was measured, for the next scan to compare with. `rows` are all
    /// rows of the scan, including those that the report leaves out.
    pub fn measured_sizes(&self, rows: &[SpaceRadarItem]) -> MeasuredSizes {
        let small_locations = self
            .small_locations
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        small_locations
            .iter()
            .map(|(id, totals)| (id.clone(), (!totals.capped).then_some(totals.bytes)))
            .chain(rows.iter().map(|row| {
                // Row sizes are whole numbers of bytes that came from a `u64`.
                (row.id.clone(), (!row.truncated).then_some(row.bytes as u64))
            }))
            .collect()
    }

    pub fn coverage(&self) -> SpaceCoverage {
        let bases = [
            &self.env.local_appdata,
            &self.env.appdata,
            &self.env.user_profile,
        ];
        let skipped = LARGE_SKIPPED_FOLDERS
            .iter()
            .zip(bases)
            .filter_map(|(folders, base)| Some((folders, base.as_deref()?)))
            .flat_map(|((base_name, names), base)| {
                names.iter().filter_map(move |name| {
                    let path = canonicalize_non_reparse_dir(&base.join(name))?;
                    Some(SkippedLocation {
                        name: Path::new(base_name).join(name).display().to_string(),
                        path: strip_verbatim_prefix(&path),
                    })
                })
            })
            .collect();
        SpaceCoverage {
            skipped,
            unreadable_folder_count: self.unreadable_folders.load(Ordering::Relaxed),
        }
    }

    fn count_unreadable(&self, folder: &FolderTotals) {
        self.unreadable_folders
            .fetch_add(folder.unreadable, Ordering::Relaxed);
    }

    /// Whether a measured location is large enough for its own row. Keeps the size if it is not.
    fn gets_row(&self, id: &str, totals: &FolderTotals) -> bool {
        self.count_unreadable(totals);
        let listed = totals.bytes >= self.limits.folder_threshold_bytes;
        if !listed {
            self.small_locations
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push((id.to_string(), *totals));
        }
        listed
    }

    /// Sizes count allocated bytes and leave out folders that another row already reports.
    fn folder_rules(&self) -> WalkRules<'_> {
        WalkRules {
            max_entries: Some(self.limits.max_entries_per_item),
            excluded: Some(&self.excluded),
            physical_sizes: Some(self.platform),
            ..WalkRules::default()
        }
    }
}

fn normalized_for_metadata(path: &Path) -> PathBuf {
    if path.as_os_str().is_empty() {
        return PathBuf::new();
    }
    path.components().collect()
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
    if path_is_cloud_or_reparse(&clean, &meta) || !meta.is_dir() {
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
        && !path_is_cloud_or_reparse(&clean, &meta)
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

fn is_vhdx(path: &Path) -> bool {
    has_extension_ci(path, &["vhdx"])
}

struct LinkedStore<'a> {
    id: &'static str,
    name: &'static str,
    roots: [Option<&'a Path>; 2],
    reason: &'static str,
    command: &'static str,
}

/// Tool-managed stores. Their items are exempt from the size threshold and the Part B cap.
impl RadarScan<'_> {
    fn tool_managed_units(&self) -> Vec<ScanUnit<'_, ScanRow>> {
        let env = &self.env;

        // Package stores hard-linked into projects. pnpm uses the first root that exists.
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
        let store_rules = WalkRules {
            excluded: None,
            ..self.folder_rules()
        };
        let docker = LinkedStore {
            id: "tool:docker_wsl",
            name: "Docker Desktop WSL Disk",
            roots: [env.docker_wsl.as_deref(), None],
            reason: "Docker Desktop WSL virtual disk. Compact or prune safely through Docker CLI.",
            command: "docker system prune",
        };
        let docker_rules = WalkRules {
            max_depth: Some(DOCKER_WSL_MAX_DEPTH),
            accepts_file: Some(is_vhdx),
            ..store_rules
        };

        let mut units: Vec<ScanUnit<'_, ScanRow>> = linked_stores
            .into_iter()
            .map(|store| (store, store_rules))
            .chain([(docker, docker_rules)])
            .map(|(store, rules)| ScanUnit::new(store.name, move |_| self.plan_store(store, rules)))
            .collect();
        if let Some(packages) = env.packages_dir.as_deref() {
            units.push(ScanUnit::new("WSL disks", move |cancel| {
                UnitPlan::ready(self.wsl_disks(packages, cancel))
            }));
        }
        units
    }

    fn plan_store<'s>(
        &'s self,
        store: LinkedStore<'s>,
        rules: WalkRules<'s>,
    ) -> UnitPlan<'s, ScanRow> {
        let Some(root) = store
            .roots
            .into_iter()
            .flatten()
            .find_map(canonicalize_non_reparse_dir)
        else {
            return UnitPlan::ready(Vec::new());
        };
        let folder = WalkFolder {
            path: root.clone(),
            rules,
        };
        UnitPlan::measure(vec![folder], move |totals| {
            totals
                .iter()
                .inspect(|folder| self.count_unreadable(folder))
                .filter(|folder| folder.bytes > 0)
                .map(|folder| {
                    ScanRow::Radar(SpaceRadarItem {
                        id: store.id.to_string(),
                        name: store.name.to_string(),
                        path: strip_verbatim_prefix(&root),
                        is_folder: true,
                        bytes: folder.bytes as f64,
                        file_count: folder.file_count,
                        kind: RadarItemKind::ToolManaged,
                        reason: store.reason.to_string(),
                        recommended_command: Some(store.command.to_string()),
                        days_since_modified: days_since_modified_path(&root, self.limits.now),
                        truncated: folder.capped,
                        earlier: None,
                    })
                })
                .collect()
        })
    }

    /// WSL distribution disks (shallow `<packages_dir>\<pkg>\LocalState\*.vhdx` ONLY).
    fn wsl_disks(&self, packages_dir: &Path, cancel: &CancelToken) -> Vec<ScanRow> {
        let mut disks = Vec::new();
        let Some(canon_packages) = canonicalize_non_reparse_dir(packages_dir) else {
            return disks;
        };
        let Ok(pkg_entries) = fs::read_dir(&canon_packages) else {
            return disks;
        };
        for pkg_entry in pkg_entries.flatten() {
            if cancel.is_cancelled() {
                return disks;
            }
            let Ok(pkg_meta) = pkg_entry.metadata() else {
                continue;
            };
            if entry_is_cloud_or_reparse(&pkg_meta, || pkg_entry.path()) || !pkg_meta.is_dir() {
                continue;
            }
            let pkg_name = pkg_entry.file_name().to_string_lossy().into_owned();
            let local_state = pkg_entry.path().join("LocalState");
            let Ok(ls_meta) = fs::symlink_metadata(&local_state) else {
                continue;
            };
            if path_is_cloud_or_reparse(&local_state, &ls_meta) || !ls_meta.is_dir() {
                continue;
            }
            let Ok(ls_entries) = fs::read_dir(&local_state) else {
                continue;
            };
            for file_entry in ls_entries.flatten() {
                let Ok(file_meta) = file_entry.metadata() else {
                    continue;
                };
                if entry_is_cloud_or_reparse(&file_meta, || file_entry.path())
                    || !file_meta.is_file()
                {
                    continue;
                }
                let vhdx_path = file_entry.path();
                if !is_vhdx(&vhdx_path) {
                    continue;
                }
                let physical_size = physical_len(self.platform, &vhdx_path, &file_meta);
                if physical_size > 0 {
                    disks.push(ScanRow::Radar(SpaceRadarItem {
                        id: format!("wsl:{}", normalize_comparable(&vhdx_path)),
                        name: format!("WSL Disk ({pkg_name})"),
                        path: strip_verbatim_prefix(&vhdx_path),
                        is_folder: false,
                        bytes: physical_size as f64,
                        file_count: 1,
                        kind: RadarItemKind::VirtualDisk,
                        reason: "WSL Linux virtual disk image. Manage or compact via WSL tools."
                            .to_string(),
                        recommended_command: Some("wsl --shutdown".to_string()),
                        days_since_modified: days_since_modified_meta(&file_meta, self.limits.now),
                        truncated: false,
                        earlier: None,
                    }));
                }
            }
        }
        disks
    }
}

fn push_with_canonical(list: &mut Vec<PathBuf>, path: PathBuf) {
    let clean = normalized_for_metadata(&path);
    if !clean.as_os_str().is_empty()
        && let Ok(meta) = fs::symlink_metadata(&clean)
        && !path_is_cloud_or_reparse(&clean, &meta)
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
            if entry_is_cloud_or_reparse(&meta, || entry.path()) || !meta.is_dir() {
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
            if entry_is_cloud_or_reparse(&meta, || entry.path()) || !meta.is_dir() {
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
            if entry_is_cloud_or_reparse(&meta, || entry.path()) || !meta.is_dir() {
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
            && path_is_cloud_or_reparse(&clean_raw, &meta)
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
            if entry_is_cloud_or_reparse(&meta, || entry.path()) {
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
                    meta,
                    days_since_modified,
                });
            }
        }
    }

    work_items
}

/// Per-user folders and custom roots (Zones 1-5).
impl RadarScan<'_> {
    fn work_item_unit(&self, work: RadarWorkItem) -> ScanUnit<'_, ScanRow> {
        match work {
            RadarWorkItem::Directory {
                name,
                path,
                kind,
                reason,
                days_since_modified,
            } => ScanUnit::new(&name.clone(), move |_| {
                let folder = WalkFolder {
                    path: path.clone(),
                    rules: self.folder_rules(),
                };
                UnitPlan::measure(vec![folder], move |totals| {
                    let id = format!("radar:{}", normalize_comparable(&path));
                    totals
                        .iter()
                        .filter(|folder| self.gets_row(&id, folder))
                        .map(|folder| {
                            ScanRow::Radar(SpaceRadarItem {
                                id: id.clone(),
                                name: name.clone(),
                                path: strip_verbatim_prefix(&path),
                                is_folder: true,
                                bytes: folder.bytes as f64,
                                file_count: folder.file_count,
                                kind,
                                reason: reason.to_string(),
                                recommended_command: None,
                                days_since_modified,
                                truncated: folder.capped,
                                earlier: None,
                            })
                        })
                        .collect()
                })
            }),
            RadarWorkItem::DotfileContainer {
                container_name,
                container_path,
                days_since_modified,
            } => ScanUnit::new(&container_name.clone(), move |cancel| {
                self.plan_dotfile_container(
                    container_name,
                    container_path,
                    days_since_modified,
                    cancel,
                )
            }),
            RadarWorkItem::DownloadsRoot { downloads_path } => {
                ScanUnit::new("Downloads", move |cancel| {
                    let mut items = Vec::new();
                    let mut entries_visited = 0;
                    self.walk_downloads(
                        &downloads_path,
                        0,
                        cancel,
                        &mut entries_visited,
                        &mut items,
                    );
                    UnitPlan::ready(items)
                })
            }
            RadarWorkItem::SingleFile {
                name,
                path,
                meta,
                days_since_modified,
            } => ScanUnit::new(&name.clone(), move |_| {
                let size = physical_len(self.platform, &path, &meta);
                let id = format!("radar:{}", normalize_comparable(&path));
                let totals = FolderTotals {
                    bytes: size,
                    file_count: 1,
                    ..FolderTotals::default()
                };
                if size < MIN_REMEMBERED_FILE_BYTES.min(self.limits.folder_threshold_bytes)
                    || !self.gets_row(&id, &totals)
                {
                    return UnitPlan::ready(Vec::new());
                }
                UnitPlan::ready(vec![ScanRow::Radar(SpaceRadarItem {
                    id,
                    name,
                    path: strip_verbatim_prefix(&path),
                    is_folder: false,
                    bytes: size as f64,
                    file_count: 1,
                    kind: RadarItemKind::CustomRootItem,
                    reason: "Large file inside a user-configured Space Radar root.".to_string(),
                    recommended_command: None,
                    days_since_modified,
                    truncated: false,
                    earlier: None,
                })])
            }),
        }
    }

    /// Reports large children of `.config`, `.cache`, or `.local` on their own and everything else
    /// as one `<container> (other)` item.
    fn plan_dotfile_container(
        &self,
        container_name: String,
        container_path: PathBuf,
        container_days_since_modified: u32,
        cancel: &CancelToken,
    ) -> UnitPlan<'_, ScanRow> {
        struct Child {
            name: String,
            path: PathBuf,
            days_since_modified: u32,
        }

        let mut residual = FolderTotals::default();
        let mut children: Vec<Child> = Vec::new();
        let mut folders: Vec<WalkFolder<'_>> = Vec::new();
        for entry in fs::read_dir(&container_path)
            .into_iter()
            .flatten()
            .flatten()
        {
            if cancel.is_cancelled() {
                return UnitPlan::ready(Vec::new());
            }
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            let child_path = entry.path();
            if path_is_cloud_or_reparse(&child_path, &meta)
                || is_excluded_exact(&self.excluded, &child_path)
            {
                continue;
            }
            if meta.is_file() {
                residual.bytes += physical_len(self.platform, &child_path, &meta);
                residual.file_count += 1;
            } else if meta.is_dir() {
                folders.push(WalkFolder {
                    path: child_path.clone(),
                    rules: self.folder_rules(),
                });
                children.push(Child {
                    name: entry.file_name().to_string_lossy().into_owned(),
                    path: child_path,
                    days_since_modified: days_since_modified_meta(&meta, self.limits.now),
                });
            }
        }

        UnitPlan::measure(folders, move |totals| {
            let mut rows = Vec::new();
            for (child, folder) in children.into_iter().zip(totals) {
                let id = format!("radar:{}", normalize_comparable(&child.path));
                if !self.gets_row(&id, folder) {
                    residual.bytes += folder.bytes;
                    residual.file_count += folder.file_count;
                    residual.capped |= folder.capped;
                    continue;
                }
                let kind = classify_dotfile_kind(&child.name);
                rows.push(ScanRow::Radar(SpaceRadarItem {
                    id,
                    name: format!("{container_name}/{}", child.name),
                    path: strip_verbatim_prefix(&child.path),
                    is_folder: true,
                    bytes: folder.bytes as f64,
                    file_count: folder.file_count,
                    kind,
                    reason: dotfile_reason(kind).to_string(),
                    recommended_command: None,
                    days_since_modified: child.days_since_modified,
                    truncated: folder.capped,
                    earlier: None,
                }));
            }
            let id = format!("radar:other:{}", normalize_comparable(&container_path));
            if self.gets_row(&id, &residual) {
                rows.push(ScanRow::Radar(SpaceRadarItem {
                    id,
                    name: format!("{container_name} (other)"),
                    path: strip_verbatim_prefix(&container_path),
                    is_folder: true,
                    bytes: residual.bytes as f64,
                    file_count: residual.file_count,
                    kind: RadarItemKind::DotfileData,
                    reason: "Combined remaining files and smaller subfolders under this user configuration directory.".to_string(),
                    recommended_command: None,
                    days_since_modified: container_days_since_modified,
                    truncated: residual.capped,
                    earlier: None,
                }));
            }
            rows
        })
    }

    /// Lists large installers and archives. Read directly because every match is its own row.
    fn walk_downloads(
        &self,
        dir: &Path,
        depth: usize,
        cancel: &CancelToken,
        entries_visited: &mut u64,
        out: &mut Vec<ScanRow>,
    ) {
        let Ok(entries) = fs::read_dir(dir) else {
            self.unreadable_folders.fetch_add(1, Ordering::Relaxed);
            return;
        };

        for entry in entries.flatten() {
            if cancel.is_cancelled() || *entries_visited >= self.limits.max_entries_per_item {
                return;
            }
            *entries_visited += 1;

            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if entry_is_cloud_or_reparse(&meta, || entry.path()) {
                continue;
            }

            let path = entry.path();
            if is_excluded_exact(&self.excluded, &path) {
                continue;
            }

            if meta.is_dir() {
                if depth < DOWNLOADS_MAX_DEPTH {
                    self.walk_downloads(&path, depth + 1, cancel, entries_visited, out);
                }
            } else if meta.is_file() && has_extension_ci(&path, ZONE4_INSTALLER_EXTENSIONS) {
                let size = physical_len(self.platform, &path, &meta);
                if size >= self.limits.installer_threshold_bytes {
                    out.push(ScanRow::Radar(SpaceRadarItem {
                        id: format!("radar:{}", normalize_comparable(&path)),
                        name: entry.file_name().to_string_lossy().into_owned(),
                        path: strip_verbatim_prefix(&path),
                        is_folder: false,
                        bytes: size as f64,
                        file_count: 1,
                        kind: RadarItemKind::LargeInstaller,
                        reason: "Large installer or archive in Downloads.".to_string(),
                        recommended_command: None,
                        days_since_modified: days_since_modified_meta(&meta, self.limits.now),
                        truncated: false,
                        earlier: None,
                    }));
                }
            }
        }
    }
}

/// Lists tool-managed stores first, then the largest 30 other items without duplicates.
pub(crate) fn finalize_radar_items(items: Vec<SpaceRadarItem>) -> Vec<SpaceRadarItem> {
    let (mut part_a, mut part_b): (Vec<_>, Vec<_>) = items.into_iter().partition(|item| {
        matches!(
            item.kind,
            RadarItemKind::ToolManaged | RadarItemKind::VirtualDisk
        )
    });
    part_a.sort_by(|a, b| b.bytes.total_cmp(&a.bytes).then_with(|| a.id.cmp(&b.id)));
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

    part_a.extend(part_b);
    part_a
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
    use crate::modules::hygiene::walker::run_units;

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

    fn scan_space_radar_with_limits(
        platform: &dyn HygienePlatform,
        config: &HygieneConfig,
        covered_specs: &[KnownCacheSpec],
        limits: RadarLimits,
    ) -> (Vec<SpaceRadarItem>, Vec<String>) {
        let scan = RadarScan::with_limits(platform, covered_specs, limits);
        let (units, warnings) = scan.units(config);
        let outcome = run_units(units, &CancelToken::default(), &mut |_| true);
        let items = outcome
            .rows
            .into_iter()
            .filter_map(|row| match row {
                ScanRow::Radar(item) => Some(item),
                _ => None,
            })
            .collect();
        (finalize_radar_items(items), warnings)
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
    fn sizes_below_the_threshold_are_kept_and_skipped_folders_are_named() {
        let dir = TempDir::new().unwrap();
        let local_appdata = dir.path().join("local");
        let user_profile = dir.path().join("profile");
        write_bytes(&local_appdata.join("Large").join("a.bin"), 3_000);
        write_bytes(&local_appdata.join("Small").join("a.bin"), 1_000);
        write_bytes(&local_appdata.join("Programs").join("a.bin"), 9_000);
        write_bytes(&user_profile.join(".cache").join("tiny").join("a.bin"), 7);
        write_bytes(&user_profile.join("Videos").join("a.bin"), 9_000);

        let platform = MockRadarPlatform::new(RadarEnvRoots {
            local_appdata: Some(local_appdata.clone()),
            user_profile: Some(user_profile.clone()),
            ..RadarEnvRoots::default()
        });
        let scan = RadarScan::with_limits(
            &platform,
            &[],
            RadarLimits {
                folder_threshold_bytes: 2_048,
                installer_threshold_bytes: 2_048,
                max_entries_per_item: MAX_RADAR_ENTRIES_PER_ITEM,
                now: SystemTime::now(),
            },
        );
        let (units, _) = scan.units(&HygieneConfig::default());
        let outcome = run_units(units, &CancelToken::default(), &mut |_| true);
        let mut rows: Vec<SpaceRadarItem> = outcome
            .rows
            .into_iter()
            .filter_map(|row| match row {
                ScanRow::Radar(item) => Some(item),
                _ => None,
            })
            .collect();
        assert_eq!(rows.len(), 1);

        let sizes = scan.measured_sizes(&rows);
        let size_of = |path: PathBuf| {
            let path = fs::canonicalize(path).unwrap();
            sizes.get(&format!("radar:{}", normalize_comparable(&path)))
        };
        assert_eq!(size_of(local_appdata.join("Large")), Some(&Some(3_000)));
        assert_eq!(size_of(local_appdata.join("Small")), Some(&Some(1_000)));
        assert_eq!(
            size_of(user_profile.join(".cache").join("tiny")),
            Some(&Some(7))
        );
        assert_eq!(size_of(local_appdata.join("Programs")), None);
        let cache = fs::canonicalize(user_profile.join(".cache")).unwrap();
        assert_eq!(
            sizes.get(&format!("radar:other:{}", normalize_comparable(&cache))),
            Some(&Some(7))
        );

        // The size of a folder that hit the safety cap is not exact.
        rows[0].truncated = true;
        assert_eq!(scan.measured_sizes(&rows).get(&rows[0].id), Some(&None));

        let coverage = scan.coverage();
        let names: Vec<&str> = coverage.skipped.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, [r"Local AppData\Programs", "Videos"]);
        assert!(Path::new(&coverage.skipped[0].path).is_dir());
        assert_eq!(coverage.unreadable_folder_count, 0);
    }

    #[test]
    fn sizes_of_files_below_the_threshold_are_kept_unless_they_are_tiny() {
        const MIB: u64 = 1024 * 1024;
        let dir = TempDir::new().unwrap();
        let root = dir.path().join("vm");
        write_bytes(&root.join("disk.img"), 10);
        write_bytes(&root.join("notes.txt"), 10);
        let platform = MockRadarPlatform::new(RadarEnvRoots::default())
            .with_physical_override("disk.img", 3 * MIB);
        let scan = RadarScan::with_limits(
            &platform,
            &[],
            RadarLimits {
                folder_threshold_bytes: 8 * MIB,
                installer_threshold_bytes: 8 * MIB,
                max_entries_per_item: MAX_RADAR_ENTRIES_PER_ITEM,
                now: SystemTime::now(),
            },
        );
        let config = HygieneConfig {
            radar_extra_roots: vec![root.to_string_lossy().into_owned()],
            ..HygieneConfig::default()
        };
        let (units, warnings) = scan.units(&config);
        assert!(warnings.is_empty(), "{warnings:?}");
        let outcome = run_units(units, &CancelToken::default(), &mut |_| true);
        assert!(outcome.rows.is_empty());

        let disk = fs::canonicalize(root.join("disk.img")).unwrap();
        let sizes = scan.measured_sizes(&[]);
        assert_eq!(
            sizes.into_iter().collect::<Vec<_>>(),
            [(
                format!("radar:{}", normalize_comparable(&disk)),
                Some(3 * MIB)
            )]
        );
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

        // A small child that reached its entry cap makes `<container> (other)` a lower bound.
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
                now: SystemTime::now(),
            },
        );
        let truncated_other = budget_items
            .iter()
            .find(|i| i.name == ".config (other)")
            .expect(".config (other) should still be emitted when a child is capped");
        assert!(
            truncated_other.truncated,
            "a capped child must propagate truncated=true to .config (other)"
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
