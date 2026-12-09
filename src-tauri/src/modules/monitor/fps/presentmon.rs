//! Native Rust Intel PresentMon console coordinator, CSV parser, and aggregator.
//!
//! Zero `unsafe` — Win32 Job Object containment and ETW session teardown live in
//! `crate::core::platform::{job_object, monitor}`.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::core::error::{AppError, ErrorCode};
use crate::core::platform::job_object::Win32JobObject;
use crate::core::platform::monitor::EtwSessionController;
use crate::core::platform::strip_verbatim_prefix;
use crate::core::stoppable_thread::StopSignal;
use crate::modules::monitor::fps::{
    FpsTimingConfig, is_excluded_process, normalize_process_name, now_unix_ms,
};
use crate::modules::monitor::types::{FpsProviderKind, FpsSample, FpsSnapshot, FpsState};

pub const PRESENTMON_SESSION_NAME: &str = "CaliberFPS";
pub const NO_GAME_IDLE_TIMEOUT: Duration = Duration::from_secs(120);
pub const PRESENTMON_ENV_OVERRIDE: &str = "CALIBER_PRESENTMON_PATH";
pub const PRESENTMON_BUNDLED_FILENAME: &str = "PresentMon-2.4.1-x64.exe";
pub const MAX_FRAME_WINDOW_ROWS: usize = 10_000;
pub const NO_GAME_REVERT_TIMEOUT: Duration = Duration::from_secs(3);
pub const PIPE_POLL_INTERVAL: Duration = Duration::from_millis(50);

