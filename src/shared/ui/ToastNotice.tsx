import { useEffect, useId, useRef, type FocusEvent } from "react";
import { CheckCircle2, Info, X } from "lucide-react";

export type ToastTone = "ok" | "info";

export interface ToastNoticeProps {
  message: string | null;
  noticeKey?: number;
  tone?: ToastTone;
  autoDismissMs?: number;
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
  autoDismissMs = 4000,
  onDismiss,
}: ToastNoticeProps) {
  const popoverId = useId();
  const popoverRef = useRef<PopoverElement | null>(null);
  const hoveredRef = useRef(false);
  const focusedRef = useRef(false);
  const timerRef = useRef<number | null>(null);
  const onDismissRef = useRef(onDismiss);

  useEffect(() => {
    onDismissRef.current = onDismiss;
  }, [onDismiss]);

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
        doc.ariaNotify(message);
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
  }, [message, noticeKey]);

  useEffect(() => {
    hoveredRef.current = false;
    focusedRef.current = false;

    if (timerRef.current !== null) {
      window.clearTimeout(timerRef.current);
      timerRef.current = null;
    }

    if (!message || autoDismissMs <= 0) return;

    timerRef.current = window.setTimeout(() => {
      if (!hoveredRef.current && !focusedRef.current) {
        onDismissRef.current();
      }
    }, autoDismissMs);

    return () => {
      if (timerRef.current !== null) {
        window.clearTimeout(timerRef.current);
        timerRef.current = null;
      }
    };
  }, [message, noticeKey, autoDismissMs]);

  const clearTimer = () => {
    if (timerRef.current !== null) {
      window.clearTimeout(timerRef.current);
      timerRef.current = null;
    }
  };

  const scheduleResume = () => {
    if (!message || autoDismissMs <= 0) return;
    if (hoveredRef.current || focusedRef.current) return;
    clearTimer();
    timerRef.current = window.setTimeout(() => {
      if (!hoveredRef.current && !focusedRef.current) {
        onDismissRef.current();
      }
    }, autoDismissMs);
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

  const Icon = tone === "info" ? Info : CheckCircle2;
  const iconToneClass =
    tone === "info" ? "text-[var(--signal-info)]" : "text-[var(--signal-ok)]";

  return (
    <>
      <div
        role="region"
        aria-label="Notifications"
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
          className={`caliber-toast pointer-events-auto m-0 max-w-[420px] rounded-xl bg-[var(--surface-raised)] px-3.5 py-2.5 text-[0.8125rem] text-[var(--ink-primary)] shadow-[var(--shadow-overlay)] ${
            !supportsPopover
              ? message
                ? "fixed right-5 bottom-5 z-50"
                : "hidden"
              : ""
          }`}
        >
          {message ? (
            <div className="flex items-center justify-between gap-3">
              <div className="flex min-w-0 items-center gap-2.5">
                <Icon
                  aria-hidden="true"
                  className={`h-4 w-4 shrink-0 ${iconToneClass}`}
                />
                <span className="min-w-0 leading-snug">{message}</span>
              </div>
              <button
                type="button"
                aria-label="Dismiss notification"
                onClick={handleManualDismiss}
                className="caliber-pressable inline-flex h-6 w-6 shrink-0 cursor-pointer items-center justify-center rounded-md text-[var(--ink-muted)] hover:bg-[var(--surface-hover)] hover:text-[var(--ink-primary)]"
              >
                <X aria-hidden="true" className="h-3.5 w-3.5" />
              </button>
            </div>
          ) : null}
        </div>
      </div>

      {/* Persistent ARIA live region fallback for screen readers */}
      <div aria-live="polite" aria-atomic="true" className="sr-only">
        {message ?? ""}
      </div>
    </>
  );
}
