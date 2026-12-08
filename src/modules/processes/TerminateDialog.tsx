import { ConfirmDialog } from "@/shared/ui/ConfirmDialog";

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
      onCancel={onCancel}
      onConfirm={() => {
        if (target) {
          onConfirm(target);
        }
      }}
    >
      {target && (target.ports.length > 0 || target.exePath) ? (
        <div className="space-y-1.5 pl-8">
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
      ) : null}
    </ConfirmDialog>
  );
}
