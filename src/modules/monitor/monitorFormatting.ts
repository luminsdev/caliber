import type {
  FpsSnapshot,
  MonitorSnapshot,
  MonitorTelemetryTick,
  TelemetryHistoryPoint,
} from "@/shared/ipc";
import type { HealthTone } from "@/shared/ui/StatusDot";

const EM_DASH = "—";
const BYTES_PER_GIB = 1_073_741_824;
const BYTES_PER_MIB = 1_048_576;

export type SignalTone = "ok" | "info" | "warn" | "danger";

export interface OperatingPosture {
  label: string;
  tone: SignalTone;
  detail: string;
}

export interface FpsPacingVerdict {
  label: "Smooth" | "Variable" | "Stutter";
  tone: "ok" | "warn" | "danger";
  ratioPercent: number;
}

export interface SeriesStats {
  min: number | null;
  avg: number | null;
  peak: number | null;
  peakIndex: number | null;
}

function normalizeZero(value: number): number {
  return Object.is(value, -0) ? 0 : value;
}

export function formatPercent(
  value: number | null | undefined,
  digits = 0,
): string {
  if (value == null || !Number.isFinite(value)) {
    return EM_DASH;
  }
  const safeDigits = Math.max(0, Math.min(4, Math.trunc(digits)));
  const clamped = Math.min(100, Math.max(0, value));
  const rounded = normalizeZero(Number(clamped.toFixed(safeDigits)));
  return `${rounded.toFixed(safeDigits)}%`;
}

export function formatFrequencyGhz(mhz: number | null | undefined): string {
  if (mhz == null || !Number.isFinite(mhz) || mhz <= 0) {
    return EM_DASH;
  }
  const ghz = mhz / 1000;
  if (!Number.isFinite(ghz)) {
    return EM_DASH;
  }
  return `${normalizeZero(ghz).toFixed(2)} GHz`;
}

export function formatBytesGb(bytes: number | null | undefined): string {
  if (bytes == null || !Number.isFinite(bytes) || bytes < 0) {
    return EM_DASH;
  }
  const gb = bytes / BYTES_PER_GIB;
  if (!Number.isFinite(gb)) {
    return EM_DASH;
  }
  return `${normalizeZero(gb).toFixed(1)} GB`;
}

/** "18.9 of 31.7 GB": one unit for both values, so the pair stays short. */
export function formatUsedOfTotalGb(
  usedBytes: number | null | undefined,
  totalBytes: number | null | undefined,
): string {
  return `${formatBytesGb(usedBytes).replace(" GB", "")} of ${formatBytesGb(totalBytes)}`;
}

export function formatSignedDeltaBytes(
  deltaBytes: number | null | undefined,
): string {
  if (deltaBytes == null || !Number.isFinite(deltaBytes)) {
    return EM_DASH;
  }
  const absBytes = Math.abs(deltaBytes);
  const absMb = absBytes / BYTES_PER_MIB;
  if (!Number.isFinite(absMb) || absMb < 16) {
    return "Steady";
  }
  const sign = deltaBytes > 0 ? "+" : "-";
  if (absBytes >= BYTES_PER_GIB) {
    return `${sign}${(absBytes / BYTES_PER_GIB).toFixed(2)} GB`;
  }
  return `${sign}${Math.round(absMb)} MB`;
}

export function formatTemperature(celsius: number | null | undefined): string {
  if (celsius == null || !Number.isFinite(celsius)) {
    return EM_DASH;
  }
  const rounded = normalizeZero(Math.round(celsius));
  if (!Number.isFinite(rounded)) {
    return EM_DASH;
  }
  return `${rounded}°C`;
}

export function formatWatts(watts: number | null | undefined): string {
  if (watts == null || !Number.isFinite(watts) || watts < 0) {
    return EM_DASH;
  }
  return `${normalizeZero(watts).toFixed(1)} W`;
}

export function formatClockMhz(mhz: number | null | undefined): string {
  if (mhz == null || !Number.isFinite(mhz) || mhz <= 0) {
    return EM_DASH;
  }
  const rounded = normalizeZero(Math.round(mhz));
  if (!Number.isFinite(rounded)) {
    return EM_DASH;
  }
  return `${rounded} MHz`;
}

