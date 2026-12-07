import { X } from "lucide-react";
import type { ModuleStatus } from "@/shared/ipc";
import { ModuleStateView, type UiState } from "@/shared/ui/ModuleStateView";
import { StatusDot, type HealthTone } from "@/shared/ui/StatusDot";
import { KeepAwakeSection } from "./KeepAwakeSection";
import { PowerPlansSection } from "./PowerPlansSection";
import { SmartIdleSection } from "./SmartIdleSection";
import { usePowerState } from "./usePowerState";

export interface PowerViewProps {
  status: ModuleStatus;
  onEnable: () => void;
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

export function PowerView({ status, onEnable }: PowerViewProps) {
  const isModuleActive =
    status.enabled &&
    status.health.state !== "disabled" &&
    status.health.state !== "error";

  const power = usePowerState(isModuleActive);
  const badge = resolveTone(status);

  const uiState: UiState = (() => {
    if (!status.enabled || status.health.state === "disabled") return "empty";
    if (status.health.state === "error") return "error";
    if (power.loading && !power.snapshot) return "loading";
    if (power.loadError && !power.snapshot) return "error";
    if (status.health.state === "degraded" || power.snapshot?.plansError) {
      return "degraded";
    }
    return "ready";
  })();

  const degradedReason =
    status.health.state === "degraded"
      ? status.health.reason
      : power.snapshot?.plansError ?? undefined;

  const moduleError =
    status.health.state === "error"
      ? {
          code: status.health.code,
          category: "internal" as const,
          message: status.health.message,
          detail: null,
          recoverable: true,
        }
      : power.loadError;

  return (
    <div className="space-y-6">
      <header className="space-y-1.5 border-b border-[var(--border-subtle)] pb-4">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <h1
            tabIndex={-1}
            className="text-[1.125rem] font-semibold tracking-[-0.02em] text-[var(--ink-primary)] outline-none"
          >
            Power &amp; Keep Awake
          </h1>
          <span className="inline-flex items-center gap-1.5 rounded-full border border-[var(--border-subtle)] bg-[var(--well)] px-2.5 py-0.5 text-[0.6875rem] font-medium text-[var(--ink-secondary)]">
            <StatusDot tone={badge.tone} />
            {badge.label}
          </span>
        </div>
        <p className="max-w-[65ch] text-[0.8125rem] text-[var(--ink-secondary)]">
          Timed or indefinite Keep Awake, native Windows Power Plan switching,
          and Smart Idle automation.
        </p>
      </header>

      {power.actionError ? (
        <div
          role="alert"
          className="flex items-center justify-between gap-3 rounded-xl border border-[color-mix(in_oklab,var(--signal-danger)_32%,transparent)] bg-[var(--signal-danger-soft)] px-4 py-2.5 text-xs text-[var(--signal-danger)]"
        >
          <span className="min-w-0">
            {power.actionError.message}{" "}
            <code className="font-mono">({power.actionError.code})</code>
          </span>
          <button
            type="button"
            aria-label="Dismiss power error"
            onClick={power.clearActionError}
            className="cursor-pointer rounded p-1 text-[var(--signal-danger)] hover:bg-[var(--surface)]/50"
          >
            <X aria-hidden="true" className="h-3.5 w-3.5" />
          </button>
        </div>
      ) : null}

      <ModuleStateView
        state={uiState}
        title="Power Module"
        disabled={!status.enabled}
        loadingLabel="Reading Windows Power Plans and power state..."
        emptyTitle="Power module is disabled"
        emptyDescription="Keep Awake and Smart Idle are inactive. Enable Power to manage sleep locks, Power Plans, and Smart Idle."
        degradedReason={degradedReason}
        error={moduleError}
        actionLabel={
          !status.enabled
            ? "Enable Power"
            : uiState === "error"
              ? "Retry"
              : undefined
        }
        onAction={
          !status.enabled
            ? onEnable
            : uiState === "error"
              ? () => void power.refresh()
              : undefined
        }
      >
        {power.snapshot ? (
          <div className="space-y-7">
            <KeepAwakeSection
              keepAwake={power.snapshot.keepAwake}
              remainingClock={power.remainingClock}
              busy={power.busyAction === "keep_awake"}
              onStart={(mins, display) =>
                void power.startKeepAwake(mins, display)
              }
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
              onUpdateConfig={(cfg) => void power.updateSmartIdle(cfg)}
              onCancelCountdown={() => void power.cancelSmartIdleCountdown()}
              onDryRun={() => void power.runSmartIdleDryRun()}
            />
          </div>
        ) : null}
      </ModuleStateView>
    </div>
  );
}
