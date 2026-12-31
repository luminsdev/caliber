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
        "caliber-pressable caliber-btn caliber-btn-sm forced-colors:border",
        !showLabel && "caliber-btn-icon caliber-btn-quiet",
        !target.hasWindow &&
          "hover:bg-[var(--signal-danger-soft)] hover:text-[var(--signal-danger)]",
      )}
    >
      <Icon
        aria-hidden="true"
        className={showLabel ? "h-3.5 w-3.5" : "h-4 w-4"}
      />
      {showLabel ? (
        <span className="@max-[620px]:hidden">{action}</span>
      ) : null}
    </button>
  );
}
