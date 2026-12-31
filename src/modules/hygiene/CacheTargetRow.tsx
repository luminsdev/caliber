import { useState } from "react";
import {
  ChevronDown,
  ChevronRight,
  File,
  Folder,
  FolderOpen,
} from "lucide-react";
import { formatBytes, formatDaysAgo } from "@/shared/format";
import type { CacheTargetSummary } from "@/shared/ipc";
import { cn } from "@/shared/ui/cn";

export interface CacheTargetRowProps {
  target: CacheTargetSummary;
  checked: boolean;
  disabled: boolean;
  onToggle: (id: string) => void;
  onRevealPath: (path: string) => void;
}

export function CacheTargetRow({
  target,
  checked,
  disabled,
  onToggle,
  onRevealPath,
}: CacheTargetRowProps) {
  const [expanded, setExpanded] = useState(false);

  const selectable = target.exists && (target.totalBytes ?? 0) > 0;
  const hasTopEntries = target.topEntries.length > 0;
  const topEntryCountLabel =
    target.topEntries.length === 1
      ? "1 item"
      : `${target.topEntries.length.toLocaleString()} items`;

  return (
    <div>
      <div className="flex flex-wrap items-start justify-between gap-3 py-3">
        <label className="flex min-w-0 flex-1 basis-[240px] cursor-pointer items-start gap-3">
          <input
            type="checkbox"
            checked={checked}
            disabled={!selectable || disabled}
            aria-label={`Select ${target.name}`}
            onChange={() => onToggle(target.id)}
            className="caliber-check mt-0.5"
          />
          <div className="min-w-0 space-y-0.5">
            <div className="flex flex-wrap items-center gap-1.5">
              <span className="text-[0.9375rem] font-medium text-[var(--ink-primary)]">
                {target.name}
              </span>
              {!target.exists ? (
                <span className="rounded-md bg-[var(--fill)] px-1.5 py-0.5 text-xs text-[var(--ink-muted)]">
                  Not installed
                </span>
              ) : null}
              {target.minAgeHours !== null && target.minAgeHours > 0 ? (
                <span className="rounded-md bg-[var(--signal-info-soft)] px-1.5 py-0.5 text-xs tabular-nums text-[var(--signal-info)]">
                  &gt;{target.minAgeHours}h guard
                </span>
              ) : null}
              {target.skippedRecentCount > 0 ? (
                <span className="rounded-md bg-[var(--fill)] px-1.5 py-0.5 text-xs tabular-nums text-[var(--ink-muted)]">
                  {target.skippedRecentCount.toLocaleString()} recent kept
                </span>
              ) : null}
              {target.reparseSkippedCount > 0 ? (
                <span className="rounded-md bg-[var(--fill)] px-1.5 py-0.5 text-xs tabular-nums text-[var(--ink-muted)]">
                  {target.reparseSkippedCount.toLocaleString()} link(s) skipped
                </span>
              ) : null}
            </div>
            <p className="text-[0.875rem] text-[var(--ink-secondary)]">
              {target.impact || target.description}
            </p>
            <p
              className="truncate font-mono text-xs text-[var(--ink-muted)]"
              title={target.rootPath}
            >
              {target.rootPath}
            </p>
          </div>
        </label>

        <div className="flex shrink-0 items-center gap-2.5">
          <div className="text-right tabular-nums">
            <p
              className={cn(
                "text-[1rem] font-semibold tabular-nums",
                checked ? "text-[var(--accent)]" : "text-[var(--ink-primary)]",
              )}
            >
              {formatBytes(target.totalBytes)}
            </p>
            <p className="text-xs text-[var(--ink-muted)]">
              {target.fileCount.toLocaleString()} files
            </p>
          </div>

          <div className="flex items-center gap-1">
            {hasTopEntries ? (
              <button
                type="button"
                aria-expanded={expanded}
                onClick={() => setExpanded((prev) => !prev)}
                className="caliber-pressable caliber-btn caliber-btn-sm tabular-nums"
              >
                {expanded ? (
                  <ChevronDown aria-hidden="true" className="h-3.5 w-3.5" />
                ) : (
                  <ChevronRight aria-hidden="true" className="h-3.5 w-3.5" />
                )}
                {topEntryCountLabel}
              </button>
            ) : null}

            <button
              type="button"
              disabled={!target.exists}
              aria-label={`Open ${target.name} folder`}
              title={
                target.exists
                  ? "Open folder in File Explorer"
                  : "Folder is not present on disk"
              }
              onClick={() => onRevealPath(target.rootPath)}
              className="caliber-pressable caliber-btn caliber-btn-icon caliber-btn-quiet caliber-btn-sm"
            >
              <FolderOpen aria-hidden="true" className="h-4 w-4" />
            </button>
          </div>
        </div>
      </div>

      {expanded && hasTopEntries ? (
        <div className="border-t border-[var(--border-subtle)] bg-[var(--fill)] px-4 py-2.5 pl-11">
          <ul className="space-y-1.5 text-[0.875rem]">
            {target.topEntries.map((entry) => (
              <li
                key={entry.path}
                className="flex items-center justify-between gap-3"
              >
                <div className="flex min-w-0 items-center gap-2">
                  {entry.isDir ? (
                    <Folder
                      aria-hidden="true"
                      className="h-4 w-4 shrink-0 text-[var(--ink-muted)]"
                    />
                  ) : (
                    <File
                      aria-hidden="true"
                      className="h-4 w-4 shrink-0 text-[var(--ink-muted)]"
                    />
                  )}
                  <span
                    className="truncate font-mono text-[0.875rem] text-[var(--ink-primary)]"
                    title={entry.path}
                  >
                    {entry.name}
                  </span>
                </div>

                <div className="flex shrink-0 items-center gap-3 tabular-nums">
                  <span className="text-xs text-[var(--ink-muted)]">
                    {formatDaysAgo(entry.daysSinceModified)}
                  </span>
                  <span className="min-w-[4.5rem] text-right text-[0.875rem] tabular-nums text-[var(--ink-secondary)]">
                    {formatBytes(entry.bytes)}
                  </span>
                </div>
              </li>
            ))}
          </ul>
        </div>
      ) : null}
    </div>
  );
}
