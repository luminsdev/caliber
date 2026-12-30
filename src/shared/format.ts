import type { BatteryTelemetry, ErrorCode, TameResult } from "@/shared/ipc";

export function formatBytes(bytes: number | null | undefined): string {
  if (bytes === null || bytes === undefined || bytes <= 0 || !Number.isFinite(bytes)) {
    return "0 B";
  }
  const units = ["B", "KB", "MB", "GB", "TB"];
  let value = bytes;
  let idx = 0;
  while (value >= 1024 && idx < units.length - 1) {
    value /= 1024;
    idx += 1;
  }
  const formatted = idx === 0 ? String(Math.round(value)) : value.toFixed(1);
  return `${formatted} ${units[idx]}`;
}

export function formatIoRate(
  bytesPerSec: number | null | undefined,
  ready = true,
): string {
  if (!ready) {
    return "—";
  }
  return `${formatBytes(bytesPerSec)}/s`;
}

export function formatMemoryKb(memoryKb: number): string {
  if (!Number.isFinite(memoryKb) || memoryKb <= 0) {
    return "0 KB";
  }
  if (memoryKb < 1024) {
    return `${Math.round(memoryKb)} KB`;
  }
  const mb = memoryKb / 1024;
  if (mb < 100) {
    return `${mb.toFixed(1)} MB`;
  }
  if (mb < 1024) {
    return `${Math.round(mb)} MB`;
  }
  const gb = mb / 1024;
  return `${gb.toFixed(2)} GB`;
}

export function formatCpuTenths(cpuTenths: number): string {
  if (!Number.isFinite(cpuTenths)) {
    return "0.0%";
  }
  const clamped = Math.max(0, Math.min(1000, cpuTenths));
  return `${(clamped / 10).toFixed(1)}%`;
}

export function formatTameSummary(
  result: TameResult,
  singlePid?: number,
): string {
  const skippedRestricted =
    result.skippedProtectedCount + result.skippedAccessDeniedCount;

  if (result.appliedCount === 0 && result.skippedAlreadyInStateCount > 0) {
    return result.tamed
      ? `All eligible ${result.targetName} processes are already in Efficiency mode.`
      : `All eligible ${result.targetName} processes are already in normal mode.`;
  }

  if (singlePid !== undefined && result.appliedCount === 1) {
    return result.tamed
      ? `Enabled Efficiency mode for ${result.targetName} (PID ${singlePid}).`
      : `Restored normal priority for ${result.targetName} (PID ${singlePid}).`;
  }

  const procWord = result.appliedCount === 1 ? "process" : "processes";
  const prefix = result.tamed
    ? `Enabled Efficiency mode for ${result.appliedCount} ${result.targetName} ${procWord}`
    : `Restored normal priority for ${result.appliedCount} ${result.targetName} ${procWord}`;

  const notes: string[] = [];
  if (skippedRestricted > 0) {
    notes.push(`${skippedRestricted} read-only/protected skipped`);
  }
  if (result.failedCount > 0) {
    notes.push(`${result.failedCount} failed`);
  }
  return notes.length > 0 ? `${prefix} (${notes.join(", ")}).` : `${prefix}.`;
}

export function formatPowerWatts(
  powerMw: number | null | undefined,
  options?: { compact?: boolean },
): string | null {
  if (powerMw === null || powerMw === undefined || !Number.isFinite(powerMw)) {
    return null;
  }
  const absTenths = Math.round(Math.abs(powerMw) / 100);
  const unit = options?.compact ? "W" : " W";
  if (absTenths === 0) {
    return `0.0${unit}`;
  }
  const sign = powerMw < 0 ? "-" : "+";
  return `${sign}${(absTenths / 10).toFixed(1)}${unit}`;
}

export function formatCapacityWh(
  mwh: number | null | undefined,
): string | null {
  if (mwh === null || mwh === undefined || !Number.isFinite(mwh) || mwh <= 0) {
    return null;
  }
  const tenths = Math.round(mwh / 100);
  return `${(tenths / 10).toFixed(1)} Wh`;
}

export function formatBatteryRuntime(
  seconds: number | null | undefined,
): string | null {
  if (
    seconds === null ||
    seconds === undefined ||
    !Number.isFinite(seconds) ||
    seconds <= 0
  ) {
    return null;
  }
  const totalMinutes = Math.floor(seconds / 60);
  if (totalMinutes < 1) {
    return "< 1m";
  }
  const hours = Math.floor(totalMinutes / 60);
  const minutes = totalMinutes % 60;
  return hours > 0 ? `${hours}h ${minutes}m` : `${minutes}m`;
}

export function formatBatteryPaletteBadge(
  battery: BatteryTelemetry | null | undefined,
): string | null {
  if (!battery || battery.availability === "not_present") {
    return null;
  }
  const pct =
    battery.chargePercent !== null ? `${battery.chargePercent}%` : null;
  const watts =
    battery.powerMw !== null && battery.powerMw !== 0
      ? formatPowerWatts(battery.powerMw, { compact: true })
      : null;

  if (watts && pct) {
    return `${watts} · ${pct}`;
  }
  if (watts) {
    return watts;
  }
  if (pct && battery.powerSource === "ac") {
    return `${pct} AC`;
  }
  return pct;
}

