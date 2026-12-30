import { useId, useMemo, type CSSProperties, type ReactNode } from "react";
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
import { StatusDot } from "@/shared/ui/StatusDot";
import {
  computeFpsPacingVerdict,
  formatBytesGb,
  formatClockMhz,
  formatFps,
  formatFrameTimeMs,
  formatFrequencyGhz,
  formatPercent,
  formatSignedDeltaBytes,
  formatTemperature,
  formatUptime,
  resolveFpsTone,
} from "../monitorFormatting";
import type { TopConsumersState } from "../useTopConsumers";
import type { MonitorChannel } from "./ChannelTable";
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
    <div className="flex min-h-7 flex-wrap items-center gap-x-3 gap-y-2 text-[0.8125rem]">
      <span className="shrink-0 text-[var(--ink-muted)]">Top active</span>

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
                className="caliber-pressable inline-flex cursor-pointer items-center gap-1.5 rounded-md bg-[var(--fill)] px-2 py-1 text-xs hover:border-[var(--border-default)] hover:bg-[var(--surface-hover)] disabled:cursor-default disabled:opacity-75"
              >
                <span className="max-w-[18ch] truncate font-medium text-[var(--ink-primary)]">
                  {entry.name}
                </span>
                {entry.processCount > 1 ? (
                  <span className="tabular-nums text-[var(--ink-muted)]">
                    ({entry.processCount})
                  </span>
                ) : null}
                <span className="font-medium tabular-nums text-[var(--ink-secondary)]">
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

function LensAction({
  children,
  onClick,
}: {
  children: ReactNode;
  onClick: () => void;
}) {
  return (
    <button
      type="button"
      onClick={onClick}
      className="caliber-pressable inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg px-2.5 text-[0.8125rem] font-medium text-[var(--ink-secondary)] hover:bg-[var(--fill)] hover:text-[var(--ink-primary)]"
    >
      {children}
    </button>
  );
}

function LensHeader({
  title,
  children,
  actions,
}: {
  title: string;
  children?: ReactNode;
  actions?: ReactNode;
}) {
  return (
    <div className="flex min-h-8 flex-wrap items-center justify-between gap-2">
      <div className="flex min-w-0 flex-wrap items-baseline gap-x-3 gap-y-1">
        <h2 className="truncate text-[1.0625rem] font-semibold tracking-[-0.015em] text-[var(--ink-primary)]">
          {title}
        </h2>
        {children}
      </div>
      {actions ? (
        <div className="-mr-2.5 flex items-center gap-1">{actions}</div>
      ) : null}
    </div>
  );
}

function FactList({ children }: { children: ReactNode }) {
  return (
    <dl className="grid grid-cols-[repeat(auto-fit,minmax(8rem,1fr))] gap-x-6 gap-y-3 text-[0.8125rem]">
      {children}
    </dl>
  );
}

function Fact({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className="space-y-0.5">
      <dt className="text-[var(--ink-muted)]">{label}</dt>
      <dd
        aria-live="off"
        className="flex items-center gap-1.5 text-[0.9375rem] font-medium tabular-nums text-[var(--ink-primary)]"
      >
        {children}
      </dd>
    </div>
  );
}

function Explanation({
  label,
  title,
  children,
}: {
  label: string;
  title: string;
  children: ReactNode;
}) {
  const popoverId = useId();
  const anchorName = toAnchorIdent(popoverId);
  return (
    <>
      <button
        type="button"
        popoverTarget={popoverId}
        aria-label={label}
        style={{ anchorName } as CSSProperties}
        className="caliber-pressable inline-flex min-h-6 min-w-6 cursor-pointer items-center justify-center rounded-md text-[var(--ink-muted)] hover:bg-[var(--fill)] hover:text-[var(--ink-primary)]"
      >
        <Info aria-hidden="true" className="h-3.5 w-3.5" />
      </button>
      <div
        id={popoverId}
        popover="auto"
        style={{ positionAnchor: anchorName } as CSSProperties}
        className="caliber-popover caliber-anchored-popover text-[0.8125rem] leading-relaxed font-normal"
      >
        <p className="font-semibold text-[var(--ink-primary)]">{title}</p>
        <p className="mt-1 text-[var(--ink-secondary)]">{children}</p>
      </div>
    </>
  );
}

