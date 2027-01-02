//! Cancellable, bounded-parallel folder measurement shared by every Hygiene scan.
//!
//! A scan is a list of [`ScanUnit`]s, one per reported location. Each unit first lists what it
//! needs, then a small pool of workers reads its folders from one shared queue, and finally the
//! unit turns the totals into report rows. Finished rows are therefore exact even when a scan is
//! cancelled: a unit that was interrupted reports nothing.
//!
//! Reparse points and cloud placeholders are never followed or counted.

use std::collections::{HashSet, VecDeque};
use std::fs;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, SystemTime};

use crate::core::platform::hygiene::HygienePlatform;
use crate::modules::hygiene::path_guard::{
    entry_is_cloud_or_reparse, normalize_comparable, path_is_cloud_or_reparse,
};

/// Progress is reported at most five times per second.
const PROGRESS_INTERVAL: Duration = Duration::from_millis(200);
const MIN_WORKERS: usize = 2;
const MAX_WORKERS: usize = 6;

/// Asks a running operation to stop. Checked for every directory entry.
#[derive(Debug, Clone, Default)]
pub struct CancelToken {
    cancelled: Arc<AtomicBool>,
    module_stopping: Arc<AtomicBool>,
}

impl CancelToken {
    /// Creates a token that also reports cancelled while `module_stopping` is set.
    pub fn new(module_stopping: Arc<AtomicBool>) -> Self {
        Self {
            cancelled: Arc::default(),
            module_stopping,
        }
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed) || self.module_stopping.load(Ordering::Relaxed)
    }

    pub(crate) fn is_same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.cancelled, &other.cancelled)
    }
}

/// What counts towards a folder's size. The default counts every regular file by logical length.
#[derive(Clone, Copy, Default)]
pub(crate) struct WalkRules<'a> {
    /// Deepest level that is read, where the folder itself is level 0.
    pub max_depth: Option<usize>,
    /// Safety cap. Reaching it marks the totals as [`FolderTotals::capped`].
    pub max_entries: Option<u64>,
    /// Normalized paths that are skipped together with everything below them.
    pub excluded: Option<&'a HashSet<String>>,
    pub accepts_file: Option<fn(&Path) -> bool>,
    /// Measures allocated size, which differs for sparse and compressed files.
    pub physical_sizes: Option<&'a dyn HygienePlatform>,
    /// Is told about every folder that is read, for callers that need more than one total.
    pub visitor: Option<&'a dyn FolderVisitor>,
}

/// Receives the folders of a walk one by one, from several threads and in no fixed order. A folder
/// is always reported before its subfolders.
pub(crate) trait FolderVisitor: Sync {
    /// Returns the ids under which the subfolders will be reported.
    fn visit(&self, report: DirectoryReport<'_>) -> SubfolderIds;
}

pub(crate) struct DirectoryReport<'r> {
    /// Id that the visitor chose for this folder. The walked folder itself has id 0.
    pub id: u32,
    /// Totals of the files directly inside the folder.
    pub files: FolderTotals,
    pub newest_file: Option<SystemTime>,
    pub unreadable: bool,
    pub subfolders: &'r [PathBuf],
}

pub(crate) enum SubfolderIds {
    /// Ids that count up in the order of the reported subfolders.
    StartingAt(u32),
    AllSame(u32),
}

impl SubfolderIds {
    fn get(&self, index: usize) -> u32 {
        match self {
            Self::StartingAt(first) => {
                first.saturating_add(u32::try_from(index).unwrap_or(u32::MAX))
            }
            Self::AllSame(id) => *id,
        }
    }
}

pub(crate) struct WalkFolder<'a> {
    pub path: PathBuf,
    pub rules: WalkRules<'a>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct FolderTotals {
    pub bytes: u64,
    pub file_count: u32,
    pub reparse_skipped: u32,
    /// Folders that could not be read, for example because access was denied.
    pub unreadable: u32,
    pub capped: bool,
}

