import { useMemo, useRef, type KeyboardEvent, type ReactNode } from "react";
import type {
  FpsSnapshot,
  MonitorTelemetryTick,
  TelemetryHistoryPoint,
} from "@/shared/ipc";
import { cn } from "@/shared/ui/cn";
import { StatusDot } from "@/shared/ui/StatusDot";
import { Switch } from "@/shared/ui/Switch";
import {
  computeSeriesStats,
  formatFps,
  formatFrameTimeMs,
  formatFrequencyGhz,
  formatPercent,
  formatRelativeAgeSeconds,
  formatTemperature,
  formatUsedOfTotalGb,
  formatWatts,
  resolveFpsTone,
} from "../monitorFormatting";

export type MonitorChannel = "cpu" | "memory" | "gpu" | "fps";

export interface ChannelTableProps {
  tick: MonitorTelemetryTick;
  fps: FpsSnapshot;
  history: readonly TelemetryHistoryPoint[];
  /** A past sample to show instead of the live values. */
  inspected: { point: TelemetryHistoryPoint; ageSeconds: number } | null;
  selected: MonitorChannel;
  fpsBusy: boolean;
  onSelect: (channel: MonitorChannel) => void;
  onToggleFps: (nextEnabled: boolean) => void;
}

interface ChannelRow {
  id: MonitorChannel;
  label: string;
  marker: ReactNode;
  now: string;
  nowClass?: string;
  /** Null leaves the cell empty: the channel has no such value. */
  average: string | null;
  peak: string | null;
  temperature: string | null;
  power: string | null;
  detail: string | null;
  detailClass?: string;
}

const COLUMN_LABELS = ["Average", "Peak", "Temperature", "Power"] as const;

/** The color of the channel, until the load itself is the news. */
function resolveUsageColor(
  value: number | null | undefined,
  channelClass: string,
): string {
  if (value == null || !Number.isFinite(value)) {
    return "text-[var(--ink-primary)]";
  }
  if (value >= 92) return "text-[var(--signal-danger)]";
  if (value >= 80) return "text-[var(--signal-warn)]";
  return channelClass;
}

function describeFps(fps: FpsSnapshot): { now: string; detail: string } {
  if (!fps.enabled || fps.status.state === "disabled") {
    return { now: "Off", detail: "No capture process runs" };
  }
  switch (fps.status.state) {
    case "running":
      return fps.sample
        ? {
            now: formatFps(fps.sample.fps),
            detail: `${fps.sample.processName}, ${formatFrameTimeMs(fps.sample.frameTimeMs)}`,
          }
        : { now: "—", detail: "Reading the first frames" };
    case "waiting_for_game":
      return { now: "Waiting", detail: "No game is running" };
    case "idle_paused":
      return { now: "Paused", detail: "No game was running" };
    case "permission_required":
      return { now: "Setup", detail: "Permission needed" };
    default:
      return { now: "—", detail: "Provider unavailable" };
  }
}

function SeriesMark({ color }: { color: string }) {
  return (
    <span
      aria-hidden="true"
      className="mx-[0.1875rem] h-2 w-2 shrink-0 rounded-full"
      style={{ backgroundColor: color }}
    />
  );
}

function ThreadBars({ usage }: { usage: readonly (number | null)[] }) {
  return (
    <span
      aria-hidden="true"
      className="flex h-6 min-w-0 flex-1 items-end justify-end gap-[2px]"
    >
      {usage.map((value, index) => {
        const load =
          value != null && Number.isFinite(value)
            ? Math.min(100, Math.max(0, value))
            : 0;
        return (
          <span
            key={index}
            className="max-w-1.5 min-w-px flex-1 rounded-[1px] bg-[var(--series-cpu)]"
            style={{
              height: `${Math.max(8, load)}%`,
              opacity: 0.5 + load / 200,
            }}
          />
        );
      })}
    </span>
  );
}

