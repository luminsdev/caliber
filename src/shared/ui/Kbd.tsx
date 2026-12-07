import type { ReactNode } from "react";
import { cn } from "./cn";

export interface KbdProps {
  children: ReactNode;
  className?: string;
}

export function Kbd({ children, className }: KbdProps) {
  return (
    <kbd
      className={cn(
        "inline-flex min-h-[1.25rem] items-center justify-center rounded-[0.3125rem] border border-[var(--border-default)] bg-[var(--well)] px-1.5 font-mono text-[0.6875rem] leading-none font-medium tabular-nums text-[var(--ink-muted)]",
        className,
      )}
    >
      {children}
    </kbd>
  );
}
