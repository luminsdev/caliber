import { useState } from "react";
import {
  ChevronDown,
  ChevronRight,
  File,
  Folder,
  FolderOpen,
} from "lucide-react";
import { formatBytes } from "@/shared/format";
import type { CacheTargetSummary } from "@/shared/ipc";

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
      <div className="flex flex-wrap items-start justify-between gap-3 px-4 py-3">
        <label className="flex min-w-0 flex-1 cursor-pointer items-start gap-3">
          <input
            type="checkbox"
            checked={checked}
            disabled={!selectable || disabled}
            aria-label={`Select ${target.name}`}
            onChange={() => onToggle(target.id)}
            className="mt-0.5 h-4 w-4 shrink-0 rounded border-[var(--border-default)] accent-[var(--accent-solid)] disabled:cursor-not-allowed disabled:opacity-40"
          />
          <div className="min-w-0 space-y-0.5">
            <div className="flex flex-wrap items-center gap-1.5">
              <span className="text-[0.8125rem] font-medium text-[var(--ink-primary)]">
                {target.name}
              </span>
              {!target.exists ? (
                <span className="rounded-md bg-[var(--well)] px-1.5 py-0.5 text-[0.6875rem] text-[var(--ink-muted)]">
                  Not installed
                </span>
              ) : null}
              {target.minAgeHours !== null && target.minAgeHours > 0 ? (
                <span className="rounded-md bg-[var(--signal-info-soft)] px-1.5 py-0.5 text-[0.6875rem] tabular-nums text-[var(--signal-info)]">
                  &gt;{target.minAgeHours}h guard
                </span>
              ) : null}
              {target.skippedRecentCount > 0 ? (
                <span className="rounded-md bg-[var(--well)] px-1.5 py-0.5 text-[0.6875rem] tabular-nums text-[var(--ink-muted)]">
                  {target.skippedRecentCount.toLocaleString()} recent kept
                </span>
              ) : null}
              {target.reparseSkippedCount > 0 ? (
                <span className="rounded-md bg-[var(--well)] px-1.5 py-0.5 text-[0.6875rem] tabular-nums text-[var(--ink-muted)]">
                  {target.reparseSkippedCount.toLocaleString()} link(s) skipped
                </span>
              ) : null}
            </div>
            <p className="text-xs text-[var(--ink-secondary)]">
              {target.impact || target.description}
            </p>
            <p
              className="truncate font-mono text-[0.6875rem] text-[var(--ink-muted)]"
              title={target.rootPath}
            >
              {target.rootPath}
            </p>
          </div>
        </label>

        <div className="flex shrink-0 items-center gap-2.5">
          <div className="text-right tabular-nums">
            <p className="font-mono text-[0.8125rem] font-medium text-[var(--ink-primary)]">
              {formatBytes(target.totalBytes)}
            </p>
            <p className="text-[0.6875rem] text-[var(--ink-muted)]">
              {target.fileCount.toLocaleString()} files
            </p>
          </div>

          <div className="flex items-center gap-1">
            {hasTopEntries ? (
              <button
                type="button"
                aria-expanded={expanded}
                onClick={() => setExpanded((prev) => !prev)}
                className="caliber-pressable inline-flex cursor-pointer items-center gap-1 rounded-lg border border-[var(--border-subtle)] bg-[var(--surface)] px-2 py-1 text-[0.6875rem] font-medium tabular-nums text-[var(--ink-secondary)] hover:bg-[var(--surface-hover)] hover:text-[var(--ink-primary)]"
              >
                {expanded ? (
                  <ChevronDown aria-hidden="true" className="h-3 w-3" />
                ) : (
                  <ChevronRight aria-hidden="true" className="h-3 w-3" />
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
              className="caliber-pressable inline-flex h-7 w-7 cursor-pointer items-center justify-center rounded-lg border border-[var(--border-subtle)] bg-[var(--surface)] text-[var(--ink-secondary)] hover:bg-[var(--surface-hover)] hover:text-[var(--ink-primary)] disabled:cursor-not-allowed disabled:opacity-40"
            >
              <FolderOpen aria-hidden="true" className="h-3.5 w-3.5" />
            </button>
          </div>
        </div>
      </div>

      {expanded && hasTopEntries ? (
        <div className="border-t border-[var(--border-subtle)] bg-[var(--well)]/65 px-4 py-2.5 pl-11">
          <ul className="space-y-1.5 text-xs">
            {target.topEntries.map((entry) => (
              <li
                key={entry.path}
                className="flex items-center justify-between gap-3"
              >
                <div className="flex min-w-0 items-center gap-2">
                  {entry.isDir ? (
                    <Folder
                      aria-hidden="true"
                      className="h-3.5 w-3.5 shrink-0 text-[var(--ink-muted)]"
                    />
                  ) : (
                    <File
                      aria-hidden="true"
                      className="h-3.5 w-3.5 shrink-0 text-[var(--ink-muted)]"
                    />
                  )}
                  <span
                    className="truncate font-mono text-[0.75rem] text-[var(--ink-primary)]"
                    title={entry.path}
                  >
                    {entry.name}
                  </span>
                </div>

                <div className="flex shrink-0 items-center gap-3 tabular-nums">
                  <span className="text-[0.6875rem] text-[var(--ink-muted)]">
                    {entry.daysSinceModified.toLocaleString()}d ago
                  </span>
                  <span className="min-w-[4.5rem] text-right font-mono text-[0.75rem] text-[var(--ink-secondary)]">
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
