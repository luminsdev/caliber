import { useState } from "react";
import { AlertTriangle, FlaskConical, Moon, PauseCircle } from "lucide-react";
import type {
  SmartIdleAction,
  SmartIdleConfig,
  SmartIdleDryRunResult,
  SmartIdleStatus,
} from "@/shared/ipc";
import { ConfirmDialog } from "@/shared/ui/ConfirmDialog";
import {
  SegmentedControl,
  type SegmentedOption,
} from "@/shared/ui/SegmentedControl";
import { Switch } from "@/shared/ui/Switch";

const ACTION_OPTIONS: readonly SegmentedOption<SmartIdleAction>[] = [
  { value: "display_off", label: "Turn Off Display" },
  { value: "sleep", label: "Sleep PC" },
];

const IDLE_MINUTES_MIN = 1;
const IDLE_MINUTES_MAX = 240;
const MAX_CPU_MIN = 1;
const MAX_CPU_MAX = 90;
const MAX_NET_MIN = 0;
const MAX_NET_MAX = 100_000;

interface ThresholdDrafts {
  idleMinutes?: string;
  maxCpuPercent?: string;
  maxNetKbps?: string;
  action?: SmartIdleAction;
}

type NumericThresholdField = "idleMinutes" | "maxCpuPercent" | "maxNetKbps";

function parseAndClampNumber(
  raw: string | undefined,
  fallback: number,
  min: number,
  max: number,
): number {
  if (raw === undefined) return fallback;
  const trimmed = raw.trim();
  if (!trimmed) return fallback;
  const parsed = Number(trimmed);
  if (!Number.isFinite(parsed)) return fallback;
  return Math.max(min, Math.min(max, Math.round(parsed)));
}

function parseAndClampThresholds(
  draftOverrides: ThresholdDrafts | null,
  base: SmartIdleConfig,
): SmartIdleConfig {
  return {
    ...base,
    idleMinutes: parseAndClampNumber(
      draftOverrides?.idleMinutes,
      base.idleMinutes,
      IDLE_MINUTES_MIN,
      IDLE_MINUTES_MAX,
    ),
    maxCpuPercent: parseAndClampNumber(
      draftOverrides?.maxCpuPercent,
      base.maxCpuPercent,
      MAX_CPU_MIN,
      MAX_CPU_MAX,
    ),
    maxNetKbps: parseAndClampNumber(
      draftOverrides?.maxNetKbps,
      base.maxNetKbps,
      MAX_NET_MIN,
      MAX_NET_MAX,
    ),
    action: draftOverrides?.action ?? base.action,
  };
}

export interface SmartIdleSectionProps {
  smartIdle: SmartIdleStatus;
  keepAwakeActive: boolean;
  dryRunResult: SmartIdleDryRunResult | null;
  busyAction: string | null;
  onUpdateConfig: (config: SmartIdleConfig) => Promise<boolean>;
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
  const [draftOverrides, setDraftOverrides] = useState<ThresholdDrafts | null>(
    null,
  );
  const [pendingSleepConfig, setPendingSleepConfig] =
    useState<SmartIdleConfig | null>(null);

  const resolvedDraft = parseAndClampThresholds(
    draftOverrides,
    smartIdle.config,
  );

  const idleMinutesText =
    draftOverrides?.idleMinutes ?? String(smartIdle.config.idleMinutes);
  const maxCpuText =
    draftOverrides?.maxCpuPercent ?? String(smartIdle.config.maxCpuPercent);
  const maxNetText =
    draftOverrides?.maxNetKbps ?? String(smartIdle.config.maxNetKbps);

  const busy = busyAction !== null;
  const isDirty =
    resolvedDraft.idleMinutes !== smartIdle.config.idleMinutes ||
    resolvedDraft.maxCpuPercent !== smartIdle.config.maxCpuPercent ||
    resolvedDraft.maxNetKbps !== smartIdle.config.maxNetKbps ||
    resolvedDraft.action !== smartIdle.config.action;

