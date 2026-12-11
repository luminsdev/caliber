import { Lock, RefreshCw, RotateCcw } from "lucide-react";
import type { StartupEntry, StartupSnapshot } from "@/shared/ipc";
import { Switch } from "@/shared/ui/Switch";

export interface StartupManagerTabProps {
  snapshot: StartupSnapshot | null;
  busyEntryId: string | null;
  refreshing?: boolean;
  onRefresh: () => void;
  onToggleEntry: (entryId: string, enabled: boolean) => void;
}

function sourceLabel(source: StartupEntry["source"]): string {
  switch (source) {
    case "hkcu_run":
      return "User Run Key";
    case "user_startup_folder":
      return "User Startup Folder";
    case "hklm_run":
      return "Machine Run Key";
    case "hklm_run_wow64":
      return "Machine Run Key (32-bit)";
    case "common_startup_folder":
      return "All-Users Startup Folder";
    case "msix_startup_task":
      return "Windows App";
  }
}

export function StartupManagerTab({
  snapshot,
  busyEntryId,
  refreshing = false,
  onRefresh,
  onToggleEntry,
}: StartupManagerTabProps) {
  const entries = snapshot?.entries ?? [];
  const editable = entries.filter((e) => e.canModify);
  const systemOnly = entries.filter((e) => !e.canModify);

  return (
    <div className="space-y-5">
      <div className="flex flex-wrap items-center justify-between gap-2 text-[0.8125rem] text-[var(--ink-muted)]">
        <span className="tabular-nums">
          {editable.length} user-editable · {systemOnly.length} system-wide
          (read-only)
        </span>
        <button
          type="button"
          disabled={refreshing}
          onClick={onRefresh}
          className="caliber-pressable inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-[var(--border-default)] bg-[var(--surface-raised)] px-3 py-1.5 text-[0.8125rem] font-medium text-[var(--ink-primary)] hover:bg-[var(--surface-hover)] disabled:opacity-50"
        >
          <RefreshCw
            aria-hidden="true"
            className={
              refreshing ? "h-3.5 w-3.5 animate-spin" : "h-3.5 w-3.5"
            }
          />
          Refresh
        </button>
      </div>

      {entries.length === 0 ? (
        <div className="rounded-xl border border-dashed border-[var(--border-default)] bg-[var(--well)]/60 px-6 py-10 text-center">
          <p className="text-[0.875rem] font-medium text-[var(--ink-primary)]">
            No startup entries found
          </p>
          <p className="mt-1 text-[0.8125rem] text-[var(--ink-muted)]">
            No applications are currently registered in Windows startup keys or
            startup folders.
          </p>
        </div>
      ) : (
        <div className="space-y-5">
          {editable.length > 0 ? (
            <section className="space-y-2">
              <h2 className="text-[0.9375rem] font-semibold text-[var(--ink-primary)]">
                Current User Startup Entries
              </h2>
              <div className="divide-y divide-[var(--border-subtle)] overflow-hidden rounded-xl border border-[var(--border-subtle)] bg-[var(--surface-raised)]">
                {editable.map((entry) => (
                  <div
                    key={entry.id}
                    className="flex items-center justify-between gap-3 px-4 py-3"
                  >
                    <div className="min-w-0 flex-1 space-y-0.5">
                      <div className="flex min-w-0 items-center gap-2">
                        <span className="truncate text-[0.875rem] font-medium text-[var(--ink-primary)]">
                          {entry.name}
                        </span>
                        <span className="shrink-0 rounded-md border border-[var(--border-subtle)] bg-[var(--well)] px-1.5 py-0.5 text-xs text-[var(--ink-secondary)]">
                          {sourceLabel(entry.source)}
                        </span>
                        {!entry.enabled ? (
                          <span className="inline-flex shrink-0 items-center gap-1 rounded-full border border-[color-mix(in_oklab,var(--signal-info)_35%,transparent)] bg-[var(--signal-info-soft)] px-2 py-0.5 text-xs font-medium text-[var(--signal-info)]">
                            <RotateCcw
                              aria-hidden="true"
                              className="h-2.5 w-2.5"
                            />
                            Disabled · Restorable
                          </span>
                        ) : null}
                      </div>
                      <p
                        className="truncate font-mono text-xs text-[var(--ink-muted)]"
                        title={entry.command}
                      >
                        {entry.command}
                      </p>
                    </div>

                    <div className="shrink-0">
                      <Switch
                        checked={entry.enabled}
                        busy={busyEntryId === entry.id}
                        disabled={
                          busyEntryId !== null && busyEntryId !== entry.id
                        }
                        ariaLabel={`Toggle startup entry ${entry.name}`}
                        onChange={(next) => onToggleEntry(entry.id, next)}
                      />
                    </div>
                  </div>
                ))}
              </div>
            </section>
          ) : null}

          {systemOnly.length > 0 ? (
            <section className="space-y-2">
              <div className="flex flex-wrap items-baseline justify-between gap-2">
                <h2 className="text-[0.9375rem] font-semibold text-[var(--ink-primary)]">
                  System-Wide Startup Entries
                </h2>
                <span className="text-[0.8125rem] text-[var(--ink-muted)]">
                  Read-only in Standard User mode
                </span>
              </div>
              <div className="divide-y divide-[var(--border-subtle)] overflow-hidden rounded-xl border border-[var(--border-subtle)] bg-[var(--surface-raised)]">
                {systemOnly.map((entry) => (
                  <div
                    key={entry.id}
                    className="flex flex-wrap items-center justify-between gap-3 px-4 py-3 opacity-85"
                  >
                    <div className="min-w-0 flex-1 space-y-0.5">
                      <div className="flex flex-wrap items-center gap-2">
                        <span className="text-[0.875rem] font-medium text-[var(--ink-primary)]">
                          {entry.name}
                        </span>
                        <span className="rounded-md border border-[var(--border-subtle)] bg-[var(--well)] px-1.5 py-0.5 text-xs text-[var(--ink-secondary)]">
                          {sourceLabel(entry.source)}
                        </span>
                      </div>
                      <p
                        className="truncate font-mono text-xs text-[var(--ink-muted)]"
                        title={entry.command}
                      >
                        {entry.command}
                      </p>
                    </div>

                    <span
                      title={
                        entry.readOnlyReason ??
                        "Requires administrator privileges"
                      }
                      className="inline-flex shrink-0 items-center gap-1 rounded-full border border-[var(--border-subtle)] bg-[var(--well)] px-2.5 py-1 text-xs text-[var(--ink-muted)]"
                    >
                      <Lock aria-hidden="true" className="h-3 w-3" />
                      Admin required
                    </span>
                  </div>
                ))}
              </div>
            </section>
          ) : null}
        </div>
      )}
    </div>
  );
}
