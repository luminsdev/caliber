import type { ModuleStatus } from "@/shared/ipc";
import { ModuleStateView, type UiState } from "@/shared/ui/ModuleStateView";
import { StatusDot, type HealthTone } from "@/shared/ui/StatusDot";

export interface MonitorViewProps {
  status: ModuleStatus;
  onEnable: () => void;
}

function resolveState(status: ModuleStatus): UiState {
  if (!status.enabled || status.health.state === "disabled") return "empty";
  if (status.health.state === "error") return "error";
  if (status.health.state === "degraded") return "degraded";
  return "ready";
}

function resolveTone(status: ModuleStatus): { tone: HealthTone; label: string } {
  if (!status.enabled || status.health.state === "disabled") {
    return { tone: "disabled", label: "Disabled" };
  }
  if (status.health.state === "running") {
    return { tone: "running", label: "Running" };
  }
  if (status.health.state === "degraded") {
    return { tone: "degraded", label: "Degraded" };
  }
  return { tone: "error", label: "Error" };
}

export function MonitorView({ status, onEnable }: MonitorViewProps) {
  const uiState = resolveState(status);
  const badge = resolveTone(status);

  return (
    <div className="space-y-5">
      <header className="space-y-1.5 border-b border-[var(--border-subtle)] pb-4">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <h1
            tabIndex={-1}
            className="text-[1.125rem] font-semibold tracking-[-0.02em] text-[var(--ink-primary)] outline-none"
          >
            Hardware &amp; FPS Monitor
          </h1>
          <span className="inline-flex items-center gap-1.5 rounded-full border border-[var(--border-subtle)] bg-[var(--well)] px-2.5 py-0.5 text-[0.6875rem] font-medium text-[var(--ink-secondary)]">
            <StatusDot tone={badge.tone} />
            {badge.label}
          </span>
        </div>
        <p className="max-w-[65ch] text-[0.8125rem] text-[var(--ink-secondary)]">
          Live CPU/RAM/GPU telemetry, read-only HWiNFO64 sensors, lazy FPS
          sidecar, Mini Mode overlay, and local Prometheus exporter.
        </p>
      </header>
      <ModuleStateView
        state={uiState}
        title="Monitor Module"
        disabled={!status.enabled}
        emptyTitle="Monitor is disabled"
        emptyDescription="Zero background threads, timers, or shared-memory handles are active. Enable Monitor in Settings or below."
        degradedReason={
          status.health.state === "degraded" ? status.health.reason : undefined
        }
        error={
          status.health.state === "error"
            ? {
                code: status.health.code,
                category: "internal",
                message: status.health.message,
                detail: null,
                recoverable: true,
              }
            : null
        }
        actionLabel={!status.enabled ? "Enable Monitor" : undefined}
        onAction={!status.enabled ? onEnable : undefined}
      />
    </div>
  );
}
