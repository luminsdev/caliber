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

function PowerSkeleton() {
  return (
    <section
      aria-busy="true"
      aria-label="Loading power settings"
      className="space-y-7"
    >
      <p className="sr-only">
        Reading Windows Power Plans and power state...
      </p>

      {/* Keep Awake skeleton */}
      <div className="space-y-2.5">
        <div className="caliber-skeleton h-5 w-32 rounded" />
        <div className="divide-y divide-[var(--border-subtle)] overflow-hidden rounded-xl border border-[var(--border-subtle)] bg-[var(--surface-raised)]">
          <div className="flex items-center justify-between gap-3 px-4 py-3.5">
            <div className="space-y-1.5">
              <div className="caliber-skeleton h-4 w-36 rounded" />
              <div className="caliber-skeleton h-3.5 w-64 rounded" />
            </div>
            <div className="caliber-skeleton h-[1.375rem] w-10 rounded-full" />
          </div>
          <div className="flex flex-wrap items-center justify-between gap-3 px-4 py-3">
            <div className="caliber-skeleton h-4 w-24 rounded" />
            <div className="caliber-skeleton h-8 w-64 rounded-lg" />
          </div>
          <div className="flex items-center justify-between gap-3 px-4 py-3">
            <div className="caliber-skeleton h-4 w-48 rounded" />
            <div className="caliber-skeleton h-5 w-24 rounded-full" />
          </div>
        </div>
      </div>

      {/* Windows Power Plans skeleton */}
      <div className="space-y-2.5">
        <div className="flex items-center justify-between gap-2">
          <div className="space-y-1.5">
            <div className="caliber-skeleton h-5 w-44 rounded" />
            <div className="caliber-skeleton h-3.5 w-72 rounded" />
          </div>
          <div className="caliber-skeleton h-8 w-24 rounded-lg" />
        </div>
        <div className="divide-y divide-[var(--border-subtle)] overflow-hidden rounded-xl border border-[var(--border-subtle)] bg-[var(--surface-raised)]">
          {[0, 1, 2].map((idx) => (
            <div
              key={idx}
              className="flex items-center justify-between gap-3 px-4 py-2.5"
            >
              <div className="flex items-center gap-3">
                <div className="caliber-skeleton h-5 w-5 rounded-full" />
                <div className="caliber-skeleton h-4 w-36 rounded" />
              </div>
              <div className="caliber-skeleton h-5 w-16 rounded-full" />
            </div>
          ))}
        </div>
      </div>

      {/* Smart Idle skeleton */}
      <div className="space-y-2.5">
        <div className="caliber-skeleton h-5 w-28 rounded" />
        <div className="divide-y divide-[var(--border-subtle)] overflow-hidden rounded-xl border border-[var(--border-subtle)] bg-[var(--surface-raised)]">
          <div className="flex items-center justify-between gap-3 px-4 py-3.5">
            <div className="space-y-1.5">
              <div className="caliber-skeleton h-4 w-40 rounded" />
              <div className="caliber-skeleton h-3.5 w-60 rounded" />
            </div>
            <div className="caliber-skeleton h-[1.375rem] w-10 rounded-full" />
          </div>
          <div className="grid gap-3 px-4 py-3.5 @md:grid-cols-3">
            {[0, 1, 2].map((idx) => (
              <div key={idx} className="space-y-1.5">
                <div className="caliber-skeleton h-3.5 w-24 rounded" />
                <div className="caliber-skeleton h-8 w-full rounded-lg" />
              </div>
            ))}
          </div>
          <div className="flex items-center justify-between gap-3 px-4 py-3">
            <div className="caliber-skeleton h-8 w-32 rounded-lg" />
            <div className="caliber-skeleton h-8 w-24 rounded-lg" />
          </div>
        </div>
      </div>
    </section>
  );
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

      {resolvedUi.state === "loading" ? (
        <PowerSkeleton />
      ) : (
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
      )}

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
