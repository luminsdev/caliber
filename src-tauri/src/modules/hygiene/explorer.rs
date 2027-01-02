//! Read-only folder explorer: measures one folder tree, keeps its folder totals in memory, and
//! answers "what is in here" for any folder of that tree without measuring it again.
//!
//! Only folders are kept. The largest files are read when a folder is listed, so memory grows with
//! the number of folders and not with the number of files. Nothing here can modify a file.

use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::core::platform::hygiene::HygienePlatform;
use crate::core::platform::strip_verbatim_prefix;
use crate::modules::hygiene::path_guard::{entry_is_cloud_or_reparse, path_is_cloud_or_reparse};
use crate::modules::hygiene::scan::{RowsByKind, ScanTicket, to_progress};
use crate::modules::hygiene::types::{
    FolderCrumb, FolderFile, FolderListing, FolderRow, HygieneScanProgress,
};
use crate::modules::hygiene::walker::{
    DirectoryReport, FolderVisitor, ScanUnit, SubfolderIds, UnitPlan, WalkFolder, WalkRules,
    physical_len, run_units,
};

/// Folders beyond this number still count in the totals, but cannot be opened.
const MAX_INDEXED_FOLDERS: usize = 250_000;
const MAX_ENTRIES: u64 = 2_000_000;
const MAX_LISTED_FOLDERS: usize = 200;
const MAX_LISTED_FILES: usize = 20;

/// One folder. Its subfolders are stored next to each other and always after it.
#[derive(Debug, Default)]
struct FolderNode {
    /// Totals of this folder. They include its subfolders once the index is finished.
    bytes: u64,
    file_count: u32,
    folder_count: u32,
    unreadable_folders: u32,
    skipped_links: u32,
    /// Seconds since 1970 of the newest file, or 0 if there is none.
    modified: u32,
    parent: u32,
    first_child: u32,
    child_count: u32,
    name_start: u32,
    name_len: u16,
    /// Some subfolders are only part of the totals.
    has_unindexed_folders: bool,
}

#[derive(Debug, Default)]
struct Folders {
    nodes: Vec<FolderNode>,
    /// All folder names in one buffer, which takes far less memory than one string each.
    names: String,
}

impl Folders {
    fn name(&self, node: &FolderNode) -> &str {
        let start = node.name_start as usize;
        &self.names[start..start + usize::from(node.name_len)]
    }

    fn push(&mut self, name: &str, parent: u32) {
        let name_start = u32::try_from(self.names.len()).unwrap_or(u32::MAX);
        // NTFS names have at most 255 UTF-16 units, which is far below this limit in UTF-8.
        let name_len = u16::try_from(name.len()).unwrap_or_default();
        self.names.push_str(&name[..usize::from(name_len)]);
        self.nodes.push(FolderNode {
            parent,
            name_start,
            name_len,
            ..FolderNode::default()
        });
    }

    fn children(&self, node: &FolderNode) -> impl Iterator<Item = (u32, &FolderNode)> {
        let start = node.first_child;
        let end = start + node.child_count;
        (start..end).zip(&self.nodes[start as usize..end as usize])
    }
}

struct IndexBuilder {
    folders: Mutex<Folders>,
    max_folders: usize,
}

impl IndexBuilder {
    fn new(max_folders: usize) -> Self {
        let mut folders = Folders::default();
        folders.push("", FolderIndex::ROOT);
        Self {
            folders: Mutex::new(folders),
            max_folders,
        }
    }

    /// Adds every folder's totals to its parent. Parents come first, so one backward pass is enough.
    fn finish(self) -> Folders {
        let mut folders = self
            .folders
            .into_inner()
            .unwrap_or_else(PoisonError::into_inner);
        for index in (1..folders.nodes.len()).rev() {
            let (before, rest) = folders.nodes.split_at_mut(index);
            let node = &rest[0];
            let parent = &mut before[node.parent as usize];
            parent.bytes += node.bytes;
            parent.file_count = parent.file_count.saturating_add(node.file_count);
            parent.folder_count = parent.folder_count.saturating_add(node.folder_count);
            parent.unreadable_folders += node.unreadable_folders;
            parent.skipped_links = parent.skipped_links.saturating_add(node.skipped_links);
            parent.modified = parent.modified.max(node.modified);
        }
        folders.nodes.shrink_to_fit();
        folders.names.shrink_to_fit();
        folders
    }
}

