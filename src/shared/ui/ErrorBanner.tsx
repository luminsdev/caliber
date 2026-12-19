import { AlertCircle, X } from "lucide-react";
import { formatErrorCodeLabel } from "@/shared/format";
import type { AppError } from "@/shared/ipc";
import { cn } from "./cn";

export interface ErrorBannerProps {
  error: AppError | null;
  onDismiss: () => void;
  dismissLabel?: string;
  className?: string;
}

export function ErrorBanner({
  error,
  onDismiss,
  dismissLabel = "Dismiss error",
  className,
}: ErrorBannerProps) {
  if (!error) return null;

  return (
    <div
      role="alert"
      className={cn(
        "flex items-center justify-between gap-3 rounded-xl border border-[color-mix(in_oklab,var(--signal-danger)_32%,transparent)] bg-[var(--signal-danger-soft)] px-4 py-2.5 text-[0.8125rem] text-[var(--signal-danger)]",
        className,
      )}
    >
      <div className="flex min-w-0 flex-wrap items-center gap-2">
        <AlertCircle aria-hidden="true" className="h-4 w-4 shrink-0" />
        <span className="min-w-0 break-words">{error.message}</span>
        <span
          title={error.code}
          className="inline-flex shrink-0 items-center rounded-md border border-[color-mix(in_oklab,var(--signal-danger)_30%,transparent)] bg-[var(--surface)]/70 px-1.5 py-0.5 text-xs font-medium"
        >
          {formatErrorCodeLabel(error.code)}
        </span>
      </div>
      <button
        type="button"
        aria-label={dismissLabel}
        onClick={onDismiss}
        className="caliber-pressable shrink-0 cursor-pointer rounded p-1 text-[var(--signal-danger)] hover:bg-[var(--surface)]/50"
      >
        <X aria-hidden="true" className="h-3.5 w-3.5" />
      </button>
    </div>
  );
}
