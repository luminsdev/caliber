import { useId, useMemo, useState } from "react";
import {
  CheckCircle2,
  Eye,
  Loader2,
  RefreshCw,
  RotateCcw,
  Search,
  XCircle,
} from "lucide-react";
import {
  formatAuditActionLabel,
  formatAuditModuleLabel,
  formatLocalTimestamp,
} from "@/shared/format";
import type { AppError, AuditEntry, AuditOutcome } from "@/shared/ipc";
import { cn } from "@/shared/ui/cn";
import { ErrorBanner } from "@/shared/ui/ErrorBanner";
import { ModuleStateView, type UiState } from "@/shared/ui/ModuleStateView";

export interface AuditLogViewProps {
  entries: AuditEntry[];
  loading: boolean;
  error: AppError | null;
  undoingEntryId?: string | null;
  undoError?: AppError | null;
  onRefresh: () => void;
  onUndoEntry?: (entry: AuditEntry) => void;
  onDismissUndoError?: () => void;
}

type FilterOutcome = "all" | AuditOutcome;

const OUTCOME_FILTERS: readonly { value: FilterOutcome; label: string }[] = [
  { value: "all", label: "All" },
  { value: "success", label: "Applied" },
  { value: "dry_run", label: "Dry Run" },
  { value: "failed", label: "Failed" },
];

function OutcomePill({ outcome }: { outcome: AuditOutcome }) {
  if (outcome === "failed") {
    return (
      <span className="inline-flex items-center gap-1 rounded-full bg-[var(--signal-danger-soft)] px-2 py-0.5 text-xs font-medium text-[var(--signal-danger)]">
        <XCircle aria-hidden="true" className="h-3 w-3" />
        Failed
      </span>
    );
  }
  if (outcome === "dry_run") {
    return (
      <span className="inline-flex items-center gap-1 rounded-full bg-[var(--signal-info-soft)] px-2 py-0.5 text-xs font-medium text-[var(--signal-info)]">
        <Eye aria-hidden="true" className="h-3 w-3" />
        Dry Run
      </span>
    );
  }
  return (
    <span className="inline-flex items-center gap-1 rounded-full bg-[var(--signal-ok-soft)] px-2 py-0.5 text-xs font-medium text-[var(--signal-ok)]">
      <CheckCircle2 aria-hidden="true" className="h-3 w-3" />
      Applied
    </span>
  );
}