impl FolderVisitor for IndexBuilder {
    fn visit(&self, report: DirectoryReport<'_>) -> SubfolderIds {
        let names: Vec<String> = report
            .subfolders
            .iter()
            .map(|path| display_name(path))
            .collect();

        let mut folders = self.folders.lock().unwrap_or_else(PoisonError::into_inner);
        let first_child = u32::try_from(folders.nodes.len()).unwrap_or(u32::MAX);
        let is_full = folders.nodes.len() + names.len() > self.max_folders;

        let node = &mut folders.nodes[report.id as usize];
        node.bytes += report.files.bytes;
        node.file_count = node.file_count.saturating_add(report.files.file_count);
        node.folder_count = node
            .folder_count
            .saturating_add(u32::try_from(names.len()).unwrap_or(u32::MAX));
        node.unreadable_folders += u32::from(report.unreadable);
        node.skipped_links = node
            .skipped_links
            .saturating_add(report.files.reparse_skipped);
        node.modified = node
            .modified
            .max(report.newest_file.map_or(0, unix_seconds));

        if names.is_empty() {
            return SubfolderIds::StartingAt(first_child);
        }
        if is_full {
            node.has_unindexed_folders = true;
            return SubfolderIds::AllSame(report.id);
        }
        node.first_child = first_child;
        node.child_count = u32::try_from(names.len()).unwrap_or(u32::MAX);
        for name in &names {
            folders.push(name, report.id);
        }
        SubfolderIds::StartingAt(first_child)
    }
}

/// The measured tree of one folder that the user opened.
#[derive(Debug)]
pub(crate) struct FolderIndex {
    id: String,
    root: PathBuf,
    folders: Folders,
    capped: bool,
}

impl FolderIndex {
    pub const ROOT: u32 = 0;

    /// Measures `root`, or returns `None` if the scan was cancelled. Totals of a part of the tree
    /// would be misleading, so nothing is kept then.
    pub fn build(
        platform: &dyn HygienePlatform,
        root: PathBuf,
        ticket: &ScanTicket,
        on_progress: &mut dyn FnMut(HygieneScanProgress) -> bool,
    ) -> Option<Self> {
        Self::build_with_limit(platform, root, ticket, on_progress, MAX_INDEXED_FOLDERS)
    }

    fn build_with_limit(
        platform: &dyn HygienePlatform,
        root: PathBuf,
        ticket: &ScanTicket,
        on_progress: &mut dyn FnMut(HygieneScanProgress) -> bool,
        max_folders: usize,
    ) -> Option<Self> {
        let builder = IndexBuilder::new(max_folders);
        let folder = WalkFolder {
            path: root.clone(),
            rules: WalkRules {
                max_entries: Some(MAX_ENTRIES),
                physical_sizes: Some(platform),
                visitor: Some(&builder),
                ..WalkRules::default()
            },
        };
        let unit = ScanUnit::new(&display_name(&root), move |_| {
            UnitPlan::measure(vec![folder], |totals| {
                totals.iter().map(|folder| folder.capped).collect()
            })
        });
        let outcome = run_units(vec![unit], ticket.cancel_token(), &mut |progress| {
            on_progress(to_progress(
                ticket.scan_id(),
                &progress,
                RowsByKind::default(),
            ))
        });
        if outcome.is_incomplete() {
            return None;
        }
        Some(Self {
            id: ticket.scan_id().to_string(),
            root,
            folders: builder.finish(),
            capped: outcome.rows.contains(&true),
        })
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Path of `folder`, or `None` if the index has no such folder.
    pub fn path(&self, folder: u32) -> Option<PathBuf> {
        let mut path = self.root.clone();
        for (_, node) in self.lineage(folder)?.into_iter().skip(1) {
            path.push(self.folders.name(node));
        }
        Some(path)
    }

    /// `folder` and everything above it, starting at the root.
    fn lineage(&self, folder: u32) -> Option<Vec<(u32, &FolderNode)>> {
        let mut lineage = Vec::new();
        let mut current = folder;
        loop {
            let node = self.folders.nodes.get(current as usize)?;
            lineage.push((current, node));
            if current == Self::ROOT {
                break;
            }
            current = node.parent;
        }
        lineage.reverse();
        Some(lineage)
    }

    /// Contents of `folder`, or `None` if the index has no such folder.
    pub fn listing(
        &self,
        platform: &dyn HygienePlatform,
        folder: u32,
        now: SystemTime,
    ) -> Option<FolderListing> {
        let lineage = self.lineage(folder)?;
        let path = self.path(folder)?;
        let &(_, node) = lineage.last()?;

        let mut children: Vec<(u32, &FolderNode)> = self.folders.children(node).collect();
        let child_bytes: u64 = children.iter().map(|(_, child)| child.bytes).sum();
        let child_files: u32 = children.iter().map(|(_, child)| child.file_count).sum();
        children.sort_by(|(_, a), (_, b)| {
            b.bytes
                .cmp(&a.bytes)
                .then_with(|| self.folders.name(a).cmp(self.folders.name(b)))
        });
        let unlisted = children.split_off(children.len().min(MAX_LISTED_FOLDERS));

        Some(FolderListing {
            analysis_id: self.id.clone(),
            folder,
            crumbs: lineage
                .iter()
                .map(|(id, node)| FolderCrumb {
                    folder: *id,
                    name: if *id == Self::ROOT {
                        display_name(&self.root)
                    } else {
                        self.folders.name(node).to_string()
                    },
                })
                .collect(),
            bytes: node.bytes as f64,
            file_count: node.file_count,
            folder_count: node.folder_count,
            folders: children
                .into_iter()
                .map(|(id, child)| {
                    let name = self.folders.name(child).to_string();
                    FolderRow {
                        folder: id,
                        path: strip_verbatim_prefix(&path.join(&name)),
                        name,
                        bytes: child.bytes as f64,
                        file_count: child.file_count,
                        days_since_modified: days_since(child.modified, now),
                    }
                })
                .collect(),
            unlisted_folder_count: u32::try_from(unlisted.len()).unwrap_or(u32::MAX),
            unlisted_folder_bytes: unlisted.iter().map(|(_, child)| child.bytes).sum::<u64>()
                as f64,
            files: largest_files(platform, &path, now),
            direct_bytes: (node.bytes - child_bytes) as f64,
            direct_file_count: node.file_count - child_files,
            has_unindexed_folders: node.has_unindexed_folders,
            unreadable_folder_count: node.unreadable_folders,
            skipped_link_count: node.skipped_links,
            capped: self.capped,
            path: strip_verbatim_prefix(&path),
        })
    }
}

/// Largest files directly inside `folder`, or `None` if the folder can no longer be read.
fn largest_files(
    platform: &dyn HygienePlatform,
    folder: &Path,
    now: SystemTime,
) -> Option<Vec<FolderFile>> {
    // The folder may have been replaced by a link since it was measured.
    let meta = fs::symlink_metadata(folder).ok()?;
    if path_is_cloud_or_reparse(folder, &meta) {
        return None;
    }

    let mut largest = BinaryHeap::with_capacity(MAX_LISTED_FILES + 1);
    for entry in fs::read_dir(folder).ok()?.flatten() {
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if entry_is_cloud_or_reparse(&meta, || entry.path()) || !meta.is_file() {
            continue;
        }
        let path = entry.path();
        let bytes = physical_len(platform, &path, &meta);
        let modified = meta.modified().map_or(0, unix_seconds);
        largest.push(Reverse((bytes, path, modified)));
        if largest.len() > MAX_LISTED_FILES {
            largest.pop();
        }
    }
    Some(
        largest
            .into_sorted_vec()
            .into_iter()
            .map(|Reverse((bytes, path, modified))| FolderFile {
                name: display_name(&path),
                path: strip_verbatim_prefix(&path),
                bytes: bytes as f64,
                days_since_modified: days_since(modified, now),
            })
            .collect(),
    )
}

fn display_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

fn unix_seconds(time: SystemTime) -> u32 {
    time.duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|since| u32::try_from(since.as_secs()).ok())
        .unwrap_or_default()
}

