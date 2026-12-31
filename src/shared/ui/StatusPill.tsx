import type { ReactNode } from "react";
import { cn } from "./cn";
import { StatusDot, type HealthTone } from "./StatusDot";

export interface StatusPillProps {
  tone: HealthTone | "info";
  children: ReactNode;
  /** Replaces the dot. */
  icon?: ReactNode;
  title?: string;
  className?: string;
}

/** A state that is true right now, in the color of that state. */
export function StatusPill({
  tone,
  children,
  icon,
  title,
  className,
}: StatusPillProps) {
  return (
    <span
      title={title}
      data-tone={tone}
      className={cn("caliber-status", className)}
    >
      {icon ??
        (tone === "info" ? (
          <span
            aria-hidden="true"
            className="h-2 w-2 shrink-0 rounded-full bg-current"
          />
        ) : (
          <StatusDot tone={tone} />
        ))}
      {children}
    </span>
  );
}
