import { cn } from "./cn";

export type HealthTone = "running" | "degraded" | "error" | "disabled";

export interface StatusDotProps {
  tone: HealthTone;
  size?: "sm" | "md";
  className?: string;
}

export function StatusDot({
  tone,
  size = "sm",
  className,
}: StatusDotProps) {
  const dimensions = size === "md" ? "h-2.5 w-2.5" : "h-2 w-2";

  if (tone === "disabled") {
    return (
      <span
        aria-hidden="true"
        className={cn(
          "inline-block shrink-0 rounded-full border-[1.5px] border-[var(--ink-muted)]/60 bg-transparent forced-colors:border-[GrayText]",
          dimensions,
          className,
        )}
      />
    );
  }

  return (
    <span
      aria-hidden="true"
      className={cn(
        "inline-block shrink-0 rounded-full",
        size === "md" ? "forced-colors:border-[5px]" : "forced-colors:border-[4px]",
        dimensions,
        tone === "running" &&
          "bg-[var(--signal-ok)] forced-colors:border-[Highlight]",
        tone === "degraded" &&
          "bg-[var(--signal-warn)] forced-colors:border-[CanvasText]",
        tone === "error" &&
          "bg-[var(--signal-danger)] forced-colors:border-[CanvasText]",
        className,
      )}
    />
  );
}
