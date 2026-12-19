import { useCallback, useRef, type KeyboardEvent } from "react";
import type { FpsSnapshot, MonitorTelemetryTick } from "@/shared/ipc";
import { cn } from "@/shared/ui/cn";
import { StatusDot, type HealthTone } from "@/shared/ui/StatusDot";
import { Switch } from "@/shared/ui/Switch";
import {
  formatBytesGb,
  formatFps,
  formatFrameTimeMs,
  formatFrequencyGhz,
  formatPercent,
  formatTemperature,
  formatWatts,
} from "../monitorFormatting";

export type MonitorChannel = "cpu" | "memory" | "gpu" | "fps";

export interface ChannelStripProps {
  tick: MonitorTelemetryTick;
  fps: FpsSnapshot;
  selected: MonitorChannel;
  fpsBusy: boolean;
  onSelect: (channel: MonitorChannel) => void;
  onToggleFps: (nextEnabled: boolean) => void;
}

const CHANNEL_ORDER: readonly MonitorChannel[] = [
  "cpu",
  "memory",
  "gpu",
  "fps",
];

function resolveFpsTone(fps: FpsSnapshot): HealthTone {
  if (!fps.enabled || fps.status.state === "disabled") return "disabled";
  if (
    fps.status.state === "running" ||
    fps.status.state === "waiting_for_game"
  ) {
    return "running";
  }
  if (
    fps.status.state === "idle_paused" ||
    fps.status.state === "permission_required" ||
    fps.status.state === "unavailable"
  ) {
    return "degraded";
  }
  return "error";
}

function resolveUsageColor(value: number | null | undefined): string {
  if (value != null && Number.isFinite(value)) {
    if (value >= 92) return "text-[var(--signal-danger)]";
    if (value >= 80) return "text-[var(--signal-warn)]";
  }
  return "text-[var(--ink-primary)]";
}

