import { useEffect, useId, useRef, useState } from "react";
import {
  BatteryCharging,
  ChevronDown,
  Gamepad2,
  Layers,
  Loader2,
  Presentation,
  Target,
} from "lucide-react";
import type {
  SessionKnobRecord,
  SessionKnobStatus,
  SessionModeId,
  SessionProfilesConfig,
  SessionState,
} from "@/shared/ipc";
import { cn } from "@/shared/ui/cn";
import { StatusDot } from "@/shared/ui/StatusDot";

export interface SessionModePopoverProps {
  session: SessionState;
  profiles: SessionProfilesConfig | null;
  busy: boolean;
  onStartMode: (mode: SessionModeId) => Promise<boolean | void>;
  onEndSession: () => Promise<boolean | void>;
  onDismissRecovered: () => Promise<boolean | void>;
}

interface ModeCardMeta {
  id: SessionModeId;
  label: string;
  shortLabel: string;
  summary: string;
  icon: typeof Target;
  dotClass: string;
  triggerAccentClass: string;
  iconBoxClass: string;
  switchIconClass: string;
}

const SESSION_MODES: readonly ModeCardMeta[] = [
  {
    id: "focus",
    label: "Focus",
    shortLabel: "Focus",
    summary: "High Performance, Keep Awake, FPS Off",
    icon: Target,
    dotClass: "bg-[var(--accent)] shadow-[0_0_0_2px_var(--accent-soft)]",
    triggerAccentClass:
      "border-[color-mix(in_oklab,var(--accent)_42%,var(--border-subtle))]",
    iconBoxClass:
      "border-[color-mix(in_oklab,var(--accent)_28%,var(--border-subtle))] bg-[var(--accent-soft)] text-[var(--accent)]",
    switchIconClass: "text-[var(--accent)]",
  },
  {
    id: "game",
    label: "Game",
    shortLabel: "Game",
    summary: "High Performance, Keep Awake, FPS On",
    icon: Gamepad2,
    dotClass:
      "bg-[var(--signal-danger)] shadow-[0_0_0_2px_var(--signal-danger-soft)]",
    triggerAccentClass:
      "border-[color-mix(in_oklab,var(--signal-danger)_42%,var(--border-subtle))]",
    iconBoxClass:
      "border-[color-mix(in_oklab,var(--signal-danger)_28%,var(--border-subtle))] bg-[var(--signal-danger-soft)] text-[var(--signal-danger)]",
    switchIconClass: "text-[var(--signal-danger)]",
  },
  {
    id: "battery",
    label: "Battery",
    shortLabel: "Battery",
    summary: "Power Saver, Keep Awake Off, FPS Off",
    icon: BatteryCharging,
    dotClass: "bg-[var(--signal-ok)] shadow-[0_0_0_2px_var(--signal-ok-soft)]",
    triggerAccentClass:
      "border-[color-mix(in_oklab,var(--signal-ok)_42%,var(--border-subtle))]",
    iconBoxClass:
      "border-[color-mix(in_oklab,var(--signal-ok)_28%,var(--border-subtle))] bg-[var(--signal-ok-soft)] text-[var(--signal-ok)]",
    switchIconClass: "text-[var(--signal-ok)]",
  },
  {
    id: "present",
    label: "Presentation",
    shortLabel: "Present",
    summary: "Keep Awake, FPS Off (Power plan untouched)",
    icon: Presentation,
    dotClass:
      "bg-[var(--signal-info)] shadow-[0_0_0_2px_var(--signal-info-soft)]",
    triggerAccentClass:
      "border-[color-mix(in_oklab,var(--signal-info)_42%,var(--border-subtle))]",
    iconBoxClass:
      "border-[color-mix(in_oklab,var(--signal-info)_28%,var(--border-subtle))] bg-[var(--signal-info-soft)] text-[var(--signal-info)]",
    switchIconClass: "text-[var(--signal-info)]",
  },
];

function ModeLedDot({
  dotClass,
  size = "sm",
}: {
  dotClass: string;
  size?: "sm" | "md";
}) {
  return (
    <span
      aria-hidden="true"
      className={cn(
        "inline-block shrink-0 rounded-full",
        size === "md" ? "h-2.5 w-2.5" : "h-2 w-2",
        dotClass,
      )}
    />
  );
}

