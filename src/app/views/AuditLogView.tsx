import { RefreshCw } from "lucide-react";
import type { AppError, AuditEntry } from "@/shared/ipc";
import { ModuleStateView, type UiState } from "@/shared/ui/ModuleStateView";

export interface AuditLogViewProps {
  entries: AuditEntry[];
  loading: boolean;
  error: AppError | null;
  onRefresh: () => void;
}

export function AuditLogView({
  entries,
  loading,
  error,
  onRefresh,
}: AuditLogViewProps) {
  const uiState: UiState = loading
    ? "loading"
    : error
      ? "error"
      : entries.length === 0
        ? "empty"
        : "ready";

  return (
    <div className="space-y-4">
      <header className="flex items-start justify-between gap-4 border-b border-[var(--rule)] pb-3">
        <div>
          <h1 className="text-lg font-semibold text-[var(--ink-primary)]">
            Audit Log
          </h1>
          <p className="text-sm text-[var(--ink-secondary)]">
            Append-only local record of every mutating system or configuration
            action in{" "}
            <code className="rounded bg-[var(--well)] px-1.5 py-0.5 text-xs">
              %APPDATA%\Caliber\audit.jsonl
            </code>
            .
          </p>
        </div>
        <button
          type="button"
          onClick={onRefresh}
          className="inline-flex items-center gap-1.5 rounded-md border border-[var(--rule)] bg-[var(--surface)] px-3 py-1.5 text-xs font-medium text-[var(--ink-primary)] hover:bg-[var(--surface-hover)]"
        >
          <RefreshCw aria-hidden="true" className="h-3.5 w-3.5" />
          Refresh
        </button>
      </header>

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
        <div className="overflow-x-auto rounded-lg border border-[var(--rule)] bg-[var(--surface)]">
          <table className="w-full border-collapse text-left text-xs">
            <caption className="sr-only">
              Recent local mutating system actions
            </caption>
            <thead className="border-b border-[var(--rule)] bg-[var(--well)] text-[var(--ink-muted)]">
              <tr>
                <th scope="col" className="px-3 py-2 font-medium">
                  Timestamp (UTC)
                </th>
                <th scope="col" className="px-3 py-2 font-medium">
                  Module
                </th>
                <th scope="col" className="px-3 py-2 font-medium">
                  Action
                </th>
                <th scope="col" className="px-3 py-2 font-medium">
                  Target
                </th>
                <th scope="col" className="px-3 py-2 font-medium">
                  Outcome
                </th>
                <th scope="col" className="px-3 py-2 font-medium">
                  Undo Hint
                </th>
              </tr>
            </thead>
            <tbody className="divide-y divide-[var(--rule)]">
              {entries.map((entry) => (
                <tr
                  key={entry.id}
                  className="hover:bg-[var(--surface-hover)]"
                >
                  <td className="whitespace-nowrap px-3 py-2 font-mono tabular-nums text-[var(--ink-secondary)]">
                    {entry.timestamp}
                  </td>
                  <td className="px-3 py-2 font-medium text-[var(--ink-primary)]">
                    {entry.module}
                  </td>
                  <td className="px-3 py-2 font-mono text-[var(--ink-primary)]">
                    {entry.action}
                  </td>
                  <td className="px-3 py-2 text-[var(--ink-secondary)]">
                    {entry.target}
                  </td>
                  <td className="px-3 py-2">
                    <span
                      className={
                        entry.outcome === "failed"
                          ? "font-semibold text-[var(--signal-danger)]"
                          : entry.outcome === "dry_run"
                            ? "font-semibold text-[var(--signal-info)]"
                            : "font-semibold text-[var(--signal-ok)]"
                      }
                    >
                      {entry.outcome}
                    </span>
                  </td>
                  <td className="px-3 py-2 text-[var(--ink-muted)]">
                    {entry.undoHint ?? "—"}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </ModuleStateView>
    </div>
  );
}