export function ChannelStrip({
  tick,
  fps,
  selected,
  fpsBusy,
  onSelect,
  onToggleFps,
}: ChannelStripProps) {
  const tabRefs = useRef<Partial<Record<MonitorChannel, HTMLButtonElement | null>>>(
    {},
  );

  const handleTabKeyDown = useCallback(
    (event: KeyboardEvent<HTMLButtonElement>, current: MonitorChannel) => {
      const idx = CHANNEL_ORDER.indexOf(current);
      if (idx === -1) return;
      let target: MonitorChannel | undefined;
      if (event.key === "ArrowRight") {
        target = CHANNEL_ORDER[(idx + 1) % CHANNEL_ORDER.length];
      } else if (event.key === "ArrowLeft") {
        target =
          CHANNEL_ORDER[(idx - 1 + CHANNEL_ORDER.length) % CHANNEL_ORDER.length];
      } else if (event.key === "Home") {
        target = CHANNEL_ORDER[0];
      } else if (event.key === "End") {
        target = CHANNEL_ORDER[CHANNEL_ORDER.length - 1];
      }
      if (!target) return;
      event.preventDefault();
      onSelect(target);
      tabRefs.current[target]?.focus();
    },
    [onSelect],
  );

  const commitPct =
    tick.ram.commit?.usagePercent != null &&
    Number.isFinite(tick.ram.commit.usagePercent)
      ? tick.ram.commit.usagePercent
      : null;

  const memorySecondaryClass =
    commitPct !== null && commitPct >= 95
      ? "text-[var(--signal-danger)]"
      : commitPct !== null && commitPct >= 88
        ? "text-[var(--signal-warn)]"
        : "text-[var(--ink-secondary)]";

  const memorySecondaryDetail =
    commitPct === null
      ? `${formatBytesGb(tick.ram.availableBytes)} available`
      : commitPct >= 80
        ? `Commit ${formatPercent(commitPct)} · ${formatBytesGb(tick.ram.availableBytes)} free`
        : `${formatBytesGb(tick.ram.availableBytes)} available · Commit ${formatPercent(commitPct)}`;

  const fpsDisabled = !fps.enabled || fps.status.state === "disabled";
  const fpsTone = resolveFpsTone(fps);

  const fpsPrimaryValue = fpsDisabled
    ? "Off"
    : fps.status.state === "running" && fps.sample
      ? formatFps(fps.sample.fps)
      : fps.status.state === "waiting_for_game"
        ? "Waiting"
        : fps.status.state === "idle_paused"
          ? "Paused"
          : fps.status.state === "permission_required"
            ? "Setup"
            : "—";

  const fpsSecondaryDetail = fpsDisabled
    ? "Zero Cost"
    : fps.status.state === "running" && fps.sample
      ? `${fps.sample.processName} · ${formatFrameTimeMs(fps.sample.frameTimeMs)}`
      : fps.status.state === "waiting_for_game"
        ? "Ready for game"
        : fps.status.state === "idle_paused"
          ? "Auto-paused on idle"
          : fps.status.state === "permission_required"
            ? "Permission needed"
            : "Provider unavailable";

  return (
    <div
      role="tablist"
      aria-label="Hardware telemetry channels"
      className="caliber-channel-grid border-t border-[var(--border-subtle)]"
    >
      {/* CPU Channel */}
      <button
        ref={(el) => {
          tabRefs.current.cpu = el;
        }}
        id="monitor-tab-cpu"
        type="button"
        role="tab"
        tabIndex={selected === "cpu" ? 0 : -1}
        aria-selected={selected === "cpu"}
        aria-controls="monitor-lens-panel"
        onClick={() => onSelect("cpu")}
        onKeyDown={(e) => handleTabKeyDown(e, "cpu")}
        className={cn(
          "caliber-channel-cell group relative flex min-w-0 cursor-pointer flex-col gap-1 px-4 py-3 text-left transition-colors duration-150",
          selected === "cpu"
            ? "bg-[var(--surface-hover)]/65"
            : "hover:bg-[var(--surface-hover)]/35",
        )}
      >
        <div className="flex items-baseline justify-between gap-2">
          <span
            className={cn(
              "text-[0.8125rem] font-semibold tracking-[-0.01em]",
              selected === "cpu"
                ? "text-[var(--ink-primary)]"
                : "text-[var(--ink-secondary)] group-hover:text-[var(--ink-primary)]",
            )}
          >
            CPU
          </span>
          <span
            aria-live="off"
            className="font-mono text-xs tabular-nums text-[var(--ink-muted)]"
          >
            {formatFrequencyGhz(tick.cpu.frequencyMhz)}
          </span>
        </div>

        <span
          aria-live="off"
          className={cn(
            "text-[1.75rem] font-medium leading-[1.15] tracking-[-0.03em] tabular-nums",
            resolveUsageColor(tick.cpu.usagePercent),
          )}
        >
          {formatPercent(tick.cpu.usagePercent)}
        </span>

        <span
          aria-live="off"
          className="truncate font-mono text-xs tabular-nums text-[var(--ink-secondary)]"
        >
          {tick.cpu.temperatureC != null
            ? `${formatTemperature(tick.cpu.temperatureC)}${tick.cpu.powerWatts != null ? ` · ${formatWatts(tick.cpu.powerWatts)}` : ""}`
            : `${tick.cpu.physicalCores}c / ${tick.cpu.logicalCores}t`}
        </span>

        {selected === "cpu" ? (
          <span
            aria-hidden="true"
            className="pointer-events-none absolute inset-x-0 bottom-0 border-b-2 border-[var(--accent)] forced-colors:border-[Highlight]"
          />
        ) : null}
      </button>

      {/* Memory Channel */}
      <button
        ref={(el) => {
          tabRefs.current.memory = el;
        }}
        id="monitor-tab-memory"
        type="button"
        role="tab"
        tabIndex={selected === "memory" ? 0 : -1}
        aria-selected={selected === "memory"}
        aria-controls="monitor-lens-panel"
        onClick={() => onSelect("memory")}
        onKeyDown={(e) => handleTabKeyDown(e, "memory")}
        className={cn(
          "caliber-channel-cell group relative flex min-w-0 cursor-pointer flex-col gap-1 px-4 py-3 text-left transition-colors duration-150",
          selected === "memory"
            ? "bg-[var(--surface-hover)]/65"
            : "hover:bg-[var(--surface-hover)]/35",
        )}
      >
        <div className="flex items-baseline justify-between gap-2">
          <span
            className={cn(
              "text-[0.8125rem] font-semibold tracking-[-0.01em]",
              selected === "memory"
                ? "text-[var(--ink-primary)]"
                : "text-[var(--ink-secondary)] group-hover:text-[var(--ink-primary)]",
            )}
          >
            Memory
          </span>
          <span
            aria-live="off"
            className="font-mono text-xs tabular-nums text-[var(--ink-muted)]"
          >
            {formatBytesGb(tick.ram.usedBytes)} /{" "}
            {formatBytesGb(tick.ram.totalBytes)}
          </span>
        </div>

        <span
          aria-live="off"
          className={cn(
            "text-[1.75rem] font-medium leading-[1.15] tracking-[-0.03em] tabular-nums",
            resolveUsageColor(tick.ram.usagePercent),
          )}
        >
          {formatPercent(tick.ram.usagePercent)}
        </span>

        <span
          aria-live="off"
          className={cn(
            "truncate font-mono text-xs tabular-nums",
            memorySecondaryClass,
          )}
        >
          {memorySecondaryDetail}
        </span>

        {selected === "memory" ? (
          <span
            aria-hidden="true"
            className="pointer-events-none absolute inset-x-0 bottom-0 border-b-2 border-[var(--accent)] forced-colors:border-[Highlight]"
          />
        ) : null}
      </button>

      {/* GPU Channel */}
      <button
        ref={(el) => {
          tabRefs.current.gpu = el;
        }}
        id="monitor-tab-gpu"
        type="button"
        role="tab"
        tabIndex={selected === "gpu" ? 0 : -1}
        aria-selected={selected === "gpu"}
        aria-controls="monitor-lens-panel"
        onClick={() => onSelect("gpu")}
        onKeyDown={(e) => handleTabKeyDown(e, "gpu")}
        className={cn(
          "caliber-channel-cell group relative flex min-w-0 cursor-pointer flex-col gap-1 px-4 py-3 text-left transition-colors duration-150",
          selected === "gpu"
            ? "bg-[var(--surface-hover)]/65"
            : "hover:bg-[var(--surface-hover)]/35",
        )}
      >
        <div className="flex items-baseline justify-between gap-2">
          <span
            className={cn(
              "text-[0.8125rem] font-semibold tracking-[-0.01em]",
              selected === "gpu"
                ? "text-[var(--ink-primary)]"
                : "text-[var(--ink-secondary)] group-hover:text-[var(--ink-primary)]",
            )}
          >
            GPU
          </span>
          <span className="truncate font-mono text-xs text-[var(--ink-muted)]">
            {tick.gpu
              ? tick.gpu.source === "nvml"
                ? "NVIDIA"
                : "HWiNFO"
              : "Unavailable"}
          </span>
        </div>

        <span
          aria-live="off"
          className={cn(
            "text-[1.75rem] font-medium leading-[1.15] tracking-[-0.03em] tabular-nums",
            tick.gpu
              ? resolveUsageColor(tick.gpu.usagePercent)
              : "text-[var(--ink-muted)]",
          )}
        >
          {tick.gpu ? formatPercent(tick.gpu.usagePercent) : "—"}
        </span>

        <span
          aria-live="off"
          className="truncate font-mono text-xs tabular-nums text-[var(--ink-secondary)]"
        >
          {tick.gpu
            ? `${formatTemperature(tick.gpu.temperatureC)}${tick.gpu.memoryUsedBytes != null ? ` · ${formatBytesGb(tick.gpu.memoryUsedBytes)} VRAM` : ""}`
            : "No GPU telemetry"}
        </span>

        {selected === "gpu" ? (
          <span
            aria-hidden="true"
            className="pointer-events-none absolute inset-x-0 bottom-0 border-b-2 border-[var(--accent)] forced-colors:border-[Highlight]"
          />
        ) : null}
      </button>

      {/* FPS Channel with Inline Switch */}
      <div
        className={cn(
          "caliber-channel-cell relative flex min-w-0 flex-col transition-colors duration-150",
          selected === "fps"
            ? "bg-[var(--surface-hover)]/65"
            : "hover:bg-[var(--surface-hover)]/35",
        )}
      >
        <div className="flex items-center justify-between gap-2 px-4 pt-3">
          <button
            ref={(el) => {
              tabRefs.current.fps = el;
            }}
            id="monitor-tab-fps"
            type="button"
            role="tab"
            tabIndex={selected === "fps" ? 0 : -1}
            aria-selected={selected === "fps"}
            aria-controls="monitor-lens-panel"
            onClick={() => onSelect("fps")}
            onKeyDown={(e) => handleTabKeyDown(e, "fps")}
            className="flex min-w-0 flex-1 cursor-pointer items-center gap-1.5 text-left"
          >
            <StatusDot tone={fpsTone} />
            <span
              className={cn(
                "text-[0.8125rem] font-semibold tracking-[-0.01em]",
                selected === "fps"
                  ? "text-[var(--ink-primary)]"
                  : "text-[var(--ink-secondary)] hover:text-[var(--ink-primary)]",
              )}
            >
              FPS
            </span>
          </button>

          <Switch
            checked={fps.enabled}
            busy={fpsBusy}
            ariaLabel="Toggle FPS tracking"
            onChange={onToggleFps}
          />
        </div>

        <button
          type="button"
          tabIndex={-1}
          aria-label="Inspect FPS telemetry"
          onClick={() => onSelect("fps")}
          className="flex flex-1 cursor-pointer flex-col gap-1 px-4 pt-1 pb-3 text-left"
        >
          <span
            aria-live="off"
            className={cn(
              "text-[1.75rem] font-medium leading-[1.15] tracking-[-0.03em] tabular-nums",
              fpsDisabled
                ? "text-[var(--ink-muted)]"
                : "text-[var(--ink-primary)]",
            )}
          >
            {fpsPrimaryValue}
          </span>

          <span
            aria-live="off"
            className="truncate font-mono text-xs tabular-nums text-[var(--ink-secondary)]"
          >
            {fpsSecondaryDetail}
          </span>
        </button>

        {selected === "fps" ? (
          <span
            aria-hidden="true"
            className="pointer-events-none absolute inset-x-0 bottom-0 border-b-2 border-[var(--accent)] forced-colors:border-[Highlight]"
          />
        ) : null}
      </div>
    </div>
  );
}