export function formatFps(fps: number | null | undefined): string {
  if (fps == null || !Number.isFinite(fps) || fps < 0) {
    return EM_DASH;
  }
  const rounded = normalizeZero(Math.round(fps));
  if (!Number.isFinite(rounded)) {
    return EM_DASH;
  }
  return `${rounded} FPS`;
}

export function formatFrameTimeMs(ms: number | null | undefined): string {
  if (ms == null || !Number.isFinite(ms) || ms < 0) {
    return EM_DASH;
  }
  return `${normalizeZero(ms).toFixed(1)} ms`;
}

export function formatUptime(seconds: number | null | undefined): string {
  if (seconds == null || !Number.isFinite(seconds) || seconds < 0) {
    return EM_DASH;
  }
  const totalSeconds = Math.floor(seconds);
  if (!Number.isFinite(totalSeconds)) {
    return EM_DASH;
  }
  const days = Math.floor(totalSeconds / 86_400);
  const hours = Math.floor((totalSeconds % 86_400) / 3600);
  const minutes = Math.floor((totalSeconds % 3600) / 60);

  if (days > 0) {
    return `${days}d ${hours}h ${minutes}m`;
  }
  if (hours > 0) {
    return `${hours}h ${minutes}m`;
  }
  if (minutes > 0) {
    return `${minutes}m`;
  }
  return `${totalSeconds}s`;
}

export function formatRelativeAgeSeconds(
  ageSeconds: number | null | undefined,
): string {
  if (ageSeconds == null || !Number.isFinite(ageSeconds)) {
    return "Now";
  }
  const clamped = Math.max(0, Math.round(ageSeconds));
  if (clamped === 0) {
    return "Now";
  }
  if (clamped < 60) {
    return `-${clamped}s`;
  }
  const mins = Math.floor(clamped / 60);
  const secs = clamped % 60;
  return secs > 0 ? `-${mins}m ${secs}s` : `-${mins}m`;
}

export function resolveRelativeAge(
  history: readonly TelemetryHistoryPoint[],
  index: number,
  sampleIntervalMs: number,
): number {
  const target = history[index];
  const latest = history.at(-1);
  if (
    target?.timestampMs != null &&
    latest?.timestampMs != null &&
    Number.isFinite(target.timestampMs) &&
    Number.isFinite(latest.timestampMs) &&
    latest.timestampMs >= target.timestampMs
  ) {
    return Math.round((latest.timestampMs - target.timestampMs) / 1000);
  }
  const stepsBack = Math.max(0, history.length - 1 - index);
  return Math.round((stepsBack * Math.max(250, sampleIntervalMs)) / 1000);
}

export function computeSeriesStats(
  values: readonly (number | null | undefined)[],
): SeriesStats {
  let min: number | null = null;
  let peak: number | null = null;
  let peakIndex: number | null = null;
  let sum = 0;
  let count = 0;

  for (let index = 0; index < values.length; index += 1) {
    const value = values[index];
    if (value == null || !Number.isFinite(value)) {
      continue;
    }
    if (min === null || value < min) {
      min = value;
    }
    if (peak === null || value >= peak) {
      peak = value;
      peakIndex = index;
    }
    sum += value;
    count += 1;
  }

  return {
    min,
    avg: count > 0 ? sum / count : null,
    peak,
    peakIndex,
  };
}

export function resolveFpsTone(fps: FpsSnapshot): HealthTone {
  if (!fps.enabled || fps.status.state === "disabled") return "disabled";
  switch (fps.status.state) {
    case "running":
    case "waiting_for_game":
      return "running";
    case "idle_paused":
    case "permission_required":
    case "unavailable":
      return "degraded";
    default:
      return "error";
  }
}

