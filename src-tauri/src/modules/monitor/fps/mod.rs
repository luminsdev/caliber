//! Native Rust FPS telemetry engine coordinating RTSS shared memory (primary)
//! and Intel PresentMon CSV pipe with Win32 Job Object containment (fallback).

pub mod presentmon;
pub mod rtss;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::core::error::AppError;
use crate::core::platform::monitor::{
    EtwSessionController, ProcessImagePathReader, SharedMemoryReader, Win32EtwSessionController,
    Win32ProcessImagePathReader, Win32SharedMemoryReader, monotonic_tick_count_ms,
};
use crate::core::stoppable_thread::{StopSignal, StoppableThread};
use crate::modules::monitor::types::{FpsProviderKind, FpsSnapshot, FpsState};

use self::presentmon::{
    NO_GAME_IDLE_TIMEOUT, NO_GAME_REVERT_TIMEOUT, PIPE_POLL_INTERVAL, PresentMonLauncher,
    PresentMonSessionOutcome, Win32PresentMonLauncher, run_presentmon_session,
};
use self::rtss::{RtssReadResult, read_rtss_into};

const FPS_WORKER_THREAD_NAME: &str = "caliber-monitor-fps";

const EXCLUDED_PROCESSES: &[&str] = &[
    // Caliber & embedded web runtimes
    "caliber.exe",
    "msedgewebview2.exe",
    "cefsharp.browsersubprocess.exe",
    // Windows shell, system UI & overlays
    "dwm.exe",
    "csrss.exe",
    "explorer.exe",
    "searchhost.exe",
    "searchapp.exe",
    "shellexperiencehost.exe",
    "startmenuexperiencehost.exe",
    "textinputhost.exe",
    "systemsettings.exe",
    "applicationframehost.exe",
    "lockapp.exe",
    "logonui.exe",
    "widgets.exe",
    "widgetservice.exe",
    "taskmgr.exe",
    "snippingtool.exe",
    "screenclippinghost.exe",
    "phoneexperiencehost.exe",
    "copilot.exe",
    "gamebar.exe",
    "gamebarftserver.exe",
    "xboxpcapp.exe",
    "xboxapp.exe",
    "nvidia overlay.exe",
    "nvidia share.exe",
    "nvidia app.exe",
    "nvcontainer.exe",
    "rtss.exe",
    "rtsshooksloader64.exe",
    "msiafterburner.exe",
    // Web browsers
    "chrome.exe",
    "msedge.exe",
    "firefox.exe",
    "brave.exe",
    "opera.exe",
    "opera_gx.exe",
    "vivaldi.exe",
    "arc.exe",
    "zen.exe",
    "waterfox.exe",
    // IDEs, code editors & terminals
    "code.exe",
    "code - insiders.exe",
    "cursor.exe",
    "windsurf.exe",
    "antigravity.exe",
    "devenv.exe",
    "rider64.exe",
    "idea64.exe",
    "webstorm64.exe",
    "pycharm64.exe",
    "clion64.exe",
    "goland64.exe",
    "rustrover64.exe",
    "zed.exe",
    "sublime_text.exe",
    "windowsterminal.exe",
    "wt.exe",
    "alacritty.exe",
    "wezterm-gui.exe",
    "kitty.exe",
    "conhost.exe",
    // Chat, productivity, media, capture, wallpapers & store launchers
    "discord.exe",
    "discordptb.exe",
    "discordcanary.exe",
    "slack.exe",
    "telegram.exe",
    "zalo.exe",
    "whatsapp.exe",
    "messenger.exe",
    "ms-teams.exe",
    "msteams.exe",
    "spotify.exe",
    "vlc.exe",
    "mpv.exe",
    "potplayermini64.exe",
    "obs64.exe",
    "obs32.exe",
    "streamlabs obs.exe",
    "notion.exe",
    "obsidian.exe",
    "figma.exe",
    "steam.exe",
    "steamwebhelper.exe",
    "epicgameslauncher.exe",
    "epicwebhelper.exe",
    "eadesktop.exe",
    "eabackgroundservice.exe",
    "upc.exe",
    "battle.net.exe",
    "riotclientservices.exe",
    "riotclientux.exe",
    "riotclientuxrender.exe",
    "galaxyclient.exe",
    "playnite.desktopapp.exe",
    "wallpaper32.exe",
    "wallpaper64.exe",
    "lively.exe",
];

const EXCLUDED_PROCESS_PREFIXES: &[&str] = &["presentmon", "powertoys."];

pub(super) fn normalize_process_name(raw: &str) -> String {
    let trimmed = raw.trim().trim_matches('"').trim();
    match trimmed.rfind(['\\', '/']) {
        Some(idx) => trimmed.get(idx + 1..).unwrap_or("").trim().to_string(),
        None => trimmed.to_string(),
    }
}

pub(super) fn is_excluded_process(name: &str) -> bool {
    let normalized = normalize_process_name(name);
    if normalized.is_empty() {
        return true;
    }
    // Reject PresentMon/OS placeholders (e.g. `<unknown>`, `<error>`) emitted when
    // Standard User ETW capture encounters protected system processes such as `dwm.exe`.
    if normalized.starts_with('<') || normalized.ends_with('>') {
        return true;
    }
    let lower = normalized.to_ascii_lowercase();
    if matches!(lower.as_str(), "unknown" | "system" | "idle") || !lower.ends_with(".exe") {
        return true;
    }
    if EXCLUDED_PROCESS_PREFIXES
        .iter()
        .any(|prefix| lower.starts_with(prefix))
    {
        return true;
    }
    EXCLUDED_PROCESSES.iter().any(|excluded| lower == *excluded)
}

#[derive(Debug, Default, Clone, Copy)]
struct NoopProcessImagePathReader;

impl ProcessImagePathReader for NoopProcessImagePathReader {
    fn executable_path(&self, _pid: u32) -> Option<PathBuf> {
        None
    }
}

pub(super) fn now_unix_ms() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64() * 1000.0)
        .unwrap_or(0.0)
}

#[derive(Debug, Clone, Copy)]
pub struct FpsTimingConfig {
    pub rtss_poll_interval: Duration,
    pub presentmon_flush_interval: Duration,
    pub no_game_revert_timeout: Duration,
    pub no_game_idle_timeout: Duration,
    pub reported_idle_seconds: u32,
    pub pipe_poll_interval: Duration,
    pub backoff_delays: [Duration; 4],
}

impl Default for FpsTimingConfig {
    fn default() -> Self {
        Self {
            rtss_poll_interval: Duration::from_secs(1),
            presentmon_flush_interval: Duration::from_secs(1),
            no_game_revert_timeout: NO_GAME_REVERT_TIMEOUT,
            no_game_idle_timeout: NO_GAME_IDLE_TIMEOUT,
            reported_idle_seconds: NO_GAME_IDLE_TIMEOUT.as_secs() as u32,
            pipe_poll_interval: PIPE_POLL_INTERVAL,
            backoff_delays: [
                Duration::from_secs(2),
                Duration::from_secs(4),
                Duration::from_secs(8),
                Duration::from_secs(15),
            ],
        }
    }
}

