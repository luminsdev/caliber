import { memo, useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  ArrowDown,
  ArrowUp,
  ChevronDown,
  ChevronRight,
  FolderOpen,
  Info,
  Lock,
  Shield,
  Skull,
} from "lucide-react";
import type { ProcessInfo, ProcessPriority } from "@/shared/ipc";
import {
  SegmentedControl,
  type SegmentedOption,
} from "@/shared/ui/SegmentedControl";
import {
  buildCollapsibleTreeRows,
  buildFlatRows,
  formatCpuTenths,
  formatMemoryKb,
  type DisplayProcessRow,
  type ProcessSortKey,
  type SortDirection,
} from "./processTree";
import { ProcessIcon } from "./ProcessIcon";
import type { TerminateTarget } from "./TerminateDialog";
import { useTableWindow } from "./useTableWindow";

type ExplorerMode = "tree" | "flat";

const MODE_OPTIONS: readonly SegmentedOption<ExplorerMode>[] = [
  { value: "tree", label: "Tree" },
  { value: "flat", label: "Flat" },
];

const PRIORITY_OPTIONS: readonly {
  value: ProcessPriority;
  label: string;
  hint: string;
}[] = [
  {
    value: "idle",
    label: "Low",
    hint: "Runs only when CPU is idle (best for background builds or encoding)",
  },
  {
    value: "below_normal",
    label: "Below Normal",
    hint: "Yields CPU to foreground apps under load",
  },
  {
    value: "normal",
    label: "Normal",
    hint: "Default Windows scheduling priority",
  },
  {
    value: "above_normal",
    label: "Above Normal",
    hint: "Slight CPU preference for latency-sensitive apps",
  },
  {
    value: "high",
    label: "High",
    hint: "Highest safe priority — use briefly for critical tasks",
  },
];

const PRIORITY_HEADER_TOOLTIP =
  "CPU scheduling priority tells Windows which processes receive CPU time first when the system is busy. Changes apply only until the process exits.";

const ROW_HEIGHT_PX = 52;
const WINDOW_OVERSCAN = 6;

export interface ProcessExplorerTabProps {
  processes: ProcessInfo[];
  query: string;
  busyAction: string | null;
  getIcon?: (exePath: string | null | undefined) => string | null;
  onRequestIcons?: (exePaths: readonly (string | null | undefined)[]) => void;
  onChangePriority: (
    pid: number,
    expectedName: string,
    expectedCreationTime: string | null,
    priority: ProcessPriority,
  ) => void;
  onRevealFolder: (pid: number) => void;
  onRequestTerminate: (target: TerminateTarget) => void;
  onInteractionPauseChange?: (paused: boolean) => void;
}

function cpuToneClass(cpuTenths: number): string {
  if (cpuTenths >= 600) {
    return "font-semibold text-[var(--signal-danger)]";
  }
  if (cpuTenths >= 200) {
    return "font-medium text-[var(--signal-warn)]";
  }
  if (cpuTenths > 0) {
    return "text-[var(--ink-primary)]";
  }
  return "text-[var(--ink-muted)]";
}

function priorityHint(priority: ProcessPriority | null): string {
  const active = priority ?? "normal";
  const found = PRIORITY_OPTIONS.find((opt) => opt.value === active);
  return found ? `${found.label}: ${found.hint}` : PRIORITY_HEADER_TOOLTIP;
}

interface ProcessRowProps {
  row: DisplayProcessRow;
  viewMode: ExplorerMode;
  isBusy: boolean;
  iconSrc: string | null;
  onToggleBranch: (pid: number) => void;
  onChangePriority: (
    pid: number,
    expectedName: string,
    expectedCreationTime: string | null,
    priority: ProcessPriority,
  ) => void;
  onRevealFolder: (pid: number) => void;
  onRequestTerminate: (target: TerminateTarget) => void;
}

