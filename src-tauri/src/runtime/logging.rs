use std::path::Path;

use tracing_appender::non_blocking::WorkerGuard;
use tracing_appender::rolling::{RollingFileAppender, Rotation};
use tracing_subscriber::EnvFilter;
use tracing_subscriber::fmt;
use tracing_subscriber::prelude::*;

const MAX_DAILY_LOG_FILES: usize = 14;

pub fn init_logging(data_dir: &Path) -> Option<WorkerGuard> {
    let log_dir = data_dir.join("logs");
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("caliber_lib=info,caliber=info,warn"));

    if std::fs::create_dir_all(&log_dir).is_ok()
        && let Ok(file_appender) = RollingFileAppender::builder()
            .rotation(Rotation::DAILY)
            .filename_prefix("caliber.log")
            .max_log_files(MAX_DAILY_LOG_FILES)
            .build(&log_dir)
    {
        let (non_blocking, guard) = tracing_appender::non_blocking(file_appender);
        let file_layer = fmt::layer().with_ansi(false).with_writer(non_blocking);
        let stdout_layer =
            cfg!(debug_assertions).then(|| fmt::layer().with_writer(std::io::stdout));

        let _ = tracing_subscriber::registry()
            .with(filter)
            .with(file_layer)
            .with(stdout_layer)
            .try_init();

        return Some(guard);
    }

    let _ = tracing_subscriber::registry()
        .with(filter)
        .with(fmt::layer().with_writer(std::io::stderr))
        .try_init();

    None
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tempfile::TempDir;

    use super::*;

    #[test]
    fn init_logging_creates_daily_log_file_and_returns_guard() {
        let dir = TempDir::new().unwrap();
        let guard = init_logging(dir.path());
        assert!(guard.is_some());

        let log_dir = dir.path().join("logs");
        let has_caliber_log = fs::read_dir(&log_dir)
            .unwrap()
            .filter_map(Result::ok)
            .any(|entry| {
                entry
                    .file_name()
                    .to_str()
                    .is_some_and(|name| name.starts_with("caliber.log."))
            });
        assert!(has_caliber_log);
        drop(guard);
    }

    #[test]
    fn init_logging_falls_back_without_panicking_when_log_dir_unwritable() {
        let dir = TempDir::new().unwrap();
        // Occupy `logs` with a regular file so directory creation fails cleanly.
        fs::write(dir.path().join("logs"), b"not-a-directory").unwrap();

        let guard = init_logging(dir.path());
        assert!(guard.is_none());
    }
}
