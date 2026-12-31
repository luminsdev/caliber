import { formatBytes } from "@/shared/format";
import type { HygieneScanProgress } from "@/shared/ipc";
import { cn } from "@/shared/ui/cn";

export interface ScanProgressProps {
  /** `null` until the first report, for example while another scan is still ending. */
  progress: HygieneScanProgress | null;
  cancelling: boolean;
  onCancel: () => void;
}

export function ScanProgress({
  progress,
  cancelling,
  onCancel,
}: ScanProgressProps) {
  const percent =
    // One location is either measured or not, so its share says nothing.
    progress && progress.totalLocations > 1
      ? Math.round((progress.finishedLocations / progress.totalLocations) * 100)
      : null;
  const locations =
    percent !== null && progress
    ? `${progress.finishedLocations.toLocaleString()} of ${progress.totalLocations.toLocaleString()} locations`
    : undefined;

  return (
    <div className="space-y-2 border-t border-[var(--border-subtle)] pt-2.5">
      <div className="flex flex-wrap items-center justify-between gap-x-3 gap-y-1.5">
        <p className="min-w-0 flex-1 basis-[200px] truncate text-[0.875rem] text-[var(--ink-secondary)]">
          {cancelling
            ? "Cancelling scan..."
            : progress?.currentLocation
              ? `Measuring ${progress.currentLocation}`
              : "Starting scan..."}
        </p>
        <div className="flex shrink-0 items-center gap-2.5">
          {progress ? (
            <span className="text-xs tabular-nums text-[var(--ink-muted)]">
              {locations ? `${locations} · ` : ""}
              {progress.scannedItems.toLocaleString()} items ·{" "}
              {formatBytes(progress.measuredBytes)}
            </span>
          ) : null}
          <button
            type="button"
            disabled={cancelling}
            onClick={onCancel}
            aria-label="Cancel scan"
            className="caliber-pressable cursor-pointer rounded-md bg-[var(--fill)] px-2.5 py-1 text-xs font-medium text-[var(--ink-secondary)] hover:text-[var(--ink-primary)] disabled:cursor-not-allowed disabled:opacity-50"
          >
            Cancel
          </button>
        </div>
      </div>

      <div
        role="progressbar"
        aria-label="Scan progress"
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={percent ?? undefined}
        aria-valuetext={locations}
        className="h-2 w-full overflow-hidden rounded-full bg-[var(--fill)] forced-colors:border"
      >
        <div
          className={cn(
            "h-full rounded-full bg-[var(--accent-solid)]",
            percent === null
              ? "w-1/3 animate-pulse"
              : "transition-[width] duration-180 ease-[var(--ease-snappy)]",
          )}
          style={percent === null ? undefined : { width: `${percent}%` }}
        />
      </div>
    </div>
  );
}
