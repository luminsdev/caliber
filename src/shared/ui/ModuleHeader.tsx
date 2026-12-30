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
    <header className={cn("space-y-1", className)}>
      <div className="flex min-h-9 flex-wrap items-center justify-between gap-x-4 gap-y-2">
        <div className="flex flex-wrap items-center gap-3">
          <h1
            tabIndex={-1}
            className="text-[1.625rem] leading-tight font-semibold tracking-[-0.025em] text-[var(--ink-primary)] outline-none"
          >
            {title}
          </h1>
          {statusExtra}
        </div>
        <div className="flex flex-wrap items-center gap-2">
          {actions}
          {/* Running is the normal state, so only a different state is worth a badge. */}
          {badge.tone !== "running" ? (
            <span className="inline-flex items-center gap-1.5 rounded-full bg-[var(--fill)] px-2.5 py-1 text-xs font-medium text-[var(--ink-secondary)]">
              <StatusDot tone={badge.tone} />
              {badge.label}
            </span>
          ) : null}
        </div>
      </div>
      {description ? (
        <p className="max-w-[80ch] text-[0.875rem] text-[var(--ink-secondary)]">
          {description}
        </p>
      ) : null}
    </header>
  );
}
