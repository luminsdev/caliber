import type { ReactNode } from "react";
import type { ModuleStatus } from "@/shared/ipc";
import { cn } from "./cn";
import { resolveModuleHealthBadge } from "./moduleState";
import { StatusDot } from "./StatusDot";

export interface ModuleHeaderProps {
  title: string;
  description?: string;
  status: ModuleStatus;
  statusExtra?: ReactNode;
  actions?: ReactNode;
  className?: string;
}

export function ModuleHeader({
  title,
  description,
  status,
  statusExtra,
  actions,
  className,
}: ModuleHeaderProps) {
  const badge = resolveModuleHealthBadge(status);

  return (
    <header
      className={cn(
        "space-y-1.5 border-b border-[var(--border-subtle)] pb-4",
        className,
      )}
    >
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex flex-wrap items-center gap-2.5">
          <h1
            tabIndex={-1}
            className="text-[1.25rem] font-semibold tracking-[-0.02em] text-[var(--ink-primary)] outline-none"
          >
            {title}
          </h1>
          {statusExtra}
        </div>
        <div className="flex flex-wrap items-center gap-2">
          {actions}
          <span className="inline-flex items-center gap-1.5 rounded-full border border-[var(--border-subtle)] bg-[var(--well)] px-2.5 py-0.5 text-xs font-medium text-[var(--ink-secondary)]">
            <StatusDot tone={badge.tone} />
            {badge.label}
          </span>
        </div>
      </div>
      {description ? (
        <p className="max-w-[65ch] text-[0.875rem] text-[var(--ink-secondary)]">
          {description}
        </p>
      ) : null}
    </header>
  );
}