const ERROR_CODE_LABELS: Record<ErrorCode, string> = {
  invalid_input: "Invalid input",
  config_corrupt: "Corrupt config",
  config_unsupported_version: "Unsupported config",
  config_io: "Config I/O error",
  audit_io: "Audit log error",
  module_not_found: "Module not found",
  module_disabled: "Module disabled",
  module_start_failed: "Module start failed",
  module_stop_failed: "Module stop failed",
  shortcut_invalid: "Invalid shortcut",
  shortcut_conflict: "Shortcut conflict",
  power_api_failed: "Power API error",
  protected_process: "Protected process",
  process_not_found: "Process exited",
  path_not_allowed: "Path not allowed",
  cleanup_partial: "Partial cleanup",
  registry_error: "Registry error",
  permission_denied: "Permission denied",
  unavailable: "Unavailable",
  internal: "Internal error",
};

const AUDIT_MODULE_LABELS: Record<string, string> = {
  shell: "Shell",
  session: "Session",
  monitor: "Monitor",
  power: "Power",
  processes: "Processes",
  hygiene: "Hygiene",
};

const AUDIT_ACTION_LABELS: Record<string, string> = {
  "module.enable": "Enable module",
  "module.disable": "Disable module",
  "settings.update": "Update settings",
  "hotkey.update": "Update shortcut",
  "sign_in.enable": "Start at sign-in",
  "sign_in.disable": "Stop starting at sign-in",
  "keep_awake.start": "Start Keep Awake",
  "keep_awake.stop": "Stop Keep Awake",
  "keep_awake.display": "Keep display awake",
  "plan.switch": "Switch power plan",
  "power_plan.switch": "Switch power plan",
  "smart_idle.update": "Update Smart Idle",
  "smart_idle.dry_run": "Smart Idle dry run",
  "smart_idle.trigger": "Smart Idle trigger",
  "smart_idle.cancel": "Cancel Smart Idle",
  "process.terminate": "Terminate process",
  "process.close": "Ask app to close",
  "process.priority": "Set CPU priority",
  "process.tame": "Enable Efficiency mode",
  "process.tame_group": "Tame process group",
  "process.tame_by_name": "Tame matching apps",
  "process.untame": "Restore normal priority",
  "process.untame_group": "Restore process group",
  "process.untame_by_name": "Restore matching apps",
  "cache.clean": "Clean caches (Recycle Bin)",
  "cache.clean_permanent": "Delete caches permanently",
  "startup.restore": "Enable startup app",
  "startup.disable": "Disable startup app",
  "startup.migrate_approved": "Migrate startup entries",
  "fps.enable": "Enable FPS tracking",
  "fps.disable": "Disable FPS tracking",
  "flight_recorder.export": "Export incident report",
  "session.start": "Start session mode",
  "session.end": "End session mode",
  "session.recover_restore": "Restore interrupted session",
  "session.recover_dismiss": "Keep interrupted state",
  "session.recover_resolved": "Resolve interrupted session",
  "session.profiles_update": "Update session profiles",
};

function titleCaseToken(raw: string): string {
  return raw
    .split(/[._-]+/)
    .filter(Boolean)
    .map((part) => part.charAt(0).toUpperCase() + part.slice(1))
    .join(" ");
}

export function formatLocalTime(iso: string): string {
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) {
    return iso;
  }
  return date.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
}

/** The day of a past moment, such as "Dec 12", or its time if that day is today. */
export function formatLocalDay(iso: string): string {
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) {
    return iso;
  }
  const now = new Date();
  if (date.toDateString() === now.toDateString()) {
    return formatLocalTime(iso);
  }
  return new Intl.DateTimeFormat(undefined, {
    ...(date.getFullYear() === now.getFullYear() ? {} : { year: "numeric" }),
    month: "short",
    day: "numeric",
  }).format(date);
}

/** `noun` takes a plain "s" in the plural. */
export function formatCount(count: number, noun: string): string {
  return `${count.toLocaleString()} ${count === 1 ? noun : `${noun}s`}`;
}

export function formatDaysAgo(days: number): string {
  return days < 1 ? "today" : `${days.toLocaleString()}d ago`;
}

export function formatLocalTimestamp(iso: string): string {
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) {
    return iso;
  }
  const sameYear = date.getFullYear() === new Date().getFullYear();
  return new Intl.DateTimeFormat(undefined, {
    ...(sameYear ? {} : { year: "numeric" }),
    month: "short",
    day: "numeric",
    hour: "2-digit",
    minute: "2-digit",
    second: "2-digit",
    hour12: false,
  }).format(date);
}

export function formatErrorCodeLabel(code: ErrorCode): string {
  return ERROR_CODE_LABELS[code] ?? titleCaseToken(code);
}

export function formatAuditModuleLabel(module: string): string {
  return AUDIT_MODULE_LABELS[module.toLowerCase()] ?? titleCaseToken(module);
}

export function formatAuditActionLabel(action: string): string {
  if (action.endsWith(".undo")) {
    const base = action.slice(0, -".undo".length);
    return `Undo: ${formatAuditActionLabel(base)}`;
  }
  return AUDIT_ACTION_LABELS[action] ?? titleCaseToken(action);
}
