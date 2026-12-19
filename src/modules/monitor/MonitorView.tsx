import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  AlertTriangle,
  Check,
  Copy,
  Pause,
  PictureInPicture2,
  Play,
  RotateCcw,
} from "lucide-react";
import type {
  IncidentExportFormat,
  ModuleStatus,
  MonitorConfig,
} from "@/shared/ipc";
import { cn } from "@/shared/ui/cn";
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
import { ToastNotice } from "@/shared/ui/ToastNotice";
import { ChannelStrip, type MonitorChannel } from "./components/ChannelStrip";
import { FlightRecorderPanel } from "./components/FlightRecorderPanel";
import { FocusLens } from "./components/FocusLens";
import { HardwareStatusBar } from "./components/HardwareStatusBar";
import { TelemetryScope, type ScopeLens } from "./components/TelemetryScope";
import {
  buildTelemetrySnapshotText,
  computeOperatingPosture,
  formatUptime,
} from "./monitorFormatting";
import { useMonitorState } from "./useMonitorState";
import { useTopConsumers } from "./useTopConsumers";

export interface MonitorViewProps {
  status: ModuleStatus;
  config: MonitorConfig;
  onEnable: () => void;
  onOpenMini: () => void;
  onOpenSettings: () => void;
  onInspectProcesses?: (deepLinkQuery: string) => void;
  onOpenPower?: () => void;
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
      className="space-y-3"
    >
      <div className="overflow-hidden rounded-xl border border-[var(--border-subtle)] bg-[var(--surface-raised)]">
        <div className="space-y-2.5 p-4">
          <div className="flex items-center justify-between gap-2">
            <div className="caliber-skeleton h-6 w-48 rounded-md" />
            <div className="caliber-skeleton h-4 w-44 rounded" />
          </div>
          <div className="caliber-skeleton h-[136px] w-full rounded-lg" />
        </div>

        <div className="caliber-channel-grid border-t border-[var(--border-subtle)]">
          {[0, 1, 2, 3].map((index) => (
            <div
              key={index}
              className="caliber-channel-cell space-y-2 px-4 py-3"
            >
              <div className="caliber-skeleton h-3.5 w-16 rounded" />
              <div className="caliber-skeleton h-7 w-20 rounded-md" />
              <div className="caliber-skeleton h-3 w-28 rounded" />
            </div>
          ))}
        </div>

        <div className="space-y-2.5 border-t border-[var(--border-subtle)] p-4">
          <div className="caliber-skeleton h-4 w-44 rounded" />
          <div className="caliber-skeleton h-12 w-full rounded-md" />
        </div>
      </div>