fn days_since(modified: u32, now: SystemTime) -> Option<u32> {
    if modified == 0 {
        return None;
    }
    let modified = UNIX_EPOCH + Duration::from_secs(u64::from(modified));
    let age = now.duration_since(modified).unwrap_or_default();
    u32::try_from(age.as_secs() / 86_400).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::hygiene::walker::FolderTotals;

    fn visit(builder: &IndexBuilder, id: u32, bytes: u64, subfolders: &[&str]) -> SubfolderIds {
        builder.visit(DirectoryReport {
            id,
            files: FolderTotals {
                bytes,
                file_count: 1,
                ..FolderTotals::default()
            },
            newest_file: None,
            unreadable: false,
            subfolders: &subfolders.iter().map(PathBuf::from).collect::<Vec<_>>(),
        })
    }

    #[test]
    fn folders_beyond_the_limit_count_in_the_totals_of_their_parent() {
        let builder = IndexBuilder::new(3);
        assert!(matches!(
            visit(&builder, FolderIndex::ROOT, 1, &["a", "b"]),
            SubfolderIds::StartingAt(1)
        ));
        // The index is full, so everything below `a` is reported as `a` itself.
        assert!(matches!(
            visit(&builder, 1, 10, &["a1", "a2"]),
            SubfolderIds::AllSame(1)
        ));
        visit(&builder, 1, 100, &[]);
        visit(&builder, 1, 1_000, &[]);
        visit(&builder, 2, 5, &[]);

        let folders = builder.finish();
        assert_eq!(folders.nodes.len(), 3);
        let [root, a, b] = &folders.nodes[..] else {
            panic!("three folders");
        };
        assert_eq!(
            (root.bytes, root.file_count, root.folder_count),
            (1_116, 5, 4)
        );
        assert_eq!((a.bytes, a.file_count, a.folder_count), (1_110, 3, 2));
        assert_eq!((b.bytes, b.file_count, b.folder_count), (5, 1, 0));
        assert!(a.has_unindexed_folders && !b.has_unindexed_folders);
        assert_eq!((folders.name(a), folders.name(b)), ("a", "b"));
    }
}
