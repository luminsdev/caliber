import { cn } from "@/shared/ui/cn";
import { formatPercent } from "../monitorFormatting";

export interface CoreUsageStripProps {
  perCoreUsage: readonly (number | null)[];
  className?: string;
}

function resolveCoreColor(value: number | null): string {
  if (value != null && Number.isFinite(value)) {
    if (value >= 92) return "bg-[var(--signal-danger)]";
    if (value >= 80) return "bg-[var(--signal-warn)]";
  }
  return "bg-[var(--signal-info)]";
}

export function CoreUsageStrip({
  perCoreUsage,
  className,
}: CoreUsageStripProps) {
  if (perCoreUsage.length === 0) {
    return null;
  }

  let peak: number | null = null;
  for (const core of perCoreUsage) {
    if (core != null && Number.isFinite(core)) {
      peak = peak === null ? core : Math.max(peak, core);
    }
  }

  const ariaLabel = `Per-core CPU utilization across ${perCoreUsage.length} logical cores, peak ${formatPercent(peak)}`;

  return (
    <div
      role="img"
      aria-label={ariaLabel}
      className={cn(
        "flex h-6 items-end gap-[2px] rounded-md bg-[var(--well)]/65 p-1",
        className,
      )}
    >
      {perCoreUsage.map((usage, index) => {
        const clamped =
          usage != null && Number.isFinite(usage)
            ? Math.min(100, Math.max(0, usage))
            : 0;
        const scale =
          usage != null && Number.isFinite(usage)
            ? Math.max(0.06, clamped / 100)
            : 0;
        return (
          <span
            key={index}
            aria-hidden="true"
            className="flex h-full min-w-0 flex-1 items-end overflow-hidden rounded-[2px] bg-[var(--border-subtle)]/40"
          >
            <span
              className={cn(
                "caliber-core-bar block h-full w-full rounded-[2px]",
                resolveCoreColor(usage),
              )}
              style={{ transform: `scaleY(${scale.toFixed(3)})` }}
            />
          </span>
        );
      })}
    </div>
  );
}
