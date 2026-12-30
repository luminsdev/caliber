//! Sizes from earlier Space Radar scans, so a new scan can show what grew.
//!
//! The file keeps two scans: the latest one and the one that sizes are compared with. A scan is
//! compared with the latest one only after a day. Measuring twice in a row therefore does not
//! replace a month of growth with a few minutes.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};

use crate::core::atomic_io::atomic_write_json;
use crate::core::error::{AppError, ErrorCode};
use crate::modules::hygiene::types::{EarlierSize, SpaceRadarItem};

const FILE_NAME: &str = "space-history.json";
const FILE_VERSION: u32 = 1;
/// Far above a real file, which holds a few hundred folders.
const MAX_FILE_BYTES: u64 = 8 * 1024 * 1024;
const MIN_COMPARED_AGE: SignedDuration = SignedDuration::from_hours(24);

/// Bytes by [`SpaceRadarItem::id`], or `None` for a location whose size was not exact. Includes
/// locations that were too small for a row.
pub(crate) type MeasuredSizes = BTreeMap<String, Option<u64>>;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Snapshot {
    scanned_at: String,
    sizes: MeasuredSizes,
}

impl Snapshot {
    fn age(&self, now: Timestamp) -> Option<SignedDuration> {
        let scanned_at: Timestamp = self.scanned_at.parse().ok()?;
        Some(now.duration_since(scanned_at))
    }
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct HistoryFile {
    version: u32,
    compared_with: Option<Snapshot>,
    latest: Option<Snapshot>,
}

/// The earlier scan that a scan finishing now is compared with.
pub(crate) struct SpaceHistory {
    path: PathBuf,
    earlier: Option<Snapshot>,
}

impl SpaceHistory {
    /// A missing or unreadable file counts as no earlier scan. The next complete scan replaces it.
    pub fn load(data_dir: &Path, now: Timestamp) -> Self {
        let path = data_dir.join(FILE_NAME);
        let earlier = read_file(&path).and_then(|file| {
            let latest = file.latest.filter(|scan| scan.age(now).is_some());
            let compared_with = file.compared_with.filter(|scan| scan.age(now).is_some());
            match latest {
                Some(latest) if latest.age(now) >= Some(MIN_COMPARED_AGE) => Some(latest),
                latest => compared_with.or(latest),
            }
        });
        Self { path, earlier }
    }

    pub fn compare(&self, items: &mut [SpaceRadarItem]) {
        let Some(earlier) = &self.earlier else {
            return;
        };
        for item in items.iter_mut().filter(|item| !item.truncated) {
            let bytes = match earlier.sizes.get(&item.id) {
                // The earlier size was not exact, so there is nothing to compare with.
                Some(None) => continue,
                Some(Some(bytes)) => Some(*bytes as f64),
                None => None,
            };
            item.earlier = Some(EarlierSize {
                scanned_at: earlier.scanned_at.clone(),
                bytes,
            });
        }
    }