export function computeFpsPacingVerdict(
  fps: number | null | undefined,
  fps1Low: number | null | undefined,
): FpsPacingVerdict | null {
  if (
    fps == null ||
    fps1Low == null ||
    !Number.isFinite(fps) ||
    !Number.isFinite(fps1Low) ||
    fps <= 0 ||
    fps1Low < 0
  ) {
    return null;
  }
  const ratioPercent = Math.min(
    100,
    Math.max(0, Math.round((fps1Low / fps) * 100)),
  );
  if (ratioPercent >= 75) {
    return { label: "Smooth", tone: "ok", ratioPercent };
  }
  if (ratioPercent >= 55) {
    return { label: "Variable", tone: "warn", ratioPercent };
  }
  return { label: "Stutter", tone: "danger", ratioPercent };
}

export function computeOperatingPosture(
  tick: MonitorTelemetryTick,
  fps: FpsSnapshot,
): OperatingPosture {
  const cpuTemp =
    tick.cpu.temperatureC != null && Number.isFinite(tick.cpu.temperatureC)
      ? tick.cpu.temperatureC
      : null;
  const gpuTemp =
    tick.gpu?.temperatureC != null && Number.isFinite(tick.gpu.temperatureC)
      ? tick.gpu.temperatureC
      : null;
  const cpuUsage =
    tick.cpu.usagePercent != null && Number.isFinite(tick.cpu.usagePercent)
      ? tick.cpu.usagePercent
      : 0;
  const ramUsage =
    tick.ram.usagePercent != null && Number.isFinite(tick.ram.usagePercent)
      ? tick.ram.usagePercent
      : 0;
  const commitUsage =
    tick.ram.commit?.usagePercent != null &&
    Number.isFinite(tick.ram.commit.usagePercent)
      ? tick.ram.commit.usagePercent
      : null;
  const gpuUsage =
    tick.gpu?.usagePercent != null && Number.isFinite(tick.gpu.usagePercent)
      ? tick.gpu.usagePercent
      : null;

  if (
    (cpuTemp !== null && cpuTemp >= 90) ||
    (gpuTemp !== null && gpuTemp >= 86)
  ) {
    return {
      label: "Thermal High",
      tone: "danger",
      detail: `Peak thermal reading at ${formatTemperature(Math.max(cpuTemp ?? 0, gpuTemp ?? 0))}`,
    };
  }

  if (commitUsage !== null && commitUsage >= 95) {
    return {
      label: "Commit Saturated",
      tone: "danger",
      detail: `Committed memory at ${formatPercent(commitUsage)} (${formatBytesGb(tick.ram.commit?.usedBytes)} / ${formatBytesGb(tick.ram.commit?.limitBytes)})`,
    };
  }

  if (
    fps.enabled &&
    fps.status.state === "running" &&
    fps.sample &&
    fps.sample.fps != null &&
    Number.isFinite(fps.sample.fps)
  ) {
    return {
      label: `In Game · ${formatFps(fps.sample.fps)}`,
      tone: "ok",
      detail: `${fps.sample.processName} at ${formatFrameTimeMs(fps.sample.frameTimeMs)}`,
    };
  }

  if (
    (cpuTemp !== null && cpuTemp >= 82) ||
    (gpuTemp !== null && gpuTemp >= 80)
  ) {
    return {
      label: "Thermal Warm",
      tone: "warn",
      detail: `Elevated temperature at ${formatTemperature(Math.max(cpuTemp ?? 0, gpuTemp ?? 0))}`,
    };
  }

  if (commitUsage !== null && commitUsage >= 88) {
    return {
      label: "Commit Pressure",
      tone: "warn",
      detail: `Committed memory at ${formatPercent(commitUsage)} while physical RAM is at ${formatPercent(ramUsage)}`,
    };
  }

  if (ramUsage >= 85) {
    return {
      label: "Memory Pressure",
      tone: ramUsage >= 92 ? "danger" : "warn",
      detail: `${formatPercent(ramUsage)} in use (${formatBytesGb(tick.ram.availableBytes)} available)`,
    };
  }

  if (cpuUsage >= 80) {
    return {
      label: "High CPU Load",
      tone: cpuUsage >= 92 ? "danger" : "warn",
      detail: `CPU utilization at ${formatPercent(cpuUsage)} (${formatFrequencyGhz(tick.cpu.frequencyMhz)})`,
    };
  }

  if (gpuUsage !== null && gpuUsage >= 85) {
    return {
      label: "High GPU Load",
      tone: "info",
      detail: `${tick.gpu?.name ?? "GPU"} at ${formatPercent(gpuUsage)}`,
    };
  }

  if (cpuUsage >= 35 || (gpuUsage !== null && gpuUsage >= 35)) {
    return {
      label: "Active Load",
      tone: "info",
      detail: `CPU ${formatPercent(cpuUsage)} · RAM ${formatPercent(ramUsage)}`,
    };
  }

  return {
    label: "Calm",
    tone: "ok",
    detail: `Baseline idle · CPU ${formatPercent(cpuUsage)} · RAM ${formatPercent(ramUsage)}`,
  };
}

