import { useEffect, useRef, useState } from "react";
import { AlertTriangle, FlaskConical, Moon, PauseCircle } from "lucide-react";
import type {
  SmartIdleAction,
  SmartIdleConfig,
  SmartIdleDryRunResult,
  SmartIdleStatus,
} from "@/shared/ipc";
import {
  SegmentedControl,
  type SegmentedOption,
} from "@/shared/ui/SegmentedControl";
import { Switch } from "@/shared/ui/Switch";

const ACTION_OPTIONS: readonly SegmentedOption<SmartIdleAction>[] = [
  { value: "display_off", label: "Turn Off Display" },
  { value: "sleep", label: "Sleep PC" },
];

export interface SmartIdleSectionProps {
  smartIdle: SmartIdleStatus;
  keepAwakeActive: boolean;
  dryRunResult: SmartIdleDryRunResult | null;
  busyAction: string | null;
  onUpdateConfig: (config: SmartIdleConfig) => void;
  onCancelCountdown: () => void;
  onDryRun: () => void;
}

export function SmartIdleSection({
  smartIdle,
  keepAwakeActive,
  dryRunResult,
  busyAction,
  onUpdateConfig,
  onCancelCountdown,
  onDryRun,
}: SmartIdleSectionProps) {
  const [draftOverrides, setDraftOverrides] =
    useState<Partial<SmartIdleConfig> | null>(null);
  const [pendingSleepConfig, setPendingSleepConfig] =
    useState<SmartIdleConfig | null>(null);
  const dialogRef = useRef<HTMLDialogElement | null>(null);

  const draft: SmartIdleConfig = draftOverrides
    ? { ...smartIdle.config, ...draftOverrides }
    : smartIdle.config;

  useEffect(() => {
    const dialog = dialogRef.current;
    if (!dialog) return;
    if (pendingSleepConfig && !dialog.open) {
      if (typeof dialog.showModal === "function") {
        dialog.showModal();
      } else {
        dialog.setAttribute("open", "");
      }
    } else if (!pendingSleepConfig && dialog.open) {
      if (typeof dialog.close === "function") {
        dialog.close();
      } else {
        dialog.removeAttribute("open");
      }
    }
  }, [pendingSleepConfig]);

  const busy = busyAction !== null;
  const isDirty =
    draft.idleMinutes !== smartIdle.config.idleMinutes ||
    draft.maxCpuPercent !== smartIdle.config.maxCpuPercent ||
    draft.maxNetKbps !== smartIdle.config.maxNetKbps ||
    draft.action !== smartIdle.config.action;

  const commitConfig = (next: SmartIdleConfig) => {
    // Require explicit user confirmation when enabling Sleep action.
    const enablingSleep =
      next.enabled &&
      next.action === "sleep" &&
      !(smartIdle.config.enabled && smartIdle.config.action === "sleep");

    if (enablingSleep) {
      setPendingSleepConfig(next);
      return;
    }
    onUpdateConfig(next);
  };

  const handleToggleEnabled = (enabled: boolean) => {
    const next = { ...draft, enabled };
    setDraftOverrides(null);
    commitConfig(next);
  };

  const handleActionChange = (action: SmartIdleAction) => {
    const next = { ...draft, action };
    setDraftOverrides(null);
    if (next.enabled) {
      commitConfig(next);
    } else {
      onUpdateConfig(next);
    }
  };

  const handleSaveThresholds = (event: React.FormEvent) => {
    event.preventDefault();
    setDraftOverrides(null);
    commitConfig(draft);
  };

  const phaseLabel = (() => {
    if (smartIdle.phase.state === "disabled") return "Disabled · Zero Cost";
    if (smartIdle.phase.state === "paused_by_keep_awake" || keepAwakeActive) {
      return "Paused · Keep Awake active";
    }
    if (smartIdle.phase.state === "counting_down") {
      return `Triggering in ${smartIdle.phase.secondsRemaining}s`;
    }
    if (smartIdle.phase.state === "triggered") {
      return "Action triggered · Waiting for input";
    }
    return "Monitoring (5s interval)";
  })();

  return (
    <section className="space-y-2.5">
      <div className="flex flex-wrap items-baseline justify-between gap-2">
        <h2 className="text-[0.875rem] font-semibold text-[var(--ink-primary)]">
          Smart Idle
        </h2>
        <p className="text-xs text-[var(--ink-muted)]">
          Triggers only after sustained low user input, CPU, and network
          activity.
        </p>
      </div>

      {smartIdle.phase.state === "counting_down" ? (
        <div
          role="alert"
          className="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-[color-mix(in_oklab,var(--signal-warn)_40%,transparent)] bg-[var(--signal-warn-soft)] px-4 py-3 text-xs"
        >
          <div className="flex items-center gap-2.5">
            <AlertTriangle
              aria-hidden="true"
              className="h-4 w-4 shrink-0 text-[var(--signal-warn)]"
            />
            <span className="font-medium text-[var(--ink-primary)] tabular-nums">
              Smart Idle will{" "}
              {smartIdle.config.action === "sleep"
                ? "put this PC to sleep"
                : "turn off the display"}{" "}
              in {smartIdle.phase.secondsRemaining}s.
            </span>
          </div>
          <button
            type="button"
            onClick={onCancelCountdown}
            className="caliber-pressable cursor-pointer rounded-lg border border-[var(--border-default)] bg-[var(--surface)] px-3 py-1.5 text-xs font-medium text-[var(--ink-primary)] hover:bg-[var(--surface-hover)]"
          >
            Cancel
          </button>
        </div>
      ) : null}

      <div className="divide-y divide-[var(--border-subtle)] overflow-hidden rounded-xl border border-[var(--border-subtle)] bg-[var(--surface-raised)]">
        {/* Enable Row */}
        <div className="flex flex-wrap items-center justify-between gap-3 px-4 py-3.5">
          <div className="flex min-w-0 items-center gap-3">
            <div className="flex h-8 w-8 shrink-0 items-center justify-center rounded-lg border border-[var(--border-subtle)] bg-[var(--surface)] text-[var(--ink-secondary)]">
              <Moon aria-hidden="true" className="h-4 w-4" />
            </div>
            <div className="min-w-0 space-y-0.5">
              <div className="flex flex-wrap items-center gap-2">
                <p className="text-[0.8125rem] font-medium text-[var(--ink-primary)]">
                  Automatic Smart Idle
                </p>
                <span className="inline-flex items-center gap-1 rounded-full border border-[var(--border-subtle)] bg-[var(--well)] px-2 py-0.5 text-[0.6875rem] tabular-nums text-[var(--ink-secondary)]">
                  {keepAwakeActive && smartIdle.config.enabled ? (
                    <PauseCircle
                      aria-hidden="true"
                      className="h-3 w-3 text-[var(--signal-warn)]"
                    />
                  ) : null}
                  {phaseLabel}
                </span>
              </div>
              <p className="text-xs text-[var(--ink-muted)]">
                Disabled by default. Includes a 30-second cancelable grace
                period before acting.
              </p>
            </div>
          </div>

          <Switch
            checked={smartIdle.config.enabled}
            busy={busyAction === "smart_idle"}
            ariaLabel="Toggle Smart Idle"
            onChange={handleToggleEnabled}
          />
        </div>

        {/* Action Picker */}
        <div className="flex flex-wrap items-center justify-between gap-3 px-4 py-3">
          <div className="space-y-0.5">
            <p className="text-[0.8125rem] font-medium text-[var(--ink-primary)]">
              Idle Action
            </p>
            <p className="text-xs text-[var(--ink-muted)]">
              Choose whether to blank monitors or suspend the system once
              thresholds hold.
            </p>
          </div>
          <SegmentedControl
            options={ACTION_OPTIONS}
            value={draft.action}
            disabled={busy}
            ariaLabel="Smart Idle action"
            onChange={handleActionChange}
          />
        </div>

        {/* Threshold Form */}
        <form
          onSubmit={handleSaveThresholds}
          className="space-y-3 px-4 py-3.5"
        >
          <div className="grid grid-cols-1 gap-3 @xl:grid-cols-3">
            <label className="space-y-1 text-xs">
              <span className="block font-medium text-[var(--ink-secondary)]">
                Idle minutes (1–240)
              </span>
              <input
                type="number"
                min={1}
                max={240}
                value={draft.idleMinutes}
                onChange={(e) =>
                  setDraftOverrides((prev) => ({
                    ...prev,
                    idleMinutes: Math.max(1, Number(e.target.value) || 1),
                  }))
                }
                className="w-full rounded-lg border border-[var(--border-default)] bg-[var(--surface)] px-2.5 py-1.5 font-mono text-xs tabular-nums text-[var(--ink-primary)] outline-none focus:border-[var(--accent)]"
              />
            </label>

            <label className="space-y-1 text-xs">
              <span className="block font-medium text-[var(--ink-secondary)]">
                Max CPU % (1–90)
              </span>
              <input
                type="number"
                min={1}
                max={90}
                value={draft.maxCpuPercent}
                onChange={(e) =>
                  setDraftOverrides((prev) => ({
                    ...prev,
                    maxCpuPercent: Math.max(1, Number(e.target.value) || 1),
                  }))
                }
                className="w-full rounded-lg border border-[var(--border-default)] bg-[var(--surface)] px-2.5 py-1.5 font-mono text-xs tabular-nums text-[var(--ink-primary)] outline-none focus:border-[var(--accent)]"
              />
            </label>

            <label className="space-y-1 text-xs">
              <span className="block font-medium text-[var(--ink-secondary)]">
                Max Network KB/s
              </span>
              <input
                type="number"
                min={0}
                max={100000}
                value={draft.maxNetKbps}
                onChange={(e) =>
                  setDraftOverrides((prev) => ({
                    ...prev,
                    maxNetKbps: Math.max(0, Number(e.target.value) || 0),
                  }))
                }
                className="w-full rounded-lg border border-[var(--border-default)] bg-[var(--surface)] px-2.5 py-1.5 font-mono text-xs tabular-nums text-[var(--ink-primary)] outline-none focus:border-[var(--accent)]"
              />
            </label>
          </div>

          <div className="flex flex-wrap items-center justify-between gap-2 pt-1">
            <button
              type="button"
              disabled={busy}
              onClick={onDryRun}
              className="caliber-pressable inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-[var(--border-default)] bg-[var(--surface)] px-3 py-1.5 text-xs font-medium text-[var(--ink-primary)] hover:border-[var(--border-strong)] hover:bg-[var(--surface-hover)] disabled:cursor-not-allowed disabled:opacity-50"
            >
              <FlaskConical aria-hidden="true" className="h-3.5 w-3.5" />
              {busyAction === "smart_idle_dry_run"
                ? "Evaluating..."
                : "Test (Dry Run)"}
            </button>

            <button
              type="submit"
              disabled={busy || !isDirty}
              className="caliber-pressable cursor-pointer rounded-lg bg-[var(--accent-solid)] px-3.5 py-1.5 text-xs font-medium text-white hover:brightness-110 disabled:cursor-not-allowed disabled:opacity-45"
            >
              Save Thresholds
            </button>
          </div>
        </form>

        {/* Dry-Run Preview Output */}
        {dryRunResult ? (
          <div className="bg-[var(--well)]/60 px-4 py-3 text-xs">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <span className="font-medium text-[var(--ink-primary)]">
                Dry-Run Evaluation
              </span>
              <span className="font-mono text-[0.6875rem] tabular-nums text-[var(--ink-muted)]">
                idle {dryRunResult.userIdleSeconds}s /{" "}
                {dryRunResult.requiredIdleSeconds}s · CPU{" "}
                {dryRunResult.cpuPercent !== null
                  ? `${dryRunResult.cpuPercent}%`
                  : "baseline"}{" "}
                · net{" "}
                {dryRunResult.netKbps !== null
                  ? `${dryRunResult.netKbps} KB/s`
                  : "baseline"}
              </span>
            </div>
            <p className="mt-1 text-[var(--ink-secondary)]">
              {dryRunResult.summary}
            </p>
          </div>
        ) : null}
      </div>

      {/* Native <dialog> confirmation for enabling Smart Idle -> Sleep */}
      <dialog
        ref={dialogRef}
        aria-labelledby="smart-idle-sleep-title"
        onCancel={(event) => {
          event.preventDefault();
          setPendingSleepConfig(null);
          setDraftOverrides(null);
        }}
        className="caliber-dialog m-auto max-w-md rounded-2xl border border-[var(--border-default)] bg-[var(--surface)] p-5 text-[var(--ink-primary)] shadow-[var(--shadow-overlay)] backdrop:bg-black/55"
      >
        <div className="space-y-3">
          <div className="flex items-start gap-3">
            <AlertTriangle
              aria-hidden="true"
              className="mt-0.5 h-5 w-5 shrink-0 text-[var(--signal-warn)]"
            />
            <div className="space-y-1">
              <h3
                id="smart-idle-sleep-title"
                className="text-sm font-semibold text-[var(--ink-primary)]"
              >
                Enable Smart Idle Sleep?
              </h3>
              <p className="text-xs leading-relaxed text-[var(--ink-secondary)]">
                Caliber will put Windows to sleep after{" "}
                <strong className="font-mono tabular-nums text-[var(--ink-primary)]">
                  {pendingSleepConfig?.idleMinutes ?? draft.idleMinutes} min
                </strong>{" "}
                of inactivity when CPU &le;{" "}
                {pendingSleepConfig?.maxCpuPercent ?? draft.maxCpuPercent}% and
                network &le;{" "}
                {pendingSleepConfig?.maxNetKbps ?? draft.maxNetKbps} KB/s. A
                30-second cancelable countdown always runs first, and Keep Awake
                takes precedence.
              </p>
            </div>
          </div>

          <div className="flex items-center justify-end gap-2 pt-2">
            <button
              type="button"
              onClick={() => {
                setPendingSleepConfig(null);
                setDraftOverrides(null);
              }}
              className="caliber-pressable cursor-pointer rounded-lg border border-[var(--border-default)] bg-[var(--surface-raised)] px-3 py-1.5 text-xs font-medium text-[var(--ink-primary)] hover:bg-[var(--surface-hover)]"
            >
              Cancel
            </button>
            <button
              type="button"
              onClick={() => {
                if (pendingSleepConfig) {
                  onUpdateConfig(pendingSleepConfig);
                }
                setPendingSleepConfig(null);
              }}
              className="caliber-pressable cursor-pointer rounded-lg bg-[var(--accent-solid)] px-3.5 py-1.5 text-xs font-medium text-white hover:brightness-110"
            >
              Confirm Sleep Rule
            </button>
          </div>
        </div>
      </dialog>
    </section>
  );
}
