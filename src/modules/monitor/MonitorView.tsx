import type { ModuleStatus } from "@/shared/ipc";
import { ModuleStateView, type UiState } from "@/shared/ui/ModuleStateView";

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

export function MonitorView({ status, onEnable }: MonitorViewProps) {
  const uiState = resolveState(status);
  return (
    <div className="space-y-4">
      <header className="border-b border-[var(--rule)] pb-3">
        <h1 className="text-lg font-semibold text-[var(--ink-primary)]">
          Hardware &amp; FPS Monitor
        </h1>
        <p className="text-sm text-[var(--ink-secondary)]">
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
