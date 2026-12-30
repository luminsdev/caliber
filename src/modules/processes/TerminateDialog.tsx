import { useState } from "react";
import { AppWindow } from "lucide-react";
import type { AppError } from "@/shared/ipc";
import { ConfirmDialog } from "@/shared/ui/ConfirmDialog";
import { ProcessIcon } from "./ProcessIcon";

export interface TerminateTarget {
  pid: number;
  name: string;
  creationTime: string | null;
  exePath: string | null;
  ports: number[];
  /** Apps with a window can be asked to close before they are terminated. */
  hasWindow: boolean;
}

export interface TerminateDialogProps {
  target: TerminateTarget | null;
  /** Processes started by the target, or null when unknown. */
  childCount?: number | null;
  /** The app was asked to close and has not ended yet. */
  waitingForExit?: boolean;
  iconSrc?: string | null;
  busyAction: "close" | "terminate" | null;
  error?: AppError | null;
  onDismissError?: () => void;
  onCancel: () => void;
  onClose: (target: TerminateTarget) => void;
  onTerminate: (target: TerminateTarget) => void;
}

type DialogMode = "terminate" | "close" | "waiting";

const TITLES: Record<DialogMode, (name: string) => string> = {
  terminate: (name) => `Terminate ${name}?`,
  close: (name) => `Close ${name}?`,
  waiting: (name) => `Waiting for ${name} to close`,
};

export function TerminateDialog({
  target,
  childCount = null,
  waitingForExit = false,
  iconSrc,
  busyAction,
  error = null,
  onDismissError,
  onCancel,
  onClose,
  onTerminate,
}: TerminateDialogProps) {
  const nextMode: DialogMode = !target?.hasWindow
    ? "terminate"
    : waitingForExit
      ? "waiting"
      : "close";
  // Keeps the last content while the closing animation runs.
  const [last, setLast] = useState({ target, childCount, mode: nextMode });
  if (
    target !== null &&
    (target !== last.target ||
      childCount !== last.childCount ||
      nextMode !== last.mode)
  ) {
    setLast({ target, childCount, mode: nextMode });
  }
  const shown = target ?? last.target;
  const mode = target ? nextMode : last.mode;
  const shownChildCount = target ? childCount : last.childCount;
  const pid = (
    <strong className="tabular-nums text-[var(--ink-primary)]">
      PID {shown?.pid}
    </strong>
  );

  const terminate = () => {
    if (target) onTerminate(target);
  };

  return (
    <ConfirmDialog
      open={target !== null}
      title={shown ? TITLES[mode](shown.name) : "Terminate process?"}
      description={
        !shown ? undefined : mode === "terminate" ? (
          <>
            This will immediately end {pid}. Any unsaved work in this process
            will be lost. This action is recorded in the Audit Log.
          </>
        ) : mode === "close" ? (
          <>
            Close asks its windows to close, so it can offer to save your work.
            Terminate ends {pid} at once and loses unsaved work. Both are
            recorded in the Audit Log.
          </>
        ) : (
          <span role="status">
            If it asks about unsaved work, answer in its window. Some apps keep
            running in the background after their windows close.
          </span>
        )
      }
      icon={
        mode === "terminate" ? undefined : (
          <AppWindow
            aria-hidden="true"
            className="mt-0.5 h-5 w-5 shrink-0 text-[var(--ink-muted)]"
          />
        )
      }
      cancelLabel={mode === "waiting" ? null : "Cancel"}
      secondaryAction={
        mode === "terminate"
          ? undefined
          : {
              label:
                busyAction === "terminate" ? "Terminating..." : "Terminate",
              onClick: terminate,
            }
      }
      // While waiting, the button under the pointer must stay harmless, because a
      // double click on Close App lands on it.
      confirmLabel={
        mode === "terminate"
          ? "Terminate Process"
          : mode === "close"
            ? "Close App"
            : "Stop Waiting"
      }
      busyLabel={
        mode === "terminate"
          ? "Terminating..."
          : busyAction === "close"
            ? "Closing..."
            : undefined
      }
      confirmTone={
        mode === "terminate"
          ? "danger"
          : mode === "close"
            ? "primary"
            : "neutral"
      }
      busy={busyAction !== null}
      error={error}
      onDismissError={onDismissError}
      onCancel={onCancel}
      onConfirm={() => {
        if (!target) return;
        if (mode === "terminate") onTerminate(target);
        else if (mode === "close") onClose(target);
        else onCancel();
      }}
    >
      {shown ? (
        <div className="space-y-2 pl-8">
          <div className="flex items-center gap-2.5 rounded-lg bg-[var(--fill)] px-2.5 py-2">
            <ProcessIcon name={shown.name} iconSrc={iconSrc} size="md" />
            <div className="min-w-0 flex-1">
              <p className="truncate text-[0.8125rem] font-medium text-[var(--ink-primary)]">
                {shown.name}{" "}
                <span className="tabular-nums text-[var(--ink-muted)]">
                  · PID {shown.pid}
                </span>
              </p>
              {shown.exePath ? (
                <p
                  className="mt-0.5 truncate font-mono text-xs text-[var(--ink-muted)]"
                  title={shown.exePath}
                >
                  {shown.exePath}
                </p>
              ) : null}
            </div>
          </div>

          {shown.ports.length > 0 ? (
            <p className="text-[0.8125rem] text-[var(--ink-secondary)]">
              Listening ports:{" "}
              <span className="tabular-nums text-[var(--ink-primary)]">
                {shown.ports.join(", ")}
              </span>
            </p>
          ) : null}

          {shownChildCount ? (
            <p className="text-[0.8125rem] text-[var(--ink-secondary)]">
              Child processes:{" "}
              <span className="tabular-nums text-[var(--ink-primary)]">
                {shownChildCount}
              </span>
              . Terminate does not end them.
            </p>
          ) : null}
        </div>
      ) : null}
    </ConfirmDialog>
  );
}
