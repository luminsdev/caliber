//! Transactional Session Modes engine (`focus`, `game`, `battery`, `present`, `off`).
//!
//! Coordinates cross-module profile transitions atomically under `AppRuntime::session_lock`,
//! persists rollback metadata to `%APPDATA%\Caliber\active-session.json` via `core::atomic_io`,
//! preserves user manual overrides synchronously, and reuses `AppRuntime::execute_undo_action`
//! as the sole rollback primitive.

use std::collections::{HashMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use specta::Type;

use crate::core::atomic_io::{atomic_write_json, ensure_path_not_reparse};
use crate::core::audit::{AuditEntry, AuditOutcome, PinnedProcessTarget, UndoAction};
use crate::core::config::{AppConfig, normalize_tame_app_key};
use crate::core::error::{AppError, ErrorCode};
use crate::core::event_bus::CoreEvent;
use crate::core::platform::power::normalize_guid;
use crate::modules::power::PowerModule;
use crate::modules::power::types::{KeepAwakeMode, KeepAwakeState, PowerPlanKind};
use crate::modules::processes::ProcessesModule;
use crate::runtime::state::AppRuntime;

pub const ACTIVE_SESSION_SCHEMA_VERSION: u32 = 1;

static CORRUPT_SESSION_BACKUP_SEQ: AtomicU64 = AtomicU64::new(1);
const MAX_CORRUPT_BACKUP_ATTEMPTS: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum SessionModeId {
    Focus,
    Game,
    Battery,
    Present,
}

impl SessionModeId {
    pub fn display_name(self) -> &'static str {
        match self {
            Self::Focus => "Focus",
            Self::Game => "Game",
            Self::Battery => "Battery",
            Self::Present => "Presentation",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum SessionStatus {
    Idle,
    Active,
    Recovered,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum SessionKnobKind {
    PowerPlan,
    KeepAwake,
    FpsTracking,
    TameApps,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum SessionKnobStatus {
    Applied,
    AlreadyInTarget,
    Overridden,
    Skipped,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SessionKnobRecord {
    pub id: String,
    pub kind: SessionKnobKind,
    pub label: String,
    pub target_summary: String,
    pub status: SessionKnobStatus,
    pub detail: Option<String>,
    pub undo_action: Option<UndoAction>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SessionState {
    pub status: SessionStatus,
    pub mode: Option<SessionModeId>,
    pub started_at: Option<String>,
    pub knobs: Vec<SessionKnobRecord>,
    pub notice: Option<String>,
}

impl SessionState {
    pub fn idle() -> Self {
        Self {
            status: SessionStatus::Idle,
            mode: None,
            started_at: None,
            knobs: Vec::new(),
            notice: None,
        }
    }

    fn idle_with_notice(notice: String) -> Self {
        Self {
            notice: Some(notice),
            ..Self::idle()
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SessionTransitionResult {
    pub session: SessionState,
    pub summary: String,
    pub restored_count: u32,
    pub preserved_override_count: u32,
    pub skipped_count: u32,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PersistedActiveSession {
    schema_version: u32,
    mode: SessionModeId,
    started_at: String,
    knobs: Vec<SessionKnobRecord>,
}

#[derive(Debug, Clone, Copy)]
struct ModePreset {
    power_plan_order: Option<&'static [PowerPlanKind]>,
    keep_awake_on: bool,
    fps_enabled: bool,
}

const FOCUS_PLANS: &[PowerPlanKind] = &[
    PowerPlanKind::HighPerformance,
    PowerPlanKind::UltimatePerformance,
];
const GAME_PLANS: &[PowerPlanKind] = &[
    PowerPlanKind::UltimatePerformance,
    PowerPlanKind::HighPerformance,
];
const BATTERY_PLANS: &[PowerPlanKind] = &[PowerPlanKind::PowerSaver, PowerPlanKind::Balanced];

fn preset_for(mode: SessionModeId) -> ModePreset {
    match mode {
        SessionModeId::Focus => ModePreset {
            power_plan_order: Some(FOCUS_PLANS),
            keep_awake_on: true,
            fps_enabled: false,
        },
        SessionModeId::Game => ModePreset {
            power_plan_order: Some(GAME_PLANS),
            keep_awake_on: true,
            fps_enabled: true,
        },
        SessionModeId::Battery => ModePreset {
            power_plan_order: Some(BATTERY_PLANS),
            keep_awake_on: false,
            fps_enabled: false,
        },
        SessionModeId::Present => ModePreset {
            power_plan_order: None,
            keep_awake_on: true,
            fps_enabled: false,
        },
    }
}

fn tame_apps_for(config: &AppConfig, mode: SessionModeId) -> &[String] {
    match mode {
        SessionModeId::Focus => &config.sessions.focus.tame_apps,
        SessionModeId::Game => &config.sessions.game.tame_apps,
        SessionModeId::Battery => &config.sessions.battery.tame_apps,
        SessionModeId::Present => &config.sessions.present.tame_apps,
    }
}

fn tame_knob_id(app_name: &str) -> String {
    let key =
        normalize_tame_app_key(app_name).unwrap_or_else(|| app_name.trim().to_ascii_lowercase());
    format!("tame:{key}")
}

fn guids_match(left: &str, right: &str) -> bool {
    match (normalize_guid(left), normalize_guid(right)) {
        (Ok(a), Ok(b)) => a == b,
        _ => left.trim().eq_ignore_ascii_case(right.trim()),
    }
}

fn has_restorable_knobs(knobs: &[SessionKnobRecord]) -> bool {
    knobs
        .iter()
        .any(|k| k.status != SessionKnobStatus::Overridden && k.undo_action.is_some())
}

fn capture_active_keep_awake_baseline(state: &KeepAwakeState) -> Option<(Option<u32>, bool)> {
    if !state.active {
        return None;
    }
    match state.mode {
        KeepAwakeMode::Off => None,
        KeepAwakeMode::Indefinite => Some((None, state.keep_display_on)),
        KeepAwakeMode::Timed => {
            let expires_raw = state.expires_at.as_deref()?;
            let expires_at = expires_raw.parse::<Timestamp>().ok()?;
            let rem_secs = expires_at.duration_since(Timestamp::now()).as_secs();
            if rem_secs < 60 {
                return None;
            }
            let whole_mins_i64 = (rem_secs + 59) / 60;
            let whole_mins = u32::try_from(whole_mins_i64).unwrap_or(24 * 60);
            let max_mins = state.duration_minutes.unwrap_or(24 * 60).max(1);
            Some((Some(whole_mins.clamp(1, max_mins)), state.keep_display_on))
        }
    }
}

fn persist_active_session(path: &Path, payload: &PersistedActiveSession) -> Result<(), AppError> {
    ensure_path_not_reparse(path, true, ErrorCode::ConfigIo)?;
    atomic_write_json(path, payload, ErrorCode::ConfigIo)
}

fn remove_active_session_file(path: &Path) -> Result<(), AppError> {
    ensure_path_not_reparse(path, true, ErrorCode::ConfigIo)?;
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(AppError::internal(
            ErrorCode::ConfigIo,
            "Failed to remove active-session.json",
        )
        .with_detail(err.to_string())),
    }
}

fn write_corrupt_session_backup(
    session_path: &Path,
    raw_bytes: &[u8],
) -> Result<PathBuf, AppError> {
    let dt = jiff::tz::TimeZone::UTC.to_datetime(Timestamp::now());
    let stamp = format!(
        "{:04}{:02}{:02}T{:02}{:02}{:02}{:03}Z",
        dt.year(),
        dt.month(),
        dt.day(),
        dt.hour(),
        dt.minute(),
        dt.second(),
        dt.millisecond(),
    );

    for _ in 0..MAX_CORRUPT_BACKUP_ATTEMPTS {
        let seq = CORRUPT_SESSION_BACKUP_SEQ.fetch_add(1, Ordering::Relaxed);
        let backup_name = format!("active-session.json.corrupt.{stamp}-{seq}");
        let backup_path = session_path.with_file_name(backup_name);

        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&backup_path)
        {
            Ok(mut file) => {
                let write_result = file.write_all(raw_bytes).and_then(|()| file.sync_all());
                drop(file);
                if let Err(err) = write_result {
                    let _ = fs::remove_file(&backup_path);
                    return Err(AppError::internal(
                        ErrorCode::ConfigIo,
                        "Failed to write corrupt active-session.json backup",
                    )
                    .with_detail(err.to_string()));
                }
                return Ok(backup_path);
            }
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(err) => {
                return Err(AppError::internal(
                    ErrorCode::ConfigIo,
                    "Failed to preserve corrupt active-session.json",
                )
                .with_detail(err.to_string()));
            }
        }
    }

    Err(AppError::internal(
        ErrorCode::ConfigIo,
        "Failed to allocate unique backup path for corrupt active-session.json",
    ))
}

fn recover_corrupt_session_file(path: &Path, raw_bytes: &[u8], reason: &str) -> SessionState {
    let backup_note = match write_corrupt_session_backup(path, raw_bytes) {
        Ok(backup) => format!(" Backup saved to {}.", backup.display()),
        Err(err) => {
            tracing::warn!(error = %err, "Failed to save corrupt active-session.json backup");
            String::new()
        }
    };
    if let Err(err) = remove_active_session_file(path) {
        tracing::warn!(error = %err, "Failed to remove corrupt active-session.json");
    }
    SessionState::idle_with_notice(format!(
        "Previous session state file was unreadable ({reason}) and was reset.{backup_note}"
    ))
}

pub(crate) fn load_and_reconcile_recovered_session(
    path: &Path,
    config: &AppConfig,
    power: &PowerModule,
    processes: &ProcessesModule,
) -> SessionState {
    if let Err(err) = ensure_path_not_reparse(path, true, ErrorCode::ConfigIo) {
        tracing::warn!(
            path = %path.display(),
            error = %err,
            "Refusing to load active-session.json because path is not a regular file"
        );
        return SessionState::idle_with_notice(
            "Skipped loading previous session state because active-session.json is not a regular file."
                .to_string(),
        );
    }

    let raw_bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return SessionState::idle(),
        Err(err) => {
            tracing::warn!(
                path = %path.display(),
                error = %err,
                "Failed to read active-session.json"
            );
            return SessionState::idle_with_notice(format!(
                "Could not read previous session state file: {err}"
            ));
        }
    };

    let raw_text = match std::str::from_utf8(&raw_bytes) {
        Ok(text) => text,
        Err(err) => return recover_corrupt_session_file(path, &raw_bytes, &err.to_string()),
    };

    let mut persisted: PersistedActiveSession = match serde_json::from_str(raw_text) {
        Ok(parsed) => parsed,
        Err(err) => return recover_corrupt_session_file(path, &raw_bytes, &err.to_string()),
    };

    if persisted.schema_version != ACTIVE_SESSION_SCHEMA_VERSION {
        return recover_corrupt_session_file(
            path,
            &raw_bytes,
            &format!("unsupported schema version {}", persisted.schema_version),
        );
    }

    let live_power_guid = if config.modules.power {
        power.snapshot().ok().and_then(|snap| snap.active_plan_guid)
    } else {
        None
    };

    for knob in &mut persisted.knobs {
        if knob.status == SessionKnobStatus::Overridden {
            continue;
        }
        let Some(action) = knob.undo_action.clone() else {
            continue;
        };
        match action {
            UndoAction::StopKeepAwake | UndoAction::StartKeepAwake { .. } => {
                knob.undo_action = None;
                knob.status = SessionKnobStatus::AlreadyInTarget;
                knob.detail =
                    Some("Keep Awake resets automatically when Caliber exits.".to_string());
            }
            UndoAction::UntameProcesses {
                target_name,
                targets,
            } => {
                if config.modules.processes {
                    match processes.filter_living_pinned_targets(&targets) {
                        Ok(living) if living.is_empty() => {
                            knob.undo_action = None;
                            knob.status = SessionKnobStatus::AlreadyInTarget;
                            knob.detail = Some("Processes are no longer running.".to_string());
                        }
                        Ok(living) => {
                            knob.undo_action = Some(UndoAction::UntameProcesses {
                                target_name,
                                targets: living,
                            });
                        }
                        Err(_) => {
                            // Keep targets intact if inspection failed temporarily.
                        }
                    }
                }
            }
            UndoAction::SwitchPowerPlan { plan_guid, .. } => {
                if let Some(active_guid) = live_power_guid.as_deref()
                    && guids_match(active_guid, &plan_guid)
                {
                    knob.undo_action = None;
                    knob.status = SessionKnobStatus::AlreadyInTarget;
                    knob.detail = Some("Power plan is already back to baseline.".to_string());
                }
            }
            UndoAction::SetFpsTracking { enabled } if config.monitor.fps_enabled == enabled => {
                knob.undo_action = None;
                knob.status = SessionKnobStatus::AlreadyInTarget;
                knob.detail = Some("FPS tracking is already back to baseline.".to_string());
            }
            _ => {}
        }
    }

    if !has_restorable_knobs(&persisted.knobs) {
        tracing::info!(
            mode = ?persisted.mode,
            "Recovered session has zero restorable settings remaining; cleaning up silently"
        );
        if let Err(err) = remove_active_session_file(path) {
            tracing::warn!(error = %err, "Failed to clean up reconciled active-session.json");
        }
        return SessionState::idle();
    }

    if let Err(err) = persist_active_session(path, &persisted) {
        tracing::warn!(error = %err, "Failed to rewrite reconciled active-session.json");
    }

    SessionState {
        status: SessionStatus::Recovered,
        mode: Some(persisted.mode),
        started_at: Some(persisted.started_at),
        knobs: persisted.knobs,
        notice: None,
    }
}

fn merge_pinned_targets(
    existing: Vec<PinnedProcessTarget>,
    added: Vec<PinnedProcessTarget>,
) -> Vec<PinnedProcessTarget> {
    let mut seen: HashSet<(u32, String)> = HashSet::new();
    let mut merged = Vec::with_capacity(existing.len() + added.len());
    for target in existing.into_iter().chain(added) {
        if seen.insert((target.pid, target.creation_time.clone())) {
            merged.push(target);
        }
    }
    merged
}

fn format_applied_summary(knobs: &[SessionKnobRecord]) -> String {
    let mut parts = Vec::new();
    for knob in knobs {
        if knob.status == SessionKnobStatus::Applied {
            parts.push(format!("{} -> {}", knob.label, knob.target_summary));
        }
    }
    if parts.is_empty() {
        "already in target state".to_string()
    } else {
        parts.join(", ")
    }
}

impl AppRuntime {
    pub fn start_session_mode(
        &self,
        mode: SessionModeId,
    ) -> Result<SessionTransitionResult, AppError> {
        let _session_guard = self.lock_session();
        let current = self.session_state();

        if current.status == SessionStatus::Active && current.mode == Some(mode) {
            return Ok(SessionTransitionResult {
                session: current,
                summary: format!("{} mode is already active.", mode.display_name()),
                restored_count: 0,
                preserved_override_count: 0,
                skipped_count: 0,
                warnings: Vec::new(),
            });
        }

        let config = self.current_config()?;
        let preset = preset_for(mode);
        let tame_apps = tame_apps_for(&config, mode);
        let is_switch = current.status != SessionStatus::Idle;
        let previous_mode = current.mode;
        let started_at = Timestamp::now().to_string();

        // Build target-managed knob ID set so we can roll back unmanaged knobs on direct switch.
        let mut target_managed_ids: HashSet<String> = HashSet::new();
        if preset.power_plan_order.is_some() {
            target_managed_ids.insert("power_plan".to_string());
        }
        target_managed_ids.insert("keep_awake".to_string());
        target_managed_ids.insert("fps_tracking".to_string());
        for app in tame_apps {
            target_managed_ids.insert(tame_knob_id(app));
        }

        let mut carried_baselines: HashMap<String, UndoAction> = HashMap::new();
        let mut restored_count: u32 = 0;
        let mut warnings: Vec<String> = Vec::new();

        if is_switch {
            for knob in current.knobs.iter().rev() {
                if knob.status == SessionKnobStatus::Overridden {
                    continue;
                }
                let Some(undo) = knob.undo_action.clone() else {
                    continue;
                };
                if target_managed_ids.contains(&knob.id) {
                    carried_baselines.insert(knob.id.clone(), undo);
                } else {
                    match self.execute_undo_action(&undo) {
                        Ok(_) => {
                            restored_count = restored_count.saturating_add(1);
                        }
                        Err(err)
                            if err.code == ErrorCode::ProcessNotFound
                                && matches!(undo, UndoAction::UntameProcesses { .. }) => {}
                        Err(err) => {
                            warnings
                                .push(format!("Could not restore {}: {}", knob.label, err.message));
                        }
                    }
                }
            }
        }

        let mut knobs: Vec<SessionKnobRecord> = Vec::new();
        let mut newly_applied_undos: Vec<UndoAction> = Vec::new();
        let mut first_error: Option<AppError> = None;

        let rollback_newly_applied = |undos: &[UndoAction]| {
            for undo in undos.iter().rev() {
                if let Err(err) = self.execute_undo_action(undo) {
                    tracing::error!(
                        error = %err,
                        action = %undo.describe(),
                        "Failed to roll back session knob after persistence error"
                    );
                }
            }
            if !is_switch {
                if let Err(err) = remove_active_session_file(self.active_session_path()) {
                    tracing::warn!(
                        error = %err,
                        "Failed to remove partial active-session.json after rollback"
                    );
                }
            } else if let (Some(prev_mode), Some(prev_started_at)) =
                (current.mode, current.started_at.as_ref())
            {
                let remaining_knobs: Vec<SessionKnobRecord> = current
                    .knobs
                    .iter()
                    .filter(|k| {
                        target_managed_ids.contains(&k.id)
                            || k.status == SessionKnobStatus::Overridden
                            || k.undo_action.is_none()
                    })
                    .cloned()
                    .collect();
                if has_restorable_knobs(&remaining_knobs) {
                    let restored_prev = PersistedActiveSession {
                        schema_version: ACTIVE_SESSION_SCHEMA_VERSION,
                        mode: prev_mode,
                        started_at: prev_started_at.clone(),
                        knobs: remaining_knobs.clone(),
                    };
                    if let Err(err) =
                        persist_active_session(self.active_session_path(), &restored_prev)
                    {
                        tracing::warn!(
                            error = %err,
                            "Failed to restore previous active-session.json after switch rollback"
                        );
                    }
                    self.store_session_state(SessionState {
                        status: current.status,
                        mode: Some(prev_mode),
                        started_at: Some(prev_started_at.clone()),
                        knobs: remaining_knobs,
                        notice: current.notice.clone(),
                    });
                } else {
                    if let Err(err) = remove_active_session_file(self.active_session_path()) {
                        tracing::warn!(
                            error = %err,
                            "Failed to remove active-session.json after switch rollback"
                        );
                    }
                    self.store_session_state(SessionState::idle());
                }
                self.context()
                    .event_bus
                    .publish(CoreEvent::SessionStateChanged);
            }
        };

        let checkpoint = |knobs: &[SessionKnobRecord]| -> Result<(), AppError> {
            let persisted = PersistedActiveSession {
                schema_version: ACTIVE_SESSION_SCHEMA_VERSION,
                mode,
                started_at: started_at.clone(),
                knobs: knobs.to_vec(),
            };
            persist_active_session(self.active_session_path(), &persisted)
        };

        // 1. Power Plan knob
        if let Some(plan_order) = preset.power_plan_order {
            let carried = carried_baselines.remove("power_plan");
            if !config.modules.power {
                first_error.get_or_insert_with(|| AppError::module_disabled("Power"));
                knobs.push(SessionKnobRecord {
                    id: "power_plan".to_string(),
                    kind: SessionKnobKind::PowerPlan,
                    label: "Power plan".to_string(),
                    target_summary: "Preferred plan".to_string(),
                    status: SessionKnobStatus::Skipped,
                    detail: Some("Power module is disabled.".to_string()),
                    undo_action: carried,
                });
            } else {
                match self.power().snapshot() {
                    Ok(snap) => {
                        let desired = plan_order
                            .iter()
                            .find_map(|kind| snap.plans.iter().find(|p| p.kind == *kind));
                        match desired {
                            None => {
                                let detail = if snap.modern_standby_limited {
                                    "Only Balanced power plan is available on this device."
                                        .to_string()
                                } else {
                                    "Preferred power plan is not available on this device."
                                        .to_string()
                                };
                                knobs.push(SessionKnobRecord {
                                    id: "power_plan".to_string(),
                                    kind: SessionKnobKind::PowerPlan,
                                    label: "Power plan".to_string(),
                                    target_summary: "Unavailable".to_string(),
                                    status: SessionKnobStatus::Skipped,
                                    detail: Some(detail),
                                    undo_action: carried,
                                });
                            }
                            Some(target_plan) if target_plan.is_active => {
                                let effective_undo =
                                    match carried {
                                        Some(UndoAction::SwitchPowerPlan {
                                            ref plan_guid, ..
                                        }) if guids_match(plan_guid, &target_plan.guid) => None,
                                        other => other,
                                    };
                                knobs.push(SessionKnobRecord {
                                    id: "power_plan".to_string(),
                                    kind: SessionKnobKind::PowerPlan,
                                    label: "Power plan".to_string(),
                                    target_summary: target_plan.name.clone(),
                                    status: SessionKnobStatus::AlreadyInTarget,
                                    detail: Some(format!("Already using {}.", target_plan.name)),
                                    undo_action: effective_undo,
                                });
                            }
                            Some(target_plan) => {
                                let prev_active = snap
                                    .plans
                                    .iter()
                                    .find(|p| p.is_active)
                                    .map(|p| (p.guid.clone(), p.name.clone()));

                                match self.power().switch_power_plan_for_undo(&target_plan.guid) {
                                    Ok(_) => {
                                        if let Some((ref prev_guid, ref prev_name)) = prev_active {
                                            newly_applied_undos.push(UndoAction::SwitchPowerPlan {
                                                plan_guid: prev_guid.clone(),
                                                plan_name: prev_name.clone(),
                                            });
                                        }
                                        let (final_undo, detail) = match carried {
                                            Some(UndoAction::SwitchPowerPlan {
                                                ref plan_guid,
                                                ..
                                            }) if guids_match(plan_guid, &target_plan.guid) => (
                                                None,
                                                Some(
                                                    "Returned to original baseline plan."
                                                        .to_string(),
                                                ),
                                            ),
                                            Some(orig) => (Some(orig), None),
                                            None => (
                                                prev_active.map(|(guid, name)| {
                                                    UndoAction::SwitchPowerPlan {
                                                        plan_guid: guid,
                                                        plan_name: name,
                                                    }
                                                }),
                                                None,
                                            ),
                                        };
                                        knobs.push(SessionKnobRecord {
                                            id: "power_plan".to_string(),
                                            kind: SessionKnobKind::PowerPlan,
                                            label: "Power plan".to_string(),
                                            target_summary: target_plan.name.clone(),
                                            status: SessionKnobStatus::Applied,
                                            detail,
                                            undo_action: final_undo,
                                        });
                                        if let Err(persist_err) = checkpoint(&knobs) {
                                            rollback_newly_applied(&newly_applied_undos);
                                            return Err(persist_err);
                                        }
                                    }
                                    Err(err) => {
                                        warnings
                                            .push(format!("Power plan skipped: {}", err.message));
                                        first_error.get_or_insert_with(|| err.clone());
                                        knobs.push(SessionKnobRecord {
                                            id: "power_plan".to_string(),
                                            kind: SessionKnobKind::PowerPlan,
                                            label: "Power plan".to_string(),
                                            target_summary: target_plan.name.clone(),
                                            status: SessionKnobStatus::Skipped,
                                            detail: Some(err.message),
                                            undo_action: carried,
                                        });
                                    }
                                }
                            }
                        }
                    }
                    Err(err) => {
                        warnings.push(format!("Power plan skipped: {}", err.message));
                        first_error.get_or_insert_with(|| err.clone());
                        knobs.push(SessionKnobRecord {
                            id: "power_plan".to_string(),
                            kind: SessionKnobKind::PowerPlan,
                            label: "Power plan".to_string(),
                            target_summary: "Unavailable".to_string(),
                            status: SessionKnobStatus::Skipped,
                            detail: Some(err.message),
                            undo_action: carried,
                        });
                    }
                }
            }
        }

        // 2. Keep Awake knob
        {
            let carried = carried_baselines.remove("keep_awake");
            let target_summary = if preset.keep_awake_on {
                "On (display awake)".to_string()
            } else {
                "Off".to_string()
            };

            if !config.modules.power {
                first_error.get_or_insert_with(|| AppError::module_disabled("Power"));
                knobs.push(SessionKnobRecord {
                    id: "keep_awake".to_string(),
                    kind: SessionKnobKind::KeepAwake,
                    label: "Keep Awake".to_string(),
                    target_summary,
                    status: SessionKnobStatus::Skipped,
                    detail: Some("Power module is disabled.".to_string()),
                    undo_action: carried,
                });
            } else {
                match self.power().snapshot() {
                    Ok(snap) => {
                        let live_ka = &snap.keep_awake;
                        let active_baseline = capture_active_keep_awake_baseline(live_ka);

                        if preset.keep_awake_on {
                            if active_baseline == Some((None, true)) {
                                let final_undo = match carried {
                                    Some(UndoAction::StartKeepAwake {
                                        duration_minutes: None,
                                        keep_display_on: true,
                                    }) => None,
                                    other => other,
                                };
                                knobs.push(SessionKnobRecord {
                                    id: "keep_awake".to_string(),
                                    kind: SessionKnobKind::KeepAwake,
                                    label: "Keep Awake".to_string(),
                                    target_summary,
                                    status: SessionKnobStatus::AlreadyInTarget,
                                    detail: Some(
                                        "Keep Awake is already active with display awake."
                                            .to_string(),
                                    ),
                                    undo_action: final_undo,
                                });
                            } else {
                                let immediate_undo = match active_baseline {
                                    Some((mins, keep_disp)) => UndoAction::StartKeepAwake {
                                        duration_minutes: mins,
                                        keep_display_on: keep_disp,
                                    },
                                    None => UndoAction::StopKeepAwake,
                                };
                                match self.power().start_keep_awake_for_undo(None, true) {
                                    Ok(_) => {
                                        newly_applied_undos.push(immediate_undo.clone());
                                        let (final_undo, detail) = match carried {
                                            Some(UndoAction::StartKeepAwake {
                                                duration_minutes: None,
                                                keep_display_on: true,
                                            }) => (
                                                None,
                                                Some("Returned to original baseline.".to_string()),
                                            ),
                                            Some(orig) => (Some(orig), None),
                                            None => (Some(immediate_undo), None),
                                        };
                                        knobs.push(SessionKnobRecord {
                                            id: "keep_awake".to_string(),
                                            kind: SessionKnobKind::KeepAwake,
                                            label: "Keep Awake".to_string(),
                                            target_summary,
                                            status: SessionKnobStatus::Applied,
                                            detail,
                                            undo_action: final_undo,
                                        });
                                        if let Err(persist_err) = checkpoint(&knobs) {
                                            rollback_newly_applied(&newly_applied_undos);
                                            return Err(persist_err);
                                        }
                                    }
                                    Err(err) => {
                                        warnings
                                            .push(format!("Keep Awake skipped: {}", err.message));
                                        first_error.get_or_insert_with(|| err.clone());
                                        knobs.push(SessionKnobRecord {
                                            id: "keep_awake".to_string(),
                                            kind: SessionKnobKind::KeepAwake,
                                            label: "Keep Awake".to_string(),
                                            target_summary,
                                            status: SessionKnobStatus::Skipped,
                                            detail: Some(err.message),
                                            undo_action: carried,
                                        });
                                    }
                                }
                            }
                        } else if !live_ka.active {
                            let final_undo = match carried {
                                Some(UndoAction::StopKeepAwake) => None,
                                other => other,
                            };
                            knobs.push(SessionKnobRecord {
                                id: "keep_awake".to_string(),
                                kind: SessionKnobKind::KeepAwake,
                                label: "Keep Awake".to_string(),
                                target_summary,
                                status: SessionKnobStatus::AlreadyInTarget,
                                detail: Some("Keep Awake is already off.".to_string()),
                                undo_action: final_undo,
                            });
                        } else {
                            match self.power().stop_keep_awake_for_undo() {
                                Ok(_) => {
                                    let immediate_undo =
                                        active_baseline.map(|(mins, keep_disp)| {
                                            UndoAction::StartKeepAwake {
                                                duration_minutes: mins,
                                                keep_display_on: keep_disp,
                                            }
                                        });
                                    if let Some(ref undo) = immediate_undo {
                                        newly_applied_undos.push(undo.clone());
                                    }
                                    let (final_undo, detail) = match carried {
                                        Some(UndoAction::StopKeepAwake) => (
                                            None,
                                            Some(
                                                "Returned to original baseline (Off).".to_string(),
                                            ),
                                        ),
                                        Some(orig) => (Some(orig), None),
                                        None => (immediate_undo, None),
                                    };
                                    knobs.push(SessionKnobRecord {
                                        id: "keep_awake".to_string(),
                                        kind: SessionKnobKind::KeepAwake,
                                        label: "Keep Awake".to_string(),
                                        target_summary,
                                        status: SessionKnobStatus::Applied,
                                        detail,
                                        undo_action: final_undo,
                                    });
                                    if let Err(persist_err) = checkpoint(&knobs) {
                                        rollback_newly_applied(&newly_applied_undos);
                                        return Err(persist_err);
                                    }
                                }
                                Err(err) => {
                                    warnings.push(format!("Keep Awake skipped: {}", err.message));
                                    first_error.get_or_insert_with(|| err.clone());
                                    knobs.push(SessionKnobRecord {
                                        id: "keep_awake".to_string(),
                                        kind: SessionKnobKind::KeepAwake,
                                        label: "Keep Awake".to_string(),
                                        target_summary,
                                        status: SessionKnobStatus::Skipped,
                                        detail: Some(err.message),
                                        undo_action: carried,
                                    });
                                }
                            }
                        }
                    }
                    Err(err) => {
                        warnings.push(format!("Keep Awake skipped: {}", err.message));
                        first_error.get_or_insert_with(|| err.clone());
                        knobs.push(SessionKnobRecord {
                            id: "keep_awake".to_string(),
                            kind: SessionKnobKind::KeepAwake,
                            label: "Keep Awake".to_string(),
                            target_summary,
                            status: SessionKnobStatus::Skipped,
                            detail: Some(err.message),
                            undo_action: carried,
                        });
                    }
                }
            }
        }

        // 3. FPS Tracking knob
        {
            let carried = carried_baselines.remove("fps_tracking");
            let target_summary = if preset.fps_enabled {
                "On".to_string()
            } else {
                "Off".to_string()
            };

            if !config.modules.monitor {
                first_error.get_or_insert_with(|| AppError::module_disabled("Monitor"));
                knobs.push(SessionKnobRecord {
                    id: "fps_tracking".to_string(),
                    kind: SessionKnobKind::FpsTracking,
                    label: "FPS tracking".to_string(),
                    target_summary,
                    status: SessionKnobStatus::Skipped,
                    detail: Some("Monitor module is disabled.".to_string()),
                    undo_action: carried,
                });
            } else {
                let prev_fps = config.monitor.fps_enabled;
                if prev_fps == preset.fps_enabled {
                    let final_undo = match carried {
                        Some(UndoAction::SetFpsTracking { enabled })
                            if enabled == preset.fps_enabled =>
                        {
                            None
                        }
                        other => other,
                    };
                    knobs.push(SessionKnobRecord {
                        id: "fps_tracking".to_string(),
                        kind: SessionKnobKind::FpsTracking,
                        label: "FPS tracking".to_string(),
                        target_summary,
                        status: SessionKnobStatus::AlreadyInTarget,
                        detail: Some(format!(
                            "FPS tracking is already {}.",
                            if preset.fps_enabled { "on" } else { "off" }
                        )),
                        undo_action: final_undo,
                    });
                } else {
                    match self.set_fps_tracking_internal(preset.fps_enabled, false) {
                        Ok(_) => {
                            let immediate_undo = UndoAction::SetFpsTracking { enabled: prev_fps };
                            newly_applied_undos.push(immediate_undo.clone());
                            let (final_undo, detail) = match carried {
                                Some(UndoAction::SetFpsTracking { enabled })
                                    if enabled == preset.fps_enabled =>
                                {
                                    (None, Some("Returned to original baseline.".to_string()))
                                }
                                Some(orig) => (Some(orig), None),
                                None => (Some(immediate_undo), None),
                            };
                            knobs.push(SessionKnobRecord {
                                id: "fps_tracking".to_string(),
                                kind: SessionKnobKind::FpsTracking,
                                label: "FPS tracking".to_string(),
                                target_summary,
                                status: SessionKnobStatus::Applied,
                                detail,
                                undo_action: final_undo,
                            });
                            if let Err(persist_err) = checkpoint(&knobs) {
                                rollback_newly_applied(&newly_applied_undos);
                                return Err(persist_err);
                            }
                        }
                        Err(err) => {
                            warnings.push(format!("FPS tracking skipped: {}", err.message));
                            first_error.get_or_insert_with(|| err.clone());
                            knobs.push(SessionKnobRecord {
                                id: "fps_tracking".to_string(),
                                kind: SessionKnobKind::FpsTracking,
                                label: "FPS tracking".to_string(),
                                target_summary,
                                status: SessionKnobStatus::Skipped,
                                detail: Some(err.message),
                                undo_action: carried,
                            });
                        }
                    }
                }
            }
        }

        // 4. Optional EcoQoS TameApps knobs
        for app_name in tame_apps {
            let knob_id = tame_knob_id(app_name);
            let carried = carried_baselines.remove(&knob_id);
            let label = format!("Efficiency mode: {app_name}");

            if !config.modules.processes {
                first_error.get_or_insert_with(|| AppError::module_disabled("Processes"));
                knobs.push(SessionKnobRecord {
                    id: knob_id,
                    kind: SessionKnobKind::TameApps,
                    label,
                    target_summary: "Skipped".to_string(),
                    status: SessionKnobStatus::Skipped,
                    detail: Some("Processes module is disabled.".to_string()),
                    undo_action: carried,
                });
                continue;
            }

            let carried_targets = match &carried {
                Some(UndoAction::UntameProcesses { targets, .. }) => targets.clone(),
                _ => Vec::new(),
            };

            match self
                .processes()
                .tame_processes_by_name_for_session(app_name)
            {
                Ok((res, new_targets)) => {
                    if !new_targets.is_empty() {
                        newly_applied_undos.push(UndoAction::UntameProcesses {
                            target_name: res.target_name.clone(),
                            targets: new_targets.clone(),
                        });
                    }
                    let merged_targets = merge_pinned_targets(carried_targets, new_targets);
                    let undo_action =
                        (!merged_targets.is_empty()).then(|| UndoAction::UntameProcesses {
                            target_name: res.target_name.clone(),
                            targets: merged_targets.clone(),
                        });
                    if res.applied_count > 0 {
                        let count = merged_targets.len().max(res.applied_count as usize);
                        let target_summary = if count == 1 {
                            "1 process".to_string()
                        } else {
                            format!("{count} processes")
                        };
                        knobs.push(SessionKnobRecord {
                            id: knob_id,
                            kind: SessionKnobKind::TameApps,
                            label,
                            target_summary,
                            status: SessionKnobStatus::Applied,
                            detail: None,
                            undo_action,
                        });
                        if let Err(persist_err) = checkpoint(&knobs) {
                            rollback_newly_applied(&newly_applied_undos);
                            return Err(persist_err);
                        }
                    } else if !merged_targets.is_empty() || res.skipped_already_in_state_count > 0 {
                        let count = merged_targets
                            .len()
                            .max(res.skipped_already_in_state_count as usize);
                        let target_summary = if count == 1 {
                            "1 process".to_string()
                        } else {
                            format!("{count} processes")
                        };
                        knobs.push(SessionKnobRecord {
                            id: knob_id,
                            kind: SessionKnobKind::TameApps,
                            label,
                            target_summary,
                            status: SessionKnobStatus::AlreadyInTarget,
                            detail: Some("Already in Efficiency mode.".to_string()),
                            undo_action,
                        });
                    } else {
                        knobs.push(SessionKnobRecord {
                            id: knob_id,
                            kind: SessionKnobKind::TameApps,
                            label,
                            target_summary: "0 processes".to_string(),
                            status: SessionKnobStatus::Skipped,
                            detail: Some("No eligible processes were modified.".to_string()),
                            undo_action,
                        });
                    }
                }
                Err(err) => {
                    let detail = if err.code == ErrorCode::ProcessNotFound {
                        format!("No running '{app_name}' processes found.")
                    } else {
                        warnings.push(format!("{label} skipped: {}", err.message));
                        first_error.get_or_insert_with(|| err.clone());
                        err.message
                    };
                    let status = if !carried_targets.is_empty() {
                        SessionKnobStatus::AlreadyInTarget
                    } else {
                        SessionKnobStatus::Skipped
                    };
                    knobs.push(SessionKnobRecord {
                        id: knob_id,
                        kind: SessionKnobKind::TameApps,
                        label,
                        target_summary: if carried_targets.is_empty() {
                            "Not running".to_string()
                        } else {
                            format!("{} process(es)", carried_targets.len())
                        },
                        status,
                        detail: Some(detail),
                        undo_action: carried,
                    });
                }
            }
        }

        // Zero-progress guard: if zero knobs applied or already in target, stay out of Active.
        let applied_or_in_target = knobs
            .iter()
            .filter(|k| {
                matches!(
                    k.status,
                    SessionKnobStatus::Applied | SessionKnobStatus::AlreadyInTarget
                )
            })
            .count();

        if applied_or_in_target == 0 {
            rollback_newly_applied(&newly_applied_undos);
            if !is_switch {
                let _ = remove_active_session_file(self.active_session_path());
            }
            return Err(first_error.unwrap_or_else(|| {
                AppError::unavailable(format!(
                    "Could not start {} mode because no target modules are available.",
                    mode.display_name()
                ))
            }));
        }

        // Final durable write of active-session.json.
        if let Err(persist_err) = checkpoint(&knobs) {
            rollback_newly_applied(&newly_applied_undos);
            return Err(persist_err);
        }

        let skipped_count = u32::try_from(
            knobs
                .iter()
                .filter(|k| k.status == SessionKnobStatus::Skipped)
                .count(),
        )
        .unwrap_or(u32::MAX);

        let next_state = SessionState {
            status: SessionStatus::Active,
            mode: Some(mode),
            started_at: Some(started_at),
            knobs,
            notice: None,
        };
        self.store_session_state(next_state.clone());
        self.context()
            .event_bus
            .publish(CoreEvent::SessionStateChanged);

        let applied_summary = format_applied_summary(&next_state.knobs);
        let (audit_action, summary) = if is_switch {
            let from_label = previous_mode
                .map(SessionModeId::display_name)
                .unwrap_or("Previous");
            (
                "session.switch",
                format!(
                    "Switched from {from_label} to {} mode ({applied_summary}).",
                    mode.display_name()
                ),
            )
        } else {
            (
                "session.start",
                format!("Started {} mode ({applied_summary}).", mode.display_name()),
            )
        };

        self.context().record_audit(
            AuditEntry::new(
                "session",
                audit_action,
                format!("{} ({applied_summary})", mode.display_name()),
                false,
                AuditOutcome::Success,
            )
            .with_undo_hint("End session or run 'mode off'"),
        );

        Ok(SessionTransitionResult {
            session: next_state,
            summary,
            restored_count,
            preserved_override_count: 0,
            skipped_count,
            warnings,
        })
    }

    pub fn end_session_mode(&self) -> Result<SessionTransitionResult, AppError> {
        let _session_guard = self.lock_session();
        let current = self.session_state();

        if current.status == SessionStatus::Idle {
            return Ok(SessionTransitionResult {
                session: current,
                summary: "No active session to end.".to_string(),
                restored_count: 0,
                preserved_override_count: 0,
                skipped_count: 0,
                warnings: Vec::new(),
            });
        }

        let was_recovered = current.status == SessionStatus::Recovered;
        let mode_label = current
            .mode
            .map(SessionModeId::display_name)
            .unwrap_or("Session");

        let mut restored_count: u32 = 0;
        let mut preserved_override_count: u32 = 0;
        let mut skipped_count: u32 = 0;
        let mut warnings: Vec<String> = Vec::new();

        for knob in current.knobs.iter().rev() {
            if knob.status == SessionKnobStatus::Overridden {
                preserved_override_count = preserved_override_count.saturating_add(1);
                continue;
            }
            let Some(undo_action) = knob.undo_action.as_ref() else {
                continue;
            };
            match self.execute_undo_action(undo_action) {
                Ok(_) => {
                    restored_count = restored_count.saturating_add(1);
                }
                Err(err)
                    if err.code == ErrorCode::ProcessNotFound
                        && matches!(undo_action, UndoAction::UntameProcesses { .. }) =>
                {
                    // Original process already exited; clean no-op.
                }
                Err(err) if err.code == ErrorCode::ModuleDisabled => {
                    skipped_count = skipped_count.saturating_add(1);
                    warnings.push(format!("Skipped {}: module is disabled.", knob.label));
                }
                Err(err) => {
                    skipped_count = skipped_count.saturating_add(1);
                    warnings.push(format!("Could not restore {}: {}", knob.label, err.message));
                }
            }
        }

        if let Err(err) = remove_active_session_file(self.active_session_path()) {
            warnings.push(format!(
                "Could not remove session state file: {}",
                err.message
            ));
        }

        let idle_state = SessionState::idle();
        self.store_session_state(idle_state.clone());
        self.context()
            .event_bus
            .publish(CoreEvent::SessionStateChanged);

        let audit_action = if was_recovered {
            "session.recover_restore"
        } else {
            "session.end"
        };

        let summary = if was_recovered {
            format!(
                "Restored baseline from interrupted {mode_label} session ({restored_count} restored, {preserved_override_count} manual kept)."
            )
        } else {
            format!(
                "Ended {mode_label} mode ({restored_count} restored, {preserved_override_count} manual kept)."
            )
        };

        self.context().record_audit(AuditEntry::new(
            "session",
            audit_action,
            format!("{mode_label} ({restored_count} restored, {preserved_override_count} manual)"),
            false,
            AuditOutcome::Success,
        ));

        Ok(SessionTransitionResult {
            session: idle_state,
            summary,
            restored_count,
            preserved_override_count,
            skipped_count,
            warnings,
        })
    }

    pub fn dismiss_recovered_session(&self) -> Result<SessionState, AppError> {
        let _session_guard = self.lock_session();
        let current = self.session_state();

        if current.status != SessionStatus::Recovered {
            return Ok(current);
        }

        let mode_label = current
            .mode
            .map(SessionModeId::display_name)
            .unwrap_or("Session");

        remove_active_session_file(self.active_session_path())?;
        let idle = SessionState::idle();
        self.store_session_state(idle.clone());
        self.context()
            .event_bus
            .publish(CoreEvent::SessionStateChanged);

        self.context().record_audit(AuditEntry::new(
            "session",
            "session.recover_dismiss",
            format!("{mode_label} (kept current state)"),
            false,
            AuditOutcome::Success,
        ));

        Ok(idle)
    }

    pub(crate) fn mark_session_knob_overridden(&self, kind: SessionKnobKind, detail: String) {
        let _session_guard = self.lock_session();
        let mut current = self.session_state();
        if current.status == SessionStatus::Idle {
            return;
        }

        let mut changed = false;
        for knob in &mut current.knobs {
            if knob.kind == kind
                && knob.status != SessionKnobStatus::Overridden
                && knob.status != SessionKnobStatus::Skipped
            {
                knob.status = SessionKnobStatus::Overridden;
                knob.undo_action = None;
                knob.detail = Some(detail.clone());
                changed = true;
            }
        }

        if changed {
            self.finalize_session_override(current);
        }
    }

    pub(crate) fn mark_session_processes_overridden(&self, untamed: &[PinnedProcessTarget]) {
        if untamed.is_empty() {
            return;
        }
        let _session_guard = self.lock_session();
        let mut current = self.session_state();
        if current.status == SessionStatus::Idle {
            return;
        }

        let mut changed = false;
        for knob in &mut current.knobs {
            if knob.kind != SessionKnobKind::TameApps
                || knob.status == SessionKnobStatus::Overridden
            {
                continue;
            }
            let Some(UndoAction::UntameProcesses {
                target_name,
                targets,
            }) = &mut knob.undo_action
            else {
                continue;
            };
            let before_len = targets.len();
            targets.retain(|existing| {
                !untamed.iter().any(|u| {
                    u.pid == existing.pid
                        && (u.creation_time.trim().is_empty()
                            || u.creation_time.trim() == existing.creation_time.trim())
                })
            });
            if targets.len() != before_len {
                changed = true;
                if targets.is_empty() {
                    let name = target_name.clone();
                    knob.status = SessionKnobStatus::Overridden;
                    knob.undo_action = None;
                    knob.detail = Some(format!("Restored {name} manually."));
                } else {
                    let remaining = targets.len();
                    knob.detail = Some(format!(
                        "{remaining} {} still managed after manual restore.",
                        if remaining == 1 {
                            "process"
                        } else {
                            "processes"
                        }
                    ));
                }
            }
        }

        if changed {
            self.finalize_session_override(current);
        }
    }

    pub(crate) fn mark_session_override_for_undo_action(&self, action: &UndoAction) {
        match action {
            UndoAction::SwitchPowerPlan { plan_name, .. } => {
                self.mark_session_knob_overridden(
                    SessionKnobKind::PowerPlan,
                    format!("Reverted via Undo to {plan_name}."),
                );
            }
            UndoAction::StopKeepAwake => {
                self.mark_session_knob_overridden(
                    SessionKnobKind::KeepAwake,
                    "Keep Awake stopped via Undo.".to_string(),
                );
            }
            UndoAction::StartKeepAwake { .. } => {
                self.mark_session_knob_overridden(
                    SessionKnobKind::KeepAwake,
                    "Keep Awake restored via Undo.".to_string(),
                );
            }
            UndoAction::SetFpsTracking { enabled } => {
                self.mark_session_knob_overridden(
                    SessionKnobKind::FpsTracking,
                    format!(
                        "FPS tracking {} via Undo.",
                        if *enabled { "re-enabled" } else { "disabled" }
                    ),
                );
            }
            UndoAction::UntameProcesses { targets, .. } => {
                self.mark_session_processes_overridden(targets);
            }
            UndoAction::SetStartupEnabled { .. }
            | UndoAction::SetProcessPriority { .. }
            | UndoAction::SetModuleEnabled { .. }
            | UndoAction::SetLaunchAtSignIn { .. } => {}
        }
    }

    fn finalize_session_override(&self, updated: SessionState) {
        if updated.status == SessionStatus::Recovered && !has_restorable_knobs(&updated.knobs) {
            let mode_label = updated
                .mode
                .map(SessionModeId::display_name)
                .unwrap_or("Session");
            if let Err(err) = remove_active_session_file(self.active_session_path()) {
                tracing::warn!(error = %err, "Failed to remove auto-resolved active-session.json");
            }
            self.store_session_state(SessionState::idle());
            self.context()
                .event_bus
                .publish(CoreEvent::SessionStateChanged);
            self.context().record_audit(AuditEntry::new(
                "session",
                "session.recover_resolved",
                format!("{mode_label} (resolved by manual changes)"),
                false,
                AuditOutcome::Success,
            ));
            return;
        }

        if let (Some(mode), Some(started_at)) = (updated.mode, updated.started_at.clone()) {
            let persisted = PersistedActiveSession {
                schema_version: ACTIVE_SESSION_SCHEMA_VERSION,
                mode,
                started_at,
                knobs: updated.knobs.clone(),
            };
            if let Err(err) = persist_active_session(self.active_session_path(), &persisted) {
                tracing::warn!(error = %err, "Failed to persist session manual override");
            }
        }
        self.store_session_state(updated);
        self.context()
            .event_bus
            .publish(CoreEvent::SessionStateChanged);
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Arc, Barrier, Mutex};
    use std::thread;

    use tempfile::TempDir;

    use crate::core::audit::UndoAction;
    use crate::core::config::{
        AppConfig, ConfigStore, HygieneConfig, SessionModeProfileConfig, SessionProfilesConfig,
        SmartIdleAction,
    };
    use crate::core::error::{AppError, ErrorCode};
    use crate::core::module::ModuleId;
    use crate::core::platform::hygiene::{
        DeleteStatus, HygienePlatform, KnownCacheSpec, RawRegistryStartupEntry,
        StartupApprovedScope, StartupFolders,
    };
    use crate::core::platform::power::{
        IdleMetricsSample, PowerPlatform, RawPowerPlan, normalize_guid,
    };
    use crate::core::platform::processes::{
        PinnedProcessIdentity, ProcessPriority, ProcessesPlatform, RawPortBinding, RawProcessBatch,
        RawProcessInfo, TameApplyOutcome, UntameOutcome, UntameRestoreSpec,
    };
    use crate::core::platform::restart_manager::RawLockHolder;
    use crate::modules::hygiene::HygieneModule;
    use crate::modules::monitor::MonitorModule;
    use crate::modules::power::PowerModule;
    use crate::modules::power::types::{
        GUID_BALANCED, GUID_HIGH_PERFORMANCE, GUID_POWER_SAVER, GUID_ULTIMATE_PERFORMANCE,
        KeepAwakeMode,
    };
    use crate::modules::processes::ProcessesModule;
    use crate::runtime::state::AppRuntime;

    use super::*;

    struct MockPowerPlatform {
        plans: Mutex<Vec<RawPowerPlan>>,
        active_guid: Mutex<String>,
        switch_calls: Mutex<Vec<String>>,
        fail_switch_guid: Mutex<Option<String>>,
        exec_calls: Mutex<Vec<(bool, bool)>>,
    }

    impl MockPowerPlatform {
        fn standard() -> Self {
            Self::with_plans(
                vec![
                    RawPowerPlan {
                        guid: GUID_BALANCED.to_string(),
                        name: "Balanced".to_string(),
                        is_active: true,
                    },
                    RawPowerPlan {
                        guid: GUID_HIGH_PERFORMANCE.to_string(),
                        name: "High Performance".to_string(),
                        is_active: false,
                    },
                    RawPowerPlan {
                        guid: GUID_POWER_SAVER.to_string(),
                        name: "Power Saver".to_string(),
                        is_active: false,
                    },
                ],
                GUID_BALANCED,
            )
        }

        fn with_plans(plans: Vec<RawPowerPlan>, active_guid: &str) -> Self {
            Self {
                plans: Mutex::new(plans),
                active_guid: Mutex::new(active_guid.to_string()),
                switch_calls: Mutex::new(Vec::new()),
                fail_switch_guid: Mutex::new(None),
                exec_calls: Mutex::new(Vec::new()),
            }
        }

        fn active_guid(&self) -> String {
            self.active_guid.lock().unwrap().clone()
        }

        fn switch_count(&self) -> usize {
            self.switch_calls.lock().unwrap().len()
        }
    }

    impl PowerPlatform for MockPowerPlatform {
        fn set_thread_execution_state(
            &self,
            keep_system_awake: bool,
            keep_display_on: bool,
        ) -> Result<(), AppError> {
            self.exec_calls
                .lock()
                .unwrap()
                .push((keep_system_awake, keep_display_on));
            Ok(())
        }

        fn list_power_plans(&self) -> Result<Vec<RawPowerPlan>, AppError> {
            let active = self.active_guid.lock().unwrap().clone();
            let plans = self.plans.lock().unwrap();
            Ok(plans
                .iter()
                .map(|p| RawPowerPlan {
                    guid: p.guid.clone(),
                    name: p.name.clone(),
                    is_active: p.guid.eq_ignore_ascii_case(&active),
                })
                .collect())
        }

        fn set_active_power_plan(&self, guid: &str) -> Result<(), AppError> {
            let norm = normalize_guid(guid)?;
            if let Some(fail_guid) = self.fail_switch_guid.lock().unwrap().as_ref()
                && fail_guid.eq_ignore_ascii_case(&norm)
            {
                return Err(AppError::internal(
                    ErrorCode::PowerApiFailed,
                    "Blocked by Windows Group Policy",
                ));
            }
            self.switch_calls.lock().unwrap().push(norm.clone());
            *self.active_guid.lock().unwrap() = norm;
            Ok(())
        }

        fn sample_idle_metrics(&self) -> Result<IdleMetricsSample, AppError> {
            Ok(IdleMetricsSample {
                user_idle_seconds: 0,
                cpu_percent: Some(2),
                net_kbps: Some(0),
            })
        }

        fn execute_idle_action(&self, _action: SmartIdleAction) -> Result<(), AppError> {
            Ok(())
        }
    }

    struct MockHygienePlatform;

    impl HygienePlatform for MockHygienePlatform {
        fn resolve_known_cache_targets(&self, _temp_min_age_hours: u32) -> Vec<KnownCacheSpec> {
            Vec::new()
        }
        fn delete_to_recycle_bin(&self, _path: &Path) -> DeleteStatus {
            DeleteStatus::Deleted
        }
        fn delete_batch_to_recycle_bin(&self, paths: &[PathBuf]) -> Vec<DeleteStatus> {
            vec![DeleteStatus::Deleted; paths.len()]
        }
        fn delete_permanently(&self, _path: &Path) -> DeleteStatus {
            DeleteStatus::Deleted
        }
        fn list_registry_run_entries(&self) -> Result<Vec<RawRegistryStartupEntry>, AppError> {
            Ok(Vec::new())
        }
        fn set_hkcu_run_value(&self, _n: &str, _c: &str, _e: bool) -> Result<(), AppError> {
            Ok(())
        }
        fn delete_hkcu_run_value(&self, _n: &str) -> Result<(), AppError> {
            Ok(())
        }
        fn startup_folders(&self) -> StartupFolders {
            StartupFolders {
                user_folder: None,
                common_folder: None,
            }
        }
        fn read_startup_approved(
            &self,
            _scope: StartupApprovedScope,
        ) -> Result<HashMap<String, Vec<u8>>, AppError> {
            Ok(HashMap::new())
        }
        fn write_hkcu_startup_approved(
            &self,
            _scope: StartupApprovedScope,
            _v: &str,
            _b: &[u8],
        ) -> Result<(), AppError> {
            Ok(())
        }
        fn delete_hkcu_startup_approved(
            &self,
            _scope: StartupApprovedScope,
            _v: &str,
        ) -> Result<(), AppError> {
            Ok(())
        }
    }

    #[derive(Clone)]
    struct FakeProc {
        pid: u32,
        parent_pid: Option<u32>,
        name: String,
        creation_time: String,
        priority: ProcessPriority,
        tamed: bool,
    }

    struct MockProcessesPlatform {
        procs: Mutex<HashMap<u32, FakeProc>>,
        tame_count: AtomicUsize,
        untame_count: AtomicUsize,
    }

    impl MockProcessesPlatform {
        fn new(initial: Vec<FakeProc>) -> Self {
            let map = initial.into_iter().map(|p| (p.pid, p)).collect();
            Self {
                procs: Mutex::new(map),
                tame_count: AtomicUsize::new(0),
                untame_count: AtomicUsize::new(0),
            }
        }

        fn get(&self, pid: u32) -> Option<FakeProc> {
            self.procs.lock().unwrap().get(&pid).cloned()
        }

        fn replace_pid(&self, proc: FakeProc) {
            self.procs.lock().unwrap().insert(proc.pid, proc);
        }
    }

    impl ProcessesPlatform for MockProcessesPlatform {
        fn list_processes(&self) -> Result<RawProcessBatch, AppError> {
            let procs = self
                .procs
                .lock()
                .unwrap()
                .values()
                .map(|p| RawProcessInfo {
                    pid: p.pid,
                    parent_pid: p.parent_pid,
                    name: p.name.clone(),
                    exe_path: Some(format!(r"C:\Apps\{}", p.name)),
                    command_line: None,
                    creation_time: Some(p.creation_time.clone()),
                    cpu_tenths: 5,
                    memory_kb: 1024,
                    io_bytes_per_sec: 0.0,
                    priority: Some(p.priority),
                    access_limited: false,
                })
                .collect();
            Ok(RawProcessBatch {
                processes: procs,
                io_ready: true,
            })
        }

        fn inspect_process(&self, pid: u32) -> Result<Option<RawProcessInfo>, AppError> {
            Ok(self.get(pid).map(|p| RawProcessInfo {
                pid: p.pid,
                parent_pid: p.parent_pid,
                name: p.name.clone(),
                exe_path: Some(format!(r"C:\Apps\{}", p.name)),
                command_line: None,
                creation_time: Some(p.creation_time),
                cpu_tenths: 5,
                memory_kb: 1024,
                io_bytes_per_sec: 0.0,
                priority: Some(p.priority),
                access_limited: false,
            }))
        }

        fn list_port_bindings(&self) -> Result<Vec<RawPortBinding>, AppError> {
            Ok(Vec::new())
        }

        fn terminate_process_verified(
            &self,
            _pid: u32,
            _v: &mut dyn FnMut(&PinnedProcessIdentity) -> Result<(), AppError>,
        ) -> Result<String, AppError> {
            Err(AppError::unavailable("unused"))
        }

        fn request_close_verified(
            &self,
            _pid: u32,
            _validator: &mut dyn FnMut(&PinnedProcessIdentity) -> Result<(), AppError>,
        ) -> Result<String, AppError> {
            unimplemented!("closing apps is not part of these tests")
        }

        fn is_process_running(
            &self,
            _pid: u32,
            _expected_creation_time: Option<&str>,
        ) -> Result<bool, AppError> {
            unimplemented!("closing apps is not part of these tests")
        }

        fn set_process_priority_verified(
            &self,
            _pid: u32,
            _priority: ProcessPriority,
            _v: &mut dyn FnMut(&PinnedProcessIdentity) -> Result<(), AppError>,
        ) -> Result<(String, Option<ProcessPriority>), AppError> {
            Err(AppError::unavailable("unused"))
        }

        fn tame_process_verified(
            &self,
            pid: u32,
            validator: &mut dyn FnMut(&PinnedProcessIdentity) -> Result<(), AppError>,
        ) -> Result<TameApplyOutcome, AppError> {
            let mut map = self.procs.lock().unwrap();
            let Some(proc) = map.get_mut(&pid) else {
                return Err(AppError::user(
                    ErrorCode::ProcessNotFound,
                    format!("Process (PID {pid}) is no longer running."),
                ));
            };
            let identity = PinnedProcessIdentity {
                pid: proc.pid,
                name: proc.name.clone(),
                exe_path: Some(format!(r"C:\Apps\{}", proc.name)),
                creation_time: Some(proc.creation_time.clone()),
                is_self_descendant: false,
            };
            validator(&identity)?;
            let prev = proc.priority;
            proc.priority = ProcessPriority::Idle;
            proc.tamed = true;
            self.tame_count.fetch_add(1, Ordering::SeqCst);
            Ok(TameApplyOutcome {
                process_name: proc.name.clone(),
                creation_time: Some(proc.creation_time.clone()),
                previous_priority: Some(prev),
                previous_memory_priority: Some(5),
                memory_priority_applied: true,
            })
        }

        fn untame_process_verified(
            &self,
            pid: u32,
            resolve_restore: &mut dyn FnMut(
                &PinnedProcessIdentity,
            ) -> Result<UntameRestoreSpec, AppError>,
        ) -> Result<UntameOutcome, AppError> {
            let mut map = self.procs.lock().unwrap();
            let Some(proc) = map.get_mut(&pid) else {
                return Err(AppError::user(
                    ErrorCode::ProcessNotFound,
                    format!("Process (PID {pid}) is no longer running."),
                ));
            };
            let identity = PinnedProcessIdentity {
                pid: proc.pid,
                name: proc.name.clone(),
                exe_path: Some(format!(r"C:\Apps\{}", proc.name)),
                creation_time: Some(proc.creation_time.clone()),
                is_self_descendant: false,
            };
            let spec = resolve_restore(&identity)?;
            if let Some(prev) = spec.previous_priority {
                proc.priority = prev;
            }
            proc.tamed = false;
            self.untame_count.fetch_add(1, Ordering::SeqCst);
            Ok(UntameOutcome {
                process_name: proc.name.clone(),
                creation_time: Some(proc.creation_time.clone()),
                priority_restored: true,
            })
        }

        fn query_file_locks(&self, _file_paths: &[String]) -> Result<Vec<RawLockHolder>, AppError> {
            Ok(Vec::new())
        }

        fn reveal_path_in_explorer(&self, _path: &Path) -> Result<(), AppError> {
            Ok(())
        }
    }

    struct SessionHarness {
        dir: TempDir,
        runtime: Option<AppRuntime>,
        power_platform: Arc<MockPowerPlatform>,
        processes_platform: Arc<MockProcessesPlatform>,
    }

    impl SessionHarness {
        fn build(
            config: Option<AppConfig>,
            power_platform: Arc<MockPowerPlatform>,
            procs: Vec<FakeProc>,
            seed_active_session: Option<&[u8]>,
        ) -> Self {
            let dir = TempDir::new().unwrap();
            if let Some(cfg) = config {
                ConfigStore::new(dir.path().join("config.json"))
                    .save(&cfg)
                    .unwrap();
            }
            if let Some(bytes) = seed_active_session {
                fs::write(dir.path().join("active-session.json"), bytes).unwrap();
            }
            let processes_platform = Arc::new(MockProcessesPlatform::new(procs));
            let runtime = Self::create_runtime(
                dir.path(),
                Arc::clone(&power_platform),
                Arc::clone(&processes_platform),
            );
            Self {
                dir,
                runtime: Some(runtime),
                power_platform,
                processes_platform,
            }
        }

        fn create_runtime(
            dir: &Path,
            power_platform: Arc<MockPowerPlatform>,
            processes_platform: Arc<MockProcessesPlatform>,
        ) -> AppRuntime {
            let loaded = ConfigStore::new(dir.join("config.json"))
                .load_or_init()
                .unwrap();
            let monitor = Arc::new(MonitorModule::with_config(loaded.config.monitor.clone()));
            let power = Arc::new(PowerModule::with_platform_and_config(
                power_platform as Arc<dyn PowerPlatform>,
                loaded.config.power.clone(),
            ));
            let processes = Arc::new(ProcessesModule::with_platform(
                processes_platform as Arc<dyn ProcessesPlatform>,
                99_999,
            ));
            let hygiene = Arc::new(HygieneModule::with_platform(
                Arc::new(MockHygienePlatform) as Arc<dyn HygienePlatform>,
                HygieneConfig::default(),
                dir.to_path_buf(),
            ));
            AppRuntime::initialize_with_modules(dir, monitor, power, processes, hygiene).unwrap()
        }

        fn rt(&self) -> &AppRuntime {
            self.runtime.as_ref().unwrap()
        }

        fn restart(&mut self) {
            if let Some(rt) = self.runtime.take() {
                rt.shutdown();
            }
            self.runtime = Some(Self::create_runtime(
                self.dir.path(),
                Arc::clone(&self.power_platform),
                Arc::clone(&self.processes_platform),
            ));
        }
    }

    impl Drop for SessionHarness {
        fn drop(&mut self) {
            if let Some(rt) = self.runtime.take() {
                rt.shutdown();
            }
        }
    }

    fn sample_proc(pid: u32, name: &str, ct: &str) -> FakeProc {
        FakeProc {
            pid,
            parent_pid: None,
            name: name.to_string(),
            creation_time: ct.to_string(),
            priority: ProcessPriority::Normal,
            tamed: false,
        }
    }

    #[test]
    fn start_and_end_focus_game_battery_present_restore_baseline_and_single_audit() {
        let h = SessionHarness::build(
            None,
            Arc::new(MockPowerPlatform::standard()),
            vec![sample_proc(101, "discord.exe", "1001")],
            None,
        );
        // Configure discord for focus only.
        h.rt()
            .persist_session_profiles(SessionProfilesConfig {
                focus: SessionModeProfileConfig {
                    tame_apps: vec!["discord".to_string()],
                },
                ..Default::default()
            })
            .unwrap();
        let audit_before = h.rt().list_audit_entries(50).unwrap().len();

        // Focus: HighPerformance + KeepAwake On + FPS Off + tame discord
        let started = h.rt().start_session_mode(SessionModeId::Focus).unwrap();
        assert_eq!(started.session.status, SessionStatus::Active);
        assert_eq!(started.session.mode, Some(SessionModeId::Focus));
        assert_eq!(h.power_platform.active_guid(), GUID_HIGH_PERFORMANCE);
        assert!(h.rt().power().snapshot().unwrap().keep_awake.active);
        assert!(h.processes_platform.get(101).unwrap().tamed);
        assert!(h.dir.path().join("active-session.json").exists());
        // Exactly ONE session.start audit entry added (no duplicate forward entries).
        let entries_after_start = h.rt().list_audit_entries(50).unwrap();
        assert_eq!(entries_after_start.len(), audit_before + 1);
        assert_eq!(entries_after_start[0].module, "session");
        assert_eq!(entries_after_start[0].action, "session.start");
        assert!(entries_after_start[0].undo_action.is_none());

        let ended = h.rt().end_session_mode().unwrap();
        assert_eq!(ended.session.status, SessionStatus::Idle);
        assert!(!h.dir.path().join("active-session.json").exists());
        assert_eq!(h.power_platform.active_guid(), GUID_BALANCED);
        assert!(!h.rt().power().snapshot().unwrap().keep_awake.active);
        assert!(!h.processes_platform.get(101).unwrap().tamed);
        assert_eq!(ended.restored_count, 3);
        let entries_after_end = h.rt().list_audit_entries(50).unwrap();
        assert_eq!(entries_after_end.len(), audit_before + 2);
        assert_eq!(entries_after_end[0].action, "session.end");

        // Game: HighPerformance + KeepAwake On + FPS On
        let game = h.rt().start_session_mode(SessionModeId::Game).unwrap();
        assert_eq!(game.session.mode, Some(SessionModeId::Game));
        assert_eq!(h.power_platform.active_guid(), GUID_HIGH_PERFORMANCE);
        assert!(h.rt().bootstrap().unwrap().config.monitor.fps_enabled);
        let game_end = h.rt().end_session_mode().unwrap();
        assert_eq!(game_end.session.status, SessionStatus::Idle);
        assert_eq!(h.power_platform.active_guid(), GUID_BALANCED);
        assert!(!h.rt().bootstrap().unwrap().config.monitor.fps_enabled);

        // Battery: PowerSaver + KeepAwake Off + FPS Off
        let battery = h.rt().start_session_mode(SessionModeId::Battery).unwrap();
        assert_eq!(battery.session.mode, Some(SessionModeId::Battery));
        assert_eq!(h.power_platform.active_guid(), GUID_POWER_SAVER);
        assert!(!h.rt().power().snapshot().unwrap().keep_awake.active);
        h.rt().end_session_mode().unwrap();
        assert_eq!(h.power_platform.active_guid(), GUID_BALANCED);

        // Present: leaves PowerPlan untouched, KeepAwake On, FPS Off
        let switches_before_present = h.power_platform.switch_count();
        let present = h.rt().start_session_mode(SessionModeId::Present).unwrap();
        assert!(
            present
                .session
                .knobs
                .iter()
                .all(|k| k.kind != SessionKnobKind::PowerPlan),
            "Present mode must leave PowerPlan unmanaged"
        );
        assert_eq!(h.power_platform.switch_count(), switches_before_present);
        assert!(h.rt().power().snapshot().unwrap().keep_awake.active);
        h.rt().end_session_mode().unwrap();
        assert!(!h.rt().power().snapshot().unwrap().keep_awake.active);
        assert_eq!(h.power_platform.switch_count(), switches_before_present);
    }

    #[test]
    fn start_same_active_mode_is_idempotent_no_op() {
        let h = SessionHarness::build(None, Arc::new(MockPowerPlatform::standard()), vec![], None);
        let first = h.rt().start_session_mode(SessionModeId::Focus).unwrap();
        let audit_count = h.rt().list_audit_entries(20).unwrap().len();
        let switches = h.power_platform.switch_count();

        let second = h.rt().start_session_mode(SessionModeId::Focus).unwrap();
        assert_eq!(second.session, first.session);
        assert!(second.summary.contains("already active"));
        assert_eq!(h.rt().list_audit_entries(20).unwrap().len(), audit_count);
        assert_eq!(h.power_platform.switch_count(), switches);
    }

    #[test]
    fn direct_mode_switch_preserves_original_baseline_and_rolls_back_unmanaged_knobs() {
        // Review Focus #1: Device has Balanced + HighPerformance (no PowerSaver).
        // Balanced -> focus (High Perf) -> battery (Balanced) -> off must recognize
        // Balanced is already back at original baseline (undo_action = None) and perform
        // zero redundant switches on end_session_mode.
        let power_platform = Arc::new(MockPowerPlatform::with_plans(
            vec![
                RawPowerPlan {
                    guid: GUID_BALANCED.to_string(),
                    name: "Balanced".to_string(),
                    is_active: true,
                },
                RawPowerPlan {
                    guid: GUID_HIGH_PERFORMANCE.to_string(),
                    name: "High Performance".to_string(),
                    is_active: false,
                },
            ],
            GUID_BALANCED,
        ));
        let h = SessionHarness::build(
            None,
            Arc::clone(&power_platform),
            vec![sample_proc(201, "slack.exe", "2001")],
            None,
        );
        h.rt()
            .persist_session_profiles(SessionProfilesConfig {
                focus: SessionModeProfileConfig {
                    tame_apps: vec!["slack".to_string()],
                },
                ..Default::default()
            })
            .unwrap();

        h.rt().start_session_mode(SessionModeId::Focus).unwrap();
        assert_eq!(power_platform.active_guid(), GUID_HIGH_PERFORMANCE);
        assert!(h.processes_platform.get(201).unwrap().tamed);

        // Switch focus -> battery:
        // - unmanaged tame:slack must be rolled back immediately!
        // - PowerPlan moves High Perf -> Balanced (original baseline!) => undo_action MUST be None.
        let battery = h.rt().start_session_mode(SessionModeId::Battery).unwrap();
        assert_eq!(battery.session.mode, Some(SessionModeId::Battery));
        assert!(!h.processes_platform.get(201).unwrap().tamed);
        assert_eq!(power_platform.active_guid(), GUID_BALANCED);
        let plan_knob = battery
            .session
            .knobs
            .iter()
            .find(|k| k.kind == SessionKnobKind::PowerPlan)
            .unwrap();
        assert!(
            plan_knob.undo_action.is_none(),
            "Returning to original baseline plan during direct switch must clear undo_action"
        );

        let switches_before_end = power_platform.switch_count();
        h.rt().end_session_mode().unwrap();
        assert_eq!(power_platform.active_guid(), GUID_BALANCED);
        assert_eq!(
            power_platform.switch_count(),
            switches_before_end,
            "Ending battery mode must not redundantly switch PowerPlan"
        );

        // Switch game -> present: PowerPlan is unmanaged by present so it must roll back immediately.
        h.rt().start_session_mode(SessionModeId::Game).unwrap();
        assert_eq!(power_platform.active_guid(), GUID_HIGH_PERFORMANCE);
        assert!(h.rt().bootstrap().unwrap().config.monitor.fps_enabled);

        let present = h.rt().start_session_mode(SessionModeId::Present).unwrap();
        assert_eq!(present.session.mode, Some(SessionModeId::Present));
        assert_eq!(
            power_platform.active_guid(),
            GUID_BALANCED,
            "Switching game -> present must roll back PowerPlan immediately"
        );
        assert!(!h.rt().bootstrap().unwrap().config.monitor.fps_enabled);
        let ka_knob = present
            .session
            .knobs
            .iter()
            .find(|k| k.kind == SessionKnobKind::KeepAwake)
            .unwrap();
        assert_eq!(ka_knob.undo_action, Some(UndoAction::StopKeepAwake));

        h.rt().end_session_mode().unwrap();
        assert!(!h.rt().power().snapshot().unwrap().keep_awake.active);
    }

    #[test]
    fn preexisting_timed_or_display_off_keep_awake_is_overwritten_and_restored_on_end() {
        let h = SessionHarness::build(None, Arc::new(MockPowerPlatform::standard()), vec![], None);

        // Pre-existing Timed (30m) Keep Awake with display OFF.
        h.rt().start_keep_awake(Some(30), false).unwrap();
        let before = h.rt().power().snapshot().unwrap().keep_awake;
        assert!(before.active);
        assert_eq!(before.mode, KeepAwakeMode::Timed);
        assert!(!before.keep_display_on);

        // Focus overwrites it with Indefinite (display ON) and stores StartKeepAwake undo.
        let focus = h.rt().start_session_mode(SessionModeId::Focus).unwrap();
        let after_start = h.rt().power().snapshot().unwrap().keep_awake;
        assert!(after_start.active);
        assert_eq!(after_start.mode, KeepAwakeMode::Indefinite);
        assert!(after_start.keep_display_on);

        let ka_knob = focus
            .session
            .knobs
            .iter()
            .find(|k| k.kind == SessionKnobKind::KeepAwake)
            .unwrap();
        match &ka_knob.undo_action {
            Some(UndoAction::StartKeepAwake {
                duration_minutes: Some(mins),
                keep_display_on: false,
            }) => {
                assert!(
                    (29..=30).contains(mins),
                    "expected ~30m remaining, got {mins}"
                );
            }
            other => panic!("expected StartKeepAwake undo action, got {other:?}"),
        }

        // Ending Focus restores the timed display-off Keep Awake baseline!
        h.rt().end_session_mode().unwrap();
        let restored = h.rt().power().snapshot().unwrap().keep_awake;
        assert!(restored.active);
        assert_eq!(restored.mode, KeepAwakeMode::Timed);
        assert!(!restored.keep_display_on);
    }

    #[test]
    fn manual_override_wins_for_power_keep_awake_fps_and_audit_undo() {
        let h = SessionHarness::build(None, Arc::new(MockPowerPlatform::standard()), vec![], None);
        h.rt().start_session_mode(SessionModeId::Game).unwrap();
        assert_eq!(h.power_platform.active_guid(), GUID_HIGH_PERFORMANCE);
        assert!(h.rt().power().snapshot().unwrap().keep_awake.active);
        assert!(h.rt().bootstrap().unwrap().config.monitor.fps_enabled);

        // Review Focus #2: Changing non-FPS MonitorConfig field must NOT override FpsTracking.
        let mut non_fps_cfg = h.rt().bootstrap().unwrap().config.monitor;
        non_fps_cfg.sample_interval_ms = 2000;
        h.rt().persist_monitor_config(non_fps_cfg).unwrap();
        let after_non_fps = h.rt().session_state();
        let fps_knob = after_non_fps
            .knobs
            .iter()
            .find(|k| k.kind == SessionKnobKind::FpsTracking)
            .unwrap();
        assert_eq!(fps_knob.status, SessionKnobStatus::Applied);
        assert_eq!(
            fps_knob.undo_action,
            Some(UndoAction::SetFpsTracking { enabled: false })
        );

        // Updating Smart Idle must NOT override KeepAwake.
        let mut smart_idle_cfg = h.rt().bootstrap().unwrap().config.power.smart_idle;
        smart_idle_cfg.enabled = !smart_idle_cfg.enabled;
        h.rt().update_smart_idle(smart_idle_cfg).unwrap();
        let after_smart_idle = h.rt().session_state();
        let ka_knob = after_smart_idle
            .knobs
            .iter()
            .find(|k| k.kind == SessionKnobKind::KeepAwake)
            .unwrap();
        assert_eq!(ka_knob.status, SessionKnobStatus::Applied);
        assert_eq!(ka_knob.undo_action, Some(UndoAction::StopKeepAwake));

        // Manually switch PowerPlan -> Power Saver (marks PowerPlan Overridden).
        h.rt().switch_power_plan(GUID_POWER_SAVER).unwrap();
        // Manually stop KeepAwake (marks KeepAwake Overridden).
        h.rt().stop_keep_awake().unwrap();
        // Manually disable FPS via persist_monitor_config -> marks FpsTracking Overridden.
        let mut fps_off_cfg = h.rt().bootstrap().unwrap().config.monitor;
        fps_off_cfg.fps_enabled = false;
        h.rt().persist_monitor_config(fps_off_cfg).unwrap();

        let state = h.rt().session_state();
        for kind in [
            SessionKnobKind::PowerPlan,
            SessionKnobKind::KeepAwake,
            SessionKnobKind::FpsTracking,
        ] {
            let knob = state.knobs.iter().find(|k| k.kind == kind).unwrap();
            assert_eq!(knob.status, SessionKnobStatus::Overridden);
            assert!(knob.undo_action.is_none());
        }

        // End Session must preserve ALL 3 manual overrides!
        let ended = h.rt().end_session_mode().unwrap();
        assert_eq!(ended.preserved_override_count, 3);
        assert_eq!(ended.restored_count, 0);
        assert_eq!(h.power_platform.active_guid(), GUID_POWER_SAVER);
        assert!(!h.rt().power().snapshot().unwrap().keep_awake.active);
        assert!(!h.rt().bootstrap().unwrap().config.monitor.fps_enabled);

        // Also test Audit Log Undo marking an active session knob overridden.
        // Switch plan manually before session so we have an undoable plan.switch audit entry.
        h.rt().switch_power_plan(GUID_BALANCED).unwrap();
        let plan_audit = h.rt().list_audit_entries(1).unwrap()[0].clone();
        h.rt().start_session_mode(SessionModeId::Focus).unwrap();
        assert_eq!(h.power_platform.active_guid(), GUID_HIGH_PERFORMANCE);
        // Undo the earlier plan.switch -> switches back to PowerSaver and overrides Focus's PowerPlan knob.
        h.rt().undo_audit_entry(&plan_audit.id).unwrap();
        assert_eq!(h.power_platform.active_guid(), GUID_POWER_SAVER);
        let after_undo = h.rt().session_state();
        let plan_knob = after_undo
            .knobs
            .iter()
            .find(|k| k.kind == SessionKnobKind::PowerPlan)
            .unwrap();
        assert_eq!(plan_knob.status, SessionKnobStatus::Overridden);

        h.rt().end_session_mode().unwrap();
        assert_eq!(h.power_platform.active_guid(), GUID_POWER_SAVER);
    }

    #[test]
    fn manual_untame_partial_vs_full_pid_override() {
        // Review Focus #3: Focus tames PIDs [101, 102]; user untames 101 only ->
        // end_session_mode must still restore 102 without touching 101.
        // In a second run, untaming both flips the knob to Overridden.
        let h = SessionHarness::build(
            None,
            Arc::new(MockPowerPlatform::standard()),
            vec![
                sample_proc(101, "discord.exe", "1001"),
                sample_proc(102, "discord.exe", "1002"),
            ],
            None,
        );
        h.rt()
            .persist_session_profiles(SessionProfilesConfig {
                focus: SessionModeProfileConfig {
                    tame_apps: vec!["discord".to_string()],
                },
                ..Default::default()
            })
            .unwrap();

        h.rt().start_session_mode(SessionModeId::Focus).unwrap();
        assert!(h.processes_platform.get(101).unwrap().tamed);
        assert!(h.processes_platform.get(102).unwrap().tamed);

        // Manually untame only PID 101.
        h.rt()
            .set_process_tamed(101, "discord.exe", Some("1001"), false, false)
            .unwrap();
        assert!(!h.processes_platform.get(101).unwrap().tamed);
        assert!(h.processes_platform.get(102).unwrap().tamed);

        let mid = h.rt().session_state();
        let tame_knob = mid
            .knobs
            .iter()
            .find(|k| k.kind == SessionKnobKind::TameApps)
            .unwrap();
        assert_eq!(tame_knob.status, SessionKnobStatus::Applied);
        match &tame_knob.undo_action {
            Some(UndoAction::UntameProcesses { targets, .. }) => {
                assert_eq!(targets.len(), 1);
                assert_eq!(targets[0].pid, 102);
            }
            other => panic!("expected remaining target [102], got {other:?}"),
        }

        let untames_before_end = h.processes_platform.untame_count.load(Ordering::SeqCst);
        h.rt().end_session_mode().unwrap();
        assert!(!h.processes_platform.get(102).unwrap().tamed);
        assert_eq!(
            h.processes_platform.untame_count.load(Ordering::SeqCst),
            untames_before_end + 1,
            "end_session_mode must untame only PID 102, not already-untamed PID 101"
        );

        // Second run: untame both via tame_processes_by_name(..., false) -> Overridden.
        h.rt().start_session_mode(SessionModeId::Focus).unwrap();
        h.rt().tame_processes_by_name("discord", false).unwrap();
        let after_full = h.rt().session_state();
        let tame_knob = after_full
            .knobs
            .iter()
            .find(|k| k.kind == SessionKnobKind::TameApps)
            .unwrap();
        assert_eq!(tame_knob.status, SessionKnobStatus::Overridden);
        assert!(tame_knob.undo_action.is_none());
        let ended = h.rt().end_session_mode().unwrap();
        assert_eq!(ended.preserved_override_count, 1);
    }

    #[test]
    fn modern_standby_and_disabled_modules_skip_honestly_and_all_disabled_returns_error() {
        // Modern Standby: only Balanced plan exists.
        let standby_power = Arc::new(MockPowerPlatform::with_plans(
            vec![RawPowerPlan {
                guid: GUID_BALANCED.to_string(),
                name: "Balanced".to_string(),
                is_active: true,
            }],
            GUID_BALANCED,
        ));
        let mut cfg = AppConfig::default();
        cfg.modules.monitor = false;
        cfg.modules.processes = false;
        cfg.sessions.focus.tame_apps = vec!["discord".to_string()];

        let h = SessionHarness::build(Some(cfg), standby_power, vec![], None);
        let res = h.rt().start_session_mode(SessionModeId::Focus).unwrap();
        assert_eq!(res.session.status, SessionStatus::Active);

        let plan_knob = res
            .session
            .knobs
            .iter()
            .find(|k| k.kind == SessionKnobKind::PowerPlan)
            .unwrap();
        assert_eq!(plan_knob.status, SessionKnobStatus::Skipped);
        let fps_knob = res
            .session
            .knobs
            .iter()
            .find(|k| k.kind == SessionKnobKind::FpsTracking)
            .unwrap();
        assert_eq!(fps_knob.status, SessionKnobStatus::Skipped);
        let tame_knob = res
            .session
            .knobs
            .iter()
            .find(|k| k.kind == SessionKnobKind::TameApps)
            .unwrap();
        assert_eq!(tame_knob.status, SessionKnobStatus::Skipped);
        // Monitor and Processes must remain disabled (Zero-Cost invariant).
        assert!(!h.rt().bootstrap().unwrap().config.modules.monitor);
        assert!(!h.rt().bootstrap().unwrap().config.modules.processes);
        h.rt().end_session_mode().unwrap();

        // Disable Power too -> zero knobs can apply/match -> must return Err and stay Idle!
        h.rt().set_module_enabled(ModuleId::Power, false).unwrap();
        let err = h.rt().start_session_mode(SessionModeId::Focus).unwrap_err();
        assert_eq!(err.code, ErrorCode::ModuleDisabled);
        assert_eq!(h.rt().session_state().status, SessionStatus::Idle);
        assert!(!h.dir.path().join("active-session.json").exists());
    }

    #[test]
    fn active_session_write_failure_rolls_back_applied_knobs_and_individual_os_error_warns_best_effort()
     {
        let power_platform = Arc::new(MockPowerPlatform::standard());
        // 1. Single OS knob error (Group Policy rejects High Performance) -> best-effort skip + warning.
        *power_platform.fail_switch_guid.lock().unwrap() = Some(GUID_HIGH_PERFORMANCE.to_string());
        let h = SessionHarness::build(None, Arc::clone(&power_platform), vec![], None);

        let res = h.rt().start_session_mode(SessionModeId::Focus).unwrap();
        assert_eq!(res.session.status, SessionStatus::Active);
        assert!(
            !res.warnings.is_empty(),
            "failed PowerPlan knob must produce a warning"
        );
        let plan_knob = res
            .session
            .knobs
            .iter()
            .find(|k| k.kind == SessionKnobKind::PowerPlan)
            .unwrap();
        assert_eq!(plan_knob.status, SessionKnobStatus::Skipped);
        assert!(h.rt().power().snapshot().unwrap().keep_awake.active);
        h.rt().end_session_mode().unwrap();

        // 2. Make active-session.json a directory so atomic persistence fails -> applied knobs MUST roll back!
        *power_platform.fail_switch_guid.lock().unwrap() = None;
        fs::create_dir(h.dir.path().join("active-session.json")).unwrap();
        let err = h.rt().start_session_mode(SessionModeId::Focus).unwrap_err();
        assert!(
            matches!(err.code, ErrorCode::ConfigIo | ErrorCode::PathNotAllowed),
            "expected ConfigIo or PathNotAllowed, got {:?}",
            err.code
        );
        assert_eq!(h.rt().session_state().status, SessionStatus::Idle);
        assert_eq!(
            power_platform.active_guid(),
            GUID_BALANCED,
            "PowerPlan must roll back when active-session.json persistence fails"
        );
        assert!(
            !h.rt().power().snapshot().unwrap().keep_awake.active,
            "KeepAwake must roll back when active-session.json persistence fails"
        );
    }

    #[test]
    fn startup_crash_recovery_reconciles_ephemeral_and_reused_pids_and_supports_restore_dismiss_and_manual_auto_resolve()
     {
        // Review Focus #4:
        // Case A: Ephemeral KeepAwake + reused PID + already-restored PowerPlan => 0 restorable knobs => silent Idle + file deleted.
        let power_platform = Arc::new(MockPowerPlatform::standard());
        let mut h = SessionHarness::build(
            None,
            Arc::clone(&power_platform),
            vec![sample_proc(501, "discord.exe", "9999")], // creation_time changed from 5001 -> 9999!
            None,
        );
        let stale_session = serde_json::json!({
            "schemaVersion": 1,
            "mode": "focus",
            "startedAt": "2026-12-15T10:00:00Z",
            "knobs": [
                {
                    "id": "power_plan",
                    "kind": "power_plan",
                    "label": "Power plan",
                    "targetSummary": "High Performance",
                    "status": "applied",
                    "detail": null,
                    "undoAction": {
                        "kind": "switch_power_plan",
                        "planGuid": GUID_BALANCED,
                        "planName": "Balanced"
                    }
                },
                {
                    "id": "keep_awake",
                    "kind": "keep_awake",
                    "label": "Keep Awake",
                    "targetSummary": "On (display awake)",
                    "status": "applied",
                    "detail": null,
                    "undoAction": { "kind": "stop_keep_awake" }
                },
                {
                    "id": "tame:discord",
                    "kind": "tame_apps",
                    "label": "Efficiency mode: discord",
                    "targetSummary": "1 process",
                    "status": "applied",
                    "detail": null,
                    "undoAction": {
                        "kind": "untame_processes",
                        "targetName": "discord.exe",
                        "targets": [
                            { "pid": 501, "processName": "discord.exe", "creationTime": "5001" }
                        ]
                    }
                }
            ]
        });
        fs::write(
            h.dir.path().join("active-session.json"),
            serde_json::to_vec_pretty(&stale_session).unwrap(),
        )
        .unwrap();
        h.restart();
        assert_eq!(h.rt().session_state().status, SessionStatus::Idle);
        assert!(
            !h.dir.path().join("active-session.json").exists(),
            "Zero-restorable recovered session must be cleaned up silently"
        );

        // Case B: Persistent PowerPlan (still HighPerf) + live PID 502 + StartKeepAwake (ephemeral -> cleared)
        // => Recovered; end_session_mode restores PowerPlan + PID 502 cleanly.
        h.processes_platform
            .replace_pid(sample_proc(502, "slack.exe", "5002"));
        h.rt()
            .persist_session_profiles(SessionProfilesConfig {
                focus: SessionModeProfileConfig {
                    tame_apps: vec!["slack".to_string()],
                },
                ..Default::default()
            })
            .unwrap();
        h.rt().start_keep_awake(Some(20), false).unwrap();
        h.rt().start_session_mode(SessionModeId::Focus).unwrap();
        assert_eq!(power_platform.active_guid(), GUID_HIGH_PERFORMANCE);
        // Simulate restart without ending session (shutdown keeps active-session.json intact).
        h.restart();

        let rec = h.rt().session_state();
        assert_eq!(rec.status, SessionStatus::Recovered);
        assert_eq!(rec.mode, Some(SessionModeId::Focus));
        let ka = rec
            .knobs
            .iter()
            .find(|k| k.kind == SessionKnobKind::KeepAwake)
            .unwrap();
        assert!(
            ka.undo_action.is_none(),
            "StartKeepAwake must reconcile as ephemeral on startup"
        );
        assert_eq!(
            h.rt().bootstrap().unwrap().session.status,
            SessionStatus::Recovered
        );

        let restored = h.rt().end_session_mode().unwrap();
        assert_eq!(restored.session.status, SessionStatus::Idle);
        assert_eq!(power_platform.active_guid(), GUID_BALANCED);
        assert!(!h.processes_platform.get(502).unwrap().tamed);
        assert!(!h.dir.path().join("active-session.json").exists());
        assert_eq!(
            h.rt().list_audit_entries(1).unwrap()[0].action,
            "session.recover_restore"
        );

        // Case C: Dismiss recovered session ("Keep Current State").
        h.rt().start_session_mode(SessionModeId::Game).unwrap();
        h.restart();
        assert_eq!(h.rt().session_state().status, SessionStatus::Recovered);
        let dismissed = h.rt().dismiss_recovered_session().unwrap();
        assert_eq!(dismissed.status, SessionStatus::Idle);
        assert!(!h.dir.path().join("active-session.json").exists());
        assert_eq!(power_platform.active_guid(), GUID_HIGH_PERFORMANCE);
        assert_eq!(
            h.rt().list_audit_entries(1).unwrap()[0].action,
            "session.recover_dismiss"
        );

        // Case D: Manual override during Recovered auto-resolves to Idle when last restorable knob is overridden!
        h.rt().switch_power_plan(GUID_BALANCED).unwrap();
        h.rt().set_fps_tracking(false).unwrap();
        h.rt().start_session_mode(SessionModeId::Battery).unwrap(); // Only PowerPlan changed (Balanced -> PowerSaver)
        h.restart();
        assert_eq!(h.rt().session_state().status, SessionStatus::Recovered);
        // User manually switches plan -> last restorable knob overridden -> auto-clears to Idle!
        h.rt().switch_power_plan(GUID_BALANCED).unwrap();
        assert_eq!(h.rt().session_state().status, SessionStatus::Idle);
        assert!(!h.dir.path().join("active-session.json").exists());
        assert_eq!(
            h.rt().list_audit_entries(1).unwrap()[0].action,
            "session.recover_resolved"
        );
    }

    #[test]
    fn corrupt_active_session_json_creates_backup_and_surfaces_notice_and_reparse_is_refused() {
        // Review Focus #5: Corrupt JSON creates timestamped backup + non-fatal notice.
        let h = SessionHarness::build(
            None,
            Arc::new(MockPowerPlatform::standard()),
            vec![],
            Some(b"{ broken active session json"),
        );
        let state = h.rt().session_state();
        assert_eq!(state.status, SessionStatus::Idle);
        assert!(
            state.notice.is_some(),
            "corrupt active-session.json must surface a non-fatal notice"
        );
        assert!(!h.dir.path().join("active-session.json").exists());
        let backups: Vec<_> = fs::read_dir(h.dir.path())
            .unwrap()
            .filter_map(Result::ok)
            .filter(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with("active-session.json.corrupt.")
            })
            .collect();
        assert_eq!(backups.len(), 1);
        assert_eq!(
            fs::read(backups[0].path()).unwrap(),
            b"{ broken active session json"
        );

        // Reparse/symlink guard check using ensure_not_reparse_metadata (and directory rejection on disk).
        let dir2 = TempDir::new().unwrap();
        fs::create_dir(dir2.path().join("active-session.json")).unwrap();
        let h2_power = Arc::new(MockPowerPlatform::standard());
        let h2_procs = Arc::new(MockProcessesPlatform::new(vec![]));
        let rt2 = SessionHarness::create_runtime(dir2.path(), h2_power, h2_procs);
        assert_eq!(rt2.session_state().status, SessionStatus::Idle);
        assert!(rt2.session_state().notice.is_some());
        assert!(
            dir2.path().join("active-session.json").is_dir(),
            "directory at active-session.json must not be deleted or overwritten"
        );
        rt2.shutdown();
    }

    #[test]
    fn concurrent_session_transitions_and_manual_overrides_never_deadlock() {
        let power_platform = Arc::new(MockPowerPlatform::with_plans(
            vec![
                RawPowerPlan {
                    guid: GUID_BALANCED.to_string(),
                    name: "Balanced".to_string(),
                    is_active: true,
                },
                RawPowerPlan {
                    guid: GUID_HIGH_PERFORMANCE.to_string(),
                    name: "High Performance".to_string(),
                    is_active: false,
                },
                RawPowerPlan {
                    guid: GUID_ULTIMATE_PERFORMANCE.to_string(),
                    name: "Ultimate Performance".to_string(),
                    is_active: false,
                },
                RawPowerPlan {
                    guid: GUID_POWER_SAVER.to_string(),
                    name: "Power Saver".to_string(),
                    is_active: false,
                },
            ],
            GUID_BALANCED,
        ));
        let h = SessionHarness::build(None, power_platform, vec![], None);
        let rt = h.rt().clone();
        let barrier = Arc::new(Barrier::new(3));
        let stop = Arc::new(AtomicBool::new(false));

        let rt1 = rt.clone();
        let b1 = Arc::clone(&barrier);
        let t1 = thread::spawn(move || {
            b1.wait();
            for mode in [
                SessionModeId::Focus,
                SessionModeId::Game,
                SessionModeId::Battery,
                SessionModeId::Present,
            ] {
                let _ = rt1.start_session_mode(mode);
            }
            let _ = rt1.end_session_mode();
        });

        let rt2 = rt.clone();
        let b2 = Arc::clone(&barrier);
        let stop2 = Arc::clone(&stop);
        let t2 = thread::spawn(move || {
            b2.wait();
            for _ in 0..8 {
                if stop2.load(Ordering::Acquire) {
                    break;
                }
                let _ = rt2.switch_power_plan(GUID_BALANCED);
                let _ = rt2.stop_keep_awake();
            }
        });

        let rt3 = rt.clone();
        let b3 = Arc::clone(&barrier);
        let t3 = thread::spawn(move || {
            b3.wait();
            for _ in 0..8 {
                let _ = rt3.set_fps_tracking(false);
                let _ = rt3.session_state();
            }
        });

        t1.join().unwrap();
        stop.store(true, Ordering::Release);
        t2.join().unwrap();
        t3.join().unwrap();

        // Final cleanup must succeed cleanly and keep disk consistent with memory.
        let ended = rt.end_session_mode().unwrap();
        assert_eq!(ended.session.status, SessionStatus::Idle);
        assert!(!h.dir.path().join("active-session.json").exists());
    }

    #[test]
    fn session_switch_rollback_syncs_in_memory_state_and_publishes_event() {
        let power_platform = Arc::new(MockPowerPlatform::standard());
        let mut cfg = AppConfig::default();
        cfg.sessions.focus.tame_apps = vec!["slack".to_string()];
        cfg.sessions.game.tame_apps = vec![];
        let h = SessionHarness::build(
            Some(cfg),
            Arc::clone(&power_platform),
            vec![sample_proc(701, "slack.exe", "7001")],
            None,
        );

        // Start Focus mode: applies power_plan (High Perf), keep_awake, and tame:slack.
        let started = h.rt().start_session_mode(SessionModeId::Focus).unwrap();
        assert_eq!(started.session.mode, Some(SessionModeId::Focus));
        assert!(
            started
                .session
                .knobs
                .iter()
                .any(|k| k.id == "tame:slack" && k.status == SessionKnobStatus::Applied)
        );
        assert!(h.processes_platform.get(701).unwrap().tamed);

        // 1. Force a checkpoint write failure during Focus -> Present switch.
        // Present does not manage `tame:slack` or `power_plan`, so both are undone before the
        // checkpoint fails, while `keep_awake` is carried and still restorable.
        let session_file = h.dir.path().join("active-session.json");
        fs::remove_file(&session_file).unwrap();
        fs::create_dir(&session_file).unwrap();

        let mut rx = h.rt().event_bus().subscribe();
        let err = h
            .rt()
            .start_session_mode(SessionModeId::Present)
            .unwrap_err();
        assert!(matches!(
            err.code,
            ErrorCode::ConfigIo | ErrorCode::PathNotAllowed
        ));
        assert!(!h.processes_platform.get(701).unwrap().tamed);

        let mut saw_session_changed = false;
        while let Ok(evt) = rx.try_recv() {
            if matches!(evt, CoreEvent::SessionStateChanged) {
                saw_session_changed = true;
            }
        }
        assert!(
            saw_session_changed,
            "switch rollback must publish CoreEvent::SessionStateChanged"
        );

        // In-memory session_state must drop unmanaged knobs already undone (`tame:slack`, `power_plan`)
        // and keep only the carried knobs (`keep_awake`, `fps_tracking`).
        let rolled_back = h.rt().session_state();
        assert_eq!(rolled_back.status, SessionStatus::Active);
        assert_eq!(rolled_back.mode, Some(SessionModeId::Focus));
        assert!(
            !rolled_back.knobs.iter().any(|k| k.id == "tame:slack"),
            "already-undone unmanaged knob must not remain in memory after rollback"
        );
        assert!(
            !rolled_back.knobs.iter().any(|k| k.id == "power_plan"),
            "already-undone power_plan knob must not remain in memory after rollback"
        );
        assert!(
            rolled_back
                .knobs
                .iter()
                .any(|k| k.id == "keep_awake" && k.undo_action.is_some())
        );

        // Restore writable active-session.json path and verify ending the session only undoes
        // the remaining knob (`keep_awake`), not the already-reverted `tame:slack` or `power_plan`.
        fs::remove_dir(&session_file).unwrap();
        let untames_before_end = h.processes_platform.untame_count.load(Ordering::SeqCst);
        let ended = h.rt().end_session_mode().unwrap();
        assert_eq!(ended.restored_count, 1);
        assert_eq!(
            h.processes_platform.untame_count.load(Ordering::SeqCst),
            untames_before_end
        );
        assert_eq!(ended.session.status, SessionStatus::Idle);

        // 2. Switch rollback with zero remaining restorable knobs syncs both disk and memory to Idle.
        let mut cfg2 = AppConfig::default();
        cfg2.modules.power = false;
        cfg2.modules.monitor = false;
        cfg2.sessions.focus.tame_apps = vec!["slack".to_string()];
        cfg2.sessions.present.tame_apps = vec![];
        let h2 = SessionHarness::build(
            Some(cfg2),
            Arc::new(MockPowerPlatform::standard()),
            vec![sample_proc(702, "slack.exe", "7002")],
            None,
        );
        let focus_only = h2.rt().start_session_mode(SessionModeId::Focus).unwrap();
        assert_eq!(focus_only.session.status, SessionStatus::Active);
        assert!(h2.dir.path().join("active-session.json").exists());

        // Switching to Present with Power and Monitor disabled undoes `tame:slack`, then hits the
        // zero-progress guard (applied_or_in_target == 0) and rolls back with 0 restorable knobs.
        let mut rx2 = h2.rt().event_bus().subscribe();
        let err2 = h2
            .rt()
            .start_session_mode(SessionModeId::Present)
            .unwrap_err();
        assert_eq!(err2.code, ErrorCode::ModuleDisabled);
        assert_eq!(h2.rt().session_state().status, SessionStatus::Idle);
        assert!(h2.rt().session_state().knobs.is_empty());
        assert!(!h2.dir.path().join("active-session.json").exists());

        let mut saw_idle_event = false;
        while let Ok(evt) = rx2.try_recv() {
            if matches!(evt, CoreEvent::SessionStateChanged) {
                saw_idle_event = true;
            }
        }
        assert!(
            saw_idle_event,
            "idle switch rollback must publish CoreEvent::SessionStateChanged"
        );
    }
}