function modeMeta(mode: SessionModeId | null): ModeCardMeta | null {
  if (!mode) return null;
  return SESSION_MODES.find((m) => m.id === mode) ?? null;
}

function formatStartedTime(iso: string | null): string | null {
  if (!iso) return null;
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) {
    return iso;
  }
  return date.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
}

function knobStatusBadge(status: SessionKnobStatus): {
  label: string;
  className: string;
} {
  switch (status) {
    case "applied":
      return {
        label: "Applied",
        className:
          "bg-[var(--signal-ok-soft)] text-[var(--signal-ok)]",
      };
    case "already_in_target":
      return {
        label: "In target",
        className: "bg-[var(--well)] text-[var(--ink-muted)]",
      };
    case "overridden":
      return {
        label: "Overridden",
        className:
          "bg-[var(--signal-info-soft)] text-[var(--signal-info)]",
      };
    case "skipped":
      return {
        label: "Skipped",
        className:
          "bg-[var(--signal-warn-soft)] text-[var(--signal-warn)]",
      };
  }
}

function KnobList({ knobs }: { knobs: readonly SessionKnobRecord[] }) {
  if (knobs.length === 0) {
    return null;
  }
  return (
    <ul className="divide-y divide-[var(--border-subtle)] border-y border-[var(--border-subtle)]">
      {knobs.map((knob) => {
        const badge = knobStatusBadge(knob.status);
        return (
          <li
            key={knob.id}
            className="flex items-start justify-between gap-3 px-3.5 py-2.5"
          >
            <div className="min-w-0 space-y-0.5">
              <p className="truncate text-[0.8125rem] font-medium text-[var(--ink-primary)]">
                {knob.label}
              </p>
              <p className="truncate text-xs text-[var(--ink-muted)]">
                {knob.detail ?? knob.targetSummary}
              </p>
            </div>
            <span
              className={cn(
                "shrink-0 rounded-full px-2 py-0.5 text-xs font-medium",
                badge.className,
              )}
            >
              {badge.label}
            </span>
          </li>
        );
      })}
    </ul>
  );
}

