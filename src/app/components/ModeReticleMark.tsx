import type { SessionModeId } from "@/shared/ipc";
import { cn } from "@/shared/ui/cn";

/**
 * Shape-coded geometric reticle mark (WCAG 1.4.1 dual encoding: shape + tone).
 * Stays monochrome when idle; illuminates with the calibrated material tone on active or hover.
 */
export function ModeReticleMark({
  mode,
  className,
}: {
  mode: SessionModeId;
  className?: string;
}) {
  return (
    <svg
      aria-hidden="true"
      viewBox="0 0 10 10"
      className={cn(
        "h-2.5 w-2.5 shrink-0 transition-colors duration-150",
        className,
      )}
    >
      {mode === "focus" ? (
        <rect x="2" y="2" width="6" height="6" rx="1" fill="currentColor" />
      ) : mode === "game" ? (
        <polygon points="5,1 9,5 5,9 1,5" fill="currentColor" />
      ) : mode === "battery" ? (
        <rect x="1" y="3" width="8" height="4" rx="2" fill="currentColor" />
      ) : (
        <circle cx="5" cy="5" r="3" fill="currentColor" />
      )}
    </svg>
  );
}
