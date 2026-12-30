import {
  useRef,
  useState,
  type CSSProperties,
  type KeyboardEvent,
} from "react";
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
  return "bg-[var(--series-cpu)]";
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
  const gridRef = useRef<HTMLDivElement | null>(null);
  const buttonRefs = useRef<(HTMLButtonElement | null)[]>([]);
  const [hoveredCore, setHoveredCore] = useState<number | null>(null);
  const [focusedIndex, setFocusedIndex] = useState(0);

  if (perCoreUsage.length === 0) {
    return null;
  }

  const focusableIndex = Math.min(
    Math.max(0, focusedIndex),
    perCoreUsage.length - 1,
  );

  const handleCoreKeyDown = (
    event: KeyboardEvent<HTMLButtonElement>,
    index: number,
  ) => {
    const count = perCoreUsage.length;
    if (count === 0) return;

    let nextIndex: number | null = null;
    if (event.key === "ArrowRight") {
      nextIndex = (index + 1) % count;
    } else if (event.key === "ArrowLeft") {
      nextIndex = (index - 1 + count) % count;
    } else if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      const gridEl = gridRef.current;
      const rawCols = gridEl
        ? getComputedStyle(gridEl).gridTemplateColumns.trim()
        : "";
      const cols = rawCols
        ? rawCols.split(/\s+/).filter(Boolean).length || 1
        : 1;
      nextIndex =
        event.key === "ArrowDown"
          ? Math.min(count - 1, index + cols)
          : Math.max(0, index - cols);
    } else if (event.key === "Home") {
      nextIndex = 0;
    } else if (event.key === "End") {
      nextIndex = count - 1;
    }

    if (nextIndex === null) return;
    event.preventDefault();
    setFocusedIndex(nextIndex);
    buttonRefs.current[nextIndex]?.focus();
  };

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
      <div className="flex flex-wrap items-center justify-between gap-2 text-[0.8125rem]">
        <span className="font-medium text-[var(--ink-secondary)]">
          Load per thread
        </span>
        <span
          aria-live="off"
          className="text-[0.8125rem] tabular-nums text-[var(--ink-secondary)]"
        >
          {hoveredCore !== null ? "Inspecting" : "Busiest"}{" "}
          <span className="font-medium text-[var(--ink-primary)]">
            C{activeCore} · {formatPercent(activeUsage)}
          </span>
          {activeTemp !== null ? (
            <span className="ml-1.5">
              {formatTemperature(activeTemp)}
            </span>
          ) : null}
        </span>
      </div>

      <div
        ref={gridRef}
        role="group"
        aria-label={`Per-core CPU utilization across ${perCoreUsage.length} logical cores, peak ${formatPercent(peakValue >= 0 ? peakValue : null)}`}
        className="caliber-thread-grid"
        style={
          {
            "--threads": perCoreUsage.length,
            "--threads-half": Math.ceil(perCoreUsage.length / 2),
            "--threads-quarter": Math.ceil(perCoreUsage.length / 4),
          } as CSSProperties
        }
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
              ref={(el) => {
                buttonRefs.current[index] = el;
              }}
              type="button"
              tabIndex={index === focusableIndex ? 0 : -1}
              onMouseEnter={() => setHoveredCore(index)}
              onMouseLeave={() => setHoveredCore(null)}
              onFocus={() => {
                setFocusedIndex(index);
                setHoveredCore(index);
              }}
              onBlur={() => setHoveredCore(null)}
              onKeyDown={(event) => handleCoreKeyDown(event, index)}
              aria-label={`Core ${index}: ${formatPercent(usage)}${coreTemp !== null ? `, ${formatTemperature(coreTemp)}` : ""}`}
              className="group flex min-w-0 cursor-default flex-col items-stretch gap-1 rounded-sm text-center text-xs leading-none tabular-nums"
            >
              <span
                aria-live="off"
                className={cn(
                  isFocused || isPeak
                    ? "font-semibold text-[var(--ink-primary)]"
                    : "text-[var(--ink-secondary)]",
                )}
              >
                {formatPercent(usage)}
              </span>
              <span
                aria-hidden="true"
                className="flex h-10 items-end overflow-hidden rounded-[2px] bg-[var(--fill)] transition-colors duration-100 group-hover:bg-[var(--fill-hover)]"
              >
                <span
                  className={cn(
                    "caliber-core-bar block h-full w-full",
                    resolveCoreTone(usage),
                  )}
                  style={{ transform: `scaleY(${scale.toFixed(3)})` }}
                />
              </span>
              <span className="text-[var(--ink-muted)]">{index}</span>
            </button>
          );
        })}
      </div>
    </div>
  );
}
