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
  return (
    <ConfirmDialog
      open={target !== null}
      title={target ? `Terminate ${target.name}?` : "Terminate process?"}
      description={
        target ? (
          <>
            This will immediately end{" "}
            <strong className="font-mono tabular-nums text-[var(--ink-primary)]">
              PID {target.pid}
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
      {target ? (
        <div className="space-y-2 pl-8">
          <div className="flex items-center gap-2.5 rounded-lg border border-[var(--border-subtle)] bg-[var(--well)] px-2.5 py-2">
            <ProcessIcon name={target.name} iconSrc={iconSrc} size="md" />
            <div className="min-w-0 flex-1">
              <p className="truncate text-[0.8125rem] font-medium text-[var(--ink-primary)]">
                {target.name}{" "}
                <span className="font-mono tabular-nums text-[var(--ink-muted)]">
                  · PID {target.pid}
                </span>
              </p>
              {target.exePath ? (
                <p
                  className="mt-0.5 truncate font-mono text-xs text-[var(--ink-muted)]"
                  title={target.exePath}
                >
                  {target.exePath}
                </p>
              ) : null}
            </div>
          </div>

          {target.ports.length > 0 ? (
            <p className="text-[0.8125rem] text-[var(--ink-secondary)]">
              Listening ports:{" "}
              <span className="font-mono tabular-nums text-[var(--ink-primary)]">
                {target.ports.join(", ")}
              </span>
            </p>
          ) : null}
        </div>
      ) : null}
    </ConfirmDialog>
  );
}
