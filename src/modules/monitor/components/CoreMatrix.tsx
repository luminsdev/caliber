import { useState } from "react";
import { cn } from "@/shared/ui/cn";
import { formatPercent, formatTemperature } from "../monitorFormatting";

export interface CoreMatrixProps {
  perCoreUsage: readonly (number | null)[];
  coreTemperaturesC: readonly (number | null)[];
  physicalCores: number;
  className?: string;
}

function resolveCoreTone(value: number | null): string {
  if (value != null && Number.isFinite(value)) {
    if (value >= 92) return "bg-[var(--signal-danger)]";
    if (value >= 80) return "bg-[var(--signal-warn)]";
  }
  return "bg-[var(--signal-info)]";
}

function resolveCoreTemperature(
  coreIndex: number,
  logicalCount: number,
  physicalCount: number,
  coreTemperaturesC: readonly (number | null)[],
): number | null {
  if (coreTemperaturesC.length === 0) return null;
  if (coreTemperaturesC.length === logicalCount) {
    const t = coreTemperaturesC[coreIndex];
    return t != null && Number.isFinite(t) ? t : null;
  }
  if (
    physicalCount > 0 &&
    coreTemperaturesC.length === physicalCount &&
    logicalCount >= physicalCount
  ) {
    const threadsPerCore = Math.max(1, Math.round(logicalCount / physicalCount));
    const physIdx = Math.min(
      coreTemperaturesC.length - 1,
      Math.floor(coreIndex / threadsPerCore),
    );
    const t = coreTemperaturesC[physIdx];
    return t != null && Number.isFinite(t) ? t : null;
  }
  const direct = coreTemperaturesC[coreIndex];
  return direct != null && Number.isFinite(direct) ? direct : null;
}

export function CoreMatrix({
  perCoreUsage,
  coreTemperaturesC,
  physicalCores,
  className,
}: CoreMatrixProps) {
  const [hoveredCore, setHoveredCore] = useState<number | null>(null);

  if (perCoreUsage.length === 0) {
    return null;
  }

  let peakIndex = 0;
  let peakValue = -1;
  for (let i = 0; i < perCoreUsage.length; i += 1) {
    const val = perCoreUsage[i];
    if (val != null && Number.isFinite(val) && val > peakValue) {
      peakValue = val;
      peakIndex = i;
    }
  }

  const activeCore =
    hoveredCore !== null && hoveredCore < perCoreUsage.length
      ? hoveredCore
      : peakIndex;
  const activeUsage = perCoreUsage[activeCore] ?? null;
  const activeTemp = resolveCoreTemperature(
    activeCore,
    perCoreUsage.length,
    physicalCores,
    coreTemperaturesC,
  );

  return (
    <div className={cn("space-y-2", className)}>
      <div className="flex flex-wrap items-center justify-between gap-2 text-xs">
        <span className="font-medium text-[var(--ink-secondary)]">
          Logical Core Load ({perCoreUsage.length} threads)
        </span>
        <span
          aria-live="off"
          className="font-mono text-[0.75rem] tabular-nums text-[var(--ink-secondary)]"
        >
          {hoveredCore !== null ? "Inspecting" : "Busiest"}{" "}
          <span className="font-medium text-[var(--ink-primary)]">
            C{activeCore} · {formatPercent(activeUsage)}
          </span>
          {activeTemp !== null ? (
            <span className="ml-1.5 text-[var(--ink-muted)]">
              {formatTemperature(activeTemp)}
            </span>
          ) : null}
        </span>
      </div>

      <div
        role="group"
        aria-label={`Per-core CPU utilization across ${perCoreUsage.length} logical cores, peak ${formatPercent(peakValue >= 0 ? peakValue : null)}`}
        className="caliber-core-grid"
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
          const isPeak = index === peakIndex && peakValue > 0;
          const isFocused = hoveredCore === index;
          const coreTemp = resolveCoreTemperature(
            index,
            perCoreUsage.length,
            physicalCores,
            coreTemperaturesC,
          );

          return (
            <button
              key={index}
              type="button"
              onMouseEnter={() => setHoveredCore(index)}
              onMouseLeave={() => setHoveredCore(null)}
              onFocus={() => setHoveredCore(index)}
              onBlur={() => setHoveredCore(null)}
              aria-label={`Core ${index}: ${formatPercent(usage)}${coreTemp !== null ? `, ${formatTemperature(coreTemp)}` : ""}`}
              className={cn(
                "flex h-11 cursor-default items-end gap-1.5 rounded-md bg-[var(--well)]/75 px-1.5 py-1 text-left transition-colors duration-100",
                isFocused
                  ? "ring-1 ring-[var(--accent)]"
                  : isPeak
                    ? "ring-1 ring-[var(--border-default)]"
                    : "hover:bg-[var(--well)]",
              )}
            >
              <span
                aria-hidden="true"
                className="flex h-full w-1.5 shrink-0 items-end overflow-hidden rounded-[2px] bg-[var(--border-subtle)]/55"
              >
                <span
                  className={cn(
                    "caliber-core-bar block h-full w-full rounded-[2px]",
                    resolveCoreTone(usage),
                  )}
                  style={{ transform: `scaleY(${scale.toFixed(3)})` }}
                />
              </span>

              <span className="flex min-w-0 flex-1 flex-col justify-between self-stretch leading-none">
                <span className="font-mono text-[0.6875rem] tabular-nums text-[var(--ink-muted)]">
                  C{index}
                </span>
                <span
                  aria-live="off"
                  className="font-mono text-[0.6875rem] font-medium tabular-nums text-[var(--ink-primary)]"
                >
                  {formatPercent(usage)}
                </span>
              </span>
            </button>
          );
        })}
      </div>
    </div>
  );
}
