import { useCallback, useEffect, useId, useRef, useState } from "react";
import {
  AlertTriangle,
  Info,
  Pause,
  PictureInPicture2,
  Play,
} from "lucide-react";
import type { ModuleStatus, MonitorConfig } from "@/shared/ipc";
import { ErrorBanner } from "@/shared/ui/ErrorBanner";
import { ModuleHeader } from "@/shared/ui/ModuleHeader";
import { ModuleStateView } from "@/shared/ui/ModuleStateView";
import {
  isModuleStatusActive,
  resolveModuleStateAction,
  resolveModuleUiState,
} from "@/shared/ui/moduleState";
import {
  SegmentedControl,
  type SegmentedOption,
} from "@/shared/ui/SegmentedControl";
import { CoreUsageStrip } from "./components/CoreUsageStrip";
import { FpsStrip } from "./components/FpsStrip";
import { HardwareFooter } from "./components/HardwareFooter";
import { TelemetrySparkline } from "./components/TelemetrySparkline";
import {
  formatBytesGb,
  formatClockMhz,
  formatFrequencyGhz,
  formatPercent,
  formatTemperature,
  formatWatts,
} from "./monitorFormatting";
import { useMonitorState } from "./useMonitorState";

export interface MonitorViewProps {
  status: ModuleStatus;
  config: MonitorConfig;
  onEnable: () => void;
  onOpenMini: () => void;
  onOpenSettings: () => void;
}

type SampleIntervalOption = "500" | "1000" | "2000";

const SAMPLE_INTERVAL_OPTIONS: readonly SegmentedOption<SampleIntervalOption>[] =
  [
    { value: "500", label: "0.5s" },
    { value: "1000", label: "1s" },
    { value: "2000", label: "2s" },
  ];

function toSampleIntervalValue(ms: number): SampleIntervalOption {
  if (ms <= 500) return "500";
  if (ms >= 2000) return "2000";
  return "1000";
}

function MonitorSkeleton() {
  return (
    <section
      aria-busy="true"
      aria-label="Loading hardware telemetry"
      className="space-y-4"
    >
      <div className="caliber-monitor-grid">
        {[0, 1, 2].map((index) => (
          <div
            key={index}
            className="space-y-3 rounded-xl border border-[var(--border-subtle)] bg-[var(--surface-raised)] p-4"
          >
            <div className="flex items-center justify-between gap-2">
              <div className="caliber-skeleton h-4 w-16 rounded" />
              <div className="caliber-skeleton h-4 w-20 rounded" />
            </div>
            <div className="caliber-skeleton h-8 w-24 rounded-md" />
            <div className="caliber-skeleton h-12 w-full rounded-md" />
            <div className="caliber-skeleton h-1.5 w-full rounded-full" />
            <div className="space-y-2 border-t border-[var(--border-subtle)] pt-2.5">
              <div className="caliber-skeleton h-3.5 w-full rounded" />
              <div className="caliber-skeleton h-3.5 w-4/5 rounded" />
            </div>
          </div>
        ))}
      </div>

      <div className="space-y-3 rounded-xl border border-[var(--border-subtle)] bg-[var(--surface-raised)] p-4">
        <div className="flex items-center justify-between gap-2">
          <div className="caliber-skeleton h-4 w-28 rounded" />
          <div className="caliber-skeleton h-6 w-12 rounded-full" />
        </div>
        <div className="caliber-skeleton h-4 w-2/3 rounded" />
      </div>

      <div className="space-y-2.5 rounded-xl border border-[var(--border-subtle)] bg-[var(--surface-raised)] p-4">
        <div className="caliber-skeleton h-4 w-3/4 rounded" />
        <div className="caliber-skeleton h-4 w-1/2 rounded" />
      </div>
    </section>
  );
}

