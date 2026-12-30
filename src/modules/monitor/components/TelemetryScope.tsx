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
import {
  SegmentedControl,
  type SegmentedOption,
} from "@/shared/ui/SegmentedControl";
import { StatusDot } from "@/shared/ui/StatusDot";
import {
  MONITOR_WINDOW_SAMPLES,
  buildPlotPoints,
  buildTimeRules,
  spreadLabels,
  toAreaPath,
  toLinePath,
  type PlotPoint,
} from "../chartGeometry";
import {
  computeSeriesStats,
  formatFps,
  formatPercent,
  formatRelativeAgeSeconds,
  formatTemperature,
  formatWatts,
  resolveRelativeAge,
} from "../monitorFormatting";
import { usePlotSize } from "./usePlotSize";

export type ScopeLens = "all" | "cpu" | "memory" | "gpu" | "fps";

export interface TelemetryScopeProps {
  history: readonly TelemetryHistoryPoint[];
  lens: ScopeLens;
  hasGpu: boolean;
  sampleIntervalMs: number;
  paused: boolean;
  incidents?: readonly FlightIncident[];
  incidentsOpen?: boolean;
  /** Index into `history` under the cursor, or null while following live values. */
  scrubIndex: number | null;
  selectedIncidentId?: number | null;
  onLensChange: (lens: ScopeLens) => void;
  onScrubIndexChange: (index: number | null) => void;
  onTogglePaused: () => void;
  onToggleIncidents?: () => void;
  onSelectIncident?: (id: number) => void;
}

interface TraceDefinition {
  id: string;
  label: string;
  color: string;
  read: (point: TelemetryHistoryPoint) => number | null | undefined;
  format: (value: number | null | undefined) => string;
  /** Supporting traces are thinner, dashed, and have a smaller end label. */
  secondary?: boolean;
  testId?: string;
}

interface Trace extends TraceDefinition {
  points: PlotPoint[];
}

const LENS_OPTIONS: readonly SegmentedOption<ScopeLens>[] = [
  { value: "all", label: "All" },
  { value: "cpu", label: "CPU" },
  { value: "gpu", label: "GPU" },
  { value: "memory", label: "Memory" },
  { value: "fps", label: "FPS" },
];

const CPU_TRACE: TraceDefinition = {
  id: "cpu",
  label: "CPU",
  color: "var(--series-cpu)",
  read: (point) => point.cpuUsagePercent,
  format: formatPercent,
};
const GPU_TRACE: TraceDefinition = {
  id: "gpu",
  label: "GPU",
  color: "var(--series-gpu)",
  read: (point) => point.gpuUsagePercent,
  format: formatPercent,
};
const MEMORY_TRACE: TraceDefinition = {
  id: "memory",
  label: "Memory",
  color: "var(--series-memory)",
  read: (point) => point.ramUsagePercent,
  format: formatPercent,
};
const CPU_TEMPERATURE_TRACE: TraceDefinition = {
  id: "cpu-temperature",
  label: "Temp",
  color: "var(--series-secondary)",
  read: (point) => point.cpuTemperatureC,
  format: formatTemperature,
  secondary: true,
};
const GPU_TEMPERATURE_TRACE: TraceDefinition = {
  ...CPU_TEMPERATURE_TRACE,
  id: "gpu-temperature",
  read: (point) => point.gpuTemperatureC,
};
const COMMIT_TRACE: TraceDefinition = {
  id: "commit",
  label: "Commit",
  color: "var(--series-secondary)",
  read: (point) => point.commitUsagePercent,
  format: formatPercent,
  secondary: true,
  testId: "scope-commit-trace",
};
const FPS_TRACE: TraceDefinition = {
  id: "fps",
  label: "",
  color: "var(--series-fps)",
  read: (point) => point.fps,
  format: formatFps,
};
const FPS_LOW_TRACE: TraceDefinition = {
  id: "fps-low",
  label: "1% low",
  color: "var(--series-secondary)",
  read: (point) => point.fps1PercentLow,
  format: (value) =>
    value != null && Number.isFinite(value) ? `${Math.round(value)}` : "—",
  secondary: true,
};

/** Drawn in this order, so the last trace of a lens is on top and is its primary one. */
const LENS_TRACES: Record<ScopeLens, readonly TraceDefinition[]> = {
  all: [MEMORY_TRACE, GPU_TRACE, CPU_TRACE],
  cpu: [CPU_TEMPERATURE_TRACE, CPU_TRACE],
  gpu: [GPU_TEMPERATURE_TRACE, GPU_TRACE],
  memory: [COMMIT_TRACE, MEMORY_TRACE],
  fps: [FPS_LOW_TRACE, FPS_TRACE],
};

