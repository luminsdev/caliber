import { memo, useId, type CSSProperties } from "react";
import { Check, ChevronDown, Copy, Settings } from "lucide-react";
import type {
  PrometheusStatus,
  SensorStatus,
  SystemHardwareInfo,
} from "@/shared/ipc";
import { StatusDot } from "@/shared/ui/StatusDot";
import { formatBytesGb } from "../monitorFormatting";

export interface HardwareStatusBarProps {
  systemInfo: SystemHardwareInfo;
  formattedUptime: string;
  sensorStatus: SensorStatus;
  prometheus: PrometheusStatus;
  copiedUrl: boolean;
  onCopyUrl: (url: string) => void;
  onOpenSettings: () => void;
}

function toAnchorIdent(reactId: string): string {
  return `--caliber-specs-${reactId.replace(/[^a-zA-Z0-9_-]/g, "")}`;
}

function formatSensorSummary(sensorStatus: SensorStatus): string {
  if (sensorStatus.state === "disabled") return "Disabled";
  if (sensorStatus.state === "running") {
    return sensorStatus.provider === "hwinfo"
      ? "HWiNFO64 Active"
      : sensorStatus.provider === "acpi_thermal_zone"
        ? "ACPI Thermal Fallback"
        : "Active";
  }
  if (sensorStatus.state === "degraded") return "HWiNFO64 Offline";
  return "Error";
}

function sensorStatusEqual(a: SensorStatus, b: SensorStatus): boolean {
  if (a === b) return true;
  if (a.state !== b.state) return false;
  if (a.state === "running" && b.state === "running") {
    return a.provider === b.provider && a.detail === b.detail;
  }
  if (a.state === "degraded" && b.state === "degraded") {
    return a.reason === b.reason;
  }
  if (a.state === "error" && b.state === "error") {
    return a.message === b.message;
  }
  return true;
}

function prometheusStatusEqual(
  a: PrometheusStatus,
  b: PrometheusStatus,
): boolean {
  if (a === b) return true;
  if (a.state !== b.state) return false;
  if (a.state === "listening" && b.state === "listening") {
    return a.url === b.url && a.port === b.port;
  }
  if (a.state === "error" && b.state === "error") {
    return a.message === b.message && a.port === b.port;
  }
  return true;
}

function systemInfoEqual(a: SystemHardwareInfo, b: SystemHardwareInfo): boolean {
  return (
    a === b ||
    (a.cpuName === b.cpuName &&
      a.cpuCores === b.cpuCores &&
      a.cpuThreads === b.cpuThreads &&
      a.ramTotalBytes === b.ramTotalBytes &&
      a.gpuName === b.gpuName &&
      a.gpuVramTotalBytes === b.gpuVramTotalBytes &&
      a.osName === b.osName &&
      a.osVersion === b.osVersion &&
      a.hostname === b.hostname)
  );
}