function UsageMeter({
  label,
  summary,
  detail,
  percent,
  highAt,
  tone,
  help,
}: {
  label: string;
  summary: string;
  detail: string;
  percent: number | null;
  highAt: number;
  tone: string;
  help?: ReactNode;
}) {
  return (
    <div className="space-y-1.5">
      <div className="flex min-h-6 flex-wrap items-center justify-between gap-2 text-[0.8125rem] tabular-nums">
        <span className="inline-flex items-center gap-1 font-medium text-[var(--ink-primary)]">
          {summary}
          {help}
        </span>
        <span className="text-[var(--ink-secondary)]">{detail}</span>
      </div>
      <meter
        className="caliber-meter"
        style={{ "--meter-tone": tone } as CSSProperties}
        min={0}
        max={100}
        low={80}
        high={highAt}
        optimum={0}
        value={percent ?? 0}
        aria-label={label}
      />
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

  const hottestCoreC = tick.cpu.coreTemperaturesC.reduce<number | null>(
    (hottest, value) =>
      value !== null && Number.isFinite(value) && value > (hottest ?? 0)
        ? value
        : hottest,
    null,
  );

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
      className="space-y-5 border-t border-[var(--border-subtle)] pt-5"
    >
      {channel === "cpu" ? (
        <>
          <LensHeader
            title={tick.cpu.name || "Processor"}
            actions={
            onInspectProcesses ? (
                <LensAction
                  onClick={() =>
                    onInspectProcesses(encodeProcessesTopLink("cpu"))
                  }
                >
                  Inspect CPU
                  <ArrowUpRight aria-hidden="true" className="h-3.5 w-3.5" />
                </LensAction>
              ) : null
            }
          >
            <span className="text-[0.8125rem] tabular-nums text-[var(--ink-secondary)]">
              {tick.cpu.physicalCores} cores, {tick.cpu.logicalCores} threads
            </span>
          </LensHeader>

          <CoreMatrix
            perCoreUsage={tick.cpu.perCoreUsage}
            coreTemperaturesC={tick.cpu.coreTemperaturesC}
            physicalCores={tick.cpu.physicalCores}
          />

          <FactList>
            <Fact label="Clock">{formatFrequencyGhz(tick.cpu.frequencyMhz)}</Fact>
            {hottestCoreC !== null ? (
              <Fact label="Hottest core">{formatTemperature(hottestCoreC)}</Fact>
            ) : null}
            <Fact label="Temperature source">
              {tick.cpu.temperatureSource === "acpi_thermal_zone" ? (
                <>
                  <span className="text-[var(--signal-warn)]">ACPI</span>
                  <Explanation
                    label="About approximate ACPI temperature"
                    title="Approximate thermal zone reading"
                  >
                    Reported by the system ACPI thermal zone, which reflects
                    motherboard or chassis sensors rather than individual CPU
                    cores. Run HWiNFO64 with sensor sharing enabled for direct
                    package temperatures.
                  </Explanation>
                </>
              ) : tick.cpu.temperatureSource === "hwinfo" ? (
                "HWiNFO"
              ) : (
                "None"
              )}
            </Fact>
          </FactList>

          <TopActiveStrip
            metric="cpu"
            topConsumers={topConsumers}
            onInspectProcesses={onInspectProcesses}
          />
        </>
      ) : channel === "memory" ? (
        <>
          <LensHeader
            title="Memory allocation"
            actions={
            onInspectProcesses ? (
                <LensAction
                  onClick={() =>
                    onInspectProcesses(encodeProcessesTopLink("memory"))
                  }
                >
                  Inspect Memory
                  <ArrowUpRight aria-hidden="true" className="h-3.5 w-3.5" />
                </LensAction>
              ) : null
            }
          />

          <div className="space-y-3">
            <UsageMeter
              label="Memory usage"
              summary={`${formatBytesGb(tick.ram.usedBytes)} in use`}
              detail={`${formatBytesGb(tick.ram.availableBytes)} free of ${formatBytesGb(tick.ram.totalBytes)}`}
              percent={tick.ram.usagePercent}
              highAt={92}
              tone="var(--series-memory)"
            />
            {tick.ram.commit ? (
              <UsageMeter
                label="Committed memory usage"
                summary={`${formatBytesGb(tick.ram.commit.usedBytes)} committed`}
                detail={`${formatPercent(tick.ram.commit.usagePercent)} of ${formatBytesGb(tick.ram.commit.limitBytes)} limit`}
                percent={tick.ram.commit.usagePercent}
                highAt={90}
                tone="var(--series-secondary)"
                help={
                  <Explanation
                    label="About committed memory"
                    title="Committed memory limit"
                  >
                    Total memory reserved by running apps across physical RAM
                    and the Windows paging file. Apps can run out of memory near
                    100% commit even when physical RAM appears available.
                  </Explanation>
                }
              />
            ) : (
              <p className="text-[0.8125rem] text-[var(--ink-muted)]">
                Commit details unavailable
              </p>
            )}
          </div>

          <FactList>
            {tick.ram.commit ? (
              <>
                <Fact label="Commit peak">
                  {formatBytesGb(tick.ram.commit.peakBytes)}
                </Fact>
                <Fact label="System cache">
                  {formatBytesGb(tick.ram.commit.systemCacheBytes)}
                </Fact>
              </>
            ) : null}
            <Fact label="Change in this window">
              {formatSignedDeltaBytes(ramDriftBytes)}
            </Fact>
          </FactList>

          <TopActiveStrip
            metric="memory"
            topConsumers={topConsumers}
            onInspectProcesses={onInspectProcesses}
          />
        </>
      ) : channel === "gpu" ? (
        <>
          <LensHeader
            title={tick.gpu ? tick.gpu.name : "GPU"}
            actions={
              <>
                {onOpenPower ? (
                  <LensAction onClick={onOpenPower}>
                    Power Plans
                    <ArrowUpRight aria-hidden="true" className="h-3.5 w-3.5" />
                  </LensAction>
                ) : null}
                <LensAction onClick={onOpenMini}>
                  <PictureInPicture2 aria-hidden="true" className="h-3.5 w-3.5" />
                  Mini HUD
                </LensAction>
              </>
            }
          >
            {tick.gpu ? (
              <span className="text-[0.8125rem] text-[var(--ink-secondary)]">
                Read through{" "}
                {tick.gpu.source === "nvml" ? "NVIDIA NVML" : "HWiNFO"}
              </span>
            ) : null}
          </LensHeader>

          {tick.gpu?.asleep ? (
            <p className="max-w-[65ch] text-[0.875rem] leading-relaxed text-[var(--ink-secondary)]">
              This GPU is asleep. Windows powers it down while no app uses it,
              and reading its sensors would wake it up. The readings return as
              soon as an app uses the GPU.
            </p>
          ) : tick.gpu ? (
            <>
              {tick.gpu.usagePercent == null ? (
                <p className="max-w-[65ch] text-[0.875rem] leading-relaxed text-[var(--ink-secondary)]">
                  {tick.gpu.source === "nvml"
                    ? "The NVIDIA driver is not reporting the load right now. Laptop GPUs do this while they are idle, and some older models never report it."
                    : "HWiNFO64 does not list a load sensor for this GPU."}
                </p>
              ) : null}
              {vramPercent !== null ? (
                <UsageMeter
                  label="GPU VRAM usage"
                  summary={`${formatBytesGb(tick.gpu.memoryUsedBytes)} VRAM in use`}
                  detail={`${formatPercent(vramPercent)} of ${formatBytesGb(tick.gpu.memoryTotalBytes)}`}
                  percent={vramPercent}
                  highAt={92}
                  tone="var(--series-gpu)"
                />
              ) : null}

              <FactList>
                <Fact label="Core clock">
                  {formatClockMhz(tick.gpu.coreClockMhz)}
                </Fact>
                <Fact label="Memory clock">
                  {formatClockMhz(tick.gpu.memoryClockMhz)}
                </Fact>
                <Fact label="Fan speed">
                  {formatPercent(tick.gpu.fanSpeedPercent)}
                </Fact>
                {tick.gpu.hotspotTemperatureC != null ? (
                  <Fact label="Hotspot">
                    {formatTemperature(tick.gpu.hotspotTemperatureC)}
                  </Fact>
                ) : null}
              </FactList>
            </>
          ) : (
            <p className="max-w-[65ch] text-[0.875rem] leading-relaxed text-[var(--ink-secondary)]">
              No supported GPU telemetry detected. NVIDIA graphics cards report
              automatically; AMD and Intel GPUs report when HWiNFO64 is running
              with sensor sharing enabled.
            </p>
          )}
        </>
      ) : (
        <>
          <LensHeader
            title="FPS tracking"
            actions={
              <>
                {onOpenPower ? (
                  <LensAction onClick={onOpenPower}>
                    Power Plans
                    <ArrowUpRight aria-hidden="true" className="h-3.5 w-3.5" />
                  </LensAction>
                ) : null}
                <LensAction onClick={onOpenMini}>
                  <PictureInPicture2 aria-hidden="true" className="h-3.5 w-3.5" />
                  Mini HUD
                </LensAction>
              </>
            }
          >
            {fpsDisabled ? (
              <span className="inline-flex items-center gap-1.5 rounded-full bg-[var(--fill)] px-2 py-0.5 text-xs font-medium text-[var(--ink-muted)]">
                <StatusDot tone="disabled" />
                Off
              </span>
            ) : (
              <>
                {providerLabel ? (
                  <span className="inline-flex items-center gap-1.5 rounded-full bg-[var(--fill)] px-2 py-0.5 font-mono text-xs text-[var(--ink-secondary)]">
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
                      className="caliber-pressable inline-flex cursor-pointer items-center gap-1.5 rounded-md bg-[var(--fill)] px-2 py-0.5 font-mono text-[0.8125rem] text-[var(--ink-primary)] hover:bg-[var(--fill-hover)]"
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
                    <span className="inline-flex items-center gap-1.5 rounded-md bg-[var(--fill)] px-2 py-0.5 font-mono text-[0.8125rem] text-[var(--ink-primary)]">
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
          </LensHeader>

          {fpsDisabled ? (
            <p className="max-w-[65ch] text-[0.875rem] text-[var(--ink-secondary)]">
              Frame-rate capture starts on demand only. No background capture
              process runs while switched off.
            </p>
          ) : fps.status.state === "running" && fps.sample ? (
            <FactList>
              <Fact label="Frame time">
                {formatFrameTimeMs(fps.sample.frameTimeMs)}
              </Fact>
              <Fact label="1% low">{formatFps(fps.sample.fps1PercentLow)}</Fact>
              <Fact label="0.1% low">
                {formatFps(fps.sample.fps01PercentLow)}
              </Fact>
            </FactList>
          ) : fps.status.state === "waiting_for_game" ? (
            <p className="max-w-[65ch] text-[0.875rem] text-[var(--ink-secondary)]">
              Waiting for a fullscreen or borderless game window to begin
              reporting live frame pacing.
            </p>
          ) : fps.status.state === "idle_paused" ? (
            <div className="flex flex-wrap items-center justify-between gap-3">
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
                className="caliber-pressable inline-flex cursor-pointer items-center gap-1.5 rounded-lg bg-[var(--accent-solid)] px-3 py-1.5 text-[0.875rem] font-medium text-[var(--accent-on-solid)] hover:bg-[var(--accent-solid-hover)] disabled:cursor-not-allowed disabled:bg-[var(--fill)] disabled:text-[var(--ink-muted)]"
              >
                <Play aria-hidden="true" className="h-3.5 w-3.5" />
                Resume Tracking
              </button>
            </div>
          ) : fps.status.state === "permission_required" ? (
            <div className="flex flex-wrap items-start justify-between gap-3">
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
                className="caliber-pressable inline-flex shrink-0 cursor-pointer items-center gap-1.5 rounded-lg bg-[var(--fill)] px-3 py-1.5 text-[0.875rem] font-medium text-[var(--ink-primary)] hover:bg-[var(--fill-hover)] disabled:cursor-not-allowed disabled:opacity-50"
              >
                <RotateCw aria-hidden="true" className="h-3.5 w-3.5" />
                Retry
              </button>
            </div>
          ) : (
            <div className="flex flex-wrap items-center justify-between gap-3">
              <p className="max-w-[65ch] text-[0.875rem] text-[var(--ink-secondary)]">
                {fps.status.state === "unavailable"
                  ? "No supported frame-rate capture provider is currently available on this system. Start RTSS or verify PresentMon is installed."
                  : "Frame-rate capture stopped unexpectedly. Retry to restart tracking."}
              </p>
              <button
                type="button"
                disabled={fpsBusy}
                onClick={onResumeFps}
                className="caliber-pressable inline-flex shrink-0 cursor-pointer items-center gap-1.5 rounded-lg bg-[var(--fill)] px-3 py-1.5 text-[0.875rem] font-medium text-[var(--ink-primary)] hover:bg-[var(--fill-hover)] disabled:cursor-not-allowed disabled:opacity-50"
              >
                <RotateCw aria-hidden="true" className="h-3.5 w-3.5" />
                Retry
              </button>
            </div>
          )}
        </>
      )}
    </section>
  );
}
