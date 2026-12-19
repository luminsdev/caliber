import { useId, useMemo, type CSSProperties } from "react";
import {
  AlertTriangle,
  ArrowUpRight,
  Gamepad2,
  Info,
  PictureInPicture2,
  Play,
  RotateCw,
} from "lucide-react";
import type {
  FpsProviderKind,
  FpsSnapshot,
  MonitorTelemetryTick,
  TelemetryHistoryPoint,
  TopConsumerEntry,
} from "@/shared/ipc";
import { formatBytes } from "@/shared/format";
import {
  encodeProcessesFocusLink,
  encodeProcessesTopLink,
  type ProcessesFocusMetric,
} from "@/shared/navigation";
import { cn } from "@/shared/ui/cn";
import { StatusDot, type HealthTone } from "@/shared/ui/StatusDot";
import {
  computeFpsPacingVerdict,
  computeSeriesStats,
  formatBytesGb,
  formatClockMhz,
  formatFps,
  formatFrameTimeMs,
  formatFrequencyGhz,
  formatPercent,
  formatSignedDeltaBytes,
  formatTemperature,
  formatUptime,
  formatWatts,
} from "../monitorFormatting";
import type { TopConsumersState } from "../useTopConsumers";
import type { MonitorChannel } from "./ChannelStrip";
import { CoreMatrix } from "./CoreMatrix";

export interface FocusLensProps {
  channel: MonitorChannel;
  tick: MonitorTelemetryTick;
  fps: FpsSnapshot;
  history: readonly TelemetryHistoryPoint[];
  fpsBusy: boolean;
  topConsumers?: TopConsumersState;
  onResumeFps: () => void;
  onOpenMini: () => void;
  onInspectProcesses?: (deepLinkQuery: string) => void;
  onOpenPower?: () => void;
}

function resolveProviderLabel(provider: FpsProviderKind): string | null {
  if (provider === "rtss") return "RTSS";
  if (provider === "presentmon") return "PresentMon";
  return null;
}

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

function toAnchorIdent(reactId: string): string {
  return `--caliber-anchor-${reactId.replace(/[^a-zA-Z0-9_-]/g, "")}`;
}

function TopActiveStrip({
  metric,
  topConsumers,
  onInspectProcesses,
}: {
  metric: ProcessesFocusMetric;
  topConsumers?: TopConsumersState;
  onInspectProcesses?: (deepLinkQuery: string) => void;
}) {
  if (!topConsumers) {
    return null;
  }

  const data = topConsumers.data;
  const isUnavailable = topConsumers.unavailable && data === null;
  const isWarming =
    !isUnavailable &&
    (data === null || (metric === "cpu" && !data.cpuReady));
  const entries: readonly TopConsumerEntry[] =
    data !== null
      ? (metric === "cpu" ? data.topCpu : data.topMemory).slice(0, 3)
      : [];

  return (
    <div className="flex min-h-7 flex-wrap items-center gap-2 border-t border-[var(--border-subtle)] pt-3 text-xs">
      <span className="shrink-0 font-medium text-[var(--ink-muted)]">
        Top Active
      </span>

      {isUnavailable ? (
        <span className="text-[var(--ink-muted)]">
          Process attribution unavailable
        </span>
      ) : isWarming ? (
        <span className="text-[var(--ink-muted)]">
          Sampling active processes...
        </span>
      ) : entries.length === 0 ? (
        <span className="text-[var(--ink-muted)]">
          {metric === "cpu"
            ? "No active processes above 0.1% CPU"
            : "No active processes detected"}
        </span>
      ) : (
        <div className="flex flex-wrap items-center gap-1.5">
          {entries.map((entry) => {
            const metricDisplay =
              metric === "cpu"
                ? formatPercent(entry.cpuUsagePercent, 1)
                : formatBytes(entry.memoryBytes);
            const ariaLabel =
              metric === "cpu"
                ? `Inspect ${entry.name} (${metricDisplay} CPU) in Processes`
                : `Inspect ${entry.name} (${metricDisplay} memory) in Processes`;

            return (
              <button
                key={`${metric}-${entry.pid}`}
                type="button"
                disabled={!onInspectProcesses}
                aria-label={ariaLabel}
                onClick={() =>
                  onInspectProcesses?.(
                    encodeProcessesFocusLink(metric, entry.pid, entry.name),
                  )
                }
                className="caliber-pressable inline-flex cursor-pointer items-center gap-1.5 rounded-md border border-[var(--border-subtle)] bg-[var(--well)]/75 px-2 py-1 text-xs hover:border-[var(--border-default)] hover:bg-[var(--surface-hover)] disabled:cursor-default disabled:opacity-75"
              >
                <span className="max-w-[18ch] truncate font-medium text-[var(--ink-primary)]">
                  {entry.name}
                </span>
                {entry.processCount > 1 ? (
                  <span className="font-mono tabular-nums text-[var(--ink-muted)]">
                    ({entry.processCount})
                  </span>
                ) : null}
                <span className="font-mono font-medium tabular-nums text-[var(--ink-secondary)]">
                  {metricDisplay}
                </span>
                <ArrowUpRight
                  aria-hidden="true"
                  className="h-3 w-3 shrink-0 text-[var(--ink-muted)]"
                />
              </button>
            );
          })}
        </div>
      )}
    </div>
  );
}