type PlanFn<'a, R> = Box<dyn FnOnce(&CancelToken) -> UnitPlan<'a, R> + Send + 'a>;
type FinishFn<'a, R> = Box<dyn FnOnce(&[FolderTotals]) -> Vec<R> + Send + 'a>;

/// One location of a scan. It counts as finished once its rows are complete.
pub(crate) struct ScanUnit<'a, R> {
    label: Arc<str>,
    plan: PlanFn<'a, R>,
}

impl<'a, R> ScanUnit<'a, R> {
    pub fn new(
        label: &str,
        plan: impl FnOnce(&CancelToken) -> UnitPlan<'a, R> + Send + 'a,
    ) -> Self {
        Self {
            label: Arc::from(label),
            plan: Box::new(plan),
        }
    }
}

pub(crate) struct UnitPlan<'a, R> {
    folders: Vec<WalkFolder<'a>>,
    discovered: Vec<ScanUnit<'a, R>>,
    finish: FinishFn<'a, R>,
}

impl<'a, R: Send + 'a> UnitPlan<'a, R> {
    /// Measures `folders` and passes their totals, in the same order, to `finish`.
    pub fn measure(
        folders: Vec<WalkFolder<'a>>,
        finish: impl FnOnce(&[FolderTotals]) -> Vec<R> + Send + 'a,
    ) -> Self {
        Self {
            folders,
            discovered: Vec::new(),
            finish: Box::new(finish),
        }
    }

    /// Reports `rows` that needed no folder measurement.
    pub fn ready(rows: Vec<R>) -> Self {
        Self::measure(Vec::new(), move |_| rows)
    }

    /// Adds newly found locations to the scan. They are measured after the known ones.
    pub fn discovered(units: Vec<ScanUnit<'a, R>>) -> Self {
        Self {
            discovered: units,
            ..Self::ready(Vec::new())
        }
    }
}

pub(crate) struct WalkProgress<'p, R> {
    pub finished: u32,
    pub total: u32,
    pub entries: u64,
    pub bytes: u64,
    pub current: &'p str,
    /// Rows finished since the last progress report that was delivered.
    pub rows: &'p [R],
}

pub(crate) struct WalkOutcome<R> {
    pub rows: Vec<R>,
    pub finished: u32,
    pub total: u32,
}

impl<R> WalkOutcome<R> {
    pub fn is_incomplete(&self) -> bool {
        self.finished < self.total
    }
}

struct FolderCounters<'a> {
    rules: WalkRules<'a>,
    visited: AtomicU64,
    bytes: AtomicU64,
    file_count: AtomicU32,
    reparse_skipped: AtomicU32,
    unreadable: AtomicU32,
    capped: AtomicBool,
}

impl<'a> FolderCounters<'a> {
    fn new(rules: WalkRules<'a>) -> Self {
        Self {
            rules,
            visited: AtomicU64::new(0),
            bytes: AtomicU64::new(0),
            file_count: AtomicU32::new(0),
            reparse_skipped: AtomicU32::new(0),
            unreadable: AtomicU32::new(0),
            capped: AtomicBool::new(false),
        }
    }

    fn add(&self, totals: FolderTotals) {
        self.bytes.fetch_add(totals.bytes, Ordering::Relaxed);
        self.file_count
            .fetch_add(totals.file_count, Ordering::Relaxed);
        self.reparse_skipped
            .fetch_add(totals.reparse_skipped, Ordering::Relaxed);
        self.unreadable
            .fetch_add(totals.unreadable, Ordering::Relaxed);
        if totals.capped {
            self.capped.store(true, Ordering::Relaxed);
        }
    }

    fn totals(&self) -> FolderTotals {
        FolderTotals {
            bytes: self.bytes.load(Ordering::Relaxed),
            file_count: self.file_count.load(Ordering::Relaxed),
            reparse_skipped: self.reparse_skipped.load(Ordering::Relaxed),
            unreadable: self.unreadable.load(Ordering::Relaxed),
            capped: self.capped.load(Ordering::Relaxed),
        }
    }
}

