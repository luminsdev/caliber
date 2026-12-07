import type { ReactNode } from "react";
import {
  AlertOctagon,
  AlertTriangle,
  Inbox,
  PowerOff,
  RotateCw,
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
    return <div className={cn("min-h-0", className)}>{children}</div>;
  }

  if (state === "loading") {
    return (
      <section
        aria-busy="true"
        aria-live="polite"
        className={cn("space-y-4 py-2", className)}
      >
        <div className="flex items-center justify-between gap-3">
          <div className="space-y-1">
            <p className="text-[0.8125rem] font-medium text-[var(--ink-primary)]">
              {title}
            </p>
            <p className="text-xs text-[var(--ink-muted)]">{loadingLabel}</p>
          </div>
          <div className="caliber-skeleton h-7 w-24 rounded-md" />
        </div>

        <div className="grid gap-3 @md:grid-cols-3">
          <div className="caliber-skeleton h-24 rounded-lg" />
          <div className="caliber-skeleton h-24 rounded-lg" />
          <div className="caliber-skeleton h-24 rounded-lg" />
        </div>

        <div className="space-y-2 rounded-lg border border-[var(--border-subtle)] bg-[var(--surface-raised)] p-4">
          <div className="caliber-skeleton h-4 w-2/5 rounded" />
          <div className="caliber-skeleton h-9 w-full rounded-md" />
          <div className="caliber-skeleton h-9 w-full rounded-md" />
          <div className="caliber-skeleton h-9 w-4/5 rounded-md" />
        </div>
      </section>
    );
  }

  if (state === "error") {
    return (
      <section
        role="alert"
        className={cn(
          "rounded-xl border border-[color-mix(in_oklab,var(--signal-danger)_32%,transparent)] bg-[var(--signal-danger-soft)] p-5",
          className,
        )}
      >
        <div className="flex items-start gap-3.5">
          <div className="mt-0.5 flex h-8 w-8 shrink-0 items-center justify-center rounded-lg border border-[color-mix(in_oklab,var(--signal-danger)_30%,transparent)] bg-[var(--surface)] text-[var(--signal-danger)]">
            <AlertOctagon aria-hidden="true" className="h-4 w-4" />
          </div>
          <div className="min-w-0 flex-1 space-y-2">
            <div className="flex flex-wrap items-center gap-2">
              <h2 className="text-[0.875rem] font-semibold text-[var(--ink-primary)]">
                {error?.message ?? `${title} encountered an error`}
              </h2>
              {error ? (
                <span className="rounded-md border border-[color-mix(in_oklab,var(--signal-danger)_28%,transparent)] bg-[var(--surface)] px-1.5 py-0.5 font-mono text-[0.6875rem] text-[var(--signal-danger)]">
                  {error.code}
                </span>
              ) : null}
            </div>
            {error?.detail ? (
              <p className="max-w-[65ch] break-words rounded-md bg-[var(--surface)]/80 px-2.5 py-1.5 font-mono text-xs text-[var(--ink-secondary)]">
                {error.detail}
              </p>
            ) : null}
            {actionLabel && onAction ? (
              <div className="pt-1">
                <button
                  type="button"
                  onClick={onAction}
                  className="caliber-pressable inline-flex cursor-pointer items-center gap-1.5 rounded-lg bg-[var(--accent-solid)] px-3.5 py-1.5 text-[0.8125rem] font-medium text-[var(--accent-on-solid)] hover:bg-[var(--accent-solid-hover)]"
                >
                  <RotateCw aria-hidden="true" className="h-3.5 w-3.5" />
                  {actionLabel}
                </button>
              </div>
            ) : null}
          </div>
        </div>
      </section>
    );
  }

  if (state === "degraded") {
    return (
      <section className={cn("space-y-4", className)}>
        <div className="flex items-start gap-3.5 rounded-xl border border-[color-mix(in_oklab,var(--signal-warn)_32%,transparent)] bg-[var(--signal-warn-soft)] px-4 py-3.5">
          <div className="mt-0.5 flex h-7 w-7 shrink-0 items-center justify-center rounded-lg border border-[color-mix(in_oklab,var(--signal-warn)_28%,transparent)] bg-[var(--surface)] text-[var(--signal-warn)]">
            <AlertTriangle aria-hidden="true" className="h-3.5 w-3.5" />
          </div>
          <div className="min-w-0 flex-1 space-y-1">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <h2 className="text-[0.875rem] font-semibold text-[var(--ink-primary)]">
                {title}
              </h2>
              <span className="inline-flex items-center gap-1.5 rounded-full border border-[color-mix(in_oklab,var(--signal-warn)_30%,transparent)] bg-[var(--surface)] px-2 py-0.5 text-[0.6875rem] font-medium text-[var(--signal-warn)]">
                Degraded
              </span>
            </div>
            <p className="max-w-[65ch] text-[0.8125rem] leading-relaxed text-[var(--ink-secondary)]">
              {degradedReason}
            </p>
            {actionLabel && onAction ? (
              <div className="pt-1.5">
                <button
                  type="button"
                  onClick={onAction}
                  className="caliber-pressable cursor-pointer rounded-lg border border-[var(--border-default)] bg-[var(--surface-raised)] px-3 py-1.5 text-[0.8125rem] font-medium text-[var(--ink-primary)] hover:border-[var(--border-strong)] hover:bg-[var(--surface-hover)]"
                >
                  {actionLabel}
                </button>
              </div>
            ) : null}
          </div>
        </div>
        {children}
      </section>
    );
  }

  return (
    <section
      className={cn(
        "flex min-h-56 flex-col items-center justify-center rounded-xl border border-dashed border-[var(--border-default)] bg-[var(--well)]/45 px-6 py-10 text-center",
        className,
      )}
    >
      <div className="caliber-squircle mb-3.5 flex h-11 w-11 items-center justify-center rounded-xl border border-[var(--border-subtle)] bg-[var(--surface-raised)] text-[var(--ink-muted)] shadow-[var(--shadow-control)]">
        {disabled ? (
          <PowerOff aria-hidden="true" className="h-5 w-5" />
        ) : (
          <Inbox aria-hidden="true" className="h-5 w-5" />
        )}
      </div>

      <h2 className="text-[0.875rem] font-semibold text-[var(--ink-primary)]">
        {emptyTitle}
      </h2>
      <p className="mt-1.5 max-w-[46ch] text-[0.8125rem] leading-relaxed text-[var(--ink-secondary)]">
        {emptyDescription}
      </p>

      {disabled ? (
        <span className="mt-3 inline-flex items-center gap-1.5 rounded-full border border-[var(--border-subtle)] bg-[var(--surface)] px-2.5 py-0.5 text-[0.6875rem] font-medium text-[var(--ink-muted)]">
          Zero threads · Zero timers · Zero OS handles
        </span>
      ) : null}

      {actionLabel && onAction ? (
        <button
          type="button"
          onClick={onAction}
          className="caliber-pressable mt-4 cursor-pointer rounded-lg bg-[var(--accent-solid)] px-4 py-2 text-[0.8125rem] font-medium text-[var(--accent-on-solid)] hover:bg-[var(--accent-solid-hover)]"
        >
          {actionLabel}
        </button>
      ) : null}
    </section>
  );
}
