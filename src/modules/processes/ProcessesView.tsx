import type { ModuleStatus } from "@/shared/ipc";
import { ModuleStateView, type UiState } from "@/shared/ui/ModuleStateView";

export interface ProcessesViewProps {
  status: ModuleStatus;
  onEnable: () => void;
}

function resolveState(status: ModuleStatus): UiState {
  if (!status.enabled || status.health.state === "disabled") return "empty";
  if (status.health.state === "error") return "error";
  if (status.health.state === "degraded") return "degraded";
  return "ready";
}

export function ProcessesView({ status, onEnable }: ProcessesViewProps) {
  const uiState = resolveState(status);
  return (
    <div className="space-y-4">
      <header className="border-b border-[var(--rule)] pb-3">
        <h1 className="text-lg font-semibold text-[var(--ink-primary)]">
          Processes &amp; Ports
        </h1>
        <p className="text-sm text-[var(--ink-secondary)]">
          Inspect active processes and TCP/UDP listening ports with guarded
          termination and AuditLog recording.
        </p>
      </header>
      <ModuleStateView
        state={uiState}
        title="Processes Module"
        disabled={!status.enabled}
        emptyTitle="Processes module is disabled"
        emptyDescription="No process or port polling is running. Enable Processes when you need live inspection."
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
        actionLabel={!status.enabled ? "Enable Processes" : undefined}
        onAction={!status.enabled ? onEnable : undefined}
      />
    </div>
  );
}
