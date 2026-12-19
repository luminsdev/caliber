import { useId, useRef, useState, type CSSProperties } from "react";
import {
  ArrowUpRight,
  ChevronDown,
  Copy,
  Download,
  Trash2,
  X,
} from "lucide-react";
import type {
  FlightIncident,
  IncidentExportFormat,
  TopConsumerEntry,
} from "@/shared/ipc";
import { formatBytes } from "@/shared/format";
import {
  encodeProcessesFocusLink,
  type ProcessesFocusMetric,
} from "@/shared/navigation";
import { cn } from "@/shared/ui/cn";
import { ConfirmDialog } from "@/shared/ui/ConfirmDialog";
import { StatusDot } from "@/shared/ui/StatusDot";
import {
  formatBytesGb,
  formatFps,
  formatPercent,
  formatTemperature,
} from "../monitorFormatting";

export interface FlightRecorderPanelProps {
  incidents: readonly FlightIncident[];
  selectedIncidentId: number | null;
  busy: boolean;
  onSelectIncident: (id: number) => void;
  onCopyReport: (incidentId: number | null, format: IncidentExportFormat) => void;
  onSaveReport: (incidentId: number | null, format: IncidentExportFormat) => void;
  onClear: () => void;
  onClose: () => void;
  onInspectProcesses?: (deepLinkQuery: string) => void;
}

type PopoverElement = HTMLDivElement & {
  hidePopover?: () => void;
};

function toAnchorIdent(reactId: string): string {
  return `--caliber-anchor-${reactId.replace(/[^a-zA-Z0-9_-]/g, "")}`;
}

function formatIncidentTime(timestampMs: number | null | undefined): string {
  if (timestampMs == null || !Number.isFinite(timestampMs)) {
    return "—";
  }
  const date = new Date(timestampMs);
  if (Number.isNaN(date.getTime())) {
    return "—";
  }
  return date.toLocaleTimeString([], {
    hour: "2-digit",
    minute: "2-digit",
    second: "2-digit",
    hour12: false,
  });
}

