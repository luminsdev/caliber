import {
  memo,
  useCallback,
  useEffect,
  useId,
  useMemo,
  useRef,
  useState,
  type CSSProperties,
} from "react";
import {
  ArrowDown,
  ArrowUp,
  ChevronDown,
  ChevronRight,
  FolderOpen,
  Info,
  Leaf,
  Lock,
  Shield,
} from "lucide-react";
import type { ProcessInfo, ProcessPriority } from "@/shared/ipc";
import {
  SegmentedControl,
  type SegmentedOption,
} from "@/shared/ui/SegmentedControl";
import {
  buildCollapsibleTreeRows,
  buildFlatRows,
  collectAncestorPids,
  formatCpuTenths,
  formatIoRate,
  formatMemoryKb,
  type DisplayProcessRow,
  type ProcessSortKey,
  type SortDirection,
} from "./processTree";
import { EndProcessButton } from "./EndProcessButton";
import { ProcessIcon } from "./ProcessIcon";
import { revealFocusedControl } from "./revealFocusedControl";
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

const IO_HEADER_TOOLTIP =
  "Live read and write I/O throughput (files, pipes, and local IPC) sampled under Standard User privileges.";

// Columns drop out as the workspace narrows, unless the table is sorted by them.
const PID_COLUMN_HIDE_CLASS = "@max-[760px]:hidden";
const IO_COLUMN_HIDE_CLASS = "@max-[860px]:hidden";

const ROW_HEIGHT_PX = 54;
const WINDOW_OVERSCAN = 6;
const SPOTLIGHT_DURATION_MS = 6000;
const DEFAULT_VIEWPORT_HEIGHT_PX = 560;
const SMOOTH_SCROLL_SETTLE_MS = 600;
const KEYBOARD_SCROLL_KEYS = new Set([
  "ArrowDown",
  "ArrowUp",
  "PageDown",
  "PageUp",
  "Home",
  "End",
  " ",
]);

export interface ExternalSortRequest {
  sortKey: ProcessSortKey;
  sortDir: SortDirection;
  nonce: number;
}

export interface SpotlightRequest {
  pid: number;
  processName: string;
  metric: "cpu" | "memory" | "io";
  nonce: number;
  minSnapshotVersion?: number;
}

