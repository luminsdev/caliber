use std::collections::VecDeque;
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use specta::Type;

use crate::core::atomic_io::{ensure_path_not_reparse, rename_with_retry};
use crate::core::error::{AppError, ErrorCode};
use crate::core::module::ModuleId;
use crate::core::platform::processes::ProcessPriority;

pub const DEFAULT_AUDIT_MAX_BYTES: u64 = 5 * 1024 * 1024;
pub const AUDIT_RING_CAPACITY: usize = 500;
const TAIL_CHUNK_SIZE: usize = 64 * 1024;

static ENTRY_SEQUENCE: AtomicU64 = AtomicU64::new(1);
static BOOT_NONCE: OnceLock<String> = OnceLock::new();

fn boot_nonce() -> &'static str {
    BOOT_NONCE.get_or_init(|| {
        format!(
            "{}-{}",
            std::process::id(),
            Timestamp::now().as_millisecond()
        )
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum AuditOutcome {
    Success,
    Failed,
    DryRun,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PinnedProcessTarget {
    pub pid: u32,
    pub process_name: String,
    pub creation_time: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum UndoAction {
    #[serde(rename_all = "camelCase")]
    SwitchPowerPlan {
        plan_guid: String,
        plan_name: String,
    },
    StopKeepAwake,
    #[serde(rename_all = "camelCase")]
    StartKeepAwake {
        duration_minutes: Option<u32>,
        keep_display_on: bool,
    },
    #[serde(rename_all = "camelCase")]
    SetStartupEnabled {
        entry_id: String,
        entry_name: String,
        enabled: bool,
    },
    #[serde(rename_all = "camelCase")]
    SetProcessPriority {
        pid: u32,
        process_name: String,
        creation_time: String,
        priority: ProcessPriority,
    },
    #[serde(rename_all = "camelCase")]
    UntameProcesses {
        target_name: String,
        targets: Vec<PinnedProcessTarget>,
    },
    #[serde(rename_all = "camelCase")]
    SetModuleEnabled {
        module: ModuleId,
        enabled: bool,
    },
    #[serde(rename_all = "camelCase")]
    SetFpsTracking {
        enabled: bool,
    },
    #[serde(rename_all = "camelCase")]
    SetLaunchAtSignIn {
        enabled: bool,
    },
}

impl UndoAction {
    pub fn describe(&self) -> String {
        match self {
            Self::SwitchPowerPlan { plan_name, .. } => format!("Switch back to {plan_name}"),
            Self::StopKeepAwake => "Stop Keep Awake".to_string(),
            Self::StartKeepAwake {
                duration_minutes, ..
            } => match duration_minutes {
                Some(mins) => format!("Restore Keep Awake ({mins}m)"),
                None => "Restore Keep Awake".to_string(),
            },
            Self::SetStartupEnabled {
                entry_name,
                enabled,
                ..
            } => {
                if *enabled {
                    format!("Re-enable \"{entry_name}\" at sign-in")
                } else {
                    format!("Disable \"{entry_name}\" at sign-in")
                }
            }
            Self::SetProcessPriority {
                pid,
                process_name,
                priority,
                ..
            } => format!(
                "Restore {process_name} (PID {pid}) priority to {}",
                priority.display_label()
            ),
            Self::UntameProcesses {
                target_name,
                targets,
            } => {
                if targets.len() == 1 {
                    format!(
                        "Remove Efficiency mode from {} (PID {})",
                        targets[0].process_name, targets[0].pid
                    )
                } else {
                    format!(
                        "Remove Efficiency mode from {target_name} ({} processes)",
                        targets.len()
                    )
                }
            }
            Self::SetModuleEnabled { module, enabled } => {
                if *enabled {
                    format!("Re-enable {} module", module.display_name())
                } else {
                    format!("Disable {} module", module.display_name())
                }
            }
            Self::SetFpsTracking { enabled } => {
                if *enabled {
                    "Re-enable FPS tracking".to_string()
                } else {
                    "Disable FPS tracking".to_string()
                }
            }
            Self::SetLaunchAtSignIn { enabled } => {
                if *enabled {
                    "Start Caliber at sign-in again".to_string()
                } else {
                    "Stop starting Caliber at sign-in".to_string()
                }
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuditUndoLookup {
    NotFound,
    AlreadyReverted { reverted_by_id: String },
    Entry(Box<AuditEntry>),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AuditEntry {
    pub id: String,
    pub timestamp: String,
    pub module: String,
    pub action: String,
    pub target: String,
    pub dry_run: bool,
    pub outcome: AuditOutcome,
    pub undo_hint: Option<String>,
    pub undo_action: Option<UndoAction>,
    pub undoes_entry_id: Option<String>,
    pub error_code: Option<ErrorCode>,
}

impl AuditEntry {
    pub fn new(
        module: impl Into<String>,
        action: impl Into<String>,
        target: impl Into<String>,
        dry_run: bool,
        outcome: AuditOutcome,
    ) -> Self {
        let now = Timestamp::now();
        let seq = ENTRY_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        Self {
            id: format!("{}-{seq}", boot_nonce()),
            timestamp: now.to_string(),
            module: module.into(),
            action: action.into(),
            target: target.into(),
            dry_run,
            outcome,
            undo_hint: None,
            undo_action: None,
            undoes_entry_id: None,
            error_code: None,
        }
    }

    pub fn with_undo_hint(mut self, hint: impl Into<String>) -> Self {
        self.undo_hint = Some(hint.into());
        self
    }

    pub fn with_undo_action(mut self, action: UndoAction) -> Self {
        self.undo_action = Some(action);
        self
    }

    pub fn with_undoes_entry_id(mut self, entry_id: impl Into<String>) -> Self {
        self.undoes_entry_id = Some(entry_id.into());
        self
    }

    pub fn with_error_code(mut self, code: ErrorCode) -> Self {
        self.error_code = Some(code);
        self
    }
}

struct AuditLogInner {
    /// Cached newest-first entries spanning `audit.jsonl` and `audit.1.jsonl`,
    /// bounded to [`AUDIT_RING_CAPACITY`]. `None` until lazily hydrated on the
    /// first non-zero [`AuditLog::recent`] call.
    ring: Option<VecDeque<AuditEntry>>,
    /// Number of valid entries currently residing in the active `audit.jsonl`
    /// file at the front of `ring`. Used during rotation to evict entries from
    /// the overwritten prior `audit.1.jsonl` generation so in-memory state stays
    /// strictly identical to disk across any number of rotations.
    active_file_entries: usize,
}

pub struct AuditLog {
    path: PathBuf,
    max_bytes: u64,
    inner: Mutex<AuditLogInner>,
}

impl AuditLog {
    pub fn new(path: PathBuf) -> Self {
        Self::with_max_bytes(path, DEFAULT_AUDIT_MAX_BYTES)
    }

    pub fn with_max_bytes(path: PathBuf, max_bytes: u64) -> Self {
        Self {
            path,
            max_bytes,
            inner: Mutex::new(AuditLogInner {
                ring: None,
                active_file_entries: 0,
            }),
        }
    }

    pub fn record(&self, entry: AuditEntry) -> Result<AuditEntry, AppError> {
        let line = serde_json::to_string(&entry).map_err(|err| {
            AppError::internal(ErrorCode::AuditIo, "Failed to serialize audit log entry")
                .with_detail(err.to_string())
        })?;
        let payload = format!("{line}\n");
        let incoming_bytes = u64::try_from(payload.len()).unwrap_or(u64::MAX);

        let mut inner = self
            .inner
            .lock()
            .map_err(|_| AppError::internal(ErrorCode::AuditIo, "Audit log lock poisoned"))?;

        if let Some(parent) = self.path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent).map_err(|err| {
                AppError::internal(ErrorCode::AuditIo, "Failed to create audit log directory")
                    .with_detail(err.to_string())
            })?;
        }

        ensure_path_not_reparse(&self.path, true, ErrorCode::AuditIo)?;

        if self.rotate_if_needed(incoming_bytes)? {
            let keep = inner.active_file_entries.min(AUDIT_RING_CAPACITY);
            if let Some(ring) = inner.ring.as_mut() {
                ring.truncate(keep);
            }
            inner.active_file_entries = 0;
        }

        ensure_path_not_reparse(&self.path, true, ErrorCode::AuditIo)?;

        {
            let mut file = OpenOptions::new()
                .create(true)
                .read(true)
                .append(true)
                .open(&self.path)
                .map_err(|err| {
                    AppError::internal(ErrorCode::AuditIo, "Failed to open audit log file")
                        .with_detail(err.to_string())
                })?;

            let existing_len = file
                .metadata()
                .map_err(|err| {
                    AppError::internal(ErrorCode::AuditIo, "Failed to stat audit log file")
                        .with_detail(err.to_string())
                })?
                .len();

            let needs_leading_newline = if existing_len > 0 {
                file.seek(SeekFrom::End(-1)).map_err(|err| {
                    AppError::internal(ErrorCode::AuditIo, "Failed to inspect audit log tail")
                        .with_detail(err.to_string())
                })?;
                let mut last_byte = [0_u8; 1];
                file.read_exact(&mut last_byte).map_err(|err| {
                    AppError::internal(ErrorCode::AuditIo, "Failed to read audit log tail")
                        .with_detail(err.to_string())
                })?;
                last_byte[0] != b'\n'
            } else {
                false
            };

            let write_buf = if needs_leading_newline {
                format!("\n{payload}")
            } else {
                payload
            };

            file.write_all(write_buf.as_bytes()).map_err(|err| {
                AppError::internal(ErrorCode::AuditIo, "Failed to append audit log entry")
                    .with_detail(err.to_string())
            })?;

            file.sync_data().map_err(|err| {
                AppError::internal(ErrorCode::AuditIo, "Failed to flush audit log entry")
                    .with_detail(err.to_string())
            })?;
        }

        if let Some(ring) = inner.ring.as_mut() {
            ring.push_front(entry.clone());
            if ring.len() > AUDIT_RING_CAPACITY {
                ring.pop_back();
            }
            inner.active_file_entries = inner.active_file_entries.saturating_add(1);
        }

        Ok(entry)
    }

    pub fn recent(&self, limit: usize) -> Result<Vec<AuditEntry>, AppError> {
        if limit == 0 {
            return Ok(Vec::new());
        }

        let mut inner = self
            .inner
            .lock()
            .map_err(|_| AppError::internal(ErrorCode::AuditIo, "Audit log lock poisoned"))?;

        if inner.ring.is_none() {
            let (entries, active_count) = self.hydrate_ring()?;
            inner.ring = Some(entries);
            inner.active_file_entries = active_count;
        }

        let take_count = limit.min(AUDIT_RING_CAPACITY);
        let Some(ring) = inner.ring.as_ref() else {
            return Ok(Vec::new());
        };

        Ok(ring.iter().take(take_count).cloned().collect())
    }

    pub fn lookup_for_undo(&self, entry_id: &str) -> Result<AuditUndoLookup, AppError> {
        let trimmed = entry_id.trim();
        if trimmed.is_empty() {
            return Ok(AuditUndoLookup::NotFound);
        }

        let mut inner = self
            .inner
            .lock()
            .map_err(|_| AppError::internal(ErrorCode::AuditIo, "Audit log lock poisoned"))?;

        if inner.ring.is_none() {
            let (entries, active_count) = self.hydrate_ring()?;
            inner.ring = Some(entries);
            inner.active_file_entries = active_count;
        }

        let Some(ring) = inner.ring.as_ref() else {
            return Ok(AuditUndoLookup::NotFound);
        };

        let mut matched: Option<AuditEntry> = None;
        for entry in ring {
            if entry.outcome == AuditOutcome::Success
                && entry.undoes_entry_id.as_deref() == Some(trimmed)
            {
                return Ok(AuditUndoLookup::AlreadyReverted {
                    reverted_by_id: entry.id.clone(),
                });
            }
            if matched.is_none() && entry.id == trimmed {
                matched = Some(entry.clone());
            }
        }

        Ok(match matched {
            Some(entry) => AuditUndoLookup::Entry(Box::new(entry)),
            None => AuditUndoLookup::NotFound,
        })
    }

    fn hydrate_ring(&self) -> Result<(VecDeque<AuditEntry>, usize), AppError> {
        let mut entries = read_tail_entries(&self.path, AUDIT_RING_CAPACITY)?;
        let active_count = entries.len();

        if entries.len() < AUDIT_RING_CAPACITY {
            let rotated = rotated_path(&self.path);
            let remaining = AUDIT_RING_CAPACITY - entries.len();
            let older = read_tail_entries(&rotated, remaining)?;
            entries.extend(older);
        }

        Ok((VecDeque::from(entries), active_count))
    }

    fn rotate_if_needed(&self, incoming_bytes: u64) -> Result<bool, AppError> {
        ensure_path_not_reparse(&self.path, true, ErrorCode::AuditIo)?;
        let current_len = match fs::symlink_metadata(&self.path) {
            Ok(meta) => meta.len(),
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(false),
            Err(err) => {
                return Err(AppError::internal(
                    ErrorCode::AuditIo,
                    "Failed to stat audit log file",
                )
                .with_detail(err.to_string()));
            }
        };

        if current_len == 0 || current_len.saturating_add(incoming_bytes) <= self.max_bytes {
            return Ok(false);
        }

        let rotated = rotated_path(&self.path);
        ensure_path_not_reparse(&rotated, true, ErrorCode::AuditIo)?;
        rename_with_retry(&self.path, &rotated, ErrorCode::AuditIo)?;
        Ok(true)
    }
}

fn rotated_path(path: &Path) -> PathBuf {
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("audit");
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("jsonl");
    path.with_file_name(format!("{stem}.1.{ext}"))
}

fn read_tail_entries(path: &Path, max_entries: usize) -> Result<Vec<AuditEntry>, AppError> {
    read_tail_entries_with_chunk_size(path, max_entries, TAIL_CHUNK_SIZE)
}

fn read_tail_entries_with_chunk_size(
    path: &Path,
    max_entries: usize,
    chunk_size: usize,
) -> Result<Vec<AuditEntry>, AppError> {
    if max_entries == 0 {
        return Ok(Vec::new());
    }

    ensure_path_not_reparse(path, true, ErrorCode::AuditIo)?;

    let mut file = match OpenOptions::new().read(true).open(path) {
        Ok(file) => file,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => {
            return Err(
                AppError::internal(ErrorCode::AuditIo, "Failed to read audit log file")
                    .with_detail(err.to_string()),
            );
        }
    };

    let file_len = file
        .metadata()
        .map_err(|err| {
            AppError::internal(ErrorCode::AuditIo, "Failed to stat audit log file")
                .with_detail(err.to_string())
        })?
        .len();

    if file_len == 0 {
        return Ok(Vec::new());
    }

    let chunk_size = u64::try_from(chunk_size.max(1)).unwrap_or(TAIL_CHUNK_SIZE as u64);
    let mut remaining = file_len;
    // Raw byte segments belonging to an unfinished line spanning chunk boundaries,
    // stored tail-most first so reassembly runs in O(line_len) without multi-byte UTF-8 splits.
    let mut carry_chunks: Vec<Vec<u8>> = Vec::new();
    let mut entries = Vec::with_capacity(max_entries.min(AUDIT_RING_CAPACITY));

    while remaining > 0 && entries.len() < max_entries {
        let to_read_u64 = remaining.min(chunk_size);
        let start = remaining - to_read_u64;
        let to_read = usize::try_from(to_read_u64).unwrap_or(TAIL_CHUNK_SIZE);

        file.seek(SeekFrom::Start(start)).map_err(|err| {
            AppError::internal(ErrorCode::AuditIo, "Failed to seek audit log file")
                .with_detail(err.to_string())
        })?;

        let mut chunk = vec![0_u8; to_read];
        file.read_exact(&mut chunk).map_err(|err| {
            AppError::internal(ErrorCode::AuditIo, "Failed to read audit log chunk")
                .with_detail(err.to_string())
        })?;
        remaining = start;

        let mut segments = chunk.rsplit(|&byte| byte == b'\n');
        let Some(rightmost) = segments.next() else {
            continue;
        };

        if let Some(next_segment) = segments.next() {
            let line = assemble_line(rightmost, &mut carry_chunks);
            if let Some(entry) = parse_audit_line(&line, path) {
                entries.push(entry);
                if entries.len() >= max_entries {
                    return Ok(entries);
                }
            }

            let mut pending = next_segment;
            for earlier in segments {
                if let Some(entry) = parse_audit_line(pending, path) {
                    entries.push(entry);
                    if entries.len() >= max_entries {
                        return Ok(entries);
                    }
                }
                pending = earlier;
            }

            if !pending.is_empty() {
                carry_chunks.push(pending.to_vec());
            }
        } else if !rightmost.is_empty() {
            carry_chunks.push(rightmost.to_vec());
        }
    }

    if entries.len() < max_entries && !carry_chunks.is_empty() {
        let line = assemble_line(&[], &mut carry_chunks);
        if let Some(entry) = parse_audit_line(&line, path) {
            entries.push(entry);
        }
    }

    Ok(entries)
}

fn assemble_line(prefix: &[u8], carry_chunks: &mut Vec<Vec<u8>>) -> Vec<u8> {
    let total_len = prefix.len() + carry_chunks.iter().map(Vec::len).sum::<usize>();
    let mut line = Vec::with_capacity(total_len);
    line.extend_from_slice(prefix);
    for part in carry_chunks.drain(..).rev() {
        line.extend_from_slice(&part);
    }
    line
}

fn parse_audit_line(raw: &[u8], path: &Path) -> Option<AuditEntry> {
    let raw = raw.strip_suffix(b"\r").unwrap_or(raw);
    if raw.iter().all(u8::is_ascii_whitespace) {
        return None;
    }

    let text = match std::str::from_utf8(raw) {
        Ok(text) => text.trim(),
        Err(err) => {
            tracing::warn!(
                path = %path.display(),
                error = %err,
                "Skipping non-UTF-8 audit log line"
            );
            return None;
        }
    };

    if text.is_empty() {
        return None;
    }

    match serde_json::from_str::<AuditEntry>(text) {
        Ok(entry) => Some(entry),
        Err(err) => {
            tracing::warn!(
                path = %path.display(),
                error = %err,
                "Skipping malformed audit log entry"
            );
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;

    #[test]
    fn recent_returns_empty_when_file_missing() {
        let dir = TempDir::new().unwrap();
        let log = AuditLog::new(dir.path().join("audit.jsonl"));
        assert!(log.recent(20).unwrap().is_empty());
    }

    #[test]
    fn record_and_recent_return_newest_first_with_limit() {
        let dir = TempDir::new().unwrap();
        let log = AuditLog::new(dir.path().join("audit.jsonl"));

        log.record(AuditEntry::new(
            "shell",
            "toggle",
            "monitor",
            false,
            AuditOutcome::Success,
        ))
        .unwrap();
        log.record(
            AuditEntry::new("shell", "toggle", "power", false, AuditOutcome::Success)
                .with_undo_hint("Re-enable power in Settings"),
        )
        .unwrap();
        log.record(
            AuditEntry::new("shell", "toggle", "hygiene", false, AuditOutcome::Failed)
                .with_error_code(ErrorCode::ModuleStartFailed),
        )
        .unwrap();

        let entries = log.recent(2).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].target, "hygiene");
        assert_eq!(entries[0].error_code, Some(ErrorCode::ModuleStartFailed));
        assert_eq!(entries[1].target, "power");
        assert_eq!(
            entries[1].undo_hint.as_deref(),
            Some("Re-enable power in Settings")
        );
    }

    #[test]
    fn rotates_when_exceeding_max_bytes() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("audit.jsonl");
        let rotated = dir.path().join("audit.1.jsonl");
        let log = AuditLog::with_max_bytes(path.clone(), 220);

        log.record(AuditEntry::new(
            "shell",
            "toggle",
            "first",
            false,
            AuditOutcome::Success,
        ))
        .unwrap();
        log.record(AuditEntry::new(
            "shell",
            "toggle",
            "second",
            false,
            AuditOutcome::Success,
        ))
        .unwrap();

        assert!(rotated.exists());
        let active_lines = fs::read_to_string(&path).unwrap().lines().count();
        let backup_lines = fs::read_to_string(&rotated).unwrap().lines().count();
        assert_eq!(active_lines, 1);
        assert_eq!(backup_lines, 1);

        let recent = log.recent(10).unwrap();
        assert_eq!(recent.len(), 2);
        assert_eq!(recent[0].target, "second");
        assert_eq!(recent[1].target, "first");
    }

    #[test]
    fn recent_spans_rotated_backup_file_without_dropping_history() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("audit.jsonl");
        let log = AuditLog::with_max_bytes(path.clone(), 500);

        for target in ["first", "second", "third"] {
            log.record(AuditEntry::new(
                "shell",
                "toggle",
                target,
                false,
                AuditOutcome::Success,
            ))
            .unwrap();
        }

        assert!(dir.path().join("audit.1.jsonl").exists());

        let targets: Vec<String> = log
            .recent(10)
            .unwrap()
            .into_iter()
            .map(|entry| entry.target)
            .collect();
        assert_eq!(targets, vec!["third", "second", "first"]);

        let fresh = AuditLog::with_max_bytes(path, 500);
        let fresh_targets: Vec<String> = fresh
            .recent(10)
            .unwrap()
            .into_iter()
            .map(|entry| entry.target)
            .collect();
        assert_eq!(fresh_targets, vec!["third", "second", "first"]);
    }

    #[test]
    fn oversized_entry_larger_than_max_bytes_records_without_looping() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("audit.jsonl");
        let log = AuditLog::with_max_bytes(path, 32);

        let first = log
            .record(AuditEntry::new(
                "hygiene",
                "cache.clean_recycle_bin",
                "oversized-entry-target-exceeding-32-bytes",
                false,
                AuditOutcome::Success,
            ))
            .unwrap();

        let recent = log.recent(5).unwrap();
        assert_eq!(recent.len(), 1);
        assert_eq!(recent[0].id, first.id);

        // Recording a second oversized entry rotates once without looping and retains both.
        let second = log
            .record(AuditEntry::new(
                "hygiene",
                "cache.clean_recycle_bin",
                "second-oversized-entry-target-exceeding-32-bytes",
                false,
                AuditOutcome::Success,
            ))
            .unwrap();

        let recent_after = log.recent(5).unwrap();
        assert_eq!(recent_after.len(), 2);
        assert_eq!(recent_after[0].id, second.id);
        assert_eq!(recent_after[1].id, first.id);
        assert!(dir.path().join("audit.1.jsonl").exists());
    }

    #[test]
    fn recent_reads_backup_when_primary_file_is_missing_or_empty() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("audit.jsonl");
        let rotated = dir.path().join("audit.1.jsonl");

        let e1 = AuditEntry::new("shell", "toggle", "backup-1", false, AuditOutcome::Success);
        let e2 = AuditEntry::new("shell", "toggle", "backup-2", false, AuditOutcome::Success);
        let content = format!(
            "{}\n{}\n",
            serde_json::to_string(&e1).unwrap(),
            serde_json::to_string(&e2).unwrap()
        );
        fs::write(&rotated, content).unwrap();

        // Missing primary file
        let log_missing = AuditLog::new(path.clone());
        let missing_targets: Vec<String> = log_missing
            .recent(10)
            .unwrap()
            .into_iter()
            .map(|e| e.target)
            .collect();
        assert_eq!(missing_targets, vec!["backup-2", "backup-1"]);

        // Empty primary file
        fs::write(&path, b"").unwrap();
        let log_empty = AuditLog::new(path);
        let empty_targets: Vec<String> = log_empty
            .recent(10)
            .unwrap()
            .into_iter()
            .map(|e| e.target)
            .collect();
        assert_eq!(empty_targets, vec!["backup-2", "backup-1"]);
    }

    #[test]
    fn concurrent_record_and_recent_across_rotations_never_fail_with_io_error() {
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering as AtomicOrdering};
        use std::sync::{Arc, Barrier};
        use std::thread;

        let dir = TempDir::new().unwrap();
        let path = dir.path().join("audit.jsonl");
        let log = Arc::new(AuditLog::with_max_bytes(path.clone(), 600));
        let barrier = Arc::new(Barrier::new(8));
        let writers_done = Arc::new(AtomicBool::new(false));
        let error_count = Arc::new(AtomicUsize::new(0));

        let mut writer_handles = Vec::new();
        for writer_id in 0..4_usize {
            let log = Arc::clone(&log);
            let barrier = Arc::clone(&barrier);
            let errors = Arc::clone(&error_count);
            writer_handles.push(thread::spawn(move || {
                barrier.wait();
                for idx in 0..15_usize {
                    let entry = AuditEntry::new(
                        "processes",
                        "process.terminate",
                        format!("writer-{writer_id}-entry-{idx}"),
                        false,
                        AuditOutcome::Success,
                    );
                    if log.record(entry).is_err() {
                        errors.fetch_add(1, AtomicOrdering::SeqCst);
                    }
                }
            }));
        }

        let mut reader_handles = Vec::new();
        for _ in 0..4_usize {
            let log = Arc::clone(&log);
            let barrier = Arc::clone(&barrier);
            let done = Arc::clone(&writers_done);
            let errors = Arc::clone(&error_count);
            reader_handles.push(thread::spawn(move || {
                barrier.wait();
                let mut iterations = 0_usize;
                while !done.load(AtomicOrdering::Acquire) || iterations < 10 {
                    if log.recent(50).is_err() {
                        errors.fetch_add(1, AtomicOrdering::SeqCst);
                    }
                    iterations += 1;
                }
            }));
        }

        for handle in writer_handles {
            handle.join().unwrap();
        }
        writers_done.store(true, AtomicOrdering::Release);
        for handle in reader_handles {
            handle.join().unwrap();
        }

        assert_eq!(error_count.load(AtomicOrdering::SeqCst), 0);

        let in_memory = log.recent(500).unwrap();
        let disk_hydrated = AuditLog::with_max_bytes(path, 600).recent(500).unwrap();
        assert!(!in_memory.is_empty());
        assert_eq!(in_memory, disk_hydrated);
    }

    #[test]
    fn ring_stays_identical_to_disk_across_multiple_rotations() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("audit.jsonl");
        let log = AuditLog::with_max_bytes(path.clone(), 500);

        // Hydrate before writing so every subsequent record/rotation exercises the in-memory ring.
        assert!(log.recent(10).unwrap().is_empty());

        for idx in 1..=10_usize {
            log.record(AuditEntry::new(
                "power",
                "plan.switch",
                format!("entry-{idx}"),
                false,
                AuditOutcome::Success,
            ))
            .unwrap();

            let in_memory = log.recent(500).unwrap();
            let on_disk = AuditLog::with_max_bytes(path.clone(), 500)
                .recent(500)
                .unwrap();
            assert_eq!(
                in_memory, on_disk,
                "in-memory ring diverged from disk after entry-{idx}"
            );
        }
    }

    #[test]
    fn tail_reader_preserves_multibyte_utf8_across_chunk_boundaries() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("audit.jsonl");

        let e1 = AuditEntry::new(
            "hygiene",
            "scan",
            "café-日本語-1",
            false,
            AuditOutcome::Success,
        );
        let e2 = AuditEntry::new(
            "hygiene",
            "scan",
            "precision—🚀-2",
            false,
            AuditOutcome::Success,
        );
        let e3 = AuditEntry::new(
            "hygiene",
            "scan",
            "über-ελληνικά-3",
            false,
            AuditOutcome::Success,
        );

        let mut raw = Vec::new();
        raw.extend_from_slice(serde_json::to_string(&e1).unwrap().as_bytes());
        raw.extend_from_slice(b"\r\n");
        raw.extend_from_slice(b"\xff\xfe invalid utf8 line\n");
        raw.extend_from_slice(serde_json::to_string(&e2).unwrap().as_bytes());
        raw.extend_from_slice(b"\n{broken json\n");
        raw.extend_from_slice(serde_json::to_string(&e3).unwrap().as_bytes());
        raw.extend_from_slice(b"\r\n");
        fs::write(&path, raw).unwrap();

        for chunk_size in [1_usize, 7, 13, 64] {
            let entries = read_tail_entries_with_chunk_size(&path, 10, chunk_size).unwrap();
            let targets: Vec<String> = entries.into_iter().map(|e| e.target).collect();
            assert_eq!(
                targets,
                vec!["über-ελληνικά-3", "precision—🚀-2", "café-日本語-1"],
                "failed for chunk_size={chunk_size}"
            );
        }
    }

    #[test]
    fn recent_limit_zero_short_circuits_and_ids_include_boot_nonce() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("audit.jsonl");
        let log = AuditLog::new(path);

        let e1 = log
            .record(AuditEntry::new(
                "shell",
                "toggle",
                "a",
                false,
                AuditOutcome::Success,
            ))
            .unwrap();
        let e2 = log
            .record(AuditEntry::new(
                "shell",
                "toggle",
                "b",
                false,
                AuditOutcome::Success,
            ))
            .unwrap();

        assert!(log.recent(0).unwrap().is_empty());
        assert_ne!(e1.id, e2.id);
        let prefix = format!("{}-", std::process::id());
        assert!(e1.id.starts_with(&prefix));
        assert!(e2.id.starts_with(&prefix));
    }

    #[test]
    fn skips_malformed_lines_without_failing() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("audit.jsonl");
        let log = AuditLog::new(path.clone());

        log.record(AuditEntry::new(
            "shell",
            "toggle",
            "valid",
            false,
            AuditOutcome::Success,
        ))
        .unwrap();
        fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap()
            .write_all(b"{corrupt json line\n")
            .unwrap();

        let entries = log.recent(10).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].target, "valid");
    }

    mod prop_tests {
        use std::collections::HashSet;
        use std::sync::{Arc, Barrier};
        use std::thread;

        use proptest::prelude::*;

        use super::*;

        #[derive(Debug, Clone)]
        struct EntrySpec {
            module: String,
            action: String,
            target: String,
            dry_run: bool,
            outcome: AuditOutcome,
            undo_hint: Option<String>,
            error_code: Option<ErrorCode>,
        }

        impl EntrySpec {
            fn into_entry(self) -> AuditEntry {
                let mut entry = AuditEntry::new(
                    self.module,
                    self.action,
                    self.target,
                    self.dry_run,
                    self.outcome,
                );
                if let Some(hint) = self.undo_hint {
                    entry = entry.with_undo_hint(hint);
                }
                if let Some(code) = self.error_code {
                    entry = entry.with_error_code(code);
                }
                entry
            }
        }

        #[derive(Debug, Clone)]
        enum AuditOp {
            Record(EntrySpec),
            Recent(usize),
        }

        fn utf8_payload_strategy() -> impl Strategy<Value = String> {
            prop_oneof![
                3 => prop::collection::vec(
                    prop_oneof![
                        prop::char::range('a', 'z'),
                        prop::char::range('0', '9'),
                        prop::sample::select(vec![
                            ' ', '"', '\'', '\\', '\n', '\r', '\t', '{', '}', 'é', '日', '本',
                            '🚀', 'λ', '—',
                        ]),
                    ],
                    0..=48,
                )
                .prop_map(|chars| chars.into_iter().collect()),
                1 => any::<String>(),
            ]
        }

        fn outcome_strategy() -> impl Strategy<Value = AuditOutcome> {
            prop_oneof![
                Just(AuditOutcome::Success),
                Just(AuditOutcome::Failed),
                Just(AuditOutcome::DryRun),
            ]
        }

        fn error_code_strategy() -> impl Strategy<Value = Option<ErrorCode>> {
            prop_oneof![
                3 => Just(None),
                1 => prop::sample::select(vec![
                    ErrorCode::InvalidInput,
                    ErrorCode::ConfigCorrupt,
                    ErrorCode::AuditIo,
                    ErrorCode::ProtectedProcess,
                    ErrorCode::PathNotAllowed,
                    ErrorCode::Internal,
                ])
                .prop_map(Some),
            ]
        }

        fn entry_spec_strategy() -> impl Strategy<Value = EntrySpec> {
            (
                prop::sample::select(vec!["shell", "power", "processes", "hygiene"]),
                utf8_payload_strategy(),
                utf8_payload_strategy(),
                any::<bool>(),
                outcome_strategy(),
                prop::option::of(utf8_payload_strategy()),
                error_code_strategy(),
            )
                .prop_map(
                    |(module, action, target, dry_run, outcome, undo_hint, error_code)| EntrySpec {
                        module: module.to_string(),
                        action,
                        target,
                        dry_run,
                        outcome,
                        undo_hint,
                        error_code,
                    },
                )
        }

        fn audit_op_strategy() -> impl Strategy<Value = AuditOp> {
            prop_oneof![
                4 => entry_spec_strategy().prop_map(AuditOp::Record),
                2 => prop_oneof![Just(0_usize), 1_usize..=16, Just(AUDIT_RING_CAPACITY), Just(600)]
                    .prop_map(AuditOp::Recent),
            ]
        }

        fn parse_all_jsonl_lines(path: &Path) -> Result<Vec<AuditEntry>, TestCaseError> {
            if !path.exists() {
                return Ok(Vec::new());
            }
            let raw = fs::read_to_string(path).map_err(|e| {
                TestCaseError::fail(format!(
                    "audit file '{}' must be valid UTF-8: {e}",
                    path.display()
                ))
            })?;
            let mut out = Vec::new();
            for line in raw.lines() {
                prop_assert!(!line.is_empty(), "audit JSONL must not contain blank lines");
                let parsed: AuditEntry = serde_json::from_str(line).map_err(|e| {
                    TestCaseError::fail(format!("invalid JSONL line in '{}': {e}", path.display()))
                })?;
                out.push(parsed);
            }
            Ok(out)
        }

        fn has_tmp_files(dir: &Path) -> bool {
            fs::read_dir(dir)
                .unwrap()
                .filter_map(Result::ok)
                .any(|entry| {
                    entry
                        .path()
                        .extension()
                        .and_then(|ext| ext.to_str())
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("tmp"))
                })
        }

        proptest! {
            #![proptest_config(ProptestConfig {
                failure_persistence: None,
                cases: 48,
                ..ProptestConfig::default()
            })]

            #[test]
            fn prop_audit_log_preserves_integrity_across_rotations(
                max_bytes in prop_oneof![16_u64..=128, 129_u64..=1024, 1025_u64..=4096],
                ops in prop::collection::vec(audit_op_strategy(), 2..=12),
                tail_chunk_size in 3_usize..=31,
            ) {
                let dir = TempDir::new().unwrap();
                let path = dir.path().join("audit.jsonl");
                let rotated = dir.path().join("audit.1.jsonl");
                let log = AuditLog::with_max_bytes(path.clone(), max_bytes);

                let mut model_active: Vec<AuditEntry> = Vec::new();
                let mut model_rotated: Vec<AuditEntry> = Vec::new();
                let mut active_bytes: u64 = 0;

                for op in ops {
                    match op {
                        AuditOp::Record(spec) => {
                            let entry = spec.into_entry();
                            let serialized_len =
                                u64::try_from(serde_json::to_string(&entry).unwrap().len() + 1)
                                    .unwrap();
                            let recorded = log.record(entry).unwrap();

                            if active_bytes > 0 && active_bytes.saturating_add(serialized_len) > max_bytes {
                                model_rotated = std::mem::take(&mut model_active);
                                active_bytes = 0;
                            }
                            model_active.push(recorded);
                            active_bytes = active_bytes.saturating_add(serialized_len);
                        }
                        AuditOp::Recent(limit) => {
                            let got = log.recent(limit).unwrap();
                            let expected: Vec<AuditEntry> = model_active
                                .iter()
                                .rev()
                                .chain(model_rotated.iter().rev())
                                .take(limit.min(AUDIT_RING_CAPACITY))
                                .cloned()
                                .collect();
                            prop_assert_eq!(got, expected);
                        }
                    }
                }

                // Every line on disk in active and rotated files must be valid single-line JSONL
                // matching the model order.
                let disk_active = parse_all_jsonl_lines(&path)?;
                let disk_rotated = parse_all_jsonl_lines(&rotated)?;
                prop_assert_eq!(&disk_active, &model_active);
                prop_assert_eq!(&disk_rotated, &model_rotated);
                prop_assert!(!has_tmp_files(dir.path()));

                // Cross-rotation recent() must match a freshly hydrated AuditLog from disk.
                let in_mem = log.recent(AUDIT_RING_CAPACITY).unwrap();
                let fresh = AuditLog::with_max_bytes(path.clone(), max_bytes)
                    .recent(AUDIT_RING_CAPACITY)
                    .unwrap();
                prop_assert_eq!(&in_mem, &fresh);

                let expected_all: Vec<AuditEntry> = model_active
                    .iter()
                    .rev()
                    .chain(model_rotated.iter().rev())
                    .take(AUDIT_RING_CAPACITY)
                    .cloned()
                    .collect();
                prop_assert_eq!(&in_mem, &expected_all);

                // Small-chunk tail reading across multi-byte UTF-8 boundaries must stay lossless.
                let chunked_active =
                    read_tail_entries_with_chunk_size(&path, AUDIT_RING_CAPACITY, tail_chunk_size)
                        .unwrap();
                let expected_active_rev: Vec<AuditEntry> = model_active.iter().rev().cloned().collect();
                prop_assert_eq!(chunked_active, expected_active_rev);
            }
        }

        proptest! {
            #![proptest_config(ProptestConfig {
                failure_persistence: None,
                cases: 12,
                ..ProptestConfig::default()
            })]

            #[test]
            fn prop_audit_log_concurrent_linearizability(
                max_bytes in 180_u64..=900,
                batches in prop::collection::vec(
                    prop::collection::vec(entry_spec_strategy(), 2..=4),
                    2..=3,
                ),
                reader_limit in 1_usize..=20,
            ) {
                let dir = TempDir::new().unwrap();
                let path = dir.path().join("audit.jsonl");
                let rotated = dir.path().join("audit.1.jsonl");
                let log = Arc::new(AuditLog::with_max_bytes(path.clone(), max_bytes));

                let writer_count = batches.len();
                let reader_count = 2_usize;
                let barrier = Arc::new(Barrier::new(writer_count + reader_count));

                let mut writer_handles = Vec::with_capacity(writer_count);
                for batch in batches {
                    let log = Arc::clone(&log);
                    let barrier = Arc::clone(&barrier);
                    writer_handles.push(thread::spawn(move || {
                        barrier.wait();
                        let mut recorded_ids = Vec::with_capacity(batch.len());
                        for spec in batch {
                            let recorded = log.record(spec.into_entry())?;
                            recorded_ids.push(recorded.id);
                        }
                        Ok::<Vec<String>, AppError>(recorded_ids)
                    }));
                }

                let mut reader_handles = Vec::with_capacity(reader_count);
                for _ in 0..reader_count {
                    let log = Arc::clone(&log);
                    let barrier = Arc::clone(&barrier);
                    reader_handles.push(thread::spawn(move || {
                        barrier.wait();
                        for _ in 0..6 {
                            let snap = log.recent(reader_limit)?;
                            let mut seen = HashSet::new();
                            for entry in &snap {
                                if !seen.insert(entry.id.clone()) {
                                    return Err(AppError::internal(
                                        ErrorCode::AuditIo,
                                        "Duplicate audit entry ID observed in concurrent recent()",
                                    ));
                                }
                            }
                        }
                        Ok::<(), AppError>(())
                    }));
                }

                let mut all_written_ids = HashSet::new();
                for handle in writer_handles {
                    let ids = handle.join().unwrap().unwrap();
                    for id in ids {
                        prop_assert!(all_written_ids.insert(id), "written audit IDs must be unique");
                    }
                }
                for handle in reader_handles {
                    handle.join().unwrap().unwrap();
                }

                prop_assert!(!has_tmp_files(dir.path()));

                let disk_active = parse_all_jsonl_lines(&path)?;
                let disk_rotated = parse_all_jsonl_lines(&rotated)?;
                for entry in disk_active.iter().chain(disk_rotated.iter()) {
                    prop_assert!(all_written_ids.contains(&entry.id));
                }

                let in_mem = log.recent(AUDIT_RING_CAPACITY).unwrap();
                let disk_hydrated = AuditLog::with_max_bytes(path, max_bytes)
                    .recent(AUDIT_RING_CAPACITY)
                    .unwrap();
                prop_assert!(!in_mem.is_empty());
                prop_assert_eq!(in_mem, disk_hydrated);
            }
        }
    }

    #[test]
    fn record_inserts_newline_after_truncated_prior_line_so_new_entry_survives() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("audit.jsonl");
        fs::write(&path, r#"{"id":"truncated-partial""#).unwrap();

        let log = AuditLog::new(path.clone());
        let recorded = log
            .record(AuditEntry::new(
                "hygiene",
                "clean_caches",
                "Temp",
                false,
                AuditOutcome::Success,
            ))
            .expect("recording after truncated line should succeed");

        let fresh = AuditLog::new(path);
        let entries = fresh
            .recent(10)
            .expect("reading hydrated log should succeed");
        assert_eq!(
            entries.len(),
            1,
            "new valid entry must survive truncated predecessor"
        );
        assert_eq!(entries[0].id, recorded.id);
    }

    #[cfg(windows)]
    #[test]
    fn audit_log_rejects_reparse_points_for_active_and_rotated_files() {
        let dir = TempDir::new().unwrap();
        let target_dir = dir.path().join("outside-target");
        fs::create_dir_all(&target_dir).unwrap();

        let active_junc = dir.path().join("audit.jsonl");
        let status = std::process::Command::new("cmd")
            .args([
                "/C",
                "mklink",
                "/J",
                &active_junc.to_string_lossy(),
                &target_dir.to_string_lossy(),
            ])
            .status()
            .unwrap();
        assert!(status.success(), "mklink /J should succeed");

        let log = AuditLog::new(active_junc.clone());
        let rec_err = log
            .record(AuditEntry::new(
                "hygiene",
                "clean_caches",
                "Temp",
                false,
                AuditOutcome::Success,
            ))
            .expect_err("recording to reparse active audit.jsonl must fail");
        assert_eq!(rec_err.code, ErrorCode::PathNotAllowed);

        let read_err = log
            .recent(5)
            .expect_err("reading reparse active audit.jsonl must fail");
        assert_eq!(read_err.code, ErrorCode::PathNotAllowed);
        let _ = fs::remove_dir(&active_junc);

        let rotated_junc = dir.path().join("audit.1.jsonl");
        let status = std::process::Command::new("cmd")
            .args([
                "/C",
                "mklink",
                "/J",
                &rotated_junc.to_string_lossy(),
                &target_dir.to_string_lossy(),
            ])
            .status()
            .unwrap();
        assert!(status.success(), "mklink /J for rotated log should succeed");

        let active_real = dir.path().join("audit.jsonl");
        fs::write(&active_real, "").unwrap();
        let log_rotated = AuditLog::with_max_bytes(active_real, 10);
        let read_rot_err = log_rotated
            .recent(5)
            .expect_err("reading reparse audit.1.jsonl must fail");
        assert_eq!(read_rot_err.code, ErrorCode::PathNotAllowed);
        let _ = fs::remove_dir(&rotated_junc);
    }

    #[test]
    fn legacy_audit_jsonl_without_undo_fields_deserializes_cleanly() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("audit.jsonl");
        let legacy_line = r#"{"id":"legacy-1","timestamp":"2026-12-10T10:00:00Z","module":"power","action":"plan.switch","target":"High Performance","dryRun":false,"outcome":"success","undoHint":"Switch back to Balanced","errorCode":null}"#;
        fs::write(&path, format!("{legacy_line}\n")).unwrap();

        let log = AuditLog::new(path);
        let entries = log.recent(10).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].id, "legacy-1");
        assert_eq!(
            entries[0].undo_hint.as_deref(),
            Some("Switch back to Balanced")
        );
        assert!(entries[0].undo_action.is_none());
        assert!(entries[0].undoes_entry_id.is_none());
    }

    #[test]
    fn undo_action_variants_round_trip_through_audit_log() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("audit.jsonl");
        let log = AuditLog::new(path.clone());

        let actions = vec![
            UndoAction::SwitchPowerPlan {
                plan_guid: "381b4222-f694-41f0-9685-ff5bb260df2e".to_string(),
                plan_name: "Balanced".to_string(),
            },
            UndoAction::StopKeepAwake,
            UndoAction::StartKeepAwake {
                duration_minutes: None,
                keep_display_on: true,
            },
            UndoAction::StartKeepAwake {
                duration_minutes: Some(30),
                keep_display_on: false,
            },
            UndoAction::SetStartupEnabled {
                entry_id: "hkcu-run:Discord".to_string(),
                entry_name: "Discord".to_string(),
                enabled: true,
            },
            UndoAction::SetProcessPriority {
                pid: 4242,
                process_name: "node.exe".to_string(),
                creation_time: "133500000000000000".to_string(),
                priority: ProcessPriority::Normal,
            },
            UndoAction::UntameProcesses {
                target_name: "chrome.exe".to_string(),
                targets: vec![
                    PinnedProcessTarget {
                        pid: 1001,
                        process_name: "chrome.exe".to_string(),
                        creation_time: "100".to_string(),
                    },
                    PinnedProcessTarget {
                        pid: 1002,
                        process_name: "chrome.exe".to_string(),
                        creation_time: "101".to_string(),
                    },
                ],
            },
            UndoAction::SetModuleEnabled {
                module: ModuleId::Power,
                enabled: true,
            },
            UndoAction::SetFpsTracking { enabled: false },
            UndoAction::SetLaunchAtSignIn { enabled: false },
        ];

        for (idx, action) in actions.iter().enumerate() {
            assert!(!action.describe().is_empty());
            log.record(
                AuditEntry::new(
                    "test",
                    format!("op.{idx}"),
                    "target",
                    false,
                    AuditOutcome::Success,
                )
                .with_undo_action(action.clone()),
            )
            .unwrap();
        }

        let reloaded = AuditLog::new(path).recent(20).unwrap();
        assert_eq!(reloaded.len(), actions.len());
        let loaded_actions: Vec<UndoAction> = reloaded
            .into_iter()
            .rev()
            .filter_map(|entry| entry.undo_action)
            .collect();
        assert_eq!(loaded_actions, actions);
    }

    #[test]
    fn lookup_for_undo_tracks_failed_attempts_and_reverted_entries_across_reloads() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("audit.jsonl");
        let log = AuditLog::new(path.clone());

        assert_eq!(
            log.lookup_for_undo("missing").unwrap(),
            AuditUndoLookup::NotFound
        );
        assert_eq!(
            log.lookup_for_undo("   ").unwrap(),
            AuditUndoLookup::NotFound
        );

        let original = log
            .record(
                AuditEntry::new(
                    "power",
                    "keep_awake.start",
                    "30m",
                    false,
                    AuditOutcome::Success,
                )
                .with_undo_action(UndoAction::StopKeepAwake),
            )
            .unwrap();

        assert_eq!(
            log.lookup_for_undo(&original.id).unwrap(),
            AuditUndoLookup::Entry(Box::new(original.clone()))
        );

        // A failed undo attempt must NOT mark the original entry as reverted.
        log.record(
            AuditEntry::new(
                "power",
                "keep_awake.start.undo",
                "Stop Keep Awake",
                false,
                AuditOutcome::Failed,
            )
            .with_undoes_entry_id(&original.id)
            .with_error_code(ErrorCode::ModuleDisabled),
        )
        .unwrap();

        assert_eq!(
            log.lookup_for_undo(&original.id).unwrap(),
            AuditUndoLookup::Entry(Box::new(original.clone()))
        );

        // A successful undo entry marks the original entry as already reverted.
        let reverted_by = log
            .record(
                AuditEntry::new(
                    "power",
                    "keep_awake.start.undo",
                    "Stop Keep Awake",
                    false,
                    AuditOutcome::Success,
                )
                .with_undoes_entry_id(&original.id),
            )
            .unwrap();

        assert_eq!(
            log.lookup_for_undo(&original.id).unwrap(),
            AuditUndoLookup::AlreadyReverted {
                reverted_by_id: reverted_by.id.clone()
            }
        );

        // Rehydrating from disk preserves reverted detection.
        let fresh = AuditLog::new(path);
        assert_eq!(
            fresh.lookup_for_undo(&original.id).unwrap(),
            AuditUndoLookup::AlreadyReverted {
                reverted_by_id: reverted_by.id
            }
        );
    }
}
