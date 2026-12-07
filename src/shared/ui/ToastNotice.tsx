import { useEffect, useId, useRef } from "react";
import { CheckCircle2, Info, X } from "lucide-react";

export type ToastTone = "ok" | "info";

export interface ToastNoticeProps {
  message: string | null;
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
  tone = "ok",
  autoDismissMs = 4000,
  onDismiss,
}: ToastNoticeProps) {
  const popoverId = useId();
  const popoverRef = useRef<PopoverElement | null>(null);
  const pausedRef = useRef(false);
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
  }, [message]);

  useEffect(() => {
    if (!message || autoDismissMs <= 0) return;

    const schedule = () => {
      if (timerRef.current !== null) {
        window.clearTimeout(timerRef.current);
      }
      timerRef.current = window.setTimeout(() => {
        if (!pausedRef.current) {
          onDismissRef.current();
        }
      }, autoDismissMs);
    };

    schedule();
    return () => {
      if (timerRef.current !== null) {
        window.clearTimeout(timerRef.current);
        timerRef.current = null;
      }
    };
  }, [message, autoDismissMs]);

  const pauseDismiss = () => {
    pausedRef.current = true;
    if (timerRef.current !== null) {
      window.clearTimeout(timerRef.current);
      timerRef.current = null;
    }
  };

  const resumeDismiss = () => {
    pausedRef.current = false;
    if (message && autoDismissMs > 0) {
      if (timerRef.current !== null) {
        window.clearTimeout(timerRef.current);
      }
      timerRef.current = window.setTimeout(() => {
        if (!pausedRef.current) {
          onDismissRef.current();
        }
      }, 1800);
    }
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
          onMouseEnter={pauseDismiss}
          onMouseLeave={resumeDismiss}
          onFocus={pauseDismiss}
          onBlur={resumeDismiss}
          className={`caliber-toast pointer-events-auto m-0 max-w-[420px] rounded-xl bg-[var(--surface-raised)] px-3.5 py-2.5 text-xs text-[var(--ink-primary)] shadow-[var(--shadow-overlay)] ${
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
                onClick={onDismiss}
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