struct ActiveUnit<'a, R> {
    label: Arc<str>,
    folders: Vec<FolderCounters<'a>>,
    /// Directories that are queued or being read.
    pending: AtomicUsize,
    finish: Mutex<Option<FinishFn<'a, R>>>,
}

enum Task<'a, R> {
    Plan(ScanUnit<'a, R>),
    Directory {
        unit: Arc<ActiveUnit<'a, R>>,
        folder: usize,
        path: PathBuf,
        depth: usize,
        /// Id for [`WalkRules::visitor`].
        id: u32,
    },
}

struct Subfolders {
    paths: Vec<PathBuf>,
    ids: SubfolderIds,
}

impl<R> Task<'_, R> {
    fn label(&self) -> &Arc<str> {
        match self {
            Self::Plan(unit) => &unit.label,
            Self::Directory { unit, .. } => &unit.label,
        }
    }
}

/// What one task produced.
struct Step<'a, R> {
    tasks: Vec<Task<'a, R>>,
    discovered: Vec<ScanUnit<'a, R>>,
    /// Rows of the unit that this task completed.
    finished: Option<Vec<R>>,
}

impl<R> Step<'_, R> {
    fn interrupted() -> Self {
        Self {
            tasks: Vec::new(),
            discovered: Vec::new(),
            finished: None,
        }
    }
}

struct QueueState<'a, R> {
    tasks: VecDeque<Task<'a, R>>,
    /// Tasks that are queued or running.
    outstanding: usize,
    running_workers: usize,
    worker_panicked: bool,
    current: Arc<str>,
    finished: u32,
    total: u32,
    rows: Vec<R>,
}

struct WalkPool<'a, 'c, R> {
    state: Mutex<QueueState<'a, R>>,
    task_ready: Condvar,
    worker_exited: Condvar,
    cancel: &'c CancelToken,
    entries: AtomicU64,
    bytes: AtomicU64,
}

/// Keeps the worker count right even if a worker panics, so nobody waits forever.
struct WorkerExit<'p, 'a, 'c, R>(&'p WalkPool<'a, 'c, R>);

impl<R> Drop for WorkerExit<'_, '_, '_, R> {
    fn drop(&mut self) {
        let mut state = self.0.lock();
        state.running_workers -= 1;
        state.worker_panicked |= std::thread::panicking();
        drop(state);
        self.0.task_ready.notify_all();
        self.0.worker_exited.notify_all();
    }
}

