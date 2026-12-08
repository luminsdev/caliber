import type { ModuleStatus } from "@/shared/ipc";
import { ModuleHeader } from "@/shared/ui/ModuleHeader";
import { ModuleStateView } from "@/shared/ui/ModuleStateView";
import {
  resolveModuleStateAction,
  resolveModuleUiState,
} from "@/shared/ui/moduleState";

export interface MonitorViewProps {
  status: ModuleStatus;
  onEnable: () => void;
}

export function MonitorView({ status, onEnable }: MonitorViewProps) {
  const resolvedUi = resolveModuleUiState(status);
  const stateAction = resolveModuleStateAction(status, resolvedUi, {
    enableLabel: "Enable Monitor",
    onEnable,
  });

  return (
    <div className="space-y-5">
      <ModuleHeader
        title="Hardware & FPS Monitor"
        description="Live CPU/RAM/GPU telemetry, read-only HWiNFO64 sensors, lazy FPS sidecar, Mini Mode overlay, and local Prometheus exporter."
        status={status}
      />
      <ModuleStateView
        state={resolvedUi.state}
        title="Monitor Module"
        disabled={resolvedUi.isDisabled}
        emptyTitle="Monitor is disabled"
        emptyDescription="Zero background threads, timers, or shared-memory handles are active. Enable Monitor in Settings or below."
        degradedReason={resolvedUi.degradedReason}
        error={resolvedUi.error}
        actionLabel={stateAction.actionLabel}
        onAction={stateAction.onAction}
      />
    </div>
  );
}
