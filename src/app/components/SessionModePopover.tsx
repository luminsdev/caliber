import { useEffect, useId, useRef, useState, type CSSProperties } from "react";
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
import { ModeReticleMark } from "./ModeReticleMark";
import {
  SESSION_MODES,
  formatBaselineRestore,
  modeMeta,
} from "./sessionModeMeta";

export interface SessionModePopoverProps {
  session: SessionState;
  profiles: SessionProfilesConfig | null;
  busy: boolean;
  onStartMode: (mode: SessionModeId) => Promise<boolean | void>;
  onEndSession: () => Promise<boolean | void>;
  onDismissRecovered: () => Promise<boolean | void>;
}

type PopoverElement = HTMLDivElement & {
  togglePopover?: () => boolean;
  hidePopover?: () => void;
};

function toAnchorIdent(reactId: string): string {
  return `--caliber-session-${reactId.replace(/[^a-zA-Z0-9_-]/g, "")}`;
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
              {knob.status !== "overridden" && knob.undoAction !== null ? (
                <p className="text-[var(--ink-muted)]">
                  Restores: {formatBaselineRestore(knob.undoAction)}
                </p>
              ) : null}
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
  const anchorName = toAnchorIdent(panelId);
  const containerRef = useRef<HTMLDivElement | null>(null);
  const triggerRef = useRef<HTMLButtonElement | null>(null);
  const popoverRef = useRef<PopoverElement | null>(null);
  const openRef = useRef(false);

  const supportsPopover =
    typeof HTMLElement !== "undefined" &&
    typeof (HTMLElement.prototype as PopoverElement).togglePopover === "function";

  useEffect(() => {
    openRef.current = open;
  }, [open]);

  const closePopover = (restoreFocus = false) => {
    const el = popoverRef.current;
    let wasOpen = openRef.current;
    if (el && supportsPopover) {
      try {
        wasOpen = el.matches(":popover-open");
        if (wasOpen && typeof el.hidePopover === "function") {
          el.hidePopover();
        }
      } catch {
        // Fallback cleanly when :popover-open selector is unsupported.
      }
    }
    openRef.current = false;
    setOpen(false);
    if (restoreFocus && wasOpen) {
      triggerRef.current?.focus();
    }
  };

  useEffect(() => {
    if (supportsPopover || !open) return;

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
  }, [open, supportsPopover]);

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

  const panelContent =
    session.status === "active" && activeMeta ? (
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
                  closePopover(true);
                }
              });
            }}
            className="caliber-pressable shrink-0 cursor-pointer rounded-lg bg-[var(--accent-solid)] px-3 py-1.5 text-xs font-medium text-[var(--accent-on-solid)] hover:bg-[var(--accent-solid-hover)] disabled:cursor-not-allowed disabled:opacity-50"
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
            {SESSION_MODES.filter((m) => m.id !== activeMeta.id).map((mode) => (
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
            ))}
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
            {restorableCount === 1 ? "setting" : "settings"} can be restored to
            your pre-session baseline.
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
                  closePopover(true);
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
                  closePopover(true);
                }
              });
            }}
            className="caliber-pressable cursor-pointer rounded-lg bg-[var(--accent-solid)] px-3 py-1.5 text-xs font-medium text-[var(--accent-on-solid)] hover:bg-[var(--accent-solid-hover)] disabled:cursor-not-allowed disabled:opacity-50"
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
    );

  return (
    <div ref={containerRef} className="caliber-no-drag relative">
      <button
        ref={triggerRef}
        type="button"
        popoverTarget={supportsPopover ? panelId : undefined}
        aria-expanded={open}
        aria-controls={supportsPopover || open ? panelId : undefined}
        aria-label={triggerAriaLabel}
        data-session-status={session.status}
        data-session-mode={session.mode ?? undefined}
        title="Session Modes (Focus, Game, Battery, Presentation)"
        style={
          supportsPopover
            ? ({ anchorName } as CSSProperties)
            : undefined
        }
        onClick={
          supportsPopover ? undefined : () => setOpen((prev) => !prev)
        }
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

      {supportsPopover ? (
        <div
          ref={popoverRef}
          id={panelId}
          popover="auto"
          aria-label="Session Modes"
          style={{ positionAnchor: anchorName } as CSSProperties}
          onToggle={(event) => {
            const toggleEvent = event.nativeEvent as Event & {
              newState?: string;
            };
            setOpen(toggleEvent.newState === "open");
          }}
          className="caliber-popover caliber-session-popover w-[356px] max-w-[calc(100vw-1.5rem)] overflow-hidden rounded-xl border border-[var(--border-default)] bg-[var(--surface-raised)] text-[var(--ink-primary)] shadow-[var(--shadow-overlay)]"
        >
          {panelContent}
        </div>
      ) : open ? (
        <div
          id={panelId}
          aria-label="Session Modes"
          className="absolute top-full right-0 z-50 mt-1.5 w-[356px] max-w-[calc(100vw-1.5rem)] overflow-hidden rounded-xl border border-[var(--border-default)] bg-[var(--surface-raised)] shadow-[var(--shadow-overlay)]"
        >
          {panelContent}
        </div>
      ) : null}
    </div>
  );
}