export function MonitorView({
  status,
  config,
  onEnable,
  onOpenMini,
  onOpenSettings,
}: MonitorViewProps) {
  const isModuleActive = isModuleStatusActive(status);
  const monitor = useMonitorState(isModuleActive, config);
  const acpiPopoverId = useId();
  const [copiedUrl, setCopiedUrl] = useState(false);
  const copyTimerRef = useRef<number | null>(null);

  useEffect(() => {
    return () => {
      if (copyTimerRef.current !== null) {
        window.clearTimeout(copyTimerRef.current);
      }
    };
  }, []);

  const { announceStatus } = monitor;

  const handleCopyUrl = useCallback(
    (url: string) => {
      if (
        typeof navigator === "undefined" ||
        typeof navigator.clipboard?.writeText !== "function"
      ) {
        announceStatus("Unable to copy metrics URL");
        return;
      }

      void navigator.clipboard
        .writeText(url)
        .then(() => {
          setCopiedUrl(true);
          announceStatus("Metrics URL copied");
          if (copyTimerRef.current !== null) {
            window.clearTimeout(copyTimerRef.current);
          }
          copyTimerRef.current = window.setTimeout(() => {
            setCopiedUrl(false);
          }, 2000);
        })
        .catch(() => {
          announceStatus("Unable to copy metrics URL");
        });
    },
    [announceStatus],
  );

  const resolvedUi = resolveModuleUiState(status, {
    loading: monitor.loading,
    hasData: monitor.snapshot !== null,
    loadError: monitor.loadError,
  });

  const stateAction = resolveModuleStateAction(status, resolvedUi, {
    enableLabel: "Enable Monitor",
    onEnable,
    onRetry: () => void monitor.refresh(),
  });

  const tick = monitor.snapshot?.tick ?? null;
  const showInlineSensorNotice =
    status.health.state === "running" &&
    tick !== null &&
    (tick.sensorStatus.state === "degraded" ||
      tick.sensorStatus.state === "error");

  const headerActions = isModuleActive ? (
    <>
      <button
        type="button"
        onClick={monitor.togglePaused}
        className="caliber-pressable inline-flex min-h-6 min-w-6 cursor-pointer items-center gap-1.5 rounded-lg border border-[var(--border-default)] bg-[var(--surface-raised)] px-2.5 py-1 text-xs font-medium text-[var(--ink-primary)] hover:border-[var(--border-strong)] hover:bg-[var(--surface-hover)]"
      >
        {monitor.paused ? (
          <Play
            aria-hidden="true"
            className="h-3.5 w-3.5 text-[var(--signal-warn)]"
          />
        ) : (
          <Pause aria-hidden="true" className="h-3.5 w-3.5" />
        )}
        {monitor.paused ? "Resume" : "Pause"}
      </button>

      <SegmentedControl
        options={SAMPLE_INTERVAL_OPTIONS}
        value={toSampleIntervalValue(monitor.activeConfig.sampleIntervalMs)}
        disabled={monitor.busyAction === "interval"}
        ariaLabel="Telemetry sample interval"
        onChange={(next) => void monitor.setSampleIntervalMs(Number(next))}
      />

      <button
        type="button"
        onClick={onOpenMini}
        className="caliber-pressable inline-flex min-h-6 min-w-6 cursor-pointer items-center gap-1.5 rounded-lg border border-[var(--border-default)] bg-[var(--surface-raised)] px-2.5 py-1 text-xs font-medium text-[var(--ink-primary)] hover:border-[var(--border-strong)] hover:bg-[var(--surface-hover)]"
      >
        <PictureInPicture2 aria-hidden="true" className="h-3.5 w-3.5" />
        Mini Mode
      </button>
    </>
  ) : null;

  return (
    <div className="space-y-5">
      <ModuleHeader
        title="Hardware & FPS Monitor"
        description="Live CPU, memory, and GPU telemetry with optional sensors, on-demand FPS tracking, Mini Mode overlay, and local metrics export."
        status={status}
        actions={headerActions}
      />

      <ErrorBanner
        error={monitor.actionError}
        onDismiss={monitor.clearActionError}
        dismissLabel="Dismiss monitor error"
      />

      {resolvedUi.state === "loading" ? (
        <MonitorSkeleton />
      ) : (
        <ModuleStateView
          state={resolvedUi.state}
          title="Monitor Module"
          disabled={resolvedUi.isDisabled}
          emptyTitle="Monitor is disabled"
          emptyDescription="Zero background threads, timers, or sensor readers are active. Enable Monitor in Settings or below."
          degradedReason={resolvedUi.degradedReason}
          error={resolvedUi.error}
          actionLabel={stateAction.actionLabel}
          onAction={stateAction.onAction}
        >
          {monitor.snapshot && tick ? (
            <div className="space-y-4">
              {showInlineSensorNotice ? (
                <div
                  data-testid="sensor-degraded-banner"
                  className="flex items-start gap-3 rounded-xl border border-[color-mix(in_oklab,var(--signal-warn)_32%,transparent)] bg-[var(--signal-warn-soft)] px-4 py-3 text-xs text-[var(--ink-primary)]"
                >
                  <AlertTriangle
                    aria-hidden="true"
                    className="mt-0.5 h-4 w-4 shrink-0 text-[var(--signal-warn)]"
                  />
                  <div className="min-w-0 space-y-0.5">
                    <p className="font-semibold">
                      Optional hardware sensors unavailable
                    </p>
                    <p className="max-w-[65ch] text-[var(--ink-secondary)]">
                      HWiNFO64 is not currently publishing sensor data. Launch
                      HWiNFO64 in Sensors-only mode and enable Shared Memory
                      Support in its settings for package temperatures and power
                      readings.
                    </p>
                  </div>
                </div>
              ) : null}

              {/* 3-Column Instrument Grid */}
              <div className="caliber-monitor-grid">
                {/* CPU Instrument Panel */}
                <section
                  aria-labelledby="monitor-cpu-heading"
                  className="flex min-w-0 flex-col gap-3 rounded-xl border border-[var(--border-subtle)] bg-[var(--surface-raised)] p-4"
                >
                  <div className="flex items-baseline justify-between gap-2">
                    <h2
                      id="monitor-cpu-heading"
                      className="text-[0.875rem] font-semibold tracking-[-0.01em] text-[var(--ink-primary)]"
                    >
                      CPU
                    </h2>
                    <span
                      aria-live="off"
                      className="font-mono text-xs tabular-nums text-[var(--ink-secondary)]"
                    >
                      {formatFrequencyGhz(tick.cpu.frequencyMhz)}
                    </span>
                  </div>

                  <p
                    aria-live="off"
                    className="text-[1.75rem] font-medium leading-[1.15] tracking-[-0.03em] tabular-nums text-[var(--ink-primary)]"
                  >
                    {formatPercent(tick.cpu.usagePercent)}
                  </p>

                  <TelemetrySparkline
                    label="CPU usage"
                    points={monitor.cpuHistory}
                    currentValue={tick.cpu.usagePercent}
                  />

                  <meter
                    className="caliber-meter"
                    min={0}
                    max={100}
                    low={80}
                    high={92}
                    optimum={0}
                    value={tick.cpu.usagePercent ?? 0}
                    aria-label="CPU usage"
                  />

                  <CoreUsageStrip perCoreUsage={tick.cpu.perCoreUsage} />

                  <dl className="mt-auto divide-y divide-[var(--border-subtle)] border-t border-[var(--border-subtle)] text-xs">
                    <div className="flex items-center justify-between gap-2 py-2">
                      <dt className="text-[var(--ink-muted)]">Temperature</dt>
                      <dd className="flex items-center gap-1.5">
                        <span
                          aria-live="off"
                          className="font-mono tabular-nums text-[var(--ink-primary)]"
                        >
                          {formatTemperature(tick.cpu.temperatureC)}
                        </span>

                        {tick.cpu.temperatureSource === "acpi_thermal_zone" ? (
                          <>
                            <span className="rounded-md bg-[var(--signal-warn-soft)] px-1.5 py-0.5 font-mono text-[0.6875rem] leading-none text-[var(--signal-warn)]">
                              ACPI
                            </span>
                            <button
                              type="button"
                              popoverTarget={acpiPopoverId}
                              aria-label="About approximate ACPI temperature"
                              className="caliber-toggletip-anchor caliber-pressable inline-flex min-h-6 min-w-6 cursor-pointer items-center justify-center rounded-md text-[var(--ink-muted)] hover:bg-[var(--surface-hover)] hover:text-[var(--ink-primary)]"
                            >
                              <Info aria-hidden="true" className="h-3.5 w-3.5" />
                            </button>
                            <div
                              id={acpiPopoverId}
                              popover="auto"
                              className="caliber-popover caliber-toggletip-popover text-xs leading-relaxed"
                            >
                              <p className="font-semibold text-[var(--ink-primary)]">
                                Approximate thermal zone reading
                              </p>
                              <p className="mt-1 text-[var(--ink-secondary)]">
                                Reported by the system ACPI thermal zone, which
                                reflects motherboard or chassis sensors rather
                                than individual CPU cores. Run HWiNFO64 with
                                sensor sharing enabled for direct package
                                temperatures.
                              </p>
                            </div>
                          </>
                        ) : tick.cpu.temperatureSource === "hwinfo" ? (
                          <span className="rounded-md bg-[var(--well)] px-1.5 py-0.5 font-mono text-[0.6875rem] leading-none text-[var(--ink-muted)]">
                            HWiNFO
                          </span>
                        ) : null}
                      </dd>
                    </div>

                    <div className="flex items-center justify-between gap-2 py-2">
                      <dt className="text-[var(--ink-muted)]">Package Power</dt>
                      <dd
                        aria-live="off"
                        className="font-mono tabular-nums text-[var(--ink-primary)]"
                      >
                        {formatWatts(tick.cpu.powerWatts)}
                      </dd>
                    </div>

                    <div className="flex items-center justify-between gap-2 pt-2">
                      <dt className="text-[var(--ink-muted)]">Cores</dt>
                      <dd className="font-mono tabular-nums text-[var(--ink-secondary)]">
                        {tick.cpu.physicalCores}c / {tick.cpu.logicalCores}t
                      </dd>
                    </div>
                  </dl>
                </section>

                {/* Memory Instrument Panel */}
                <section
                  aria-labelledby="monitor-memory-heading"
                  className="flex min-w-0 flex-col gap-3 rounded-xl border border-[var(--border-subtle)] bg-[var(--surface-raised)] p-4"
                >
                  <div className="flex items-baseline justify-between gap-2">
                    <h2
                      id="monitor-memory-heading"
                      className="text-[0.875rem] font-semibold tracking-[-0.01em] text-[var(--ink-primary)]"
                    >
                      Memory
                    </h2>
                    <span
                      aria-live="off"
                      className="font-mono text-xs tabular-nums text-[var(--ink-secondary)]"
                    >
                      {formatBytesGb(tick.ram.usedBytes)} /{" "}
                      {formatBytesGb(tick.ram.totalBytes)}
                    </span>
                  </div>

                  <p
                    aria-live="off"
                    className="text-[1.75rem] font-medium leading-[1.15] tracking-[-0.03em] tabular-nums text-[var(--ink-primary)]"
                  >
                    {formatPercent(tick.ram.usagePercent)}
                  </p>

                  <TelemetrySparkline
                    label="Memory usage"
                    points={monitor.ramHistory}
                    currentValue={tick.ram.usagePercent}
                  />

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

                  <dl className="mt-auto divide-y divide-[var(--border-subtle)] border-t border-[var(--border-subtle)] text-xs">
                    <div className="flex items-center justify-between gap-2 py-2">
                      <dt className="text-[var(--ink-muted)]">In Use</dt>
                      <dd
                        aria-live="off"
                        className="font-mono tabular-nums text-[var(--ink-primary)]"
                      >
                        {formatBytesGb(tick.ram.usedBytes)}
                      </dd>
                    </div>

                    <div className="flex items-center justify-between gap-2 py-2">
                      <dt className="text-[var(--ink-muted)]">Available</dt>
                      <dd
                        aria-live="off"
                        className="font-mono tabular-nums text-[var(--ink-primary)]"
                      >
                        {formatBytesGb(tick.ram.availableBytes)}
                      </dd>
                    </div>

                    <div className="flex items-center justify-between gap-2 pt-2">
                      <dt className="text-[var(--ink-muted)]">Installed</dt>
                      <dd className="font-mono tabular-nums text-[var(--ink-secondary)]">
                        {formatBytesGb(tick.ram.totalBytes)}
                      </dd>
                    </div>
                  </dl>
                </section>

                {/* GPU Instrument Panel */}
                <section
                  aria-labelledby="monitor-gpu-heading"
                  className="flex min-w-0 flex-col gap-3 rounded-xl border border-[var(--border-subtle)] bg-[var(--surface-raised)] p-4"
                >
                  <div className="flex items-baseline justify-between gap-2">
                    <h2
                      id="monitor-gpu-heading"
                      className="text-[0.875rem] font-semibold tracking-[-0.01em] text-[var(--ink-primary)]"
                    >
                      GPU
                    </h2>
                    {tick.gpu ? (
                      <span className="truncate font-mono text-[0.6875rem] text-[var(--ink-muted)]">
                        {tick.gpu.source === "nvml" ? "NVIDIA" : "HWiNFO"}
                      </span>
                    ) : (
                      <span className="font-mono text-[0.6875rem] text-[var(--ink-muted)]">
                        Unavailable
                      </span>
                    )}
                  </div>

                  {tick.gpu ? (
                    <>
                      <div className="space-y-0.5">
                        <p
                          aria-live="off"
                          className="text-[1.75rem] font-medium leading-[1.15] tracking-[-0.03em] tabular-nums text-[var(--ink-primary)]"
                        >
                          {formatPercent(tick.gpu.usagePercent)}
                        </p>
                        <p className="truncate text-xs text-[var(--ink-secondary)]">
                          {tick.gpu.name}
                        </p>
                      </div>

                      <TelemetrySparkline
                        label="GPU usage"
                        points={monitor.gpuHistory}
                        currentValue={tick.gpu.usagePercent}
                      />

                      {tick.gpu.usagePercent != null ? (
                        <meter
                          className="caliber-meter"
                          min={0}
                          max={100}
                          low={80}
                          high={92}
                          optimum={0}
                          value={tick.gpu.usagePercent}
                          aria-label="GPU usage"
                        />
                      ) : (
                        <div
                          aria-hidden="true"
                          className="h-1.5 w-full rounded-full bg-[var(--well)]"
                        />
                      )}

                      <dl className="mt-auto divide-y divide-[var(--border-subtle)] border-t border-[var(--border-subtle)] text-xs">
                        <div className="flex items-center justify-between gap-2 py-2">
                          <dt className="text-[var(--ink-muted)]">VRAM</dt>
                          <dd
                            aria-live="off"
                            className="font-mono tabular-nums text-[var(--ink-primary)]"
                          >
                            {tick.gpu.memoryUsedBytes != null ||
                            tick.gpu.memoryTotalBytes != null
                              ? `${formatBytesGb(tick.gpu.memoryUsedBytes)} / ${formatBytesGb(tick.gpu.memoryTotalBytes)}`
                              : "—"}
                          </dd>
                        </div>

                        <div className="flex items-center justify-between gap-2 py-2">
                          <dt className="text-[var(--ink-muted)]">
                            Temperature
                          </dt>
                          <dd
                            aria-live="off"
                            className="font-mono tabular-nums text-[var(--ink-primary)]"
                          >
                            {formatTemperature(tick.gpu.temperatureC)}
                            {tick.gpu.hotspotTemperatureC != null ? (
                              <span className="ml-1.5 text-[var(--ink-muted)]">
                                (Hot {formatTemperature(tick.gpu.hotspotTemperatureC)})
                              </span>
                            ) : null}
                          </dd>
                        </div>

                        <div className="flex items-center justify-between gap-2 pt-2">
                          <dt className="text-[var(--ink-muted)]">
                            Power / Clock
                          </dt>
                          <dd
                            aria-live="off"
                            className="font-mono tabular-nums text-[var(--ink-secondary)]"
                          >
                            {formatWatts(tick.gpu.powerWatts)} ·{" "}
                            {formatClockMhz(tick.gpu.coreClockMhz)}
                          </dd>
                        </div>
                      </dl>
                    </>
                  ) : (
                    <div className="flex flex-1 flex-col justify-between gap-3">
                      <p
                        aria-live="off"
                        className="text-[1.75rem] font-medium leading-[1.15] tracking-[-0.03em] tabular-nums text-[var(--ink-muted)]"
                      >
                        —
                      </p>
                      <p className="text-[0.8125rem] leading-relaxed text-[var(--ink-secondary)]">
                        No supported GPU telemetry detected. NVIDIA graphics
                        cards report automatically; AMD and Intel GPUs report
                        when HWiNFO64 is running with sensor sharing enabled.
                      </p>
                    </div>
                  )}
                </section>
              </div>

              <FpsStrip
                fps={monitor.snapshot.fps}
                busy={monitor.busyAction === "fps"}
                onToggle={(nextEnabled) =>
                  void monitor.toggleFpsTracking(nextEnabled)
                }
                onResume={() => void monitor.resumeFpsTracking()}
              />

              <HardwareFooter
                systemInfo={monitor.snapshot.systemInfo}
                uptimeSeconds={tick.uptimeSeconds}
                prometheus={monitor.snapshot.prometheus}
                copiedUrl={copiedUrl}
                onCopyUrl={handleCopyUrl}
                onOpenSettings={onOpenSettings}
              />
            </div>
          ) : null}
        </ModuleStateView>
      )}

      <div role="status" aria-live="polite" className="sr-only">
        {monitor.statusNotice ?? ""}
      </div>
    </div>
  );
}
