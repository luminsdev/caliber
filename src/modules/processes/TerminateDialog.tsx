import { useState } from "react";
import type { AppError } from "@/shared/ipc";
import { ConfirmDialog } from "@/shared/ui/ConfirmDialog";
import { ProcessIcon } from "./ProcessIcon";

export interface TerminateTarget {
  pid: number;
  name: string;
  creationTime: string | null;
  exePath: string | null;
  ports: number[];
}

export interface TerminateDialogProps {
  target: TerminateTarget | null;
  iconSrc?: string | null;
  busy: boolean;
  error?: AppError | null;
  onDismissError?: () => void;
  onCancel: () => void;
  onConfirm: (target: TerminateTarget) => void;
}

export function TerminateDialog({
  target,
  iconSrc,
  busy,
  error = null,
  onDismissError,
  onCancel,
  onConfirm,
}: TerminateDialogProps) {
  const [lastTarget, setLastTarget] = useState<TerminateTarget | null>(target);
  if (target !== null && target !== lastTarget) {
    setLastTarget(target);
  }
  const displayTarget = target ?? lastTarget;

  return (
    <ConfirmDialog
      open={target !== null}
      title={
        displayTarget ? `Terminate ${displayTarget.name}?` : "Terminate process?"
      }
      description={
        displayTarget ? (
          <>
            This will immediately end{" "}
            <strong className="font-mono tabular-nums text-[var(--ink-primary)]">
              PID {displayTarget.pid}
            </strong>
            . Any unsaved work in this process will be lost. This action is
            recorded in the Audit Log.
          </>
        ) : undefined
      }
      confirmLabel="Terminate Process"
      busyLabel="Terminating..."
      confirmTone="danger"
      busy={busy}
      error={error}
      onDismissError={onDismissError}
      onCancel={onCancel}
      onConfirm={() => {
        if (target) {
          onConfirm(target);
        }
      }}
    >
      {displayTarget ? (
        <div className="space-y-2 pl-8">
          <div className="flex items-center gap-2.5 rounded-lg border border-[var(--border-subtle)] bg-[var(--well)] px-2.5 py-2">
            <ProcessIcon name={displayTarget.name} iconSrc={iconSrc} size="md" />
            <div className="min-w-0 flex-1">
              <p className="truncate text-[0.8125rem] font-medium text-[var(--ink-primary)]">
                {displayTarget.name}{" "}
                <span className="font-mono tabular-nums text-[var(--ink-muted)]">
                  · PID {displayTarget.pid}
                </span>
              </p>
              {displayTarget.exePath ? (
                <p
                  className="mt-0.5 truncate font-mono text-xs text-[var(--ink-muted)]"
                  title={displayTarget.exePath}
                >
                  {displayTarget.exePath}
                </p>
              ) : null}
            </div>
          </div>

          {displayTarget.ports.length > 0 ? (
            <p className="text-[0.8125rem] text-[var(--ink-secondary)]">
              Listening ports:{" "}
              <span className="font-mono tabular-nums text-[var(--ink-primary)]">
                {displayTarget.ports.join(", ")}
              </span>
            </p>
          ) : null}
        </div>
      ) : null}
    </ConfirmDialog>
  );
}
