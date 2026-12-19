import type { ModuleStatus } from "@/shared/ipc";
import { ErrorBanner } from "@/shared/ui/ErrorBanner";
import { ModuleHeader } from "@/shared/ui/ModuleHeader";
import { ModuleStateView } from "@/shared/ui/ModuleStateView";
import {
  isModuleStatusActive,
  resolveModuleStateAction,
  resolveModuleUiState,
} from "@/shared/ui/moduleState";
import { ToastNotice } from "@/shared/ui/ToastNotice";
import { BatterySection } from "./BatterySection";
import { KeepAwakeSection } from "./KeepAwakeSection";
import { PowerPlansSection } from "./PowerPlansSection";
import { SmartIdleSection } from "./SmartIdleSection";
import { usePowerState } from "./usePowerState";

export interface PowerViewProps {
  status: ModuleStatus;
  onEnable: () => void;
}

export function PowerView({ status, onEnable }: PowerViewProps) {
  const isModuleActive = isModuleStatusActive(status);
  const power = usePowerState(isModuleActive);

  const resolvedUi = resolveModuleUiState(status, {
    loading: power.loading,
    hasData: power.snapshot !== null,
    loadError: power.loadError,
    degradedReason: power.snapshot?.plansError ?? undefined,
  });

  const stateAction = resolveModuleStateAction(status, resolvedUi, {
    enableLabel: "Enable Power",
    onEnable,
    onRetry: () => void power.refresh(),
  });

  return (
    <div className="space-y-6">
      <ModuleHeader
        title="Power & Keep Awake"
        description="Timed or indefinite Keep Awake, native Windows Power Plan switching, laptop battery telemetry, and Smart Idle automation."
        status={status}
      />

      <ErrorBanner
        error={power.actionError}
        onDismiss={power.clearActionError}
        dismissLabel="Dismiss power error"
      />

      <ModuleStateView
        state={resolvedUi.state}
        title="Power Module"
        disabled={resolvedUi.isDisabled}
        loadingLabel="Reading Windows Power Plans and power state..."
        emptyTitle="Power module is disabled"
        emptyDescription="Keep Awake and Smart Idle are inactive. Enable Power to manage sleep locks, Power Plans, and Smart Idle."
        degradedReason={resolvedUi.degradedReason}
        error={resolvedUi.error}
        actionLabel={stateAction.actionLabel}
        onAction={stateAction.onAction}
      >
        {power.snapshot ? (
          <div className="space-y-7">
            <BatterySection battery={power.snapshot.battery} />

            <KeepAwakeSection
              keepAwake={power.snapshot.keepAwake}
              sleepLock={power.snapshot.sleepLock}
              remainingClock={power.remainingClock}
              busy={power.busyAction === "keep_awake"}
              onStart={(mins, display) =>
                void power.startKeepAwake(mins, display)
              }
              onSetDisplay={(display) => void power.setKeepAwakeDisplay(display)}
              onStop={() => void power.stopKeepAwake()}
            />

            <PowerPlansSection
              plans={power.snapshot.plans}
              previousPlanGuid={power.snapshot.previousPlanGuid}
              previousPlanName={power.snapshot.previousPlanName}
              modernStandbyLimited={power.snapshot.modernStandbyLimited}
              busyAction={power.busyAction}
              onSwitchPlan={(guid) => void power.switchPowerPlan(guid)}
              onRefresh={() => void power.refresh()}
            />

            <SmartIdleSection
              smartIdle={power.snapshot.smartIdle}
              keepAwakeActive={power.snapshot.keepAwake.active}
              dryRunResult={power.dryRunResult}
              busyAction={power.busyAction}
              onUpdateConfig={(cfg) => power.updateSmartIdle(cfg)}
              onCancelCountdown={() => void power.cancelSmartIdleCountdown()}
              onDryRun={() => void power.runSmartIdleDryRun()}
            />
          </div>
        ) : null}
      </ModuleStateView>

      <ToastNotice
        message={power.actionNotice}
        noticeKey={power.noticeKey}
        actionLabel={power.canUndoNotice ? "Undo" : undefined}
        actionBusy={power.undoingNotice}
        onAction={
          power.canUndoNotice ? () => void power.triggerUndoNotice() : undefined
        }
        onDismiss={power.clearActionNotice}
      />
    </div>
  );
}