type UpdateCallback = Arc<dyn Fn(FpsSnapshot) + Send + Sync>;

struct FpsEngineState {
    snapshot: FpsSnapshot,
    resource_dir: Option<PathBuf>,
    on_update: Option<UpdateCallback>,
}

struct WorkerActiveGuard {
    flag: Arc<AtomicBool>,
}

impl Drop for WorkerActiveGuard {
    fn drop(&mut self) {
        self.flag.store(false, Ordering::SeqCst);
    }
}

/// Native Rust FPS engine managing RTSS shared-memory polling and PresentMon fallback.
///
/// Lock hierarchy (strict DAG — callbacks are NEVER invoked while holding any lock):
/// `lifecycle` -> `worker` -> `state` (leaf lock).
pub struct FpsEngine {
    shm_reader: Arc<dyn SharedMemoryReader>,
    etw_controller: Arc<dyn EtwSessionController>,
    launcher: Arc<dyn PresentMonLauncher>,
    path_reader: Arc<dyn ProcessImagePathReader>,
    tick_provider: Arc<dyn Fn() -> u32 + Send + Sync>,
    timing: FpsTimingConfig,
    lifecycle: Mutex<()>,
    worker: StoppableThread,
    worker_active: Arc<AtomicBool>,
    state: Arc<Mutex<FpsEngineState>>,
}

impl FpsEngine {
    pub fn new() -> Self {
        Self::with_dependencies(
            Arc::new(Win32SharedMemoryReader),
            Arc::new(Win32EtwSessionController),
            Arc::new(Win32PresentMonLauncher),
            Arc::new(monotonic_tick_count_ms),
            FpsTimingConfig::default(),
        )
        .with_path_reader(Arc::new(Win32ProcessImagePathReader))
    }

    pub fn with_dependencies(
        shm_reader: Arc<dyn SharedMemoryReader>,
        etw_controller: Arc<dyn EtwSessionController>,
        launcher: Arc<dyn PresentMonLauncher>,
        tick_provider: Arc<dyn Fn() -> u32 + Send + Sync>,
        timing: FpsTimingConfig,
    ) -> Self {
        let presentmon_available = launcher.find_executable(None).is_some();
        Self {
            shm_reader,
            etw_controller,
            launcher,
            path_reader: Arc::new(NoopProcessImagePathReader),
            tick_provider,
            timing,
            lifecycle: Mutex::new(()),
            worker: StoppableThread::new(),
            worker_active: Arc::new(AtomicBool::new(false)),
            state: Arc::new(Mutex::new(FpsEngineState {
                snapshot: FpsSnapshot {
                    enabled: false,
                    status: FpsState::Disabled,
                    provider: FpsProviderKind::None,
                    presentmon_available,
                    sample: None,
                },
                resource_dir: None,
                on_update: None,
            })),
        }
    }

    pub fn with_path_reader(mut self, path_reader: Arc<dyn ProcessImagePathReader>) -> Self {
        self.path_reader = path_reader;
        self
    }

    /// Pure filesystem discovery check for bundled PresentMon; never spawns a worker or child process.
    pub fn is_presentmon_available(&self) -> bool {
        let resource_dir = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .resource_dir
            .clone();
        self.launcher
            .find_executable(resource_dir.as_deref())
            .is_some()
    }

    pub fn set_resource_dir(&self, dir: Option<PathBuf>) {
        let available = self.launcher.find_executable(dir.as_deref()).is_some();

        let emission = {
            let _lifecycle = self
                .lifecycle
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());

            let (should_restart, on_update, previous_snapshot) = {
                let mut guard = self
                    .state
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                let prev_snap = guard.snapshot.clone();
                guard.resource_dir = dir;
                guard.snapshot.presentmon_available = available;

                let needs_restart = available
                    && guard.snapshot.enabled
                    && !(prev_snap.presentmon_available
                        && guard.snapshot.status == FpsState::WaitingForGame)
                    && !matches!(
                        guard.snapshot.status,
                        FpsState::Running
                            | FpsState::IdlePaused { .. }
                            | FpsState::PermissionRequired { .. }
                    );
                (needs_restart, guard.on_update.clone(), prev_snap)
            };

            if should_restart && let Some(callback) = on_update {
                // Join any existing worker first so a late `Unavailable` emission from a
                // pre-resource-dir probe cannot overwrite the recovered state.
                self.worker.stop();

                let waiting_snapshot = FpsSnapshot {
                    enabled: true,
                    status: FpsState::WaitingForGame,
                    provider: FpsProviderKind::None,
                    presentmon_available: true,
                    sample: None,
                };
                {
                    let mut guard = self
                        .state
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    guard.snapshot = waiting_snapshot.clone();
                }

                match self.spawn_worker(Arc::clone(&callback)) {
                    Ok(()) => Some((callback, waiting_snapshot)),
                    Err(err) => {
                        tracing::warn!(
                            error = %err,
                            "Failed to restart FPS worker after resource_dir became available"
                        );
                        let mut guard = self
                            .state
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner());
                        guard.snapshot = previous_snapshot;
                        None
                    }
                }
            } else {
                None
            }
        };

        // Invoke callback strictly outside all locks.
        if let Some((callback, snapshot)) = emission {
            callback(snapshot);
        }
    }

    pub fn start(&self, on_update: UpdateCallback) -> Result<(), AppError> {
        let _lifecycle = self
            .lifecycle
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());

        // Stop any previously active worker cleanly before replacing state.
        self.worker.stop();

        {
            let mut guard = self
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let presentmon_available = self
                .launcher
                .find_executable(guard.resource_dir.as_deref())
                .is_some();
            guard.snapshot = FpsSnapshot {
                enabled: true,
                status: FpsState::WaitingForGame,
                provider: FpsProviderKind::None,
                presentmon_available,
                sample: None,
            };
            guard.on_update = Some(Arc::clone(&on_update));
        }

        if let Err(err) = self.spawn_worker(on_update) {
            let mut guard = self
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            guard.snapshot.enabled = false;
            guard.snapshot.status = FpsState::Disabled;
            guard.snapshot.provider = FpsProviderKind::None;
            guard.snapshot.sample = None;
            guard.on_update = None;
            return Err(err);
        }

        Ok(())
    }

    pub fn stop(&self) {
        let emission = {
            let _lifecycle = self
                .lifecycle
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());

            self.worker.stop();
            self.worker_active.store(false, Ordering::SeqCst);

            let mut guard = self
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let was_enabled = guard.snapshot.enabled;
            let presentmon_available = self
                .launcher
                .find_executable(guard.resource_dir.as_deref())
                .is_some();
            let disabled = FpsSnapshot {
                enabled: false,
                status: FpsState::Disabled,
                provider: FpsProviderKind::None,
                presentmon_available,
                sample: None,
            };
            guard.snapshot = disabled.clone();
            let callback = guard.on_update.take();
            if was_enabled {
                callback.map(|cb| (cb, disabled))
            } else {
                None
            }
        };

        // Invoke callback strictly outside all locks.
        if let Some((callback, disabled_snapshot)) = emission {
            callback(disabled_snapshot);
        }
    }

    pub fn resume(&self) -> Result<FpsSnapshot, AppError> {
        let _lifecycle = self
            .lifecycle
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());

        let (enabled, resource_dir, callback, current_snapshot) = {
            let guard = self
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            (
                guard.snapshot.enabled,
                guard.resource_dir.clone(),
                guard.on_update.clone(),
                guard.snapshot.clone(),
            )
        };

        if !enabled {
            return Ok(current_snapshot);
        }

        let Some(on_update) = callback else {
            return Ok(current_snapshot);
        };

        self.worker.stop();

        let presentmon_available = self
            .launcher
            .find_executable(resource_dir.as_deref())
            .is_some();
        let waiting_snapshot = FpsSnapshot {
            enabled: true,
            status: FpsState::WaitingForGame,
            provider: FpsProviderKind::None,
            presentmon_available,
            sample: None,
        };
        {
            let mut guard = self
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            guard.snapshot = waiting_snapshot.clone();
        }

        if let Err(err) = self.spawn_worker(on_update) {
            let mut guard = self
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            guard.snapshot = current_snapshot;
            return Err(err);
        }

        Ok(waiting_snapshot)
    }

    pub fn snapshot(&self) -> FpsSnapshot {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .snapshot
            .clone()
    }

    pub fn is_running(&self) -> bool {
        self.worker_active.load(Ordering::SeqCst)
    }

    fn spawn_worker(&self, on_update: UpdateCallback) -> Result<(), AppError> {
        let shm_reader = Arc::clone(&self.shm_reader);
        let etw_controller = Arc::clone(&self.etw_controller);
        let launcher = Arc::clone(&self.launcher);
        let path_reader = Arc::clone(&self.path_reader);
        let tick_provider = Arc::clone(&self.tick_provider);
        let state = Arc::clone(&self.state);
        let worker_active = Arc::clone(&self.worker_active);
        let timing = self.timing;

        worker_active.store(true, Ordering::SeqCst);
        let spawn_result = self
            .worker
            .replace(FPS_WORKER_THREAD_NAME, move |stop_signal| {
                let _active_guard = WorkerActiveGuard {
                    flag: worker_active,
                };
                let coordinator = CoordinatorContext {
                    stop_signal: &stop_signal,
                    shm_reader: &*shm_reader,
                    etw_controller: &*etw_controller,
                    launcher: &*launcher,
                    path_reader: &*path_reader,
                    tick_provider: &*tick_provider,
                    timing,
                    state: &state,
                    on_update: &on_update,
                };
                coordinator.run();
            });

        if spawn_result.is_err() {
            self.worker_active.store(false, Ordering::SeqCst);
        }
        spawn_result
    }
}