      <div className="rounded-xl border border-[var(--border-subtle)] bg-[var(--surface-raised)] px-3.5 py-2.5">
        <div className="caliber-skeleton h-4 w-2/3 rounded" />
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
  onInspectProcesses,
  onOpenPower,
}: MonitorViewProps) {
  const isModuleActive = isModuleStatusActive(status);
  const monitor = useMonitorState(isModuleActive, config);

  const [selectedChannel, setSelectedChannel] = useState<MonitorChannel>("cpu");
  const topConsumers = useTopConsumers(
    isModuleActive,
    monitor.paused,
    selectedChannel,
    monitor.windowVisible,
  );
  const [scopeLens, setScopeLens] = useState<ScopeLens>("all");
  const [incidentsOpen, setIncidentsOpen] = useState(false);
  const [selectedIncidentId, setSelectedIncidentId] = useState<number | null>(
    null,
  );
  const [prevActive, setPrevActive] = useState(isModuleActive);
  const [copiedUrl, setCopiedUrl] = useState(false);
  const [copiedSnapshot, setCopiedSnapshot] = useState(false);

  if (isModuleActive !== prevActive) {
    setPrevActive(isModuleActive);
    if (!isModuleActive) {
      setIncidentsOpen(false);
      setSelectedIncidentId(null);
    }
  }

  const mountedRef = useRef(true);
  const copyUrlTimerRef = useRef<number | null>(null);
  const copySnapTimerRef = useRef<number | null>(null);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      if (copyUrlTimerRef.current !== null) {
        window.clearTimeout(copyUrlTimerRef.current);
        copyUrlTimerRef.current = null;
      }
      if (copySnapTimerRef.current !== null) {
        window.clearTimeout(copySnapTimerRef.current);
        copySnapTimerRef.current = null;
      }
    };
  }, []);

  const {
    announceStatus,
    toggleFpsTracking,
    renderIncidentsReport,
    saveIncidentsReport,
  } = monitor;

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
          if (!mountedRef.current) return;
          setCopiedUrl(true);
          announceStatus("Metrics URL copied");
          if (copyUrlTimerRef.current !== null) {
            window.clearTimeout(copyUrlTimerRef.current);
          }
          copyUrlTimerRef.current = window.setTimeout(() => {
            copyUrlTimerRef.current = null;
            if (mountedRef.current) {
              setCopiedUrl(false);
            }
          }, 2000);
        })
        .catch(() => {
          if (!mountedRef.current) return;
          announceStatus("Unable to copy metrics URL");
        });
    },
    [announceStatus],
  );

  const handleCopySnapshot = useCallback(() => {
    if (!monitor.snapshot) return;
    if (
      typeof navigator === "undefined" ||
      typeof navigator.clipboard?.writeText !== "function"
    ) {
      announceStatus("Unable to copy hardware snapshot");
      return;
    }

    const summary = buildTelemetrySnapshotText(
      monitor.snapshot,
      monitor.history,
    );
    void navigator.clipboard
      .writeText(summary)
      .then(() => {
        if (!mountedRef.current) return;
        setCopiedSnapshot(true);
        announceStatus("Hardware snapshot copied");
        if (copySnapTimerRef.current !== null) {
          window.clearTimeout(copySnapTimerRef.current);
        }
        copySnapTimerRef.current = window.setTimeout(() => {
          copySnapTimerRef.current = null;
          if (mountedRef.current) {
            setCopiedSnapshot(false);
          }
        }, 2000);
      })
      .catch(() => {
        if (!mountedRef.current) return;
        announceStatus("Unable to copy hardware snapshot");
      });
  }, [announceStatus, monitor.history, monitor.snapshot]);

  const handleChannelSelect = useCallback((channel: MonitorChannel) => {
    setSelectedChannel(channel);
    setScopeLens((prev) => (prev === "all" ? "all" : channel));
  }, []);

  const handleScopeLensChange = useCallback((lens: ScopeLens) => {
    setScopeLens(lens);
    if (lens !== "all") {
      setSelectedChannel(lens);
    }
  }, []);

  const handleToggleFps = useCallback(
    (nextEnabled: boolean) => {
      if (nextEnabled) {
        setSelectedChannel("fps");
      }
      void toggleFpsTracking(nextEnabled);
    },
    [toggleFpsTracking],
  );

  const effectiveSelectedIncidentId = useMemo(() => {
    if (
      selectedIncidentId !== null &&
      monitor.incidents.some((inc) => inc.id === selectedIncidentId)
    ) {
      return selectedIncidentId;
    }
    return monitor.incidents[0]?.id ?? null;
  }, [monitor.incidents, selectedIncidentId]);

  const handleToggleIncidents = useCallback(() => {
    setIncidentsOpen((prev) => !prev);
  }, []);

  const handleSelectIncidentFromScope = useCallback((id: number) => {
    setSelectedIncidentId(id);
    setIncidentsOpen(true);
  }, []);

  const handleCopyIncidentReport = useCallback(
    (incidentId: number | null, format: IncidentExportFormat) => {
      if (
        typeof navigator === "undefined" ||
        typeof navigator.clipboard?.writeText !== "function"
      ) {
        announceStatus("Unable to copy Flight Recorder report");
        return;
      }

      void renderIncidentsReport(incidentId, format).then((text) => {
        if (!mountedRef.current || !text) return;
        void navigator.clipboard
          .writeText(text)
          .then(() => {
            if (!mountedRef.current) return;
            announceStatus(
              incidentId === null
                ? "Flight Recorder session copied"
                : `Incident #${incidentId} copied as Markdown`,
            );
          })
          .catch(() => {
            if (!mountedRef.current) return;
            announceStatus("Unable to copy Flight Recorder report");
          });
      });
    },
    [announceStatus, renderIncidentsReport],
  );

  const handleSaveIncidentReport = useCallback(
    (incidentId: number | null, format: IncidentExportFormat) => {
      void saveIncidentsReport(incidentId, format);
    },
    [saveIncidentsReport],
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
  const fps = monitor.snapshot?.fps ?? null;

  const posture = useMemo(
    () => (tick && fps ? computeOperatingPosture(tick, fps) : null),
    [tick, fps],
  );

  const showInlineSensorNotice =
    status.health.state === "running" &&
    tick !== null &&
    (tick.sensorStatus.state === "degraded" ||
      tick.sensorStatus.state === "error");

  const statusExtra =
    isModuleActive && posture ? (
      <span
        title={posture.detail}
        data-testid="monitor-posture-pill"
        className={cn(
          "inline-flex items-center gap-1.5 rounded-full px-2.5 py-0.5 text-xs font-medium tabular-nums",
          posture.tone === "ok"
            ? "bg-[var(--signal-ok-soft)] text-[var(--signal-ok)]"
            : posture.tone === "info"
              ? "bg-[var(--signal-info-soft)] text-[var(--signal-info)]"
              : posture.tone === "warn"
                ? "bg-[var(--signal-warn-soft)] text-[var(--signal-warn)]"
                : "bg-[var(--signal-danger-soft)] text-[var(--signal-danger)]",
        )}
      >
        {posture.label}
      </span>
    ) : null;

  const headerActions = isModuleActive ? (
    <>
      <button
        type="button"
        onClick={monitor.togglePaused}
        className="caliber-pressable inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg border border-[var(--border-default)] bg-[var(--surface-raised)] px-2.5 text-[0.8125rem] font-medium text-[var(--ink-primary)] hover:border-[var(--border-strong)] hover:bg-[var(--surface-hover)]"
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
        size="compact"
        ariaLabel="Telemetry sample interval"
        onChange={(next) => void monitor.setSampleIntervalMs(Number(next))}
      />

      <span
        aria-hidden="true"
        className="hidden h-4 w-px bg-[var(--border-subtle)] @2xl:inline-block"
      />

      {monitor.snapshot ? (
        <>
          <button
            type="button"
            onClick={monitor.resetSessionPeaks}
            title="Reset session history and peak markers"
            aria-label="Reset session peaks"
            className="caliber-pressable inline-flex h-8 w-8 cursor-pointer items-center justify-center rounded-lg border border-[var(--border-default)] bg-[var(--surface-raised)] text-[var(--ink-secondary)] hover:border-[var(--border-strong)] hover:bg-[var(--surface-hover)] hover:text-[var(--ink-primary)]"
          >
            <RotateCcw aria-hidden="true" className="h-3.5 w-3.5" />
          </button>

          <button
            type="button"
            onClick={handleCopySnapshot}
            title="Copy live hardware and peak summary"
            aria-label={copiedSnapshot ? "Snapshot copied" : "Copy snapshot"}
            className="caliber-pressable inline-flex h-8 w-8 cursor-pointer items-center justify-center rounded-lg border border-[var(--border-default)] bg-[var(--surface-raised)] text-[var(--ink-secondary)] hover:border-[var(--border-strong)] hover:bg-[var(--surface-hover)] hover:text-[var(--ink-primary)]"
          >
            {copiedSnapshot ? (
              <Check
                aria-hidden="true"
                className="h-3.5 w-3.5 text-[var(--signal-ok)]"
              />
            ) : (
              <Copy aria-hidden="true" className="h-3.5 w-3.5" />
            )}
          </button>
        </>
      ) : null}

      <button
        type="button"
        onClick={onOpenMini}
        className="caliber-pressable inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-lg border border-[var(--border-default)] bg-[var(--surface-raised)] px-2.5 text-[0.8125rem] font-medium text-[var(--ink-primary)] hover:border-[var(--border-strong)] hover:bg-[var(--surface-hover)]"
      >
        <PictureInPicture2 aria-hidden="true" className="h-3.5 w-3.5" />
        Mini Mode
      </button>
    </>
  ) : null;

  return (
    <div className="space-y-3.5">
      <ModuleHeader
        title="Hardware & FPS Monitor"
        status={status}
        statusExtra={statusExtra}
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
          {monitor.snapshot && tick && fps ? (
            <div className="space-y-3">
              {showInlineSensorNotice ? (
                <div
                  data-testid="sensor-degraded-banner"
                  className="flex items-center gap-2.5 rounded-xl border border-[color-mix(in_oklab,var(--signal-warn)_32%,transparent)] bg-[var(--signal-warn-soft)] px-3.5 py-2 text-[0.8125rem] text-[var(--ink-primary)]"
                >
                  <AlertTriangle
                    aria-hidden="true"
                    className="h-4 w-4 shrink-0 text-[var(--signal-warn)]"
                  />
                  <p className="min-w-0 text-[var(--ink-secondary)]">
                    <span className="font-semibold text-[var(--ink-primary)]">
                      Optional sensors offline:
                    </span>{" "}
                    Start HWiNFO64 in Sensors-only mode with Shared Memory
                    Support enabled for package temperatures and power readings.
                  </p>
                </div>
              ) : null}

              {/* Unified Precision Instrument Console (Single-Elevation, Zero Nested Cards) */}
              <div className="overflow-hidden rounded-xl border border-[var(--border-subtle)] bg-[var(--surface-raised)]">
                <TelemetryScope
                  history={monitor.history}
                  lens={scopeLens}
                  hasGpu={tick.gpu !== null}
                  sampleIntervalMs={monitor.activeConfig.sampleIntervalMs}
                  paused={monitor.paused}
                  incidents={monitor.incidents}
                  incidentsOpen={incidentsOpen}
                  selectedIncidentId={effectiveSelectedIncidentId}
                  onLensChange={handleScopeLensChange}
                  onTogglePaused={monitor.togglePaused}
                  onToggleIncidents={handleToggleIncidents}
                  onSelectIncident={handleSelectIncidentFromScope}
                />

                <ChannelStrip
                  tick={tick}
                  fps={fps}
                  selected={selectedChannel}
                  fpsBusy={monitor.busyAction === "fps"}
                  onSelect={handleChannelSelect}
                  onToggleFps={handleToggleFps}
                />

                <FocusLens
                  channel={selectedChannel}
                  tick={tick}
                  fps={fps}
                  history={monitor.history}
                  fpsBusy={monitor.busyAction === "fps"}
                  topConsumers={topConsumers}
                  onResumeFps={() => void monitor.resumeFpsTracking()}
                  onOpenMini={onOpenMini}
                  onInspectProcesses={onInspectProcesses}
                  onOpenPower={onOpenPower}
                />
              </div>

              {incidentsOpen ? (
                <FlightRecorderPanel
                  incidents={monitor.incidents}
                  selectedIncidentId={effectiveSelectedIncidentId}
                  busy={
                    monitor.busyAction === "incidents-clear" ||
                    monitor.busyAction === "incidents-export" ||
                    monitor.busyAction === "incidents-save"
                  }
                  onSelectIncident={setSelectedIncidentId}
                  onCopyReport={handleCopyIncidentReport}
                  onSaveReport={handleSaveIncidentReport}
                  onClear={() => void monitor.clearIncidents()}
                  onClose={() => setIncidentsOpen(false)}
                  onInspectProcesses={onInspectProcesses}
                />
              ) : null}

              <HardwareStatusBar
                systemInfo={monitor.snapshot.systemInfo}
                formattedUptime={formatUptime(
                  tick.uptimeSeconds ?? monitor.snapshot.systemInfo.uptimeSeconds,
                )}
                sensorStatus={tick.sensorStatus}
                prometheus={monitor.snapshot.prometheus}
                copiedUrl={copiedUrl}
                onCopyUrl={handleCopyUrl}
                onOpenSettings={onOpenSettings}
              />
            </div>
          ) : null}
        </ModuleStateView>
      )}

      <ToastNotice
        message={monitor.statusNotice}
        noticeKey={monitor.statusNoticeKey}
        onDismiss={monitor.clearStatusNotice}
      />

      <div role="status" aria-live="polite" className="sr-only">
        {monitor.statusNotice ?? ""}
      </div>
    </div>
  );
}