const NO_POINTS: PlotPoint[] = [];
const TENTHS = Array.from({ length: 11 }, (_, i) => i / 10);
const END_LABEL_GAP_PX = 22;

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

interface TraceDotProps {
  color: string;
  /** Position inside the plot, 0 to 1. */
  x: number;
  y: number;
  hollow?: boolean;
  testId?: string;
}

/** The ring in the sheet color keeps the dot readable where lines cross. */
function TraceDot({ color, x, y, hollow = false, testId }: TraceDotProps) {
  return (
    <span
      data-testid={testId}
      aria-hidden="true"
      className={cn(
        "pointer-events-none absolute h-2 w-2 -translate-x-1/2 -translate-y-1/2 rounded-full ring-2 ring-[var(--surface)]",
        hollow && "border-2 bg-[var(--surface)]",
      )}
      style={{
        left: `${x * 100}%`,
        top: `${y * 100}%`,
        ...(hollow ? { borderColor: color } : { backgroundColor: color }),
      }}
    />
  );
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
  scrubIndex,
  onLensChange,
  onScrubIndexChange,
  onTogglePaused,
  onToggleIncidents,
  onSelectIncident,
}: TelemetryScopeProps) {
  const areaGradId = useId();
  const canvasRef = useRef<HTMLDivElement | null>(null);
  const [keyboardAnnouncement, setKeyboardAnnouncement] = useState("");
  const size = usePlotSize(canvasRef);

  const count = history.length;
  const totalSlots = Math.max(MONITOR_WINDOW_SAMPLES, count);
  const effectiveScrubIndex =
    scrubIndex !== null && count > 0
      ? Math.min(count - 1, Math.max(0, scrubIndex))
      : null;

  const isFpsLens = lens === "fps";
  const scaleMax = useMemo(
    () => (isFpsLens ? resolveFpsScaleMax(history) : 100),
    [history, isFpsLens],
  );

  const traces = useMemo<Trace[]>(
    () =>
      LENS_TRACES[lens]
        .filter((trace) => hasGpu || !trace.id.startsWith("gpu"))
        .map((trace) => ({
          ...trace,
          color:
            trace === COMMIT_TRACE &&
            (history.at(-1)?.commitUsagePercent ?? 0) >= 85
              ? "var(--signal-warn)"
              : trace.color,
          points: buildPlotPoints(
            history.map(trace.read),
            totalSlots,
            scaleMax,
            size,
          ),
        })),
    [hasGpu, history, lens, scaleMax, size, totalSlots],
  );
  const primary = traces.at(-1) ?? null;
  const primaryPoints = primary?.points ?? NO_POINTS;
  const primaryStats = useMemo(
    () =>
      computeSeriesStats(
        history.map((point) => LENS_TRACES[lens].at(-1)?.read(point)),
      ),
    [history, lens],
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
      const slot = Math.round(ratio * Math.max(1, totalSlots - 1));
      onScrubIndexChange(
        Math.min(count - 1, Math.max(0, slot - (totalSlots - count))),
      );
    },
    [count, onScrubIndexChange, totalSlots],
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
        onScrubIndexChange(nextIndex);
        announceScrubPoint(nextIndex);
      } else if (event.key === "ArrowRight") {
        event.preventDefault();
        if (effectiveScrubIndex === null) {
          const nextIndex = count - 1;
          onScrubIndexChange(nextIndex);
          announceScrubPoint(nextIndex);
        } else if (effectiveScrubIndex >= count - 1) {
          onScrubIndexChange(null);
          setKeyboardAnnouncement("Returned to live telemetry.");
        } else {
          const nextIndex = effectiveScrubIndex + 1;
          onScrubIndexChange(nextIndex);
          announceScrubPoint(nextIndex);
        }
      } else if (event.key === "Home") {
        event.preventDefault();
        onScrubIndexChange(0);
        announceScrubPoint(0);
      } else if (event.key === "End" || event.key === "Escape") {
        event.preventDefault();
        onScrubIndexChange(null);
        if (effectiveScrubIndex !== null) {
          setKeyboardAnnouncement("Returned to live telemetry.");
        }
      }
    },
    [
      announceScrubPoint,
      count,
      effectiveScrubIndex,
      onScrubIndexChange,
      onTogglePaused,
      paused,
    ],
  );

  const scrubbedAgeSec =
    effectiveScrubIndex !== null
      ? resolveRelativeAge(history, effectiveScrubIndex, sampleIntervalMs)
      : null;
  const scrubX =
    effectiveScrubIndex === null
      ? null
      : count === 1
        ? size.width
        : ((totalSlots - count + effectiveScrubIndex) /
            Math.max(1, totalSlots - 1)) *
          size.width;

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

  const windowSpanSeconds =
    ((totalSlots - 1) * Math.max(250, sampleIntervalMs)) / 1000;
  const timeRules = useMemo(
    () => buildTimeRules(windowSpanSeconds, size.width),
    [size.width, windowSpanSeconds],
  );

  const noFpsSamples = isFpsLens && primaryPoints.length === 0;
  const singleLens = lens !== "all";
  const peakPoint =
    singleLens && scrubX === null && primaryPoints.length > 2
      ? primaryPoints.find((point) => point.index === primaryStats.peakIndex)
      : undefined;
  const memoryBaseline = lens === "memory" ? primaryPoints[0] : undefined;

  const endLabels = useMemo(() => {
    const live = traces.flatMap((trace) => {
      const last = trace.points.at(-1);
      return last && last.index === count - 1 ? [{ trace, last }] : [];
    });
    const placed = spreadLabels(
      live.map(({ trace, last }) => ({ id: trace.id, y: last.y })),
      END_LABEL_GAP_PX,
      0,
      size.height,
    );
    return live.map(({ trace, last }) => ({
      trace,
      last,
      top: placed.get(trace.id) ?? last.y,
    }));
  }, [count, size.height, traces]);

  const scopeName =
    lens === "all"
      ? "Combined CPU, memory, and GPU"
      : lens === "fps"
        ? "FPS"
        : (primary?.label ?? "GPU");
  const formatPrimary = isFpsLens ? formatFps : formatPercent;
  const ariaSummary = `${scopeName} telemetry scope: current ${formatPrimary(primaryPoints.at(-1)?.value)}, peak ${formatPrimary(primaryStats.peak)}. Use left and right arrow keys to inspect history or space to pause.`;

  return (
    <section aria-label="Live telemetry scope">
      <div className="flex min-h-8 flex-wrap items-center justify-between gap-x-4 gap-y-2">
        <SegmentedControl
          options={LENS_OPTIONS}
          value={lens}
          size="compact"
          ariaLabel="Scope channel filter"
          onChange={onLensChange}
        />

        <div className="flex min-w-0 items-center justify-end gap-4 text-[0.8125rem]">
          {/* Fixed one-line hint: the scrubbed values appear in the table below. */}
          {effectiveScrubIndex !== null ? (
            <span className="hidden text-[var(--ink-secondary)] @2xl:inline">
              Esc returns to live values
            </span>
          ) : paused ? (
            <span className="font-medium text-[var(--signal-warn)]">
              Paused
            </span>
          ) : (
            <span className="hidden text-[var(--ink-muted)] @2xl:inline">
              Hover or press ←/→ to look back
            </span>
          )}

          {onToggleIncidents ? (
            <button
              type="button"
              aria-expanded={incidentsOpen}
              onClick={onToggleIncidents}
              className={cn(
                "caliber-pressable inline-flex h-8 cursor-pointer items-center gap-2 rounded-lg px-3 text-[0.8125rem] font-medium",
                incidentsOpen
                  ? "bg-[var(--fill-hover)] text-[var(--ink-primary)]"
                  : "bg-[var(--fill)] text-[var(--ink-secondary)] hover:bg-[var(--fill-hover)] hover:text-[var(--ink-primary)]",
              )}
            >
              <StatusDot tone={highestIncidentTone} />
              <span>Flight Recorder</span>
              {incidents.length > 0 ? (
                <span className="tabular-nums text-[var(--ink-primary)]">
                  {incidents.length}
                </span>
              ) : null}
            </button>
          ) : null}
        </div>
      </div>

      {/* The scale hangs in the page margin, so the plot aligns with the heading and table. */}
      <div className="mt-2 pt-6 pr-[6.75rem] pb-2">
        <div
          ref={canvasRef}
          role="application"
          aria-roledescription="telemetry timeline"
          tabIndex={0}
          aria-label={ariaSummary}
          onPointerMove={handlePointerScrub}
          onPointerDown={handlePointerScrub}
          onPointerLeave={() => onScrubIndexChange(null)}
          onKeyDown={handleKeyDown}
          className="relative h-[clamp(12rem,38vh,30rem)] cursor-crosshair select-none"
        >
          <svg
            aria-hidden="true"
            viewBox={`0 0 ${size.width} ${size.height}`}
            preserveAspectRatio="none"
            className="block h-full w-full overflow-visible"
          >
            <defs>
              <linearGradient id={areaGradId} x1="0" y1="0" x2="0" y2="1">
                <stop
                  offset="0%"
                  stopColor={primary?.color}
                  stopOpacity="0.2"
                />
                <stop offset="100%" stopColor={primary?.color} stopOpacity="0" />
              </linearGradient>
            </defs>

            <g shapeRendering="crispEdges" strokeWidth="1">
              {/* Minor rules first, so a major rule is never crossed by a lighter one. */}
              {[false, true].map((major) => (
                <g
                  key={major ? "major" : "minor"}
                  stroke={major ? "var(--grid-major)" : "var(--grid-minor)"}
                >
                  {timeRules
                    .filter((rule) => rule.major === major)
                    .map((rule) => {
                      const x = Math.round(rule.fraction * size.width);
                      return (
                        <line
                          key={rule.ageSeconds}
                          x1={x}
                          x2={x}
                          y1={0}
                          y2={size.height}
                        />
                      );
                    })}
                  {TENTHS.filter((t) => (t * 10) % 5 === 0 === major).map(
                    (t) => {
                      const y = Math.round(t * size.height);
                      return (
                        <line key={t} x1={0} x2={size.width} y1={y} y2={y} />
                      );
                    },
                  )}
                </g>
              ))}
              {visibleMarkers.map(({ incident, xPct }) => (
                <line
                  key={incident.id}
                  x1={(xPct / 100) * size.width}
                  x2={(xPct / 100) * size.width}
                  y1={0}
                  y2={size.height}
                  stroke={
                    incident.severity === "critical"
                      ? "var(--signal-danger)"
                      : "var(--signal-warn)"
                  }
                />
              ))}
              {/* First sample in the window: shows how far memory has drifted. */}
              {memoryBaseline ? (
                <line
                  x1={0}
                  x2={size.width}
                  y1={memoryBaseline.y}
                  y2={memoryBaseline.y}
                  stroke="var(--border-strong)"
                  strokeDasharray="2 4"
                />
              ) : null}
            </g>

            {singleLens && primaryPoints.length > 0 ? (
              <path
                d={toAreaPath(primaryPoints, size.height)}
                fill={`url(#${areaGradId})`}
              />
            ) : null}

            {traces.map((trace) =>
              trace.points.length > 0 ? (
                <path
                  key={trace.id}
                  data-testid={trace.testId}
                  d={toLinePath(trace.points)}
                  fill="none"
                  stroke={trace.color}
                  strokeWidth={
                    trace.secondary ? 1.5 : trace === primary ? 2.5 : 2
                  }
                  strokeDasharray={trace.secondary ? "5 4" : undefined}
                  strokeLinecap="round"
                  strokeLinejoin="round"
                />
              ) : null,
            )}

            {scrubX !== null ? (
              <line
                x1={scrubX}
                x2={scrubX}
                y1={0}
                y2={size.height}
                stroke="var(--ink-primary)"
                strokeWidth="1"
                shapeRendering="crispEdges"
              />
            ) : null}
          </svg>

          {/* Scale */}
          {[1, 0.5, 0].map((fraction) => (
            <span
              key={fraction}
              aria-hidden="true"
              className="pointer-events-none absolute right-full mr-2 -translate-y-1/2 text-xs leading-none tabular-nums text-[var(--ink-muted)]"
              style={{ top: `${(1 - fraction) * 100}%` }}
            >
              {Math.round(scaleMax * fraction)}
            </span>
          ))}

          {/* Time */}
          {timeRules
            .filter(
              (rule) =>
                rule.major &&
                // The cursor chip replaces the label it would cover.
                (scrubX === null ||
                  Math.abs(rule.fraction * size.width - scrubX) > 44),
            )
            .map((rule) => (
              <span
                key={rule.ageSeconds}
                aria-hidden="true"
                className={cn(
                  "pointer-events-none absolute bottom-full mb-2 -translate-x-1/2 text-xs leading-none whitespace-nowrap tabular-nums",
                  rule.ageSeconds === 0
                    ? "font-semibold text-[var(--ink-primary)]"
                    : "text-[var(--ink-muted)]",
                )}
                style={{ left: `${rule.fraction * 100}%` }}
              >
                {formatRelativeAgeSeconds(rule.ageSeconds)}
              </span>
            ))}
          {scrubX !== null ? (
            <span
              aria-hidden="true"
              className="pointer-events-none absolute bottom-full z-10 mb-1 -translate-x-1/2 rounded-[0.3125rem] bg-[var(--accent-solid)] px-1.5 py-1 text-xs leading-none font-semibold whitespace-nowrap tabular-nums text-[var(--accent-on-solid)]"
              style={{ left: `${(scrubX / size.width) * 100}%` }}
            >
              {formatRelativeAgeSeconds(scrubbedAgeSec)}
            </span>
          ) : null}

          {/* Every line ends at its own value and name, so the chart needs no legend. */}
          <div aria-hidden="true" data-testid="scope-end-labels">
            {endLabels.map(({ trace, last, top }) => (
              <span key={trace.id} className="pointer-events-none">
                <TraceDot color={trace.color} x={1} y={last.y / size.height} />
                <span
                  className="absolute left-full ml-3 flex -translate-y-1/2 items-baseline gap-1.5 text-xs leading-none font-medium whitespace-nowrap tabular-nums text-[var(--ink-secondary)]"
                  style={{ top: `${(top / size.height) * 100}%` }}
                >
                  <span
                    className={cn(
                      "font-semibold tracking-[-0.015em]",
                      trace.secondary ? "text-[0.875rem]" : "text-[1.1875rem]",
                    )}
                    style={{ color: trace.color }}
                  >
                    {trace.format(last.value)}
                  </span>
                  {trace.label}
                </span>
              </span>
            ))}
          </div>

          {peakPoint && primary ? (
            <TraceDot
              hollow
              color={primary.color}
              x={peakPoint.x / size.width}
              y={peakPoint.y / size.height}
            />
          ) : null}

          {effectiveScrubIndex !== null
            ? traces.map((trace) => {
                const point = trace.points.find(
                  (candidate) => candidate.index === effectiveScrubIndex,
                );
                return point ? (
                  <TraceDot
                    key={trace.id}
                    testId={trace === primary ? "scope-scrub-dot" : undefined}
                    color={trace.color}
                    x={point.x / size.width}
                    y={point.y / size.height}
                  />
                ) : null;
              })
            : null}

          {noFpsSamples ? (
            <div className="absolute inset-0 flex flex-col items-center justify-center gap-1 text-center">
              <p className="bg-[var(--surface)] px-2 text-[0.875rem] font-medium text-[var(--ink-primary)]">
                No active frame-pacing samples in this window
              </p>
              <p className="max-w-[46ch] bg-[var(--surface)] px-2 text-[0.8125rem] text-[var(--ink-secondary)]">
                Enable FPS tracking below and launch a game to plot live FPS and
                1% low curves.
              </p>
            </div>
          ) : null}

          {visibleMarkers.map(({ incident, xPct }) => {
            const isSelected =
              incidentsOpen && selectedIncidentId === incident.id;
            return (
              <button
                key={incident.id}
                type="button"
                data-testid={`incident-marker-${incident.id}`}
                aria-label={`Inspect incident #${incident.id}: ${incident.title} (${incident.triggerValueLabel})`}
                title={`${incident.title}, ${incident.triggerValueLabel}`}
                style={{ left: `${xPct.toFixed(2)}%` }}
                onPointerDown={(e) => e.stopPropagation()}
                onPointerMove={(e) => e.stopPropagation()}
                onKeyDown={(e) => e.stopPropagation()}
                onClick={(e) => {
                  e.stopPropagation();
                  onSelectIncident?.(incident.id);
                }}
                className={cn(
                  "absolute top-0 inline-flex h-6 w-6 -translate-x-1/2 -translate-y-1/2 cursor-pointer items-center justify-center rounded-full",
                  isSelected && "ring-2 ring-[var(--ink-primary)]",
                )}
              >
                <svg viewBox="0 0 12 12" aria-hidden="true" className="h-3 w-3">
                  <path
                    d="M6 0.5L11.5 6L6 11.5L0.5 6Z"
                    fill={
                      incident.severity === "critical"
                        ? "var(--signal-danger)"
                        : "var(--signal-warn)"
                    }
                  />
                </svg>
              </button>
            );
          })}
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