const GRACEFUL_EXIT_TIMEOUT: Duration = Duration::from_millis(150);
const GRACEFUL_POLL_STEP: Duration = Duration::from_millis(15);
const POST_REAP_DRAIN_TIMEOUT: Duration = Duration::from_millis(150);
const PIPE_CHANNEL_CAPACITY: usize = 4096;
const MAX_DRAIN_PER_TICK: usize = 512;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, Default)]
pub struct PresentMonDiscoveryContext {
    pub env_override: Option<PathBuf>,
    pub resource_dir: Option<PathBuf>,
    pub dev_manifest_dir: Option<PathBuf>,
    pub exe_dir: Option<PathBuf>,
    pub program_files_dirs: Vec<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CsvColumns {
    pub app_idx: usize,
    pub pid_idx: usize,
    pub frame_time_idx: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CsvFrameRow {
    pub application: String,
    pub process_id: u32,
    pub frame_time_ms: f64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PresentMonSessionOutcome {
    Stopped,
    IdlePaused,
    PermissionRequired(String),
    TransientError { message: String, had_data: bool },
    UnexpectedExit { had_data: bool },
}

pub trait ManagedPresentMonChild: Send {
    fn take_stdout(&mut self) -> Option<Box<dyn Read + Send>>;
    fn take_stderr(&mut self) -> Option<Box<dyn Read + Send>>;
    fn try_wait(&mut self) -> std::io::Result<Option<i32>>;
    fn terminate_and_wait(&mut self);
    fn drop_job_and_reap(&mut self);
}

pub trait PresentMonLauncher: Send + Sync {
    fn find_executable(&self, resource_dir: Option<&Path>) -> Option<PathBuf>;
    fn spawn(&self, exe_path: &Path) -> Result<Box<dyn ManagedPresentMonChild>, AppError>;
}

struct Win32PresentMonChild {
    child: Child,
    job: Option<Win32JobObject>,
}

impl ManagedPresentMonChild for Win32PresentMonChild {
    fn take_stdout(&mut self) -> Option<Box<dyn Read + Send>> {
        self.child
            .stdout
            .take()
            .map(|stdout| Box::new(stdout) as Box<dyn Read + Send>)
    }

    fn take_stderr(&mut self) -> Option<Box<dyn Read + Send>> {
        self.child
            .stderr
            .take()
            .map(|stderr| Box::new(stderr) as Box<dyn Read + Send>)
    }

    fn try_wait(&mut self) -> std::io::Result<Option<i32>> {
        self.child
            .try_wait()
            .map(|opt| opt.map(|status| status.code().unwrap_or(-1)))
    }

    fn terminate_and_wait(&mut self) {
        // Dropping the Win32 Job Object terminates the child (and any descendants)
        // atomically via JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE.
        self.job.take();
        let _ = self.child.kill();
        let _ = self.child.wait();
    }

    fn drop_job_and_reap(&mut self) {
        self.job.take();
        let _ = self.child.wait();
    }
}

impl Drop for Win32PresentMonChild {
    fn drop(&mut self) {
        self.job.take();
        if matches!(self.child.try_wait(), Ok(None)) {
            let _ = self.child.kill();
        }
        let _ = self.child.wait();
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct Win32PresentMonLauncher;

impl PresentMonLauncher for Win32PresentMonLauncher {
    fn find_executable(&self, resource_dir: Option<&Path>) -> Option<PathBuf> {
        find_presentmon_exe(resource_dir)
    }

    fn spawn(&self, exe_path: &Path) -> Result<Box<dyn ManagedPresentMonChild>, AppError> {
        let normalized_exe = normalize_candidate_path(exe_path);
        let job = Win32JobObject::new_kill_on_close()?;

        let mut command = Command::new(&normalized_exe);
        command
            .args([
                "--output_stdout",
                "--no_console_stats",
                "--stop_existing_session",
                "--session_name",
                PRESENTMON_SESSION_NAME,
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(CREATE_NO_WINDOW);
        }

        let mut child = command.spawn().map_err(|err| {
            AppError::unavailable("Failed to launch Intel PresentMon process")
                .with_detail(format!("exe={}, error={err}", normalized_exe.display()))
        })?;

        if let Err(err) = job.assign_child(&child) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(err);
        }

        Ok(Box::new(Win32PresentMonChild {
            child,
            job: Some(job),
        }))
    }
}

fn normalize_candidate_path(path: &Path) -> PathBuf {
    PathBuf::from(strip_verbatim_prefix(path))
}

fn push_unique_candidate(out: &mut Vec<PathBuf>, seen: &mut HashSet<String>, path: PathBuf) {
    let normalized = normalize_candidate_path(&path);
    let key = normalized.to_string_lossy().to_ascii_lowercase();
    if !key.is_empty() && seen.insert(key) {
        out.push(normalized);
    }
}

/// Builds PresentMon executable candidates in strict preference order from an explicit context.
pub fn find_presentmon_candidates_in(ctx: &PresentMonDiscoveryContext) -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    let mut seen = HashSet::new();

    // 1. CALIBER_PRESENTMON_PATH env override (only when pointing to a regular file)
    if let Some(env_path) = &ctx.env_override {
        let normalized = normalize_candidate_path(env_path);
        if normalized.is_file() {
            push_unique_candidate(&mut candidates, &mut seen, normalized);
        }
    }

    // 2. Bundled resource <resource_dir>/vendor/presentmon/PresentMon-2.4.1-x64.exe
    if let Some(res_dir) = &ctx.resource_dir {
        push_unique_candidate(
            &mut candidates,
            &mut seen,
            res_dir
                .join("vendor")
                .join("presentmon")
                .join(PRESENTMON_BUNDLED_FILENAME),
        );
    }

    // Dev-mode fallback <CARGO_MANIFEST_DIR>/vendor/presentmon/PresentMon-2.4.1-x64.exe
    if let Some(manifest_dir) = &ctx.dev_manifest_dir {
        push_unique_candidate(
            &mut candidates,
            &mut seen,
            manifest_dir
                .join("vendor")
                .join("presentmon")
                .join(PRESENTMON_BUNDLED_FILENAME),
        );
    }

    // 3. Sibling exe directory
    if let Some(exe_dir) = &ctx.exe_dir {
        push_unique_candidate(
            &mut candidates,
            &mut seen,
            exe_dir.join(PRESENTMON_BUNDLED_FILENAME),
        );
        push_unique_candidate(&mut candidates, &mut seen, exe_dir.join("presentmon.exe"));
    }

    // 4. Standard Intel install directories
    for program_files in &ctx.program_files_dirs {
        let install_dir = program_files
            .join("Intel")
            .join("PresentMon")
            .join("PresentMonConsoleApplication");
        let Ok(entries) = fs::read_dir(&install_dir) else {
            continue;
        };

        let mut matched: Vec<PathBuf> = entries
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| {
                path.is_file()
                    && path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|name| {
                            let lower = name.to_ascii_lowercase();
                            lower.starts_with("presentmon-") && lower.ends_with(".exe")
                        })
            })
            .collect();

        // Deterministic descending sort so newer PresentMon versions precede older ones.
        matched.sort_by(|a, b| b.cmp(a));
        for exe in matched {
            push_unique_candidate(&mut candidates, &mut seen, exe);
        }
    }

    candidates
}

/// Discovers candidate PresentMon executable paths in deterministic priority order:
/// 1. `CALIBER_PRESENTMON_PATH` env var (when regular file)
/// 2. Bundled `<resource_dir>/vendor/presentmon/PresentMon-2.4.1-x64.exe` (+ dev-mode manifest fallback)
/// 3. Sibling exe directory (`PresentMon-2.4.1-x64.exe`, `presentmon.exe`)
/// 4. Standard Intel install directories (`%ProgramFiles%` and `%ProgramFiles(x86)%`)
pub fn find_presentmon_candidates(resource_dir: Option<&Path>) -> Vec<PathBuf> {
    let env_override = std::env::var_os(PRESENTMON_ENV_OVERRIDE)
        .filter(|val| !val.is_empty())
        .map(PathBuf::from);
    let dev_manifest_dir = Some(PathBuf::from(env!("CARGO_MANIFEST_DIR")));
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(Path::to_path_buf));

    let mut program_files_dirs = Vec::new();
    for env_key in ["ProgramFiles", "ProgramFiles(x86)"] {
        if let Some(dir) = std::env::var_os(env_key).filter(|val| !val.is_empty()) {
            program_files_dirs.push(PathBuf::from(dir));
        }
    }
    if program_files_dirs.is_empty() {
        program_files_dirs.push(PathBuf::from(r"C:\Program Files"));
        program_files_dirs.push(PathBuf::from(r"C:\Program Files (x86)"));
    }

    let ctx = PresentMonDiscoveryContext {
        env_override,
        resource_dir: resource_dir.map(Path::to_path_buf),
        dev_manifest_dir,
        exe_dir,
        program_files_dirs,
    };

    find_presentmon_candidates_in(&ctx)
}

/// Returns the first existing regular PresentMon executable file from [`find_presentmon_candidates`].
pub fn find_presentmon_exe(resource_dir: Option<&Path>) -> Option<PathBuf> {
    find_presentmon_candidates(resource_dir)
        .into_iter()
        .find(|candidate| candidate.is_file())
}

fn split_csv_fields(line: &str) -> Vec<&str> {
    let mut fields = Vec::new();
    let bytes = line.as_bytes();
    let mut start = 0usize;
    let mut in_quotes = false;

    for (idx, &b) in bytes.iter().enumerate() {
        match b {
            b'"' => in_quotes = !in_quotes,
            b',' if !in_quotes => {
                if let Some(segment) = line.get(start..idx) {
                    fields.push(segment);
                }
                start = idx + 1;
            }
            _ => {}
        }
    }
    if let Some(tail) = line.get(start..) {
        fields.push(tail);
    }
    fields
}

/// Parses a PresentMon CSV header line into column indices, supporting both
/// PresentMon 1.x/2.0–2.3 (`msBetweenPresents`, `Process ID`) and PresentMon 2.4+ (`FrameTime`).
pub fn parse_csv_header(line: &str) -> Option<CsvColumns> {
    let cleaned = line.trim_start_matches('\u{feff}').trim();
    if cleaned.is_empty() {
        return None;
    }

    let fields = split_csv_fields(cleaned);
    let mut app_idx: Option<usize> = None;
    let mut pid_idx: Option<usize> = None;
    let mut frame_time_idx: Option<usize> = None;
    let mut frame_time_priority: u8 = u8::MAX;

    for (idx, raw) in fields.iter().enumerate() {
        let col = raw.trim().trim_matches('"').trim().to_ascii_lowercase();
        match col.as_str() {
            "application" => {
                if app_idx.is_none() {
                    app_idx = Some(idx);
                }
            }
            "processid" | "process id" | "pid" => {
                if pid_idx.is_none() {
                    pid_idx = Some(idx);
                }
            }
            "msbetweenpresents" if frame_time_priority > 0 => {
                frame_time_idx = Some(idx);
                frame_time_priority = 0;
            }
            "ms between presents" if frame_time_priority > 1 => {
                frame_time_idx = Some(idx);
                frame_time_priority = 1;
            }
            "frametime" if frame_time_priority > 2 => {
                frame_time_idx = Some(idx);
                frame_time_priority = 2;
            }
            "msbetweenframepresents" if frame_time_priority > 3 => {
                frame_time_idx = Some(idx);
                frame_time_priority = 3;
            }
            _ => {}
        }
    }

    Some(CsvColumns {
        app_idx: app_idx?,
        pid_idx: pid_idx?,
        frame_time_idx: frame_time_idx?,
    })
}

/// Parses a single PresentMon CSV data row, normalizing `Application` to its basename,
/// filtering excluded non-game processes, and rejecting non-finite or non-positive frame times.
pub fn parse_csv_row(columns: &CsvColumns, line: &str) -> Option<CsvFrameRow> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return None;
    }

    let fields = split_csv_fields(trimmed);
    let app_raw = *fields.get(columns.app_idx)?;
    let pid_raw = *fields.get(columns.pid_idx)?;
    let ms_raw = *fields.get(columns.frame_time_idx)?;

    let application = normalize_process_name(app_raw);
    if application.is_empty() || is_excluded_process(&application) {
        return None;
    }

    let process_id: u32 = pid_raw.trim().trim_matches('"').trim().parse().ok()?;
    if process_id == 0 {
        return None;
    }

    let frame_time_ms: f64 = ms_raw.trim().trim_matches('"').trim().parse().ok()?;
    if !frame_time_ms.is_finite() || frame_time_ms <= 0.0 {
        return None;
    }

    Some(CsvFrameRow {
        application,
        process_id,
        frame_time_ms,
    })
}

