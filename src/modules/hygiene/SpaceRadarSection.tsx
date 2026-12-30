import { useState } from "react";
import { ChevronRight } from "lucide-react";
import {
  formatBytes,
  formatCount,
  formatDaysAgo,
  formatLocalDay,
  formatLocalTimestamp,
} from "@/shared/format";
import type { RadarItemKind, SpaceRadarItem } from "@/shared/ipc";
import { SegmentedControl } from "@/shared/ui/SegmentedControl";
import { CopyFeedback, CopyIcon, PathActions } from "./PathActions";
import { SizeBar } from "./SizeBar";
import { useCopyText } from "./useCopyText";

const KIND_LABELS: Record<RadarItemKind, string> = {
  tool_managed: "Tool-Managed",
  virtual_disk: "Virtual Disk",
  app_data: "App Data",
  dotfile_data: "Dotfile Data",
  backup_folder: "Backup",
  large_installer: "Installer",
  custom_root_item: "Custom Folder",
};

/** The scanner lists installers from this size even when the folder threshold is higher. */
const INSTALLER_THRESHOLD_MAX_MB = 100;

/** Smaller changes are normal use and not worth a label. */
const MIN_SHOWN_CHANGE_BYTES = 10 * 1024 ** 2;

type RadarOrder = "size" | "growth";

const ORDER_OPTIONS = [
  { value: "size", label: "Largest" },
  { value: "growth", label: "Grew most" },
] as const satisfies readonly { value: RadarOrder; label: string }[];

/** Bytes added since the earlier scan, or `null` if there is nothing to compare with. */
function growthOf({ bytes, earlier }: SpaceRadarItem): number | null {
  return earlier === null ? null : (bytes ?? 0) - (earlier.bytes ?? 0);
}

function byGrowth(a: SpaceRadarItem, b: SpaceRadarItem): number {
  return (growthOf(b) ?? -Infinity) - (growthOf(a) ?? -Infinity) || 0;
}

/** Names the scan that the rows are compared with. */
function describeComparison(items: readonly SpaceRadarItem[]): string | null {
  const scans = new Set(
    items.flatMap((item) => (item.earlier ? [item.earlier.scannedAt] : [])),
  );
  const [scannedAt] = scans;
  if (scannedAt === undefined) return null;
  return scans.size === 1
    ? `compared with ${formatLocalDay(scannedAt)}`
    : "compared with earlier scans";
}

function GrowthLabel({ item }: { item: SpaceRadarItem }) {
  const growth = growthOf(item);
  if (item.earlier === null || growth === null) return null;
  const when = formatLocalTimestamp(item.earlier.scannedAt);
  if (item.earlier.bytes === null) {
    return (
      <p
        title={`The scan of ${when} did not see it`}
        className="text-xs font-medium text-[var(--ink-secondary)]"
      >
        First seen
      </p>
    );
  }
  if (Math.abs(growth) < MIN_SHOWN_CHANGE_BYTES) return null;
  return (
    <p
      title={`${formatBytes(item.earlier.bytes)} on ${when}`}
      className="text-xs font-medium text-[var(--ink-primary)]"
    >
      <span className="sr-only">{growth > 0 ? "Grew by " : "Shrank by "}</span>
      <span aria-hidden="true">{growth > 0 ? "+" : "\u2212"}</span>
      {formatBytes(Math.abs(growth))}
    </p>
  );
}

export interface SpaceRadarSectionProps {
  /** Largest first. */
  items: readonly SpaceRadarItem[];
  thresholdMb: number;
  /** Replaces the empty message while results are still missing. */
  emptyLabel: string | null;
  canExplore: boolean;
  onExplore: (item: SpaceRadarItem) => void;
  onRevealPath: (path: string) => void;
}

