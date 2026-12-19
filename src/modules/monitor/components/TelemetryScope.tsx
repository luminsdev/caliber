import {
  useCallback,
  useId,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent,
  type PointerEvent,
} from "react";
import type { FlightIncident, TelemetryHistoryPoint } from "@/shared/ipc";
import { cn } from "@/shared/ui/cn";
import { StatusDot } from "@/shared/ui/StatusDot";
import {
  computeSeriesStats,
  formatBytesGb,
  formatFps,
  formatFrameTimeMs,
  formatPercent,
  formatRelativeAgeSeconds,
  formatTemperature,
  formatWatts,
} from "../monitorFormatting";

export type ScopeLens = "all" | "cpu" | "memory" | "gpu" | "fps";

export interface TelemetryScopeProps {
  history: readonly TelemetryHistoryPoint[];
  lens: ScopeLens;
  hasGpu: boolean;
  sampleIntervalMs: number;
  paused: boolean;
  incidents?: readonly FlightIncident[];
  incidentsOpen?: boolean;
  selectedIncidentId?: number | null;
  onLensChange: (lens: ScopeLens) => void;
  onTogglePaused: () => void;
  onToggleIncidents?: () => void;
  onSelectIncident?: (id: number) => void;
}

const VIEW_WIDTH = 720;
const VIEW_HEIGHT = 136;
const PAD_TOP = 10;
const PAD_BOTTOM = 10;
const PLOT_HEIGHT = VIEW_HEIGHT - PAD_TOP - PAD_BOTTOM;

const LENS_OPTIONS: readonly { id: ScopeLens; label: string }[] = [
  { id: "all", label: "All" },
  { id: "cpu", label: "CPU" },
  { id: "memory", label: "Memory" },
  { id: "gpu", label: "GPU" },
  { id: "fps", label: "FPS" },
];

interface PointCoord {
  x: number;
  y: number;
  index: number;
  value: number;
}

function buildCoords(
  values: readonly (number | null | undefined)[],
  totalSlots: number,
  maxValue: number,
): PointCoord[] {
  const safeMax = maxValue > 0 ? maxValue : 100;
  const denom = Math.max(1, totalSlots - 1);
  const startSlot = totalSlots - values.length;
  const coords: PointCoord[] = [];

  for (let i = 0; i < values.length; i += 1) {
    const raw = values[i];
    if (raw == null || !Number.isFinite(raw)) {
      continue;
    }
    const clamped = Math.min(safeMax, Math.max(0, raw));
    const slot = startSlot + i;
    const x = values.length === 1 ? VIEW_WIDTH : (slot / denom) * VIEW_WIDTH;
    const y = PAD_TOP + (1 - clamped / safeMax) * PLOT_HEIGHT;
    coords.push({ x, y, index: i, value: raw });
  }
  return coords;
}

function toLinePath(coords: readonly PointCoord[]): string {
  if (coords.length === 0) return "";
  if (coords.length === 1) {
    const pt = coords[0];
    if (!pt) return "";
    return `M ${(VIEW_WIDTH - 14).toFixed(1)} ${pt.y.toFixed(1)} L ${pt.x.toFixed(1)} ${pt.y.toFixed(1)}`;
  }
  const segments: string[] = [];
  for (let i = 0; i < coords.length; i += 1) {
    const pt = coords[i];
    const prev = i > 0 ? coords[i - 1] : null;
    if (!pt) continue;
    const cmd = prev && pt.index === prev.index + 1 ? "L" : "M";
    segments.push(`${cmd} ${pt.x.toFixed(1)} ${pt.y.toFixed(1)}`);
  }
  return segments.join(" ");
}

function toAreaPath(coords: readonly PointCoord[]): string {
  if (coords.length === 0) return "";
  const baseY = (VIEW_HEIGHT - PAD_BOTTOM).toFixed(1);
  if (coords.length === 1) {
    const pt = coords[0];
    if (!pt) return "";
    return `M ${(VIEW_WIDTH - 14).toFixed(1)} ${baseY} L ${(VIEW_WIDTH - 14).toFixed(1)} ${pt.y.toFixed(1)} L ${pt.x.toFixed(1)} ${pt.y.toFixed(1)} L ${pt.x.toFixed(1)} ${baseY} Z`;
  }

  const subpaths: string[] = [];
  let run: PointCoord[] = [];
  const flushRun = () => {
    if (run.length === 0) return;
    const first = run[0];
    const last = run.at(-1);
    if (first && last) {
      if (run.length === 1) {
        const leftX = Math.max(0, first.x - 4).toFixed(1);
        const rightX = first.x.toFixed(1);
        const y = first.y.toFixed(1);
        subpaths.push(
          `M ${leftX} ${baseY} L ${leftX} ${y} L ${rightX} ${y} L ${rightX} ${baseY} Z`,
        );
      } else {
        const line = run
          .map((pt) => `L ${pt.x.toFixed(1)} ${pt.y.toFixed(1)}`)
          .join(" ");
        subpaths.push(
          `M ${first.x.toFixed(1)} ${baseY} ${line} L ${last.x.toFixed(1)} ${baseY} Z`,
        );
      }
    }
    run = [];
  };

  for (let i = 0; i < coords.length; i += 1) {
    const pt = coords[i];
    if (!pt) continue;
    const prev = run.at(-1);
    if (prev && pt.index !== prev.index + 1) {
      flushRun();
    }
    run.push(pt);
  }
  flushRun();

  return subpaths.join(" ");
}

