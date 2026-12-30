import { useState } from "react";
import { AlertTriangle, Info, Trash2 } from "lucide-react";
import { formatBytes } from "@/shared/format";
import type { AppError } from "@/shared/ipc";
import { ConfirmDialog } from "@/shared/ui/ConfirmDialog";

const ONE_GIB_BYTES = 1_073_741_824;

export interface CleanConfirmSummary {
  targetIds: string[];
  targetNames: string[];
  artifactPaths: string[];
  activeArtifactCount?: number;
  activeArtifactPaths?: string[];
  sharedArtifactPaths?: string[];
  suggestPnpmPrune?: boolean;
  estimatedBytes: number;
}

export interface CleanConfirmDialogProps {
  summary: CleanConfirmSummary | null;
  busy: boolean;
  error?: AppError | null;
  onDismissError?: () => void;
  onCancel: () => void;
  onConfirm: (permanent: boolean) => void;
}

export function CleanConfirmDialog({
  summary,
  busy,
  error = null,
  onDismissError,
  onCancel,
  onConfirm,
}: CleanConfirmDialogProps) {
  const open = summary !== null;
  const [prevOpen, setPrevOpen] = useState(open);
  const [lastSummary, setLastSummary] = useState<CleanConfirmSummary | null>(
    summary,
  );
  const [permanent, setPermanent] = useState(false);

  if (summary !== null && summary !== lastSummary) {
    setLastSummary(summary);
  }

  // Reset permanent mode on the next open edge so closing a destructive dialog never flashes tones mid-exit.
  if (open !== prevOpen) {
    setPrevOpen(open);
    if (open) {
      setPermanent(false);
    }
  }

  const displaySummary = summary ?? lastSummary;
  const activeArtifactCount = displaySummary?.activeArtifactCount ?? 0;
  const sharedArtifactPathSet = new Set(
    displaySummary?.sharedArtifactPaths ?? [],
  );
  const sharedArtifactCount = sharedArtifactPathSet.size;
  const activeArtifactPathSet = new Set(
    displaySummary?.activeArtifactPaths ?? [],
  );
  const showRecycleBinSpaceNote =
    !permanent &&
    displaySummary !== null &&
    (displaySummary.estimatedBytes >= ONE_GIB_BYTES ||
      displaySummary.artifactPaths.length > 0);

  return (
    <ConfirmDialog
      open={open}
      title={
        permanent
          ? "Permanently Delete Selected Items?"
          : "Clean Selected Caches?"
      }
      description={
        displaySummary ? (
          <div className="space-y-1.5">
            <p>
              Estimated reclaimable space:{" "}
              <strong className="font-mono tabular-nums text-[var(--ink-primary)]">
                {formatBytes(displaySummary.estimatedBytes)}
              </strong>{" "}
              across{" "}
              <strong className="tabular-nums text-[var(--ink-primary)]">
                {displaySummary.targetIds.length}
              </strong>{" "}
              cache target(s) and{" "}
              <strong className="tabular-nums text-[var(--ink-primary)]">
                {displaySummary.artifactPaths.length}
              </strong>{" "}
              project folder(s).
            </p>
            {activeArtifactCount > 0 ? (
              <p className="font-medium tabular-nums text-[var(--signal-warn)]">
                Includes {activeArtifactCount} active project folder(s) modified
                recently.
              </p>
            ) : null}
            {sharedArtifactCount > 0 ? (
              <p className="tabular-nums">
                {sharedArtifactCount} selected{" "}
                {sharedArtifactCount === 1
                  ? "folder shares its files through hard links and is"
                  : "folders share their files through hard links and are"}{" "}
                not counted.
                {displaySummary.suggestPnpmPrune ? (
                  <>
                    {" "}
                    To free unused files,{" "}
                    {permanent ? "run" : "empty the Recycle Bin, then run"}{" "}
                    <code className="font-mono text-[var(--ink-primary)]">
                      pnpm store prune
                    </code>
                    .
                  </>
                ) : null}
              </p>
            ) : null}
            {displaySummary.targetNames.length > 0 ? (
              <p className="text-[var(--ink-muted)]">
                Targets: {displaySummary.targetNames.join(", ")}
              </p>
            ) : null}
          </div>
        ) : undefined
      }
      icon={
        permanent ? (
          <AlertTriangle
            aria-hidden="true"
            className="mt-0.5 h-5 w-5 shrink-0 text-[var(--signal-danger)]"
          />
        ) : (
          <Trash2
            aria-hidden="true"
            className="mt-0.5 h-5 w-5 shrink-0 text-[var(--ink-secondary)]"
          />
        )
      }
      confirmLabel={
        permanent ? "Delete Permanently" : "Move to Recycle Bin"
      }
      busyLabel="Cleaning..."
      confirmTone={permanent ? "danger" : "primary"}
      busy={busy}
      error={error}
      onDismissError={onDismissError}
      onCancel={onCancel}
      onConfirm={() => onConfirm(permanent)}
    >
      {displaySummary && displaySummary.artifactPaths.length > 0 ? (
        <div className="space-y-1.5">
          <p className="text-xs font-medium text-[var(--ink-secondary)]">
            Project folders ({displaySummary.artifactPaths.length})
          </p>
          <ul className="caliber-scroll max-h-32 divide-y divide-[var(--border-subtle)] overflow-y-auto rounded-lg border border-[var(--border-subtle)] bg-[var(--well)] px-2.5 py-1 font-mono text-xs text-[var(--ink-primary)]">
            {displaySummary.artifactPaths.map((artifactPath) => {
              const isActive = activeArtifactPathSet.has(artifactPath);
              const isShared = sharedArtifactPathSet.has(artifactPath);
              return (
                <li
                  key={artifactPath}
                  className="flex items-center justify-between gap-2 py-1.5"
                >
                  <span className="min-w-0 flex-1 truncate" title={artifactPath}>
                    {artifactPath}
                  </span>
                  {isShared ? (
                    <span className="shrink-0 rounded-full bg-[var(--signal-info-soft)] px-1.5 py-0.5 font-sans text-xs font-medium text-[var(--signal-info)]">
                      Shared
                    </span>
                  ) : null}
                  {isActive ? (
                    <span className="shrink-0 rounded-full border border-[color-mix(in_oklab,var(--signal-warn)_35%,transparent)] bg-[var(--signal-warn-soft)] px-1.5 py-0.5 font-sans text-xs font-medium text-[var(--signal-warn)]">
                      Active
                    </span>
                  ) : null}
                </li>
              );
            })}
          </ul>
        </div>
      ) : null}

      <div
        className={
          permanent
            ? "rounded-lg border border-[color-mix(in_oklab,var(--signal-danger)_38%,transparent)] bg-[var(--signal-danger-soft)] px-3 py-2.5 text-[0.8125rem] text-[var(--signal-danger)]"
            : "rounded-lg border border-[var(--border-subtle)] bg-[var(--well)]/75 px-3 py-2.5 text-[0.8125rem] text-[var(--ink-secondary)]"
        }
      >
        {permanent ? (
          <span className="flex items-start gap-2">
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

      {showRecycleBinSpaceNote ? (
        <div className="flex items-start gap-2 rounded-lg bg-[var(--signal-info-soft)] px-3 py-2 text-[0.8125rem] text-[var(--ink-secondary)]">
          <Info
            aria-hidden="true"
            className="mt-0.5 h-3.5 w-3.5 shrink-0 text-[var(--signal-info)]"
          />
          <span>
            Items moved to the Recycle Bin still occupy drive space until the
            Recycle Bin is emptied.
          </span>
        </div>
      ) : null}

      <label className="flex cursor-pointer items-center gap-2 text-[0.8125rem] text-[var(--ink-secondary)]">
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