  const normalizeNumericFieldOnBlur = (field: NumericThresholdField) => {
    setDraftOverrides((prev) => {
      if (!prev || prev[field] === undefined) return prev;
      const clamped = parseAndClampThresholds(prev, smartIdle.config)[field];
      const next: ThresholdDrafts = { ...prev };
      if (clamped === smartIdle.config[field]) {
        delete next[field];
      } else {
        next[field] = String(clamped);
      }
      return Object.keys(next).length > 0 ? next : null;
    });
  };

  const applyConfig = async (next: SmartIdleConfig, clearDrafts = true) => {
    const ok = await onUpdateConfig(next);
    if (ok && clearDrafts) {
      setDraftOverrides(null);
    }
  };

  const commitConfig = (next: SmartIdleConfig, clearDrafts = true) => {
    // Require explicit user confirmation when enabling Sleep action.
    const enablingSleep =
      next.enabled &&
      next.action === "sleep" &&
      !(smartIdle.config.enabled && smartIdle.config.action === "sleep");

    if (enablingSleep) {
      setPendingSleepConfig(next);
      return;
    }
    void applyConfig(next, clearDrafts);
  };

  const handleToggleEnabled = (enabled: boolean) => {
    const next: SmartIdleConfig = {
      ...smartIdle.config,
      enabled,
    };
    commitConfig(next, false);
  };

  const handleActionChange = (action: SmartIdleAction) => {
    const next: SmartIdleConfig = {
      ...smartIdle.config,
      action,
    };
    if (next.enabled) {
      commitConfig(next, false);
    } else {
      void applyConfig(next, false);
    }
  };

  const handleSaveThresholds = (event: React.FormEvent) => {
    event.preventDefault();
    const next = parseAndClampThresholds(draftOverrides, smartIdle.config);
    commitConfig(next, true);
  };

  const handleConfirmSleep = async () => {
    if (!pendingSleepConfig) return;
    const onlyTogglingFlagOrAction =
      pendingSleepConfig.idleMinutes === smartIdle.config.idleMinutes &&
      pendingSleepConfig.maxCpuPercent === smartIdle.config.maxCpuPercent &&
      pendingSleepConfig.maxNetKbps === smartIdle.config.maxNetKbps;
    const ok = await onUpdateConfig(pendingSleepConfig);
    if (ok && !onlyTogglingFlagOrAction) {
      setDraftOverrides(null);
    }
    setPendingSleepConfig(null);
  };

  const isPaused =
    (keepAwakeActive && smartIdle.config.enabled) ||
    smartIdle.phase.state === "paused_by_external_lock" ||
    smartIdle.phase.state === "paused_by_unknown_lock";