function resolveFpsScaleMax(history: readonly TelemetryHistoryPoint[]): number {
  let maxVal = 60;
  for (const pt of history) {
    if (pt.fps != null && Number.isFinite(pt.fps)) {
      maxVal = Math.max(maxVal, pt.fps);
    }
  }
  if (maxVal <= 60) return 60;
  if (maxVal <= 120) return 120;
  if (maxVal <= 165) return 180;
  if (maxVal <= 240) return 240;
  return Math.ceil(maxVal / 60) * 60;
}

function resolveRelativeAge(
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

export function TelemetryScope({
  history,
  lens,
  hasGpu,
  sampleIntervalMs,
  paused,
  incidents = [],
  incidentsOpen = false,
  selectedIncidentId = null,
  onLensChange,
  onTogglePaused,
  onToggleIncidents,
  onSelectIncident,
}: TelemetryScopeProps) {
  const areaGradId = useId();
  const canvasRef = useRef<HTMLDivElement | null>(null);
  const lensButtonRefs = useRef<(HTMLButtonElement | null)[]>([]);
  const [focusedLensIndex, setFocusedLensIndex] = useState<number | null>(null);
  const [scrubIndex, setScrubIndex] = useState<number | null>(null);
  const [keyboardAnnouncement, setKeyboardAnnouncement] = useState("");

  const count = history.length;
  const totalSlots = Math.max(60, count);
  const effectiveScrubIndex =
    scrubIndex !== null && count > 0
      ? Math.min(count - 1, Math.max(0, scrubIndex))
      : null;

  const isFpsLens = lens === "fps";
  const fpsMax = useMemo(
    () => (isFpsLens ? resolveFpsScaleMax(history) : 100),
    [history, isFpsLens],
  );

  const needsCpu = lens === "all" || lens === "cpu";
  const needsRam = lens === "all" || lens === "memory";
  const needsCommit = lens === "memory";
  const needsGpu = hasGpu && (lens === "all" || lens === "gpu");
  const needsCpuTemp = lens === "cpu";
  const needsGpuTemp = lens === "gpu";

  const cpuSeries = useMemo(
    () => (needsCpu ? history.map((p) => p.cpuUsagePercent) : []),
    [history, needsCpu],
  );
  const ramSeries = useMemo(
    () => (needsRam ? history.map((p) => p.ramUsagePercent) : []),
    [history, needsRam],
  );
  const commitSeries = useMemo(
    () => (needsCommit ? history.map((p) => p.commitUsagePercent) : []),
    [history, needsCommit],
  );
  const gpuSeries = useMemo(
    () => (needsGpu ? history.map((p) => p.gpuUsagePercent) : []),
    [history, needsGpu],
  );
  const cpuTempSeries = useMemo(
    () => (needsCpuTemp ? history.map((p) => p.cpuTemperatureC) : []),
    [history, needsCpuTemp],
  );
  const gpuTempSeries = useMemo(
    () => (needsGpuTemp ? history.map((p) => p.gpuTemperatureC) : []),
    [history, needsGpuTemp],
  );
  const fpsSeries = useMemo(
    () => (isFpsLens ? history.map((p) => p.fps) : []),
    [history, isFpsLens],
  );
  const fps1LowSeries = useMemo(
    () => (isFpsLens ? history.map((p) => p.fps1PercentLow) : []),
    [history, isFpsLens],
  );

  const primarySeries =
    lens === "memory"
      ? ramSeries
      : lens === "gpu"
        ? gpuSeries
        : lens === "fps"
          ? fpsSeries
          : cpuSeries;

  const primaryStats = useMemo(
    () => computeSeriesStats(primarySeries),
    [primarySeries],
  );

  const cpuCoords = useMemo(
    () => (needsCpu ? buildCoords(cpuSeries, totalSlots, 100) : []),
    [cpuSeries, needsCpu, totalSlots],
  );
  const ramCoords = useMemo(
    () => (needsRam ? buildCoords(ramSeries, totalSlots, 100) : []),
    [needsRam, ramSeries, totalSlots],
  );
  const commitCoords = useMemo(
    () => (needsCommit ? buildCoords(commitSeries, totalSlots, 100) : []),
    [commitSeries, needsCommit, totalSlots],
  );
  const gpuCoords = useMemo(
    () => (needsGpu ? buildCoords(gpuSeries, totalSlots, 100) : []),
    [gpuSeries, needsGpu, totalSlots],
  );
  const cpuTempCoords = useMemo(
    () => (needsCpuTemp ? buildCoords(cpuTempSeries, totalSlots, 100) : []),
    [cpuTempSeries, needsCpuTemp, totalSlots],
  );
  const gpuTempCoords = useMemo(
    () => (needsGpuTemp ? buildCoords(gpuTempSeries, totalSlots, 100) : []),
    [gpuTempSeries, needsGpuTemp, totalSlots],
  );
  const fpsCoords = useMemo(
    () => (isFpsLens ? buildCoords(fpsSeries, totalSlots, fpsMax) : []),
    [fpsMax, fpsSeries, isFpsLens, totalSlots],
  );
  const fps1LowCoords = useMemo(
    () => (isFpsLens ? buildCoords(fps1LowSeries, totalSlots, fpsMax) : []),
    [fps1LowSeries, fpsMax, isFpsLens, totalSlots],
  );

  const handlePointerScrub = useCallback(
    (event: PointerEvent<HTMLDivElement>) => {
      if (count === 0 || !canvasRef.current) return;
      const rect = canvasRef.current.getBoundingClientRect();
      if (rect.width <= 0) return;
      const ratio = Math.min(
        1,
        Math.max(0, (event.clientX - rect.left) / rect.width),
      );
      const slotFloat = ratio * Math.max(1, totalSlots - 1);
      const startSlot = totalSlots - count;
      const rawIdx = Math.round(slotFloat - startSlot);
      if (rawIdx < 0) {
        setScrubIndex(0);
      } else {
        setScrubIndex(Math.min(count - 1, rawIdx));
      }
    },
    [count, totalSlots],
  );

  const activeLensIndex = LENS_OPTIONS.findIndex((option) => option.id === lens);
  const focusableLensIndex =
    focusedLensIndex !== null &&
    focusedLensIndex >= 0 &&
    focusedLensIndex < LENS_OPTIONS.length
      ? focusedLensIndex
      : activeLensIndex >= 0
        ? activeLensIndex
        : 0;

  const handleLensKeyDown = useCallback(
    (event: KeyboardEvent<HTMLButtonElement>, index: number) => {
      let nextIndex: number | null = null;
      if (event.key === "ArrowRight") {
        nextIndex = (index + 1) % LENS_OPTIONS.length;
      } else if (event.key === "ArrowLeft") {
        nextIndex = (index - 1 + LENS_OPTIONS.length) % LENS_OPTIONS.length;
      } else if (event.key === "Home") {
        nextIndex = 0;
      } else if (event.key === "End") {
        nextIndex = LENS_OPTIONS.length - 1;
      }
      if (nextIndex === null) return;
      event.preventDefault();
      setFocusedLensIndex(nextIndex);
      lensButtonRefs.current[nextIndex]?.focus();
    },
    [],
  );

  const announceScrubPoint = useCallback(
    (targetIndex: number) => {
      const point = history[targetIndex];
      if (!point) return;
      const age = resolveRelativeAge(history, targetIndex, sampleIntervalMs);
      const parts = [
        `${formatRelativeAgeSeconds(age)}: CPU ${formatPercent(point.cpuUsagePercent)}`,
      ];
      if (point.cpuTemperatureC != null) {
        parts.push(formatTemperature(point.cpuTemperatureC));
      }
      if (point.cpuPowerWatts != null) {
        parts.push(formatWatts(point.cpuPowerWatts));
      }
      parts.push(`RAM ${formatPercent(point.ramUsagePercent)}`);
      if (hasGpu && point.gpuUsagePercent != null) {
        parts.push(`GPU ${formatPercent(point.gpuUsagePercent)}`);
      }
      if (point.fps != null) {
        parts.push(formatFps(point.fps));
      }
      setKeyboardAnnouncement(parts.join(", "));
    },
    [hasGpu, history, sampleIntervalMs],
  );

  const handleKeyDown = useCallback(
    (event: KeyboardEvent<HTMLDivElement>) => {
      if (event.key === " " || event.code === "Space") {
        event.preventDefault();
        setKeyboardAnnouncement(
          paused ? "Telemetry resumed." : "Telemetry paused.",
        );
        onTogglePaused();
        return;
      }
      if (count === 0) return;

      if (event.key === "ArrowLeft") {
        event.preventDefault();
        const nextIndex =
          effectiveScrubIndex === null
            ? Math.max(0, count - 2)
            : Math.max(0, effectiveScrubIndex - 1);
        setScrubIndex(nextIndex);
        announceScrubPoint(nextIndex);
      } else if (event.key === "ArrowRight") {
        event.preventDefault();
        if (effectiveScrubIndex === null) {
          const nextIndex = count - 1;
          setScrubIndex(nextIndex);
          announceScrubPoint(nextIndex);
        } else if (effectiveScrubIndex >= count - 1) {
          setScrubIndex(null);
          setKeyboardAnnouncement("Returned to live telemetry.");
        } else {
          const nextIndex = effectiveScrubIndex + 1;
          setScrubIndex(nextIndex);
          announceScrubPoint(nextIndex);
        }
      } else if (event.key === "Home") {
        event.preventDefault();
        setScrubIndex(0);
        announceScrubPoint(0);
      } else if (event.key === "End" || event.key === "Escape") {
        event.preventDefault();
        setScrubIndex(null);
        if (effectiveScrubIndex !== null) {
          setKeyboardAnnouncement("Returned to live telemetry.");
        }
      }
    },
    [announceScrubPoint, count, effectiveScrubIndex, onTogglePaused, paused],
  );

  const scrubbedPoint =
    effectiveScrubIndex !== null ? (history[effectiveScrubIndex] ?? null) : null;
  const scrubbedAgeSec =
    effectiveScrubIndex !== null
      ? resolveRelativeAge(history, effectiveScrubIndex, sampleIntervalMs)
      : null;

  const scrubX =
    effectiveScrubIndex !== null && count > 0
      ? count === 1
        ? VIEW_WIDTH
        : ((totalSlots - count + effectiveScrubIndex) /
            Math.max(1, totalSlots - 1)) *
          VIEW_WIDTH
      : null;

  const latestPoint = history.at(-1) ?? null;
  const latestCommitPercent =
    latestPoint?.commitUsagePercent != null &&
    Number.isFinite(latestPoint.commitUsagePercent)
      ? latestPoint.commitUsagePercent
      : null;
  const commitTraceColor =
    latestCommitPercent !== null && latestCommitPercent >= 85
      ? "var(--signal-warn)"
      : "var(--signal-info)";

  const highestIncidentTone = useMemo(() => {
    if (incidents.some((inc) => inc.severity === "critical")) return "error";
    if (incidents.length > 0) return "degraded";
    return "disabled";
  }, [incidents]);

  const visibleMarkers = useMemo(() => {
    if (count < 2 || incidents.length === 0) {
      return [];
    }
    const firstTs = history[0]?.timestampMs;
    const lastTs = history[count - 1]?.timestampMs;
    if (
      firstTs == null ||
      lastTs == null ||
      !Number.isFinite(firstTs) ||
      !Number.isFinite(lastTs) ||
      lastTs < firstTs
    ) {
      return [];
    }

    const denom = Math.max(1, totalSlots - 1);
    const startSlot = totalSlots - count;
    const markers: Array<{ incident: FlightIncident; xPct: number }> = [];

    for (const incident of incidents) {
      const ts = incident.timestampMs;
      if (ts == null || !Number.isFinite(ts) || ts < firstTs || ts > lastTs) {
        continue;
      }

      let nearestIdx = 0;
      let nearestDiff = Number.POSITIVE_INFINITY;
      for (let i = 0; i < count; i += 1) {
        const ptTs = history[i]?.timestampMs;
        if (ptTs == null || !Number.isFinite(ptTs)) continue;
        const diff = Math.abs(ptTs - ts);
        if (diff < nearestDiff) {
          nearestDiff = diff;
          nearestIdx = i;
        }
      }

      const xPct = Math.min(100, Math.max(0, ((startSlot + nearestIdx) / denom) * 100));
      if (Number.isFinite(xPct)) {
        markers.push({ incident, xPct });
      }
    }

    return markers;
  }, [count, history, incidents, totalSlots]);

  const windowSpanSeconds = Math.max(
    Math.round(((totalSlots - 1) * Math.max(250, sampleIntervalMs)) / 1000),
    1,
  );
  const midSpanSeconds = Math.round(windowSpanSeconds / 2);

  const primaryAreaColor =
    lens === "fps"
      ? "var(--signal-ok)"
      : lens === "gpu"
        ? "var(--signal-info)"
        : "var(--ink-primary)";

  const primaryCoordsForArea =
    lens === "memory"
      ? ramCoords
      : lens === "gpu"
        ? gpuCoords
        : lens === "fps"
          ? fpsCoords
          : cpuCoords;

  const peakCoord =
    primaryStats.peakIndex !== null
      ? (primaryCoordsForArea.find(
          (pt) => pt.index === primaryStats.peakIndex,
        ) ?? null)
      : null;

  const scrubDotCoord =
    effectiveScrubIndex !== null
      ? (primaryCoordsForArea.find(
          (pt) => pt.index === effectiveScrubIndex,
        ) ?? null)
      : null;

  const baselineRamCoord = lens === "memory" ? (ramCoords[0] ?? null) : null;

  const ariaSummary = useMemo(() => {
    const scopeName =
      lens === "all"
        ? "Combined CPU, memory, and GPU"
        : lens === "cpu"
          ? "CPU"
          : lens === "memory"
            ? "Memory"
            : lens === "gpu"
              ? "GPU"
              : "FPS";
    const latestVal =
      lens === "fps"
        ? formatFps(latestPoint?.fps)
        : formatPercent(primarySeries.at(-1));
    const peakVal =
      lens === "fps"
        ? formatFps(primaryStats.peak)
        : formatPercent(primaryStats.peak);
    return `${scopeName} telemetry scope: current ${latestVal}, peak ${peakVal}. Use left and right arrow keys to inspect history or space to pause.`;
  }, [lens, latestPoint?.fps, primarySeries, primaryStats.peak]);

  return (
    <section aria-label="Live telemetry scope" className="px-4 pt-3.5 pb-3">
      {/* Scope Header HUD: Lens Switcher + Live/Scrubbed Readout */}
      <div className="mb-2.5 flex flex-wrap items-center justify-between gap-2">
        <div
          role="group"
          aria-label="Scope channel filter"
          className="inline-flex items-center gap-0.5 rounded-lg border border-[var(--border-subtle)] bg-[var(--well)] p-0.5"
        >
          {LENS_OPTIONS.map((option, index) => {
            const active = lens === option.id;
            return (
              <button
                key={option.id}
                ref={(el) => {
                  lensButtonRefs.current[index] = el;
                }}
                type="button"
                tabIndex={index === focusableLensIndex ? 0 : -1}
                aria-pressed={active}
                onClick={() => onLensChange(option.id)}
                onFocus={() => setFocusedLensIndex(index)}
                onKeyDown={(event) => handleLensKeyDown(event, index)}
                className={cn(
                  "caliber-pressable cursor-pointer rounded-md px-2 py-0.5 text-[0.8125rem] font-medium transition-colors duration-150",
                  active
                    ? "bg-[var(--surface-raised)] text-[var(--ink-primary)] shadow-[var(--shadow-control)] forced-colors:border forced-colors:border-[Highlight] forced-colors:bg-[Highlight] forced-colors:text-[HighlightText]"
                    : "text-[var(--ink-muted)] hover:text-[var(--ink-primary)]",
                )}
              >
                {option.label}
              </button>
            );
          })}
        </div>

        {/* Synchronized Live / Scrubbed Readout + Flight Recorder Pill */}
        <div className="flex min-h-7 min-w-0 flex-wrap items-center justify-end gap-x-3 gap-y-1">
          <div
            aria-live="off"
            data-testid="scope-readout"
            className="flex min-w-0 flex-wrap items-center gap-x-3 gap-y-1 font-mono text-[0.8125rem] tabular-nums"
          >
          {scrubbedPoint ? (
            <>
              <span className="rounded-md bg-[var(--accent-soft)] px-1.5 py-0.5 font-medium text-[var(--accent)]">
                {formatRelativeAgeSeconds(scrubbedAgeSec)}
              </span>
              <span className="text-[var(--ink-primary)]">
                CPU {formatPercent(scrubbedPoint.cpuUsagePercent)}
                {scrubbedPoint.cpuTemperatureC != null
                  ? ` · ${formatTemperature(scrubbedPoint.cpuTemperatureC)}`
                  : ""}
                {scrubbedPoint.cpuPowerWatts != null
                  ? ` · ${formatWatts(scrubbedPoint.cpuPowerWatts)}`
                  : ""}
              </span>
              <span className="text-[var(--ink-secondary)]">
                RAM {formatPercent(scrubbedPoint.ramUsagePercent)} (
                {formatBytesGb(scrubbedPoint.ramUsedBytes)})
                {scrubbedPoint.commitUsagePercent != null
                  ? ` · Commit ${formatPercent(scrubbedPoint.commitUsagePercent)}`
                  : ""}
              </span>
              {hasGpu && scrubbedPoint.gpuUsagePercent != null ? (
                <span className="text-[var(--signal-info)]">
                  GPU {formatPercent(scrubbedPoint.gpuUsagePercent)}
                  {scrubbedPoint.gpuTemperatureC != null
                    ? ` · ${formatTemperature(scrubbedPoint.gpuTemperatureC)}`
                    : ""}
                </span>
              ) : null}
              {scrubbedPoint.fps != null ? (
                <span className="text-[var(--signal-ok)]">
                  {formatFps(scrubbedPoint.fps)} ·{" "}
                  {formatFrameTimeMs(scrubbedPoint.frameTimeMs)}
                </span>
              ) : null}
              <span className="hidden font-sans text-xs text-[var(--ink-muted)] @xl:inline">
                Esc to exit
              </span>
            </>
          ) : (
            <>
              {paused ? (
                <span className="rounded-md bg-[var(--signal-warn-soft)] px-1.5 py-0.5 font-sans text-xs font-medium text-[var(--signal-warn)]">
                  Paused · Hover or ←/→ to scrub
                </span>
              ) : (
                <span className="hidden font-sans text-xs text-[var(--ink-muted)] @2xl:inline">
                  Hover or ←/→ to scrub
                </span>
              )}

              {lens === "all" ? (
                <div className="flex flex-wrap items-center gap-x-3 gap-y-0.5 text-[0.8125rem]">
                  <span className="inline-flex items-center gap-1.5 text-[var(--ink-primary)]">
                    <span
                      aria-hidden="true"
                      className="inline-block h-[2px] w-3 rounded-full bg-[var(--ink-primary)]"
                    />
                    CPU {formatPercent(latestPoint?.cpuUsagePercent)}
                  </span>
                  {hasGpu ? (
                    <span className="inline-flex items-center gap-1.5 text-[var(--ink-secondary)]">
                      <span
                        aria-hidden="true"
                        className="inline-block h-[2px] w-3 rounded-full bg-[var(--signal-info)]"
                      />
                      GPU {formatPercent(latestPoint?.gpuUsagePercent)}
                    </span>
                  ) : null}
                  <span className="inline-flex items-center gap-1.5 text-[var(--ink-muted)]">
                    <span
                      aria-hidden="true"
                      className="inline-block w-3 border-t border-dashed border-[var(--ink-muted)]"
                    />
                    RAM {formatPercent(latestPoint?.ramUsagePercent)}
                  </span>
                </div>
              ) : (
                <div className="flex flex-wrap items-center gap-x-3 gap-y-0.5 text-[0.8125rem]">
                  <span className="text-[var(--ink-muted)]">
                    Avg{" "}
                    <span className="text-[var(--ink-primary)]">
                      {isFpsLens
                        ? formatFps(primaryStats.avg)
                        : formatPercent(primaryStats.avg)}
                    </span>
                  </span>
                  <span className="text-[var(--ink-muted)]">
                    Peak{" "}
                    <span className="text-[var(--ink-primary)]">
                      {isFpsLens
                        ? formatFps(primaryStats.peak)
                        : formatPercent(primaryStats.peak)}
                    </span>
                  </span>
                  {lens === "cpu" && cpuTempCoords.length > 0 ? (
                    <span className="inline-flex items-center gap-1 text-[var(--signal-warn)]">
                      <span
                        aria-hidden="true"
                        className="inline-block w-2.5 border-t border-dashed border-[var(--signal-warn)]"
                      />
                      Temp {formatTemperature(latestPoint?.cpuTemperatureC)}
                    </span>
                  ) : null}
                  {lens === "memory" && commitCoords.length > 0 ? (
                    <span
                      className={cn(
                        "inline-flex items-center gap-1",
                        latestCommitPercent !== null && latestCommitPercent >= 85
                          ? "text-[var(--signal-warn)]"
                          : "text-[var(--signal-info)]",
                      )}
                    >
                      <span
                        aria-hidden="true"
                        style={{ borderColor: commitTraceColor }}
                        className="inline-block w-2.5 border-t border-dashed"
                      />
                      Commit {formatPercent(latestPoint?.commitUsagePercent)}
                    </span>
                  ) : null}
                  {lens === "gpu" && gpuTempCoords.length > 0 ? (
                    <span className="inline-flex items-center gap-1 text-[var(--signal-warn)]">
                      <span
                        aria-hidden="true"
                        className="inline-block w-2.5 border-t border-dashed border-[var(--signal-warn)]"
                      />
                      Temp {formatTemperature(latestPoint?.gpuTemperatureC)}
                    </span>
                  ) : null}
                  {lens === "fps" && fps1LowCoords.length > 0 ? (
                    <span className="inline-flex items-center gap-1 text-[var(--signal-warn)]">
                      <span
                        aria-hidden="true"
                        className="inline-block w-2.5 border-t border-dashed border-[var(--signal-warn)]"
                      />
                      1% Low {formatFps(latestPoint?.fps1PercentLow)}
                    </span>
                  ) : null}
                </div>
              )}
            </>
          )}
          </div>

          {onToggleIncidents ? (
            <button
              type="button"
              aria-expanded={incidentsOpen}
              onClick={onToggleIncidents}
              className={cn(
                "caliber-pressable inline-flex cursor-pointer items-center gap-1.5 rounded-full border px-2 py-0.5 text-xs font-medium transition-colors duration-150",
                incidentsOpen
                  ? "border-[var(--border-strong)] bg-[var(--surface-active)] text-[var(--ink-primary)]"
                  : "border-[var(--border-subtle)] bg-[var(--well)]/80 text-[var(--ink-secondary)] hover:border-[var(--border-default)] hover:text-[var(--ink-primary)]",
              )}
            >
              <StatusDot tone={highestIncidentTone} />
              <span>Flight Recorder</span>
              {incidents.length > 0 ? (
                <span className="rounded-full bg-[var(--surface-raised)] px-1.5 py-px font-mono text-xs tabular-nums text-[var(--ink-primary)]">
                  {incidents.length}
                </span>
              ) : null}
            </button>
          ) : null}
        </div>
      </div>

      {/* Interactive SVG Oscilloscope Surface */}
      <div
        ref={canvasRef}
        role="application"
        aria-roledescription="telemetry timeline"
        tabIndex={0}
        aria-label={ariaSummary}
        onPointerMove={handlePointerScrub}
        onPointerDown={handlePointerScrub}
        onPointerLeave={() => setScrubIndex(null)}
        onKeyDown={handleKeyDown}
        className={cn(
          "relative cursor-crosshair overflow-hidden rounded-lg bg-[var(--well)]/65 px-2 pt-1.5 pb-1 transition-shadow duration-150 select-none",
          scrubbedPoint && "ring-1 ring-[var(--accent-border)]",
        )}
      >
        <div className="relative h-[136px] w-full">
        {isFpsLens && fpsCoords.length === 0 ? (
          <div className="flex h-[136px] flex-col items-center justify-center gap-1 text-center">
            <p className="text-[0.8125rem] font-medium text-[var(--ink-secondary)]">
              No active frame-pacing samples in this window
            </p>
            <p className="text-[0.8125rem] text-[var(--ink-muted)]">
              Enable FPS tracking below and launch a game to plot live FPS and
              1% low curves.
            </p>
          </div>
        ) : (
          <svg
            aria-hidden="true"
            viewBox={`0 0 ${VIEW_WIDTH} ${VIEW_HEIGHT}`}
            preserveAspectRatio="none"
            className="block h-[136px] w-full"
          >
            <defs>
              <linearGradient id={areaGradId} x1="0" y1="0" x2="0" y2="1">
                <stop
                  offset="0%"
                  stopColor={`color-mix(in oklab, ${primaryAreaColor} 16%, transparent)`}
                />
                <stop
                  offset="100%"
                  stopColor={`color-mix(in oklab, ${primaryAreaColor} 0%, transparent)`}
                />
              </linearGradient>
            </defs>

            {/* Calibrated Horizontal Hairline Grid (25% / 50% / 75%) */}
            {[0.25, 0.5, 0.75].map((fraction) => {
              const y = PAD_TOP + (1 - fraction) * PLOT_HEIGHT;
              return (
                <line
                  key={fraction}
                  x1={0}
                  y1={y}
                  x2={VIEW_WIDTH}
                  y2={y}
                  stroke="var(--border-subtle)"
                  strokeWidth="1"
                  strokeDasharray="2 5"
                  vectorEffect="non-scaling-stroke"
                />
              );
            })}

            {/* Session Start Baseline for Memory Drift Detection */}
            {baselineRamCoord ? (
              <line
                x1={0}
                y1={baselineRamCoord.y}
                x2={VIEW_WIDTH}
                y2={baselineRamCoord.y}
                stroke="var(--border-default)"
                strokeWidth="1"
                strokeDasharray="3 3"
                vectorEffect="non-scaling-stroke"
              />
            ) : null}

            {/* Primary Subtle Area Wash */}
            {primaryCoordsForArea.length > 0 ? (
              <path
                d={toAreaPath(primaryCoordsForArea)}
                fill={`url(#${areaGradId})`}
              />
            ) : null}

            {/* Series Traces */}
            {lens === "all" ? (
              <>
                {ramCoords.length > 0 ? (
                  <path
                    d={toLinePath(ramCoords)}
                    fill="none"
                    stroke="var(--ink-muted)"
                    strokeWidth="1.25"
                    strokeDasharray="4 3"
                    strokeLinecap="round"
                    strokeLinejoin="round"
                    vectorEffect="non-scaling-stroke"
                  />
                ) : null}
                {gpuCoords.length > 0 ? (
                  <path
                    d={toLinePath(gpuCoords)}
                    fill="none"
                    stroke="var(--signal-info)"
                    strokeWidth="1.5"
                    strokeLinecap="round"
                    strokeLinejoin="round"
                    vectorEffect="non-scaling-stroke"
                  />
                ) : null}
                {cpuCoords.length > 0 ? (
                  <path
                    d={toLinePath(cpuCoords)}
                    fill="none"
                    stroke="var(--ink-primary)"
                    strokeWidth="1.75"
                    strokeLinecap="round"
                    strokeLinejoin="round"
                    vectorEffect="non-scaling-stroke"
                  />
                ) : null}
              </>
            ) : lens === "cpu" ? (
              <>
                {cpuTempCoords.length > 0 ? (
                  <path
                    d={toLinePath(cpuTempCoords)}
                    fill="none"
                    stroke="var(--signal-warn)"
                    strokeWidth="1.25"
                    strokeDasharray="4 3"
                    strokeLinecap="round"
                    strokeLinejoin="round"
                    vectorEffect="non-scaling-stroke"
                  />
                ) : null}
                {cpuCoords.length > 0 ? (
                  <path
                    d={toLinePath(cpuCoords)}
                    fill="none"
                    stroke="var(--ink-primary)"
                    strokeWidth="1.85"
                    strokeLinecap="round"
                    strokeLinejoin="round"
                    vectorEffect="non-scaling-stroke"
                  />
                ) : null}
              </>
            ) : lens === "memory" ? (
              <>
                {commitCoords.length > 0 ? (
                  <path
                    data-testid="scope-commit-trace"
                    d={toLinePath(commitCoords)}
                    fill="none"
                    stroke={commitTraceColor}
                    strokeWidth="1.35"
                    strokeDasharray="4 3"
                    strokeLinecap="round"
                    strokeLinejoin="round"
                    vectorEffect="non-scaling-stroke"
                  />
                ) : null}
                {ramCoords.length > 0 ? (
                  <path
                    d={toLinePath(ramCoords)}
                    fill="none"
                    stroke="var(--ink-primary)"
                    strokeWidth="1.85"
                    strokeLinecap="round"
                    strokeLinejoin="round"
                    vectorEffect="non-scaling-stroke"
                  />
                ) : null}
              </>
            ) : lens === "gpu" ? (
              <>
                {gpuTempCoords.length > 0 ? (
                  <path
                    d={toLinePath(gpuTempCoords)}
                    fill="none"
                    stroke="var(--signal-warn)"
                    strokeWidth="1.25"
                    strokeDasharray="4 3"
                    strokeLinecap="round"
                    strokeLinejoin="round"
                    vectorEffect="non-scaling-stroke"
                  />
                ) : null}
                {gpuCoords.length > 0 ? (
                  <path
                    d={toLinePath(gpuCoords)}
                    fill="none"
                    stroke="var(--signal-info)"
                    strokeWidth="1.85"
                    strokeLinecap="round"
                    strokeLinejoin="round"
                    vectorEffect="non-scaling-stroke"
                  />
                ) : null}
              </>
            ) : (
              <>
                {fps1LowCoords.length > 0 ? (
                  <path
                    d={toLinePath(fps1LowCoords)}
                    fill="none"
                    stroke="var(--signal-warn)"
                    strokeWidth="1.35"
                    strokeDasharray="4 3"
                    strokeLinecap="round"
                    strokeLinejoin="round"
                    vectorEffect="non-scaling-stroke"
                  />
                ) : null}
                {fpsCoords.length > 0 ? (
                  <path
                    d={toLinePath(fpsCoords)}
                    fill="none"
                    stroke="var(--signal-ok)"
                    strokeWidth="1.85"
                    strokeLinecap="round"
                    strokeLinejoin="round"
                    vectorEffect="non-scaling-stroke"
                  />
                ) : null}
              </>
            )}

            {/* Peak Marker Tick (when not actively scrubbing) */}
            {scrubX === null && peakCoord && primaryCoordsForArea.length > 2 ? (
              <line
                x1={peakCoord.x}
                y1={Math.max(2, peakCoord.y - 5)}
                x2={peakCoord.x}
                y2={Math.min(VIEW_HEIGHT - 2, peakCoord.y + 5)}
                stroke="var(--accent)"
                strokeWidth="1.5"
                vectorEffect="non-scaling-stroke"
              />
            ) : null}

            {/* Interactive Vertical Scrub Crosshair */}
            {scrubX !== null ? (
              <line
                x1={scrubX}
                y1={0}
                x2={scrubX}
                y2={VIEW_HEIGHT}
                stroke="var(--accent)"
                strokeWidth="1"
                vectorEffect="non-scaling-stroke"
              />
            ) : null}
          </svg>
        )}

        {/* Calibrated Y-Axis Tick Labels */}
        {!(isFpsLens && fpsCoords.length === 0) ? (
          <div
            aria-hidden="true"
            className="pointer-events-none absolute inset-y-0 left-1 z-10 font-mono text-xs tabular-nums text-[var(--ink-muted)]"
          >
            <span
              className="absolute left-0 leading-none"
              style={{ top: `${(PAD_TOP / VIEW_HEIGHT) * 100}%` }}
            >
              {isFpsLens ? `${fpsMax}` : "100%"}
            </span>
            <span
              className="absolute left-0 -translate-y-1/2 leading-none"
              style={{ top: `${((PAD_TOP + 0.5 * PLOT_HEIGHT) / VIEW_HEIGHT) * 100}%` }}
            >
              {isFpsLens ? `${Math.round(fpsMax / 2)}` : "50%"}
            </span>
          </div>
        ) : null}

        {/* Crisp Circular HTML Scrub Dot (avoids oval distortion from preserveAspectRatio="none") */}
        {scrubDotCoord ? (
          <span
            data-testid="scope-scrub-dot"
            aria-hidden="true"
            className="pointer-events-none absolute z-10 h-2.5 w-2.5 -translate-x-1/2 -translate-y-1/2 rounded-full border-2 border-[var(--surface-raised)] bg-[var(--accent)]"
            style={{
              left: `${(scrubDotCoord.x / VIEW_WIDTH) * 100}%`,
              top: `${(scrubDotCoord.y / VIEW_HEIGHT) * 100}%`,
            }}
          />
        ) : null}
        </div>

        {/* Clickable, Keyboard-Accessible Incident Timeline Markers */}
        {visibleMarkers.length > 0 ? (
          <div className="pointer-events-none absolute inset-x-2 top-1.5 z-10 h-5">
            {visibleMarkers.map(({ incident, xPct }) => {
              const isCritical = incident.severity === "critical";
              const isSelected =
                incidentsOpen && selectedIncidentId === incident.id;
              return (
                <button
                  key={incident.id}
                  type="button"
                  data-testid={`incident-marker-${incident.id}`}
                  aria-label={`Inspect incident #${incident.id}: ${incident.title} (${incident.triggerValueLabel})`}
                  title={`${incident.title} · ${incident.triggerValueLabel}`}
                  style={{ left: `${xPct.toFixed(2)}%` }}
                  onPointerDown={(e) => e.stopPropagation()}
                  onPointerMove={(e) => e.stopPropagation()}
                  onKeyDown={(e) => e.stopPropagation()}
                  onClick={(e) => {
                    e.stopPropagation();
                    onSelectIncident?.(incident.id);
                  }}
                  className={cn(
                    "pointer-events-auto absolute top-0 inline-flex h-5 w-5 -translate-x-1/2 cursor-pointer items-center justify-center rounded-full transition-transform duration-150 hover:scale-110",
                    isSelected
                      ? "bg-[var(--surface-raised)] ring-1 ring-[var(--accent)]"
                      : "hover:bg-[var(--surface-raised)]/80",
                  )}
                >
                  <svg
                    viewBox="0 0 12 12"
                    aria-hidden="true"
                    className="h-2.5 w-2.5"
                  >
                    <path
                      d="M6 1L11 6L6 11L1 6Z"
                      fill={
                        isCritical
                          ? "var(--signal-danger)"
                          : "var(--signal-warn)"
                      }
                    />
                  </svg>
                </button>
              );
            })}
          </div>
        ) : null}

        {/* Calibrated Scale & Time Axis Footer */}
        <div className="mt-0.5 flex items-center justify-between font-mono text-xs tabular-nums text-[var(--ink-muted)]">
          <span>{formatRelativeAgeSeconds(windowSpanSeconds)}</span>
          <span>{formatRelativeAgeSeconds(midSpanSeconds)}</span>
          <span className="flex items-center gap-2">
            <span>{isFpsLens ? `0–${fpsMax} FPS` : "0–100%"}</span>
            <span aria-hidden="true">·</span>
            <span>Now</span>
          </span>
        </div>
      </div>

      {/* Keyboard-scrub polite live region (no role="status" to avoid colliding with view status region) */}
      <div
        aria-live="polite"
        aria-atomic="true"
        data-testid="scope-live-announcement"
        className="sr-only"
      >
        {keyboardAnnouncement}
      </div>
    </section>
  );
}
