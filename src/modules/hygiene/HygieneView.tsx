import type { ModuleStatus } from "@/shared/ipc";
import { ModuleStateView, type UiState } from "@/shared/ui/ModuleStateView";

export interface HygieneViewProps {
  status: ModuleStatus;
  onEnable: () => void;
}

function resolveState(status: ModuleStatus): UiState {
  if (!status.enabled || status.health.state === "disabled") return "empty";
  if (status.health.state === "error") return "error";
  if (status.health.state === "degraded") return "degraded";
  return "ready";
}

export function HygieneView({ status, onEnable }: HygieneViewProps) {
  const uiState = resolveState(status);
  return (
    <div className="space-y-4">
      <header className="border-b border-[var(--rule)] pb-3">
        <h1 className="text-lg font-semibold text-[var(--ink-primary)]">
          System Hygiene &amp; Startup
        </h1>
        <p className="text-sm text-[var(--ink-secondary)]">
          Dry-run dev &amp; system cache cleanup (Recycle Bin default) and
          reversible Windows startup entry control.
        </p>
      </header>
      <ModuleStateView
        state={uiState}
        title="Hygiene Module"
        disabled={!status.enabled}
        emptyTitle="Hygiene module is disabled"
        emptyDescription="Zero filesystem scanners or registry watchers are active. Enable Hygiene to inspect caches and startup entries."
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
        actionLabel={!status.enabled ? "Enable Hygiene" : undefined}
        onAction={!status.enabled ? onEnable : undefined}
      />
    </div>
  );
}
