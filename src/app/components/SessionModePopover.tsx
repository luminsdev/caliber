import { useEffect, useId, useRef, useState } from "react";
import { ChevronDown, Layers, Loader2 } from "lucide-react";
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
  specLine: string;
  activeToneClass: string;
  hoverToneClass: string;
}

const SESSION_MODES: readonly ModeCardMeta[] = [
  {
    id: "focus",
    label: "Focus",
    shortLabel: "Focus",
    specLine: "High Perf · Awake · FPS Off",
    activeToneClass: "text-[var(--mode-focus)]",
    hoverToneClass:
      "group-hover:text-[var(--mode-focus)] group-focus-visible:text-[var(--mode-focus)]",
  },
  {
    id: "game",
    label: "Game",
    shortLabel: "Game",
    specLine: "High Perf · Awake · FPS On",
    activeToneClass: "text-[var(--mode-game)]",
    hoverToneClass:
      "group-hover:text-[var(--mode-game)] group-focus-visible:text-[var(--mode-game)]",
  },
  {
    id: "battery",
    label: "Battery",
    shortLabel: "Battery",
    specLine: "Power Saver · Awake Off",
    activeToneClass: "text-[var(--mode-battery)]",
    hoverToneClass:
      "group-hover:text-[var(--mode-battery)] group-focus-visible:text-[var(--mode-battery)]",
  },
  {
    id: "present",
    label: "Presentation",
    shortLabel: "Present",
    specLine: "Awake · Plan untouched",
    activeToneClass: "text-[var(--mode-present)]",
    hoverToneClass:
      "group-hover:text-[var(--mode-present)] group-focus-visible:text-[var(--mode-present)]",
  },
];

function modeMeta(mode: SessionModeId | null): ModeCardMeta | null {
  if (!mode) return null;
  return SESSION_MODES.find((m) => m.id === mode) ?? null;
}

/**
 * Shape-coded geometric reticle mark (WCAG 1.4.1 dual encoding: shape + tone).
 * Stays monochrome when idle; illuminates with the calibrated material tone on active or hover.
 */
function ModeReticleMark({
  mode,
  className,
}: {
  mode: SessionModeId;
  className?: string;
}) {
  return (
    <svg
      aria-hidden="true"
      viewBox="0 0 10 10"
      className={cn(
        "h-2.5 w-2.5 shrink-0 transition-colors duration-150",
        className,
      )}
    >
      {mode === "focus" ? (
        <rect x="2" y="2" width="6" height="6" rx="1" fill="currentColor" />
      ) : mode === "game" ? (
        <polygon points="5,1 9,5 5,9 1,5" fill="currentColor" />
      ) : mode === "battery" ? (
        <rect x="1" y="3" width="8" height="4" rx="2" fill="currentColor" />
      ) : (
        <circle cx="5" cy="5" r="3" fill="currentColor" />
      )}
    </svg>
  );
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
        className: "bg-[var(--signal-ok-soft)] text-[var(--signal-ok)]",
      };
    case "already_in_target":
      return {
        label: "In target",
        className: "bg-[var(--well)] text-[var(--ink-muted)]",
      };
    case "overridden":
      return {
        label: "Overridden",
        className: "bg-[var(--signal-info-soft)] text-[var(--signal-info)]",
      };
    case "skipped":
      return {
        label: "Skipped",
        className: "bg-[var(--signal-warn-soft)] text-[var(--signal-warn)]",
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
            className="flex items-start justify-between gap-3 px-3.5 py-2 text-xs"
          >
            <div className="min-w-0 space-y-0.5">
              <div className="flex items-center gap-1.5">
                <span className="font-medium text-[var(--ink-primary)]">
                  {knob.label}
                </span>
                <span className="truncate text-[var(--ink-muted)]">
                  {knob.targetSummary}
                </span>
              </div>
              {knob.detail ? (
                <p className="text-[var(--ink-muted)]">{knob.detail}</p>
              ) : null}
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
            : "border border-[var(--border-default)] bg-[var(--surface-raised)] text-[var(--ink-primary)] shadow-[var(--shadow-control)] hover:bg-[var(--surface-hover)]",
        )}
      >
        {busy ? (
          <Loader2 aria-hidden="true" className="h-3.5 w-3.5 animate-spin" />
        ) : session.status === "active" && activeMeta ? (
          <ModeReticleMark
            mode={activeMeta.id}
            className={activeMeta.activeToneClass}
          />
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
          className="absolute top-full right-0 z-50 mt-1.5 w-[356px] max-w-[calc(100vw-1.5rem)] overflow-hidden rounded-xl border border-[var(--border-default)] bg-[var(--surface-raised)] shadow-[var(--shadow-overlay)]"
        >
          {session.status === "active" && activeMeta ? (
            <div>
              <div className="flex items-center justify-between gap-3 px-3.5 py-3">
                <div className="min-w-0 space-y-0.5">
                  <div className="flex items-center gap-2">
                    <ModeReticleMark
                      mode={activeMeta.id}
                      className={activeMeta.activeToneClass}
                    />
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
                    (mode) => (
                      <button
                        key={mode.id}
                        type="button"
                        disabled={busy}
                        onClick={() => {
                          void onStartMode(mode.id);
                        }}
                        className="group caliber-pressable flex cursor-pointer items-center justify-center gap-1.5 rounded-lg border border-[var(--border-subtle)] bg-[var(--surface-raised)] px-2 py-1.5 text-xs font-medium text-[var(--ink-secondary)] hover:border-[var(--border-default)] hover:bg-[var(--surface-hover)] hover:text-[var(--ink-primary)] disabled:cursor-not-allowed disabled:opacity-50"
                      >
                        <ModeReticleMark
                          mode={mode.id}
                          className={cn(
                            "text-[var(--ink-muted)]",
                            mode.hoverToneClass,
                          )}
                        />
                        <span className="truncate">{mode.shortLabel}</span>
                      </button>
                    ),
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
              <div className="grid grid-cols-2 gap-px bg-[var(--border-subtle)]">
                {SESSION_MODES.map((mode) => {
                  const appCount = profiles?.[mode.id]?.tameApps.length ?? 0;
                  return (
                    <button
                      key={mode.id}
                      type="button"
                      disabled={busy}
                      onClick={() => {
                        void onStartMode(mode.id);
                      }}
                      className="group flex cursor-pointer flex-col justify-between gap-2 bg-[var(--surface-raised)] px-3.5 py-3 text-left transition-colors duration-150 hover:bg-[var(--surface-hover)] focus-visible:relative focus-visible:z-10 disabled:cursor-not-allowed disabled:opacity-50"
                    >
                      <span className="flex w-full items-center justify-between gap-1.5">
                        <span className="flex items-center gap-2">
                          <ModeReticleMark
                            mode={mode.id}
                            className={cn(
                              "text-[var(--ink-muted)]",
                              mode.hoverToneClass,
                            )}
                          />
                          <span className="text-[0.8125rem] font-medium text-[var(--ink-primary)]">
                            {mode.label}
                          </span>
                        </span>
                        {appCount > 0 ? (
                          <span className="rounded bg-[var(--well)] px-1.5 py-0.5 font-mono text-xs leading-none tabular-nums text-[var(--ink-muted)]">
                            +{appCount}
                          </span>
                        ) : null}
                      </span>
                      <span className="block text-xs leading-snug text-[var(--ink-muted)]">
                        {mode.specLine}
                      </span>
                    </button>
                  );
                })}
              </div>
            </div>
          )}
        </div>
      ) : null}
    </div>
  );
}
