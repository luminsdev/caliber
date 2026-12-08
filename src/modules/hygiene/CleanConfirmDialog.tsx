import { useState } from "react";
import { AlertTriangle, Trash2 } from "lucide-react";
import { formatBytes } from "@/shared/format";
import { ConfirmDialog } from "@/shared/ui/ConfirmDialog";

export interface CleanConfirmSummary {
  targetIds: string[];
  targetNames: string[];
  artifactPaths: string[];
  estimatedBytes: number;
}

export interface CleanConfirmDialogProps {
  summary: CleanConfirmSummary | null;
  busy: boolean;
  onCancel: () => void;
  onConfirm: (permanent: boolean) => void;
}

export function CleanConfirmDialog({
  summary,
  busy,
  onCancel,
  onConfirm,
}: CleanConfirmDialogProps) {
  const open = summary !== null;
  const [prevOpen, setPrevOpen] = useState(open);
  const [permanent, setPermanent] = useState(false);

  // Reset permanent mode only after the dialog closes so UI remains stable while busy.
  if (open !== prevOpen) {
    setPrevOpen(open);
    if (!open) {
      setPermanent(false);
    }
  }

  return (
    <ConfirmDialog
      open={open}
      title="Clean Selected Caches?"
      description={
        summary ? (
          <div className="space-y-1.5">
            <p>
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
              <p className="text-[var(--ink-muted)]">
                Targets: {summary.targetNames.join(", ")}
              </p>
            ) : null}
          </div>
        ) : undefined
      }
      icon={
        <Trash2
          aria-hidden="true"
          className="mt-0.5 h-5 w-5 shrink-0 text-[var(--accent)]"
        />
      }
      confirmLabel={
        permanent ? "Delete Permanently" : "Move to Recycle Bin"
      }
      busyLabel="Cleaning..."
      confirmTone={permanent ? "danger" : "primary"}
      busy={busy}
      onCancel={onCancel}
      onConfirm={() => onConfirm(permanent)}
    >
      <div className="rounded-lg border border-[var(--border-subtle)] bg-[var(--well)]/75 px-3 py-2.5 text-xs text-[var(--ink-secondary)]">
        {permanent ? (
          <span className="flex items-start gap-2 text-[var(--signal-warn)]">
            <AlertTriangle
              aria-hidden="true"
              className="mt-0.5 h-3.5 w-3.5 shrink-0"
            />
            <span>
              Permanent deletion is enabled. Files will bypass the Recycle Bin
              and cannot be undone.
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
    </ConfirmDialog>
  );
}
