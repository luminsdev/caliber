import { useEffect, useRef, useState } from "react";
import { Check, Copy, FolderOpen } from "lucide-react";
import { formatBytes, formatDaysAgo } from "@/shared/format";
import type { RadarItemKind, SpaceRadarItem } from "@/shared/ipc";

const KIND_LABELS: Record<RadarItemKind, string> = {
  tool_managed: "Tool-Managed",
  virtual_disk: "Virtual Disk",
  app_data: "App Data",
  dotfile_data: "Dotfile Data",
  backup_folder: "Backup",
  large_installer: "Installer",
  custom_root_item: "Custom Folder",
};

const COPIED_FEEDBACK_MS = 2000;
/** The scanner lists installers from this size even when the folder threshold is higher. */
const INSTALLER_THRESHOLD_MAX_MB = 100;

const ICON_BUTTON_CLASS =
  "caliber-pressable inline-flex h-7 w-7 cursor-pointer items-center justify-center rounded-lg bg-[var(--fill)] text-[var(--ink-secondary)] hover:bg-[var(--fill-hover)] hover:text-[var(--ink-primary)]";

export interface SpaceRadarSectionProps {
  /** Largest first. */
  items: readonly SpaceRadarItem[];
  thresholdMb: number;
  /** Replaces the empty message while results are still missing. */
  emptyLabel: string | null;
  onRevealPath: (path: string) => void;
}

export function SpaceRadarSection({
  items,
  thresholdMb,
  emptyLabel,
  onRevealPath,
}: SpaceRadarSectionProps) {
  const [copiedText, setCopiedText] = useState<string | null>(null);
  const [copyError, setCopyError] = useState<string | null>(null);
  const copyTimerRef = useRef<number | undefined>(undefined);

  useEffect(() => () => window.clearTimeout(copyTimerRef.current), []);

  const handleCopy = async (text: string) => {
    setCopyError(null);
    try {
      await navigator.clipboard.writeText(text);
      setCopiedText(text);
      window.clearTimeout(copyTimerRef.current);
      copyTimerRef.current = window.setTimeout(
        () => setCopiedText(null),
        COPIED_FEEDBACK_MS,
      );
    } catch {
      setCopyError("Could not copy text to the clipboard.");
    }
  };

  const copyIcon = (text: string) =>
    copiedText === text ? (
      <Check
        aria-hidden="true"
        className="h-3.5 w-3.5 text-[var(--signal-ok)]"
      />
    ) : (
      <Copy aria-hidden="true" className="h-3.5 w-3.5" />
    );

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
          <span className="text-[0.8125rem] tabular-nums text-[var(--ink-muted)]">
            {formatBytes(totalBytes)} in {items.length.toLocaleString()}{" "}
            {items.length === 1 ? "place" : "places"}
          </span>
        ) : null}
      </div>

      <p role="status" className="sr-only">
        {copiedText ? "Copied to the clipboard." : ""}
      </p>
      {copyError ? (
        <p role="alert" className="text-[0.8125rem] text-[var(--signal-warn)]">
          {copyError}
        </p>
      ) : null}

      {items.length === 0 ? (
        <p className="border-y border-[var(--border-subtle)] px-5 py-6 text-center text-[0.8125rem] text-[var(--ink-muted)]">
          {emptyLabel ??
            "Nothing above these sizes was found in the measured locations."}
        </p>
      ) : (
        <ul className="caliber-ledger">
          {items.map((item) => (
            <li
              key={item.id}
              className="grid grid-cols-[minmax(0,1fr)_auto] items-start gap-x-4 gap-y-2 py-3 @3xl:grid-cols-[minmax(0,1fr)_minmax(8rem,14rem)_auto]"
            >
              <div className="min-w-0 space-y-0.5">
                <div className="flex flex-wrap items-center gap-1.5">
                  <span className="text-[0.875rem] font-medium text-[var(--ink-primary)]">
                    {item.name}
                  </span>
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
                      aria-label={`Copy command for ${item.name}`}
                      title="Copy command"
                      onClick={() => void handleCopy(item.recommendedCommand!)}
                      className="caliber-pressable inline-flex cursor-pointer items-center gap-1.5 rounded-md bg-[var(--fill)] px-2 py-0.5 font-mono text-xs text-[var(--ink-primary)] hover:bg-[var(--fill-hover)]"
                    >
                      {item.recommendedCommand}
                      {copyIcon(item.recommendedCommand)}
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
                {/* The size is written next to the bar, so the bar itself is decoration. */}
                <div
                  aria-hidden="true"
                  className="h-1.5 w-full overflow-hidden rounded-full bg-[var(--fill)]"
                >
                  <div
                    className="h-full rounded-full bg-[var(--ink-secondary)]"
                    style={{
                      width: `${Math.max(1, ((item.bytes ?? 0) / largestBytes) * 100)}%`,
                    }}
                  />
                </div>
              </div>

              <div className="flex items-start gap-3">
                <div className="w-20 text-right tabular-nums">
                  <p className="text-[0.9375rem] font-semibold text-[var(--ink-primary)]">
                    {formatBytes(item.bytes)}
                  </p>
                  <p className="text-xs text-[var(--ink-muted)]">
                    {formatDaysAgo(item.daysSinceModified)}
                  </p>
                </div>
                <div className="flex gap-1.5">
                  <button
                    type="button"
                    aria-label={`Copy path for ${item.name}`}
                    title="Copy path"
                    onClick={() => void handleCopy(item.path)}
                    className={ICON_BUTTON_CLASS}
                  >
                    {copyIcon(item.path)}
                  </button>
                  <button
                    type="button"
                    aria-label={`Open ${item.name} folder`}
                    title="Open folder in File Explorer"
                    onClick={() => onRevealPath(item.path)}
                    className={ICON_BUTTON_CLASS}
                  >
                    <FolderOpen aria-hidden="true" className="h-3.5 w-3.5" />
                  </button>
                </div>
              </div>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}
