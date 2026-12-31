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
import { SegmentedControl } from "@/shared/ui/SegmentedControl";
import { StatusPill } from "@/shared/ui/StatusPill";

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
      <StatusPill
        tone="error"
        icon={<XCircle aria-hidden="true" className="h-3.5 w-3.5" />}
      >
        Failed
      </StatusPill>
    );
  }
  if (outcome === "dry_run") {
    return (
      <StatusPill
        tone="info"
        icon={<Eye aria-hidden="true" className="h-3.5 w-3.5" />}
      >
        Dry Run
      </StatusPill>
    );
  }
  return (
    <StatusPill
      tone="running"
      icon={<CheckCircle2 aria-hidden="true" className="h-3.5 w-3.5" />}
    >
      Applied
    </StatusPill>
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
      <header className="space-y-0.5">
        <div className="flex min-h-9 flex-wrap items-center justify-between gap-x-4 gap-y-2">
          <h1
            tabIndex={-1}
            className="text-[1.5rem] leading-tight font-semibold tracking-[-0.022em] text-[var(--ink-primary)] outline-none"
          >
            Audit Log
          </h1>
          <button
            type="button"
            onClick={onRefresh}
            disabled={loading}
            className="caliber-pressable caliber-btn"
          >
            <RefreshCw
              aria-hidden="true"
              className={cn("h-4 w-4", loading && "animate-spin")}
            />
            Refresh
          </button>
        </div>
        <p className="max-w-[80ch] text-[0.875rem] text-[var(--ink-muted)]">
          Append-only local record of every mutating system or configuration
          action in{" "}
          <code className="rounded bg-[var(--fill)] px-1 py-px font-mono text-[0.8125rem] text-[var(--ink-secondary)]">
            %APPDATA%\Caliber\audit.jsonl
          </code>
          .
        </p>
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
            <SegmentedControl
              size="compact"
              ariaLabel="Filter by outcome"
              value={filterOutcome}
              onChange={setFilterOutcome}
              options={OUTCOME_FILTERS.map((item) => ({
                value: item.value,
                label: item.label,
                hint: String(outcomeCounts[item.value]),
              }))}
            />

            <div className="relative min-w-[200px] flex-1 @lg:max-w-[260px]">
              <Search
                aria-hidden="true"
                className="pointer-events-none absolute top-1/2 left-2.5 h-4 w-4 -translate-y-1/2 text-[var(--ink-muted)]"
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
                className="caliber-input w-full pr-3 pl-8"
              />
            </div>
          </div>

          {filteredEntries.length === 0 ? (
            <div className="flex flex-col items-center justify-center rounded-xl border border-[var(--border-subtle)] bg-[var(--group)] px-4 py-8 text-center">
              <p className="text-[0.9375rem] font-medium text-[var(--ink-primary)]">
                No matching audit entries
              </p>
              <p className="mt-1 text-[0.875rem] text-[var(--ink-muted)]">
                Try broadening your search query or outcome filter.
              </p>
              <button
                type="button"
                onClick={() => {
                  setFilterOutcome("all");
                  setSearchQuery("");
                }}
                className="caliber-pressable caliber-btn mt-3"
              >
                Clear filters
              </button>
            </div>
          ) : (
            <div
              tabIndex={0}
              role="region"
              aria-labelledby={captionId}
              className="caliber-scroll [scrollbar-gutter:auto]! max-h-[min(64vh,640px)] overflow-auto rounded-xl border border-[var(--border-subtle)] bg-[var(--group)]"
            >
              <table className="w-full border-collapse text-left text-[0.9375rem]">
                <caption id={captionId} className="sr-only">
                  Recent local mutating system actions
                </caption>
                <thead className="sticky top-0 z-10 bg-[var(--group)] text-[0.875rem] text-[var(--ink-muted)] shadow-[inset_0_-1px_0_var(--border-subtle)]">
                  <tr>
                    <th scope="col" className="bg-[var(--group)] px-3.5 py-2.5 @max-[520px]:px-2 font-medium">
                      Time
                    </th>
                    <th scope="col" className="bg-[var(--group)] px-3.5 py-2.5 @max-[520px]:px-2 font-medium @max-[760px]:hidden">
                      Module
                    </th>
                    <th scope="col" className="bg-[var(--group)] px-3.5 py-2.5 @max-[520px]:px-2 font-medium">
                      Action
                    </th>
                    <th scope="col" className="bg-[var(--group)] px-3.5 py-2.5 @max-[520px]:px-2 font-medium @max-[760px]:hidden">
                      Target
                    </th>
                    <th scope="col" className="bg-[var(--group)] px-3.5 py-2.5 @max-[520px]:px-2 font-medium">
                      Outcome
                    </th>
                    <th scope="col" className="bg-[var(--group)] px-3.5 py-2.5 @max-[520px]:px-2 font-medium">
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
                        <td className="px-3.5 py-2.5 @max-[520px]:px-2 text-[0.875rem] whitespace-nowrap tabular-nums text-[var(--ink-muted)] @max-[460px]:whitespace-normal">
                          <time
                            dateTime={entry.timestamp}
                            title={entry.timestamp}
                          >
                            {formatLocalTimestamp(entry.timestamp)}
                          </time>
                        </td>
                        <td className="px-3.5 py-2.5 @max-[520px]:px-2 text-[0.875rem] font-medium whitespace-nowrap text-[var(--ink-primary)] @max-[760px]:hidden">
                          {moduleLabel}
                        </td>
                        <td
                          className="px-3.5 py-2.5 @max-[520px]:px-2 text-[0.875rem] whitespace-nowrap text-[var(--ink-primary)] @max-[760px]:w-full @max-[760px]:whitespace-normal"
                          title={entry.action}
                        >
                          {actionLabel}
                          {/* Narrow windows have no room for the Module and Target columns. */}
                          <span
                            title={entry.target}
                            className="mt-0.5 hidden wrap-anywhere text-[var(--ink-secondary)] @max-[760px]:line-clamp-2"
                          >
                            {moduleLabel}: {entry.target}
                          </span>
                        </td>
                        <td
                          className="max-w-[200px] truncate px-3.5 py-2.5 @max-[520px]:px-2 text-[0.875rem] text-[var(--ink-secondary)] @max-[760px]:hidden"
                          title={entry.target}
                        >
                          {entry.target}
                        </td>
                        <td className="px-3.5 py-2.5 @max-[520px]:px-2 whitespace-nowrap">
                          <OutcomePill outcome={entry.outcome} />
                        </td>
                        <td className="max-w-[240px] px-3.5 py-2.5 @max-[760px]:max-w-[150px] @max-[520px]:px-2 text-[0.875rem] whitespace-nowrap text-[var(--ink-muted)]">
                          {isReverted ? (
                            <span
                              className="inline-flex items-center gap-1 rounded-full bg-[var(--fill)] px-2 py-0.5 text-xs font-medium text-[var(--ink-secondary)]"
                              title={entry.undoHint ?? "Reverted"}
                            >
                              <RotateCcw
                                aria-hidden="true"
                                className="h-3.5 w-3.5"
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
                              className="caliber-pressable caliber-btn caliber-btn-sm"
                            >
                              {isUndoing ? (
                                <Loader2
                                  aria-hidden="true"
                                  className="h-3.5 w-3.5 animate-spin"
                                />
                              ) : (
                                <RotateCcw
                                  aria-hidden="true"
                                  className="h-3.5 w-3.5"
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
