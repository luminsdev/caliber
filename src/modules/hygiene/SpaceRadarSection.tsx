import { useEffect, useRef, useState } from "react";
import { Check, Copy, Eye, FolderOpen, Terminal } from "lucide-react";
import { formatBytes } from "@/shared/format";
import type { RadarItemKind, SpaceRadarItem } from "@/shared/ipc";

const HEAVY_KIND_LABELS: Record<RadarItemKind, string> = {
  tool_managed: "Tool-Managed",
  virtual_disk: "Virtual Disk",
  app_data: "App Data",
  dotfile_data: "Dotfile Data",
  backup_folder: "Backup",
  large_installer: "Installer",
  custom_root_item: "Custom Root",
};

export interface SpaceRadarSectionProps {
  items: SpaceRadarItem[];
  radarThresholdMb: number;
  radarRan: boolean;
  /** Replaces the empty message while results are still missing. */
  missingLabel: string | null;
  onRevealPath: (path: string) => void;
  onCopyError?: (message: string) => void;
}

export function SpaceRadarSection({
  items,
  radarThresholdMb,
  radarRan,
  missingLabel,
  onRevealPath,
  onCopyError,
}: SpaceRadarSectionProps) {
  const [copiedKey, setCopiedKey] = useState<string | null>(null);
  const [copyErrorMessage, setCopyErrorMessage] = useState<string | null>(null);
  const mountedRef = useRef(true);
  const copyTimerRef = useRef<number | null>(null);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      if (copyTimerRef.current !== null) {
        window.clearTimeout(copyTimerRef.current);
        copyTimerRef.current = null;
      }
    };
  }, []);

  const handleCopyText = async (key: string, value: string) => {
    setCopyErrorMessage(null);
    if (typeof navigator === "undefined" || !navigator.clipboard?.writeText) {
      const msg = "Clipboard is unavailable in this environment.";
      setCopyErrorMessage(msg);
      onCopyError?.(msg);
      return;
    }

    try {
      await navigator.clipboard.writeText(value);
      if (!mountedRef.current) return;
      if (copyTimerRef.current !== null) {
        window.clearTimeout(copyTimerRef.current);
      }
      setCopiedKey(key);
      copyTimerRef.current = window.setTimeout(() => {
        copyTimerRef.current = null;
        if (mountedRef.current) {
          setCopiedKey(null);
        }
      }, 2000);
    } catch {
      if (!mountedRef.current) return;
      const msg = "Could not copy text to the clipboard.";
      setCopyErrorMessage(msg);
      onCopyError?.(msg);
    }
  };

  const totalBytes = items.reduce((sum, item) => sum + (item.bytes ?? 0), 0);
  const toolManagedItems = items.filter(
    (item) => item.kind === "tool_managed" || item.kind === "virtual_disk",
  );
  const heavyItems = items.filter(
    (item) => item.kind !== "tool_managed" && item.kind !== "virtual_disk",
  );
  const installerThresholdMb = Math.min(radarThresholdMb, 100);
  const itemCountLabel =
    items.length === 1 ? "1 item" : `${items.length.toLocaleString()} items`;

  return (
    <section aria-labelledby="space-radar-heading" className="space-y-3">
      <div className="flex flex-wrap items-baseline justify-between gap-2">
        <div className="flex flex-wrap items-center gap-2">
          <h2
            id="space-radar-heading"
            className="text-[0.9375rem] font-semibold text-[var(--ink-primary)]"
          >
            Space Radar · Read-Only
          </h2>
          <span className="inline-flex items-center gap-1 rounded-md bg-[var(--signal-info-soft)] px-1.5 py-0.5 text-xs font-medium text-[var(--signal-info)]">
            <Eye aria-hidden="true" className="h-3 w-3" />
            Never auto-deleted
          </span>
        </div>
        <span className="font-mono text-[0.8125rem] tabular-nums text-[var(--ink-muted)]">
          {formatBytes(totalBytes)} · {itemCountLabel}
        </span>
      </div>

      {copyErrorMessage ? (
        <p
          role="status"
          className="rounded-xl border border-[color-mix(in_oklab,var(--signal-warn)_30%,transparent)] bg-[var(--signal-warn-soft)] px-3.5 py-2 text-[0.8125rem] text-[var(--ink-secondary)]"
        >
          {copyErrorMessage}
        </p>
      ) : null}

      {items.length === 0 ? (
        <div className="rounded-xl border border-dashed border-[var(--border-default)] bg-[var(--well)]/60 px-5 py-6 text-center text-[0.8125rem] text-[var(--ink-muted)]">
          {missingLabel ? (
            <p>{missingLabel}</p>
          ) : radarRan ? (
            <p>
              No tool-managed stores, installers, or folders above{" "}
              <span className="tabular-nums">
                {radarThresholdMb.toLocaleString()} MB
              </span>{" "}
              were found.
            </p>
          ) : (
            <p>
              Space Radar was not included in the last scan. Enable{" "}
              <strong className="text-[var(--ink-primary)]">Space Radar</strong>{" "}
              above and run a dry-run scan to inspect large tool-managed stores
              and heavy folders without modifying anything.
            </p>
          )}
        </div>
      ) : (
        <div className="space-y-4">
          {toolManagedItems.length > 0 ? (
            <div className="space-y-2">
              <div className="flex items-baseline justify-between gap-2">
                <h3 className="text-[0.8125rem] font-semibold text-[var(--ink-secondary)]">
                  Tool-Managed
                </h3>
                <span className="font-mono text-xs tabular-nums text-[var(--ink-muted)]">
                  {formatBytes(
                    toolManagedItems.reduce(
                      (sum, item) => sum + (item.bytes ?? 0),
                      0,
                    ),
                  )}
                </span>
              </div>

              <div className="divide-y divide-[var(--border-subtle)] overflow-hidden rounded-xl border border-[var(--border-subtle)] bg-[var(--surface-raised)]">
                {toolManagedItems.map((item) => {
                  const cmdKey = `cmd:${item.id}`;
                  const isCopied = copiedKey === cmdKey;
                  return (
                    <div
                      key={item.id}
                      className="flex flex-wrap items-start justify-between gap-3 px-4 py-3"
                    >
                      <div className="min-w-0 flex-1 space-y-1">
                        <div className="flex flex-wrap items-center gap-1.5">
                          <span className="text-[0.875rem] font-medium text-[var(--ink-primary)]">
                            {item.name}
                          </span>
                          {item.truncated ? (
                            <span className="rounded-md bg-[var(--well)] px-1.5 py-0.5 text-xs text-[var(--ink-muted)]">
                              Partial count
                            </span>
                          ) : null}
                        </div>
                        <p className="text-[0.8125rem] text-[var(--ink-secondary)]">
                          {item.reason}
                        </p>
                        <p
                          className="truncate font-mono text-xs text-[var(--ink-muted)]"
                          title={item.path}
                        >
                          {item.path}
                        </p>
                        {item.recommendedCommand ? (
                          <div className="flex flex-wrap items-center gap-2 pt-0.5">
                            <code className="inline-flex items-center gap-1.5 rounded-md bg-[var(--well)] px-2 py-0.5 font-mono text-xs text-[var(--ink-primary)]">
                              <Terminal
                                aria-hidden="true"
                                className="h-3 w-3 shrink-0 text-[var(--ink-muted)]"
                              />
                              {item.recommendedCommand}
                            </code>
                          </div>
                        ) : null}
                      </div>

                      <div className="flex shrink-0 items-center gap-2">
                        <div className="text-right font-mono tabular-nums">
                          <p className="text-[0.875rem] font-medium text-[var(--ink-primary)]">
                            {formatBytes(item.bytes)}
                          </p>
                        </div>

                        {item.recommendedCommand ? (
                          <button
                            type="button"
                            aria-label={`Copy command for ${item.name}`}
                            onClick={() =>
                              void handleCopyText(
                                cmdKey,
                                item.recommendedCommand!,
                              )
                            }
                            className="caliber-pressable inline-flex cursor-pointer items-center gap-1 rounded-lg border border-[var(--border-subtle)] bg-[var(--surface)] px-2.5 py-1 text-[0.8125rem] font-medium text-[var(--ink-primary)] hover:bg-[var(--surface-hover)]"
                          >
                            {isCopied ? (
                              <Check
                                aria-hidden="true"
                                className="h-3.5 w-3.5 text-[var(--signal-ok)]"
                              />
                            ) : (
                              <Copy
                                aria-hidden="true"
                                className="h-3.5 w-3.5 text-[var(--ink-muted)]"
                              />
                            )}
                            {isCopied ? "Copied" : "Copy command"}
                          </button>
                        ) : null}

                        <button
                          type="button"
                          aria-label={`Open ${item.name} folder`}
                          title="Open folder in File Explorer"
                          onClick={() => onRevealPath(item.path)}
                          className="caliber-pressable inline-flex h-7 w-7 cursor-pointer items-center justify-center rounded-lg border border-[var(--border-subtle)] bg-[var(--surface)] text-[var(--ink-secondary)] hover:bg-[var(--surface-hover)] hover:text-[var(--ink-primary)]"
                        >
                          <FolderOpen aria-hidden="true" className="h-3.5 w-3.5" />
                        </button>
                      </div>
                    </div>
                  );
                })}
              </div>
            </div>
          ) : null}

          {heavyItems.length > 0 ? (
            <div className="space-y-2">
              <div className="flex items-baseline justify-between gap-2">
                <h3 className="text-[0.8125rem] font-semibold tabular-nums text-[var(--ink-secondary)]">
                  Heavy Folders (&gt;= {radarThresholdMb.toLocaleString()} MB)
                  &amp; Installers (&gt;={" "}
                  {installerThresholdMb.toLocaleString()} MB)
                </h3>
                <span className="font-mono text-xs tabular-nums text-[var(--ink-muted)]">
                  {formatBytes(
                    heavyItems.reduce(
                      (sum, item) => sum + (item.bytes ?? 0),
                      0,
                    ),
                  )}
                </span>
              </div>

              <div className="divide-y divide-[var(--border-subtle)] overflow-hidden rounded-xl border border-[var(--border-subtle)] bg-[var(--surface-raised)]">
                {heavyItems.map((item) => {
                  const pathKey = `path:${item.id}`;
                  const isCopied = copiedKey === pathKey;
                  const kindLabel = HEAVY_KIND_LABELS[item.kind];

                  return (
                    <div
                      key={item.id}
                      className="flex flex-wrap items-start justify-between gap-3 px-4 py-3"
                    >
                      <div className="min-w-0 flex-1 space-y-0.5">
                        <div className="flex flex-wrap items-center gap-1.5">
                          <span className="text-[0.875rem] font-medium text-[var(--ink-primary)]">
                            {item.name}
                          </span>
                          <span className="rounded-md bg-[var(--well)] px-1.5 py-0.5 text-xs text-[var(--ink-secondary)]">
                            {kindLabel}
                          </span>
                          <span className="text-xs tabular-nums text-[var(--ink-muted)]">
                            {item.daysSinceModified.toLocaleString()}d ago
                          </span>
                          {item.truncated ? (
                            <span className="rounded-md bg-[var(--well)] px-1.5 py-0.5 text-xs text-[var(--ink-muted)]">
                              Partial count
                            </span>
                          ) : null}
                        </div>
                        <p className="text-[0.8125rem] text-[var(--ink-secondary)]">
                          {item.reason}
                        </p>
                        <p
                          className="truncate font-mono text-xs text-[var(--ink-muted)]"
                          title={item.path}
                        >
                          {item.path}
                        </p>
                      </div>

                      <div className="flex shrink-0 items-center gap-2">
                        <div className="text-right font-mono tabular-nums">
                          <p className="text-[0.875rem] font-medium text-[var(--ink-primary)]">
                            {formatBytes(item.bytes)}
                          </p>
                        </div>

                        <button
                          type="button"
                          aria-label={`Copy path for ${item.name}`}
                          onClick={() => void handleCopyText(pathKey, item.path)}
                          className="caliber-pressable inline-flex cursor-pointer items-center gap-1 rounded-lg border border-[var(--border-subtle)] bg-[var(--surface)] px-2.5 py-1 text-[0.8125rem] font-medium text-[var(--ink-primary)] hover:bg-[var(--surface-hover)]"
                        >
                          {isCopied ? (
                            <Check
                              aria-hidden="true"
                              className="h-3.5 w-3.5 text-[var(--signal-ok)]"
                            />
                          ) : (
                            <Copy
                              aria-hidden="true"
                              className="h-3.5 w-3.5 text-[var(--ink-muted)]"
                            />
                          )}
                          {isCopied ? "Copied" : "Copy path"}
                        </button>

                        <button
                          type="button"
                          aria-label={`Open ${item.name} folder`}
                          title="Open folder in File Explorer"
                          onClick={() => onRevealPath(item.path)}
                          className="caliber-pressable inline-flex h-7 w-7 cursor-pointer items-center justify-center rounded-lg border border-[var(--border-subtle)] bg-[var(--surface)] text-[var(--ink-secondary)] hover:bg-[var(--surface-hover)] hover:text-[var(--ink-primary)]"
                        >
                          <FolderOpen aria-hidden="true" className="h-3.5 w-3.5" />
                        </button>
                      </div>
                    </div>
                  );
                })}
              </div>
            </div>
          ) : null}
        </div>
      )}
    </section>
  );
}
