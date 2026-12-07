import { useState } from "react";
import { FolderOpen, GitBranch, List, Lock, Shield, Skull } from "lucide-react";
import type { ProcessInfo, ProcessPriority } from "@/shared/ipc";
import type { TerminateTarget } from "./TerminateDialog";

const PRIORITY_OPTIONS: readonly { value: ProcessPriority; label: string }[] = [
  { value: "idle", label: "Low" },
  { value: "below_normal", label: "Below Normal" },
  { value: "normal", label: "Normal" },
  { value: "above_normal", label: "Above Normal" },
  { value: "high", label: "High" },
];

const INITIAL_VISIBLE_ROWS = 150;

export interface ProcessExplorerTabProps {
  processes: ProcessInfo[];
  query: string;
  busyAction: string | null;
  onChangePriority: (
    pid: number,
    expectedName: string,
    priority: ProcessPriority,
  ) => void;
  onRevealFolder: (pid: number) => void;
  onRequestTerminate: (target: TerminateTarget) => void;
}

interface DisplayProcessRow {
  proc: ProcessInfo;
  depth: number;
}

function buildTreeRows(processes: ProcessInfo[]): DisplayProcessRow[] {
  const byPid = new Map<number, ProcessInfo>();
  const childrenMap = new Map<number, ProcessInfo[]>();

  for (const proc of processes) {
    byPid.set(proc.pid, proc);
  }

  const roots: ProcessInfo[] = [];
  for (const proc of processes) {
    if (
      proc.parentPid !== null &&
      proc.parentPid !== proc.pid &&
      byPid.has(proc.parentPid)
    ) {
      const list = childrenMap.get(proc.parentPid) ?? [];
      list.push(proc);
      childrenMap.set(proc.parentPid, list);
    } else {
      roots.push(proc);
    }
  }

  const rows: DisplayProcessRow[] = [];
  const visited = new Set<number>();

  const walk = (node: ProcessInfo, depth: number) => {
    if (visited.has(node.pid) || depth > 8) return;
    visited.add(node.pid);
    rows.push({ proc: node, depth });
    const children = childrenMap.get(node.pid);
    if (children) {
      for (const child of children) {
        walk(child, depth + 1);
      }
    }
  };

  for (const root of roots) {
    walk(root, 0);
  }
  for (const proc of processes) {
    if (!visited.has(proc.pid)) {
      walk(proc, 0);
    }
  }
  return rows;
}

function formatMemoryMb(memoryKb: number): string {
  const mb = memoryKb / 1024;
  return mb >= 100 ? `${Math.round(mb)} MB` : `${mb.toFixed(1)} MB`;
}

function matchesProcessQuery(proc: ProcessInfo, normalized: string): boolean {
  if (!normalized) return true;
  const tokens = normalized.split(/\s+/).filter(Boolean);
  const haystack =
    `${proc.pid} ${proc.name} ${proc.exePath ?? ""} ${proc.commandLine ?? ""} ${proc.listeningPorts.join(" ")}`.toLowerCase();
  return tokens.every((tok) => haystack.includes(tok));
}