const ProcessRow = memo(function ProcessRow({
  row,
  viewMode,
  isBusy,
  iconSrc,
  onToggleBranch,
  onChangePriority,
  onRevealFolder,
  onRequestTerminate,
}: ProcessRowProps) {
  const {
    proc,
    depth,
    hasChildren,
    descendantCount,
    isCollapsed,
    displayCpuTenths,
    displayMemoryKb,
    isSearchContext,
  } = row;

  const readOnly = proc.protected || proc.accessLimited;
  const disabledReason = proc.protected
    ? (proc.protectedReason ?? "Protected system process")
    : proc.accessLimited
      ? "Requires administrator privileges"
      : undefined;
  const rolledUp = hasChildren && isCollapsed;
  const childLabel = descendantCount === 1 ? "process" : "processes";

  return (
    <tr
      className={`h-[52px] border-b border-[var(--border-subtle)] transition-colors duration-100 hover:bg-[var(--surface-hover)]/50 ${
        isSearchContext ? "opacity-65" : ""
      }`}
    >
      <td className="max-w-[340px] px-3.5 py-1.5">
        <div
          style={
            depth > 0 ? { paddingLeft: `${depth * 16 + 4}px` } : undefined
          }
          className="-mx-1 flex h-[40px] min-w-0 items-center gap-1.5 overflow-hidden px-1"
        >
          {viewMode === "tree" ? (
            hasChildren ? (
              <button
                type="button"
                aria-expanded={!isCollapsed}
                aria-label={
                  isCollapsed
                    ? `Expand ${proc.name} (${descendantCount} child ${childLabel})`
                    : `Collapse ${proc.name}`
                }
                onClick={() => onToggleBranch(proc.pid)}
                onKeyDown={(event) => {
                  if (event.key === "ArrowRight" && isCollapsed) {
                    event.preventDefault();
                    onToggleBranch(proc.pid);
                  } else if (event.key === "ArrowLeft" && !isCollapsed) {
                    event.preventDefault();
                    onToggleBranch(proc.pid);
                  }
                }}
                className="inline-flex h-5 w-5 shrink-0 cursor-pointer items-center justify-center rounded text-[var(--ink-muted)] hover:bg-[var(--surface-hover)] hover:text-[var(--ink-primary)]"
              >
                {isCollapsed ? (
                  <ChevronRight aria-hidden="true" className="h-3.5 w-3.5" />
                ) : (
                  <ChevronDown aria-hidden="true" className="h-3.5 w-3.5" />
                )}
              </button>
            ) : (
              <span
                aria-hidden="true"
                className={`inline-flex h-5 w-5 shrink-0 items-center justify-center ${
                  depth > 0 ? "border-l border-[var(--border-subtle)]" : ""
                }`}
              />
            )
          ) : null}

          <ProcessIcon
            name={proc.name}
            iconSrc={iconSrc}
            protectedProcess={proc.protected}
          />

          <div className="flex h-[40px] min-w-0 flex-1 flex-col justify-center overflow-hidden">
            <div className="flex min-w-0 items-center gap-1.5 overflow-hidden">
              <span className="truncate leading-tight font-medium text-[var(--ink-primary)]">
                {proc.name}
              </span>
              {hasChildren ? (
                <span
                  title={`${descendantCount} child ${childLabel}`}
                  className="shrink-0 rounded-full border border-[var(--border-subtle)] bg-[var(--well)] px-1.5 py-0.5 font-mono text-[0.6875rem] leading-none tabular-nums text-[var(--ink-secondary)]"
                >
                  {descendantCount + 1}
                </span>
              ) : null}
              {proc.listeningPorts.slice(0, 3).map((port) => (
                <span
                  key={port}
                  className="shrink-0 rounded border border-[var(--border-subtle)] bg-[var(--well)] px-1 py-0.5 font-mono text-[0.6875rem] leading-none tabular-nums text-[var(--ink-secondary)]"
                >
                  :{port}
                </span>
              ))}
              {proc.listeningPorts.length > 3 ? (
                <span className="shrink-0 font-mono text-[0.6875rem] leading-none tabular-nums text-[var(--ink-muted)]">
                  +{proc.listeningPorts.length - 3}
                </span>
              ) : null}
              {proc.protected ? (
                <span
                  title={disabledReason}
                  className="inline-flex shrink-0 items-center gap-1 rounded-full border border-[var(--border-subtle)] bg-[var(--well)] px-1.5 py-0.5 text-[0.6875rem] leading-none text-[var(--ink-muted)]"
                >
                  <Shield aria-hidden="true" className="h-2.5 w-2.5" />
                  Protected
                </span>
              ) : proc.accessLimited ? (
                <span
                  title={disabledReason}
                  className="inline-flex shrink-0 items-center gap-1 rounded-full border border-[var(--border-subtle)] bg-[var(--well)] px-1.5 py-0.5 text-[0.6875rem] leading-none text-[var(--ink-muted)]"
                >
                  <Lock aria-hidden="true" className="h-2.5 w-2.5" />
                  Read-only
                </span>
              ) : null}
            </div>
            {proc.commandLine || proc.exePath ? (
              <p
                className="mt-0.5 truncate font-mono text-[0.6875rem] leading-tight text-[var(--ink-muted)]"
                title={proc.commandLine ?? proc.exePath ?? undefined}
              >
                {proc.commandLine ?? proc.exePath}
              </p>
            ) : null}
          </div>
        </div>
      </td>
      <td className="whitespace-nowrap px-3 py-1.5 text-right font-mono tabular-nums text-[var(--ink-secondary)]">
        <div className="flex h-[40px] flex-col justify-center overflow-hidden">
          {proc.pid}
        </div>
      </td>
      <td
        title={
          rolledUp
            ? `Combined CPU across ${descendantCount + 1} processes in this group`
            : undefined
        }
        className={`whitespace-nowrap px-3 py-1.5 text-right font-mono tabular-nums ${cpuToneClass(
          displayCpuTenths,
        )}`}
      >
        <div className="flex h-[40px] flex-col justify-center overflow-hidden">
          {formatCpuTenths(displayCpuTenths)}
        </div>
      </td>
      <td
        title={
          rolledUp
            ? `Combined memory across ${descendantCount + 1} processes in this group`
            : undefined
        }
        className="whitespace-nowrap px-3 py-1.5 text-right font-mono tabular-nums text-[var(--ink-secondary)]"
      >
        <div className="flex h-[40px] flex-col justify-center overflow-hidden">
          {formatMemoryKb(displayMemoryKb)}
        </div>
      </td>
      <td className="whitespace-nowrap px-3 py-1.5">
        <div className="-mx-1 flex h-[40px] flex-col justify-center overflow-hidden px-1">
          <select
            aria-label={`CPU priority for ${proc.name} PID ${proc.pid}`}
            disabled={readOnly || isBusy}
            title={disabledReason ?? priorityHint(proc.priority)}
            value={proc.priority ?? "normal"}
            onChange={(event) =>
              onChangePriority(
                proc.pid,
                proc.name,
                proc.creationTime,
                event.target.value as ProcessPriority,
              )
            }
            className="rounded-md border border-[var(--border-subtle)] bg-[var(--surface)] px-2 py-1 text-[0.75rem] text-[var(--ink-primary)] outline-none focus:border-[var(--accent)] disabled:cursor-not-allowed disabled:opacity-50"
          >
            {PRIORITY_OPTIONS.map((opt) => (
              <option key={opt.value} value={opt.value} title={opt.hint}>
                {opt.label}
              </option>
            ))}
          </select>
        </div>
      </td>
      <td className="whitespace-nowrap px-3.5 py-1.5 text-right">
        <div className="-mx-1 flex h-[40px] items-center justify-end gap-1.5 overflow-hidden px-1">
          <button
            type="button"
            disabled={!proc.exePath || isBusy}
            title={
              proc.exePath
                ? "Reveal executable in File Explorer"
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
            disabled={readOnly || isBusy}
            title={
              disabledReason ?? `Terminate ${proc.name} (PID ${proc.pid})`
            }
            aria-label={`Terminate ${proc.name} PID ${proc.pid}`}
            onClick={() =>
              onRequestTerminate({
                pid: proc.pid,
                name: proc.name,
                creationTime: proc.creationTime,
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
});

export function ProcessExplorerTab({
  processes,
  query,
  busyAction,
  getIcon,
  onRequestIcons,
  onChangePriority,
  onRevealFolder,
  onRequestTerminate,
  onInteractionPauseChange,
}: ProcessExplorerTabProps) {
  const [viewMode, setViewMode] = useState<ExplorerMode>("tree");
  const [defaultCollapsed, setDefaultCollapsed] = useState(true);
  const [toggledPids, setToggledPids] = useState<ReadonlySet<number>>(
    () => new Set(),
  );
  const [sortKey, setSortKey] = useState<ProcessSortKey>("memory");
  const [sortDir, setSortDir] = useState<SortDirection>("desc");

  const scrollRef = useRef<HTMLDivElement | null>(null);
  const focusedRef = useRef(false);
  const onPauseChangeRef = useRef(onInteractionPauseChange);

  useEffect(() => {
    onPauseChangeRef.current = onInteractionPauseChange;
  }, [onInteractionPauseChange]);

  // React 19 ref cleanup resets scrollRef and focus pause whenever the table container unmounts.
  const tableRegionRef = useCallback((node: HTMLDivElement | null) => {
    scrollRef.current = node;
    return () => {
      scrollRef.current = null;
      focusedRef.current = false;
      onPauseChangeRef.current?.(false);
    };
  }, []);

  const normalized = query.trim().toLowerCase();
  const isSearching = normalized.length > 0;

  const treeResult = useMemo(
    () =>
      viewMode === "tree"
        ? buildCollapsibleTreeRows(
            processes,
            normalized,
            sortKey,
            sortDir,
            defaultCollapsed,
            toggledPids,
          )
        : null,
    [
      viewMode,
      processes,
      normalized,
      sortKey,
      sortDir,
      defaultCollapsed,
      toggledPids,
    ],
  );

  const orderedRows = useMemo(
    () =>
      treeResult
        ? treeResult.rows
        : buildFlatRows(processes, normalized, sortKey, sortDir),
    [treeResult, processes, normalized, sortKey, sortDir],
  );

  const tableWindow = useTableWindow({
    itemCount: orderedRows.length,
    rowHeight: ROW_HEIGHT_PX,
    overscan: WINDOW_OVERSCAN,
    scrollRef,
  });

  const windowedRows = useMemo(
    () => orderedRows.slice(tableWindow.startIndex, tableWindow.endIndex),
    [orderedRows, tableWindow.startIndex, tableWindow.endIndex],
  );

  const reconcileFocus = useCallback((container: HTMLElement | null) => {
    if (!focusedRef.current) return;
    const activeEl =
      typeof document !== "undefined" ? document.activeElement : null;
    if (!container || !activeEl || !container.contains(activeEl)) {
      focusedRef.current = false;
      onPauseChangeRef.current?.(false);
    }
  }, []);

  // Lazily batch-request app icons only for rows currently inside the visible table window.
  useEffect(() => {
    if (!onRequestIcons || windowedRows.length === 0) return;
    onRequestIcons(windowedRows.map((row) => row.proc.exePath));
  }, [onRequestIcons, windowedRows]);

  // Reconcile detached DOM focus when windowing, filtering, or collapsing unmounts a focused row.
  const prevWindowedRowsRef = useRef(windowedRows);
  useEffect(() => {
    if (prevWindowedRowsRef.current === windowedRows) return;
    prevWindowedRowsRef.current = windowedRows;
    reconcileFocus(scrollRef.current);
  }, [windowedRows, reconcileFocus]);

  const handleSort = (nextKey: ProcessSortKey) => {
    if (nextKey === sortKey) {
      setSortDir((prev) => (prev === "desc" ? "asc" : "desc"));
    } else {
      setSortKey(nextKey);
      setSortDir(nextKey === "name" || nextKey === "pid" ? "asc" : "desc");
    }
  };

  const toggleBranch = useCallback((pid: number) => {
    setToggledPids((prev) => {
      const next = new Set(prev);
      if (next.has(pid)) {
        next.delete(pid);
      } else {
        next.add(pid);
      }
      return next;
    });
  }, []);

  const expandAll = () => {
    setDefaultCollapsed(false);
    setToggledPids(new Set());
  };

  const collapseAll = () => {
    setDefaultCollapsed(true);
    setToggledPids(new Set());
  };

  const renderSortIcon = (key: ProcessSortKey) => {
    if (sortKey !== key) return null;
    return sortDir === "desc" ? (
      <ArrowDown aria-hidden="true" className="h-3 w-3 shrink-0" />
    ) : (
      <ArrowUp aria-hidden="true" className="h-3 w-3 shrink-0" />
    );
  };

  const isBusy = busyAction !== null;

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
        <div className="flex flex-wrap items-center gap-3 tabular-nums">
          <span>
            {orderedRows.length}{" "}
            {viewMode === "tree"
              ? orderedRows.length === 1
                ? "row"
                : "rows"
              : orderedRows.length === 1
                ? "process"
                : "processes"}
          </span>
          {viewMode === "tree" &&
          !isSearching &&
          (treeResult?.parentPids.length ?? 0) > 0 ? (
            <div className="inline-flex items-center gap-1.5">
              <button
                type="button"
                onClick={expandAll}
                className="cursor-pointer rounded px-1.5 py-0.5 text-[0.6875rem] font-medium text-[var(--ink-secondary)] hover:bg-[var(--surface-hover)] hover:text-[var(--ink-primary)]"
              >
                Expand all
              </button>
              <span aria-hidden="true" className="text-[var(--border-default)]">
                ·
              </span>
              <button
                type="button"
                onClick={collapseAll}
                className="cursor-pointer rounded px-1.5 py-0.5 text-[0.6875rem] font-medium text-[var(--ink-secondary)] hover:bg-[var(--surface-hover)] hover:text-[var(--ink-primary)]"
              >
                Collapse all
              </button>
            </div>
          ) : null}
        </div>

        <SegmentedControl
          options={MODE_OPTIONS}
          value={viewMode}
          ariaLabel="Process hierarchy mode"
          onChange={setViewMode}
        />
      </div>

      <div
        ref={tableRegionRef}
        onScroll={(event) => {
          reconcileFocus(event.currentTarget);
        }}
        onFocusCapture={() => {
          focusedRef.current = true;
          onPauseChangeRef.current?.(true);
        }}
        onBlurCapture={(event) => {
          if (
            !event.currentTarget.contains(event.relatedTarget as Node | null)
          ) {
            focusedRef.current = false;
            onPauseChangeRef.current?.(false);
          }
        }}
        className="caliber-scroll max-h-[min(62vh,560px)] overflow-x-auto overflow-y-auto rounded-xl border border-[var(--border-subtle)] bg-[var(--surface-raised)]"
      >
        <table className="w-full border-collapse text-left text-xs">
          <caption className="sr-only">
            Active processes with PID, CPU usage, memory usage, priority, and
            actions
          </caption>
          <thead className="sticky top-0 z-10 bg-[var(--well)] shadow-[inset_0_-1px_0_var(--border-subtle)]">
            <tr className="text-[0.6875rem] font-medium tracking-[0.04em] text-[var(--ink-muted)] uppercase">
              <th
                scope="col"
                className="bg-[var(--well)] px-3.5 py-2.5"
                aria-sort={
                  sortKey === "name"
                    ? sortDir === "asc"
                      ? "ascending"
                      : "descending"
                    : "none"
                }
              >
                <button
                  type="button"
                  onClick={() => handleSort("name")}
                  className="inline-flex cursor-pointer items-center gap-1 hover:text-[var(--ink-primary)]"
                >
                  Process
                  {renderSortIcon("name")}
                </button>
              </th>
              <th
                scope="col"
                className="bg-[var(--well)] px-3 py-2.5 text-right"
                aria-sort={
                  sortKey === "pid"
                    ? sortDir === "asc"
                      ? "ascending"
                      : "descending"
                    : "none"
                }
              >
                <button
                  type="button"
                  onClick={() => handleSort("pid")}
                  className="inline-flex cursor-pointer items-center justify-end gap-1 hover:text-[var(--ink-primary)]"
                >
                  PID
                  {renderSortIcon("pid")}
                </button>
              </th>
              <th
                scope="col"
                className="bg-[var(--well)] px-3 py-2.5 text-right"
                aria-sort={
                  sortKey === "cpu"
                    ? sortDir === "asc"
                      ? "ascending"
                      : "descending"
                    : "none"
                }
              >
                <button
                  type="button"
                  onClick={() => handleSort("cpu")}
                  className="inline-flex cursor-pointer items-center justify-end gap-1 hover:text-[var(--ink-primary)]"
                >
                  CPU
                  {renderSortIcon("cpu")}
                </button>
              </th>
              <th
                scope="col"
                className="bg-[var(--well)] px-3 py-2.5 text-right"
                aria-sort={
                  sortKey === "memory"
                    ? sortDir === "asc"
                      ? "ascending"
                      : "descending"
                    : "none"
                }
              >
                <button
                  type="button"
                  onClick={() => handleSort("memory")}
                  className="inline-flex cursor-pointer items-center justify-end gap-1 hover:text-[var(--ink-primary)]"
                >
                  Memory
                  {renderSortIcon("memory")}
                </button>
              </th>
              <th scope="col" className="bg-[var(--well)] px-3 py-2.5">
                <span
                  title={PRIORITY_HEADER_TOOLTIP}
                  className="inline-flex items-center gap-1"
                >
                  Priority
                  <Info
                    aria-hidden="true"
                    className="h-3 w-3 text-[var(--ink-muted)]"
                  />
                </span>
              </th>
              <th
                scope="col"
                className="bg-[var(--well)] px-3.5 py-2.5 text-right"
              >
                Actions
              </th>
            </tr>
          </thead>
          <tbody>
            {tableWindow.topSpacerPx > 0 ? (
              <tr aria-hidden="true" className="border-0">
                <td
                  colSpan={6}
                  className="border-0 p-0"
                  style={{ height: `${tableWindow.topSpacerPx}px` }}
                />
              </tr>
            ) : null}
            {windowedRows.map((row) => (
              <ProcessRow
                key={row.proc.pid}
                row={row}
                viewMode={viewMode}
                isBusy={isBusy}
                iconSrc={getIcon ? getIcon(row.proc.exePath) : null}
                onToggleBranch={toggleBranch}
                onChangePriority={onChangePriority}
                onRevealFolder={onRevealFolder}
                onRequestTerminate={onRequestTerminate}
              />
            ))}
            {tableWindow.bottomSpacerPx > 0 ? (
              <tr aria-hidden="true" className="border-0">
                <td
                  colSpan={6}
                  className="border-0 p-0"
                  style={{ height: `${tableWindow.bottomSpacerPx}px` }}
                />
              </tr>
            ) : null}
          </tbody>
        </table>
      </div>
    </div>
  );
}