export function buildTelemetrySnapshotText(
  snapshot: MonitorSnapshot,
  history: readonly TelemetryHistoryPoint[],
): string {
  const { tick, systemInfo, fps } = snapshot;
  const cpuPeak = computeSeriesStats(
    history.map((p) => p.cpuUsagePercent),
  ).peak;
  const ramPeak = computeSeriesStats(
    history.map((p) => p.ramUsagePercent),
  ).peak;
  const gpuPeak = computeSeriesStats(
    history.map((p) => p.gpuUsagePercent),
  ).peak;

  const lines = [
    `Caliber Hardware Snapshot — ${systemInfo.hostname || "Windows PC"}`,
    `OS: ${[systemInfo.osName, systemInfo.osVersion].filter(Boolean).join(" ") || "Windows"} · Uptime: ${formatUptime(tick.uptimeSeconds)}`,
    `CPU: ${systemInfo.cpuName || tick.cpu.name} (${tick.cpu.physicalCores}c/${tick.cpu.logicalCores}t) — ${formatPercent(tick.cpu.usagePercent)} @ ${formatFrequencyGhz(tick.cpu.frequencyMhz)} · Temp ${formatTemperature(tick.cpu.temperatureC)} · Power ${formatWatts(tick.cpu.powerWatts)} (Peak ${formatPercent(cpuPeak)})`,
    `Memory: ${formatPercent(tick.ram.usagePercent)} — ${formatBytesGb(tick.ram.usedBytes)} / ${formatBytesGb(tick.ram.totalBytes)} (${formatBytesGb(tick.ram.availableBytes)} free, Peak ${formatPercent(ramPeak)})`,
  ];

  if (tick.ram.commit) {
    lines.push(
      `Commit: ${formatPercent(tick.ram.commit.usagePercent)} — ${formatBytesGb(tick.ram.commit.usedBytes)} / ${formatBytesGb(tick.ram.commit.limitBytes)} (Peak ${formatBytesGb(tick.ram.commit.peakBytes)}, System Cache ${formatBytesGb(tick.ram.commit.systemCacheBytes)})`,
    );
  }

  if (tick.gpu?.asleep) {
    lines.push(
      `GPU: ${tick.gpu.name} — Asleep, powered down by Windows (Peak ${formatPercent(gpuPeak)})`,
    );
  } else if (tick.gpu) {
    lines.push(
      `GPU: ${tick.gpu.name} — ${formatPercent(tick.gpu.usagePercent)} · VRAM ${formatBytesGb(tick.gpu.memoryUsedBytes)} / ${formatBytesGb(tick.gpu.memoryTotalBytes)} · Temp ${formatTemperature(tick.gpu.temperatureC)} · Power ${formatWatts(tick.gpu.powerWatts)} · Clock ${formatClockMhz(tick.gpu.coreClockMhz)} (Peak ${formatPercent(gpuPeak)})`,
    );
  } else {
    lines.push("GPU: Unavailable");
  }

  if (fps.enabled && fps.status.state === "running" && fps.sample) {
    lines.push(
      `FPS: ${fps.sample.processName} — ${formatFps(fps.sample.fps)} (${formatFrameTimeMs(fps.sample.frameTimeMs)}, 1% Low ${formatFps(fps.sample.fps1PercentLow)}, 0.1% Low ${formatFps(fps.sample.fps01PercentLow)})`,
    );
  }

  return lines.join("\n");
}