export function SpaceRadarSection({
  items,
  thresholdMb,
  emptyLabel,
  canExplore,
  onExplore,
  onRevealPath,
}: SpaceRadarSectionProps) {
  const copyText = useCopyText();
  const [order, setOrder] = useState<RadarOrder>("size");
  const comparison = describeComparison(items);
  const rows =
    order === "growth" && comparison !== null
      ? [...items].sort(byGrowth)
      : items;

  const totalBytes = items.reduce((sum, item) => sum + (item.bytes ?? 0), 0);
  const largestBytes = Math.max(1, ...items.map((item) => item.bytes ?? 0));
  const installerThresholdMb = Math.min(
    thresholdMb,
    INSTALLER_THRESHOLD_MAX_MB,
  );

  return (
    <section aria-labelledby="space-radar-heading" className="space-y-2">
      <div className="flex flex-wrap items-baseline justify-between gap-x-4 gap-y-1">
        <div className="flex flex-wrap items-baseline gap-x-2">
          <h2
            id="space-radar-heading"
            className="text-[0.9375rem] font-semibold text-[var(--ink-primary)]"
          >
            Space Radar
          </h2>
          <span className="text-[0.8125rem] tabular-nums text-[var(--ink-muted)]">
            Folders from {thresholdMb.toLocaleString()} MB, installers from{" "}
            {installerThresholdMb.toLocaleString()} MB
          </span>
        </div>
        {items.length > 0 ? (
          <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
            <span className="text-[0.8125rem] tabular-nums text-[var(--ink-muted)]">
              {formatBytes(totalBytes)} in {formatCount(items.length, "place")}
              {comparison !== null ? `, ${comparison}` : null}
            </span>
            {comparison !== null ? (
              <SegmentedControl
                size="compact"
                ariaLabel="Order of the folders"
                options={ORDER_OPTIONS}
                value={order}
                onChange={setOrder}
              />
            ) : null}
          </div>
        ) : null}
      </div>

      <CopyFeedback {...copyText} />

      {items.length === 0 ? (
        <p className="border-y border-[var(--border-subtle)] px-5 py-6 text-center text-[0.8125rem] text-[var(--ink-muted)]">
          {emptyLabel ??
            "Nothing above these sizes was found in the measured locations."}
        </p>
      ) : (
        <ul className="caliber-ledger">
          {rows.map((item) => (
            <li
              key={item.id}
              className="grid grid-cols-[minmax(0,1fr)_auto] items-start gap-x-4 gap-y-2 py-3 @3xl:grid-cols-[minmax(0,1fr)_minmax(8rem,14rem)_auto]"
            >
              <div className="min-w-0 space-y-0.5">
                <div className="flex flex-wrap items-center gap-1.5">
                  {item.isFolder ? (
                    <button
                      type="button"
                      data-radar-path={item.path}
                      disabled={!canExplore}
                      aria-label={`Look inside ${item.name}`}
                      title="Look inside"
                      onClick={() => onExplore(item)}
                      className="-ml-1.5 inline-flex cursor-pointer items-center gap-1 rounded-md py-0.5 pr-1 pl-1.5 text-left text-[0.875rem] font-medium text-[var(--ink-primary)] hover:bg-[var(--fill)] disabled:cursor-default disabled:hover:bg-transparent"
                    >
                      {item.name}
                      <ChevronRight
                        aria-hidden="true"
                        className="h-3.5 w-3.5 shrink-0 text-[var(--ink-muted)]"
                      />
                    </button>
                  ) : (
                    <span className="py-0.5 text-[0.875rem] font-medium text-[var(--ink-primary)]">
                      {item.name}
                    </span>
                  )}
                  <span className="rounded-md bg-[var(--fill)] px-1.5 py-0.5 text-xs text-[var(--ink-secondary)]">
                    {KIND_LABELS[item.kind]}
                  </span>
                  {item.truncated ? (
                    <span className="rounded-md bg-[var(--signal-warn-soft)] px-1.5 py-0.5 text-xs text-[var(--signal-warn)]">
                      Partial count
                    </span>
                  ) : null}
                </div>
                <p className="text-[0.8125rem] text-[var(--ink-secondary)]">
                  {item.reason}
                </p>
                {item.recommendedCommand ? (
                  <p className="flex flex-wrap items-center gap-1.5 text-[0.8125rem] text-[var(--ink-secondary)]">
                    To clean it, run
                    <button
                      type="button"
                      aria-label={`Copy ${item.recommendedCommand} for ${item.name}`}
                      title="Copy command"
                      onClick={() => void copyText.copy(item.recommendedCommand!)}
                      className="caliber-pressable inline-flex cursor-pointer items-center gap-1.5 rounded-md bg-[var(--fill)] px-2 py-0.5 font-mono text-xs text-[var(--ink-primary)] hover:bg-[var(--fill-hover)]"
                    >
                      {item.recommendedCommand}
                      <CopyIcon
                        copied={copyText.copiedText === item.recommendedCommand}
                      />
                    </button>
                  </p>
                ) : null}
                <p
                  className="truncate font-mono text-xs text-[var(--ink-muted)]"
                  title={item.path}
                >
                  {item.path}
                </p>
              </div>

              <div className="order-last col-span-2 @3xl:order-none @3xl:col-span-1 @3xl:pt-2">
                <SizeBar share={(item.bytes ?? 0) / largestBytes} />
              </div>

              <div className="flex items-start gap-3">
                <div className="w-20 text-right tabular-nums">
                  <p className="text-[0.9375rem] font-semibold text-[var(--ink-primary)]">
                    {formatBytes(item.bytes)}
                  </p>
                  <GrowthLabel item={item} />
                  <p className="text-xs text-[var(--ink-muted)]">
                    {formatDaysAgo(item.daysSinceModified)}
                  </p>
                </div>
                <PathActions
                  name={item.name}
                  path={item.path}
                  isFolder={item.isFolder}
                  copyText={copyText}
                  onRevealPath={onRevealPath}
                />
              </div>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}