export interface ProcessExplorerTabProps {
  processes: ProcessInfo[];
  snapshotVersion?: number;
  ioReady: boolean;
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
  onToggleTame: (
    pid: number,
    expectedName: string,
    expectedCreationTime: string | null,
    tamed: boolean,
    includeChildren: boolean,
  ) => void;
  onRevealFolder: (pid: number) => void;
  onRequestTerminate: (target: TerminateTarget) => void;
  onInteractionPauseChange?: (paused: boolean) => void;
  externalSort?: ExternalSortRequest | null;
  spotlightRequest?: SpotlightRequest | null;
  onTargetExited?: (processName: string, pid: number) => void;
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

/** Loads this high fill the tint. Most rows stay far below them. */
const CPU_TINT_FULL_TENTHS = 200;
const MEMORY_TINT_FULL_KB = 2 * 1024 * 1024;

/** A tint behind a reading, so the heavy rows stand out while the list moves. */
function loadTint(color: string, share: number): CSSProperties | undefined {
  // The curve keeps small loads visible, but well below the heavy ones.
  const strength = Math.round(Math.min(1, share) ** 0.7 * 32);
  return strength < 4
    ? undefined
    : {
        backgroundColor: `color-mix(in oklab, ${color} ${strength}%, transparent)`,
      };
}

function cpuTint(cpuTenths: number): CSSProperties | undefined {
  if (cpuTenths >= 600) return { backgroundColor: "var(--signal-danger-soft)" };
  if (cpuTenths >= CPU_TINT_FULL_TENTHS) {
    return { backgroundColor: "var(--signal-warn-soft)" };
  }
  return loadTint("var(--series-cpu)", cpuTenths / CPU_TINT_FULL_TENTHS);
}

function ioToneClass(bytesPerSec: number, ioReady: boolean): string {
  if (!ioReady || bytesPerSec <= 0) {
    return "text-[var(--ink-muted)]";
  }
  if (bytesPerSec >= 50 * 1024 * 1024) {
    return "font-semibold text-[var(--signal-danger)]";
  }
  if (bytesPerSec >= 10 * 1024 * 1024) {
    return "font-medium text-[var(--signal-warn)]";
  }
  return "text-[var(--ink-primary)]";
}

function priorityHint(priority: ProcessPriority | null): string {
  const active = priority ?? "normal";
  const found = PRIORITY_OPTIONS.find((opt) => opt.value === active);
  return found ? `${found.label}: ${found.hint}` : PRIORITY_HEADER_TOOLTIP;
}

interface ProcessRowProps {
  row: DisplayProcessRow;
  ioReady: boolean;
  viewMode: ExplorerMode;
  sortKey: ProcessSortKey;
  isBusy: boolean;
  isSpotlighted: boolean;
  iconSrc: string | null;
  onSelectRow: (pid: number) => void;
  onToggleBranch: (pid: number) => void;
  onChangePriority: (
    pid: number,
    expectedName: string,
    expectedCreationTime: string | null,
    priority: ProcessPriority,
  ) => void;
  onToggleTame: (
    pid: number,
    expectedName: string,
    expectedCreationTime: string | null,
    tamed: boolean,
    includeChildren: boolean,
  ) => void;
  onRevealFolder: (pid: number) => void;
  onRequestTerminate: (target: TerminateTarget) => void;
}

const ProcessRow = memo(function ProcessRow({
  row,
  ioReady,
  viewMode,
  sortKey,
  isBusy,
  isSpotlighted,
  iconSrc,
  onSelectRow,
  onToggleBranch,
  onChangePriority,
  onToggleTame,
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
    displayIoBytesPerSec,
    subtreeTamedCount,
    subtreeEligibleCount,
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

  const showEfficiencyPill = rolledUp ? subtreeTamedCount > 0 : proc.tamed;
  const efficiencyPillLabel =
    rolledUp && subtreeTamedCount < subtreeEligibleCount
      ? `Efficiency ${subtreeTamedCount}/${subtreeEligibleCount}`
      : "Efficiency";

  // Badges hide when the row is narrow, so the name tooltip repeats all of them.
  const nameTooltip = [
    proc.name,
    showEfficiencyPill ? efficiencyPillLabel : null,
    proc.protected ? "Protected" : proc.accessLimited ? "Read-only" : null,
    hasChildren ? `${descendantCount + 1} processes` : null,
    proc.listeningPorts.length > 0
      ? `${proc.listeningPorts.length === 1 ? "Port" : "Ports"} ${proc.listeningPorts.join(", ")}`
      : null,
  ]
    .filter(Boolean)
    .join(" · ");

  const tameDisabled = rolledUp
    ? subtreeEligibleCount === 0 || isBusy
    : readOnly || isBusy;
  const isTamedActive = rolledUp
    ? subtreeEligibleCount > 0 && subtreeTamedCount === subtreeEligibleCount
    : proc.tamed;
  const nextTamed = !isTamedActive;
  const groupCount = descendantCount + 1;
  const tameAriaLabel = rolledUp
    ? nextTamed
      ? `Enable Efficiency mode for ${proc.name} group (${groupCount} processes)`
      : `Restore normal priority for ${proc.name} group (${groupCount} processes)`
    : nextTamed
      ? `Enable Efficiency mode for ${proc.name} PID ${proc.pid}`
      : `Restore normal priority for ${proc.name} PID ${proc.pid}`;
  const tameTooltip = rolledUp
    ? subtreeEligibleCount === 0
      ? (disabledReason ?? "All processes in this group are read-only or protected")
      : nextTamed
        ? `Tame ${proc.name} group (${groupCount} processes) into Efficiency mode`
        : `Untame ${proc.name} group (${groupCount} processes) and restore normal priority`
    : (disabledReason ??
      (nextTamed
        ? `Tame ${proc.name} (PID ${proc.pid}) into Efficiency mode`
        : `Untame ${proc.name} (PID ${proc.pid}) and restore normal priority`));

  return (
    <tr
      data-spotlight={isSpotlighted ? "true" : undefined}
      onClick={() => onSelectRow(proc.pid)}
      className={`h-[54px] border-b transition-colors duration-100 ${
        isSpotlighted
          ? "border-[var(--accent-border)] bg-[color-mix(in_srgb,var(--accent-solid)_12%,var(--group))] shadow-[inset_0_0_0_1px_var(--accent-border)] forced-colors:outline forced-colors:outline-1 forced-colors:-outline-offset-1 forced-colors:outline-[Highlight]"
          : "border-[var(--border-subtle)] hover:bg-[var(--surface-hover)]/50"
      } ${isSearchContext ? "opacity-65" : ""}`}
    >
      <td className="w-full max-w-0 min-w-[220px] px-3.5 py-1.5 @max-[730px]:min-w-[160px]">
        <div
          style={
            depth > 0 ? { paddingLeft: `${depth * 16 + 4}px` } : undefined
          }
          className="-mx-1 flex h-[42px] min-w-0 items-center gap-1.5 overflow-hidden px-1"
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
                  <ChevronRight aria-hidden="true" className="h-4 w-4" />
                ) : (
                  <ChevronDown aria-hidden="true" className="h-4 w-4" />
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

          <div className="flex h-[42px] min-w-0 flex-1 flex-col justify-center overflow-hidden">
            <div className="flex min-w-0 items-center gap-1.5 overflow-hidden">
              <span
                title={nameTooltip}
                className="max-w-full shrink-0 truncate leading-tight font-medium text-[var(--ink-primary)]"
              >
                {proc.name}
              </span>
              <div className="caliber-badge-run">
                {showEfficiencyPill ? (
                  <span
                    title="Running in Windows Efficiency mode (reversible)"
                    className="inline-flex shrink-0 items-center gap-1 rounded-full forced-colors:border bg-[var(--signal-ok-soft)] px-1.5 py-0.5 text-xs leading-none font-medium tabular-nums text-[var(--signal-ok)]"
                  >
                    <Leaf aria-hidden="true" className="h-3 w-3" />
                    {efficiencyPillLabel}
                  </span>
                ) : null}
                {proc.protected ? (
                  <span
                    title={disabledReason}
                    className="inline-flex shrink-0 items-center gap-1 rounded-full bg-[var(--fill)] px-1.5 py-0.5 text-xs leading-none text-[var(--ink-muted)]"
                  >
                    <Shield aria-hidden="true" className="h-3 w-3" />
                    Protected
                  </span>
                ) : proc.accessLimited ? (
                  <span
                    title={disabledReason}
                    className="inline-flex shrink-0 items-center gap-1 rounded-full bg-[var(--fill)] px-1.5 py-0.5 text-xs leading-none text-[var(--ink-muted)]"
                  >
                    <Lock aria-hidden="true" className="h-3 w-3" />
                    Read-only
                  </span>
                ) : null}
                {hasChildren ? (
                  <span
                    title={`${descendantCount} child ${childLabel}`}
                    className="shrink-0 rounded-full bg-[var(--fill)] px-1.5 py-0.5 text-xs leading-none tabular-nums text-[var(--ink-secondary)]"
                  >
                    {descendantCount + 1}
                  </span>
                ) : null}
                {proc.listeningPorts.slice(0, 3).map((port) => (
                  <span
                    key={port}
                    className="shrink-0 rounded bg-[var(--fill)] px-1 py-0.5 text-xs leading-none tabular-nums text-[var(--ink-secondary)]"
                  >
                    :{port}
                  </span>
                ))}
                {proc.listeningPorts.length > 3 ? (
                  <span className="shrink-0 text-xs leading-none tabular-nums text-[var(--ink-muted)]">
                    +{proc.listeningPorts.length - 3}
                  </span>
                ) : null}
              </div>
            </div>
            {proc.commandLine || proc.exePath ? (
              <p
                className="mt-0.5 truncate font-mono text-xs leading-tight text-[var(--ink-muted)]"
                title={proc.commandLine ?? proc.exePath ?? undefined}
              >
                {proc.commandLine ?? proc.exePath}
              </p>
            ) : null}
          </div>
        </div>
      </td>
      <td
        className={`whitespace-nowrap px-3 py-1.5 text-right tabular-nums text-[var(--ink-secondary)] @max-[1000px]:px-2 ${
          sortKey === "pid" ? "" : PID_COLUMN_HIDE_CLASS
        }`}
      >
        <div className="flex h-[42px] flex-col justify-center overflow-hidden">
          {proc.pid}
        </div>
      </td>
      <td
        title={
          rolledUp
            ? `Combined CPU across ${descendantCount + 1} processes in this group`
            : undefined
        }
        className={`whitespace-nowrap px-3 py-1.5 text-right tabular-nums @max-[1000px]:px-2 ${cpuToneClass(
          displayCpuTenths,
        )}`}
      >
        <div className="-mr-1.5 flex h-[42px] flex-col items-end justify-center overflow-hidden">
          <span
            className="rounded-md px-1.5 py-0.5"
            style={cpuTint(displayCpuTenths)}
          >
            {formatCpuTenths(displayCpuTenths)}
          </span>
        </div>
      </td>
      <td
        title={
          rolledUp
            ? `Combined memory across ${descendantCount + 1} processes in this group`
            : undefined
        }
        className="whitespace-nowrap px-3 py-1.5 text-right tabular-nums text-[var(--ink-primary)] @max-[1000px]:px-2"
      >
        <div className="-mr-1.5 flex h-[42px] flex-col items-end justify-center overflow-hidden">
          <span
            className="rounded-md px-1.5 py-0.5"
            style={loadTint(
              "var(--series-memory)",
              displayMemoryKb / MEMORY_TINT_FULL_KB,
            )}
          >
            {formatMemoryKb(displayMemoryKb)}
          </span>
        </div>
      </td>
      <td
        title={
          rolledUp
            ? `Combined read/write I/O across ${descendantCount + 1} processes in this group`
            : undefined
        }
        className={`whitespace-nowrap px-3 py-1.5 text-right tabular-nums @max-[1000px]:px-2 ${ioToneClass(
          displayIoBytesPerSec,
          ioReady,
        )} ${sortKey === "io" ? "" : IO_COLUMN_HIDE_CLASS}`}
      >
        <div className="flex h-[42px] flex-col justify-center overflow-hidden">
          {formatIoRate(displayIoBytesPerSec, ioReady)}
        </div>
      </td>
      <td className="whitespace-nowrap px-3 py-1.5 @max-[1000px]:px-2">
        <div className="-mx-1 flex h-[42px] flex-col justify-center overflow-hidden px-1">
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
            data-default={
              proc.priority === null || proc.priority === "normal"
                ? "true"
                : undefined
            }
            className="caliber-input caliber-select caliber-select-quiet w-[7.75rem]"
          >
            {PRIORITY_OPTIONS.map((opt) => (
              <option key={opt.value} value={opt.value} title={opt.hint}>
                {opt.label}
              </option>
            ))}
          </select>
        </div>
      </td>
      <td className="caliber-pinned-actions whitespace-nowrap px-3.5 py-1.5 text-right @max-[1000px]:px-2">
        <div className="-mx-1 flex h-[42px] items-center justify-end gap-1.5 overflow-hidden px-1">
          <button
            type="button"
            disabled={tameDisabled}
            aria-pressed={isTamedActive}
            title={tameTooltip}
            aria-label={tameAriaLabel}
            onClick={() =>
              onToggleTame(
                proc.pid,
                proc.name,
                proc.creationTime,
                nextTamed,
                rolledUp,
              )
            }
            className={
              isTamedActive
                ? "caliber-pressable inline-flex h-8 w-8 cursor-pointer items-center justify-center rounded-md forced-colors:border bg-[var(--signal-ok-soft)] text-[var(--signal-ok)] hover:bg-[color-mix(in_oklab,var(--signal-ok)_20%,transparent)] disabled:cursor-not-allowed disabled:opacity-45"
                : "caliber-pressable caliber-btn caliber-btn-icon caliber-btn-quiet caliber-btn-sm"
            }
          >
            <Leaf aria-hidden="true" className="h-4 w-4" />
          </button>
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
            className="caliber-pressable caliber-btn caliber-btn-icon caliber-btn-quiet caliber-btn-sm"
          >
            <FolderOpen aria-hidden="true" className="h-4 w-4" />
          </button>
          <EndProcessButton
            target={{
              pid: proc.pid,
              name: proc.name,
              creationTime: proc.creationTime,
              exePath: proc.exePath,
              ports: proc.listeningPorts,
              hasWindow: proc.hasWindow,
            }}
            disabled={readOnly || isBusy}
            disabledReason={disabledReason}
            onRequest={onRequestTerminate}
          />
        </div>
      </td>
    </tr>
  );
});

export function ProcessExplorerTab({
  processes,
  snapshotVersion = 0,
  ioReady,
  query,
  busyAction,
  getIcon,
  onRequestIcons,
  onChangePriority,
  onToggleTame,
  onRevealFolder,
  onRequestTerminate,
  onInteractionPauseChange,
  externalSort = null,
  spotlightRequest = null,
  onTargetExited,
}: ProcessExplorerTabProps) {
  const captionId = useId();
  const [viewMode, setViewMode] = useState<ExplorerMode>("tree");
  const [defaultCollapsed, setDefaultCollapsed] = useState(true);
  const [toggledPids, setToggledPids] = useState<ReadonlySet<number>>(
    () => new Set(),
  );
  const [sortKey, setSortKey] = useState<ProcessSortKey>("memory");
  const [sortDir, setSortDir] = useState<SortDirection>("desc");

  const [prevExternalSortNonce, setPrevExternalSortNonce] = useState<
    number | null
  >(null);
  const [resolvedSpotlightNonce, setResolvedSpotlightNonce] = useState<
    number | null
  >(null);
  const [spotlightPid, setSpotlightPid] = useState<number | null>(null);
  const [spotlightNonce, setSpotlightNonce] = useState<number | null>(null);
  const [exitedNotice, setExitedNotice] = useState<{
    pid: number;
    processName: string;
    nonce: number;
  } | null>(null);
  const [pendingScrollTarget, setPendingScrollTarget] = useState<{
    pid: number;
    triggerSeq: number;
  } | null>(null);
  const [awaitColdRecenter, setAwaitColdRecenter] = useState<{
    pid: number;
    metric: "cpu" | "io";
    nonce: number;
  } | null>(null);

  const scrollRef = useRef<HTMLDivElement | null>(null);
  const focusedRef = useRef(false);
  const onPauseChangeRef = useRef(onInteractionPauseChange);
  const emittedExitedNonceRef = useRef<number | null>(null);
  const lastScrolledSeqRef = useRef<number | null>(null);
  const programmaticScrollRef = useRef(false);
  const programmaticScrollTargetRef = useRef<number | null>(null);
  const programmaticScrollTimerRef = useRef<number | null>(null);

  const clearProgrammaticScrollGuard = useCallback(() => {
    programmaticScrollTargetRef.current = null;
    if (programmaticScrollTimerRef.current !== null) {
      window.clearTimeout(programmaticScrollTimerRef.current);
      programmaticScrollTimerRef.current = null;
    }
  }, []);

  useEffect(() => {
    return () => {
      clearProgrammaticScrollGuard();
    };
  }, [clearProgrammaticScrollGuard]);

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

  // Render-time sync for external sort requests (from Monitor or Command Palette).
  if (externalSort && externalSort.nonce !== prevExternalSortNonce) {
    setPrevExternalSortNonce(externalSort.nonce);
    setSortKey(externalSort.sortKey);
    setSortDir(externalSort.sortDir);
  } else if (!externalSort && prevExternalSortNonce !== null) {
    setPrevExternalSortNonce(null);
  }

  // Render-time sync: typing a non-empty search query clears active spotlight & pending re-center.
  const [prevNormalizedQuery, setPrevNormalizedQuery] = useState(normalized);
  if (normalized !== prevNormalizedQuery) {
    setPrevNormalizedQuery(normalized);
    if (normalized.length > 0) {
      setSpotlightPid(null);
      setSpotlightNonce(null);
      setPendingScrollTarget(null);
      setAwaitColdRecenter(null);
    }
  }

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

  // Render-time spotlight resolution once processes snapshot is non-empty (and fresh if requested).
  const snapshotFreshEnough =
    spotlightRequest?.minSnapshotVersion === undefined ||
    snapshotVersion >= spotlightRequest.minSnapshotVersion;
  if (
    spotlightRequest &&
    spotlightRequest.nonce !== resolvedSpotlightNonce &&
    processes.length > 0 &&
    snapshotFreshEnough
  ) {
    setResolvedSpotlightNonce(spotlightRequest.nonce);
    const targetExists = processes.some(
      (proc) => proc.pid === spotlightRequest.pid,
    );
    if (targetExists) {
      if (treeResult) {
        const ancestors = collectAncestorPids(
          treeResult.effectiveParent,
          spotlightRequest.pid,
        );
        let needsExpand = false;
        for (const ancestorPid of ancestors) {
          const currentlyCollapsed =
            defaultCollapsed !== toggledPids.has(ancestorPid);
          if (currentlyCollapsed) {
            needsExpand = true;
            break;
          }
        }
        if (needsExpand) {
          const nextToggled = new Set(toggledPids);
          for (const ancestorPid of ancestors) {
            if (defaultCollapsed) {
              nextToggled.add(ancestorPid);
            } else {
              nextToggled.delete(ancestorPid);
            }
          }
          setToggledPids(nextToggled);
        }
      }
      setSpotlightPid(spotlightRequest.pid);
      setSpotlightNonce(spotlightRequest.nonce);
      setExitedNotice(null);
      setPendingScrollTarget({
        pid: spotlightRequest.pid,
        triggerSeq: spotlightRequest.nonce * 2,
      });
      const isColdCpuSnapshot =
        spotlightRequest.metric === "cpu" &&
        processes.every((proc) => proc.cpuTenths === 0);
      const isColdIoSnapshot = spotlightRequest.metric === "io" && !ioReady;
      setAwaitColdRecenter(
        isColdCpuSnapshot
          ? {
              pid: spotlightRequest.pid,
              metric: "cpu",
              nonce: spotlightRequest.nonce,
            }
          : isColdIoSnapshot
            ? {
                pid: spotlightRequest.pid,
                metric: "io",
                nonce: spotlightRequest.nonce,
              }
            : null,
      );
    } else {
      setSpotlightPid(null);
      setSpotlightNonce(null);
      setPendingScrollTarget(null);
      setAwaitColdRecenter(null);
      setExitedNotice({
        pid: spotlightRequest.pid,
        processName: spotlightRequest.processName,
        nonce: spotlightRequest.nonce,
      });
    }
  } else if (!spotlightRequest && spotlightPid !== null) {
    setSpotlightPid(null);
    setSpotlightNonce(null);
    setPendingScrollTarget(null);
    setAwaitColdRecenter(null);
  }

  // One-shot cold-metric re-center when primed CPU or I/O deltas arrive without intervening user interaction.
  if (
    awaitColdRecenter !== null &&
    ((awaitColdRecenter.metric === "cpu" &&
      processes.some((proc) => proc.cpuTenths > 0)) ||
      (awaitColdRecenter.metric === "io" && ioReady))
  ) {
    setAwaitColdRecenter(null);
    if (processes.some((proc) => proc.pid === awaitColdRecenter.pid)) {
      setPendingScrollTarget({
        pid: awaitColdRecenter.pid,
        triggerSeq: awaitColdRecenter.nonce * 2 + 1,
      });
    }
  }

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

  // Emit exited-PID toast once per unresolved spotlight request.
  useEffect(() => {
    if (!exitedNotice || emittedExitedNonceRef.current === exitedNotice.nonce) {
      return;
    }
    emittedExitedNonceRef.current = exitedNotice.nonce;
    onTargetExited?.(exitedNotice.processName, exitedNotice.pid);
  }, [exitedNotice, onTargetExited]);

  // Auto-clear spotlight highlight after 6 seconds.
  useEffect(() => {
    if (spotlightPid === null || spotlightNonce === null) {
      return;
    }
    const timerId = window.setTimeout(() => {
      setSpotlightPid(null);
      setSpotlightNonce(null);
      setAwaitColdRecenter(null);
    }, SPOTLIGHT_DURATION_MS);
    return () => {
      window.clearTimeout(timerId);
    };
  }, [spotlightPid, spotlightNonce]);

  // Center virtualized scroll viewport on the spotlighted row once per scroll trigger.
  useEffect(() => {
    if (
      !pendingScrollTarget ||
      lastScrolledSeqRef.current === pendingScrollTarget.triggerSeq
    ) {
      return;
    }
    const targetIdx = orderedRows.findIndex(
      (row) => row.proc.pid === pendingScrollTarget.pid,
    );
    if (targetIdx < 0) {
      return;
    }
    const el = scrollRef.current;
    if (!el) {
      return;
    }

    lastScrolledSeqRef.current = pendingScrollTarget.triggerSeq;
    const viewportHeight =
      el.clientHeight > 0 ? el.clientHeight : DEFAULT_VIEWPORT_HEIGHT_PX;
    const maxScrollTop = Math.max(
      0,
      orderedRows.length * ROW_HEIGHT_PX - viewportHeight,
    );
    const desiredTop = Math.max(
      0,
      Math.min(
        maxScrollTop,
        Math.round(
          targetIdx * ROW_HEIGHT_PX - (viewportHeight - ROW_HEIGHT_PX) / 2,
        ),
      ),
    );

    const prefersReducedMotion =
      typeof window !== "undefined" &&
      typeof window.matchMedia === "function" &&
      window.matchMedia("(prefers-reduced-motion: reduce)").matches;

    clearProgrammaticScrollGuard();

    if (Math.abs(el.scrollTop - desiredTop) <= 1) {
      return;
    }

    programmaticScrollRef.current = true;
    try {
      if (typeof el.scrollTo === "function") {
        // Only track smooth asynchronous scrolls; reduced-motion ("auto") scrolls
        // apply synchronously and must not leave programmaticScrollTargetRef armed.
        if (!prefersReducedMotion) {
          programmaticScrollTargetRef.current = desiredTop;
          programmaticScrollTimerRef.current = window.setTimeout(() => {
            programmaticScrollTargetRef.current = null;
            programmaticScrollTimerRef.current = null;
          }, SMOOTH_SCROLL_SETTLE_MS);
        }
        el.scrollTo({
          top: desiredTop,
          behavior: prefersReducedMotion ? "auto" : "smooth",
        });
      } else {
        el.scrollTop = desiredTop;
        el.dispatchEvent(new Event("scroll"));
      }
    } finally {
      programmaticScrollRef.current = false;
    }
  }, [pendingScrollTarget, orderedRows, clearProgrammaticScrollGuard]);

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

  // Reconcile detached DOM focus when a focused action button becomes disabled during an action
  // (Chromium/WebView2 drops focus to document.body without firing blur on the table region).
  const prevBusyActionRef = useRef(busyAction);
  useEffect(() => {
    if (prevBusyActionRef.current === busyAction) return;
    prevBusyActionRef.current = busyAction;
    reconcileFocus(scrollRef.current);
  }, [busyAction, reconcileFocus]);

  const clearSpotlight = useCallback(() => {
    setSpotlightPid(null);
    setSpotlightNonce(null);
    setPendingScrollTarget(null);
    setAwaitColdRecenter(null);
  }, []);

  const handleSort = (nextKey: ProcessSortKey) => {
    clearSpotlight();
    if (nextKey === sortKey) {
      setSortDir((prev) => (prev === "desc" ? "asc" : "desc"));
    } else {
      setSortKey(nextKey);
      setSortDir(nextKey === "name" || nextKey === "pid" ? "asc" : "desc");
    }
  };

  const handleSelectRow = useCallback(
    (pid: number) => {
      if (spotlightPid !== null && pid !== spotlightPid) {
        clearSpotlight();
      }
    },
    [spotlightPid, clearSpotlight],
  );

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
      <ArrowDown aria-hidden="true" className="h-3.5 w-3.5 shrink-0" />
    ) : (
      <ArrowUp aria-hidden="true" className="h-3.5 w-3.5 shrink-0" />
    );
  };

