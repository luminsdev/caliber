import { useRef, useState, type KeyboardEvent } from "react";
import { Check, Info, RefreshCw, RotateCcw, Zap } from "lucide-react";
import type { PowerPlan } from "@/shared/ipc";
import { cn } from "@/shared/ui/cn";

export interface PowerPlansSectionProps {
  plans: PowerPlan[];
  previousPlanGuid: string | null;
  previousPlanName: string | null;
  modernStandbyLimited: boolean;
  busyAction: string | null;
  onSwitchPlan: (guid: string) => void;
  onRefresh: () => void;
}

export function PowerPlansSection({
  plans,
  previousPlanGuid,
  previousPlanName,
  modernStandbyLimited,
  busyAction,
  onSwitchPlan,
  onRefresh,
}: PowerPlansSectionProps) {
  const isBusy = busyAction !== null;
  const isRefreshing = busyAction === "plans_refresh";
  const radioRefs = useRef<(HTMLButtonElement | null)[]>([]);

  const activeIndex = plans.findIndex((plan) => plan.isActive);
  const [focusedIndex, setFocusedIndex] = useState<number | null>(null);
  const focusableIndex =
    focusedIndex !== null && focusedIndex >= 0 && focusedIndex < plans.length
      ? focusedIndex
      : activeIndex >= 0
        ? activeIndex
        : 0;

  const activatePlan = (plan: PowerPlan) => {
    if (isBusy || plan.isActive) return;
    onSwitchPlan(plan.guid);
  };

  const handleRadioKeyDown = (
    event: KeyboardEvent<HTMLButtonElement>,
    index: number,
  ) => {
    if (plans.length === 0) return;

    let nextIndex: number | null = null;
    if (event.key === "ArrowDown" || event.key === "ArrowRight") {
      nextIndex = (index + 1) % plans.length;
    } else if (event.key === "ArrowUp" || event.key === "ArrowLeft") {
      nextIndex = (index - 1 + plans.length) % plans.length;
    } else if (event.key === "Home") {
      nextIndex = 0;
    } else if (event.key === "End") {
      nextIndex = plans.length - 1;
    }

    if (nextIndex === null) return;
    event.preventDefault();
    setFocusedIndex(nextIndex);
    radioRefs.current[nextIndex]?.focus();
  };

  return (
    <section className="space-y-2.5">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="space-y-0.5">
          <h2 className="text-[0.9375rem] font-semibold text-[var(--ink-primary)]">
            Windows Power Plans
          </h2>
          <p className="text-[0.8125rem] text-[var(--ink-muted)]">
            Switch your active Windows power profile with one-click undo.
          </p>
        </div>

        <div className="flex items-center gap-2">
          {previousPlanGuid && previousPlanName ? (
            <button
              type="button"
              disabled={isBusy}
              onClick={() => onSwitchPlan(previousPlanGuid)}
              className="caliber-pressable inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-[var(--border-default)] bg-[var(--surface)] px-2.5 py-1.5 text-[0.8125rem] font-medium text-[var(--ink-primary)] hover:border-[var(--border-strong)] hover:bg-[var(--surface-hover)] disabled:cursor-not-allowed disabled:opacity-50"
            >
              <RotateCcw aria-hidden="true" className="h-3.5 w-3.5" />
              Undo ({previousPlanName})
            </button>
          ) : null}

          <button
            type="button"
            disabled={isBusy}
            onClick={onRefresh}
            aria-label="Refresh Power Plans"
            className="caliber-pressable inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-[var(--border-default)] bg-[var(--surface)] px-2.5 py-1.5 text-[0.8125rem] font-medium text-[var(--ink-secondary)] hover:border-[var(--border-strong)] hover:bg-[var(--surface-hover)] hover:text-[var(--ink-primary)] disabled:cursor-not-allowed disabled:opacity-50"
          >
            <RefreshCw
              aria-hidden="true"
              className={isRefreshing ? "h-3.5 w-3.5 animate-spin" : "h-3.5 w-3.5"}
            />
            {isRefreshing ? "Refreshing..." : "Refresh"}
          </button>
        </div>
      </div>

      {modernStandbyLimited ? (
        <div
          role="status"
          className="flex items-start gap-2.5 rounded-xl border border-[color-mix(in_oklab,var(--signal-info)_30%,transparent)] bg-[var(--signal-info-soft)] px-3.5 py-2.5 text-[0.8125rem] text-[var(--ink-secondary)]"
        >
          <Info
            aria-hidden="true"
            className="mt-0.5 h-4 w-4 shrink-0 text-[var(--signal-info)]"
          />
          <p>
            Windows reports a single classic Power Plan on this machine (typical
            on Modern Standby / S0ix laptops). Keep Awake and Smart Idle
            continue to operate normally.
          </p>
        </div>
      ) : null}

      {plans.length === 0 ? (
        <div className="rounded-xl border border-dashed border-[var(--border-default)] bg-[var(--well)]/45 px-4 py-6 text-center text-[0.8125rem] text-[var(--ink-muted)]">
          No Windows Power Plans were returned by the system.
        </div>
      ) : (
        <div
          role="radiogroup"
          aria-label="Windows Power Plans"
          className="divide-y divide-[var(--border-subtle)] overflow-hidden rounded-xl border border-[var(--border-subtle)] bg-[var(--surface-raised)]"
        >
          {plans.map((plan, index) => {
            const switchingThis = busyAction === `plan:${plan.guid}`;
            return (
              <button
                key={plan.guid}
                ref={(el) => {
                  radioRefs.current[index] = el;
                }}
                type="button"
                role="radio"
                aria-checked={plan.isActive}
                aria-disabled={isBusy || undefined}
                tabIndex={index === focusableIndex ? 0 : -1}
                title={`Windows Power Plan GUID: ${plan.guid}`}
                onClick={() => activatePlan(plan)}
                onFocus={() => setFocusedIndex(index)}
                onKeyDown={(event) => handleRadioKeyDown(event, index)}
                className={cn(
                  "flex w-full items-center justify-between gap-3 px-4 py-2.5 text-left transition-colors duration-100 aria-disabled:cursor-not-allowed aria-disabled:opacity-60",
                  plan.isActive
                    ? "cursor-default bg-[var(--surface-hover)]/45"
                    : "cursor-pointer hover:bg-[var(--surface-hover)]/65",
                )}
              >
                <div className="flex min-w-0 items-center gap-3">
                  <span
                    aria-hidden="true"
                    className={cn(
                      "flex h-5 w-5 shrink-0 items-center justify-center rounded-full border",
                      plan.isActive
                        ? "border-[var(--accent-solid)] bg-[var(--accent-solid)] text-[var(--accent-on-solid)]"
                        : "border-[var(--border-strong)] bg-[var(--surface)] text-transparent",
                    )}
                  >
                    <Check className="h-3 w-3" strokeWidth={2.5} />
                  </span>

                  <div className="flex min-w-0 items-center gap-2">
                    <span className="truncate text-[0.875rem] font-medium text-[var(--ink-primary)]">
                      {plan.name}
                    </span>
                    {plan.kind === "custom" ? (
                      <span className="shrink-0 rounded-md border border-[var(--border-subtle)] bg-[var(--well)] px-1.5 py-0.5 text-xs text-[var(--ink-muted)]">
                        Custom
                      </span>
                    ) : null}
                  </div>
                </div>

                <span className="shrink-0 text-[0.8125rem] font-medium">
                  {plan.isActive ? (
                    <span className="inline-flex items-center gap-1 rounded-full border border-[color-mix(in_oklab,var(--signal-ok)_35%,transparent)] bg-[var(--signal-ok-soft)] px-2.5 py-0.5 text-xs text-[var(--signal-ok)]">
                      <Zap aria-hidden="true" className="h-3 w-3" />
                      Active
                    </span>
                  ) : switchingThis ? (
                    <span className="text-[var(--ink-muted)]">
                      Switching...
                    </span>
                  ) : (
                    <span className="text-[var(--accent)]">Switch</span>
                  )}
                </span>
              </button>
            );
          })}
        </div>
      )}
    </section>
  );
}