impl<'a, R: Send + 'a> WalkPool<'a, '_, R> {
    fn next_task(&self) -> Option<Task<'a, R>> {
        let mut state = self.lock();
        loop {
            if self.cancel.is_cancelled() || state.worker_panicked || state.outstanding == 0 {
                return None;
            }
            if let Some(task) = state.tasks.pop_back() {
                state.current = Arc::clone(task.label());
                return Some(task);
            }
            state = self
                .task_ready
                .wait(state)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
        }
    }

    fn work(&self) {
        let _exit = WorkerExit(self);
        while let Some(task) = self.next_task() {
            let step = match task {
                Task::Plan(unit) => self.plan(unit),
                Task::Directory {
                    unit,
                    folder,
                    path,
                    depth,
                    id,
                } => self.read(&unit, folder, &path, depth, id),
            };
            self.record(step);
        }
    }

    fn plan(&self, unit: ScanUnit<'a, R>) -> Step<'a, R> {
        let plan = (unit.plan)(self.cancel);
        if self.cancel.is_cancelled() {
            return Step::interrupted();
        }
        if plan.folders.is_empty() {
            return Step {
                tasks: Vec::new(),
                discovered: plan.discovered,
                finished: Some((plan.finish)(&[])),
            };
        }

        let mut counters = Vec::with_capacity(plan.folders.len());
        let mut paths = Vec::with_capacity(plan.folders.len());
        for folder in plan.folders {
            counters.push(FolderCounters::new(folder.rules));
            paths.push(folder.path);
        }
        let active = Arc::new(ActiveUnit {
            label: unit.label,
            pending: AtomicUsize::new(paths.len()),
            folders: counters,
            finish: Mutex::new(Some(plan.finish)),
        });
        Step {
            tasks: paths
                .into_iter()
                .enumerate()
                .map(|(folder, path)| Task::Directory {
                    unit: Arc::clone(&active),
                    folder,
                    path,
                    depth: 0,
                    id: 0,
                })
                .collect(),
            discovered: plan.discovered,
            finished: None,
        }
    }

    fn read(
        &self,
        unit: &Arc<ActiveUnit<'a, R>>,
        folder: usize,
        path: &Path,
        depth: usize,
        id: u32,
    ) -> Step<'a, R> {
        let Some(children) = self.read_directory(&unit.folders[folder], path, depth, id) else {
            return Step::interrupted();
        };

        // Children are added before this directory is removed, so the count cannot reach zero
        // while part of the unit is still queued.
        unit.pending
            .fetch_add(children.paths.len(), Ordering::Relaxed);
        let finished = (unit.pending.fetch_sub(1, Ordering::AcqRel) == 1).then(|| {
            let totals: Vec<FolderTotals> =
                unit.folders.iter().map(FolderCounters::totals).collect();
            let finish = unit
                .finish
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .take();
            finish.map_or_else(Vec::new, |finish| finish(&totals))
        });
        Step {
            tasks: children
                .paths
                .into_iter()
                .enumerate()
                .map(|(index, path)| Task::Directory {
                    unit: Arc::clone(unit),
                    folder,
                    path,
                    depth: depth + 1,
                    id: children.ids.get(index),
                })
                .collect(),
            discovered: Vec::new(),
            finished,
        }
    }

    /// Adds the files directly inside `dir` to `counters` and returns the subfolders to read next,
    /// or `None` if the scan was cancelled part-way.
    fn read_directory(
        &self,
        counters: &FolderCounters<'_>,
        dir: &Path,
        depth: usize,
        id: u32,
    ) -> Option<Subfolders> {
        let rules = counters.rules;
        let mut subfolders = Vec::new();
        let report = |files, newest_file, unreadable, subfolders: Vec<PathBuf>| {
            let ids = rules.visitor.map_or(SubfolderIds::AllSame(0), |visitor| {
                visitor.visit(DirectoryReport {
                    id,
                    files,
                    newest_file,
                    unreadable,
                    subfolders: &subfolders,
                })
            });
            Some(Subfolders {
                paths: subfolders,
                ids,
            })
        };
        if counters.capped.load(Ordering::Relaxed) {
            return report(FolderTotals::default(), None, false, subfolders);
        }
        let Ok(entries) = fs::read_dir(dir) else {
            counters.add(FolderTotals {
                unreadable: 1,
                ..FolderTotals::default()
            });
            return report(FolderTotals::default(), None, true, subfolders);
        };

        let mut totals = FolderTotals::default();
        let mut newest_file = None;
        let mut entry_count: u64 = 0;
        for entry in entries.flatten() {
            if self.cancel.is_cancelled() {
                return None;
            }
            if let Some(max_entries) = rules.max_entries
                && counters.visited.fetch_add(1, Ordering::Relaxed) >= max_entries
            {
                totals.capped = true;
                break;
            }
            entry_count += 1;

            // `entry.metadata()` reads the `WIN32_FIND_DATAW` cached by the listing, so it needs no
            // extra system call and does not follow symlinks or NTFS reparse points.
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if entry_is_cloud_or_reparse(&meta, || entry.path()) {
                totals.reparse_skipped = totals.reparse_skipped.saturating_add(1);
                continue;
            }
            let is_dir = meta.is_dir();
            if (is_dir && rules.max_depth.is_some_and(|max_depth| depth >= max_depth))
                || (!is_dir && !meta.is_file())
            {
                continue;
            }

            // Building the full path is the expensive part, so plain file counting avoids it.
            let needs_path = rules.excluded.is_some()
                || rules.accepts_file.is_some()
                || rules.physical_sizes.is_some();
            if is_dir || needs_path {
                let path = entry.path();
                if rules
                    .excluded
                    .is_some_and(|excluded| excluded.contains(&normalize_comparable(&path)))
                {
                    continue;
                }
                if is_dir {
                    subfolders.push(path);
                    continue;
                }
                if rules.accepts_file.is_some_and(|accepts| !accepts(&path)) {
                    continue;
                }
                totals.bytes += rules
                    .physical_sizes
                    .map_or(meta.len(), |platform| physical_len(platform, &path, &meta));
            } else {
                totals.bytes += meta.len();
            }
            totals.file_count += 1;
            if rules.visitor.is_some() {
                newest_file = newest_file.max(meta.modified().ok());
            }
        }

        counters.add(totals);
        self.entries.fetch_add(entry_count, Ordering::Relaxed);
        self.bytes.fetch_add(totals.bytes, Ordering::Relaxed);
        report(totals, newest_file, false, subfolders)
    }

    fn record(&self, step: Step<'a, R>) {
        let added = step.tasks.len() + step.discovered.len();
        let mut state = self.lock();
        state.outstanding = state.outstanding + added - 1;
        state.total = state
            .total
            .saturating_add(u32::try_from(step.discovered.len()).unwrap_or(u32::MAX));
        if let Some(rows) = step.finished {
            state.finished += 1;
            state.rows.extend(rows);
        }
        // Workers take from the back: a unit's own folders come next, new locations come last.
        state.tasks.extend(step.tasks);
        for unit in step.discovered {
            state.tasks.push_front(Task::Plan(unit));
        }
        let wake_others = added > 1 || state.outstanding == 0;
        drop(state);
        if wake_others {
            self.task_ready.notify_all();
        }
    }
}

