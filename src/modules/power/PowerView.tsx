import type { ModuleStatus } from "@/shared/ipc";
import { ModuleStateView, type UiState } from "@/shared/ui/ModuleStateView";

export interface PowerViewProps {
  status: ModuleStatus;
  onEnable: () => void;
}

function resolveState(status: ModuleStatus): UiState {
  if (!status.enabled || status.health.state === "disabled") return "empty";
  if (status.health.state === "error") return "error";
  if (status.health.state === "degraded") return "degraded";
  return "ready";
}

export function PowerView({ status, onEnable }: PowerViewProps) {
  const uiState = resolveState(status);
  return (
    <div className="space-y-4">
      <header className="border-b border-[var(--rule)] pb-3">
        <h1 className="text-lg font-semibold text-[var(--ink-primary)]">
          Power &amp; Keep Awake
        </h1>
        <p className="text-sm text-[var(--ink-secondary)]">
          Timed or indefinite Keep Awake, Windows Power Plan switching, and
          Smart Idle automation.
        </p>
      </header>
      <ModuleStateView
        state={uiState}
        title="Power Module"
        disabled={!status.enabled}
        emptyTitle="Power module is disabled"
        emptyDescription="No execution-state locks or idle timers are active. Enable Power to access Keep Awake and Power Plan controls."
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
        actionLabel={!status.enabled ? "Enable Power" : undefined}
        onAction={!status.enabled ? onEnable : undefined}
      />
    </div>
  );
}
