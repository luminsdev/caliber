import { useEffect, useRef, useState } from "react";
import { Check, Coffee, Copy, Monitor, Moon, ShieldAlert } from "lucide-react";
import type { KeepAwakeState, SleepLockStatus } from "@/shared/ipc";
import {
  SegmentedControl,
  type SegmentedOption,
} from "@/shared/ui/SegmentedControl";
import { Switch } from "@/shared/ui/Switch";

type DurationPreset = "30" | "60" | "120" | "240" | "indefinite";

const DURATION_OPTIONS: readonly SegmentedOption<DurationPreset>[] = [
  { value: "30", label: "30m" },
  { value: "60", label: "1h" },
  { value: "120", label: "2h" },
  { value: "240", label: "4h" },
  { value: "indefinite", label: "Indefinite" },
];

function presetFromState(state: KeepAwakeState): DurationPreset | null {
  if (!state.active || state.mode === "indefinite") return "indefinite";
  if (state.durationMinutes === null) return "indefinite";
  const mins = String(state.durationMinutes);
  if (mins === "30" || mins === "60" || mins === "120" || mins === "240") {
    return mins;
  }
  return null;
}

function minutesFromPreset(preset: DurationPreset): number | null {
  return preset === "indefinite" ? null : Number(preset);
}

export interface KeepAwakeSectionProps {
  keepAwake: KeepAwakeState;
  sleepLock: SleepLockStatus;
  remainingClock: string | null;
  busy: boolean;
  onStart: (durationMinutes: number | null, keepDisplayOn: boolean) => void;
  onStop: () => void;
}

function describeSleepLock(sleepLock: SleepLockStatus): {
  badge: string;
  tone: "warn" | "neutral" | "muted";
  subtitle: string;
} {
  if (!sleepLock.available) {
    return {
      badge: "Unavailable",
      tone: "muted",
      subtitle:
        sleepLock.unavailableReason ??
        "Windows did not report system sleep-lock state.",
    };
  }

  if (sleepLock.hasExternalLock) {
    const extSystem =
      sleepLock.systemLock === "external_active" || sleepLock.awayModeExternal;
    const extDisplay = sleepLock.displayLock === "external_active";
    const badge =
      extSystem && extDisplay
        ? "System & display blocked"
        : extDisplay
          ? "Display sleep blocked"
          : "System sleep blocked";

    const hybridNote =
      sleepLock.systemLock === "masked_by_caliber" && extDisplay
        ? " System lock is held by Caliber Keep Awake."
        : sleepLock.displayLock === "masked_by_caliber" && extSystem
          ? " Display lock is held by Caliber Keep Awake."
          : "";

    return {
      badge,
      tone: "warn",
      subtitle: `Another app is preventing Windows from sleeping. Run powercfg /requests in an Administrator terminal to identify it.${hybridNote}`,
    };
  }

  if (
    sleepLock.systemLock === "masked_by_caliber" ||
    sleepLock.displayLock === "masked_by_caliber"
  ) {
    return {
      badge: "Held by Caliber",
      tone: "neutral",
      subtitle:
        "External sleep locks cannot be separated from Caliber's active Keep Awake without elevation.",
    };
  }

  return {
    badge: "None detected",
    tone: "muted",
    subtitle: "No other apps are blocking system or display sleep.",
  };
}

