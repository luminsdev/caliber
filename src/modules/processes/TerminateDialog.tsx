import { useEffect, useRef } from "react";
import { AlertTriangle } from "lucide-react";

export interface TerminateTarget {
  pid: number;
  name: string;
  creationTime: string | null;
  exePath: string | null;
  ports: number[];
}

export interface TerminateDialogProps {
  target: TerminateTarget | null;
  busy: boolean;
  onCancel: () => void;
  onConfirm: (target: TerminateTarget) => void;
}

export function TerminateDialog({
  target,
  busy,
  onCancel,
  onConfirm,
}: TerminateDialogProps) {
  const dialogRef = useRef<HTMLDialogElement | null>(null);

  useEffect(() => {
    const dialog = dialogRef.current;
    if (!dialog) return;
    if (target && !dialog.open) {
      if (typeof dialog.showModal === "function") {
        dialog.showModal();
      } else {
        dialog.setAttribute("open", "");
      }
    } else if (!target && dialog.open) {
      if (typeof dialog.close === "function") {
        dialog.close();
      } else {
        dialog.removeAttribute("open");
      }
    }
  }, [target]);

  return (
    <dialog
      ref={dialogRef}
      aria-labelledby="terminate-process-title"
      onCancel={(event) => {
        event.preventDefault();
        if (!busy) onCancel();
      }}
      className="caliber-dialog m-auto max-w-md rounded-2xl border border-[var(--border-default)] bg-[var(--surface)] p-5 text-[var(--ink-primary)] shadow-[var(--shadow-overlay)] backdrop:bg-black/55"
    >
      {target ? (
        <div className="space-y-3">
          <div className="flex items-start gap-3">
            <AlertTriangle
              aria-hidden="true"
              className="mt-0.5 h-5 w-5 shrink-0 text-[var(--signal-danger)]"
            />
            <div className="min-w-0 space-y-1.5">
              <h3
                id="terminate-process-title"
                className="text-sm font-semibold text-[var(--ink-primary)]"
              >
                Terminate {target.name}?
              </h3>
              <p className="text-xs leading-relaxed text-[var(--ink-secondary)]">
                This will immediately end{" "}
                <strong className="font-mono tabular-nums text-[var(--ink-primary)]">
                  PID {target.pid}
                </strong>
                . Any unsaved work in this process will be lost. This action is
                recorded in the Audit Log.
              </p>

              {target.ports.length > 0 ? (
                <p className="text-xs text-[var(--ink-secondary)]">
                  Listening ports:{" "}
                  <span className="font-mono tabular-nums text-[var(--ink-primary)]">
                    {target.ports.join(", ")}
                  </span>
                </p>
              ) : null}

              {target.exePath ? (
                <p
                  className="truncate rounded-md border border-[var(--border-subtle)] bg-[var(--well)] px-2 py-1 font-mono text-[0.6875rem] text-[var(--ink-muted)]"
                  title={target.exePath}
                >
                  {target.exePath}
                </p>
              ) : null}
            </div>
          </div>

          <div className="flex items-center justify-end gap-2 pt-2">
            <button
              type="button"
              disabled={busy}
              onClick={onCancel}
              className="caliber-pressable cursor-pointer rounded-lg border border-[var(--border-default)] bg-[var(--surface-raised)] px-3 py-1.5 text-xs font-medium text-[var(--ink-primary)] hover:bg-[var(--surface-hover)] disabled:opacity-50"
            >
              Cancel
            </button>
            <button
              type="button"
              disabled={busy}
              onClick={() => onConfirm(target)}
              className="caliber-pressable cursor-pointer rounded-lg bg-[var(--signal-danger)] px-3.5 py-1.5 text-xs font-medium text-white hover:brightness-110 disabled:opacity-50"
            >
              {busy ? "Terminating..." : "Terminate Process"}
            </button>
          </div>
        </div>
      ) : null}
    </dialog>
  );
}
