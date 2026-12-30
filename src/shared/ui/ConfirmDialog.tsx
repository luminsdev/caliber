import { useEffect, useId, useRef, useState, type ReactNode } from "react";
import { AlertTriangle } from "lucide-react";
import type { AppError } from "@/shared/ipc";
import { cn } from "./cn";
import { ErrorBanner } from "./ErrorBanner";
import {
  TOP_LAYER_EXIT_FALLBACK_MS,
  supportsTopLayerExitTransition,
} from "./topLayerTransition";

export type ConfirmTone = "danger" | "primary" | "neutral";

const CONFIRM_TONE_CLASS: Record<ConfirmTone, string> = {
  danger:
    "bg-[var(--signal-danger-solid)] text-[var(--signal-danger-on-solid)] hover:bg-[var(--signal-danger-solid-hover)]",
  primary:
    "bg-[var(--accent-solid)] text-[var(--accent-on-solid)] hover:bg-[var(--accent-solid-hover)]",
  neutral:
    "bg-[var(--fill)] text-[var(--ink-primary)] hover:bg-[var(--fill-hover)]",
};

export interface ConfirmDialogProps {
  open: boolean;
  title: string;
  description?: ReactNode;
  confirmLabel: string;
  busyLabel?: string;
  /** `null` hides the button. Escape and the backdrop still cancel. */
  cancelLabel?: string | null;
  /** A destructive alternative to the confirm button. */
  secondaryAction?: { label: string; onClick: () => void };
  confirmTone?: ConfirmTone;
  confirmDisabled?: boolean;
  icon?: ReactNode;
  busy?: boolean;
  error?: AppError | null;
  onDismissError?: () => void;
  onConfirm: () => void;
  onCancel: () => void;
  children?: ReactNode;
  className?: string;
}

