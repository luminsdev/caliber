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
        "inline-flex min-h-[1.25rem] items-center justify-center rounded-[0.3125rem] bg-[var(--control)] px-1.5 font-sans text-xs leading-none font-medium tabular-nums text-[var(--ink-secondary)] shadow-[inset_0_0_0_1px_var(--border-default)] forced-colors:border forced-colors:border-[ButtonBorder]",
        className,
      )}
    >
      {children}
    </kbd>
  );
}
