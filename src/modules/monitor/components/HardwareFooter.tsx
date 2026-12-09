import { Check, Copy, Settings } from "lucide-react";
import type { PrometheusStatus, SystemHardwareInfo } from "@/shared/ipc";
import { StatusDot } from "@/shared/ui/StatusDot";
import { formatUptime } from "../monitorFormatting";

export interface HardwareFooterProps {
  systemInfo: SystemHardwareInfo;
  uptimeSeconds: number | null;
  prometheus: PrometheusStatus;
  copiedUrl: boolean;
  onCopyUrl: (url: string) => void;
  onOpenSettings: () => void;
}

export function HardwareFooter({
  systemInfo,
  uptimeSeconds,
  prometheus,
  copiedUrl,
  onCopyUrl,
  onOpenSettings,
}: HardwareFooterProps) {
  const osLabel = [systemInfo.osName, systemInfo.osVersion]
    .filter((part) => part.trim().length > 0)
    .join(" ");
  const topology = `${systemInfo.cpuCores}c/${systemInfo.cpuThreads}t`;
  const effectiveUptime = formatUptime(
    uptimeSeconds ?? systemInfo.uptimeSeconds,
  );

  return (
    <section
      aria-labelledby="monitor-system-exporter-heading"
      className="divide-y divide-[var(--border-subtle)] rounded-xl border border-[var(--border-subtle)] bg-[var(--surface-raised)]"
    >
      <div className="flex flex-wrap items-center justify-between gap-2 px-4 py-3">
        <h2
          id="monitor-system-exporter-heading"
          className="text-[0.875rem] font-semibold tracking-[-0.01em] text-[var(--ink-primary)]"
        >
          System &amp; Exporter
        </h2>
        <p className="flex min-w-0 flex-wrap items-center gap-x-2 gap-y-0.5 text-xs text-[var(--ink-secondary)]">
          <span className="truncate font-medium text-[var(--ink-primary)]">
            {systemInfo.cpuName || "Unknown Processor"}
          </span>
          <span aria-hidden="true" className="text-[var(--ink-muted)]">
            ·
          </span>
          <span className="font-mono tabular-nums">{topology}</span>
          {osLabel ? (
            <>
              <span aria-hidden="true" className="text-[var(--ink-muted)]">
                ·
              </span>
              <span>{osLabel}</span>
            </>
          ) : null}
          {systemInfo.hostname ? (
            <>
              <span aria-hidden="true" className="text-[var(--ink-muted)]">
                ·
              </span>
              <span className="font-mono">{systemInfo.hostname}</span>
            </>
          ) : null}
          <span aria-hidden="true" className="text-[var(--ink-muted)]">
            ·
          </span>
          <span>
            Uptime{" "}
            <span
              aria-live="off"
              className="font-mono tabular-nums text-[var(--ink-primary)]"
            >
              {effectiveUptime}
            </span>
          </span>
        </p>
      </div>

      <div className="flex flex-wrap items-center justify-between gap-3 px-4 py-3">
        <div className="flex min-w-0 flex-wrap items-center gap-2.5 text-[0.8125rem]">
          <span className="font-medium text-[var(--ink-primary)]">
            Prometheus Exporter
          </span>

          {prometheus.state === "listening" ? (
            <span className="inline-flex items-center gap-1.5 rounded-md bg-[var(--well)] px-2 py-0.5 font-mono text-xs tabular-nums text-[var(--ink-secondary)]">
              <StatusDot tone="running" />
              127.0.0.1:{prometheus.port}/metrics
            </span>
          ) : prometheus.state === "error" ? (
            <span className="inline-flex items-center gap-1.5 text-xs text-[var(--signal-danger)]">
              <StatusDot tone="error" />
              <span>Error: {prometheus.message}</span>
            </span>
          ) : (
            <span className="inline-flex items-center gap-1.5 text-xs text-[var(--ink-muted)]">
              <StatusDot tone="disabled" />
              Disabled
            </span>
          )}
        </div>

        <div className="flex items-center gap-2">
          {prometheus.state === "listening" ? (
            <button
              type="button"
              onClick={() => onCopyUrl(prometheus.url)}
              className="caliber-pressable inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-[var(--border-default)] bg-[var(--surface)] px-2.5 py-1 text-xs font-medium text-[var(--ink-primary)] hover:border-[var(--border-strong)] hover:bg-[var(--surface-hover)]"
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
          ) : null}

          <button
            type="button"
            onClick={onOpenSettings}
            className="caliber-pressable inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-[var(--border-default)] bg-[var(--surface)] px-2.5 py-1 text-xs font-medium text-[var(--ink-primary)] hover:border-[var(--border-strong)] hover:bg-[var(--surface-hover)]"
          >
            <Settings aria-hidden="true" className="h-3.5 w-3.5" />
            Configure
          </button>
        </div>
      </div>
    </section>
  );
}