export function AuditLogView({
  entries,
  loading,
  error,
  undoingEntryId = null,
  undoError = null,
  onRefresh,
  onUndoEntry,
  onDismissUndoError,
}: AuditLogViewProps) {
  const captionId = useId();
  const [filterOutcome, setFilterOutcome] = useState<FilterOutcome>("all");
  const [searchQuery, setSearchQuery] = useState("");

  const uiState: UiState = loading
    ? "loading"
    : error
      ? "error"
      : entries.length === 0
        ? "empty"
        : "ready";

  const revertedEntryIds = useMemo(() => {
    const reverted = new Set<string>();
    for (const entry of entries) {
      if (entry.outcome === "success" && entry.undoesEntryId) {
        reverted.add(entry.undoesEntryId);
      }
    }
    return reverted;
  }, [entries]);

  const outcomeCounts = useMemo(() => {
    const counts: Record<FilterOutcome, number> = {
      all: entries.length,
      success: 0,
      dry_run: 0,
      failed: 0,
    };
    for (const entry of entries) {
      counts[entry.outcome] += 1;
    }
    return counts;
  }, [entries]);

  const filteredEntries = useMemo(() => {
    const normalizedQuery = searchQuery.trim().toLowerCase();
    return entries.filter((entry) => {
      if (filterOutcome !== "all" && entry.outcome !== filterOutcome) {
        return false;
      }
      if (!normalizedQuery) return true;
      return (
        entry.action.toLowerCase().includes(normalizedQuery) ||
        formatAuditActionLabel(entry.action)
          .toLowerCase()
          .includes(normalizedQuery) ||
        entry.module.toLowerCase().includes(normalizedQuery) ||
        formatAuditModuleLabel(entry.module)
          .toLowerCase()
          .includes(normalizedQuery) ||
        entry.target.toLowerCase().includes(normalizedQuery) ||
        (entry.undoHint?.toLowerCase().includes(normalizedQuery) ?? false)
      );
    });
  }, [entries, filterOutcome, searchQuery]);

  return (
    <div className="space-y-5">
      <header className="flex flex-wrap items-start justify-between gap-4 border-b border-[var(--border-subtle)] pb-4">
        <div className="space-y-1.5">
          <h1
            tabIndex={-1}
            className="text-[1.25rem] font-semibold tracking-[-0.02em] text-[var(--ink-primary)] outline-none"
          >
            Audit Log
          </h1>
          <p className="max-w-[65ch] text-[0.875rem] text-[var(--ink-secondary)]">
            Append-only local record of every mutating system or configuration
            action in{" "}
            <code className="rounded bg-[var(--well)] px-1.5 py-0.5 font-mono text-[0.8125rem] text-[var(--ink-primary)]">
              %APPDATA%\Caliber\audit.jsonl
            </code>
            .
          </p>
        </div>
        <button
          type="button"
          onClick={onRefresh}
          disabled={loading}
          className="caliber-pressable inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-[var(--border-default)] bg-[var(--surface-raised)] px-3 py-1.5 text-[0.8125rem] font-medium text-[var(--ink-primary)] hover:border-[var(--border-strong)] hover:bg-[var(--surface-hover)] disabled:opacity-50"
        >
          <RefreshCw
            aria-hidden="true"
            className={cn("h-3.5 w-3.5", loading && "animate-spin")}
          />
          Refresh
        </button>
      </header>

      {undoError ? (
        <ErrorBanner
          error={undoError}
          onDismiss={onDismissUndoError ?? (() => {})}
          dismissLabel="Dismiss undo error"
        />
      ) : null}

      <ModuleStateView
        state={uiState}
        title="Audit Log"
        loadingLabel="Reading local audit log..."
        emptyTitle="No recorded actions yet"
        emptyDescription="Mutating actions (module toggles, settings updates, power switches, process kills, and cleanups) will appear here with timestamps and undo guidance."
        error={error}
        actionLabel={error ? "Retry" : undefined}
        onAction={error ? onRefresh : undefined}
      >
        <div className="space-y-3">
          {/* Inline Filter & Search Toolbar */}
          <div className="flex flex-wrap items-center justify-between gap-2.5">
            <div
              role="group"
              aria-label="Filter by outcome"
              className="flex flex-wrap items-center gap-1"
            >
              {OUTCOME_FILTERS.map((item) => {
                const count = outcomeCounts[item.value];
                const active = filterOutcome === item.value;
                return (
                  <button
                    key={item.value}
                    type="button"
                    aria-pressed={active}
                    onClick={() => setFilterOutcome(item.value)}
                    className={cn(
                      "caliber-pressable inline-flex cursor-pointer items-center gap-1.5 rounded-lg border px-2.5 py-1 text-[0.8125rem] font-medium",
                      active
                        ? "border-[var(--border-default)] bg-[var(--surface-raised)] text-[var(--ink-primary)] shadow-[var(--shadow-control)]"
                        : "border-transparent text-[var(--ink-muted)] hover:bg-[var(--surface-hover)] hover:text-[var(--ink-secondary)]",
                    )}
                  >
                    <span>{item.label}</span>
                    <span className="font-mono text-xs tabular-nums opacity-75">
                      {count}
                    </span>
                  </button>
                );
              })}
            </div>

            <div className="relative min-w-[200px] flex-1 @lg:max-w-[260px]">
              <Search
                aria-hidden="true"
                className="pointer-events-none absolute top-1/2 left-2.5 h-3.5 w-3.5 -translate-y-1/2 text-[var(--ink-muted)]"
              />
              <label htmlFor="audit-search-input" className="sr-only">
                Filter audit entries
              </label>
              <input
                id="audit-search-input"
                type="search"
                value={searchQuery}
                onChange={(event) => setSearchQuery(event.target.value)}
                placeholder="Filter action or target..."
                className="h-8 w-full rounded-lg border border-[var(--border-subtle)] bg-[var(--well)]/70 pr-3 pl-8 text-[0.8125rem] text-[var(--ink-primary)] transition-colors duration-150 placeholder:text-[var(--ink-muted)] hover:border-[var(--border-default)] focus:border-[var(--accent)] focus:bg-[var(--surface-raised)] focus:outline-none"
              />
            </div>
          </div>

          {filteredEntries.length === 0 ? (
            <div className="flex flex-col items-center justify-center rounded-xl border border-dashed border-[var(--border-default)] bg-[var(--well)]/40 px-4 py-8 text-center">
              <p className="text-[0.875rem] font-medium text-[var(--ink-primary)]">
                No matching audit entries
              </p>
              <p className="mt-1 text-[0.8125rem] text-[var(--ink-muted)]">
                Try broadening your search query or outcome filter.
              </p>
              <button
                type="button"
                onClick={() => {
                  setFilterOutcome("all");
                  setSearchQuery("");
                }}
                className="caliber-pressable mt-3 cursor-pointer rounded-lg border border-[var(--border-default)] bg-[var(--surface-raised)] px-3 py-1 text-[0.8125rem] font-medium text-[var(--ink-primary)] hover:bg-[var(--surface-hover)]"
              >
                Clear filters
              </button>
            </div>
          ) : (
            <div
              tabIndex={0}
              role="region"
              aria-labelledby={captionId}
              className="caliber-scroll max-h-[min(64vh,640px)] overflow-auto rounded-xl border border-[var(--border-subtle)] bg-[var(--surface-raised)]"
            >
              <table className="w-full min-w-[680px] border-collapse text-left text-[0.875rem]">
                <caption id={captionId} className="sr-only">
                  Recent local mutating system actions
                </caption>
                <thead className="sticky top-0 z-10 bg-[var(--well)] text-xs tracking-[0.04em] text-[var(--ink-muted)] uppercase shadow-[inset_0_-1px_0_var(--border-subtle)]">
                  <tr>
                    <th scope="col" className="bg-[var(--well)] px-3.5 py-2.5 font-medium">
                      Time
                    </th>
                    <th scope="col" className="bg-[var(--well)] px-3.5 py-2.5 font-medium">
                      Module
                    </th>
                    <th scope="col" className="bg-[var(--well)] px-3.5 py-2.5 font-medium">
                      Action
                    </th>
                    <th scope="col" className="bg-[var(--well)] px-3.5 py-2.5 font-medium">
                      Target
                    </th>
                    <th scope="col" className="bg-[var(--well)] px-3.5 py-2.5 font-medium">
                      Outcome
                    </th>
                    <th scope="col" className="bg-[var(--well)] px-3.5 py-2.5 font-medium">
                      Undo
                    </th>
                  </tr>
                </thead>
                <tbody className="divide-y divide-[var(--border-subtle)]">
                  {filteredEntries.map((entry) => {
                    const isReverted = revertedEntryIds.has(entry.id);
                    const canUndo =
                      !isReverted &&
                      entry.outcome === "success" &&
                      entry.undoAction !== null &&
                      Boolean(onUndoEntry);
                    const isUndoing = undoingEntryId === entry.id;
                    const actionLabel = formatAuditActionLabel(entry.action);
                    const moduleLabel = formatAuditModuleLabel(entry.module);
                    return (
                      <tr
                        key={entry.id}
                        className="transition-colors duration-100 hover:bg-[var(--surface-hover)]/60"
                      >
                        <td className="px-3.5 py-2.5 font-mono text-[0.8125rem] whitespace-nowrap tabular-nums text-[var(--ink-muted)]">
                          <time
                            dateTime={entry.timestamp}
                            title={entry.timestamp}
                          >
                            {formatLocalTimestamp(entry.timestamp)}
                          </time>
                        </td>
                        <td className="px-3.5 py-2.5 font-medium whitespace-nowrap text-[var(--ink-primary)]">
                          {moduleLabel}
                        </td>
                        <td
                          className="px-3.5 py-2.5 text-[0.8125rem] whitespace-nowrap text-[var(--ink-primary)]"
                          title={entry.action}
                        >
                          {actionLabel}
                        </td>
                        <td
                          className="max-w-[200px] truncate px-3.5 py-2.5 text-[0.8125rem] text-[var(--ink-secondary)]"
                          title={entry.target}
                        >
                          {entry.target}
                        </td>
                        <td className="px-3.5 py-2.5 whitespace-nowrap">
                          <OutcomePill outcome={entry.outcome} />
                        </td>
                        <td className="max-w-[240px] px-3.5 py-2.5 text-[0.8125rem] whitespace-nowrap text-[var(--ink-muted)]">
                          {isReverted ? (
                            <span
                              className="inline-flex items-center gap-1 rounded-full bg-[var(--well)] px-2 py-0.5 text-xs font-medium text-[var(--ink-secondary)]"
                              title={entry.undoHint ?? "Reverted"}
                            >
                              <RotateCcw
                                aria-hidden="true"
                                className="h-3 w-3"
                              />
                              Reverted
                            </span>
                          ) : canUndo && onUndoEntry ? (
                            <button
                              type="button"
                              disabled={undoingEntryId !== null}
                              aria-label={
                                entry.undoHint
                                  ? `Undo: ${entry.undoHint}`
                                  : `Undo ${entry.action}`
                              }
                              title={entry.undoHint ?? undefined}
                              onClick={() => onUndoEntry(entry)}
                              className="caliber-pressable inline-flex cursor-pointer items-center gap-1.5 rounded-md border border-[var(--border-default)] bg-[var(--surface)] px-2.5 py-1 text-xs font-medium text-[var(--ink-primary)] hover:border-[var(--border-strong)] hover:bg-[var(--surface-hover)] disabled:cursor-not-allowed disabled:opacity-50"
                            >
                              {isUndoing ? (
                                <Loader2
                                  aria-hidden="true"
                                  className="h-3 w-3 animate-spin"
                                />
                              ) : (
                                <RotateCcw
                                  aria-hidden="true"
                                  className="h-3 w-3"
                                />
                              )}
                              <span>{isUndoing ? "Undoing..." : "Undo"}</span>
                            </button>
                          ) : (
                            <span
                              className="block truncate"
                              title={entry.undoHint ?? undefined}
                            >
                              {entry.undoHint ??
                                (entry.undoesEntryId ? "Undo record" : "—")}
                            </span>
                          )}
                        </td>
                      </tr>
                    );
                  })}
                </tbody>
              </table>
            </div>
          )}
        </div>
      </ModuleStateView>
    </div>
  );
}
