import { useId, type CSSProperties } from "react";
import { cn } from "@/shared/ui/cn";
import { formatPercent } from "../monitorFormatting";

export interface TelemetrySparklineProps {
  label: string;
  points: readonly number[];
  currentValue: number | null;
  className?: string;
}

const VIEW_WIDTH = 240;
const VIEW_HEIGHT = 48;
const MAX_SLOTS = 60;
const PAD_Y = 3;

function resolveSignalColor(value: number | null): string {
  if (value != null && Number.isFinite(value)) {
    if (value >= 92) return "var(--signal-danger)";
    if (value >= 80) return "var(--signal-warn)";
  }
  return "var(--signal-info)";
}

export function TelemetrySparkline({
  label,
  points,
  currentValue,
  className,
}: TelemetrySparklineProps) {
  const gradientId = useId();
  const validPoints = points.filter((point) => Number.isFinite(point));

  const lastPoint = validPoints.at(-1) ?? null;
  const latest: number | null =
    currentValue != null && Number.isFinite(currentValue)
      ? currentValue
      : lastPoint;

  const peak: number | null =
    validPoints.length > 0
      ? validPoints.reduce((acc, point) => Math.max(acc, point), 0)
      : latest;

  const ariaLabel =
    latest != null
      ? `${label} history: current ${formatPercent(latest)}, peak ${formatPercent(peak)}`
      : `${label} history: no data`;

  const strokeColor = resolveSignalColor(latest);
  const coords = validPoints.map((value, index) => {
    const clamped = Math.min(100, Math.max(0, value));
    const slotOffset = MAX_SLOTS - validPoints.length + index;
    const x =
      validPoints.length === 1
        ? VIEW_WIDTH
        : (slotOffset / (MAX_SLOTS - 1)) * VIEW_WIDTH;
    const y =
      VIEW_HEIGHT - PAD_Y - (clamped / 100) * (VIEW_HEIGHT - PAD_Y * 2);
    return { x, y };
  });

  const firstCoord = coords[0];
  const lastCoord = coords.at(-1);

  const polylinePoints =
    coords.length >= 2
      ? coords.map((pt) => `${pt.x.toFixed(1)},${pt.y.toFixed(1)}`).join(" ")
      : firstCoord
        ? `${(VIEW_WIDTH - 12).toFixed(1)},${firstCoord.y.toFixed(1)} ${VIEW_WIDTH.toFixed(1)},${firstCoord.y.toFixed(1)}`
        : "";

  const areaPath =
    coords.length >= 2 && firstCoord && lastCoord
      ? `M ${firstCoord.x.toFixed(1)} ${VIEW_HEIGHT} ` +
        coords.map((pt) => `L ${pt.x.toFixed(1)} ${pt.y.toFixed(1)}`).join(" ") +
        ` L ${lastCoord.x.toFixed(1)} ${VIEW_HEIGHT} Z`
      : firstCoord
        ? `M ${(VIEW_WIDTH - 12).toFixed(1)} ${VIEW_HEIGHT} L ${(VIEW_WIDTH - 12).toFixed(1)} ${firstCoord.y.toFixed(1)} L ${VIEW_WIDTH.toFixed(1)} ${firstCoord.y.toFixed(1)} L ${VIEW_WIDTH.toFixed(1)} ${VIEW_HEIGHT} Z`
        : "";

  const svgStyle = {
    "--sparkline-color": strokeColor,
  } as CSSProperties;

  return (
    <div
      className={cn(
        "relative overflow-hidden rounded-md bg-[var(--well)]/65 px-1 py-1",
        className,
      )}
    >
      <svg
        role="img"
        aria-label={ariaLabel}
        viewBox={`0 0 ${VIEW_WIDTH} ${VIEW_HEIGHT}`}
        preserveAspectRatio="none"
        style={svgStyle}
        className="block h-11 w-full"
      >
        <defs>
          <linearGradient id={gradientId} x1="0" y1="0" x2="0" y2="1">
            <stop
              offset="0%"
              stopColor="color-mix(in oklab, var(--sparkline-color) 24%, transparent)"
            />
            <stop
              offset="100%"
              stopColor="color-mix(in oklab, var(--sparkline-color) 0%, transparent)"
            />
          </linearGradient>
        </defs>

        <line
          x1={0}
          y1={VIEW_HEIGHT / 2}
          x2={VIEW_WIDTH}
          y2={VIEW_HEIGHT / 2}
          stroke="var(--border-subtle)"
          strokeDasharray="2 4"
          strokeWidth="1"
          vectorEffect="non-scaling-stroke"
        />

        {areaPath ? <path d={areaPath} fill={`url(#${gradientId})`} /> : null}

        {polylinePoints ? (
          <polyline
            fill="none"
            stroke="var(--sparkline-color)"
            strokeWidth="1.75"
            strokeLinecap="round"
            strokeLinejoin="round"
            vectorEffect="non-scaling-stroke"
            points={polylinePoints}
          />
        ) : null}
      </svg>
    </div>
  );
}