  const phaseLabel = (() => {
    if (smartIdle.phase.state === "disabled") return "Disabled · Zero Cost";
    if (smartIdle.phase.state === "paused_by_keep_awake" || keepAwakeActive) {
      return "Paused · Keep Awake active";
    }
    if (smartIdle.phase.state === "paused_by_external_lock") {
      return smartIdle.config.action === "sleep"
        ? "Paused · Another app is keeping this PC awake"
        : "Paused · Another app is keeping the display on";
    }
    if (smartIdle.phase.state === "paused_by_unknown_lock") {
      return "Paused · Sleep-lock state unknown";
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
        <h2 className="text-[0.9375rem] font-semibold text-[var(--ink-primary)]">
          Smart Idle
        </h2>
        <p className="text-[0.8125rem] text-[var(--ink-muted)]">
          Triggers only after sustained low user input, CPU, and network
          activity.
        </p>
      </div>

      {smartIdle.phase.state === "counting_down" ? (
        <div
          role="alert"
          className="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-[color-mix(in_oklab,var(--signal-warn)_40%,transparent)] bg-[var(--signal-warn-soft)] px-4 py-3 text-[0.8125rem]"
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
            disabled={busyAction === "smart_idle_cancel"}
            onClick={onCancelCountdown}
            className="caliber-pressable cursor-pointer rounded-lg border border-[var(--border-default)] bg-[var(--surface)] px-3 py-1.5 text-[0.8125rem] font-medium text-[var(--ink-primary)] hover:bg-[var(--surface-hover)] disabled:cursor-not-allowed disabled:opacity-50"
          >
            {busyAction === "smart_idle_cancel" ? "Canceling..." : "Cancel"}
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
                <p className="text-[0.875rem] font-medium text-[var(--ink-primary)]">
                  Automatic Smart Idle
                </p>
                <span className="inline-flex items-center gap-1 rounded-full border border-[var(--border-subtle)] bg-[var(--well)] px-2 py-0.5 text-xs tabular-nums text-[var(--ink-secondary)]">
                  {isPaused ? (
                    <PauseCircle
                      aria-hidden="true"
                      className="h-3 w-3 text-[var(--signal-warn)]"
                    />
                  ) : null}
                  {phaseLabel}
                </span>
              </div>
              <p className="text-[0.8125rem] text-[var(--ink-muted)]">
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
            <p className="text-[0.875rem] font-medium text-[var(--ink-primary)]">
              Idle Action
            </p>
            <p className="text-[0.8125rem] text-[var(--ink-muted)]">
              Choose whether to blank monitors or suspend the system once
              thresholds hold.
            </p>
          </div>
          <SegmentedControl
            options={ACTION_OPTIONS}
            value={resolvedDraft.action}
            disabled={busy}
            ariaLabel="Smart Idle action"
            onChange={handleActionChange}
          />
        </div>

        {/* Threshold Form */}
        <form
          noValidate
          onSubmit={handleSaveThresholds}
          className="space-y-3 px-4 py-3.5"
        >
          <div className="grid grid-cols-1 gap-3 @xl:grid-cols-3">
            <label className="space-y-1 text-[0.8125rem]">
              <span className="block font-medium text-[var(--ink-secondary)]">
                Idle minutes (1–240)
              </span>
              <input
                type="number"
                min={IDLE_MINUTES_MIN}
                max={IDLE_MINUTES_MAX}
                value={idleMinutesText}
                onChange={(e) =>
                  setDraftOverrides((prev) => ({
                    ...prev,
                    idleMinutes: e.target.value,
                  }))
                }
                onBlur={() => normalizeNumericFieldOnBlur("idleMinutes")}
                className="w-full rounded-lg border border-[var(--border-default)] bg-[var(--surface)] px-2.5 py-1.5 font-mono text-[0.8125rem] tabular-nums text-[var(--ink-primary)] focus:border-[var(--accent)]"
              />
            </label>

            <label className="space-y-1 text-[0.8125rem]">
              <span className="block font-medium text-[var(--ink-secondary)]">
                Max CPU % (1–90)
              </span>
              <input
                type="number"
                min={MAX_CPU_MIN}
                max={MAX_CPU_MAX}
                value={maxCpuText}
                onChange={(e) =>
                  setDraftOverrides((prev) => ({
                    ...prev,
                    maxCpuPercent: e.target.value,
                  }))
                }
                onBlur={() => normalizeNumericFieldOnBlur("maxCpuPercent")}
                className="w-full rounded-lg border border-[var(--border-default)] bg-[var(--surface)] px-2.5 py-1.5 font-mono text-[0.8125rem] tabular-nums text-[var(--ink-primary)] focus:border-[var(--accent)]"
              />
            </label>

            <label className="space-y-1 text-[0.8125rem]">
              <span className="block font-medium text-[var(--ink-secondary)]">
                Max Network KB/s
              </span>
              <input
                type="number"
                min={MAX_NET_MIN}
                max={MAX_NET_MAX}
                value={maxNetText}
                onChange={(e) =>
                  setDraftOverrides((prev) => ({
                    ...prev,
                    maxNetKbps: e.target.value,
                  }))
                }
                onBlur={() => normalizeNumericFieldOnBlur("maxNetKbps")}
                className="w-full rounded-lg border border-[var(--border-default)] bg-[var(--surface)] px-2.5 py-1.5 font-mono text-[0.8125rem] tabular-nums text-[var(--ink-primary)] focus:border-[var(--accent)]"
              />
            </label>
          </div>

          <div className="flex flex-wrap items-center justify-between gap-2 pt-1">
            <div className="flex flex-wrap items-center gap-2.5">
              <button
                type="button"
                disabled={busy || isDirty}
                onClick={onDryRun}
                className="caliber-pressable inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-[var(--border-default)] bg-[var(--surface)] px-3 py-1.5 text-[0.8125rem] font-medium text-[var(--ink-primary)] hover:border-[var(--border-strong)] hover:bg-[var(--surface-hover)] disabled:cursor-not-allowed disabled:opacity-50"
              >
                <FlaskConical aria-hidden="true" className="h-3.5 w-3.5" />
                {busyAction === "smart_idle_dry_run"
                  ? "Evaluating..."
                  : "Test (Dry Run)"}
              </button>
              {isDirty ? (
                <span className="text-xs text-[var(--ink-muted)]">
                  Save thresholds to test edited values
                </span>
              ) : null}
            </div>

            <button
              type="submit"
              disabled={busy || !isDirty}
              className="caliber-pressable cursor-pointer rounded-lg bg-[var(--accent-solid)] px-3.5 py-1.5 text-[0.8125rem] font-medium text-[var(--accent-on-solid)] hover:bg-[var(--accent-solid-hover)] disabled:cursor-not-allowed disabled:opacity-45"
            >
              Save Thresholds
            </button>
          </div>
        </form>

        {/* Dry-Run Preview Output */}
        {dryRunResult ? (
          <div
            role="status"
            aria-live="polite"
            className="bg-[var(--well)]/60 px-4 py-3 text-[0.8125rem]"
          >
            <div className="flex flex-wrap items-center justify-between gap-2">
              <span className="font-medium text-[var(--ink-primary)]">
                Dry-Run Evaluation
              </span>
              <span className="font-mono text-xs tabular-nums text-[var(--ink-muted)]">
                idle {dryRunResult.userIdleSeconds}s /{" "}
                {dryRunResult.requiredIdleSeconds}s · CPU{" "}
                {dryRunResult.cpuPercent !== null
                  ? `${dryRunResult.cpuPercent}%`
                  : "warming up"}{" "}
                · net{" "}
                {dryRunResult.netKbps !== null
                  ? `${dryRunResult.netKbps} KB/s`
                  : "warming up"}
              </span>
            </div>
            <p className="mt-1 text-[var(--ink-secondary)]">
              {dryRunResult.summary}
            </p>
          </div>
        ) : null}
      </div>

      {/* Native <dialog> confirmation for enabling Smart Idle -> Sleep */}
      <ConfirmDialog
        open={pendingSleepConfig !== null}
        title="Enable Smart Idle Sleep?"
        description={
          pendingSleepConfig ? (
            <p>
              Caliber will put Windows to sleep after{" "}
              <strong className="font-mono tabular-nums text-[var(--ink-primary)]">
                {pendingSleepConfig.idleMinutes} min
              </strong>{" "}
              of inactivity when CPU &le; {pendingSleepConfig.maxCpuPercent}%
              and network &le; {pendingSleepConfig.maxNetKbps} KB/s. A 30-second
              cancelable countdown always runs first. Keep Awake and sleep locks
              held by other apps pause it.
            </p>
          ) : undefined
        }
        icon={
          <AlertTriangle
            aria-hidden="true"
            className="mt-0.5 h-5 w-5 shrink-0 text-[var(--signal-warn)]"
          />
        }
        confirmLabel="Confirm Sleep Rule"
        busyLabel="Enabling..."
        confirmTone="primary"
        busy={busyAction === "smart_idle"}
        onCancel={() => setPendingSleepConfig(null)}
        onConfirm={() => void handleConfirmSleep()}
      />
    </section>
  );
}
