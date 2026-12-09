import { useState } from "react";
import { Coffee, Monitor } from "lucide-react";
import type { KeepAwakeState } from "@/shared/ipc";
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
  remainingClock: string | null;
  busy: boolean;
  onStart: (durationMinutes: number | null, keepDisplayOn: boolean) => void;
  onStop: () => void;
}

export function KeepAwakeSection({
  keepAwake,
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
      </div>
    </section>
  );
}
