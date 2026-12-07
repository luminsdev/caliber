use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use chrono::Utc;
use serde::{Deserialize, Serialize};
use specta::Type;

use crate::core::error::{AppError, ErrorCode};

pub const DEFAULT_AUDIT_MAX_BYTES: u64 = 5 * 1024 * 1024;
static ENTRY_SEQUENCE: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum AuditOutcome {
    Success,
    Failed,
    DryRun,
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
        let now = Utc::now();
        let seq = ENTRY_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        Self {
            id: format!("{}-{seq}", now.timestamp_millis()),
            timestamp: now.to_rfc3339(),
            module: module.into(),
            action: action.into(),
            target: target.into(),
            dry_run,
            outcome,
            undo_hint: None,
            error_code: None,
        }
    }

    pub fn with_undo_hint(mut self, hint: impl Into<String>) -> Self {
        self.undo_hint = Some(hint.into());
        self
    }

    pub fn with_error_code(mut self, code: ErrorCode) -> Self {
        self.error_code = Some(code);
        self
    }
}

pub struct AuditLog {
    path: PathBuf,
    max_bytes: u64,
    write_lock: Mutex<()>,
}

impl AuditLog {
    pub fn new(path: PathBuf) -> Self {
        Self::with_max_bytes(path, DEFAULT_AUDIT_MAX_BYTES)
    }

    pub fn with_max_bytes(path: PathBuf, max_bytes: u64) -> Self {
        Self {
            path,
            max_bytes,
            write_lock: Mutex::new(()),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn record(&self, entry: AuditEntry) -> Result<AuditEntry, AppError> {
        let line = serde_json::to_string(&entry).map_err(|err| {
            AppError::internal(ErrorCode::AuditIo, "Failed to serialize audit log entry")
                .with_detail(err.to_string())
        })?;

        let _guard = self
            .write_lock
            .lock()
            .map_err(|_| AppError::internal(ErrorCode::AuditIo, "Audit log lock poisoned"))?;

        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent).map_err(|err| {
                AppError::internal(ErrorCode::AuditIo, "Failed to create audit log directory")
                    .with_detail(err.to_string())
            })?;
        }

        self.rotate_if_needed(line.len() as u64 + 1)?;

        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
            .map_err(|err| {
                AppError::internal(ErrorCode::AuditIo, "Failed to open audit log file")
                    .with_detail(err.to_string())
            })?;

        writeln!(file, "{line}").map_err(|err| {
            AppError::internal(ErrorCode::AuditIo, "Failed to append audit log entry")
                .with_detail(err.to_string())
        })?;

        file.sync_data().map_err(|err| {
            AppError::internal(ErrorCode::AuditIo, "Failed to flush audit log entry")
                .with_detail(err.to_string())
        })?;

        Ok(entry)
    }

    pub fn recent(&self, limit: usize) -> Result<Vec<AuditEntry>, AppError> {
        if limit == 0 || !self.path.exists() {
            return Ok(Vec::new());
        }

        let file = OpenOptions::new()
            .read(true)
            .open(&self.path)
            .map_err(|err| {
                AppError::internal(ErrorCode::AuditIo, "Failed to read audit log file")
                    .with_detail(err.to_string())
            })?;

        let reader = BufReader::new(file);
        let mut parsed = Vec::new();
        for (line_no, line_result) in reader.lines().enumerate() {
            let line = match line_result {
                Ok(text) => text,
                Err(err) => {
                    tracing::warn!(line = line_no + 1, error = %err, "Skipping unreadable audit log line");
                    continue;
                }
            };
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            match serde_json::from_str::<AuditEntry>(trimmed) {
                Ok(entry) => parsed.push(entry),
                Err(err) => {
                    tracing::warn!(line = line_no + 1, error = %err, "Skipping malformed audit log entry");
                }
            }
        }

        parsed.reverse();
        parsed.truncate(limit);
        Ok(parsed)
    }

    fn rotate_if_needed(&self, incoming_bytes: u64) -> Result<(), AppError> {
        let current_len = match fs::metadata(&self.path) {
            Ok(meta) => meta.len(),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(err) => {
                return Err(AppError::internal(
                    ErrorCode::AuditIo,
                    "Failed to stat audit log file",
                )
                .with_detail(err.to_string()));
            }
        };

        if current_len.saturating_add(incoming_bytes) <= self.max_bytes {
            return Ok(());
        }

        let rotated = rotated_path(&self.path);
        if rotated.exists() {
            let _ = fs::remove_file(&rotated);
        }

        fs::rename(&self.path, &rotated).map_err(|err| {
            AppError::internal(ErrorCode::AuditIo, "Failed to rotate audit log file")
                .with_detail(err.to_string())
        })?;

        Ok(())
    }
}

fn rotated_path(path: &Path) -> PathBuf {
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("audit");
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("jsonl");
    path.with_file_name(format!("{stem}.1.{ext}"))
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

        assert!(dir.path().join("audit.1.jsonl").exists());
        let recent = log.recent(10).unwrap();
        assert_eq!(recent.len(), 1);
        assert_eq!(recent[0].target, "second");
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
}