function CulpritChipGroup({
  label,
  metric,
  entries,
  onInspectProcesses,
}: {
  label: string;
  metric: ProcessesFocusMetric;
  entries: readonly TopConsumerEntry[];
  onInspectProcesses?: (deepLinkQuery: string) => void;
}) {
  return (
    <div className="space-y-1.5">
      <div className="text-xs font-medium text-[var(--ink-muted)]">{label}</div>
      {entries.length === 0 ? (
        <p className="text-xs text-[var(--ink-muted)]">
          No process culprits captured for this event
        </p>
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

export function FlightRecorderPanel({
  incidents,
  selectedIncidentId,
  busy,
  onSelectIncident,
  onCopyReport,
  onSaveReport,
  onClear,
  onClose,
  onInspectProcesses,
}: FlightRecorderPanelProps) {
  const [confirmClearOpen, setConfirmClearOpen] = useState(false);
  const exportPopoverId = useId();
  const exportAnchorName = toAnchorIdent(exportPopoverId);
  const exportPopoverRef = useRef<PopoverElement | null>(null);

  const selected =
    incidents.find((inc) => inc.id === selectedIncidentId) ??
    incidents[0] ??
    null;

  const hideExportPopover = () => {
    try {
      exportPopoverRef.current?.hidePopover?.();
    } catch {
      // Ignore if already closed or unsupported.
    }
  };

  return (
    <section
      data-testid="flight-recorder-panel"
      aria-label="Flight Recorder"
      className="overflow-hidden rounded-xl border border-[var(--border-subtle)] bg-[var(--surface-raised)]"
    >
      {/* Header Bar */}
      <div className="flex flex-wrap items-center justify-between gap-2 border-b border-[var(--border-subtle)] px-4 py-2.5">
        <div className="flex min-w-0 flex-wrap items-center gap-2">
          <h2 className="text-[0.9375rem] font-semibold tracking-[-0.01em] text-[var(--ink-primary)]">
            Flight Recorder
          </h2>
          <span className="rounded-md bg-[var(--well)] px-2 py-0.5 text-xs text-[var(--ink-muted)]">
            In-memory · Zero disk writes
          </span>
          {incidents.length > 0 ? (
            <span className="font-mono text-xs tabular-nums text-[var(--ink-muted)]">
              {incidents.length} / 16
            </span>
          ) : null}
        </div>

        <div className="flex flex-wrap items-center gap-1.5">
          {incidents.length > 0 ? (
            <>
              <button
                type="button"
                disabled={busy}
                popoverTarget={exportPopoverId}
                style={
                  {
                    anchorName: exportAnchorName,
                  } as CSSProperties
                }
                className="caliber-pressable inline-flex cursor-pointer items-center gap-1 rounded-md border border-[var(--border-default)] bg-[var(--surface)] px-2 py-1 text-xs font-medium text-[var(--ink-primary)] hover:border-[var(--border-strong)] hover:bg-[var(--surface-hover)] disabled:cursor-not-allowed disabled:opacity-50"
              >
                <Download aria-hidden="true" className="h-3.5 w-3.5" />
                Export Session
                <ChevronDown aria-hidden="true" className="h-3 w-3 text-[var(--ink-muted)]" />
              </button>

              <div
                ref={exportPopoverRef}
                id={exportPopoverId}
                popover="auto"
                style={
                  {
                    positionAnchor: exportAnchorName,
                  } as CSSProperties
                }
                className="caliber-popover caliber-anchored-popover w-52"
              >
                <div className="flex flex-col gap-0.5">
                  <button
                    type="button"
                    disabled={busy}
                    onClick={() => {
                      hideExportPopover();
                      onCopyReport(null, "markdown");
                    }}
                    className="caliber-pressable flex w-full cursor-pointer items-center gap-2 rounded-md px-2.5 py-1.5 text-left text-[0.8125rem] text-[var(--ink-primary)] hover:bg-[var(--surface-hover)] disabled:opacity-50"
                  >
                    <Copy aria-hidden="true" className="h-3.5 w-3.5 text-[var(--ink-muted)]" />
                    Copy All Markdown
                  </button>
                  <button
                    type="button"
                    disabled={busy}
                    onClick={() => {
                      hideExportPopover();
                      onSaveReport(null, "markdown");
                    }}
                    className="caliber-pressable flex w-full cursor-pointer items-center gap-2 rounded-md px-2.5 py-1.5 text-left text-[0.8125rem] text-[var(--ink-primary)] hover:bg-[var(--surface-hover)] disabled:opacity-50"
                  >
                    <Download aria-hidden="true" className="h-3.5 w-3.5 text-[var(--ink-muted)]" />
                    Save Session .md
                  </button>
                  <button
                    type="button"
                    disabled={busy}
                    onClick={() => {
                      hideExportPopover();
                      onSaveReport(null, "json");
                    }}
                    className="caliber-pressable flex w-full cursor-pointer items-center gap-2 rounded-md px-2.5 py-1.5 text-left text-[0.8125rem] text-[var(--ink-primary)] hover:bg-[var(--surface-hover)] disabled:opacity-50"
                  >
                    <Download aria-hidden="true" className="h-3.5 w-3.5 text-[var(--ink-muted)]" />
                    Save Session .json
                  </button>
                </div>
              </div>

              <button
                type="button"
                disabled={busy}
                onClick={() => setConfirmClearOpen(true)}
                className="caliber-pressable inline-flex cursor-pointer items-center gap-1 rounded-md border border-[var(--border-subtle)] bg-[var(--surface)] px-2 py-1 text-xs font-medium text-[var(--ink-secondary)] hover:border-[var(--border-default)] hover:bg-[var(--surface-hover)] hover:text-[var(--ink-primary)] disabled:cursor-not-allowed disabled:opacity-50"
              >
                <Trash2 aria-hidden="true" className="h-3.5 w-3.5" />
                Clear
              </button>
            </>
          ) : null}

          <button
            type="button"
            aria-label="Close Flight Recorder"
            onClick={onClose}
            className="caliber-pressable inline-flex min-h-6 min-w-6 cursor-pointer items-center justify-center rounded-md p-1 text-[var(--ink-muted)] hover:bg-[var(--surface-hover)] hover:text-[var(--ink-primary)]"
          >
            <X aria-hidden="true" className="h-3.5 w-3.5" />
          </button>
        </div>
      </div>

      {/* Empty State vs. Populated Inspector */}
      {incidents.length === 0 || !selected ? (
        <div className="bg-[var(--well)]/45 px-4 py-6 text-center">
          <p className="text-[0.875rem] font-medium text-[var(--ink-primary)]">
            No anomalies recorded in this session
          </p>
          <p className="mx-auto mt-1 max-w-[60ch] text-[0.8125rem] leading-relaxed text-[var(--ink-secondary)]">
            Sustained spikes (Commit ≥ 90%, CPU ≥ 92%, high temperatures, or 1%
            low frame drops) are captured automatically in RAM with top process
            culprits and zero background disk writes.
          </p>
        </div>
      ) : (
        <div className="grid grid-cols-1 divide-y divide-[var(--border-subtle)] lg:grid-cols-[minmax(14rem,18rem)_minmax(0,1fr)] lg:divide-x lg:divide-y-0">
          {/* Incident Selector List (Newest First) */}
          <div
            aria-label="Captured incidents"
            className="caliber-scroll max-h-72 divide-y divide-[var(--border-subtle)]"
          >
            {incidents.map((incident) => {
              const isSelected = incident.id === selected.id;
              const isCritical = incident.severity === "critical";
              const timeLabel = formatIncidentTime(incident.timestampMs);
              return (
                <button
                  key={incident.id}
                  type="button"
                  aria-current={isSelected ? "true" : undefined}
                  aria-label={`${incident.title}, ${incident.triggerValueLabel}, ${timeLabel}`}
                  onClick={() => onSelectIncident(incident.id)}
                  className={cn(
                    "flex w-full cursor-pointer flex-col gap-1 px-3.5 py-2.5 text-left transition-colors duration-150",
                    isSelected
                      ? "bg-[var(--surface-hover)]"
                      : "hover:bg-[var(--surface-hover)]/50",
                  )}
                >
                  <div className="flex items-center justify-between gap-2">
                    <span className="inline-flex min-w-0 items-center gap-1.5">
                      <StatusDot tone={isCritical ? "error" : "degraded"} />
                      <span className="truncate text-[0.8125rem] font-medium text-[var(--ink-primary)]">
                        {incident.title}
                      </span>
                    </span>
                    <span className="shrink-0 font-mono text-xs tabular-nums text-[var(--ink-muted)]">
                      {timeLabel}
                    </span>
                  </div>

                  <div className="flex items-center justify-between gap-2 pl-3.5 text-xs">
                    <span
                      className={cn(
                        "font-mono font-medium tabular-nums",
                        isCritical
                          ? "text-[var(--signal-danger)]"
                          : "text-[var(--signal-warn)]",
                      )}
                    >
                      {incident.triggerValueLabel}
                    </span>
                    <span className="font-mono tabular-nums text-[var(--ink-muted)]">
                      #{incident.id}
                    </span>
                  </div>
                </button>
              );
            })}
          </div>

          {/* Selected Incident Detail Pane */}
          <div className="space-y-3.5 px-4 py-3.5">
            <div className="flex flex-wrap items-start justify-between gap-2">
              <div className="min-w-0 space-y-1">
                <div className="flex flex-wrap items-center gap-2">
                  <span
                    className={cn(
                      "inline-flex items-center gap-1.5 rounded-full px-2 py-0.5 text-xs font-medium",
                      selected.severity === "critical"
                        ? "bg-[var(--signal-danger-soft)] text-[var(--signal-danger)]"
                        : "bg-[var(--signal-warn-soft)] text-[var(--signal-warn)]",
                    )}
                  >
                    <StatusDot
                      tone={selected.severity === "critical" ? "error" : "degraded"}
                    />
                    {selected.severity === "critical" ? "Critical" : "Warning"}
                  </span>
                  <h3 className="text-[0.9375rem] font-semibold tracking-[-0.01em] text-[var(--ink-primary)]">
                    {selected.title}
                  </h3>
                  <span className="font-mono text-xs tabular-nums text-[var(--ink-muted)]">
                    #{selected.id} · {formatIncidentTime(selected.timestampMs)}
                  </span>
                </div>
                <p className="max-w-[65ch] text-[0.8125rem] leading-relaxed text-[var(--ink-secondary)]">
                  {selected.summary}
                </p>
              </div>

              {/* Per-Incident Export Actions */}
              <div className="flex shrink-0 flex-wrap items-center gap-1.5">
                <button
                  type="button"
                  disabled={busy}
                  onClick={() => onCopyReport(selected.id, "markdown")}
                  className="caliber-pressable inline-flex cursor-pointer items-center gap-1 rounded-md border border-[var(--border-default)] bg-[var(--surface)] px-2 py-1 text-xs font-medium text-[var(--ink-primary)] hover:border-[var(--border-strong)] hover:bg-[var(--surface-hover)] disabled:cursor-not-allowed disabled:opacity-50"
                >
                  <Copy aria-hidden="true" className="h-3 w-3" />
                  Copy Markdown
                </button>
                <button
                  type="button"
                  disabled={busy}
                  onClick={() => onSaveReport(selected.id, "markdown")}
                  className="caliber-pressable inline-flex cursor-pointer items-center gap-1 rounded-md border border-[var(--border-subtle)] bg-[var(--surface)] px-2 py-1 text-xs font-medium text-[var(--ink-secondary)] hover:border-[var(--border-default)] hover:bg-[var(--surface-hover)] hover:text-[var(--ink-primary)] disabled:cursor-not-allowed disabled:opacity-50"
                >
                  <Download aria-hidden="true" className="h-3 w-3" />
                  Save .md
                </button>
                <button
                  type="button"
                  disabled={busy}
                  onClick={() => onSaveReport(selected.id, "json")}
                  className="caliber-pressable inline-flex cursor-pointer items-center gap-1 rounded-md border border-[var(--border-subtle)] bg-[var(--surface)] px-2 py-1 text-xs font-medium text-[var(--ink-secondary)] hover:border-[var(--border-default)] hover:bg-[var(--surface-hover)] hover:text-[var(--ink-primary)] disabled:cursor-not-allowed disabled:opacity-50"
                >
                  <Download aria-hidden="true" className="h-3 w-3" />
                  Save .json
                </button>
              </div>
            </div>

            {/* Key Captured Telemetry Strip */}
            <dl className="grid grid-cols-2 gap-x-5 gap-y-2 border-t border-[var(--border-subtle)] pt-3 text-[0.8125rem] sm:grid-cols-4">
              <div className="space-y-0.5">
                <dt className="text-[var(--ink-muted)]">CPU</dt>
                <dd className="font-mono font-medium tabular-nums text-[var(--ink-primary)]">
                  {formatPercent(selected.metrics.cpuUsagePercent)}
                  {selected.metrics.cpuTemperatureC != null ? (
                    <span className="ml-1 text-[var(--ink-muted)]">
                      · {formatTemperature(selected.metrics.cpuTemperatureC)}
                    </span>
                  ) : null}
                </dd>
              </div>

              <div className="space-y-0.5">
                <dt className="text-[var(--ink-muted)]">Physical RAM</dt>
                <dd className="font-mono font-medium tabular-nums text-[var(--ink-primary)]">
                  {formatPercent(selected.metrics.ramUsagePercent)}
                  <span className="ml-1 text-[var(--ink-muted)]">
                    ({formatBytesGb(selected.metrics.ramUsedBytes)})
                  </span>
                </dd>
              </div>

              <div className="space-y-0.5">
                <dt className="text-[var(--ink-muted)]">Committed</dt>
                <dd className="font-mono font-medium tabular-nums text-[var(--ink-primary)]">
                  {selected.metrics.commitUsagePercent != null ? (
                    <>
                      {formatPercent(selected.metrics.commitUsagePercent)}
                      {selected.metrics.commitUsedBytes != null &&
                      selected.metrics.commitLimitBytes != null ? (
                        <span className="ml-1 text-[var(--ink-muted)]">
                          ({formatBytesGb(selected.metrics.commitUsedBytes)} /{" "}
                          {formatBytesGb(selected.metrics.commitLimitBytes)})
                        </span>
                      ) : null}
                    </>
                  ) : (
                    "—"
                  )}
                </dd>
              </div>

              <div className="space-y-0.5">
                <dt className="text-[var(--ink-muted)]">
                  {selected.metrics.fps != null ? "Frame Pacing" : "GPU"}
                </dt>
                <dd className="font-mono font-medium tabular-nums text-[var(--ink-primary)]">
                  {selected.metrics.fps != null ? (
                    <>
                      {formatFps(selected.metrics.fps)}
                      {selected.metrics.fps1PercentLow != null ? (
                        <span className="ml-1 text-[var(--ink-muted)]">
                          · 1% {formatFps(selected.metrics.fps1PercentLow)}
                        </span>
                      ) : null}
                    </>
                  ) : selected.metrics.gpuUsagePercent != null ? (
                    <>
                      {formatPercent(selected.metrics.gpuUsagePercent)}
                      {selected.metrics.gpuTemperatureC != null ? (
                        <span className="ml-1 text-[var(--ink-muted)]">
                          · {formatTemperature(selected.metrics.gpuTemperatureC)}
                        </span>
                      ) : null}
                    </>
                  ) : (
                    "—"
                  )}
                </dd>
              </div>
            </dl>

            {/* Frozen Top-3 Process Culprits */}
            <div className="grid grid-cols-1 gap-3 border-t border-[var(--border-subtle)] pt-3 sm:grid-cols-2">
              <CulpritChipGroup
                label="Top CPU Culprits"
                metric="cpu"
                entries={selected.topCpu}
                onInspectProcesses={onInspectProcesses}
              />
              <CulpritChipGroup
                label="Top Memory Culprits"
                metric="memory"
                entries={selected.topMemory}
                onInspectProcesses={onInspectProcesses}
              />
            </div>
          </div>
        </div>
      )}

      <ConfirmDialog
        open={confirmClearOpen}
        title="Clear Captured Incidents?"
        description={
          <>
            This removes all{" "}
            <strong className="font-mono tabular-nums text-[var(--ink-primary)]">
              {incidents.length}
            </strong>{" "}
            in-memory {incidents.length === 1 ? "incident" : "incidents"} from
            this session. Export the report first if you need to keep them.
          </>
        }
        confirmLabel="Clear Incidents"
        busyLabel="Clearing..."
        confirmTone="danger"
        busy={busy}
        onCancel={() => setConfirmClearOpen(false)}
        onConfirm={() => {
          setConfirmClearOpen(false);
          onClear();
        }}
      />
    </section>
  );
}