    /// Saves a complete scan with one atomic write.
    pub fn save(self, scanned_at: String, sizes: MeasuredSizes) -> Result<(), AppError> {
        atomic_write_json(
            &self.path,
            &HistoryFile {
                version: FILE_VERSION,
                compared_with: self.earlier,
                latest: Some(Snapshot { scanned_at, sizes }),
            },
            ErrorCode::Internal,
        )
    }
}

fn read_file(path: &Path) -> Option<HistoryFile> {
    let meta = fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_FILE_BYTES {
        tracing::warn!("Ignoring an unexpected Space Radar history file");
        return None;
    }
    let content = fs::read_to_string(path).ok()?;
    match serde_json::from_str::<HistoryFile>(&content) {
        Ok(file) if file.version == FILE_VERSION => Some(file),
        Ok(file) => {
            tracing::warn!(
                version = file.version,
                "Ignoring Space Radar history of another version"
            );
            None
        }
        Err(err) => {
            tracing::warn!(%err, "Ignoring unreadable Space Radar history");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use crate::modules::hygiene::types::RadarItemKind;

    use super::*;

    fn at(text: &str) -> Timestamp {
        text.parse().unwrap()
    }

    fn item(id: &str, bytes: f64) -> SpaceRadarItem {
        SpaceRadarItem {
            id: id.to_string(),
            name: id.to_string(),
            path: format!(r"C:\{id}"),
            is_folder: true,
            bytes,
            file_count: 1,
            kind: RadarItemKind::AppData,
            reason: String::new(),
            recommended_command: None,
            days_since_modified: 0,
            truncated: false,
            earlier: None,
        }
    }

    /// Runs one complete scan and returns the size and time that `app` is compared with.
    fn scan(dir: &TempDir, now: &str, app_bytes: u64) -> Option<(String, Option<f64>)> {
        let history = SpaceHistory::load(dir.path(), at(now));
        let mut items = [item("app", app_bytes as f64)];
        history.compare(&mut items);
        history
            .save(
                now.to_string(),
                BTreeMap::from([("app".to_string(), Some(app_bytes))]),
            )
            .unwrap();
        let [app] = items;
        app.earlier
            .map(|earlier| (earlier.scanned_at, earlier.bytes))
    }

    #[test]
    fn scans_on_the_same_day_keep_the_older_scan_to_compare_with() {
        let dir = TempDir::new().unwrap();
        let first = "2026-12-01T08:00:00Z";
        let second = "2026-12-20T08:00:00Z";

        assert_eq!(scan(&dir, first, 100), None);
        assert_eq!(scan(&dir, second, 300), Some((first.into(), Some(100.0))));
        // One hour and 23 hours after the second scan.
        assert_eq!(
            scan(&dir, "2026-12-20T09:00:00Z", 310),
            Some((first.into(), Some(100.0)))
        );
        let last_that_day = "2026-12-21T07:00:00Z";
        assert_eq!(
            scan(&dir, last_that_day, 320),
            Some((first.into(), Some(100.0)))
        );
        // A day later that scan is old enough, and the first one is dropped.
        assert_eq!(
            scan(&dir, "2026-12-22T07:00:00Z", 330),
            Some((last_that_day.into(), Some(320.0)))
        );
        let text = fs::read_to_string(dir.path().join(FILE_NAME)).unwrap();
        assert!(!text.contains(first), "{text}");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn a_second_scan_right_after_the_first_one_is_compared_with_it() {
        let dir = TempDir::new().unwrap();
        assert_eq!(scan(&dir, "2026-12-01T08:00:00Z", 100), None);
        assert_eq!(
            scan(&dir, "2026-12-01T08:05:00Z", 90),
            Some(("2026-12-01T08:00:00Z".into(), Some(100.0)))
        );
    }

    #[test]
    fn unknown_and_inexact_sizes_are_told_apart() {
        let dir = TempDir::new().unwrap();
        let first = "2026-12-01T08:00:00Z";
        SpaceHistory::load(dir.path(), at(first))
            .save(
                first.to_string(),
                BTreeMap::from([("known".into(), Some(5)), ("inexact".into(), None)]),
            )
            .unwrap();

        let mut capped_now = item("known", 9.0);
        capped_now.truncated = true;
        let mut items = [
            item("known", 7.0),
            item("inexact", 7.0),
            item("new", 7.0),
            capped_now,
        ];
        SpaceHistory::load(dir.path(), at("2026-12-09T08:00:00Z")).compare(&mut items);

        let earlier: Vec<_> = items
            .iter()
            .map(|item| item.earlier.as_ref().map(|earlier| earlier.bytes))
            .collect();
        assert_eq!(earlier, [Some(Some(5.0)), None, Some(None), None]);
    }

    #[test]
    fn damaged_files_count_as_no_earlier_scan_and_are_replaced() {
        let now = "2026-12-01T08:00:00Z";
        for content in [
            "not json",
            "{}",
            r#"{"version":99,"comparedWith":null,"latest":null}"#,
            r#"{"version":1,"comparedWith":null,"latest":{"scannedAt":"yesterday","sizes":{"app":1}}}"#,
        ] {
            let dir = TempDir::new().unwrap();
            fs::write(dir.path().join(FILE_NAME), content).unwrap();
            assert_eq!(scan(&dir, now, 100), None, "{content}");
            assert_eq!(
                scan(&dir, "2026-12-02T08:00:00Z", 100),
                Some((now.into(), Some(100.0))),
                "{content}"
            );
        }
    }
}
