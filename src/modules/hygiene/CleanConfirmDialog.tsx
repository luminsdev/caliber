import { useEffect, useRef, useState } from "react";
import { AlertTriangle, Trash2 } from "lucide-react";

export interface CleanConfirmSummary {
  targetIds: string[];
  targetNames: string[];
  artifactPaths: string[];
  estimatedBytes: number;
}

export interface CleanConfirmDialogProps {
  summary: CleanConfirmSummary | null;
  busy: boolean;
  formatBytes: (bytes: number | null) => string;
  onCancel: () => void;
  onConfirm: (permanent: boolean) => void;
}

export function CleanConfirmDialog({
  summary,
  busy,
  formatBytes,
  onCancel,
  onConfirm,
}: CleanConfirmDialogProps) {
  const [permanent, setPermanent] = useState(false);
  const dialogRef = useRef<HTMLDialogElement | null>(null);

  useEffect(() => {
    const dialog = dialogRef.current;
    if (!dialog) return;
    if (summary && !dialog.open) {
      if (typeof dialog.showModal === "function") {
        dialog.showModal();
      } else {
        dialog.setAttribute("open", "");
      }
    } else if (!summary && dialog.open) {
      if (typeof dialog.close === "function") {
        dialog.close();
      } else {
        dialog.removeAttribute("open");
      }
    }
  }, [summary]);

  const handleClose = () => {
    setPermanent(false);
    onCancel();
  };

  return (
    <dialog
      ref={dialogRef}
      aria-labelledby="clean-confirm-title"
      onCancel={(event) => {
        event.preventDefault();
        if (!busy) handleClose();
      }}
      className="caliber-dialog m-auto max-w-md rounded-2xl border border-[var(--border-default)] bg-[var(--surface)] p-5 text-[var(--ink-primary)] shadow-[var(--shadow-overlay)] backdrop:bg-black/55"
    >
      {summary ? (
        <div className="space-y-3.5">
          <div className="flex items-start gap-3">
            <Trash2
              aria-hidden="true"
              className="mt-0.5 h-5 w-5 shrink-0 text-[var(--accent)]"
            />
            <div className="min-w-0 space-y-1.5">
              <h3
                id="clean-confirm-title"
                className="text-sm font-semibold text-[var(--ink-primary)]"
              >
                Clean Selected Caches?
              </h3>
              <p className="text-xs leading-relaxed text-[var(--ink-secondary)]">
                Estimated reclaimable space:{" "}
                <strong className="font-mono tabular-nums text-[var(--ink-primary)]">
                  {formatBytes(summary.estimatedBytes)}
                </strong>{" "}
                across{" "}
                <strong className="tabular-nums text-[var(--ink-primary)]">
                  {summary.targetIds.length}
                </strong>{" "}
                cache target(s) and{" "}
                <strong className="tabular-nums text-[var(--ink-primary)]">
                  {summary.artifactPaths.length}
                </strong>{" "}
                stale project folder(s).
              </p>

              {summary.targetNames.length > 0 ? (
                <p className="text-xs text-[var(--ink-muted)]">
                  Targets: {summary.targetNames.join(", ")}
                </p>
              ) : null}
            </div>
          </div>

          <div className="rounded-lg border border-[var(--border-subtle)] bg-[var(--well)]/75 px-3 py-2.5 text-xs text-[var(--ink-secondary)]">
            {permanent ? (
              <span className="flex items-start gap-2 text-[var(--signal-warn)]">
                <AlertTriangle
                  aria-hidden="true"
                  className="mt-0.5 h-3.5 w-3.5 shrink-0"
                />
                <span>
                  Permanent deletion is enabled. Files will bypass the Recycle
                  Bin and cannot be undone.
                </span>
              </span>
            ) : (
              <span>
                Safe default: items are sent to the{" "}
                <strong className="text-[var(--ink-primary)]">
                  Windows Recycle Bin
                </strong>{" "}
                and logged in the Audit Log.
              </span>
            )}
          </div>

          <label className="flex cursor-pointer items-center gap-2 text-xs text-[var(--ink-secondary)]">
            <input
              type="checkbox"
              checked={permanent}
              disabled={busy}
              onChange={(event) => setPermanent(event.target.checked)}
              className="h-3.5 w-3.5 rounded border-[var(--border-default)] accent-[var(--signal-danger)]"
            />
            <span>Bypass Recycle Bin and delete permanently</span>
          </label>

          <div className="flex items-center justify-end gap-2 pt-1">
            <button
              type="button"
              disabled={busy}
              onClick={handleClose}
              className="caliber-pressable cursor-pointer rounded-lg border border-[var(--border-default)] bg-[var(--surface-raised)] px-3 py-1.5 text-xs font-medium text-[var(--ink-primary)] hover:bg-[var(--surface-hover)] disabled:opacity-50"
            >
              Cancel
            </button>
            <button
              type="button"
              disabled={busy}
              onClick={() => {
                const mode = permanent;
                setPermanent(false);
                onConfirm(mode);
              }}
              className={
                permanent
                  ? "caliber-pressable cursor-pointer rounded-lg bg-[var(--signal-danger)] px-3.5 py-1.5 text-xs font-medium text-white hover:brightness-110 disabled:opacity-50"
                  : "caliber-pressable cursor-pointer rounded-lg bg-[var(--accent-solid)] px-3.5 py-1.5 text-xs font-medium text-white hover:brightness-110 disabled:opacity-50"
              }
            >
              {busy
                ? "Cleaning..."
                : permanent
                  ? "Delete Permanently"
                  : "Move to Recycle Bin"}
            </button>
          </div>
        </div>
      ) : null}
    </dialog>
  );
}