fn round_1(value: f64) -> f64 {
    (value * 10.0).round() / 10.0
}

fn round_2(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

/// Aggregates a buffered frame window by selecting the most active process (highest frame count)
/// and computing average FPS, average frame time, 1% low FPS, and 0.1% low FPS.
pub fn aggregate_frame_window(rows: &[CsvFrameRow], timestamp_ms: f64) -> Option<FpsSample> {
    if rows.is_empty() {
        return None;
    }

    let mut grouped: HashMap<u32, (&str, Vec<f64>)> = HashMap::new();
    for row in rows {
        if !row.frame_time_ms.is_finite() || row.frame_time_ms <= 0.0 || row.process_id == 0 {
            continue;
        }
        grouped
            .entry(row.process_id)
            .or_insert_with(|| (row.application.as_str(), Vec::new()))
            .1
            .push(row.frame_time_ms);
    }

    let (process_id, (process_name, mut frame_times)) =
        grouped
            .into_iter()
            .max_by(|(pid_a, (_, frames_a)), (pid_b, (_, frames_b))| {
                frames_a
                    .len()
                    .cmp(&frames_b.len())
                    .then_with(|| pid_b.cmp(pid_a))
            })?;

    if frame_times.is_empty() {
        return None;
    }

    frame_times.sort_by(f64::total_cmp);
    let count = frame_times.len();

    let avg_frame_time = frame_times.iter().sum::<f64>() / (count as f64);
    let avg_fps = 1000.0 / avg_frame_time;

    let one_percent_count = ((count as f64) * 0.01).floor() as usize;
    let one_percent_count = one_percent_count.clamp(1, count);
    let worst_one_percent = &frame_times[count - one_percent_count..];
    let avg_worst_1 = worst_one_percent.iter().sum::<f64>() / (one_percent_count as f64);
    let fps_1_low = 1000.0 / avg_worst_1;

    let point_one_percent_count = ((count as f64) * 0.001).floor() as usize;
    let point_one_percent_count = point_one_percent_count.clamp(1, count);
    let worst_point_one = &frame_times[count - point_one_percent_count..];
    let avg_worst_01 = worst_point_one.iter().sum::<f64>() / (point_one_percent_count as f64);
    let fps_01_low = 1000.0 / avg_worst_01;

    if !avg_fps.is_finite()
        || !avg_frame_time.is_finite()
        || !fps_1_low.is_finite()
        || !fps_01_low.is_finite()
    {
        return None;
    }

    let fps = round_1(avg_fps) as f32;
    let frame_time_ms = round_2(avg_frame_time) as f32;
    let fps_1_percent_low = round_1(fps_1_low) as f32;
    let fps_01_percent_low = round_1(fps_01_low) as f32;

    if !fps.is_finite()
        || fps <= 0.0
        || !frame_time_ms.is_finite()
        || frame_time_ms <= 0.0
        || !fps_1_percent_low.is_finite()
        || !fps_01_percent_low.is_finite()
    {
        return None;
    }

    Some(FpsSample {
        process_name: process_name.to_string(),
        process_id,
        fps,
        frame_time_ms,
        fps_1_percent_low: Some(fps_1_percent_low),
        fps_01_percent_low: Some(fps_01_percent_low),
        timestamp_ms,
    })
}

/// Classifies a PresentMon stderr diagnostic line into a structured [`FpsState`] error
/// when it indicates missing ETW privileges or an ETW session conflict.
pub fn classify_stderr_line(line: &str) -> Option<FpsState> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return None;
    }

    let lower = trimmed.to_ascii_lowercase();
    if lower.contains("access denied")
        || lower.contains("access is denied")
        || lower.contains("performance log users")
        || lower.contains("insufficient privilege")
        || (lower.contains("administrator")
            && (lower.contains("privilege") || lower.contains("permission")))
    {
        return Some(FpsState::PermissionRequired {
            reason: "PresentMon requires administrator privileges or membership in the 'Performance Log Users' group. Start RTSS for non-admin FPS tracking.".to_string(),
        });
    }

    if (lower.contains("trace session")
        && (lower.contains("already running")
            || lower.contains("already exists")
            || lower.contains("in use")))
        || (lower.contains("session") && lower.contains("already exists"))
        || lower.contains("error_already_exists")
    {
        return Some(FpsState::Error {
            message: "Another PresentMon frame-capture session is already running.".to_string(),
        });
    }

    None
}

enum PipeEvent {
    StdoutLine(String),
    StdoutEof,
    StderrLine(String),
    StderrEof,
}