export function ChannelTable({
  tick,
  fps,
  history,
  inspected,
  selected,
  fpsBusy,
  onSelect,
  onToggleFps,
}: ChannelTableProps) {
  const tabRefs = useRef<(HTMLButtonElement | null)[]>([]);

  const stats = useMemo(
    () => ({
      cpu: computeSeriesStats(history.map((p) => p.cpuUsagePercent)),
      memory: computeSeriesStats(history.map((p) => p.ramUsagePercent)),
      gpu: computeSeriesStats(history.map((p) => p.gpuUsagePercent)),
      fps: computeSeriesStats(history.map((p) => p.fps)),
    }),
    [history],
  );

  const past = inspected?.point ?? null;
  const readingLabel = inspected
    ? formatRelativeAgeSeconds(inspected.ageSeconds)
    : "Now";

  const cpuPercent = past ? past.cpuUsagePercent : tick.cpu.usagePercent;
  const gpuPercent = past ? past.gpuUsagePercent : tick.gpu?.usagePercent;
  const gpuAsleep = !past && tick.gpu?.asleep === true;
  const ramPercent = past ? past.ramUsagePercent : tick.ram.usagePercent;
  const ramUsedBytes = past ? past.ramUsedBytes : tick.ram.usedBytes;
  const commitPercent = past
    ? past.commitUsagePercent
    : (tick.ram.commit?.usagePercent ?? null);
  const vramUsedBytes = past
    ? past.gpuVramUsedBytes
    : tick.gpu?.memoryUsedBytes;
  const memoryDetailTone =
    commitPercent !== null && commitPercent >= 95
      ? "text-[var(--signal-danger)]"
      : commitPercent !== null && commitPercent >= 88
        ? "text-[var(--signal-warn)]"
        : undefined;
  const fpsText = past
    ? past.fps !== null
      ? { now: formatFps(past.fps), detail: formatFrameTimeMs(past.frameTimeMs) }
      : { now: "—", detail: "No game was running" }
    : describeFps(fps);
  const fpsTone = resolveFpsTone(fps);
  const fpsHasValue = past
    ? past.fps !== null
    : fps.status.state === "running" && fps.sample !== null;

  const rows: readonly ChannelRow[] = [
    {
      id: "cpu",
      label: "CPU",
      marker: <SeriesMark color="var(--series-cpu)" />,
      now: formatPercent(cpuPercent),
      nowClass: resolveUsageColor(cpuPercent, "text-[var(--value-cpu)]"),
      average: formatPercent(stats.cpu.avg),
      peak: formatPercent(stats.cpu.peak),
      temperature: formatTemperature(
        past ? past.cpuTemperatureC : tick.cpu.temperatureC,
      ),
      power: formatWatts(past ? past.cpuPowerWatts : tick.cpu.powerWatts),
      // Thread load and clock are not kept in the history.
      detail: past ? null : formatFrequencyGhz(tick.cpu.frequencyMhz),
    },
    {
      id: "gpu",
      label: "GPU",
      marker: <SeriesMark color="var(--series-gpu)" />,
      now: gpuAsleep ? "Asleep" : formatPercent(gpuPercent),
      nowClass:
        gpuPercent != null && !gpuAsleep
          ? resolveUsageColor(gpuPercent, "text-[var(--value-gpu)]")
          : cn(
              gpuAsleep && "text-[0.9375rem] tracking-normal",
              "text-[var(--ink-muted)]",
            ),
      average: tick.gpu ? formatPercent(stats.gpu.avg) : null,
      peak: tick.gpu ? formatPercent(stats.gpu.peak) : null,
      temperature: tick.gpu
        ? formatTemperature(past ? past.gpuTemperatureC : tick.gpu.temperatureC)
        : null,
      power: tick.gpu && !past ? formatWatts(tick.gpu.powerWatts) : null,
      detail: !tick.gpu
        ? "No GPU telemetry"
        : gpuAsleep
          ? "Powered down while idle"
          : gpuPercent == null
            ? "Load not reported"
            : vramUsedBytes != null && tick.gpu.memoryTotalBytes != null
            ? `${formatUsedOfTotalGb(vramUsedBytes, tick.gpu.memoryTotalBytes)} VRAM`
            : tick.gpu.name,
    },
    {
      id: "memory",
      label: "Memory",
      marker: <SeriesMark color="var(--series-memory)" />,
      now: formatPercent(ramPercent),
      nowClass: resolveUsageColor(ramPercent, "text-[var(--value-memory)]"),
      average: formatPercent(stats.memory.avg),
      peak: formatPercent(stats.memory.peak),
      temperature: null,
      power: null,
      detail: `${formatUsedOfTotalGb(ramUsedBytes, tick.ram.totalBytes)}${
        commitPercent !== null ? `, commit ${formatPercent(commitPercent)}` : ""
      }`,
      detailClass: memoryDetailTone,
    },
    {
      id: "fps",
      label: "FPS",
      // Capture is working: show the series color. Anything else is a state worth a status dot.
      marker:
        fpsTone === "running" ? (
          <SeriesMark color="var(--series-fps)" />
        ) : (
          <span className="flex w-3.5 shrink-0 justify-center">
            <StatusDot tone={fpsTone} />
          </span>
        ),
      now: fpsText.now,
      nowClass: cn(
        fpsHasValue
          ? "text-[var(--value-fps)]"
          : "text-[0.9375rem] tracking-normal",
        !fps.enabled && "text-[var(--ink-muted)]",
      ),
      average: fpsHasValue ? formatFps(stats.fps.avg) : null,
      peak: fpsHasValue ? formatFps(stats.fps.peak) : null,
      temperature: null,
      power: null,
      detail: fpsText.detail,
    },
  ];

  const handleTabKeyDown = (
    event: KeyboardEvent<HTMLButtonElement>,
    index: number,
  ) => {
    let target: number;
    if (event.key === "ArrowDown" || event.key === "ArrowRight") {
      target = (index + 1) % rows.length;
    } else if (event.key === "ArrowUp" || event.key === "ArrowLeft") {
      target = (index - 1 + rows.length) % rows.length;
    } else if (event.key === "Home") {
      target = 0;
    } else if (event.key === "End") {
      target = rows.length - 1;
    } else {
      return;
    }
    event.preventDefault();
    onSelect(rows[target]!.id);
    tabRefs.current[target]?.focus();
  };

  return (
    <div className="-mx-3 grid grid-cols-[minmax(0,1fr)_auto] items-end gap-x-2 pr-3">
      <div className="min-w-0">
        <div
          aria-hidden="true"
          className="caliber-channel-row mx-3 mb-1 h-8 border-b border-[var(--border-subtle)] text-xs text-[var(--ink-muted)]"
        >
          <span>Channel</span>
          <span className="truncate text-right">
            {inspected ? (
              <span className="inline-block rounded-[0.3125rem] bg-[var(--ink-primary)] px-1.5 py-1 leading-none font-medium tabular-nums text-[var(--surface)]">
                {readingLabel}
              </span>
            ) : (
              readingLabel
            )}
          </span>
          {COLUMN_LABELS.map((label) => (
            <span key={label} className="truncate text-right">
              {label}
            </span>
          ))}
          <span className="caliber-channel-detail justify-end">Detail</span>
        </div>

        <div
          role="tablist"
          aria-orientation="vertical"
          aria-label="Hardware telemetry channels"
        >
          {rows.map((row, index) => {
            const isSelected = selected === row.id;
            const cells = [row.average, row.peak, row.temperature, row.power];
            const accessibleName = [
              row.label,
              `${readingLabel} ${row.now}`,
              ...COLUMN_LABELS.map((label, i) =>
                cells[i] != null ? `${label} ${cells[i]}` : null,
              ),
              row.detail,
            ]
              .filter(Boolean)
              .join(", ");
            return (
              <button
                key={row.id}
                ref={(el) => {
                  tabRefs.current[index] = el;
                }}
                id={`monitor-tab-${row.id}`}
                type="button"
                role="tab"
                tabIndex={isSelected ? 0 : -1}
                aria-selected={isSelected}
                aria-controls="monitor-lens-panel"
                aria-label={accessibleName}
                onClick={() => onSelect(row.id)}
                onKeyDown={(event) => handleTabKeyDown(event, index)}
                className={cn(
                  "caliber-channel-row h-12 w-full cursor-pointer rounded-[0.625rem] px-3 text-left text-[0.875rem] tabular-nums text-[var(--ink-secondary)] transition-colors duration-150 focus-visible:-outline-offset-2",
                  isSelected
                    ? "bg-[var(--surface-hover)] forced-colors:bg-[Highlight] forced-colors:text-[HighlightText]"
                    : "hover:bg-[var(--surface-hover)]/50",
                )}
              >
                <span className="flex min-w-0 items-center gap-2.5 text-[0.9375rem] font-medium text-[var(--ink-primary)] forced-colors:text-inherit">
                  {row.marker}
                  {row.label}
                </span>

                <span
                  className={cn(
                    "text-right text-[1.3125rem] leading-none font-semibold tracking-[-0.02em] text-[var(--ink-primary)] forced-colors:text-inherit",
                    row.nowClass,
                  )}
                >
                  {row.now}
                </span>

                {cells.map((cell, cellIndex) => (
                  <span
                    key={COLUMN_LABELS[cellIndex]}
                    className="truncate text-right"
                  >
                    {cell}
                  </span>
                ))}

                <span className="caliber-channel-detail min-w-0 items-center justify-end gap-3 text-[0.875rem]">
                  {row.id === "cpu" && !past ? (
                    <ThreadBars usage={tick.cpu.perCoreUsage} />
                  ) : null}
                  <span className={cn("truncate", row.detailClass)}>
                    {row.detail}
                  </span>
                </span>
              </button>
            );
          })}
        </div>
      </div>

      <div className="flex h-12 shrink-0 items-center">
        <Switch
          checked={fps.enabled}
          busy={fpsBusy}
          ariaLabel="Toggle FPS tracking"
          onChange={onToggleFps}
        />
      </div>
    </div>
  );
}