impl Default for FpsEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for FpsEngine {
    fn drop(&mut self) {
        self.worker.stop();
        self.worker_active.store(false, Ordering::SeqCst);
    }
}

fn publish_snapshot(
    state: &Mutex<FpsEngineState>,
    on_update: &UpdateCallback,
    snapshot: FpsSnapshot,
) {
    let should_emit = {
        let mut guard = state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if guard.snapshot == snapshot {
            false
        } else {
            guard.snapshot = snapshot.clone();
            true
        }
    };
    if should_emit {
        on_update(snapshot);
    }
}

struct CoordinatorContext<'a> {
    stop_signal: &'a StopSignal,
    shm_reader: &'a dyn SharedMemoryReader,
    etw_controller: &'a dyn EtwSessionController,
    launcher: &'a dyn PresentMonLauncher,
    path_reader: &'a dyn ProcessImagePathReader,
    tick_provider: &'a (dyn Fn() -> u32 + Send + Sync),
    timing: FpsTimingConfig,
    state: &'a Mutex<FpsEngineState>,
    on_update: &'a UpdateCallback,
}

impl CoordinatorContext<'_> {
    fn emit(&self, snapshot: FpsSnapshot) {
        publish_snapshot(self.state, self.on_update, snapshot);
    }

    fn probe_rtss(&self, scratch: &mut Vec<u8>) -> RtssReadResult {
        read_rtss_into(self.shm_reader, now_unix_ms(), self.tick_provider, scratch)
    }

    fn current_resource_dir(&self) -> Option<PathBuf> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .resource_dir
            .clone()
    }

    fn find_presentmon(&self) -> Option<PathBuf> {
        let resource_dir = self.current_resource_dir();
        self.launcher.find_executable(resource_dir.as_deref())
    }

    fn presentmon_available(&self) -> bool {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .snapshot
            .presentmon_available
    }

    fn run_rtss_while_available(&self) {
        // Reuse a single scratch buffer across RTSS ticks and drop it immediately
        // once RTSS goes unavailable or FPS tracking stops (zero retention).
        let mut rtss_scratch = Vec::new();
        while !self.stop_signal.is_stopped() {
            match self.probe_rtss(&mut rtss_scratch) {
                RtssReadResult::FpsData(sample) => {
                    self.emit(FpsSnapshot {
                        enabled: true,
                        status: FpsState::Running,
                        provider: FpsProviderKind::Rtss,
                        presentmon_available: self.presentmon_available(),
                        sample: Some(sample),
                    });
                }
                RtssReadResult::NoGame => {
                    self.emit(FpsSnapshot {
                        enabled: true,
                        status: FpsState::WaitingForGame,
                        provider: FpsProviderKind::Rtss,
                        presentmon_available: self.presentmon_available(),
                        sample: None,
                    });
                }
                RtssReadResult::Error(message) => {
                    self.emit(FpsSnapshot {
                        enabled: true,
                        status: FpsState::Error { message },
                        provider: FpsProviderKind::Rtss,
                        presentmon_available: self.presentmon_available(),
                        sample: None,
                    });
                }
                RtssReadResult::Unavailable => {
                    return;
                }
            }

            if self
                .stop_signal
                .wait_timeout(self.timing.rtss_poll_interval)
            {
                return;
            }
        }
    }

    fn run(&self) {
        let mut backoff_index: usize = 0;

        while !self.stop_signal.is_stopped() {
            // Always prefer RTSS shared memory whenever available (including before PresentMon respawns).
            self.run_rtss_while_available();
            if self.stop_signal.is_stopped() {
                return;
            }

            let Some(exe_path) = self.find_presentmon() else {
                self.emit(FpsSnapshot {
                    enabled: true,
                    status: FpsState::Unavailable {
                        reason: "PresentMon executable was not found. Start RTSS for non-admin FPS tracking or reinstall Caliber.".to_string(),
                    },
                    provider: FpsProviderKind::None,
                    presentmon_available: false,
                    sample: None,
                });
                return;
            };

            self.emit(FpsSnapshot {
                enabled: true,
                status: FpsState::WaitingForGame,
                provider: FpsProviderKind::Presentmon,
                presentmon_available: true,
                sample: None,
            });

            let child = match self.launcher.spawn(&exe_path) {
                Ok(child) => child,
                Err(err) => {
                    self.emit(FpsSnapshot {
                        enabled: true,
                        status: FpsState::Error {
                            message: format!("Failed to start PresentMon: {}", err.message),
                        },
                        provider: FpsProviderKind::Presentmon,
                        presentmon_available: true,
                        sample: None,
                    });

                    let delay = self.timing.backoff_delays[backoff_index];
                    backoff_index = (backoff_index + 1).min(self.timing.backoff_delays.len() - 1);
                    if self.stop_signal.wait_timeout(delay) {
                        return;
                    }
                    continue;
                }
            };

            let outcome = run_presentmon_session(
                child,
                self.etw_controller,
                self.path_reader,
                self.stop_signal,
                self.timing,
                &|snap| self.emit(snap),
            );

            match outcome {
                PresentMonSessionOutcome::Stopped => return,
                PresentMonSessionOutcome::IdlePaused => {
                    self.emit(FpsSnapshot {
                        enabled: true,
                        status: FpsState::IdlePaused {
                            idle_seconds: self.timing.reported_idle_seconds,
                        },
                        provider: FpsProviderKind::Presentmon,
                        presentmon_available: true,
                        sample: None,
                    });
                    return;
                }
                PresentMonSessionOutcome::PermissionRequired(reason) => {
                    self.emit(FpsSnapshot {
                        enabled: true,
                        status: FpsState::PermissionRequired { reason },
                        provider: FpsProviderKind::Presentmon,
                        presentmon_available: true,
                        sample: None,
                    });
                    return;
                }
                PresentMonSessionOutcome::TransientError { message, had_data } => {
                    if had_data {
                        backoff_index = 0;
                    }
                    self.emit(FpsSnapshot {
                        enabled: true,
                        status: FpsState::Error { message },
                        provider: FpsProviderKind::Presentmon,
                        presentmon_available: true,
                        sample: None,
                    });
                }
                PresentMonSessionOutcome::UnexpectedExit { had_data } => {
                    if had_data {
                        backoff_index = 0;
                    }
                    self.emit(FpsSnapshot {
                        enabled: true,
                        status: FpsState::WaitingForGame,
                        provider: FpsProviderKind::Presentmon,
                        presentmon_available: true,
                        sample: None,
                    });
                }
            }

            let delay = self.timing.backoff_delays[backoff_index];
            backoff_index = (backoff_index + 1).min(self.timing.backoff_delays.len() - 1);
            if self.stop_signal.wait_timeout(delay) {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::{self, Read};
    use std::path::Path;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex, mpsc};
    use std::time::{Duration, Instant};

    use super::*;
    use crate::core::platform::monitor::SharedMemoryError;
    use crate::modules::monitor::fps::presentmon::{
        ManagedPresentMonChild, PRESENTMON_SESSION_NAME,
    };
    use crate::modules::monitor::fps::rtss::RTSS_VALID_SIGNATURE;

    struct SwitchableRtssReader {
        data: Mutex<Result<Vec<u8>, SharedMemoryError>>,
    }

    impl SwitchableRtssReader {
        fn new(initial: Result<Vec<u8>, SharedMemoryError>) -> Self {
            Self {
                data: Mutex::new(initial),
            }
        }

        fn set(&self, next: Result<Vec<u8>, SharedMemoryError>) {
            *self.data.lock().unwrap() = next;
        }
    }

    impl SharedMemoryReader for SwitchableRtssReader {
        fn read_bounded(
            &self,
            _name: &str,
            header_len: usize,
            compute_len: &dyn Fn(&[u8]) -> Result<usize, SharedMemoryError>,
        ) -> Result<Vec<u8>, SharedMemoryError> {
            let guard = self.data.lock().unwrap();
            let bytes = guard.as_ref().map_err(Clone::clone)?;
            if bytes.len() < header_len {
                return Err(SharedMemoryError::InvalidLayout("short header".to_string()));
            }
            let req = compute_len(&bytes[..header_len])?;
            if bytes.len() < req {
                return Err(SharedMemoryError::InvalidLayout("truncated".to_string()));
            }
            Ok(bytes[..req].to_vec())
        }
    }

    type StopSessionCallback = Arc<dyn Fn(&str) + Send + Sync>;

    struct RecordingEtwController {
        stopped_sessions: Mutex<Vec<String>>,
        on_stop: Option<StopSessionCallback>,
    }

    impl RecordingEtwController {
        fn new(on_stop: Option<StopSessionCallback>) -> Self {
            Self {
                stopped_sessions: Mutex::new(Vec::new()),
                on_stop,
            }
        }

        fn recorded(&self) -> Vec<String> {
            self.stopped_sessions.lock().unwrap().clone()
        }
    }

    impl EtwSessionController for RecordingEtwController {
        fn stop_session(&self, session_name: &str) -> Result<(), AppError> {
            self.stopped_sessions
                .lock()
                .unwrap()
                .push(session_name.to_string());
            if let Some(cb) = &self.on_stop {
                cb(session_name);
            }
            Ok(())
        }
    }

    struct ChannelPipeReader {
        rx: mpsc::Receiver<Vec<u8>>,
        buf: Vec<u8>,
        pos: usize,
    }

    impl Read for ChannelPipeReader {
        fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
            while self.pos >= self.buf.len() {
                match self.rx.recv() {
                    Ok(chunk) => {
                        self.buf = chunk;
                        self.pos = 0;
                    }
                    Err(_) => return Ok(0),
                }
            }
            let avail = &self.buf[self.pos..];
            let n = avail.len().min(out.len());
            out[..n].copy_from_slice(&avail[..n]);
            self.pos += n;
            Ok(n)
        }
    }

    struct MockPresentMonChild {
        stdout: Option<Box<dyn Read + Send>>,
        stderr: Option<Box<dyn Read + Send>>,
        stdout_tx: Mutex<Option<mpsc::Sender<Vec<u8>>>>,
        stderr_tx: Mutex<Option<mpsc::Sender<Vec<u8>>>>,
        exited: Arc<AtomicBool>,
    }

    impl ManagedPresentMonChild for MockPresentMonChild {
        fn take_stdout(&mut self) -> Option<Box<dyn Read + Send>> {
            self.stdout.take()
        }

        fn take_stderr(&mut self) -> Option<Box<dyn Read + Send>> {
            self.stderr.take()
        }

        fn try_wait(&mut self) -> io::Result<Option<i32>> {
            if self.exited.load(Ordering::SeqCst) {
                Ok(Some(0))
            } else {
                Ok(None)
            }
        }

        fn terminate_and_wait(&mut self) {
            self.exited.store(true, Ordering::SeqCst);
            self.stdout_tx.lock().unwrap().take();
            self.stderr_tx.lock().unwrap().take();
        }

        fn drop_job_and_reap(&mut self) {
            self.exited.store(true, Ordering::SeqCst);
            self.stdout_tx.lock().unwrap().take();
            self.stderr_tx.lock().unwrap().take();
        }
    }

    struct MockLauncher {
        available: bool,
        initial_stdout_lines: Vec<String>,
        initial_stderr_lines: Vec<String>,
        close_pipes_immediately: bool,
        exit_flag: Arc<AtomicBool>,
        spawn_count: Arc<AtomicUsize>,
    }

    impl MockLauncher {
        fn with_stdout(lines: Vec<String>, exit_flag: Arc<AtomicBool>) -> Self {
            Self {
                available: true,
                initial_stdout_lines: lines,
                initial_stderr_lines: Vec::new(),
                close_pipes_immediately: false,
                exit_flag,
                spawn_count: Arc::new(AtomicUsize::new(0)),
            }
        }
    }

    impl PresentMonLauncher for MockLauncher {
        fn find_executable(&self, _resource_dir: Option<&Path>) -> Option<PathBuf> {
            self.available
                .then(|| PathBuf::from(r"C:\Mock\PresentMon-2.4.1-x64.exe"))
        }

        fn spawn(&self, _exe_path: &Path) -> Result<Box<dyn ManagedPresentMonChild>, AppError> {
            self.spawn_count.fetch_add(1, Ordering::SeqCst);
            let (out_tx, out_rx) = mpsc::channel();
            let (err_tx, err_rx) = mpsc::channel();
            for line in &self.initial_stdout_lines {
                let mut bytes = line.as_bytes().to_vec();
                bytes.push(b'\n');
                let _ = out_tx.send(bytes);
            }
            for line in &self.initial_stderr_lines {
                let mut bytes = line.as_bytes().to_vec();
                bytes.push(b'\n');
                let _ = err_tx.send(bytes);
            }
            self.exit_flag
                .store(self.close_pipes_immediately, Ordering::SeqCst);
            let stored_out = if self.close_pipes_immediately {
                drop(out_tx);
                None
            } else {
                Some(out_tx)
            };
            let stored_err = if self.close_pipes_immediately {
                drop(err_tx);
                None
            } else {
                Some(err_tx)
            };
            Ok(Box::new(MockPresentMonChild {
                stdout: Some(Box::new(ChannelPipeReader {
                    rx: out_rx,
                    buf: Vec::new(),
                    pos: 0,
                })),
                stderr: Some(Box::new(ChannelPipeReader {
                    rx: err_rx,
                    buf: Vec::new(),
                    pos: 0,
                })),
                stdout_tx: Mutex::new(stored_out),
                stderr_tx: Mutex::new(stored_err),
                exited: Arc::clone(&self.exit_flag),
            }))
        }
    }

    fn build_valid_rtss_mapping(pid: u32, name: &str, tick: u32) -> Vec<u8> {
        let entry_size = 10_240usize;
        let array_offset = 512usize;
        let mut memory = vec![0u8; array_offset + entry_size];
        memory[0..4].copy_from_slice(&RTSS_VALID_SIGNATURE.to_le_bytes());
        memory[4..8].copy_from_slice(&0x0002_0010u32.to_le_bytes());
        memory[8..12].copy_from_slice(&(entry_size as u32).to_le_bytes());
        memory[12..16].copy_from_slice(&(array_offset as u32).to_le_bytes());
        memory[16..20].copy_from_slice(&1u32.to_le_bytes());
        memory[68..72].copy_from_slice(&pid.to_le_bytes());
        memory[array_offset..array_offset + 4].copy_from_slice(&pid.to_le_bytes());
        memory[array_offset + 4..array_offset + 4 + name.len()].copy_from_slice(name.as_bytes());
        memory[array_offset + 268..array_offset + 272]
            .copy_from_slice(&(tick.wrapping_sub(1000)).to_le_bytes());
        memory[array_offset + 272..array_offset + 276].copy_from_slice(&tick.to_le_bytes());
        memory[array_offset + 276..array_offset + 280].copy_from_slice(&120u32.to_le_bytes());
        memory[array_offset + 280..array_offset + 284].copy_from_slice(&8333u32.to_le_bytes());
        memory[array_offset + 5024..array_offset + 5028].copy_from_slice(&1200u32.to_le_bytes());
        memory
    }

    fn fast_timing(idle_timeout: Duration) -> FpsTimingConfig {
        FpsTimingConfig {
            rtss_poll_interval: Duration::from_millis(20),
            presentmon_flush_interval: Duration::from_millis(40),
            no_game_revert_timeout: Duration::from_millis(80),
            no_game_idle_timeout: idle_timeout,
            reported_idle_seconds: 120,
            pipe_poll_interval: Duration::from_millis(15),
            backoff_delays: [
                Duration::from_millis(20),
                Duration::from_millis(40),
                Duration::from_millis(80),
                Duration::from_millis(120),
            ],
        }
    }

    fn wait_for_snapshot(
        rx: &mpsc::Receiver<FpsSnapshot>,
        timeout: Duration,
        predicate: impl Fn(&FpsSnapshot) -> bool,
    ) -> Option<FpsSnapshot> {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            let rem = deadline.saturating_duration_since(Instant::now());
            match rx.recv_timeout(rem.min(Duration::from_millis(50))) {
                Ok(snap) if predicate(&snap) => return Some(snap),
                Ok(_) => continue,
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(mpsc::RecvTimeoutError::Disconnected) => return None,
            }
        }
        None
    }

    #[test]
    fn prefers_rtss_over_presentmon_and_falls_back_when_rtss_disappears() {
        let tick = 50_000u32;
        let shm = Arc::new(SwitchableRtssReader::new(Ok(build_valid_rtss_mapping(
            4242,
            "rtss_game.exe",
            tick,
        ))));
        let etw = Arc::new(RecordingEtwController::new(None));
        let exit_flag = Arc::new(AtomicBool::new(false));
        let launcher = Arc::new(MockLauncher::with_stdout(
            vec![
                "Application,ProcessID,msBetweenPresents".to_string(),
                "pm_game.exe,9001,10.0".to_string(),
                "pm_game.exe,9001,10.0".to_string(),
            ],
            exit_flag,
        ));

        let engine = FpsEngine::with_dependencies(
            Arc::clone(&shm) as Arc<dyn SharedMemoryReader>,
            Arc::clone(&etw) as Arc<dyn EtwSessionController>,
            launcher,
            Arc::new(move || tick),
            fast_timing(Duration::from_secs(30)),
        );

        let (tx, rx) = mpsc::channel();
        engine
            .start(Arc::new(move |snap| {
                let _ = tx.send(snap);
            }))
            .expect("engine start");

        let rtss_snap = wait_for_snapshot(&rx, Duration::from_secs(2), |s| {
            s.provider == FpsProviderKind::Rtss && s.status == FpsState::Running
        })
        .expect("should report RTSS Running first");
        assert_eq!(
            rtss_snap.sample.as_ref().map(|s| s.process_name.as_str()),
            Some("rtss_game.exe")
        );

        // Now RTSS disappears -> engine must fall back cleanly to PresentMon.
        shm.set(Err(SharedMemoryError::NotFound));

        let pm_snap = wait_for_snapshot(&rx, Duration::from_secs(2), |s| {
            s.provider == FpsProviderKind::Presentmon && s.status == FpsState::Running
        })
        .expect("should fall back to PresentMon Running");
        assert_eq!(
            pm_snap.sample.as_ref().map(|s| s.process_name.as_str()),
            Some("pm_game.exe")
        );

        engine.stop();
        assert!(!engine.is_running());
    }

    #[test]
    fn graceful_stop_invokes_etw_stop_session_for_caliber_fps() {
        // Case 1: Explicit StopSignal invokes etw.stop_session("CaliberFPS")
        let shm = Arc::new(SwitchableRtssReader::new(Err(SharedMemoryError::NotFound)));
        let exit_flag = Arc::new(AtomicBool::new(false));
        let exit_flag_for_etw = Arc::clone(&exit_flag);
        let etw = Arc::new(RecordingEtwController::new(Some(Arc::new(move |_| {
            exit_flag_for_etw.store(true, Ordering::SeqCst);
        }))));
        let launcher = Arc::new(MockLauncher::with_stdout(
            vec!["Application,ProcessID,msBetweenPresents".to_string()],
            Arc::clone(&exit_flag),
        ));

        let engine = FpsEngine::with_dependencies(
            Arc::clone(&shm) as Arc<dyn SharedMemoryReader>,
            Arc::clone(&etw) as Arc<dyn EtwSessionController>,
            launcher,
            Arc::new(|| 1000),
            fast_timing(Duration::from_secs(30)),
        );

        let (tx, rx) = mpsc::channel();
        engine
            .start(Arc::new(move |snap| {
                let _ = tx.send(snap);
            }))
            .expect("start engine");

        wait_for_snapshot(&rx, Duration::from_secs(2), |s| {
            s.provider == FpsProviderKind::Presentmon && s.status == FpsState::WaitingForGame
        })
        .expect("PresentMon waiting for game");

        engine.stop();
        assert!(
            etw.recorded().iter().any(|s| s == PRESENTMON_SESSION_NAME),
            "expected stop_session({PRESENTMON_SESSION_NAME}) on explicit stop, got {:?}",
            etw.recorded()
        );

        // Case 2: 120s idle pause transition (accelerated in test via timing config) with ZERO CSV rows
        let exit_flag2 = Arc::new(AtomicBool::new(false));
        let exit_flag2_for_etw = Arc::clone(&exit_flag2);
        let etw2 = Arc::new(RecordingEtwController::new(Some(Arc::new(move |_| {
            exit_flag2_for_etw.store(true, Ordering::SeqCst);
        }))));
        let launcher2 = Arc::new(MockLauncher::with_stdout(
            Vec::new(), // Zero CSV rows arrive!
            Arc::clone(&exit_flag2),
        ));

        let engine2 = FpsEngine::with_dependencies(
            Arc::clone(&shm) as Arc<dyn SharedMemoryReader>,
            Arc::clone(&etw2) as Arc<dyn EtwSessionController>,
            launcher2,
            Arc::new(|| 1000),
            fast_timing(Duration::from_millis(120)),
        );

        let (tx2, rx2) = mpsc::channel();
        engine2
            .start(Arc::new(move |snap| {
                let _ = tx2.send(snap);
            }))
            .expect("start engine2");

        let idle_snap = wait_for_snapshot(&rx2, Duration::from_secs(2), |s| {
            s.status == FpsState::IdlePaused { idle_seconds: 120 }
        })
        .expect("expected IdlePaused { idle_seconds: 120 } even with zero CSV rows");
        assert!(idle_snap.enabled);
        assert_eq!(idle_snap.sample, None);
        assert!(
            etw2.recorded().iter().any(|s| s == PRESENTMON_SESSION_NAME),
            "expected stop_session({PRESENTMON_SESSION_NAME}) on idle pause, got {:?}",
            etw2.recorded()
        );

        engine2.stop();
    }

    #[test]
    fn resume_from_idle_pause_rechecks_rtss_first_and_permission_required_stops_permanently() {
        let tick = 20_000u32;
        let shm = Arc::new(SwitchableRtssReader::new(Err(SharedMemoryError::NotFound)));
        let exit_flag = Arc::new(AtomicBool::new(false));
        let etw = Arc::new(RecordingEtwController::new(None));
        let spawn_count = Arc::new(AtomicUsize::new(0));
        let launcher = Arc::new(MockLauncher {
            available: true,
            initial_stdout_lines: Vec::new(),
            initial_stderr_lines: vec!["error: access denied starting trace session".to_string()],
            close_pipes_immediately: true,
            exit_flag: Arc::clone(&exit_flag),
            spawn_count: Arc::clone(&spawn_count),
        });

        let engine = FpsEngine::with_dependencies(
            Arc::clone(&shm) as Arc<dyn SharedMemoryReader>,
            Arc::clone(&etw) as Arc<dyn EtwSessionController>,
            launcher,
            Arc::new(move || tick),
            fast_timing(Duration::from_secs(30)),
        );

        let (tx, rx) = mpsc::channel();
        engine
            .start(Arc::new(move |snap| {
                let _ = tx.send(snap);
            }))
            .expect("start engine");

        let perm_snap = wait_for_snapshot(&rx, Duration::from_secs(2), |s| {
            matches!(s.status, FpsState::PermissionRequired { .. })
        })
        .expect("must stop on PermissionRequired");
        assert!(perm_snap.enabled);

        // Give a short window to verify it stays stopped permanently (no respawn loop).
        std::thread::sleep(Duration::from_millis(80));
        assert_eq!(spawn_count.load(Ordering::SeqCst), 1);

        // Now RTSS comes online and user calls resume() -> must pick up RTSS without spawning PresentMon again.
        shm.set(Ok(build_valid_rtss_mapping(7777, "resumed.exe", tick)));
        let _ = engine.resume().expect("resume engine");

        let rtss_snap = wait_for_snapshot(&rx, Duration::from_secs(2), |s| {
            s.provider == FpsProviderKind::Rtss && s.status == FpsState::Running
        })
        .expect("resume must recheck RTSS first");
        assert_eq!(
            rtss_snap.sample.as_ref().map(|s| s.process_name.as_str()),
            Some("resumed.exe")
        );
        assert_eq!(spawn_count.load(Ordering::SeqCst), 1);

        engine.stop();
        assert_eq!(engine.snapshot().status, FpsState::Disabled);
        assert!(!engine.is_running());
    }

    #[test]
    fn on_update_callback_can_reentrantly_read_snapshot_without_deadlocking() {
        let tick = 40_000u32;
        let shm = Arc::new(SwitchableRtssReader::new(Ok(build_valid_rtss_mapping(
            3131,
            "reentrant.exe",
            tick,
        ))));
        let etw = Arc::new(RecordingEtwController::new(None));
        let exit_flag = Arc::new(AtomicBool::new(false));
        let launcher = Arc::new(MockLauncher::with_stdout(Vec::new(), exit_flag));

        let engine = Arc::new(FpsEngine::with_dependencies(
            shm,
            etw,
            launcher,
            Arc::new(move || tick),
            fast_timing(Duration::from_secs(30)),
        ));

        let (tx, rx) = mpsc::channel();
        let engine_ref = Arc::clone(&engine);
        engine
            .start(Arc::new(move |snap| {
                // Must never deadlock when querying engine.snapshot() inside on_update.
                let queried = engine_ref.snapshot();
                assert_eq!(queried.enabled, snap.enabled);
                let _ = tx.send(snap);
            }))
            .expect("start engine");

        let running = wait_for_snapshot(&rx, Duration::from_secs(2), |s| {
            s.provider == FpsProviderKind::Rtss && s.status == FpsState::Running
        })
        .expect("RTSS running snapshot");
        assert_eq!(
            running.sample.as_ref().map(|s| s.process_name.as_str()),
            Some("reentrant.exe")
        );

        engine.stop();
        let disabled = wait_for_snapshot(&rx, Duration::from_secs(2), |s| {
            s.status == FpsState::Disabled
        })
        .expect("Disabled snapshot emitted on stop");
        assert!(!disabled.enabled);
    }

    struct ResourceDirRequiredLauncher {
        expected_dir: PathBuf,
        initial_stdout_lines: Vec<String>,
        exit_flag: Arc<AtomicBool>,
        spawn_count: Arc<AtomicUsize>,
    }

    impl PresentMonLauncher for ResourceDirRequiredLauncher {
        fn find_executable(&self, resource_dir: Option<&Path>) -> Option<PathBuf> {
            resource_dir
                .filter(|dir| *dir == self.expected_dir.as_path())
                .map(|dir| {
                    dir.join("vendor")
                        .join("presentmon")
                        .join("PresentMon-2.4.1-x64.exe")
                })
        }

        fn spawn(&self, _exe_path: &Path) -> Result<Box<dyn ManagedPresentMonChild>, AppError> {
            self.spawn_count.fetch_add(1, Ordering::SeqCst);
            let (out_tx, out_rx) = mpsc::channel();
            let (err_tx, err_rx) = mpsc::channel();
            for line in &self.initial_stdout_lines {
                let mut bytes = line.as_bytes().to_vec();
                bytes.push(b'\n');
                let _ = out_tx.send(bytes);
            }
            self.exit_flag.store(false, Ordering::SeqCst);
            Ok(Box::new(MockPresentMonChild {
                stdout: Some(Box::new(ChannelPipeReader {
                    rx: out_rx,
                    buf: Vec::new(),
                    pos: 0,
                })),
                stderr: Some(Box::new(ChannelPipeReader {
                    rx: err_rx,
                    buf: Vec::new(),
                    pos: 0,
                })),
                stdout_tx: Mutex::new(Some(out_tx)),
                stderr_tx: Mutex::new(Some(err_tx)),
                exited: Arc::clone(&self.exit_flag),
            }))
        }
    }

    #[test]
    fn set_resource_dir_recovers_unavailable_worker_and_updates_running_rtss_worker() {
        let expected_dir = PathBuf::from(r"C:\Program Files\Caliber\resources");
        let csv_lines = vec![
            "Application,ProcessID,MsBetweenPresents".to_string(),
            "packaged_game.exe,5150,8.0".to_string(),
            "packaged_game.exe,5150,8.0".to_string(),
        ];

        // Part A: worker starts with resource_dir == None (packaged startup before .setup()),
        // transitions to Unavailable, then recovers cleanly once set_resource_dir(Some(...)) runs.
        let shm_absent = Arc::new(SwitchableRtssReader::new(Err(SharedMemoryError::NotFound)));
        let etw = Arc::new(RecordingEtwController::new(None));
        let exit_flag = Arc::new(AtomicBool::new(false));
        let spawn_count = Arc::new(AtomicUsize::new(0));
        let launcher = Arc::new(ResourceDirRequiredLauncher {
            expected_dir: expected_dir.clone(),
            initial_stdout_lines: csv_lines.clone(),
            exit_flag,
            spawn_count: Arc::clone(&spawn_count),
        });

        let engine = FpsEngine::with_dependencies(
            shm_absent,
            etw,
            launcher,
            Arc::new(|| 1_000),
            fast_timing(Duration::from_secs(30)),
        );

        let (tx, rx) = mpsc::channel();
        engine
            .start(Arc::new(move |snap| {
                let _ = tx.send(snap);
            }))
            .expect("start engine");

        let unavailable = wait_for_snapshot(&rx, Duration::from_secs(2), |s| {
            matches!(s.status, FpsState::Unavailable { .. })
        })
        .expect("worker should initially enter Unavailable before resource_dir is set");
        assert!(!unavailable.presentmon_available);
        assert_eq!(spawn_count.load(Ordering::SeqCst), 0);

        engine.set_resource_dir(Some(expected_dir.clone()));

        let recovered = wait_for_snapshot(&rx, Duration::from_secs(3), |s| {
            s.provider == FpsProviderKind::Presentmon && s.status == FpsState::Running
        })
        .expect("set_resource_dir must recover worker out of Unavailable into PresentMon Running");
        assert!(recovered.presentmon_available);
        assert_eq!(
            recovered.sample.as_ref().map(|s| s.process_name.as_str()),
            Some("packaged_game.exe")
        );
        assert!(spawn_count.load(Ordering::SeqCst) >= 1);
        engine.stop();

        // Part B: RTSS is running at boot when set_resource_dir arrives, then RTSS exits later;
        // the live worker reads the updated resource_dir dynamically and falls back to PresentMon.
        let tick = 55_000u32;
        let shm_switch = Arc::new(SwitchableRtssReader::new(Ok(build_valid_rtss_mapping(
            4040,
            "rtss_game.exe",
            tick,
        ))));
        let etw_b = Arc::new(RecordingEtwController::new(None));
        let exit_flag_b = Arc::new(AtomicBool::new(false));
        let spawn_count_b = Arc::new(AtomicUsize::new(0));
        let launcher_b = Arc::new(ResourceDirRequiredLauncher {
            expected_dir: expected_dir.clone(),
            initial_stdout_lines: csv_lines,
            exit_flag: exit_flag_b,
            spawn_count: Arc::clone(&spawn_count_b),
        });

        let engine_b = FpsEngine::with_dependencies(
            Arc::clone(&shm_switch) as Arc<dyn SharedMemoryReader>,
            etw_b,
            launcher_b,
            Arc::new(move || tick),
            fast_timing(Duration::from_secs(30)),
        );

        let (tx_b, rx_b) = mpsc::channel();
        engine_b
            .start(Arc::new(move |snap| {
                let _ = tx_b.send(snap);
            }))
            .expect("start engine_b");

        wait_for_snapshot(&rx_b, Duration::from_secs(2), |s| {
            s.provider == FpsProviderKind::Rtss && s.status == FpsState::Running
        })
        .expect("RTSS should initially run");

        engine_b.set_resource_dir(Some(expected_dir));
        assert!(engine_b.snapshot().presentmon_available);

        // Now RTSS disappears; live worker should dynamically find PresentMon via updated resource_dir.
        shm_switch.set(Err(SharedMemoryError::NotFound));
        let fallback = wait_for_snapshot(&rx_b, Duration::from_secs(3), |s| {
            s.provider == FpsProviderKind::Presentmon && s.status == FpsState::Running
        })
        .expect("live worker must see updated resource_dir when falling back from RTSS");
        assert!(fallback.presentmon_available);
        assert_eq!(spawn_count_b.load(Ordering::SeqCst), 1);
        engine_b.stop();
    }

    #[test]
    fn set_resource_dir_does_not_respawn_when_waiting_for_game_and_already_available() {
        let shm_absent = Arc::new(SwitchableRtssReader::new(Err(SharedMemoryError::NotFound)));
        let etw = Arc::new(RecordingEtwController::new(None));
        let exit_flag = Arc::new(AtomicBool::new(false));
        let spawn_count = Arc::new(AtomicUsize::new(0));
        let launcher = Arc::new(AlwaysAvailableWaitingLauncher {
            exit_flag,
            spawn_count: Arc::clone(&spawn_count),
        });

        let engine = FpsEngine::with_dependencies(
            shm_absent,
            etw,
            launcher,
            Arc::new(|| 1_000),
            fast_timing(Duration::from_secs(30)),
        );
        assert!(engine.snapshot().presentmon_available);

        let (tx, _rx) = mpsc::channel();
        engine
            .start(Arc::new(move |snap| {
                let _ = tx.send(snap);
            }))
            .expect("start fps engine");

        // Wait until the initial PresentMon child has spawned while still WaitingForGame.
        let deadline = Instant::now() + Duration::from_secs(2);
        while spawn_count.load(Ordering::SeqCst) == 0 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(spawn_count.load(Ordering::SeqCst), 1);
        assert_eq!(engine.snapshot().status, FpsState::WaitingForGame);

        // Calling set_resource_dir during Tauri .setup() must NOT kill and respawn PresentMon.
        engine.set_resource_dir(Some(PathBuf::from(r"C:\Program Files\Caliber\resources")));
        std::thread::sleep(Duration::from_millis(40));
        assert_eq!(spawn_count.load(Ordering::SeqCst), 1);
        assert_eq!(engine.snapshot().status, FpsState::WaitingForGame);
        engine.stop();
    }

    #[test]
    fn rtss_polling_uses_cached_presentmon_available_without_probing_filesystem() {
        let tick = 50_000u32;
        let shm = Arc::new(SwitchableRtssReader::new(Ok(build_valid_rtss_mapping(
            4242,
            "rtss_game.exe",
            tick,
        ))));
        let etw = Arc::new(RecordingEtwController::new(None));
        let find_calls = Arc::new(AtomicUsize::new(0));
        let launcher = Arc::new(CountingFindLauncher {
            available: true,
            find_calls: Arc::clone(&find_calls),
        });

        let engine = FpsEngine::with_dependencies(
            Arc::clone(&shm) as Arc<dyn SharedMemoryReader>,
            Arc::clone(&etw) as Arc<dyn EtwSessionController>,
            launcher,
            Arc::new(move || tick),
            fast_timing(Duration::from_secs(30)),
        );
        // Constructor probes once.
        assert_eq!(find_calls.load(Ordering::SeqCst), 1);

        let (tx, rx) = mpsc::channel();
        engine
            .start(Arc::new(move |snap| {
                let _ = tx.send(snap);
            }))
            .expect("engine start");

        let rtss_snap = wait_for_snapshot(&rx, Duration::from_secs(2), |s| {
            s.provider == FpsProviderKind::Rtss && s.status == FpsState::Running
        })
        .expect("expected active RTSS snapshot");
        assert!(rtss_snap.presentmon_available);

        // `start()` probed once (total = 2); subsequent RTSS ticks must NOT re-probe filesystem.
        let calls_after_start = find_calls.load(Ordering::SeqCst);
        assert_eq!(calls_after_start, 2);

        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(
            find_calls.load(Ordering::SeqCst),
            calls_after_start,
            "RTSS polling loop must reuse cached presentmon_available without probing filesystem"
        );

        engine.stop();
    }

    struct CountingFindLauncher {
        available: bool,
        find_calls: Arc<AtomicUsize>,
    }

    impl PresentMonLauncher for CountingFindLauncher {
        fn find_executable(&self, _resource_dir: Option<&Path>) -> Option<PathBuf> {
            self.find_calls.fetch_add(1, Ordering::SeqCst);
            self.available
                .then(|| PathBuf::from(r"C:\Mock\PresentMon-2.4.1-x64.exe"))
        }

        fn spawn(&self, _exe_path: &Path) -> Result<Box<dyn ManagedPresentMonChild>, AppError> {
            Err(AppError::unavailable(
                "PresentMon spawn not expected while RTSS is active",
            ))
        }
    }

    struct AlwaysAvailableWaitingLauncher {
        exit_flag: Arc<AtomicBool>,
        spawn_count: Arc<AtomicUsize>,
    }

    impl PresentMonLauncher for AlwaysAvailableWaitingLauncher {
        fn find_executable(&self, _resource_dir: Option<&Path>) -> Option<PathBuf> {
            Some(PathBuf::from("PresentMon-2.4.1-x64.exe"))
        }

        fn spawn(&self, _exe_path: &Path) -> Result<Box<dyn ManagedPresentMonChild>, AppError> {
            self.spawn_count.fetch_add(1, Ordering::SeqCst);
            let (out_tx, out_rx) = mpsc::channel();
            let (err_tx, err_rx) = mpsc::channel();
            let _ = out_tx.send(b"Application,ProcessID,MsBetweenPresents\n".to_vec());
            self.exit_flag.store(false, Ordering::SeqCst);
            Ok(Box::new(MockPresentMonChild {
                stdout: Some(Box::new(ChannelPipeReader {
                    rx: out_rx,
                    buf: Vec::new(),
                    pos: 0,
                })),
                stderr: Some(Box::new(ChannelPipeReader {
                    rx: err_rx,
                    buf: Vec::new(),
                    pos: 0,
                })),
                stdout_tx: Mutex::new(Some(out_tx)),
                stderr_tx: Mutex::new(Some(err_tx)),
                exited: Arc::clone(&self.exit_flag),
            }))
        }
    }
}