  const isBusy = busyAction !== null;

  if (orderedRows.length === 0) {
    return (
      <div className="rounded-xl border border-[var(--border-subtle)] bg-[var(--group)] px-6 py-10 text-center">
        <p className="text-[0.9375rem] font-medium text-[var(--ink-primary)]">
          No matching processes
        </p>
        <p className="mt-1 text-[0.875rem] text-[var(--ink-muted)]">
          Adjust your search query to match a process name, PID, command line,
          or listening port.
        </p>
      </div>
    );
  }

  return (
    <div className="space-y-2.5">
      <div className="flex flex-wrap items-center justify-between gap-2 text-[0.875rem] text-[var(--ink-muted)]">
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
                className="cursor-pointer rounded px-1.5 py-0.5 text-xs font-medium text-[var(--ink-secondary)] hover:bg-[var(--surface-hover)] hover:text-[var(--ink-primary)]"
              >
                Expand all
              </button>
              <span aria-hidden="true" className="text-[var(--border-default)]">
                ·
              </span>
              <button
                type="button"
                onClick={collapseAll}
                className="cursor-pointer rounded px-1.5 py-0.5 text-xs font-medium text-[var(--ink-secondary)] hover:bg-[var(--surface-hover)] hover:text-[var(--ink-primary)]"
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
        tabIndex={0}
        role="region"
        aria-labelledby={captionId}
        onWheel={() => {
          clearProgrammaticScrollGuard();
          if (awaitColdRecenter !== null) {
            setAwaitColdRecenter(null);
          }
        }}
        onPointerDown={() => {
          clearProgrammaticScrollGuard();
          if (awaitColdRecenter !== null) {
            setAwaitColdRecenter(null);
          }
        }}
        onKeyDown={(event) => {
          if (KEYBOARD_SCROLL_KEYS.has(event.key)) {
            clearProgrammaticScrollGuard();
            if (awaitColdRecenter !== null) {
              setAwaitColdRecenter(null);
            }
          }
        }}
        onScroll={(event) => {
          if (!programmaticScrollRef.current) {
            const target = programmaticScrollTargetRef.current;
            if (target !== null) {
              if (Math.abs(event.currentTarget.scrollTop - target) <= 2) {
                clearProgrammaticScrollGuard();
              }
            } else if (awaitColdRecenter !== null) {
              setAwaitColdRecenter(null);
            }
          }
          reconcileFocus(event.currentTarget);
        }}
        onFocusCapture={(event) => {
          revealFocusedControl(event.currentTarget, event.target);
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
        className="caliber-scroll max-h-[min(64vh,640px)] overflow-x-auto overflow-y-auto rounded-xl border border-[var(--border-subtle)] bg-[var(--group)]"
      >
        <table className="w-full border-collapse text-left text-[0.875rem]">
          <caption id={captionId} className="sr-only">
            Active processes with PID, CPU usage, memory usage, I/O throughput,
            priority, and actions
          </caption>
          <thead className="sticky top-0 z-10 bg-[var(--group)] shadow-[inset_0_-1px_0_var(--border-subtle)]">
            <tr className="text-[0.875rem] font-medium text-[var(--ink-muted)] [&>th]:font-medium">
              <th
                scope="col"
                className="w-full max-w-0 min-w-[220px] bg-[var(--group)] px-3.5 py-2.5 @max-[730px]:min-w-[160px]"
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
                className={`bg-[var(--group)] px-3 py-2.5 text-right @max-[1000px]:px-2 ${
                  sortKey === "pid" ? "" : PID_COLUMN_HIDE_CLASS
                }`}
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
                className="bg-[var(--group)] px-3 py-2.5 text-right @max-[1000px]:px-2"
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
                className="bg-[var(--group)] px-3 py-2.5 text-right @max-[1000px]:px-2"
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
              <th
                scope="col"
                className={`bg-[var(--group)] px-3 py-2.5 text-right @max-[1000px]:px-2 ${
                  sortKey === "io" ? "" : IO_COLUMN_HIDE_CLASS
                }`}
                aria-sort={
                  sortKey === "io"
                    ? sortDir === "asc"
                      ? "ascending"
                      : "descending"
                    : "none"
                }
              >
                <button
                  type="button"
                  title={IO_HEADER_TOOLTIP}
                  onClick={() => handleSort("io")}
                  className="inline-flex cursor-pointer items-center justify-end gap-1 hover:text-[var(--ink-primary)]"
                >
                  I/O
                  {renderSortIcon("io")}
                </button>
              </th>
              <th
                scope="col"
                className="bg-[var(--group)] px-3 py-2.5 @max-[1000px]:px-2"
              >
                <span
                  title={PRIORITY_HEADER_TOOLTIP}
                  className="inline-flex items-center gap-1"
                >
                  Priority
                  <Info
                    aria-hidden="true"
                    className="h-3.5 w-3.5 text-[var(--ink-muted)]"
                  />
                </span>
              </th>
              <th
                scope="col"
                className="caliber-pinned-actions px-3.5 py-2.5 text-right @max-[1000px]:px-2"
              >
                Actions
              </th>
            </tr>
          </thead>
          <tbody>
            {tableWindow.topSpacerPx > 0 ? (
              <tr aria-hidden="true" className="border-0">
                <td
                  colSpan={7}
                  className="border-0 p-0"
                  style={{ height: `${tableWindow.topSpacerPx}px` }}
                />
              </tr>
            ) : null}
            {windowedRows.map((row) => (
              <ProcessRow
                key={row.proc.pid}
                row={row}
                ioReady={ioReady}
                viewMode={viewMode}
                sortKey={sortKey}
                isBusy={isBusy}
                isSpotlighted={spotlightPid === row.proc.pid}
                iconSrc={getIcon ? getIcon(row.proc.exePath) : null}
                onSelectRow={handleSelectRow}
                onToggleBranch={toggleBranch}
                onChangePriority={onChangePriority}
                onToggleTame={onToggleTame}
                onRevealFolder={onRevealFolder}
                onRequestTerminate={onRequestTerminate}
              />
            ))}
            {tableWindow.bottomSpacerPx > 0 ? (
              <tr aria-hidden="true" className="border-0">
                <td
                  colSpan={7}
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
