import { useEffect, useId, useRef, type FocusEvent } from "react";
import {
  AlertTriangle,
  CheckCircle2,
  Info,
  Loader2,
  RotateCcw,
  X,
} from "lucide-react";

export type ToastTone = "ok" | "info" | "warn";

export interface ToastNoticeProps {
  message: string | null;
  noticeKey?: number;
  tone?: ToastTone;
  details?: readonly string[];
  autoDismissMs?: number;
  regionLabel?: string;
  actionLabel?: string;
  actionBusy?: boolean;
  onAction?: () => void;
  onDismiss: () => void;
}

type DocumentWithAriaNotify = Document & {
  ariaNotify?: (announcement: string) => void;
};

type PopoverElement = HTMLDivElement & {
  showPopover?: () => void;
  hidePopover?: () => void;
};

export function ToastNotice({
  message,
  noticeKey,
  tone = "ok",
  details,
  autoDismissMs,
  regionLabel = "Notifications",
  actionLabel,
  actionBusy = false,
  onAction,
  onDismiss,
}: ToastNoticeProps) {
  const hasAction = Boolean(actionLabel && onAction);
  const hasDetails = Boolean(details && details.length > 0);
  const effectiveAutoDismissMs =
    autoDismissMs ?? (hasDetails ? 8000 : hasAction ? 6000 : 4000);
  const detailsText = hasDetails && details ? ` ${details.join(". ")}` : "";
  const announcement = message
    ? hasAction
      ? `${message}${detailsText} Actions available.`
      : `${message}${detailsText}`
    : "";

  const popoverId = useId();
  const popoverRef = useRef<PopoverElement | null>(null);
  const hoveredRef = useRef(false);
  const focusedRef = useRef(false);
  const actionBusyRef = useRef(actionBusy);
  const timerRef = useRef<number | null>(null);
  const onDismissRef = useRef(onDismiss);

  useEffect(() => {
    onDismissRef.current = onDismiss;
  }, [onDismiss]);

  useEffect(() => {
    actionBusyRef.current = actionBusy;
  }, [actionBusy]);

  useEffect(() => {
    const el = popoverRef.current;
    if (!el) return;

    if (message) {
      try {
        if (
          typeof el.showPopover === "function" &&
          !el.matches(":popover-open")
        ) {
          el.showPopover();
        }
      } catch {
        // Fallback cleanly in environments without native Popover Top-Layer support.
      }

      const doc = document as DocumentWithAriaNotify;
      if (typeof doc.ariaNotify === "function") {
        doc.ariaNotify(announcement);
      }
    } else {
      try {
        if (
          typeof el.hidePopover === "function" &&
          el.matches(":popover-open")
        ) {
          el.hidePopover();
        }
      } catch {
        // Ignore when already closed or unsupported.
      }
    }
  }, [message, noticeKey, announcement]);

  useEffect(() => {
    hoveredRef.current = false;
    focusedRef.current = false;
  }, [message, noticeKey]);

  useEffect(() => {
    if (timerRef.current !== null) {
      window.clearTimeout(timerRef.current);
      timerRef.current = null;
    }

    if (!message || effectiveAutoDismissMs <= 0 || actionBusy) return;

    timerRef.current = window.setTimeout(() => {
      if (!hoveredRef.current && !focusedRef.current && !actionBusyRef.current) {
        onDismissRef.current();
      }
    }, effectiveAutoDismissMs);

    return () => {
      if (timerRef.current !== null) {
        window.clearTimeout(timerRef.current);
        timerRef.current = null;
      }
    };
  }, [message, noticeKey, effectiveAutoDismissMs, actionBusy]);

  const clearTimer = () => {
    if (timerRef.current !== null) {
      window.clearTimeout(timerRef.current);
      timerRef.current = null;
    }
  };

  const scheduleResume = () => {
    if (!message || effectiveAutoDismissMs <= 0 || actionBusyRef.current) return;
    if (hoveredRef.current || focusedRef.current) return;
    clearTimer();
    timerRef.current = window.setTimeout(() => {
      if (!hoveredRef.current && !focusedRef.current && !actionBusyRef.current) {
        onDismissRef.current();
      }
    }, effectiveAutoDismissMs);
  };

  const handleMouseEnter = () => {
    hoveredRef.current = true;
    clearTimer();
  };

  const handleMouseLeave = () => {
    hoveredRef.current = false;
    scheduleResume();
  };

  const handleFocus = () => {
    focusedRef.current = true;
    clearTimer();
  };

  const handleBlur = (event: FocusEvent<HTMLDivElement>) => {
    if (event.currentTarget.contains(event.relatedTarget as Node | null)) {
      return;
    }
    focusedRef.current = false;
    scheduleResume();
  };

  const handleManualDismiss = () => {
    hoveredRef.current = false;
    focusedRef.current = false;
    clearTimer();
    onDismissRef.current();
  };

  const supportsPopover =
    typeof HTMLElement !== "undefined" &&
    typeof (HTMLElement.prototype as PopoverElement).showPopover === "function";

  const Icon =
    tone === "warn" ? AlertTriangle : tone === "info" ? Info : CheckCircle2;
  const iconToneClass =
    tone === "warn"
      ? "text-[var(--signal-warn)]"
      : tone === "info"
        ? "text-[var(--signal-info)]"
        : "text-[var(--signal-ok)]";

  return (
    <>
      <div
        role="region"
        aria-label={regionLabel}
        className="pointer-events-none"
      >
        <div
          ref={popoverRef}
          id={popoverId}
          popover={supportsPopover ? "manual" : undefined}
          data-open={message ? "true" : "false"}
          onMouseEnter={handleMouseEnter}
          onMouseLeave={handleMouseLeave}
          onFocus={handleFocus}
          onBlur={handleBlur}
          className={`caliber-toast pointer-events-auto m-0 max-w-[min(480px,calc(100vw-2.5rem))] rounded-xl bg-[var(--surface-raised)] px-3.5 py-2.5 text-[0.8125rem] text-[var(--ink-primary)] shadow-[var(--shadow-overlay)] ${
            !supportsPopover
              ? message
                ? "fixed right-5 bottom-5 z-50"
                : "hidden"
              : ""
          }`}
        >
          {message ? (
            <div className="flex items-start justify-between gap-3">
              <div className="flex min-w-0 items-start gap-2.5">
                <Icon
                  aria-hidden="true"
                  className={`mt-0.5 h-4 w-4 shrink-0 ${iconToneClass}`}
                />
                <div className="min-w-0 space-y-1">
                  <span className="block leading-snug">{message}</span>
                  {hasDetails && details ? (
                    <ul className="list-disc space-y-0.5 pl-4 text-xs leading-snug text-[var(--ink-secondary)]">
                      {details.map((detail, idx) => (
                        <li key={idx} className="break-words">
                          {detail}
                        </li>
                      ))}
                    </ul>
                  ) : null}
                </div>
              </div>
              <div className="flex shrink-0 items-center gap-1.5">
                {hasAction ? (
                  <button
                    type="button"
                    disabled={actionBusy}
                    onClick={onAction}
                    className="caliber-pressable inline-flex cursor-pointer items-center gap-1 rounded-md border border-[var(--border-default)] bg-[var(--surface)] px-2.5 py-1 text-xs font-medium text-[var(--ink-primary)] hover:border-[var(--border-strong)] hover:bg-[var(--surface-hover)] disabled:cursor-not-allowed disabled:opacity-60"
                  >
                    {actionBusy ? (
                      <Loader2
                        aria-hidden="true"
                        className="h-3 w-3 animate-spin"
                      />
                    ) : (
                      <RotateCcw aria-hidden="true" className="h-3 w-3" />
                    )}
                    <span>{actionBusy ? "Undoing..." : actionLabel}</span>
                  </button>
                ) : null}
                <button
                  type="button"
                  aria-label="Dismiss notification"
                  onClick={handleManualDismiss}
                  className="caliber-pressable inline-flex h-6 w-6 shrink-0 cursor-pointer items-center justify-center rounded-md text-[var(--ink-muted)] hover:bg-[var(--surface-hover)] hover:text-[var(--ink-primary)]"
                >
                  <X aria-hidden="true" className="h-3.5 w-3.5" />
                </button>
              </div>
            </div>
          ) : null}
        </div>
      </div>

      {/* Persistent ARIA live region fallback for screen readers */}
      <div aria-live="polite" aria-atomic="true" className="sr-only">
        {announcement}
      </div>
    </>
  );
}