struct PipeSessionState {
    columns: Option<CsvColumns>,
    buffer: Vec<CsvFrameRow>,
    last_valid_game_at: Option<Instant>,
    no_game_since: Instant,
    had_valid_game_data: bool,
    stdout_eof: bool,
    stderr_eof: bool,
    last_stderr_state: Option<FpsState>,
}

impl PipeSessionState {
    fn new(stdout_eof: bool, stderr_eof: bool) -> Self {
        Self {
            columns: None,
            buffer: Vec::new(),
            last_valid_game_at: None,
            no_game_since: Instant::now(),
            had_valid_game_data: false,
            stdout_eof,
            stderr_eof,
            last_stderr_state: None,
        }
    }

    fn handle_event(&mut self, event: PipeEvent) {
        match event {
            PipeEvent::StdoutLine(line) => {
                if self.columns.is_none() {
                    if let Some(cols) = parse_csv_header(&line) {
                        self.columns = Some(cols);
                    }
                    return;
                }
                if let Some(cols) = &self.columns
                    && let Some(row) = parse_csv_row(cols, &line)
                {
                    let now = Instant::now();
                    self.had_valid_game_data = true;
                    self.last_valid_game_at = Some(now);
                    self.no_game_since = now;
                    if self.buffer.len() < MAX_FRAME_WINDOW_ROWS {
                        self.buffer.push(row);
                    }
                }
            }
            PipeEvent::StderrLine(line) => {
                if !line.trim().is_empty() {
                    tracing::debug!(stderr = %line, "PresentMon diagnostic line");
                }
                if let Some(classified) = classify_stderr_line(&line) {
                    merge_stderr_state(&mut self.last_stderr_state, classified);
                }
            }
            PipeEvent::StdoutEof => {
                self.stdout_eof = true;
            }
            PipeEvent::StderrEof => {
                self.stderr_eof = true;
            }
        }
    }
}

fn spawn_pipe_reader(
    thread_name: &str,
    stream: Box<dyn Read + Send>,
    tx: mpsc::SyncSender<PipeEvent>,
    is_stdout: bool,
) -> Result<JoinHandle<()>, AppError> {
    thread::Builder::new()
        .name(thread_name.to_string())
        .spawn(move || {
            let mut reader = BufReader::new(stream);
            let mut buf = Vec::with_capacity(256);
            loop {
                buf.clear();
                match reader.read_until(b'\n', &mut buf) {
                    Ok(0) => break,
                    Ok(_) => {
                        let decoded = String::from_utf8_lossy(&buf);
                        let cleaned = decoded.trim_end_matches(['\r', '\n']).to_string();
                        let event = if is_stdout {
                            PipeEvent::StdoutLine(cleaned)
                        } else {
                            PipeEvent::StderrLine(cleaned)
                        };
                        if tx.send(event).is_err() {
                            return;
                        }
                    }
                    Err(_) => break,
                }
            }
            let eof = if is_stdout {
                PipeEvent::StdoutEof
            } else {
                PipeEvent::StderrEof
            };
            let _ = tx.send(eof);
        })
        .map_err(|err| {
            AppError::internal(
                ErrorCode::Internal,
                format!("Failed to spawn PresentMon pipe reader thread '{thread_name}'"),
            )
            .with_detail(err.to_string())
        })
}

fn merge_stderr_state(slot: &mut Option<FpsState>, incoming: FpsState) {
    match (&*slot, &incoming) {
        (Some(FpsState::PermissionRequired { .. }), _) => {}
        _ => *slot = Some(incoming),
    }
}