function HardwareStatusBarImpl({
  systemInfo,
  formattedUptime,
  sensorStatus,
  prometheus,
  copiedUrl,
  onCopyUrl,
  onOpenSettings,
}: HardwareStatusBarProps) {
  const specsPopoverId = useId();
  const specsAnchorName = toAnchorIdent(specsPopoverId);

  const osLabel = [systemInfo.osName, systemInfo.osVersion]
    .filter((part) => part.trim().length > 0)
    .join(" ");
  const topology = `${systemInfo.cpuCores}c/${systemInfo.cpuThreads}t`;
  const effectiveUptime = formattedUptime;

  return (
    <footer
      aria-label="System hardware and metrics exporter status"
      className="flex flex-wrap items-center justify-between gap-x-4 gap-y-2 rounded-xl border border-[var(--border-subtle)] bg-[var(--surface-raised)] px-3.5 py-2 text-[0.8125rem]"
    >
      {/* Left: Compact Hardware Identity + Anchored Specs Popover */}
      <div className="flex min-w-0 flex-wrap items-center gap-x-2 gap-y-1 text-[var(--ink-secondary)]">
        <span className="truncate font-medium text-[var(--ink-primary)]">
          {systemInfo.cpuName || "Unknown Processor"}
        </span>
        <span aria-hidden="true" className="text-[var(--ink-muted)]">
          ·
        </span>
        <span className="font-mono tabular-nums">{topology}</span>
        <span aria-hidden="true" className="text-[var(--ink-muted)]">
          ·
        </span>
        <span>
          Up{" "}
          <span
            aria-live="off"
            className="font-mono tabular-nums text-[var(--ink-primary)]"
          >
            {effectiveUptime}
          </span>
        </span>

        <button
          type="button"
          popoverTarget={specsPopoverId}
          aria-label="System hardware specifications"
          style={{ anchorName: specsAnchorName } as CSSProperties}
          className="caliber-pressable inline-flex cursor-pointer items-center gap-1 rounded-md bg-[var(--well)] px-2 py-0.5 text-xs font-medium text-[var(--ink-secondary)] hover:bg-[var(--surface-hover)] hover:text-[var(--ink-primary)]"
        >
          Specs
          <ChevronDown aria-hidden="true" className="h-3 w-3" />
        </button>

        <div
          id={specsPopoverId}
          popover="auto"
          style={{ positionAnchor: specsAnchorName } as CSSProperties}
          className="caliber-popover caliber-anchored-popover w-80 text-[0.8125rem]"
        >
          <p className="font-semibold text-[var(--ink-primary)]">
            System Specifications
          </p>
          <dl className="mt-2 divide-y divide-[var(--border-subtle)]">
            <div className="flex items-center justify-between gap-3 py-1.5">
              <dt className="text-[var(--ink-muted)]">Processor</dt>
              <dd className="truncate text-right font-medium text-[var(--ink-primary)]">
                {systemInfo.cpuName || "Unknown"}
              </dd>
            </div>
            <div className="flex items-center justify-between gap-3 py-1.5">
              <dt className="text-[var(--ink-muted)]">Memory</dt>
              <dd className="font-mono tabular-nums text-[var(--ink-primary)]">
                {formatBytesGb(systemInfo.ramTotalBytes)}
              </dd>
            </div>
            {systemInfo.gpuName ? (
              <div className="flex items-center justify-between gap-3 py-1.5">
                <dt className="text-[var(--ink-muted)]">Graphics</dt>
                <dd className="truncate text-right text-[var(--ink-primary)]">
                  {systemInfo.gpuName}
                  {systemInfo.gpuVramTotalBytes != null
                    ? ` (${formatBytesGb(systemInfo.gpuVramTotalBytes)})`
                    : ""}
                </dd>
              </div>
            ) : null}
            {osLabel ? (
              <div className="flex items-center justify-between gap-3 py-1.5">
                <dt className="text-[var(--ink-muted)]">OS</dt>
                <dd className="text-right text-[var(--ink-primary)]">
                  {osLabel}
                </dd>
              </div>
            ) : null}
            {systemInfo.hostname ? (
              <div className="flex items-center justify-between gap-3 py-1.5">
                <dt className="text-[var(--ink-muted)]">Hostname</dt>
                <dd className="font-mono text-[var(--ink-primary)]">
                  {systemInfo.hostname}
                </dd>
              </div>
            ) : null}
            <div className="flex items-center justify-between gap-3 pt-1.5">
              <dt className="text-[var(--ink-muted)]">Sensors</dt>
              <dd className="text-right text-[var(--ink-secondary)]">
                {formatSensorSummary(sensorStatus)}
              </dd>
            </div>
          </dl>
        </div>
      </div>

      {/* Right: Prometheus Exporter Inline Status & Settings */}
      <div className="flex flex-wrap items-center gap-2">
        {prometheus.state === "listening" ? (
          <>
            <span className="inline-flex items-center gap-1.5 rounded-md bg-[var(--well)] px-2 py-0.5 font-mono text-[0.8125rem] tabular-nums text-[var(--ink-secondary)]">
              <StatusDot tone="running" />
              127.0.0.1:{prometheus.port}/metrics
            </span>
            <button
              type="button"
              onClick={() => onCopyUrl(prometheus.url)}
              className="caliber-pressable inline-flex cursor-pointer items-center gap-1 rounded-md px-2 py-0.5 font-medium text-[var(--ink-secondary)] hover:bg-[var(--surface-hover)] hover:text-[var(--ink-primary)]"
            >
              {copiedUrl ? (
                <Check
                  aria-hidden="true"
                  className="h-3.5 w-3.5 text-[var(--signal-ok)]"
                />
              ) : (
                <Copy aria-hidden="true" className="h-3.5 w-3.5" />
              )}
              {copiedUrl ? "Copied" : "Copy URL"}
            </button>
          </>
        ) : prometheus.state === "error" ? (
          <span className="inline-flex items-center gap-1.5 text-[var(--signal-danger)]">
            <StatusDot tone="error" />
            <span>Metrics error: {prometheus.message}</span>
          </span>
        ) : (
          <span className="inline-flex items-center gap-1.5 text-[var(--ink-muted)]">
            <StatusDot tone="disabled" />
            Metrics Off
          </span>
        )}

        <button
          type="button"
          onClick={onOpenSettings}
          className="caliber-pressable inline-flex cursor-pointer items-center gap-1 rounded-md px-2 py-0.5 font-medium text-[var(--ink-secondary)] hover:bg-[var(--surface-hover)] hover:text-[var(--ink-primary)]"
        >
          <Settings aria-hidden="true" className="h-3.5 w-3.5" />
          Configure
        </button>
      </div>
    </footer>
  );
}

export const HardwareStatusBar = memo(
  HardwareStatusBarImpl,
  (prev, next) =>
    prev.formattedUptime === next.formattedUptime &&
    prev.copiedUrl === next.copiedUrl &&
    prev.onCopyUrl === next.onCopyUrl &&
    prev.onOpenSettings === next.onOpenSettings &&
    systemInfoEqual(prev.systemInfo, next.systemInfo) &&
    sensorStatusEqual(prev.sensorStatus, next.sensorStatus) &&
    prometheusStatusEqual(prev.prometheus, next.prometheus),
);
