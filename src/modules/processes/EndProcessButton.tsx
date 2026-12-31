import { Skull, X } from "lucide-react";
import { cn } from "@/shared/ui/cn";
import type { TerminateTarget } from "./TerminateDialog";

export interface EndProcessButtonProps {
  target: TerminateTarget;
  disabled: boolean;
  disabledReason?: string;
  /** Shows the action name next to the icon while the workspace has room for it. */
  showLabel?: boolean;
  onRequest: (target: TerminateTarget) => void;
}

/** Offers Close for apps with a window and Terminate for everything else. */
export function EndProcessButton({
  target,
  disabled,
  disabledReason,
  showLabel = false,
  onRequest,
}: EndProcessButtonProps) {
  const action = target.hasWindow ? "Close" : "Terminate";
  const Icon = target.hasWindow ? X : Skull;

  return (
    <button
      type="button"
      disabled={disabled}
      title={disabledReason ?? `${action} ${target.name} (PID ${target.pid})`}
      aria-label={`${action} ${target.name} PID ${target.pid}`}
      onClick={() => onRequest(target)}
      className={cn(
        "caliber-pressable inline-flex h-7 cursor-pointer items-center justify-center gap-1 rounded-md bg-[var(--fill)] text-xs font-medium text-[var(--ink-secondary)] disabled:cursor-not-allowed disabled:bg-[var(--fill)] disabled:text-[var(--ink-muted)] disabled:opacity-55 forced-colors:border",
        showLabel ? "px-2" : "w-7",
        target.hasWindow
          ? "hover:bg-[var(--fill-hover)] hover:text-[var(--ink-primary)]"
          : "hover:bg-[var(--signal-danger-soft)] hover:text-[var(--signal-danger)]",
      )}
    >
      <Icon
        aria-hidden="true"
        className={showLabel ? "h-3 w-3" : "h-3.5 w-3.5"}
      />
      {showLabel ? (
        <span className="@max-[620px]:hidden">{action}</span>
      ) : null}
    </button>
  );
}