fn drain_pipe_events_for_stderr(
    rx: &mpsc::Receiver<PipeEvent>,
    deadline: Instant,
    last_stderr_state: &mut Option<FpsState>,
) {
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break;
        }
        match rx.recv_timeout(remaining.min(GRACEFUL_POLL_STEP)) {
            Ok(event) => {
                if let PipeEvent::StderrLine(line) = event {
                    if !line.trim().is_empty() {
                        tracing::debug!(stderr = %line, "PresentMon diagnostic line");
                    }
                    if let Some(classified) = classify_stderr_line(&line) {
                        merge_stderr_state(last_stderr_state, classified);
                    }
                }
                for _ in 0..128 {
                    match rx.try_recv() {
                        Ok(PipeEvent::StderrLine(line)) => {
                            if !line.trim().is_empty() {
                                tracing::debug!(stderr = %line, "PresentMon diagnostic line");
                            }
                            if let Some(classified) = classify_stderr_line(&line) {
                                merge_stderr_state(last_stderr_state, classified);
                            }
                        }
                        Ok(_) => {}
                        Err(mpsc::TryRecvError::Empty) => break,
                        Err(mpsc::TryRecvError::Disconnected) => return,
                    }
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

fn teardown_presentmon_child(
    child: &mut dyn ManagedPresentMonChild,
    etw: &dyn EtwSessionController,
    rx: mpsc::Receiver<PipeEvent>,
    stdout_handle: Option<JoinHandle<()>>,
    stderr_handle: Option<JoinHandle<()>>,
    last_stderr_state: &mut Option<FpsState>,
) {
    // Step 1: Request graceful ETW session shutdown via ControlTraceW(STOP).
    if let Err(err) = etw.stop_session(PRESENTMON_SESSION_NAME) {
        tracing::debug!(error = %err, "ETW stop_session returned error during graceful teardown");
    }

    // Step 2: Poll child.try_wait() up to 150ms in 15ms steps while draining pipes
    // so PresentMon can flush remaining output without blocking on full OS pipe buffers.
    let mut exited_gracefully = matches!(child.try_wait(), Ok(Some(_)));
    if !exited_gracefully {
        let deadline = Instant::now() + GRACEFUL_EXIT_TIMEOUT;
        while Instant::now() < deadline {
            let remaining = deadline.saturating_duration_since(Instant::now());
            let slice = remaining.min(GRACEFUL_POLL_STEP);
            match rx.recv_timeout(slice) {
                Ok(PipeEvent::StderrLine(line)) => {
                    if let Some(classified) = classify_stderr_line(&line) {
                        merge_stderr_state(last_stderr_state, classified);
                    }
                }
                Ok(_) => {
                    for _ in 0..128 {
                        match rx.try_recv() {
                            Ok(PipeEvent::StderrLine(line)) => {
                                if let Some(classified) = classify_stderr_line(&line) {
                                    merge_stderr_state(last_stderr_state, classified);
                                }
                            }
                            Ok(_) => {}
                            Err(_) => break,
                        }
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    if !slice.is_zero() {
                        thread::sleep(slice);
                    }
                }
            }

            if matches!(child.try_wait(), Ok(Some(_))) {
                exited_gracefully = true;
                break;
            }
        }
    }

    // Step 3: Drop Win32JobObject (killing child if still alive so pipes hit EOF),
    // reap child handle, drain any remaining stderr diagnostics until Disconnected
    // (or short timeout budget), then drop rx and join both reader threads.
    if exited_gracefully {
        child.drop_job_and_reap();
    } else {
        child.terminate_and_wait();
    }

    drain_pipe_events_for_stderr(
        &rx,
        Instant::now() + POST_REAP_DRAIN_TIMEOUT,
        last_stderr_state,
    );

    drop(rx);

    if let Some(handle) = stdout_handle
        && handle.join().is_err()
    {
        tracing::warn!("PresentMon stdout reader thread panicked during teardown");
    }
    if let Some(handle) = stderr_handle
        && handle.join().is_err()
    {
        tracing::warn!("PresentMon stderr reader thread panicked during teardown");
    }

    // Step 4: If a hard kill was required, invoke stop_session once more defensively
    // so no orphaned CaliberFPS ETW session persists.
    if !exited_gracefully && let Err(err) = etw.stop_session(PRESENTMON_SESSION_NAME) {
        tracing::debug!(error = %err, "Defensive post-kill ETW stop_session returned error");
    }
}

/// Runs a single PresentMon child session using non-blocking stdout/stderr pipe reader threads,
/// enforcing the 1s aggregation window, 3s revert-to-waiting timeout, 120s idle auto-stop,
/// and 4-step graceful ETW + Job Object teardown.
pub(super) fn run_presentmon_session(
    mut child: Box<dyn ManagedPresentMonChild>,
    etw: &dyn EtwSessionController,
    stop_signal: &StopSignal,
    timing: FpsTimingConfig,
    on_snapshot: &dyn Fn(FpsSnapshot),
) -> PresentMonSessionOutcome {
    let (tx, rx) = mpsc::sync_channel::<PipeEvent>(PIPE_CHANNEL_CAPACITY);

    let stdout_handle = match child.take_stdout() {
        Some(stdout) => {
            match spawn_pipe_reader("caliber-presentmon-stdout", stdout, tx.clone(), true) {
                Ok(handle) => Some(handle),
                Err(err) => {
                    drop(tx);
                    teardown_presentmon_child(&mut *child, etw, rx, None, None, &mut None);
                    return PresentMonSessionOutcome::TransientError {
                        message: err.message,
                        had_data: false,
                    };
                }
            }
        }
        None => None,
    };

    let stderr_handle = match child.take_stderr() {
        Some(stderr) => {
            match spawn_pipe_reader("caliber-presentmon-stderr", stderr, tx.clone(), false) {
                Ok(handle) => Some(handle),
                Err(err) => {
                    drop(tx);
                    teardown_presentmon_child(&mut *child, etw, rx, stdout_handle, None, &mut None);
                    return PresentMonSessionOutcome::TransientError {
                        message: err.message,
                        had_data: false,
                    };
                }
            }
        }
        None => None,
    };
    drop(tx);

    let mut session = PipeSessionState::new(stdout_handle.is_none(), stderr_handle.is_none());
    let mut window_start = Instant::now();
    let mut currently_running_game = false;
    let mut idle_triggered = false;
    let mut child_exited_at: Option<Instant> = None;

    while !stop_signal.is_stopped() {
        match rx.recv_timeout(timing.pipe_poll_interval) {
            Ok(first_event) => {
                session.handle_event(first_event);
                for _ in 0..MAX_DRAIN_PER_TICK {
                    if stop_signal.is_stopped() {
                        break;
                    }
                    match rx.try_recv() {
                        Ok(event) => session.handle_event(event),
                        Err(_) => break,
                    }
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                session.stdout_eof = true;
                session.stderr_eof = true;
            }
        }

        if stop_signal.is_stopped() {
            break;
        }

        if matches!(
            session.last_stderr_state,
            Some(FpsState::PermissionRequired { .. })
        ) {
            break;
        }

        if session.stdout_eof && session.stderr_eof {
            break;
        }
        if session.stdout_eof && matches!(child.try_wait(), Ok(Some(_))) {
            let exited_at = *child_exited_at.get_or_insert_with(Instant::now);
            if exited_at.elapsed() >= GRACEFUL_EXIT_TIMEOUT {
                break;
            }
        }

        let now = Instant::now();

        if !session.buffer.is_empty()
            && now.duration_since(window_start) >= timing.presentmon_flush_interval
        {
            if let Some(sample) = aggregate_frame_window(&session.buffer, now_unix_ms()) {
                currently_running_game = true;
                session.no_game_since = now;
                on_snapshot(FpsSnapshot {
                    enabled: true,
                    status: FpsState::Running,
                    provider: FpsProviderKind::Presentmon,
                    presentmon_available: true,
                    sample: Some(sample),
                });
            }
            session.buffer.clear();
            window_start = now;
        }

        if currently_running_game
            && let Some(last_game) = session.last_valid_game_at
            && now.duration_since(last_game) >= timing.no_game_revert_timeout
        {
            currently_running_game = false;
            session.no_game_since = last_game;
            on_snapshot(FpsSnapshot {
                enabled: true,
                status: FpsState::WaitingForGame,
                provider: FpsProviderKind::Presentmon,
                presentmon_available: true,
                sample: None,
            });
        }

        if !currently_running_game
            && now.duration_since(session.no_game_since) >= timing.no_game_idle_timeout
        {
            idle_triggered = true;
            break;
        }
    }

    teardown_presentmon_child(
        &mut *child,
        etw,
        rx,
        stdout_handle,
        stderr_handle,
        &mut session.last_stderr_state,
    );

    if stop_signal.is_stopped() {
        return PresentMonSessionOutcome::Stopped;
    }

    if idle_triggered {
        return PresentMonSessionOutcome::IdlePaused;
    }

    match session.last_stderr_state {
        Some(FpsState::PermissionRequired { reason }) => {
            PresentMonSessionOutcome::PermissionRequired(reason)
        }
        Some(FpsState::Error { message }) => PresentMonSessionOutcome::TransientError {
            message,
            had_data: session.had_valid_game_data,
        },
        _ => PresentMonSessionOutcome::UnexpectedExit {
            had_data: session.had_valid_game_data,
        },
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use proptest::prelude::*;
    use tempfile::TempDir;

    use super::*;

    #[test]
    fn candidate_order_prioritizes_env_override_then_bundled_then_sibling_then_installed() {
        let dir = TempDir::new().unwrap();
        let root = dir.path();

        let env_exe = root.join("override").join("custom-presentmon.exe");
        let resource_dir = root.join("resources");
        let bundled_exe = resource_dir
            .join("vendor")
            .join("presentmon")
            .join(PRESENTMON_BUNDLED_FILENAME);
        let exe_dir = root.join("bin");
        let sibling_v2 = exe_dir.join(PRESENTMON_BUNDLED_FILENAME);
        let sibling_plain = exe_dir.join("presentmon.exe");
        let prog_files = root.join("Program Files");
        let installed_dir = prog_files
            .join("Intel")
            .join("PresentMon")
            .join("PresentMonConsoleApplication");
        let installed_exe = installed_dir.join("PresentMon-2.3.0-x64.exe");

        for file in [
            &env_exe,
            &bundled_exe,
            &sibling_v2,
            &sibling_plain,
            &installed_exe,
        ] {
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, b"stub").unwrap();
        }

        // Prefix one path with \\?\ verbatim prefix to confirm strip_verbatim_prefix is applied.
        let verbatim_resource = PathBuf::from(format!(r"\\?\{}", resource_dir.display()));

        let ctx = PresentMonDiscoveryContext {
            env_override: Some(env_exe.clone()),
            resource_dir: Some(verbatim_resource),
            dev_manifest_dir: None,
            exe_dir: Some(exe_dir),
            program_files_dirs: vec![prog_files],
        };

        let candidates = find_presentmon_candidates_in(&ctx);
        assert!(
            candidates.len() >= 5,
            "expected at least 5 candidates, got {candidates:?}"
        );
        assert_eq!(candidates[0], env_exe);
        assert_eq!(candidates[1], bundled_exe);
        assert!(
            !candidates[1].to_string_lossy().starts_with(r"\\?\"),
            "candidate must strip verbatim prefix: {:?}",
            candidates[1]
        );
        assert_eq!(candidates[2], sibling_v2);
        assert_eq!(candidates[3], sibling_plain);
        assert_eq!(candidates[4], installed_exe);
    }

    #[test]
    fn parses_presentmon_csv_headers_across_column_variants_and_filters_excluded_apps() {
        // Variant 1: PresentMon 1.x / 2.0-2.3 (msBetweenPresents, ProcessID)
        let cols_v1 = parse_csv_header(
            "Application,ProcessID,SwapChainAddress,Runtime,msBetweenPresents,msInPresentAPI",
        )
        .expect("v1 header");
        let row = parse_csv_row(
            &cols_v1,
            r#""C:\Games\EldenRing\eldenring.exe",4242,0x1234,DXGI,8.33,0.4"#,
        )
        .expect("valid game row");
        assert_eq!(row.application, "eldenring.exe");
        assert_eq!(row.process_id, 4242);
        assert!((row.frame_time_ms - 8.33).abs() < 1e-6);

        // Variant 2: Spaced Process ID + PascalCase MsBetweenPresents + UTF-8 BOM
        let cols_v2 = parse_csv_header("\u{feff}Application,Process ID,MsBetweenPresents")
            .expect("v2 header");
        let row2 = parse_csv_row(&cols_v2, "valorant.exe,9001,4.0").expect("valid v2 row");
        assert_eq!(row2.application, "valorant.exe");
        assert_eq!(row2.process_id, 9001);
        assert!((row2.frame_time_ms - 4.0).abs() < 1e-6);

        // Variant 3: PresentMon 2.4+ FrameTime column
        let cols_v3 = parse_csv_header("Application,ProcessID,CPUStartTime,FrameTime,CPUBusy")
            .expect("v3 header");
        let row3 = parse_csv_row(&cols_v3, "cs2.exe,777,1.0,5.0,2.5").expect("valid v3 row");
        assert_eq!(row3.application, "cs2.exe");
        assert_eq!(row3.process_id, 777);
        assert!((row3.frame_time_ms - 5.0).abs() < 1e-6);

        // Excluded apps must be filtered out (case-insensitive, full path or basename)
        for excluded in [
            r#""C:\Program Files\Caliber\Caliber.exe",100,16.6"#,
            "msedgewebview2.exe,101,16.6",
            "dwm.exe,102,16.6",
            "chrome.exe,103,16.6",
            "explorer.exe,104,16.6",
        ] {
            assert!(
                parse_csv_row(&cols_v2, excluded).is_none(),
                "expected excluded row to be filtered: {excluded}"
            );
        }

        // Invalid / non-finite / zero / negative frame times must be rejected
        for invalid in [
            "game.exe,105,0",
            "game.exe,105,-4.5",
            "game.exe,105,NaN",
            "game.exe,105,inf",
            "game.exe,105,NA",
            "game.exe,0,8.33",
        ] {
            assert!(
                parse_csv_row(&cols_v2, invalid).is_none(),
                "expected invalid row to be rejected: {invalid}"
            );
        }
    }

    #[test]
    fn aggregates_most_active_process_avg_and_low_percentiles() {
        let mut rows = Vec::new();
        // Background process with only 5 frames
        for _ in 0..5 {
            rows.push(CsvFrameRow {
                application: "launcher.exe".to_string(),
                process_id: 111,
                frame_time_ms: 16.67,
            });
        }
        // Main game process with 100 frames: 99 frames at 10.0 ms (100 FPS) and 1 spike at 20.0 ms (50 FPS)
        for _ in 0..99 {
            rows.push(CsvFrameRow {
                application: "game.exe".to_string(),
                process_id: 4242,
                frame_time_ms: 10.0,
            });
        }
        rows.push(CsvFrameRow {
            application: "game.exe".to_string(),
            process_id: 4242,
            frame_time_ms: 20.0,
        });

        let sample = aggregate_frame_window(&rows, 1_700_000_000_000.0)
            .expect("must aggregate most active process");

        assert_eq!(sample.process_name, "game.exe");
        assert_eq!(sample.process_id, 4242);
        // Average frame time = (99*10 + 20) / 100 = 10.10 ms => ~99.0 FPS
        assert_eq!(sample.frame_time_ms, 10.1);
        assert_eq!(sample.fps, 99.0);
        // Worst 1% (1 frame) = 20.0 ms => 50.0 FPS; worst 0.1% (1 frame) = 20.0 ms => 50.0 FPS
        assert_eq!(sample.fps_1_percent_low, Some(50.0));
        assert_eq!(sample.fps_01_percent_low, Some(50.0));
        assert_eq!(sample.timestamp_ms, 1_700_000_000_000.0);
    }

    #[test]
    fn classifies_stderr_access_denied_as_permission_required_and_session_conflict_as_error() {
        let perm = classify_stderr_line(
            "error: failed to start trace session: access denied (requires Performance Log Users)",
        );
        assert!(
            matches!(perm, Some(FpsState::PermissionRequired { .. })),
            "expected PermissionRequired, got {perm:?}"
        );

        let conflict = classify_stderr_line("error: trace session 'CaliberFPS' is already running");
        match conflict {
            Some(FpsState::Error { message }) => {
                assert_eq!(
                    message,
                    "Another PresentMon frame-capture session is already running."
                );
                assert!(!message.contains("ETW"));
            }
            other => panic!("expected Error for session conflict, got {other:?}"),
        }

        assert_eq!(
            classify_stderr_line("Started tracing session CaliberFPS"),
            None
        );
        assert_eq!(classify_stderr_line("   "), None);
    }

    #[cfg(windows)]
    #[test]
    fn win32_child_teardown_kills_long_running_process_and_joins_pipe_readers_promptly() {
        use std::os::windows::process::CommandExt;
        use std::sync::Mutex;

        struct NoopEtw(Mutex<Vec<String>>);
        impl EtwSessionController for NoopEtw {
            fn stop_session(&self, session_name: &str) -> Result<(), AppError> {
                self.0.lock().unwrap().push(session_name.to_string());
                Ok(())
            }
        }

        let job = Win32JobObject::new_kill_on_close().expect("create job object");
        let child = Command::new("cmd")
            .args([
                "/C",
                "echo Application,ProcessID,msBetweenPresents & ping -n 30 127.0.0.1 >nul",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .expect("spawn child");
        job.assign_child(&child).expect("assign child to job");

        let managed = Box::new(Win32PresentMonChild {
            child,
            job: Some(job),
        });
        let etw = NoopEtw(Mutex::new(Vec::new()));
        let stop = StopSignal::new();
        let stop_clone = stop.clone();
        let timing = FpsTimingConfig {
            rtss_poll_interval: Duration::from_millis(20),
            presentmon_flush_interval: Duration::from_millis(50),
            no_game_revert_timeout: Duration::from_secs(5),
            no_game_idle_timeout: Duration::from_secs(30),
            reported_idle_seconds: 120,
            pipe_poll_interval: Duration::from_millis(20),
            backoff_delays: [
                Duration::from_millis(20),
                Duration::from_millis(40),
                Duration::from_millis(80),
                Duration::from_millis(150),
            ],
        };

        let trigger = thread::spawn(move || {
            thread::sleep(Duration::from_millis(60));
            stop_clone.signal();
        });

        let started = Instant::now();
        let outcome = run_presentmon_session(managed, &etw, &stop, timing, &|_| {});
        let elapsed = started.elapsed();
        trigger.join().unwrap();

        assert_eq!(outcome, PresentMonSessionOutcome::Stopped);
        assert!(
            elapsed < Duration::from_secs(2),
            "expected prompt Job Object teardown, took {elapsed:?}"
        );
        // Because cmd ignores ETW stop_session, both initial stop_session and post-kill defensive stop_session fire.
        let calls = etw.0.lock().unwrap().clone();
        assert_eq!(
            calls,
            vec![
                PRESENTMON_SESSION_NAME.to_string(),
                PRESENTMON_SESSION_NAME.to_string(),
            ]
        );
    }

    #[test]
    fn fast_exit_drains_delayed_stderr_permission_error_without_dropping_it() {
        use std::io;

        struct DelayedBytesReader {
            delay: Duration,
            payload: Option<Vec<u8>>,
        }

        impl Read for DelayedBytesReader {
            fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
                let Some(bytes) = self.payload.take() else {
                    return Ok(0);
                };
                if !self.delay.is_zero() {
                    thread::sleep(self.delay);
                }
                let n = bytes.len().min(out.len());
                out[..n].copy_from_slice(&bytes[..n]);
                if n < bytes.len() {
                    self.payload = Some(bytes[n..].to_vec());
                }
                Ok(n)
            }
        }

        struct FastExitChild {
            stdout: Option<Box<dyn Read + Send>>,
            stderr: Option<Box<dyn Read + Send>>,
        }

        impl ManagedPresentMonChild for FastExitChild {
            fn take_stdout(&mut self) -> Option<Box<dyn Read + Send>> {
                self.stdout.take()
            }
            fn take_stderr(&mut self) -> Option<Box<dyn Read + Send>> {
                self.stderr.take()
            }
            fn try_wait(&mut self) -> io::Result<Option<i32>> {
                Ok(Some(1))
            }
            fn terminate_and_wait(&mut self) {}
            fn drop_job_and_reap(&mut self) {}
        }

        struct DummyEtw;
        impl EtwSessionController for DummyEtw {
            fn stop_session(&self, _session_name: &str) -> Result<(), AppError> {
                Ok(())
            }
        }

        let child = Box::new(FastExitChild {
            // Stdout hits EOF immediately while stderr delivers Access Denied 25ms later.
            stdout: Some(Box::new(io::empty())),
            stderr: Some(Box::new(DelayedBytesReader {
                delay: Duration::from_millis(25),
                payload: Some(b"error: access denied starting trace session\r\n".to_vec()),
            })),
        });

        let stop = StopSignal::new();
        let timing = FpsTimingConfig {
            pipe_poll_interval: Duration::from_millis(10),
            ..FpsTimingConfig::default()
        };

        let outcome = run_presentmon_session(child, &DummyEtw, &stop, timing, &|_| {});
        assert!(
            matches!(outcome, PresentMonSessionOutcome::PermissionRequired(_)),
            "expected PermissionRequired even when stdout hits EOF before stderr, got {outcome:?}"
        );
    }

    #[test]
    fn pipe_readers_survive_non_utf8_bytes_on_stdout_and_stderr() {
        use std::io;
        use std::sync::Mutex;

        struct ScriptedChunksReader {
            chunks: Vec<(Duration, Vec<u8>)>,
            index: usize,
            current: Vec<u8>,
            pos: usize,
        }

        impl Read for ScriptedChunksReader {
            fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
                while self.pos >= self.current.len() {
                    let Some((delay, bytes)) = self.chunks.get(self.index).cloned() else {
                        return Ok(0);
                    };
                    self.index += 1;
                    if !delay.is_zero() {
                        thread::sleep(delay);
                    }
                    self.current = bytes;
                    self.pos = 0;
                }
                let avail = &self.current[self.pos..];
                let n = avail.len().min(out.len());
                out[..n].copy_from_slice(&avail[..n]);
                self.pos += n;
                Ok(n)
            }
        }

        struct ScriptedChild {
            stdout: Option<Box<dyn Read + Send>>,
            stderr: Option<Box<dyn Read + Send>>,
        }

        impl ManagedPresentMonChild for ScriptedChild {
            fn take_stdout(&mut self) -> Option<Box<dyn Read + Send>> {
                self.stdout.take()
            }
            fn take_stderr(&mut self) -> Option<Box<dyn Read + Send>> {
                self.stderr.take()
            }
            fn try_wait(&mut self) -> io::Result<Option<i32>> {
                Ok(None)
            }
            fn terminate_and_wait(&mut self) {}
            fn drop_job_and_reap(&mut self) {}
        }

        struct DummyEtw;
        impl EtwSessionController for DummyEtw {
            fn stop_session(&self, _session_name: &str) -> Result<(), AppError> {
                Ok(())
            }
        }

        // Case 1: Non-UTF-8 bytes in stdout do not terminate the stdout reader thread.
        let stdout_reader = ScriptedChunksReader {
            chunks: vec![
                (
                    Duration::ZERO,
                    b"Application,ProcessID,msBetweenPresents\n".to_vec(),
                ),
                // Localized ANSI / invalid UTF-8 bytes in path before valid ASCII game rows:
                (
                    Duration::ZERO,
                    b"C:\\Spiele\\\xFF\xFE\\intro.exe,100,16.0\n".to_vec(),
                ),
                (
                    Duration::ZERO,
                    b"game.exe,4242,10.0\ngame.exe,4242,10.0\n".to_vec(),
                ),
                (Duration::from_millis(45), b"game.exe,4242,10.0\n".to_vec()),
                (Duration::from_millis(45), Vec::new()),
            ],
            index: 0,
            current: Vec::new(),
            pos: 0,
        };
        let child1 = Box::new(ScriptedChild {
            stdout: Some(Box::new(stdout_reader)),
            stderr: Some(Box::new(io::empty())),
        });
        let captured = Mutex::new(Vec::<FpsSnapshot>::new());
        let timing = FpsTimingConfig {
            presentmon_flush_interval: Duration::from_millis(30),
            pipe_poll_interval: Duration::from_millis(10),
            no_game_revert_timeout: Duration::from_secs(5),
            no_game_idle_timeout: Duration::from_secs(30),
            ..FpsTimingConfig::default()
        };
        let stop = StopSignal::new();
        let _ = run_presentmon_session(child1, &DummyEtw, &stop, timing, &|snap| {
            captured.lock().unwrap().push(snap);
        });
        let snaps = captured.lock().unwrap();
        assert!(
            snaps.iter().any(|s| {
                s.status == FpsState::Running
                    && s.sample
                        .as_ref()
                        .is_some_and(|sample| sample.process_name == "game.exe")
            }),
            "expected stdout reader to survive non-UTF-8 bytes and emit game.exe, got {snaps:?}"
        );

        // Case 2: Non-UTF-8 bytes in stderr do not terminate the stderr reader thread.
        let stderr_reader = ScriptedChunksReader {
            chunks: vec![
                (Duration::ZERO, b"Hinweis \xE4\xF6\xFC: starting\n".to_vec()),
                (
                    Duration::ZERO,
                    b"Fehler \xFF\xFE: Access Denied starting trace session\n".to_vec(),
                ),
            ],
            index: 0,
            current: Vec::new(),
            pos: 0,
        };
        let child2 = Box::new(ScriptedChild {
            stdout: Some(Box::new(io::empty())),
            stderr: Some(Box::new(stderr_reader)),
        });
        let outcome = run_presentmon_session(child2, &DummyEtw, &stop, timing, &|_| {});
        assert!(
            matches!(outcome, PresentMonSessionOutcome::PermissionRequired(_)),
            "expected stderr reader to survive non-UTF-8 bytes and classify Access Denied, got {outcome:?}"
        );
    }

    proptest! {
        #[test]
        fn proptest_aggregate_frame_window_preserves_monotonic_percentile_ordering(
            frame_times in prop::collection::vec(0.5_f64..=200.0_f64, 1..200)
        ) {
            let rows: Vec<CsvFrameRow> = frame_times
                .into_iter()
                .map(|ms| CsvFrameRow {
                    application: "bench.exe".to_string(),
                    process_id: 999,
                    frame_time_ms: ms,
                })
                .collect();

            let sample = aggregate_frame_window(&rows, 42.0)
                .expect("non-empty positive frame times must aggregate");
            let low1 = sample.fps_1_percent_low.expect("1% low present");
            let low01 = sample.fps_01_percent_low.expect("0.1% low present");

            prop_assert!(sample.fps.is_finite() && sample.fps > 0.0);
            prop_assert!(sample.frame_time_ms.is_finite() && sample.frame_time_ms > 0.0);
            prop_assert!(low1.is_finite() && low1 > 0.0);
            prop_assert!(low01.is_finite() && low01 > 0.0);

            prop_assert!(
                low01 <= low1 + 0.15,
                "expected 0.1% low ({low01}) <= 1% low ({low1})"
            );
            prop_assert!(
                low1 <= sample.fps + 0.15,
                "expected 1% low ({low1}) <= avg fps ({})",
                sample.fps
            );
        }
    }
}
