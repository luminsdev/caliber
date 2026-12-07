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
          "inline-block shrink-0 rounded-full border-[1.5px] border-[var(--ink-muted)]/60 bg-transparent",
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
        dimensions,
        tone === "running" && "bg-[var(--signal-ok)]",
        tone === "degraded" && "bg-[var(--signal-warn)]",
        tone === "error" && "bg-[var(--signal-danger)]",
        className,
      )}
    />
  );
}
