import type { ReactNode } from "react";
import {
  AlertOctagon,
  AlertTriangle,
  Inbox,
  Loader2,
  PowerOff,
} from "lucide-react";
import type { AppError } from "@/shared/ipc";
import { cn } from "./cn";

export type UiState = "loading" | "ready" | "empty" | "degraded" | "error";

export interface ModuleStateViewProps {
  state: UiState;
  title: string;
  loadingLabel?: string;
  emptyTitle?: string;
  emptyDescription?: string;
  degradedReason?: string;
  disabled?: boolean;
  error?: AppError | null;
  actionLabel?: string;
  onAction?: () => void;
  className?: string;
  children?: ReactNode;
}

export function ModuleStateView({
  state,
  title,
  loadingLabel = "Loading module state...",
  emptyTitle = "Nothing to show yet",
  emptyDescription = "No items match the current view.",
  degradedReason = "This module is currently operating in a degraded state.",
  disabled = false,
  error = null,
  actionLabel,
  onAction,
  className,
  children,
}: ModuleStateViewProps) {
  if (state === "ready") {
    return <div className={cn("h-full", className)}>{children}</div>;
  }

  if (state === "loading") {
    return (
      <section
        aria-busy="true"
        className={cn(
          "flex min-h-64 flex-col items-center justify-center gap-3 rounded-lg border border-[var(--rule)] bg-[var(--surface)] p-8 text-center",
          className,
        )}
      >
        <Loader2
          aria-hidden="true"
          className="h-6 w-6 animate-spin text-[var(--accent)]"
        />
        <p className="text-sm font-medium text-[var(--ink-primary)]">{title}</p>
        <p className="text-xs text-[var(--ink-muted)]">{loadingLabel}</p>
      </section>
    );
  }

  if (state === "error") {
    return (
      <section
        role="alert"
        className={cn(
          "flex min-h-64 flex-col items-start justify-center gap-3 rounded-lg border border-[var(--signal-danger)]/40 bg-[var(--surface)] p-6",
          className,
        )}
      >
        <div className="flex items-center gap-2 text-[var(--signal-danger)]">
          <AlertOctagon aria-hidden="true" className="h-5 w-5 shrink-0" />
          <span className="text-xs font-semibold uppercase tracking-wide">
            Error {error ? `· ${error.code}` : ""}
          </span>
        </div>
        <h2 className="text-base font-semibold text-[var(--ink-primary)]">
          {error?.message ?? `${title} encountered an error`}
        </h2>
        {error?.detail ? (
          <p className="font-mono text-xs text-[var(--ink-muted)]">
            {error.detail}
          </p>
        ) : null}
        {actionLabel && onAction ? (
          <button
            type="button"
            onClick={onAction}
            className="mt-1 rounded-md bg-[var(--accent)] px-3.5 py-2 text-xs font-medium text-white hover:opacity-90"
          >
            {actionLabel}
          </button>
        ) : null}
      </section>
    );
  }

  if (state === "degraded") {
    return (
      <section
        className={cn(
          "flex min-h-64 flex-col items-start justify-center gap-3 rounded-lg border border-[var(--signal-warn)]/40 bg-[var(--surface)] p-6",
          className,
        )}
      >
        <div className="flex items-center gap-2 text-[var(--signal-warn)]">
          <AlertTriangle aria-hidden="true" className="h-5 w-5 shrink-0" />
          <span className="text-xs font-semibold uppercase tracking-wide">
            Degraded
          </span>
        </div>
        <h2 className="text-base font-semibold text-[var(--ink-primary)]">
          {title}
        </h2>
        <p className="max-w-xl text-sm text-[var(--ink-secondary)]">
          {degradedReason}
        </p>
        {children}
        {actionLabel && onAction ? (
          <button
            type="button"
            onClick={onAction}
            className="mt-1 rounded-md border border-[var(--rule)] bg-[var(--well)] px-3.5 py-2 text-xs font-medium text-[var(--ink-primary)] hover:bg-[var(--surface-hover)]"
          >
            {actionLabel}
          </button>
        ) : null}
      </section>
    );
  }

  return (
    <section
      className={cn(
        "flex min-h-64 flex-col items-start justify-center gap-3 rounded-lg border border-[var(--rule)] bg-[var(--surface)] p-6",
        className,
      )}
    >
      <div className="flex items-center gap-2 text-[var(--ink-muted)]">
        {disabled ? (
          <PowerOff aria-hidden="true" className="h-5 w-5 shrink-0" />
        ) : (
          <Inbox aria-hidden="true" className="h-5 w-5 shrink-0" />
        )}
        <span className="text-xs font-semibold uppercase tracking-wide">
          {disabled ? "Disabled · Zero Cost" : "Empty"}
        </span>
      </div>
      <h2 className="text-base font-semibold text-[var(--ink-primary)]">
        {emptyTitle}
      </h2>
      <p className="max-w-xl text-sm text-[var(--ink-secondary)]">
        {emptyDescription}
      </p>
      {actionLabel && onAction ? (
        <button
          type="button"
          onClick={onAction}
          className="mt-1 rounded-md bg-[var(--accent)] px-3.5 py-2 text-xs font-medium text-white hover:opacity-90"
        >
          {actionLabel}
        </button>
      ) : null}
    </section>
  );
}
