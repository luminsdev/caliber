import { useEffect, useId, useRef, type ReactNode } from "react";
import { AlertTriangle } from "lucide-react";
import { cn } from "./cn";

export type ConfirmTone = "danger" | "primary";

export interface ConfirmDialogProps {
  open: boolean;
  title: string;
  description?: ReactNode;
  confirmLabel: string;
  busyLabel?: string;
  cancelLabel?: string;
  confirmTone?: ConfirmTone;
  confirmDisabled?: boolean;
  icon?: ReactNode;
  busy?: boolean;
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
  confirmTone = "danger",
  confirmDisabled = false,
  icon,
  busy = false,
  onConfirm,
  onCancel,
  children,
  className,
}: ConfirmDialogProps) {
  const titleId = useId();
  const descriptionId = useId();
  const dialogRef = useRef<HTMLDialogElement | null>(null);
  const cancelButtonRef = useRef<HTMLButtonElement | null>(null);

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
      if (confirmTone === "danger") {
        cancelButtonRef.current?.focus();
      }
    } else if (!open && isOpen) {
      if (typeof dialog.close === "function") {
        dialog.close();
      } else {
        dialog.removeAttribute("open");
      }
    }
  }, [open, confirmTone]);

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
      className={cn(
        "caliber-dialog m-auto w-[min(28rem,calc(100vw-2rem))] max-w-md rounded-2xl border border-[var(--border-default)] bg-[var(--surface)] p-5 text-[var(--ink-primary)] shadow-[var(--shadow-overlay)]",
        className,
      )}
    >
      {open ? (
        <div className="space-y-3.5">
          <div className="flex items-start gap-3">
            {resolvedIcon}
            <div className="min-w-0 flex-1 space-y-1.5">
              <h2
                id={titleId}
                className="text-[0.9375rem] font-semibold text-[var(--ink-primary)]"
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

          <div className="flex items-center justify-end gap-2 pt-1">
            <button
              ref={cancelButtonRef}
              type="button"
              disabled={busy}
              onClick={onCancel}
              className="caliber-pressable cursor-pointer rounded-lg border border-[var(--border-default)] bg-[var(--surface-raised)] px-3 py-1.5 text-[0.8125rem] font-medium text-[var(--ink-primary)] hover:bg-[var(--surface-hover)] disabled:cursor-not-allowed disabled:opacity-50"
            >
              {cancelLabel}
            </button>
            <button
              type="button"
              disabled={busy || confirmDisabled}
              onClick={onConfirm}
              className={cn(
                "caliber-pressable cursor-pointer rounded-lg px-3.5 py-1.5 text-[0.8125rem] font-medium text-[var(--accent-on-solid)] disabled:cursor-not-allowed disabled:opacity-50",
                confirmTone === "danger"
                  ? "bg-[var(--signal-danger-solid)] hover:bg-[var(--signal-danger-solid-hover)]"
                  : "bg-[var(--accent-solid)] hover:bg-[var(--accent-solid-hover)]",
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
