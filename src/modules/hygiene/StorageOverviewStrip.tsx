import {
  AlertTriangle,
  ExternalLink,
  HardDrive,
  RefreshCw,
} from "lucide-react";
import { formatBytes } from "@/shared/format";
import type { DriveStorageOverview } from "@/shared/ipc";

export interface StorageOverviewStripProps {
  overview: DriveStorageOverview | null;
  loading: boolean;
  error: string | null;
  onRefresh: () => void;
  onOpenRecycleBin: () => void;
}

export function StorageOverviewStrip({
  overview,
  loading,
  error,
  onRefresh,
  onOpenRecycleBin,
}: StorageOverviewStripProps) {
  if (loading && !overview) {
    return (
      <div
        aria-busy="true"
        aria-label="Loading drive storage overview"
        className="flex flex-col gap-3 rounded-xl border border-[var(--border-subtle)] bg-[var(--surface-raised)] px-4 py-3 @3xl:flex-row @3xl:items-center @3xl:justify-between @3xl:gap-4"
      >
        <div className="w-full min-w-0 space-y-2 @3xl:min-w-[220px] @3xl:flex-1">
          <div className="flex items-center justify-between gap-3">
            <span className="caliber-skeleton h-4 w-36 rounded-md" />
            <span className="caliber-skeleton h-4 w-44 rounded-md" />
          </div>
          <div className="caliber-skeleton h-1.5 w-full rounded-full" />
        </div>
        <div className="flex flex-wrap items-center justify-between gap-3 border-t border-[var(--border-subtle)] pt-2.5 @3xl:w-auto @3xl:shrink-0 @3xl:justify-start @3xl:border-t-0 @3xl:border-l @3xl:pt-0 @3xl:pl-4">
          <span className="caliber-skeleton h-4 w-40 rounded-md" />
          <span className="caliber-skeleton h-7 w-28 rounded-lg" />
        </div>
      </div>
    );
  }

  if (!overview && error) {
    return (
      <div
        role="status"
        className="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-[var(--border-subtle)] bg-[var(--surface-raised)] px-4 py-3 text-[0.8125rem]"
      >
        <div className="flex min-w-0 items-center gap-2 text-[var(--ink-secondary)]">
          <HardDrive
            aria-hidden="true"
            className="h-4 w-4 shrink-0 text-[var(--ink-muted)]"
          />
          <span className="min-w-0 break-words">
            Drive storage overview is currently unavailable ({error}). You can
            still run cache scans below.
          </span>
        </div>
        <button
          type="button"
          onClick={onRefresh}
          className="caliber-pressable inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-[var(--border-default)] bg-[var(--surface)] px-2.5 py-1 text-[0.8125rem] font-medium text-[var(--ink-primary)] hover:bg-[var(--surface-hover)]"
        >
          <RefreshCw aria-hidden="true" className="h-3.5 w-3.5" />
          Retry
        </button>
      </div>
    );
  }

  if (!overview) {
    return null;
  }

  const totalBytes = overview.totalBytes ?? 0;
  const freeBytes = overview.freeBytes ?? 0;
  const usedBytes = overview.usedBytes ?? Math.max(0, totalBytes - freeBytes);
  const hasValidTotal = totalBytes > 0 && Number.isFinite(totalBytes);
  const usedRatio = hasValidTotal
    ? Math.max(0, Math.min(1, usedBytes / totalBytes))
    : 0;
  const freeRatio = hasValidTotal
    ? Math.max(0, Math.min(1, freeBytes / totalBytes))
    : 1;
  const usedPercent = Math.round(usedRatio * 100);

  const healthLevel =
    hasValidTotal && freeRatio < 0.08
      ? "danger"
      : hasValidTotal && freeRatio < 0.15
        ? "warn"
        : "ok";

  const barFillClass =
    healthLevel === "danger"
      ? "bg-[var(--signal-danger)]"
      : healthLevel === "warn"
        ? "bg-[var(--signal-warn)]"
        : "bg-[var(--accent-solid)]";

  const recycleLabel = overview.recycleBinItems === 1 ? "item" : "items";

  return (
    <section
      aria-label="Drive storage overview"
      className="flex flex-col gap-3 rounded-xl border border-[var(--border-subtle)] bg-[var(--surface-raised)] px-4 py-3 @3xl:flex-row @3xl:items-center @3xl:justify-between @3xl:gap-4"
    >
      <div className="w-full min-w-0 space-y-2 @3xl:min-w-[240px] @3xl:flex-1">
        <div className="flex flex-wrap items-baseline justify-between gap-2 text-[0.8125rem]">
          <div className="flex flex-wrap items-center gap-2">
            <HardDrive
              aria-hidden="true"
              className="h-3.5 w-3.5 shrink-0 text-[var(--ink-muted)]"
            />
            <span className="font-mono text-[0.875rem] font-semibold text-[var(--ink-primary)]">
              {overview.driveRoot}
            </span>
            {healthLevel === "danger" ? (
              <span className="inline-flex items-center gap-1 rounded-md bg-[var(--signal-danger-soft)] px-1.5 py-0.5 text-xs font-medium text-[var(--signal-danger)]">
                <AlertTriangle aria-hidden="true" className="h-3 w-3" />
                Low space
              </span>
            ) : healthLevel === "warn" ? (
              <span className="inline-flex items-center gap-1 rounded-md bg-[var(--signal-warn-soft)] px-1.5 py-0.5 text-xs font-medium text-[var(--signal-warn)]">
                <AlertTriangle aria-hidden="true" className="h-3 w-3" />
                Getting full
              </span>
            ) : null}
          </div>

          <div className="flex flex-wrap items-baseline gap-2.5 tabular-nums">
            <span className="text-[var(--ink-secondary)]">
              <strong className="font-medium text-[var(--ink-primary)]">
                {formatBytes(usedBytes)}
              </strong>{" "}
              / {formatBytes(totalBytes)}
              {hasValidTotal ? ` (${usedPercent}%)` : ""}
            </span>
            <span className="font-medium text-[var(--ink-primary)]">
              {formatBytes(freeBytes)} free
            </span>
          </div>
        </div>

        <div
          role="progressbar"
          aria-label={`Drive ${overview.driveRoot} space used`}
          aria-valuemin={0}
          aria-valuemax={100}
          aria-valuenow={hasValidTotal ? usedPercent : 0}
          className="h-1.5 w-full overflow-hidden rounded-full bg-[var(--well)]"
        >
          <div
            className={`h-full rounded-full transition-[width] duration-180 ease-[var(--ease-snappy)] ${barFillClass}`}
            style={{ width: `${usedPercent}%` }}
          />
        </div>
      </div>

      <div className="flex flex-wrap items-center justify-between gap-3 border-t border-[var(--border-subtle)] pt-2.5 text-[0.8125rem] @3xl:w-auto @3xl:shrink-0 @3xl:justify-start @3xl:border-t-0 @3xl:border-l @3xl:pt-0 @3xl:pl-4">
        <span className="tabular-nums text-[var(--ink-secondary)]">
          Recycle Bin:{" "}
          <strong className="font-medium text-[var(--ink-primary)]">
            {formatBytes(overview.recycleBinBytes)}
          </strong>{" "}
          ({overview.recycleBinItems.toLocaleString()} {recycleLabel})
        </span>
        <button
          type="button"
          onClick={onOpenRecycleBin}
          className="caliber-pressable inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-[var(--border-default)] bg-[var(--surface)] px-2.5 py-1 text-[0.8125rem] font-medium text-[var(--ink-primary)] hover:bg-[var(--surface-hover)]"
        >
          <ExternalLink aria-hidden="true" className="h-3.5 w-3.5" />
          Open Recycle Bin
        </button>
      </div>
    </section>
  );
}