export function KeepAwakeSection({
  keepAwake,
  sleepLock,
  remainingClock,
  busy,
  onStart,
  onStop,
}: KeepAwakeSectionProps) {
  const [selectedPreset, setSelectedPreset] = useState<DurationPreset>(
    () => presetFromState(keepAwake) ?? "indefinite",
  );
  const [keepDisplayOn, setKeepDisplayOn] = useState<boolean>(
    keepAwake.keepDisplayOn,
  );
  const [copiedCommand, setCopiedCommand] = useState(false);
  const [copyError, setCopyError] = useState<string | null>(null);
  const mountedRef = useRef(true);
  const copyTimerRef = useRef<number | null>(null);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      if (copyTimerRef.current !== null) {
        window.clearTimeout(copyTimerRef.current);
        copyTimerRef.current = null;
      }
    };
  }, []);

  const handleCopyPowercfg = async () => {
    setCopyError(null);
    try {
      if (!navigator.clipboard?.writeText) {
        throw new Error("Clipboard unavailable");
      }
      await navigator.clipboard.writeText("powercfg /requests");
      if (!mountedRef.current) return;
      setCopiedCommand(true);
      if (copyTimerRef.current !== null) {
        window.clearTimeout(copyTimerRef.current);
      }
      copyTimerRef.current = window.setTimeout(() => {
        copyTimerRef.current = null;
        if (mountedRef.current) {
          setCopiedCommand(false);
        }
      }, 2000);
    } catch {
      if (!mountedRef.current) return;
      setCopiedCommand(false);
      setCopyError("Could not copy command to clipboard.");
    }
  };

  const lockInfo = describeSleepLock(sleepLock);

  const effectivePreset: DurationPreset | null = keepAwake.active
    ? presetFromState(keepAwake)
    : selectedPreset;
  const isCustomDuration =
    keepAwake.active &&
    keepAwake.mode === "timed" &&
    keepAwake.durationMinutes !== null &&
    effectivePreset === null;
  const effectiveDisplay = keepAwake.active
    ? keepAwake.keepDisplayOn
    : keepDisplayOn;

  const handleToggleAwake = (nextActive: boolean) => {
    if (nextActive) {
      onStart(
        minutesFromPreset(effectivePreset ?? selectedPreset),
        effectiveDisplay,
      );
    } else {
      onStop();
    }
  };

  const handlePresetChange = (preset: DurationPreset) => {
    setSelectedPreset(preset);
    if (keepAwake.active) {
      onStart(minutesFromPreset(preset), effectiveDisplay);
    }
  };

  const handleDisplayToggle = (nextDisplay: boolean) => {
    setKeepDisplayOn(nextDisplay);
    if (keepAwake.active) {
      onStart(
        keepAwake.mode === "timed" ? keepAwake.durationMinutes : null,
        nextDisplay,
      );
    }
  };

  return (
    <section className="space-y-2.5">
      <div className="flex flex-wrap items-baseline justify-between gap-2">
        <h2 className="text-[0.9375rem] font-semibold text-[var(--ink-primary)]">
          Keep Awake
        </h2>
        <p className="text-[0.8125rem] text-[var(--ink-muted)]">
          Prevents sleep while active; uses zero background threads when off.
        </p>
      </div>

      <div className="divide-y divide-[var(--border-subtle)] overflow-hidden rounded-xl border border-[var(--border-subtle)] bg-[var(--surface-raised)]">
        {/* Primary Toggle + Live Remaining Readout */}
        <div className="flex flex-wrap items-center justify-between gap-3 px-4 py-3.5">
          <div className="flex min-w-0 items-center gap-3">
            <div className="flex h-8 w-8 shrink-0 items-center justify-center rounded-lg border border-[var(--border-subtle)] bg-[var(--surface)] text-[var(--ink-secondary)]">
              <Coffee aria-hidden="true" className="h-4 w-4" />
            </div>
            <div className="min-w-0 space-y-0.5">
              <div className="flex flex-wrap items-center gap-2">
                <p className="text-[0.875rem] font-medium text-[var(--ink-primary)]">
                  Prevent Windows Sleep
                </p>
                {keepAwake.active ? (
                  <span className="inline-flex items-center gap-1.5 rounded-full border border-[color-mix(in_oklab,var(--signal-ok)_35%,transparent)] bg-[var(--signal-ok-soft)] px-2 py-0.5 font-mono text-xs font-medium tabular-nums text-[var(--signal-ok)]">
                    {remainingClock
                      ? `${remainingClock} remaining`
                      : "Indefinite"}
                  </span>
                ) : (
                  <span className="text-xs text-[var(--ink-muted)]">
                    Inactive
                  </span>
                )}
              </div>
              <p className="text-[0.8125rem] text-[var(--ink-muted)]">
                Automatically released when timer expires, module disables, or
                Caliber exits.
              </p>
            </div>
          </div>

          <Switch
            checked={keepAwake.active}
            busy={busy}
            ariaLabel="Toggle Keep Awake"
            onChange={handleToggleAwake}
          />
        </div>

        {/* Duration Presets */}
        <div className="flex flex-wrap items-center justify-between gap-3 px-4 py-3">
          <div className="space-y-0.5">
            <div className="flex flex-wrap items-center gap-2">
              <p className="text-[0.875rem] font-medium text-[var(--ink-primary)]">
                Duration Preset
              </p>
              {isCustomDuration ? (
                <span className="inline-flex items-center rounded-full border border-[color-mix(in_oklab,var(--accent)_35%,transparent)] bg-[var(--accent-soft)] px-2 py-0.5 font-mono text-xs font-medium tabular-nums text-[var(--accent)]">
                  Custom ({keepAwake.durationMinutes}m)
                </span>
              ) : null}
            </div>
            <p className="text-[0.8125rem] text-[var(--ink-muted)]">
              Applies immediately when active, or sets the next session
              duration.
            </p>
          </div>
          <SegmentedControl
            options={DURATION_OPTIONS}
            value={effectivePreset}
            disabled={busy}
            ariaLabel="Keep Awake duration"
            onChange={handlePresetChange}
          />
        </div>

        {/* Keep Display Awake Toggle */}
        <div className="flex items-center justify-between gap-4 px-4 py-3">
          <div className="flex min-w-0 items-center gap-3">
            <Monitor
              aria-hidden="true"
              className="h-4 w-4 shrink-0 text-[var(--ink-muted)]"
            />
            <div className="space-y-0.5">
              <label
                htmlFor="keep-display-awake-toggle"
                className="block cursor-pointer text-[0.875rem] font-medium text-[var(--ink-primary)]"
              >
                Keep display turned on
              </label>
              <p className="text-[0.8125rem] text-[var(--ink-muted)]">
                Keep monitors awake during presentations, videos, or long
                builds.
              </p>
            </div>
          </div>
          <Switch
            id="keep-display-awake-toggle"
            checked={effectiveDisplay}
            disabled={busy}
            ariaLabel="Keep display turned on"
            onChange={handleDisplayToggle}
          />
        </div>

        {/* External Sleep Locks */}
        <div className="flex flex-wrap items-center justify-between gap-3 px-4 py-3">
          <div className="flex min-w-0 items-start gap-3">
            {sleepLock.hasExternalLock ? (
              <ShieldAlert
                aria-hidden="true"
                className="mt-0.5 h-4 w-4 shrink-0 text-[var(--signal-warn)]"
              />
            ) : (
              <Moon
                aria-hidden="true"
                className="mt-0.5 h-4 w-4 shrink-0 text-[var(--ink-muted)]"
              />
            )}
            <div className="min-w-0 space-y-0.5">
              <div className="flex flex-wrap items-center gap-2">
                <p className="text-[0.875rem] font-medium text-[var(--ink-primary)]">
                  External Sleep Locks
                </p>
                {lockInfo.tone === "warn" ? (
                  <span className="inline-flex items-center rounded-full border border-[color-mix(in_oklab,var(--signal-warn)_35%,transparent)] bg-[var(--signal-warn-soft)] px-2 py-0.5 text-xs font-medium text-[var(--signal-warn)]">
                    {lockInfo.badge}
                  </span>
                ) : lockInfo.tone === "neutral" ? (
                  <span className="inline-flex items-center rounded-full border border-[var(--border-subtle)] bg-[var(--well)] px-2 py-0.5 text-xs font-medium text-[var(--ink-secondary)]">
                    {lockInfo.badge}
                  </span>
                ) : (
                  <span className="text-xs text-[var(--ink-muted)]">
                    {lockInfo.badge}
                  </span>
                )}
              </div>
              <p className="max-w-[65ch] text-[0.8125rem] text-[var(--ink-muted)]">
                {lockInfo.subtitle}
              </p>
              {copyError ? (
                <p
                  role="alert"
                  className="text-xs text-[var(--signal-danger)]"
                >
                  {copyError}
                </p>
              ) : null}
            </div>
          </div>

          {sleepLock.hasExternalLock ? (
            <button
              type="button"
              onClick={() => void handleCopyPowercfg()}
              className="inline-flex shrink-0 cursor-pointer items-center gap-1.5 rounded-lg border border-[var(--border-default)] bg-[var(--surface)] px-2.5 py-1.5 text-xs font-medium text-[var(--ink-primary)] transition-colors hover:border-[var(--border-strong)] hover:bg-[var(--surface-hover)] focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-[var(--accent)]"
            >
              {copiedCommand ? (
                <>
                  <Check
                    aria-hidden="true"
                    className="h-3.5 w-3.5 text-[var(--signal-ok)]"
                  />
                  Copied
                </>
              ) : (
                <>
                  <Copy
                    aria-hidden="true"
                    className="h-3.5 w-3.5 text-[var(--ink-secondary)]"
                  />
                  <span className="font-mono">Copy powercfg /requests</span>
                </>
              )}
            </button>
          ) : null}
        </div>
      </div>
    </section>
  );
}