export function ProcessExplorerTab({
  processes,
  query,
  busyAction,
  onChangePriority,
  onRevealFolder,
  onRequestTerminate,
}: ProcessExplorerTabProps) {
  const [treeMode, setTreeMode] = useState(false);
  const [showAll, setShowAll] = useState(false);

  const normalized = query.trim().toLowerCase();
  const filtered = processes.filter((proc) =>
    matchesProcessQuery(proc, normalized),
  );

  const orderedRows: DisplayProcessRow[] = treeMode
    ? buildTreeRows(filtered)
    : filtered.map((proc) => ({ proc, depth: 0 }));

  const visibleRows = showAll
    ? orderedRows
    : orderedRows.slice(0, INITIAL_VISIBLE_ROWS);

  if (orderedRows.length === 0) {
    return (
      <div className="rounded-xl border border-dashed border-[var(--border-default)] bg-[var(--well)]/60 px-6 py-10 text-center">
        <p className="text-[0.8125rem] font-medium text-[var(--ink-primary)]">
          No matching processes
        </p>
        <p className="mt-1 text-xs text-[var(--ink-muted)]">
          Adjust your search query to match a process name, PID, command line,
          or listening port.
        </p>
      </div>
    );
  }

  return (
    <div className="space-y-2.5">
      <div className="flex flex-wrap items-center justify-between gap-2 text-xs text-[var(--ink-muted)]">
        <span className="tabular-nums">
          Showing {visibleRows.length} of {orderedRows.length} processes
        </span>
        <button
          type="button"
          onClick={() => setTreeMode((prev) => !prev)}
          className="caliber-pressable inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-[var(--border-subtle)] bg-[var(--surface-raised)] px-2.5 py-1 text-xs font-medium text-[var(--ink-secondary)] hover:border-[var(--border-default)] hover:text-[var(--ink-primary)]"
        >
          {treeMode ? (
            <>
              <List aria-hidden="true" className="h-3.5 w-3.5" />
              Flat List
            </>
          ) : (
            <>
              <GitBranch aria-hidden="true" className="h-3.5 w-3.5" />
              Process Tree
            </>
          )}
        </button>
      </div>

      <div className="overflow-x-auto rounded-xl border border-[var(--border-subtle)] bg-[var(--surface-raised)]">
        <table className="w-full border-collapse text-left text-xs">
          <thead>
            <tr className="border-b border-[var(--border-subtle)] bg-[var(--well)]/55 text-[0.6875rem] font-medium tracking-[0.04em] text-[var(--ink-muted)] uppercase">
              <th className="px-3.5 py-2.5">Process</th>
              <th className="px-3.5 py-2.5 text-right">PID</th>
              <th className="px-3.5 py-2.5 text-right">Memory</th>
              <th className="px-3.5 py-2.5">Priority</th>
              <th className="px-3.5 py-2.5 text-right">Actions</th>
            </tr>
          </thead>
          <tbody className="divide-y divide-[var(--border-subtle)]">
            {visibleRows.map(({ proc, depth }) => {
              const readOnly = proc.protected || proc.accessLimited;
              const disabledReason = proc.protected
                ? (proc.protectedReason ?? "Protected system process")
                : proc.accessLimited
                  ? "Requires administrator privileges"
                  : undefined;

              return (
                <tr
                  key={proc.pid}
                  className="transition-colors duration-100 hover:bg-[var(--surface-hover)]/50"
                >
                  <td className="max-w-[360px] px-3.5 py-2.5">
                    <div
                      style={
                        depth > 0 ? { paddingLeft: `${depth * 14}px` } : undefined
                      }
                      className="min-w-0"
                    >
                      <div className="flex flex-wrap items-center gap-1.5">
                        <span className="truncate font-medium text-[var(--ink-primary)]">
                          {proc.name}
                        </span>
                        {proc.listeningPorts.slice(0, 3).map((port) => (
                          <span
                            key={port}
                            className="rounded border border-[var(--border-subtle)] bg-[var(--well)] px-1 py-0.5 font-mono text-[0.625rem] tabular-nums text-[var(--ink-secondary)]"
                          >
                            :{port}
                          </span>
                        ))}
                        {proc.listeningPorts.length > 3 ? (
                          <span className="font-mono text-[0.625rem] tabular-nums text-[var(--ink-muted)]">
                            +{proc.listeningPorts.length - 3}
                          </span>
                        ) : null}
                        {proc.protected ? (
                          <span
                            title={disabledReason}
                            className="inline-flex items-center gap-1 rounded-full border border-[var(--border-subtle)] bg-[var(--well)] px-1.5 py-0.5 text-[0.625rem] text-[var(--ink-muted)]"
                          >
                            <Shield aria-hidden="true" className="h-2.5 w-2.5" />
                            Protected
                          </span>
                        ) : proc.accessLimited ? (
                          <span
                            title={disabledReason}
                            className="inline-flex items-center gap-1 rounded-full border border-[var(--border-subtle)] bg-[var(--well)] px-1.5 py-0.5 text-[0.625rem] text-[var(--ink-muted)]"
                          >
                            <Lock aria-hidden="true" className="h-2.5 w-2.5" />
                            Read-only
                          </span>
                        ) : null}
                      </div>
                      {proc.commandLine || proc.exePath ? (
                        <p
                          className="mt-0.5 truncate font-mono text-[0.6875rem] text-[var(--ink-muted)]"
                          title={proc.commandLine ?? proc.exePath ?? undefined}
                        >
                          {proc.commandLine ?? proc.exePath}
                        </p>
                      ) : null}
                    </div>
                  </td>
                  <td className="whitespace-nowrap px-3.5 py-2.5 text-right font-mono tabular-nums text-[var(--ink-secondary)]">
                    {proc.pid}
                  </td>
                  <td className="whitespace-nowrap px-3.5 py-2.5 text-right font-mono tabular-nums text-[var(--ink-secondary)]">
                    {formatMemoryMb(proc.memoryKb)}
                  </td>
                  <td className="whitespace-nowrap px-3.5 py-2.5">
                    <select
                      aria-label={`CPU priority for ${proc.name} PID ${proc.pid}`}
                      disabled={readOnly || busyAction !== null}
                      title={disabledReason ?? "Adjust CPU scheduling priority"}
                      value={proc.priority ?? "normal"}
                      onChange={(event) =>
                        onChangePriority(
                          proc.pid,
                          proc.name,
                          event.target.value as ProcessPriority,
                        )
                      }
                      className="rounded-md border border-[var(--border-subtle)] bg-[var(--surface)] px-2 py-1 text-[0.75rem] text-[var(--ink-primary)] outline-none focus:border-[var(--accent)] disabled:cursor-not-allowed disabled:opacity-50"
                    >
                      {PRIORITY_OPTIONS.map((opt) => (
                        <option key={opt.value} value={opt.value}>
                          {opt.label}
                        </option>
                      ))}
                    </select>
                  </td>
                  <td className="whitespace-nowrap px-3.5 py-2.5 text-right">
                    <div className="inline-flex items-center gap-1.5">
                      <button
                        type="button"
                        disabled={!proc.exePath || busyAction !== null}
                        title={
                          proc.exePath
                            ? "Open executable folder in Explorer"
                            : "Executable path unavailable"
                        }
                        aria-label={`Open folder for ${proc.name} PID ${proc.pid}`}
                        onClick={() => onRevealFolder(proc.pid)}
                        className="caliber-pressable inline-flex h-7 w-7 cursor-pointer items-center justify-center rounded-md border border-[var(--border-subtle)] bg-[var(--surface)] text-[var(--ink-secondary)] hover:border-[var(--border-default)] hover:bg-[var(--surface-hover)] hover:text-[var(--ink-primary)] disabled:cursor-not-allowed disabled:opacity-40"
                      >
                        <FolderOpen aria-hidden="true" className="h-3.5 w-3.5" />
                      </button>
                      <button
                        type="button"
                        disabled={readOnly || busyAction !== null}
                        title={
                          disabledReason ??
                          `Terminate ${proc.name} (PID ${proc.pid})`
                        }
                        aria-label={`Terminate ${proc.name} PID ${proc.pid}`}
                        onClick={() =>
                          onRequestTerminate({
                            pid: proc.pid,
                            name: proc.name,
                            exePath: proc.exePath,
                            ports: proc.listeningPorts,
                          })
                        }
                        className="caliber-pressable inline-flex h-7 w-7 cursor-pointer items-center justify-center rounded-md border border-[color-mix(in_oklab,var(--signal-danger)_35%,transparent)] bg-[var(--signal-danger-soft)] text-[var(--signal-danger)] hover:brightness-110 disabled:cursor-not-allowed disabled:border-[var(--border-subtle)] disabled:bg-[var(--well)] disabled:text-[var(--ink-muted)] disabled:opacity-55"
                      >
                        <Skull aria-hidden="true" className="h-3.5 w-3.5" />
                      </button>
                    </div>
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
      </div>

      {!showAll && orderedRows.length > INITIAL_VISIBLE_ROWS ? (
        <div className="flex justify-center pt-1">
          <button
            type="button"
            onClick={() => setShowAll(true)}
            className="caliber-pressable cursor-pointer rounded-lg border border-[var(--border-default)] bg-[var(--surface-raised)] px-3.5 py-1.5 text-xs font-medium text-[var(--ink-primary)] hover:bg-[var(--surface-hover)]"
          >
            Show all {orderedRows.length} processes
          </button>
        </div>
      ) : null}
    </div>
  );
}