export function ConfirmDialog({
  open,
  title,
  description,
  confirmLabel,
  busyLabel,
  cancelLabel = "Cancel",
  secondaryAction,
  confirmTone = "danger",
  confirmDisabled = false,
  icon,
  busy = false,
  error = null,
  onDismissError,
  onConfirm,
  onCancel,
  children,
  className,
}: ConfirmDialogProps) {
  const titleId = useId();
  const descriptionId = useId();
  const dialogRef = useRef<HTMLDialogElement | null>(null);
  const cancelButtonRef = useRef<HTMLButtonElement | null>(null);
  const confirmButtonRef = useRef<HTMLButtonElement | null>(null);
  const wasBusyRef = useRef(busy);
  const [prevOpen, setPrevOpen] = useState(open);
  const [exiting, setExiting] = useState(false);

  if (open !== prevOpen) {
    setPrevOpen(open);
    if (open) {
      setExiting(false);
    } else if (supportsTopLayerExitTransition()) {
      setExiting(true);
    }
  }

  useEffect(() => {
    const dialog = dialogRef.current;
    if (!dialog) return;

    const isOpen = dialog.open || dialog.hasAttribute("open");
    if (open && !isOpen) {
      if (typeof dialog.showModal === "function") {
        dialog.showModal();
      } else {
        dialog.setAttribute("open", "");
      }
      cancelButtonRef.current?.focus();
    } else if (!open && isOpen) {
      if (typeof dialog.close === "function") {
        dialog.close();
      } else {
        dialog.removeAttribute("open");
      }
    }
  }, [open]);

  // Buttons are disabled while busy, so the one that started the work loses focus.
  useEffect(() => {
    const finishedWork = wasBusyRef.current && !busy;
    wasBusyRef.current = busy;
    if (
      open &&
      finishedWork &&
      !dialogRef.current?.contains(document.activeElement)
    ) {
      (cancelButtonRef.current ?? confirmButtonRef.current)?.focus();
    }
  }, [open, busy]);

  useEffect(() => {
    if (open || !exiting) return;
    const dialog = dialogRef.current;
    if (!dialog) return;

    let finished = false;
    const finishExit = () => {
      if (finished) return;
      finished = true;
      setExiting(false);
    };

    const handleTransitionEnd = (event: TransitionEvent) => {
      if (
        event.target === dialog &&
        (event.propertyName === "opacity" || event.propertyName === "display")
      ) {
        finishExit();
      }
    };

    dialog.addEventListener("transitionend", handleTransitionEnd);
    const timer = window.setTimeout(finishExit, TOP_LAYER_EXIT_FALLBACK_MS);
    return () => {
      dialog.removeEventListener("transitionend", handleTransitionEnd);
      window.clearTimeout(timer);
    };
  }, [open, exiting]);

  const showBody = open || exiting;
  const bodyInert = !open && exiting;

  const resolvedIcon =
    icon === undefined ? (
      <AlertTriangle
        aria-hidden="true"
        className={cn(
          "mt-0.5 h-5 w-5 shrink-0",
          confirmTone === "danger"
            ? "text-[var(--signal-danger)]"
            : "text-[var(--accent)]",
        )}
      />
    ) : (
      icon
    );

  return (
    <dialog
      ref={dialogRef}
      aria-labelledby={titleId}
      aria-describedby={description ? descriptionId : undefined}
      onCancel={(event) => {
        event.preventDefault();
        if (!busy) {
          onCancel();
        }
      }}
      onClick={(event) => {
        if (event.target === dialogRef.current && !busy) {
          onCancel();
        }
      }}
      className={cn(
        "caliber-dialog m-auto w-[min(28rem,calc(100vw-2rem))] max-w-md rounded-xl border-0 bg-[var(--surface-raised)] p-0 text-[var(--ink-primary)] shadow-[var(--shadow-overlay)]",
        className,
      )}
    >
      {showBody ? (
        <div
          inert={bodyInert || undefined}
          className="space-y-3.5 p-5"
        >
          <div className="flex items-start gap-3">
            {resolvedIcon}
            <div className="min-w-0 flex-1 space-y-1.5">
              <h2
                id={titleId}
                className="text-[1rem] font-semibold tracking-[-0.01em] text-[var(--ink-primary)]"
              >
                {title}
              </h2>
              {description ? (
                <div
                  id={descriptionId}
                  className="text-[0.8125rem] leading-relaxed text-[var(--ink-secondary)]"
                >
                  {description}
                </div>
              ) : null}
            </div>
          </div>

          {children}

          {error ? (
            onDismissError ? (
              <ErrorBanner
                error={error}
                onDismiss={onDismissError}
                dismissLabel="Dismiss error"
              />
            ) : (
              <div
                role="alert"
                className="rounded-xl forced-colors:border bg-[var(--signal-danger-soft)] px-4 py-2.5 text-[0.8125rem] text-[var(--signal-danger)]"
              >
                <span className="min-w-0 break-words">
                  {error.message} <code className="font-mono">({error.code})</code>
                </span>
              </div>
            )
          ) : null}

          <div className="flex items-center justify-end gap-2 pt-1">
            {cancelLabel !== null ? (
              <button
                ref={cancelButtonRef}
                type="button"
                disabled={busy}
                onClick={onCancel}
                className="caliber-pressable cursor-pointer rounded-lg bg-[var(--fill)] px-3 py-1.5 text-[0.8125rem] font-medium text-[var(--ink-primary)] hover:bg-[var(--fill-hover)] disabled:cursor-not-allowed disabled:opacity-50"
              >
                {cancelLabel}
              </button>
            ) : null}
            {secondaryAction ? (
              <button
                type="button"
                disabled={busy}
                onClick={secondaryAction.onClick}
                className="caliber-pressable cursor-pointer rounded-lg bg-[var(--fill)] px-3 py-1.5 text-[0.8125rem] font-medium text-[var(--signal-danger)] hover:bg-[var(--signal-danger-soft)] disabled:cursor-not-allowed disabled:opacity-50"
              >
                {secondaryAction.label}
              </button>
            ) : null}
            <button
              ref={confirmButtonRef}
              type="button"
              disabled={busy || confirmDisabled}
              onClick={onConfirm}
              className={cn(
                "caliber-pressable cursor-pointer rounded-lg px-3.5 py-1.5 text-[0.8125rem] font-medium disabled:cursor-not-allowed disabled:opacity-50",
                CONFIRM_TONE_CLASS[confirmTone],
              )}
            >
              {busy && busyLabel ? busyLabel : confirmLabel}
            </button>
          </div>
        </div>
      ) : null}
    </dialog>
  );
}