export function FocusLens({
  channel,
  tick,
  fps,
  history,
  fpsBusy,
  topConsumers,
  onResumeFps,
  onOpenMini,
  onInspectProcesses,
  onOpenPower,
}: FocusLensProps) {
  const acpiPopoverId = useId();
  const acpiAnchorName = toAnchorIdent(acpiPopoverId);
  const commitPopoverId = useId();
  const commitAnchorName = toAnchorIdent(commitPopoverId);

  const cpuStats = useMemo(
    () =>
      channel === "cpu"
        ? computeSeriesStats(history.map((p) => p.cpuUsagePercent))
        : { avg: null, peak: null, peakIndex: null },
    [channel, history],
  );
  const ramStats = useMemo(
    () =>
      channel === "memory"
        ? computeSeriesStats(history.map((p) => p.ramUsagePercent))
        : { avg: null, peak: null, peakIndex: null },
    [channel, history],
  );
  const gpuStats = useMemo(
    () =>
      channel === "gpu"
        ? computeSeriesStats(history.map((p) => p.gpuUsagePercent))
        : { avg: null, peak: null, peakIndex: null },
    [channel, history],
  );

  const firstRamBytes = useMemo(
    () =>
      channel === "memory"
        ? history.find((p) => p.ramUsedBytes != null)?.ramUsedBytes
        : undefined,
    [channel, history],
  );
  const ramDriftBytes =
    firstRamBytes != null &&
    tick.ram.usedBytes != null &&
    history.length >= 2
      ? tick.ram.usedBytes - firstRamBytes
      : null;

  const vramPercent =
    tick.gpu &&
    tick.gpu.memoryUsedBytes != null &&
    tick.gpu.memoryTotalBytes != null &&
    tick.gpu.memoryTotalBytes > 0
      ? Math.min(
          100,
          Math.max(
            0,
            (tick.gpu.memoryUsedBytes / tick.gpu.memoryTotalBytes) * 100,
          ),
        )
      : null;

  const providerLabel = resolveProviderLabel(fps.provider);
  const fpsTone = resolveFpsTone(fps);
  const fpsDisabled = !fps.enabled || fps.status.state === "disabled";
  const pacingVerdict =
    fps.status.state === "running" && fps.sample
      ? computeFpsPacingVerdict(fps.sample.fps, fps.sample.fps1PercentLow)
      : null;

  return (
    <section
      id="monitor-lens-panel"
      role="tabpanel"
      aria-labelledby={`monitor-tab-${channel}`}
      className="border-t border-[var(--border-subtle)] px-4 py-3.5"
    >
      {channel === "cpu" ? (
        <div className="space-y-3.5">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex min-w-0 flex-wrap items-center gap-2">
              <h2 className="truncate text-[0.9375rem] font-semibold tracking-[-0.01em] text-[var(--ink-primary)]">
                {tick.cpu.name || "Processor"}
              </h2>
              <span className="font-mono text-[0.8125rem] tabular-nums text-[var(--ink-muted)]">
                {tick.cpu.physicalCores}c / {tick.cpu.logicalCores}t
              </span>
            </div>

            {onInspectProcesses ? (
              <button
                type="button"
                onClick={() =>
                  onInspectProcesses(encodeProcessesTopLink("cpu"))
                }
                className="caliber-pressable inline-flex cursor-pointer items-center gap-1 rounded-md px-2 py-1 text-[0.8125rem] font-medium text-[var(--ink-secondary)] hover:bg-[var(--surface-hover)] hover:text-[var(--ink-primary)]"
              >
                Inspect CPU
                <ArrowUpRight aria-hidden="true" className="h-3.5 w-3.5" />
              </button>
            ) : null}
          </div>

          <CoreMatrix
            perCoreUsage={tick.cpu.perCoreUsage}
            coreTemperaturesC={tick.cpu.coreTemperaturesC}
            physicalCores={tick.cpu.physicalCores}
          />

          <dl className="grid grid-cols-2 gap-x-6 gap-y-2 border-t border-[var(--border-subtle)] pt-3 text-[0.8125rem] sm:grid-cols-4">
            <div className="space-y-0.5">
              <dt className="text-[var(--ink-muted)]">Clock</dt>
              <dd
                aria-live="off"
                className="font-mono font-medium tabular-nums text-[var(--ink-primary)]"
              >
                {formatFrequencyGhz(tick.cpu.frequencyMhz)}
              </dd>
            </div>

            <div className="space-y-0.5">
              <dt className="text-[var(--ink-muted)]">Temperature</dt>
              <dd className="flex items-center gap-1.5">
                <span
                  aria-live="off"
                  className="font-mono font-medium tabular-nums text-[var(--ink-primary)]"
                >
                  {formatTemperature(tick.cpu.temperatureC)}
                </span>

                {tick.cpu.temperatureSource === "acpi_thermal_zone" ? (
                  <>
                    <span className="rounded-md bg-[var(--signal-warn-soft)] px-1.5 py-0.5 font-mono text-xs leading-none text-[var(--signal-warn)]">
                      ACPI
                    </span>
                    <button
                      type="button"
                      popoverTarget={acpiPopoverId}
                      aria-label="About approximate ACPI temperature"
                      style={
                        {
                          anchorName: acpiAnchorName,
                        } as CSSProperties
                      }
                      className="caliber-pressable inline-flex min-h-5 min-w-5 cursor-pointer items-center justify-center rounded-md text-[var(--ink-muted)] hover:bg-[var(--surface-hover)] hover:text-[var(--ink-primary)]"
                    >
                      <Info aria-hidden="true" className="h-3.5 w-3.5" />
                    </button>
                    <div
                      id={acpiPopoverId}
                      popover="auto"
                      style={
                        {
                          positionAnchor: acpiAnchorName,
                        } as CSSProperties
                      }
                      className="caliber-popover caliber-anchored-popover text-[0.8125rem] leading-relaxed"
                    >
                      <p className="font-semibold text-[var(--ink-primary)]">
                        Approximate thermal zone reading
                      </p>
                      <p className="mt-1 text-[var(--ink-secondary)]">
                        Reported by the system ACPI thermal zone, which reflects
                        motherboard or chassis sensors rather than individual
                        CPU cores. Run HWiNFO64 with sensor sharing enabled for
                        direct package temperatures.
                      </p>
                    </div>
                  </>
                ) : tick.cpu.temperatureSource === "hwinfo" ? (
                  <span className="rounded-md bg-[var(--well)] px-1.5 py-0.5 font-mono text-xs leading-none text-[var(--ink-muted)]">
                    HWiNFO
                  </span>
                ) : null}
              </dd>
            </div>

            <div className="space-y-0.5">
              <dt className="text-[var(--ink-muted)]">Package Power</dt>
              <dd
                aria-live="off"
                className="font-mono font-medium tabular-nums text-[var(--ink-primary)]"
              >
                {formatWatts(tick.cpu.powerWatts)}
              </dd>
            </div>

            <div className="space-y-0.5">
              <dt className="text-[var(--ink-muted)]">Session Peak</dt>
              <dd
                aria-live="off"
                className="font-mono font-medium tabular-nums text-[var(--ink-primary)]"
              >
                {formatPercent(cpuStats.peak)}
              </dd>
            </div>
          </dl>

          <TopActiveStrip
            metric="cpu"
            topConsumers={topConsumers}
            onInspectProcesses={onInspectProcesses}
          />
        </div>
      ) : channel === "memory" ? (
        <div className="space-y-3.5">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <h2 className="text-[0.9375rem] font-semibold tracking-[-0.01em] text-[var(--ink-primary)]">
              Memory Allocation
            </h2>

            {onInspectProcesses ? (
              <button
                type="button"
                onClick={() =>
                  onInspectProcesses(encodeProcessesTopLink("memory"))
                }
                className="caliber-pressable inline-flex cursor-pointer items-center gap-1 rounded-md px-2 py-1 text-[0.8125rem] font-medium text-[var(--ink-secondary)] hover:bg-[var(--surface-hover)] hover:text-[var(--ink-primary)]"
              >
                Inspect Memory
                <ArrowUpRight aria-hidden="true" className="h-3.5 w-3.5" />
              </button>
            ) : null}
          </div>

          <div className="space-y-3">
            <div className="space-y-1.5">
              <div className="flex items-center justify-between text-[0.8125rem] tabular-nums">
                <span className="text-[var(--ink-secondary)]">
                  <span className="font-mono font-medium text-[var(--ink-primary)]">
                    {formatBytesGb(tick.ram.usedBytes)}
                  </span>{" "}
                  in use
                </span>
                <span className="font-mono text-[var(--ink-muted)]">
                  {formatBytesGb(tick.ram.availableBytes)} free of{" "}
                  {formatBytesGb(tick.ram.totalBytes)}
                </span>
              </div>
              <meter
                className="caliber-meter"
                min={0}
                max={100}
                low={80}
                high={92}
                optimum={0}
                value={tick.ram.usagePercent ?? 0}
                aria-label="Memory usage"
              />
            </div>

            {tick.ram.commit ? (
              <div className="space-y-1.5">
                <div className="flex flex-wrap items-center justify-between gap-2 text-[0.8125rem] tabular-nums">
                  <span className="inline-flex items-center gap-1.5 text-[var(--ink-secondary)]">
                    <span>
                      <span className="font-mono font-medium text-[var(--ink-primary)]">
                        {formatBytesGb(tick.ram.commit.usedBytes)}
                      </span>{" "}
                      committed
                    </span>
                    <button
                      type="button"
                      popoverTarget={commitPopoverId}
                      aria-label="About committed memory"
                      style={
                        {
                          anchorName: commitAnchorName,
                        } as CSSProperties
                      }
                      className="caliber-pressable inline-flex min-h-5 min-w-5 cursor-pointer items-center justify-center rounded-md text-[var(--ink-muted)] hover:bg-[var(--surface-hover)] hover:text-[var(--ink-primary)]"
                    >
                      <Info aria-hidden="true" className="h-3.5 w-3.5" />
                    </button>
                    <div
                      id={commitPopoverId}
                      popover="auto"
                      style={
                        {
                          positionAnchor: commitAnchorName,
                        } as CSSProperties
                      }
                      className="caliber-popover caliber-anchored-popover text-[0.8125rem] leading-relaxed"
                    >
                      <p className="font-semibold text-[var(--ink-primary)]">
                        Committed memory limit
                      </p>
                      <p className="mt-1 text-[var(--ink-secondary)]">
                        Total memory reserved by running apps across physical
                        RAM and the Windows paging file. Apps can run out of
                        memory near 100% commit even when physical RAM appears
                        available.
                      </p>
                    </div>
                  </span>
                  <span className="font-mono text-[var(--ink-muted)]">
                    {formatPercent(tick.ram.commit.usagePercent)} of{" "}
                    {formatBytesGb(tick.ram.commit.limitBytes)} limit
                  </span>
                </div>
                <meter
                  className="caliber-meter"
                  min={0}
                  max={100}
                  low={80}
                  high={90}
                  optimum={0}
                  value={tick.ram.commit.usagePercent ?? 0}
                  aria-label="Committed memory usage"
                />
              </div>
            ) : (
              <p className="text-xs text-[var(--ink-muted)]">
                Commit details unavailable
              </p>
            )}
          </div>

          <dl
            className={cn(
              "grid grid-cols-2 gap-x-6 gap-y-2 border-t border-[var(--border-subtle)] pt-3 text-[0.8125rem]",
              tick.ram.commit
                ? "sm:grid-cols-3 lg:grid-cols-6"
                : "sm:grid-cols-4",
            )}
          >
            <div className="space-y-0.5">
              <dt className="text-[var(--ink-muted)]">In Use</dt>
              <dd
                aria-live="off"
                className="font-mono font-medium tabular-nums text-[var(--ink-primary)]"
              >
                {formatBytesGb(tick.ram.usedBytes)}
              </dd>
            </div>
            <div className="space-y-0.5">
              <dt className="text-[var(--ink-muted)]">Available</dt>
              <dd
                aria-live="off"
                className="font-mono font-medium tabular-nums text-[var(--ink-primary)]"
              >
                {formatBytesGb(tick.ram.availableBytes)}
              </dd>
            </div>
            {tick.ram.commit ? (
              <>
                <div className="space-y-0.5">
                  <dt className="text-[var(--ink-muted)]">Commit Peak</dt>
                  <dd
                    aria-live="off"
                    className="font-mono font-medium tabular-nums text-[var(--ink-primary)]"
                  >
                    {formatBytesGb(tick.ram.commit.peakBytes)}
                  </dd>
                </div>
                <div className="space-y-0.5">
                  <dt className="text-[var(--ink-muted)]">System Cache</dt>
                  <dd
                    aria-live="off"
                    className="font-mono font-medium tabular-nums text-[var(--ink-primary)]"
                  >
                    {formatBytesGb(tick.ram.commit.systemCacheBytes)}
                  </dd>
                </div>
              </>
            ) : null}
            <div className="space-y-0.5">
              <dt className="text-[var(--ink-muted)]">Window Drift</dt>
              <dd
                aria-live="off"
                className="font-mono font-medium tabular-nums text-[var(--ink-primary)]"
              >
                {formatSignedDeltaBytes(ramDriftBytes)}
              </dd>
            </div>
            <div className="space-y-0.5">
              <dt className="text-[var(--ink-muted)]">Session Peak</dt>
              <dd
                aria-live="off"
                className="font-mono font-medium tabular-nums text-[var(--ink-primary)]"
              >
                {formatPercent(ramStats.peak)}
              </dd>
            </div>
          </dl>

          <TopActiveStrip
            metric="memory"
            topConsumers={topConsumers}
            onInspectProcesses={onInspectProcesses}
          />
        </div>
      ) : channel === "gpu" ? (
        <div className="space-y-3.5">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex min-w-0 flex-wrap items-center gap-2">
              <h2 className="truncate text-[0.9375rem] font-semibold tracking-[-0.01em] text-[var(--ink-primary)]">
                {tick.gpu ? tick.gpu.name : "GPU"}
              </h2>
              {tick.gpu ? (
                <span className="rounded-md bg-[var(--well)] px-1.5 py-0.5 font-mono text-xs leading-none text-[var(--ink-muted)]">
                  {tick.gpu.source === "nvml" ? "NVIDIA" : "HWiNFO"}
                </span>
              ) : null}
            </div>

            <div className="flex items-center gap-1">
              {onOpenPower ? (
                <button
                  type="button"
                  onClick={onOpenPower}
                  className="caliber-pressable inline-flex cursor-pointer items-center gap-1 rounded-md px-2 py-1 text-[0.8125rem] font-medium text-[var(--ink-secondary)] hover:bg-[var(--surface-hover)] hover:text-[var(--ink-primary)]"
                >
                  Power Plans
                  <ArrowUpRight aria-hidden="true" className="h-3.5 w-3.5" />
                </button>
              ) : null}
              <button
                type="button"
                onClick={onOpenMini}
                className="caliber-pressable inline-flex cursor-pointer items-center gap-1 rounded-md px-2 py-1 text-[0.8125rem] font-medium text-[var(--ink-secondary)] hover:bg-[var(--surface-hover)] hover:text-[var(--ink-primary)]"
              >
                <PictureInPicture2 aria-hidden="true" className="h-3.5 w-3.5" />
                Mini HUD
              </button>
            </div>
          </div>

          {tick.gpu ? (
            <>
              {vramPercent !== null ? (
                <div className="space-y-1.5">
                  <div className="flex items-center justify-between text-[0.8125rem] tabular-nums">
                    <span className="text-[var(--ink-secondary)]">
                      VRAM{" "}
                      <span className="font-mono font-medium text-[var(--ink-primary)]">
                        {formatBytesGb(tick.gpu.memoryUsedBytes)} /{" "}
                        {formatBytesGb(tick.gpu.memoryTotalBytes)}
                      </span>
                    </span>
                    <span className="font-mono text-[var(--ink-muted)]">
                      {formatPercent(vramPercent)}
                    </span>
                  </div>
                  <meter
                    className="caliber-meter"
                    min={0}
                    max={100}
                    low={80}
                    high={92}
                    optimum={0}
                    value={vramPercent}
                    aria-label="GPU VRAM usage"
                  />
                </div>
              ) : null}

              <dl className="grid grid-cols-2 gap-x-6 gap-y-2.5 border-t border-[var(--border-subtle)] pt-3 text-[0.8125rem] sm:grid-cols-3 lg:grid-cols-6">
                <div className="space-y-0.5">
                  <dt className="text-[var(--ink-muted)]">Temperature</dt>
                  <dd
                    aria-live="off"
                    className="font-mono font-medium tabular-nums text-[var(--ink-primary)]"
                  >
                    {formatTemperature(tick.gpu.temperatureC)}
                    {tick.gpu.hotspotTemperatureC != null ? (
                      <span className="ml-1 text-[var(--ink-muted)]">
                        (Hot {formatTemperature(tick.gpu.hotspotTemperatureC)})
                      </span>
                    ) : null}
                  </dd>
                </div>

                <div className="space-y-0.5">
                  <dt className="text-[var(--ink-muted)]">Board Power</dt>
                  <dd
                    aria-live="off"
                    className="font-mono font-medium tabular-nums text-[var(--ink-primary)]"
                  >
                    {formatWatts(tick.gpu.powerWatts)}
                  </dd>
                </div>

                <div className="space-y-0.5">
                  <dt className="text-[var(--ink-muted)]">Core Clock</dt>
                  <dd
                    aria-live="off"
                    className="font-mono font-medium tabular-nums text-[var(--ink-primary)]"
                  >
                    {formatClockMhz(tick.gpu.coreClockMhz)}
                  </dd>
                </div>

                <div className="space-y-0.5">
                  <dt className="text-[var(--ink-muted)]">Memory Clock</dt>
                  <dd
                    aria-live="off"
                    className="font-mono font-medium tabular-nums text-[var(--ink-primary)]"
                  >
                    {formatClockMhz(tick.gpu.memoryClockMhz)}
                  </dd>
                </div>

                <div className="space-y-0.5">
                  <dt className="text-[var(--ink-muted)]">Fan Speed</dt>
                  <dd
                    aria-live="off"
                    className="font-mono font-medium tabular-nums text-[var(--ink-primary)]"
                  >
                    {formatPercent(tick.gpu.fanSpeedPercent)}
                  </dd>
                </div>

                <div className="space-y-0.5">
                  <dt className="text-[var(--ink-muted)]">Session Peak</dt>
                  <dd
                    aria-live="off"
                    className="font-mono font-medium tabular-nums text-[var(--ink-primary)]"
                  >
                    {formatPercent(gpuStats.peak)}
                  </dd>
                </div>
              </dl>
            </>
          ) : (
            <p className="max-w-[65ch] text-[0.875rem] leading-relaxed text-[var(--ink-secondary)]">
              No supported GPU telemetry detected. NVIDIA graphics cards report
              automatically; AMD and Intel GPUs report when HWiNFO64 is running
              with sensor sharing enabled.
            </p>
          )}
        </div>
      ) : (
        /* FPS Focus Lens */
        <div className="space-y-3.5">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex min-w-0 flex-wrap items-center gap-2">
              <h2 className="text-[0.9375rem] font-semibold tracking-[-0.01em] text-[var(--ink-primary)]">
                FPS Tracking
              </h2>

              {fpsDisabled ? (
                <span className="inline-flex items-center gap-1.5 rounded-full bg-[var(--well)] px-2 py-0.5 text-xs font-medium text-[var(--ink-muted)]">
                  <StatusDot tone="disabled" />
                  Off · Zero Cost
                </span>
              ) : (
                <>
                  {providerLabel ? (
                    <span className="inline-flex items-center gap-1.5 rounded-full bg-[var(--well)] px-2 py-0.5 font-mono text-xs text-[var(--ink-secondary)]">
                      <StatusDot tone={fpsTone} />
                      {providerLabel}
                    </span>
                  ) : null}

                  {fps.status.state === "running" && fps.sample ? (
                    onInspectProcesses ? (
                      <button
                        type="button"
                        aria-label={`Inspect ${fps.sample.processName} (PID ${fps.sample.processId}) in Processes`}
                        onClick={() => {
                          if (!fps.sample) return;
                          onInspectProcesses(
                            encodeProcessesFocusLink(
                              "cpu",
                              fps.sample.processId,
                              fps.sample.processName,
                            ),
                          );
                        }}
                        className="caliber-pressable inline-flex cursor-pointer items-center gap-1.5 rounded-md border border-[var(--border-subtle)] bg-[var(--well)] px-2 py-0.5 font-mono text-[0.8125rem] text-[var(--ink-primary)] hover:border-[var(--border-default)] hover:bg-[var(--surface-hover)]"
                      >
                        <Gamepad2
                          aria-hidden="true"
                          className="h-3.5 w-3.5 text-[var(--signal-ok)]"
                        />
                        <span className="max-w-[26ch] truncate">
                          {fps.sample.processName}
                        </span>
                        <span className="tabular-nums text-[var(--ink-muted)]">
                          #{fps.sample.processId}
                        </span>
                        <ArrowUpRight
                          aria-hidden="true"
                          className="h-3 w-3 shrink-0 text-[var(--ink-muted)]"
                        />
                      </button>
                    ) : (
                      <span className="inline-flex items-center gap-1.5 rounded-md bg-[var(--well)] px-2 py-0.5 font-mono text-[0.8125rem] text-[var(--ink-primary)]">
                        <Gamepad2
                          aria-hidden="true"
                          className="h-3.5 w-3.5 text-[var(--signal-ok)]"
                        />
                        <span className="max-w-[26ch] truncate">
                          {fps.sample.processName}
                        </span>
                        <span className="tabular-nums text-[var(--ink-muted)]">
                          #{fps.sample.processId}
                        </span>
                      </span>
                    )
                  ) : null}

                  {pacingVerdict ? (
                    <span
                      className={cn(
                        "rounded-full px-2 py-0.5 text-xs font-medium tabular-nums",
                        pacingVerdict.tone === "ok"
                          ? "bg-[var(--signal-ok-soft)] text-[var(--signal-ok)]"
                          : pacingVerdict.tone === "warn"
                            ? "bg-[var(--signal-warn-soft)] text-[var(--signal-warn)]"
                            : "bg-[var(--signal-danger-soft)] text-[var(--signal-danger)]",
                      )}
                    >
                      {pacingVerdict.label} · {pacingVerdict.ratioPercent}% floor
                    </span>
                  ) : null}
                </>
              )}
            </div>

            <div className="flex items-center gap-1">
              {onOpenPower ? (
                <button
                  type="button"
                  onClick={onOpenPower}
                  className="caliber-pressable inline-flex cursor-pointer items-center gap-1 rounded-md px-2 py-1 text-[0.8125rem] font-medium text-[var(--ink-secondary)] hover:bg-[var(--surface-hover)] hover:text-[var(--ink-primary)]"
                >
                  Power Plans
                  <ArrowUpRight aria-hidden="true" className="h-3.5 w-3.5" />
                </button>
              ) : null}
              <button
                type="button"
                onClick={onOpenMini}
                className="caliber-pressable inline-flex cursor-pointer items-center gap-1 rounded-md px-2 py-1 text-[0.8125rem] font-medium text-[var(--ink-secondary)] hover:bg-[var(--surface-hover)] hover:text-[var(--ink-primary)]"
              >
                <PictureInPicture2 aria-hidden="true" className="h-3.5 w-3.5" />
                Mini HUD
              </button>
            </div>
          </div>

          {fpsDisabled ? (
            <p className="max-w-[65ch] text-[0.875rem] text-[var(--ink-secondary)]">
              Frame-rate capture starts on demand only. No background capture
              process runs while switched off.
            </p>
          ) : fps.status.state === "running" && fps.sample ? (
            <dl className="grid grid-cols-2 gap-x-6 gap-y-2.5 border-t border-[var(--border-subtle)] pt-3 sm:grid-cols-4">
              <div className="space-y-0.5">
                <dt className="text-xs font-medium tracking-[0.04em] text-[var(--ink-muted)] uppercase">
                  Average FPS
                </dt>
                <dd
                  aria-live="off"
                  className="text-[1.25rem] font-semibold leading-[1.3] tracking-[-0.02em] tabular-nums text-[var(--ink-primary)]"
                >
                  {formatFps(fps.sample.fps)}
                </dd>
              </div>
              <div className="space-y-0.5">
                <dt className="text-xs font-medium tracking-[0.04em] text-[var(--ink-muted)] uppercase">
                  Frame Time
                </dt>
                <dd
                  aria-live="off"
                  className="text-[1.25rem] font-semibold leading-[1.3] tracking-[-0.02em] tabular-nums text-[var(--ink-primary)]"
                >
                  {formatFrameTimeMs(fps.sample.frameTimeMs)}
                </dd>
              </div>
              <div className="space-y-0.5">
                <dt className="text-xs font-medium tracking-[0.04em] text-[var(--ink-muted)] uppercase">
                  1% Low
                </dt>
                <dd
                  aria-live="off"
                  className="text-[1.25rem] font-semibold leading-[1.3] tracking-[-0.02em] tabular-nums text-[var(--ink-primary)]"
                >
                  {formatFps(fps.sample.fps1PercentLow)}
                </dd>
              </div>
              <div className="space-y-0.5">
                <dt className="text-xs font-medium tracking-[0.04em] text-[var(--ink-muted)] uppercase">
                  0.1% Low
                </dt>
                <dd
                  aria-live="off"
                  className="text-[1.25rem] font-semibold leading-[1.3] tracking-[-0.02em] tabular-nums text-[var(--ink-primary)]"
                >
                  {formatFps(fps.sample.fps01PercentLow)}
                </dd>
              </div>
            </dl>
          ) : fps.status.state === "waiting_for_game" ? (
            <p className="max-w-[65ch] text-[0.875rem] text-[var(--ink-secondary)]">
              Waiting for a fullscreen or borderless game window to begin
              reporting live frame pacing.
            </p>
          ) : fps.status.state === "idle_paused" ? (
            <div className="flex flex-wrap items-center justify-between gap-3 border-t border-[var(--border-subtle)] pt-3">
              <p className="max-w-[60ch] text-[0.875rem] text-[var(--ink-secondary)]">
                Paused automatically after{" "}
                <span className="font-medium tabular-nums text-[var(--ink-primary)]">
                  {formatUptime(fps.status.idleSeconds)}
                </span>{" "}
                without an active game to conserve CPU and memory.
              </p>
              <button
                type="button"
                disabled={fpsBusy}
                onClick={onResumeFps}
                className="caliber-pressable inline-flex cursor-pointer items-center gap-1.5 rounded-lg bg-[var(--accent-solid)] px-3 py-1.5 text-[0.875rem] font-medium text-[var(--accent-on-solid)] hover:bg-[var(--accent-solid-hover)] disabled:cursor-not-allowed disabled:opacity-50"
              >
                <Play aria-hidden="true" className="h-3.5 w-3.5" />
                Resume Tracking
              </button>
            </div>
          ) : fps.status.state === "permission_required" ? (
            <div className="flex flex-wrap items-start justify-between gap-3 border-t border-[var(--border-subtle)] pt-3">
              <div className="flex min-w-0 items-start gap-2">
                <AlertTriangle
                  aria-hidden="true"
                  className="mt-0.5 h-4 w-4 shrink-0 text-[var(--signal-warn)]"
                />
                <p className="max-w-[65ch] text-[0.875rem] text-[var(--ink-secondary)]">
                  Frame-rate capture requires either RivaTuner Statistics Server
                  (RTSS) running in the background or adding your Windows
                  account to the{" "}
                  <span className="font-mono text-[0.8125rem] text-[var(--ink-primary)]">
                    Performance Log Users
                  </span>{" "}
                  group, then signing out and back in.
                </p>
              </div>
              <button
                type="button"
                disabled={fpsBusy}
                onClick={onResumeFps}
                className="caliber-pressable inline-flex shrink-0 cursor-pointer items-center gap-1.5 rounded-lg border border-[var(--border-default)] bg-[var(--surface)] px-3 py-1.5 text-[0.875rem] font-medium text-[var(--ink-primary)] hover:border-[var(--border-strong)] hover:bg-[var(--surface-hover)] disabled:cursor-not-allowed disabled:opacity-50"
              >
                <RotateCw aria-hidden="true" className="h-3.5 w-3.5" />
                Retry
              </button>
            </div>
          ) : (
            <div className="flex flex-wrap items-center justify-between gap-3 border-t border-[var(--border-subtle)] pt-3">
              <p className="max-w-[65ch] text-[0.875rem] text-[var(--ink-secondary)]">
                {fps.status.state === "unavailable"
                  ? "No supported frame-rate capture provider is currently available on this system. Start RTSS or verify PresentMon is installed."
                  : "Frame-rate capture stopped unexpectedly. Retry to restart tracking."}
              </p>
              <button
                type="button"
                disabled={fpsBusy}
                onClick={onResumeFps}
                className="caliber-pressable inline-flex shrink-0 cursor-pointer items-center gap-1.5 rounded-lg border border-[var(--border-default)] bg-[var(--surface)] px-3 py-1.5 text-[0.875rem] font-medium text-[var(--ink-primary)] hover:border-[var(--border-strong)] hover:bg-[var(--surface-hover)] disabled:cursor-not-allowed disabled:opacity-50"
              >
                <RotateCw aria-hidden="true" className="h-3.5 w-3.5" />
                Retry
              </button>
            </div>
          )}
        </div>
      )}
    </section>
  );
}