export function SessionModePopover({
  session,
  profiles,
  busy,
  onStartMode,
  onEndSession,
  onDismissRecovered,
}: SessionModePopoverProps) {
  const [open, setOpen] = useState(false);
  const panelId = useId();
  const containerRef = useRef<HTMLDivElement | null>(null);
  const triggerRef = useRef<HTMLButtonElement | null>(null);

  useEffect(() => {
    if (!open) return;

    const handlePointerDown = (event: MouseEvent) => {
      if (
        containerRef.current &&
        !containerRef.current.contains(event.target as Node)
      ) {
        setOpen(false);
      }
    };

    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        setOpen(false);
        triggerRef.current?.focus();
      }
    };

    document.addEventListener("mousedown", handlePointerDown);
    document.addEventListener("keydown", handleKeyDown);
    return () => {
      document.removeEventListener("mousedown", handlePointerDown);
      document.removeEventListener("keydown", handleKeyDown);
    };
  }, [open]);

  const activeMeta = modeMeta(session.mode);
  const startedLabel = formatStartedTime(session.startedAt);
  const restorableCount = session.knobs.filter(
    (k) => k.status !== "overridden" && k.undoAction !== null,
  ).length;

  const triggerText =
    session.status === "active"
      ? (activeMeta?.shortLabel ?? "Active")
      : session.status === "recovered"
        ? "Recovered"
        : "Mode";

  const triggerAriaLabel =
    session.status === "active"
      ? `Session mode: ${activeMeta?.label ?? "Active"}`
      : session.status === "recovered"
        ? "Session mode: Recovered"
        : "Session mode";

  return (
    <div ref={containerRef} className="caliber-no-drag relative">
      <button
        ref={triggerRef}
        type="button"
        aria-expanded={open}
        aria-controls={open ? panelId : undefined}
        aria-label={triggerAriaLabel}
        data-session-status={session.status}
        data-session-mode={session.mode ?? undefined}
        title="Session Modes (Focus, Game, Battery, Presentation)"
        onClick={() => setOpen((prev) => !prev)}
        className={cn(
          "caliber-pressable flex h-8 cursor-pointer items-center gap-1.5 rounded-md px-2.5 text-[0.8125rem] font-medium",
          session.status === "idle"
            ? "text-[var(--ink-muted)] hover:bg-[var(--surface-hover)] hover:text-[var(--ink-primary)]"
            : cn(
                "border bg-[var(--surface-raised)] text-[var(--ink-primary)] shadow-[var(--shadow-control)] hover:bg-[var(--surface-hover)]",
                session.status === "active" && activeMeta
                  ? activeMeta.triggerAccentClass
                  : "border-[color-mix(in_oklab,var(--signal-warn)_42%,var(--border-subtle))]",
              ),
        )}
      >
        {busy ? (
          <Loader2 aria-hidden="true" className="h-3.5 w-3.5 animate-spin" />
        ) : session.status === "active" && activeMeta ? (
          <ModeLedDot dotClass={activeMeta.dotClass} />
        ) : session.status === "recovered" ? (
          <StatusDot tone="degraded" />
        ) : (
          <Layers aria-hidden="true" className="h-3.5 w-3.5" />
        )}
        <span className="truncate">{triggerText}</span>
        <ChevronDown
          aria-hidden="true"
          className={cn(
            "h-3 w-3 text-[var(--ink-muted)] transition-transform duration-150",
            open && "rotate-180",
          )}
        />
      </button>

      {open ? (
        <div
          id={panelId}
          aria-label="Session Modes"
          className="absolute top-full right-0 z-50 mt-1.5 w-[348px] max-w-[calc(100vw-1.5rem)] overflow-hidden rounded-xl border border-[var(--border-default)] bg-[var(--surface-raised)] shadow-[var(--shadow-overlay)]"
        >
          {session.status === "active" && activeMeta ? (
            <div>
              <div className="flex items-center justify-between gap-3 px-3.5 py-3">
                <div className="min-w-0 space-y-0.5">
                  <div className="flex items-center gap-2">
                    <ModeLedDot dotClass={activeMeta.dotClass} />
                    <p className="truncate text-[0.875rem] font-semibold text-[var(--ink-primary)]">
                      {activeMeta.label} Mode
                    </p>
                  </div>
                  {startedLabel ? (
                    <p className="font-mono text-xs tabular-nums text-[var(--ink-muted)]">
                      Started {startedLabel}
                    </p>
                  ) : null}
                </div>
                <button
                  type="button"
                  disabled={busy}
                  onClick={() => {
                    void Promise.resolve(onEndSession()).then((ok) => {
                      if (ok !== false) {
                        setOpen(false);
                      }
                    });
                  }}
                  className="caliber-pressable shrink-0 cursor-pointer rounded-lg bg-[var(--accent-solid)] px-3 py-1.5 text-xs font-medium text-[var(--accent-on-solid)] hover:brightness-110 disabled:cursor-not-allowed disabled:opacity-50"
                >
                  End Session
                </button>
              </div>

              <KnobList knobs={session.knobs} />

              <div className="space-y-1.5 bg-[var(--well)]/45 px-3.5 py-2.5">
                <p className="text-xs font-medium text-[var(--ink-muted)]">
                  Switch mode
                </p>
                <div className="grid grid-cols-3 gap-1.5">
                  {SESSION_MODES.filter((m) => m.id !== activeMeta.id).map(
                    (mode) => {
                      const Icon = mode.icon;
                      return (
                        <button
                          key={mode.id}
                          type="button"
                          disabled={busy}
                          onClick={() => {
                            void onStartMode(mode.id);
                          }}
                          className="caliber-pressable flex cursor-pointer items-center justify-center gap-1.5 rounded-lg border border-[var(--border-subtle)] bg-[var(--surface-raised)] px-2 py-1.5 text-xs font-medium text-[var(--ink-secondary)] hover:border-[var(--border-default)] hover:bg-[var(--surface-hover)] hover:text-[var(--ink-primary)] disabled:cursor-not-allowed disabled:opacity-50"
                        >
                          <Icon
                            aria-hidden="true"
                            className={cn(
                              "h-3 w-3 shrink-0",
                              mode.switchIconClass,
                            )}
                          />
                          <span className="truncate">{mode.shortLabel}</span>
                        </button>
                      );
                    },
                  )}
                </div>
              </div>
            </div>
          ) : session.status === "recovered" ? (
            <div>
              <div className="space-y-1 px-3.5 py-3">
                <div className="flex items-center gap-2">
                  <StatusDot tone="degraded" />
                  <p className="text-[0.875rem] font-semibold text-[var(--ink-primary)]">
                    Interrupted {activeMeta?.label ?? "Session"}
                  </p>
                </div>
                <p className="text-xs text-[var(--ink-secondary)]">
                  {restorableCount}{" "}
                  {restorableCount === 1 ? "setting" : "settings"} can be
                  restored to your pre-session baseline.
                </p>
              </div>

              <KnobList knobs={session.knobs} />

              <div className="flex items-center justify-end gap-2 bg-[var(--well)]/45 px-3.5 py-2.5">
                <button
                  type="button"
                  disabled={busy}
                  onClick={() => {
                    void Promise.resolve(onDismissRecovered()).then((ok) => {
                      if (ok !== false) {
                        setOpen(false);
                      }
                    });
                  }}
                  className="caliber-pressable cursor-pointer rounded-lg border border-[var(--border-default)] bg-[var(--surface-raised)] px-2.5 py-1.5 text-xs font-medium text-[var(--ink-secondary)] hover:bg-[var(--surface-hover)] hover:text-[var(--ink-primary)] disabled:cursor-not-allowed disabled:opacity-50"
                >
                  Keep Current State
                </button>
                <button
                  type="button"
                  disabled={busy}
                  onClick={() => {
                    void Promise.resolve(onEndSession()).then((ok) => {
                      if (ok !== false) {
                        setOpen(false);
                      }
                    });
                  }}
                  className="caliber-pressable cursor-pointer rounded-lg bg-[var(--accent-solid)] px-3 py-1.5 text-xs font-medium text-[var(--accent-on-solid)] hover:brightness-110 disabled:cursor-not-allowed disabled:opacity-50"
                >
                  Restore Baseline
                </button>
              </div>
            </div>
          ) : (
            <div>
              <div className="border-b border-[var(--border-subtle)] px-3.5 py-2.5">
                <p className="text-[0.875rem] font-semibold text-[var(--ink-primary)]">
                  Session Modes
                </p>
                <p className="text-xs text-[var(--ink-muted)]">
                  Reversible system profiles. Manual changes always win.
                </p>
              </div>
              <ul className="divide-y divide-[var(--border-subtle)]">
                {SESSION_MODES.map((mode) => {
                  const Icon = mode.icon;
                  const appCount = profiles?.[mode.id]?.tameApps.length ?? 0;
                  return (
                    <li key={mode.id}>
                      <button
                        type="button"
                        disabled={busy}
                        onClick={() => {
                          void onStartMode(mode.id);
                        }}
                        className="flex w-full cursor-pointer items-start gap-2.5 px-3.5 py-2.5 text-left transition-colors duration-100 hover:bg-[var(--surface-hover)] disabled:cursor-not-allowed disabled:opacity-50"
                      >
                        <span
                          className={cn(
                            "mt-0.5 flex h-7 w-7 shrink-0 items-center justify-center rounded-md border",
                            mode.iconBoxClass,
                          )}
                        >
                          <Icon aria-hidden="true" className="h-3.5 w-3.5" />
                        </span>
                        <span className="min-w-0 flex-1 space-y-0.5">
                          <span className="flex items-center justify-between gap-2">
                            <span className="text-[0.8125rem] font-medium text-[var(--ink-primary)]">
                              {mode.label}
                            </span>
                            {appCount > 0 ? (
                              <span className="rounded-md bg-[var(--well)] px-1.5 py-0.5 font-mono text-xs tabular-nums text-[var(--ink-muted)]">
                                +{appCount} {appCount === 1 ? "app" : "apps"}
                              </span>
                            ) : null}
                          </span>
                          <span className="block truncate text-xs text-[var(--ink-muted)]">
                            {mode.summary}
                          </span>
                        </span>
                      </button>
                    </li>
                  );
                })}
              </ul>
            </div>
          )}
        </div>
      ) : null}
    </div>
  );
}