impl<'a, R> WalkPool<'a, '_, R> {
    fn lock(&self) -> MutexGuard<'_, QueueState<'a, R>> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// Runs `units` on 2-6 workers and returns once all of them finished or `cancel` was requested.
///
/// `on_progress` runs on the calling thread without any lock held. It returns `false` when the
/// report could not be delivered, and its rows are then offered again with the next one.
pub(crate) fn run_units<'a, R: Clone + Send + 'a>(
    units: Vec<ScanUnit<'a, R>>,
    cancel: &CancelToken,
    on_progress: &mut dyn FnMut(WalkProgress<'_, R>) -> bool,
) -> WalkOutcome<R> {
    let pool = WalkPool {
        state: Mutex::new(QueueState {
            outstanding: units.len(),
            running_workers: 0,
            worker_panicked: false,
            current: units
                .first()
                .map_or_else(|| Arc::from(""), |unit| Arc::clone(&unit.label)),
            finished: 0,
            total: u32::try_from(units.len()).unwrap_or(u32::MAX),
            rows: Vec::new(),
            tasks: units.into_iter().rev().map(Task::Plan).collect(),
        }),
        task_ready: Condvar::new(),
        worker_exited: Condvar::new(),
        cancel,
        entries: AtomicU64::new(0),
        bytes: AtomicU64::new(0),
    };

    let worker_count = std::thread::available_parallelism()
        .map_or(MAX_WORKERS, NonZeroUsize::get)
        .clamp(MIN_WORKERS, MAX_WORKERS);

    std::thread::scope(|scope| {
        for _ in 0..worker_count {
            pool.lock().running_workers += 1;
            let spawned = std::thread::Builder::new()
                .name("caliber-hygiene-scan".to_string())
                .spawn_scoped(scope, || pool.work());
            if let Err(err) = spawned {
                pool.lock().running_workers -= 1;
                tracing::warn!(error = %err, "Failed to start a Hygiene scan worker");
            }
        }

        let mut delivered_rows = 0;
        let mut state = pool.lock();
        if state.running_workers == 0 && state.outstanding > 0 {
            state.running_workers = 1;
            drop(state);
            pool.work();
            state = pool.lock();
        }
        while state.running_workers > 0 {
            let (next, timeout) = pool
                .worker_exited
                .wait_timeout(state, PROGRESS_INTERVAL)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            state = next;
            if !timeout.timed_out() || cancel.is_cancelled() {
                continue;
            }
            let rows = state.rows[delivered_rows..].to_vec();
            let (finished, total) = (state.finished, state.total);
            let current = Arc::clone(&state.current);
            drop(state);
            let delivered = on_progress(WalkProgress {
                finished,
                total,
                entries: pool.entries.load(Ordering::Relaxed),
                bytes: pool.bytes.load(Ordering::Relaxed),
                current: &current,
                rows: &rows,
            });
            if delivered {
                delivered_rows += rows.len();
            }
            state = pool.lock();
        }
    });

    let state = pool
        .state
        .into_inner()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    WalkOutcome {
        rows: state.rows,
        finished: state.finished,
        total: state.total,
    }
}

/// Returns the logical size of each path in the same order, or `None` if `cancel` was requested.
pub(crate) fn measure_paths(paths: &[PathBuf], cancel: &CancelToken) -> Option<Vec<u64>> {
    let mut sizes = vec![0; paths.len()];
    let mut folders = Vec::new();
    let mut folder_indexes = Vec::new();
    for (index, path) in paths.iter().enumerate() {
        if cancel.is_cancelled() {
            return None;
        }
        let Ok(meta) = fs::symlink_metadata(path) else {
            continue;
        };
        if path_is_cloud_or_reparse(path, &meta) {
            continue;
        }
        if meta.is_file() {
            sizes[index] = meta.len();
        } else if meta.is_dir() {
            folder_indexes.push(index);
            folders.push(WalkFolder {
                path: path.clone(),
                rules: WalkRules::default(),
            });
        }
    }
    if folders.is_empty() {
        return Some(sizes);
    }

    let unit = ScanUnit::new("", move |_| {
        UnitPlan::measure(folders, |totals| totals.iter().map(|t| t.bytes).collect())
    });
    let outcome = run_units(vec![unit], cancel, &mut |_| true);
    if outcome.is_incomplete() {
        return None;
    }
    for (index, bytes) in folder_indexes.into_iter().zip(outcome.rows) {
        sizes[index] = bytes;
    }
    Some(sizes)
}

pub(crate) fn physical_len(
    platform: &dyn HygienePlatform,
    path: &Path,
    meta: &fs::Metadata,
) -> u64 {
    #[cfg(windows)]
    let attributes = {
        use std::os::windows::fs::MetadataExt;
        meta.file_attributes()
    };
    #[cfg(not(windows))]
    let attributes = 0;
    platform.physical_file_size(path, attributes, meta.len())
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;

    fn write_file(path: &Path, len: usize) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, vec![7_u8; len]).unwrap();
    }

    fn measure(path: &Path, rules: WalkRules<'_>) -> FolderTotals {
        let folder = WalkFolder {
            path: path.to_path_buf(),
            rules,
        };
        let unit = ScanUnit::new("folder", move |_| {
            UnitPlan::measure(vec![folder], |totals| totals.to_vec())
        });
        let outcome = run_units(vec![unit], &CancelToken::default(), &mut |_| true);
        assert!(!outcome.is_incomplete());
        outcome.rows[0]
    }

    #[test]
    fn counts_files_at_every_level_and_never_follows_links() {
        let dir = TempDir::new().unwrap();
        let root = dir.path().join("root");
        let outside = dir.path().join("outside");
        write_file(&root.join("top.bin"), 10);
        write_file(&outside.join("large.bin"), 5_000);
        let mut deep = root.clone();
        for _ in 0..40 {
            deep.push("d");
        }
        write_file(&deep.join("deep.bin"), 300);

        #[cfg(windows)]
        {
            let status = std::process::Command::new("cmd")
                .args(["/C", "mklink", "/J"])
                .arg(root.join("link"))
                .arg(&outside)
                .status()
                .unwrap();
            assert!(status.success(), "mklink /J should succeed");
        }

        assert_eq!(
            measure(&root, WalkRules::default()),
            FolderTotals {
                bytes: 310,
                file_count: 2,
                reparse_skipped: u32::from(cfg!(windows)),
                unreadable: 0,
                capped: false,
            }
        );
    }

    #[cfg(windows)]
    #[test]
    fn folders_that_deny_access_are_counted() {
        let dir = TempDir::new().unwrap();
        write_file(&dir.path().join("open").join("a.bin"), 10);
        let locked = dir.path().join("locked");
        write_file(&locked.join("b.bin"), 100);
        let icacls = |args: &[&str]| {
            let output = std::process::Command::new("icacls")
                .arg(&locked)
                .args(args)
                .output()
                .unwrap();
            assert!(output.status.success(), "icacls {args:?}: {output:?}");
        };

        // Nobody (`S-1-1-0` is Everyone) may list the folder.
        icacls(&["/deny", "*S-1-1-0:(RD)"]);
        let totals = measure(dir.path(), WalkRules::default());
        icacls(&["/reset"]);

        assert_eq!(totals.bytes, 10);
        assert_eq!(totals.unreadable, 1);
    }

    #[test]
    fn rules_limit_depth_file_types_and_excluded_folders() {
        let dir = TempDir::new().unwrap();
        let root = dir.path();
        write_file(&root.join("disk.vhdx"), 1);
        write_file(&root.join("notes.txt"), 10);
        write_file(&root.join("one").join("disk.vhdx"), 100);
        write_file(&root.join("one").join("two").join("disk.vhdx"), 1_000);
        write_file(&root.join("skipped").join("disk.vhdx"), 10_000);

        let excluded = HashSet::from([normalize_comparable(&root.join("skipped"))]);
        let only_disks: fn(&Path) -> bool = |path| path.extension().is_some_and(|e| e == "vhdx");
        let rules = WalkRules {
            max_depth: Some(1),
            excluded: Some(&excluded),
            accepts_file: Some(only_disks),
            ..WalkRules::default()
        };
        assert_eq!(measure(root, rules).bytes, 101);
        assert_eq!(
            measure(
                root,
                WalkRules {
                    max_depth: None,
                    ..rules
                }
            )
            .bytes,
            1_101
        );
        assert_eq!(measure(root, WalkRules::default()).bytes, 11_111);
    }

    #[test]
    fn safety_cap_stops_one_folder_and_marks_it_as_a_lower_bound() {
        let dir = TempDir::new().unwrap();
        for folder in ["a", "b", "c"] {
            for index in 0..10 {
                write_file(&dir.path().join(folder).join(format!("{index}.bin")), 5);
            }
        }

        let capped = measure(
            dir.path(),
            WalkRules {
                max_entries: Some(12),
                ..WalkRules::default()
            },
        );
        assert!(capped.capped);
        assert!(capped.file_count <= 12, "{capped:?}");
        assert_eq!(capped.bytes, u64::from(capped.file_count) * 5);

        // 3 folders + 30 files is exactly the cap, so nothing is missing.
        let full = measure(
            dir.path(),
            WalkRules {
                max_entries: Some(33),
                ..WalkRules::default()
            },
        );
        assert!(!full.capped);
        assert_eq!(full.file_count, 30);
    }

    #[test]
    fn discovered_units_join_the_same_scan() {
        let units = vec![ScanUnit::new("find", |_| {
            UnitPlan::discovered(vec![
                ScanUnit::new("first", |_| UnitPlan::ready(vec![1])),
                ScanUnit::new("second", |_| UnitPlan::ready(vec![2])),
            ])
        })];
        let mut outcome = run_units(units, &CancelToken::default(), &mut |_| true);
        outcome.rows.sort_unstable();
        assert_eq!(outcome.rows, [1, 2]);
        assert_eq!((outcome.finished, outcome.total), (3, 3));
    }

    #[test]
    fn cancelling_keeps_finished_rows_and_reports_nothing_for_interrupted_units() {
        let cancel = CancelToken::default();
        let units = vec![
            ScanUnit::new("finished", |_| UnitPlan::ready(vec!["finished"])),
            ScanUnit::new("interrupted", |cancel: &CancelToken| {
                while !cancel.is_cancelled() {
                    std::thread::sleep(Duration::from_millis(5));
                }
                UnitPlan::ready(vec!["interrupted"])
            }),
        ];
        let mut seen_rows = Vec::new();
        let outcome = run_units(units, &cancel, &mut |progress| {
            seen_rows.extend_from_slice(progress.rows);
            if !seen_rows.is_empty() {
                cancel.cancel();
            }
            true
        });

        assert_eq!(seen_rows, ["finished"]);
        assert_eq!(outcome.rows, ["finished"]);
        assert_eq!((outcome.finished, outcome.total), (1, 2));
        assert!(outcome.is_incomplete());
    }

    #[test]
    fn rows_are_offered_again_until_a_progress_report_is_delivered() {
        let done = AtomicBool::new(false);
        let units = vec![
            ScanUnit::new("row", |_| UnitPlan::ready(vec![1])),
            ScanUnit::new("slow", |_| {
                while !done.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_millis(5));
                }
                UnitPlan::ready(vec![2])
            }),
        ];
        let mut offers = Vec::new();
        let outcome = run_units(units, &CancelToken::default(), &mut |progress| {
            if offers.is_empty() && progress.rows.is_empty() {
                return true;
            }
            offers.push(progress.rows.to_vec());
            done.store(offers.len() >= 3, Ordering::Relaxed);
            offers.len() == 2
        });

        assert_eq!(offers[..3], [vec![1], vec![1], vec![]]);
        assert_eq!(outcome.rows, [1, 2]);
    }

    #[test]
    fn measure_paths_keeps_order_and_refuses_partial_sizes() {
        let dir = TempDir::new().unwrap();
        let folder = dir.path().join("folder");
        let file = dir.path().join("file.bin");
        write_file(&folder.join("a").join("a.bin"), 40);
        write_file(&folder.join("b.bin"), 2);
        write_file(&file, 7);
        let paths = [dir.path().join("missing"), folder, file];

        let cancel = CancelToken::default();
        assert_eq!(measure_paths(&paths, &cancel), Some(vec![0, 42, 7]));
        cancel.cancel();
        assert_eq!(measure_paths(&paths, &cancel), None);
    }

    #[cfg(windows)]
    #[test]
    fn walker_counts_wof_compressed_regular_files_instead_of_skipping_them() {
        let dir = TempDir::new().unwrap();
        let folder = dir.path().join("wof-folder");
        fs::create_dir(&folder).unwrap();
        let wof_file = folder.join("compressed.bin");
        if !crate::core::platform::reparse::try_create_wof_compressed_file(&wof_file, 65_536) {
            return;
        }

        let cancel = CancelToken::default();
        let sizes = measure_paths(&[folder.clone(), wof_file.clone()], &cancel).unwrap();
        assert_eq!(sizes, vec![65_536, 65_536]);

        let unit = ScanUnit::new("wof", move |_| {
            UnitPlan::measure(
                vec![WalkFolder {
                    path: folder,
                    rules: WalkRules::default(),
                }],
                |totals| totals.to_vec(),
            )
        });
        let outcome = run_units(vec![unit], &cancel, &mut |_| true);
        assert_eq!(outcome.rows.len(), 1);
        assert_eq!(outcome.rows[0].file_count, 1);
        assert_eq!(outcome.rows[0].bytes, 65_536);
        assert_eq!(outcome.rows[0].reparse_skipped, 0);
    }
}
