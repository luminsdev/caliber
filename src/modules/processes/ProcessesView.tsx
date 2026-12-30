import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Leaf, Pause, Play, RefreshCw, Search } from "lucide-react";
import type {
  FileLockHolder,
  ModuleStatus,
  ProcessPriority,
} from "@/shared/ipc";
import { parseProcessesDeepLink } from "@/shared/navigation";
import { ErrorBanner } from "@/shared/ui/ErrorBanner";
import { ModuleHeader } from "@/shared/ui/ModuleHeader";
import { ModuleStateView, type UiState } from "@/shared/ui/ModuleStateView";
import {
  isModuleStatusActive,
  resolveModuleStateAction,
  resolveModuleUiState,
} from "@/shared/ui/moduleState";
import {
  SegmentedControl,
  type SegmentedOption,
} from "@/shared/ui/SegmentedControl";
import { ToastNotice } from "@/shared/ui/ToastNotice";
import { FileLocksTab } from "./FileLocksTab";
import { PortsTab } from "./PortsTab";
import {
  ProcessExplorerTab,
  type ExternalSortRequest,
  type SpotlightRequest,
} from "./ProcessExplorerTab";
import { countDescendants, formatCpuTenths } from "./processTree";
import { TerminateDialog, type TerminateTarget } from "./TerminateDialog";
import { useFileLocksState } from "./useFileLocksState";
import { useProcessExit } from "./useProcessExit";
import { useProcessIcons } from "./useProcessIcons";
import {
  useProcessesState,
  type RefreshSpeedMs,
} from "./useProcessesState";

export type ProcessesTab = "ports" | "processes" | "locks";

const TAB_OPTIONS: readonly SegmentedOption<ProcessesTab>[] = [
  { value: "ports", label: "Port Finder" },
  { value: "processes", label: "Processes" },
  { value: "locks", label: "File Locks" },
];

const REFRESH_SPEED_OPTIONS: readonly {
  value: RefreshSpeedMs;
  label: string;
}[] = [
  { value: 1000, label: "Live · 1s" },
  { value: 2000, label: "Live · 2s" },
  { value: 5000, label: "Live · 5s" },
  { value: 0, label: "Paused" },
];

export interface ProcessesViewProps {
  status: ModuleStatus;
  onEnable: () => void;
  activeTab?: ProcessesTab;
  onTabChange?: (tab: ProcessesTab) => void;
  initialQuery?: string | null;
  initialQueryNonce?: number;
  onConsumeInitialQuery?: () => void;
}

export function ProcessesView({
  status,
  onEnable,
  activeTab,
  onTabChange,
  initialQuery,
  initialQueryNonce,
  onConsumeInitialQuery,
}: ProcessesViewProps) {
  const isModuleActive = isModuleStatusActive(status);

  const [localTab, setLocalTab] = useState<ProcessesTab>("ports");
  const isControlledTab = onTabChange !== undefined;
  const tab = activeTab ?? localTab;
  const [query, setQuery] = useState("");
  const [prevModuleActive, setPrevModuleActive] = useState(isModuleActive);
  const [prevTab, setPrevTab] = useState<ProcessesTab>(tab);
  const [prevNav, setPrevNav] = useState<{
    query: string | null;
    nonce: number | undefined;
  }>({ query: null, nonce: undefined });
  const [navRequestSeq, setNavRequestSeq] = useState(0);
  const [externalSort, setExternalSort] =
    useState<ExternalSortRequest | null>(null);
  const [spotlightRequest, setSpotlightRequest] =
    useState<SpotlightRequest | null>(null);
  const [pendingPrimeRequest, setPendingPrimeRequest] = useState<{
    metric: "cpu" | "io";
    nonce: number;
  } | null>(null);
  const [pendingLockRequest, setPendingLockRequest] = useState<{
    paths: string[];
    nonce: number;
  } | null>(null);
  const [pendingTerminate, setPendingTerminate] =
    useState<TerminateTarget | null>(null);
  const [pendingChildCount, setPendingChildCount] = useState<number | null>(
    null,
  );
  // Set once the app was asked to close, until it ends or the user stops waiting.
  const [waitingForExit, setWaitingForExit] = useState(false);

  const lastConsumedKeyRef = useRef<string | null>(null);
  const primedNonceRef = useRef<number | null>(null);
  const handledLockNonceRef = useRef<number | null>(null);
  const lockRecheckTimerRef = useRef<number | null>(null);
  const tabSwitcherRef = useRef<HTMLDivElement | null>(null);
  const focusTabSwitcherRef = useRef(false);

  // Render-time deep-link sync runs before hooks that depend on `tab` so landing
  // directly on a `lock:` / `locks:` link sets `localTab = "locks"` before
  // `useProcessesState` decides whether snapshot polling is enabled.
  const normalizedInitialQuery = initialQuery ?? null;
  if (
    isModuleActive &&
    normalizedInitialQuery &&
    (normalizedInitialQuery !== prevNav.query ||
      initialQueryNonce !== prevNav.nonce)
  ) {
    const nextNonce = navRequestSeq + 1;
    setPrevNav({ query: normalizedInitialQuery, nonce: initialQueryNonce });
    setNavRequestSeq(nextNonce);

    const parsed = parseProcessesDeepLink(normalizedInitialQuery);
    if (parsed?.kind === "port") {
      if (!isControlledTab) {
        setLocalTab("ports");
      }
      setQuery(parsed.portQuery);
      setExternalSort(null);
      setSpotlightRequest(null);
      setPendingPrimeRequest(null);
    } else if (parsed?.kind === "top") {
      if (!isControlledTab) {
        setLocalTab("processes");
      }
      setQuery("");
      setExternalSort({
        sortKey: parsed.metric,
        sortDir: "desc",
        nonce: nextNonce,
      });
      setSpotlightRequest(null);
      setPendingPrimeRequest(
        parsed.metric === "cpu" || parsed.metric === "io"
          ? { metric: parsed.metric, nonce: nextNonce }
          : null,
      );
    } else if (parsed?.kind === "focus") {
      if (!isControlledTab) {
        setLocalTab("processes");
      }
      setQuery("");
      setExternalSort({
        sortKey: parsed.metric,
        sortDir: "desc",
        nonce: nextNonce,
      });
      setSpotlightRequest({
        pid: parsed.pid,
        processName: parsed.processName,
        metric: parsed.metric,
        nonce: nextNonce,
      });
      setPendingPrimeRequest(
        parsed.metric === "cpu" || parsed.metric === "io"
          ? { metric: parsed.metric, nonce: nextNonce }
          : null,
      );
    } else if (parsed?.kind === "lock") {
      if (!isControlledTab) {
        setLocalTab("locks");
      }
      setExternalSort(null);
      setSpotlightRequest(null);
      setPendingPrimeRequest(null);
      setPendingLockRequest({ paths: parsed.paths, nonce: nextNonce });
    } else if (parsed?.kind === "raw_search") {
      setQuery(parsed.query);
      setExternalSort(null);
      setSpotlightRequest(null);
      setPendingPrimeRequest(null);
    }
  } else if (!normalizedInitialQuery && prevNav.query !== null) {
    setPrevNav({ query: null, nonce: initialQueryNonce });
  }

  // Clear consumed one-shot deep-link state on in-place disable so re-enabling opens cleanly.
  if (isModuleActive !== prevModuleActive) {
    setPrevModuleActive(isModuleActive);
    if (!isModuleActive) {
      setExternalSort(null);
      setSpotlightRequest(null);
      setPendingPrimeRequest(null);
      setPendingLockRequest(null);
      setQuery("");
    }
  }

  // Clear consumed explorer deep-link intent whenever leaving the Processes tab so remounts never replay it.
  if (tab !== prevTab) {
    setPrevTab(tab);
    if (tab !== "processes") {
      setExternalSort(null);
      setSpotlightRequest(null);
      setPendingPrimeRequest(null);
    }
  }

  const effectiveTab: ProcessesTab = activeTab ?? localTab;
  const snapshotEnabled = isModuleActive && effectiveTab !== "locks";

  const {
    snapshot,
    snapshotVersion,
    loading,
    refreshing,
    loadError,
    pollError,
    actionError,
    actionNotice,
    noticeKey,
    canUndoNotice,
    undoingNotice,
    busyAction,
    refreshSpeedMs,
    setRefreshSpeedMs,
    toggleLivePause,
    pauseMode,
    pauseReason,
    setInteractionPaused,
    refresh,
    terminateProcess,
    closeProcess,
    setProcessPriority,
    setProcessTamed,
    revealProcessFolder,
    emitNotice,
    clearActionError,
    clearActionNotice,
    triggerUndoNotice,
  } = useProcessesState(
    isModuleActive,
    pendingTerminate !== null,
    snapshotEnabled,
  );

  const fileLocks = useFileLocksState(isModuleActive);
  const { inspectPaths: inspectLockPaths, recheck: recheckFileLocks } =
    fileLocks;
  const { getIcon, requestIcons } = useProcessIcons(isModuleActive);

  useEffect(() => {
    if (
      !isModuleActive ||
      !pendingLockRequest ||
      handledLockNonceRef.current === pendingLockRequest.nonce
    ) {
      return;
    }
    handledLockNonceRef.current = pendingLockRequest.nonce;
    void inspectLockPaths(pendingLockRequest.paths);
  }, [isModuleActive, pendingLockRequest, inspectLockPaths]);

  const clearLockRecheckTimer = useCallback(() => {
    if (lockRecheckTimerRef.current !== null) {
      window.clearTimeout(lockRecheckTimerRef.current);
      lockRecheckTimerRef.current = null;
    }
  }, []);

  useEffect(() => {
    if (!isModuleActive || effectiveTab !== "locks") {
      clearLockRecheckTimer();
    }
    return () => {
      clearLockRecheckTimer();
    };
  }, [isModuleActive, effectiveTab, clearLockRecheckTimer]);

  useEffect(() => {
    if (!normalizedInitialQuery) {
      lastConsumedKeyRef.current = null;
      return;
    }
    if (!isModuleActive) {
      return;
    }
    const consumeKey = `${normalizedInitialQuery}::${initialQueryNonce ?? "none"}`;
    if (lastConsumedKeyRef.current === consumeKey) {
      return;
    }
    lastConsumedKeyRef.current = consumeKey;
    onConsumeInitialQuery?.();
  }, [
    normalizedInitialQuery,
    initialQueryNonce,
    isModuleActive,
    onConsumeInitialQuery,
  ]);

  // One-shot fast 400ms metric prime when landing via a `cpu` or `io` deep-link on a cold baseline.
  useEffect(() => {
    if (
      !isModuleActive ||
      pendingPrimeRequest === null ||
      primedNonceRef.current === pendingPrimeRequest.nonce ||
      !snapshot ||
      snapshot.processes.length === 0 ||
      pauseMode === "manual" ||
      pendingTerminate !== null
    ) {
      return;
    }

    const needsPrime =
      pendingPrimeRequest.metric === "cpu"
        ? snapshot.processes.every((proc) => proc.cpuTenths === 0)
        : !snapshot.ioReady;
    if (!needsPrime) {
      primedNonceRef.current = pendingPrimeRequest.nonce;
      return;
    }

    const nonceToPrime = pendingPrimeRequest.nonce;
    const timerId = window.setTimeout(() => {
      primedNonceRef.current = nonceToPrime;
      void refresh();
    }, 400);

    return () => {
      window.clearTimeout(timerId);
    };
  }, [
    isModuleActive,
    pendingPrimeRequest,
    snapshot,
    pauseMode,
    pendingTerminate,
    refresh,
  ]);

  const handleTargetExited = useCallback(
    (processName: string, pid: number) => {
      emitNotice(`${processName} (PID ${pid}) has already exited.`);
    },
    [emitNotice],
  );

  const moduleUi = resolveModuleUiState(status, { hasData: true });
  const moduleAction = resolveModuleStateAction(status, moduleUi, {
    enableLabel: "Enable Processes",
    onEnable,
  });

  const tabDegradedReason = pollError
    ? `Live refresh failed: ${pollError.message}`
    : undefined;
  const tabUiState: UiState =
    loading && !snapshot
      ? "loading"
      : loadError && !snapshot
        ? "error"
        : tabDegradedReason && status.health.state !== "degraded"
          ? "degraded"
          : "ready";

  const handleTabChange = useCallback(
    (nextTab: ProcessesTab) => {
      setInteractionPaused(false);
      if (nextTab !== "processes") {
        setExternalSort(null);
        setSpotlightRequest(null);
        setPendingPrimeRequest(null);
      }
      if (nextTab !== "locks") {
        clearLockRecheckTimer();
      }
      if (onTabChange) {
        onTabChange(nextTab);
      } else {
        setLocalTab(nextTab);
      }
    },
    [onTabChange, setInteractionPaused, clearLockRecheckTimer],
  );

  const handleChangePriority = useCallback(
    (
      pid: number,
      name: string,
      creationTime: string | null,
      priority: ProcessPriority,
    ) => {
      void setProcessPriority(pid, name, creationTime, priority);
    },
    [setProcessPriority],
  );

  const handleToggleTame = useCallback(
    (
      pid: number,
      name: string,
      creationTime: string | null,
      tamed: boolean,
      includeChildren: boolean,
    ) => {
      void setProcessTamed(pid, name, creationTime, tamed, includeChildren, true);
    },
    [setProcessTamed],
  );

  const handleRevealFolder = useCallback(
    (pid: number) => {
      void revealProcessFolder(pid);
    },
    [revealProcessFolder],
  );

  const handleFocusProcess = useCallback(
    (pid: number, processName: string) => {
      const nextNonce = navRequestSeq + 1;
      setNavRequestSeq(nextNonce);
      setQuery("");
      setExternalSort(null);
      setPendingPrimeRequest(null);
      if (snapshot !== null) {
        setSpotlightRequest({
          pid,
          processName,
          metric: "memory",
          nonce: nextNonce,
          minSnapshotVersion: snapshotVersion + 1,
        });
        void refresh();
      } else {
        setSpotlightRequest({
          pid,
          processName,
          metric: "memory",
          nonce: nextNonce,
        });
      }
      focusTabSwitcherRef.current = true;
      handleTabChange("processes");
    },
    [navRequestSeq, snapshot, snapshotVersion, refresh, handleTabChange],
  );

  // The jump unmounts the button that had focus, so keyboard focus moves to the
  // selected tab. Focusing the table instead would pause live updates.
  useEffect(() => {
    if (!focusTabSwitcherRef.current) return;
    focusTabSwitcherRef.current = false;
    tabSwitcherRef.current
      ?.querySelector<HTMLButtonElement>('[aria-pressed="true"]')
      ?.focus({ preventScroll: true });
  }, [effectiveTab]);

  const handleToggleLockHolderTame = useCallback(
    (holder: FileLockHolder) => {
      const nextTamed = !holder.tamed;
      void setProcessTamed(
        holder.pid,
        holder.processName,
        holder.creationTime,
        nextTamed,
        false,
        false,
      ).then((res) => {
        if (res) {
          fileLocks.updateHolderTamed(
            holder.pid,
            holder.creationTime,
            nextTamed,
          );
        }
      });
    },
    [setProcessTamed, fileLocks],
  );

  const handleRequestTerminate = useCallback(
    (target: TerminateTarget) => {
      clearActionError();
      setPendingTerminate(target);
      setWaitingForExit(false);
      // File Locks does not refresh the process list, so a count could be outdated there.
      setPendingChildCount(
        snapshot && effectiveTab !== "locks"
          ? countDescendants(snapshot.processes, target.pid)
          : null,
      );
    },
    [clearActionError, snapshot, effectiveTab],
  );

  const handleCancelTerminate = useCallback(() => {
    clearActionError();
    setPendingTerminate(null);
  }, [clearActionError]);

  const scheduleLockRecheck = useCallback(() => {
    clearLockRecheckTimer();
    lockRecheckTimerRef.current = window.setTimeout(() => {
      lockRecheckTimerRef.current = null;
      void recheckFileLocks();
    }, 250);
  }, [clearLockRecheckTimer, recheckFileLocks]);

  const handleConfirmTerminate = useCallback(
    async (target: TerminateTarget) => {
      const onLocksTab = effectiveTab === "locks";
      const ok = await terminateProcess(
        target.pid,
        target.name,
        target.creationTime,
        !onLocksTab,
      );
      if (ok) {
        setPendingTerminate(null);
        if (onLocksTab) scheduleLockRecheck();
      }
    },
    [effectiveTab, terminateProcess, scheduleLockRecheck],
  );

  const handleConfirmClose = useCallback(
    async (target: TerminateTarget) => {
      const asked = await closeProcess(
        target.pid,
        target.name,
        target.creationTime,
      );
      if (asked) setWaitingForExit(true);
    },
    [closeProcess],
  );

  useProcessExit(
    isModuleActive && waitingForExit ? pendingTerminate : null,
    () => {
      if (!pendingTerminate) return;
      emitNotice(`Closed ${pendingTerminate.name} (PID ${pendingTerminate.pid}).`);
      clearActionError();
      setPendingTerminate(null);
      if (effectiveTab === "locks") scheduleLockRecheck();
      else void refresh();
    },
  );

  const totalCpuTenths = useMemo(() => {
    if (!snapshot) return 0;
    return Math.min(
      1000,
      snapshot.processes.reduce((sum, p) => sum + p.cpuTenths, 0),
    );
  }, [snapshot]);

  const tamedCount = useMemo(() => {
    if (!snapshot) return 0;
    return snapshot.processes.reduce((count, p) => count + (p.tamed ? 1 : 0), 0);
  }, [snapshot]);

  return (
    <div className="space-y-5">
      <ModuleHeader
        title="Processes"
        description="Find what uses a port, a file, or your CPU, and stop it safely."
        status={status}
      />

      <ErrorBanner
        error={pendingTerminate ? null : actionError}
        onDismiss={clearActionError}
        dismissLabel="Dismiss process error"
      />

      <ModuleStateView
        state={moduleUi.state}
        title="Processes Module"
        disabled={moduleUi.isDisabled}
        loadingLabel="Scanning active processes and TCP/UDP ports..."
        emptyTitle="Processes module is disabled"
        emptyDescription="No process or port scanning is active. Enable Processes when you need live inspection."
        degradedReason={moduleUi.degradedReason}
        error={moduleUi.error}
        actionLabel={moduleAction.actionLabel}
        onAction={moduleAction.onAction}
      >
        <div className="space-y-4">
          {/* Tab Switcher + Live Process Controls (hidden on File Locks) */}
          <div className="flex flex-wrap items-center justify-between gap-3">
            <div ref={tabSwitcherRef} className="flex max-w-full">
              <SegmentedControl
                options={TAB_OPTIONS}
                value={effectiveTab}
                ariaLabel="Processes view mode"
                onChange={handleTabChange}
              />
            </div>

            {effectiveTab !== "locks" && snapshot ? (
              <div className="flex w-full flex-wrap items-center justify-between gap-2 @3xl:w-auto @3xl:flex-1 @3xl:justify-end">
                <div className="relative min-w-[180px] flex-1 @3xl:max-w-xs">
                  <Search
                    aria-hidden="true"
                    className="pointer-events-none absolute top-1/2 left-2.5 h-3.5 w-3.5 -translate-y-1/2 text-[var(--ink-muted)]"
                  />
                  <input
                    type="search"
                    aria-label="Filter processes and ports"
                    value={query}
                    onChange={(event) => setQuery(event.target.value)}
                    placeholder={
                      effectiveTab === "ports"
                        ? "Filter by port, process, or command..."
                        : "Filter by name, PID, or command..."
                    }
                    className="w-full rounded-lg border border-[var(--border-default)] bg-[var(--surface-raised)] py-1.5 pr-3 pl-8 text-[0.8125rem] text-[var(--ink-primary)] placeholder:text-[var(--ink-muted)] focus:border-[var(--accent)]"
                  />
                </div>

                <select
                  aria-label="Live update speed"
                  title="Update cadence (hold Ctrl to freeze temporarily, or pauses automatically while editing)"
                  value={refreshSpeedMs}
                  onChange={(event) =>
                    setRefreshSpeedMs(
                      Number(event.target.value) as RefreshSpeedMs,
                    )
                  }
                  className="rounded-lg border border-[var(--border-default)] bg-[var(--surface-raised)] px-2.5 py-1.5 text-[0.8125rem] font-medium text-[var(--ink-primary)] focus:border-[var(--accent)]"
                >
                  {REFRESH_SPEED_OPTIONS.map((opt) => (
                    <option key={opt.value} value={opt.value}>
                      {opt.label}
                    </option>
                  ))}
                </select>

                <button
                  type="button"
                  disabled={refreshing}
                  onClick={() => void refresh()}
                  className="caliber-pressable inline-flex cursor-pointer items-center gap-1.5 rounded-lg bg-[var(--fill)] px-3 py-1.5 text-[0.8125rem] font-medium text-[var(--ink-primary)] hover:bg-[var(--fill-hover)] disabled:opacity-50"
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
            ) : null}
          </div>

          {effectiveTab !== "locks" && snapshot ? (
            /* Summary Strip (fixed min-h-6 status slot prevents layout shift on state changes) */
            <div className="flex min-h-6 flex-wrap items-center justify-between gap-2 text-[0.8125rem] text-[var(--ink-muted)] tabular-nums">
              <div className="flex flex-wrap items-center gap-4">
                <span>
                  <strong className="font-semibold tabular-nums text-[var(--ink-primary)]">
                    {snapshot.ports.length}
                  </strong>{" "}
                  listening ports
                </span>
                <span>
                  <strong className="font-semibold tabular-nums text-[var(--ink-primary)]">
                    {snapshot.processes.length}
                  </strong>{" "}
                  processes
                </span>
                <span>
                  <strong className="font-semibold tabular-nums text-[var(--ink-primary)]">
                    {formatCpuTenths(totalCpuTenths)}
                  </strong>{" "}
                  CPU
                </span>
                {snapshot.accessLimitedCount > 0 ? (
                  <span title="System or elevated processes are read-only under Standard User privileges">
                    <strong className="font-semibold tabular-nums text-[var(--ink-primary)]">
                      {snapshot.accessLimitedCount}
                    </strong>{" "}
                    read-only
                  </span>
                ) : null}
                {tamedCount > 0 ? (
                  <span className="inline-flex items-center gap-1 rounded-full forced-colors:border bg-[var(--signal-ok-soft)] px-2 py-0.5 text-xs font-medium text-[var(--signal-ok)]">
                    <Leaf aria-hidden="true" className="h-2.5 w-2.5" />
                    {tamedCount} tamed
                  </span>
                ) : null}
              </div>

              {pauseMode === "ctrl" || pauseMode === "editing" ? (
                <span
                  aria-live="polite"
                  className="inline-flex h-6 shrink-0 items-center gap-1.5 whitespace-nowrap rounded-full bg-[var(--fill)] px-2.5 text-xs font-medium text-[var(--ink-primary)]"
                >
                  <Pause
                    aria-hidden="true"
                    className="h-2.5 w-2.5 text-[var(--signal-warn)]"
                  />
                  {pauseReason}
                </span>
              ) : (
                <button
                  type="button"
                  onClick={toggleLivePause}
                  aria-label={
                    pauseMode === "manual"
                      ? "Resume live updates"
                      : "Pause live updates"
                  }
                  title={
                    pauseMode === "manual"
                      ? "Resume live updates"
                      : "Pause live updates (hold Ctrl to freeze temporarily)"
                  }
                  className={
                    pauseMode === "manual"
                      ? "caliber-pressable inline-flex h-6 shrink-0 cursor-pointer items-center gap-1.5 whitespace-nowrap rounded-full bg-[var(--fill)] px-2.5 text-xs font-medium text-[var(--ink-primary)] hover:bg-[var(--fill-hover)]"
                      : "caliber-pressable inline-flex h-6 shrink-0 cursor-pointer items-center gap-1.5 whitespace-nowrap rounded-full bg-[var(--fill)] px-2.5 text-xs font-medium text-[var(--ink-secondary)] hover:bg-[var(--fill-hover)] hover:text-[var(--ink-primary)]"
                  }
                >
                  {pauseMode === "manual" ? (
                    <>
                      <Play
                        aria-hidden="true"
                        className="h-2.5 w-2.5 fill-current"
                      />
                      Paused
                    </>
                  ) : (
                    <>
                      <span
                        aria-hidden="true"
                        className="h-1.5 w-1.5 rounded-full bg-[var(--signal-ok)]"
                      />
                      Live
                    </>
                  )}
                </button>
              )}
            </div>
          ) : null}

          {effectiveTab === "locks" ? (
            <FileLocksTab
              inputText={fileLocks.inputText}
              onInputTextChange={fileLocks.setInputText}
              batchPaths={fileLocks.batchPaths}
              inspectedPaths={fileLocks.inspectedPaths}
              report={fileLocks.report}
              checking={fileLocks.checking}
              picking={fileLocks.picking}
              error={fileLocks.error}
              busyAction={busyAction}
              getIcon={getIcon}
              onRequestIcons={requestIcons}
              onInspectPaths={(paths) => void fileLocks.inspectPaths(paths)}
              onPickPath={(pickFolder) => void fileLocks.pickPath(pickFolder)}
              onRecheck={() => void fileLocks.recheck()}
              onClearBatch={fileLocks.clearBatch}
              onClearError={fileLocks.clearError}
              onFocusProcess={(holder) =>
                handleFocusProcess(holder.pid, holder.processName)
              }
              onToggleTame={handleToggleLockHolderTame}
              onRevealFolder={handleRevealFolder}
              onRequestTerminate={handleRequestTerminate}
            />
          ) : (
            <ModuleStateView
              state={tabUiState}
              title="Processes Module"
              loadingLabel="Scanning active processes and TCP/UDP ports..."
              degradedReason={tabDegradedReason}
              error={loadError}
              actionLabel={tabUiState === "error" ? "Retry" : undefined}
              onAction={tabUiState === "error" ? () => void refresh() : undefined}
            >
              {effectiveTab === "ports" && snapshot ? (
                <PortsTab
                  ports={snapshot.ports}
                  processes={snapshot.processes}
                  query={query}
                  busyAction={busyAction}
                  getIcon={getIcon}
                  onRequestIcons={requestIcons}
                  onFocusProcess={handleFocusProcess}
                  onRevealFolder={handleRevealFolder}
                  onRequestTerminate={handleRequestTerminate}
                  onInteractionPauseChange={setInteractionPaused}
                />
              ) : snapshot ? (
                <ProcessExplorerTab
                  processes={snapshot.processes}
                  snapshotVersion={snapshotVersion}
                  ioReady={snapshot.ioReady}
                  query={query}
                  busyAction={busyAction}
                  getIcon={getIcon}
                  onRequestIcons={requestIcons}
                  onChangePriority={handleChangePriority}
                  onToggleTame={handleToggleTame}
                  onRevealFolder={handleRevealFolder}
                  onRequestTerminate={handleRequestTerminate}
                  onInteractionPauseChange={setInteractionPaused}
                  externalSort={externalSort}
                  spotlightRequest={spotlightRequest}
                  onTargetExited={handleTargetExited}
                />
              ) : null}
            </ModuleStateView>
          )}
        </div>
      </ModuleStateView>

      <TerminateDialog
        target={pendingTerminate}
        childCount={pendingChildCount}
        waitingForExit={waitingForExit}
        iconSrc={pendingTerminate ? getIcon(pendingTerminate.exePath) : null}
        busyAction={
          busyAction?.startsWith("terminate:")
            ? "terminate"
            : busyAction?.startsWith("close:")
              ? "close"
              : null
        }
        error={actionError}
        onDismissError={clearActionError}
        onCancel={handleCancelTerminate}
        onClose={(target) => void handleConfirmClose(target)}
        onTerminate={(target) => void handleConfirmTerminate(target)}
      />

      <ToastNotice
        message={actionNotice}
        noticeKey={noticeKey}
        actionLabel={canUndoNotice ? "Undo" : undefined}
        actionBusy={undoingNotice}
        onAction={
          canUndoNotice
            ? () => {
                void triggerUndoNotice().then(() => {
                  if (effectiveTab === "locks") {
                    void recheckFileLocks();
                  }
                });
              }
            : undefined
        }
        onDismiss={clearActionNotice}
      />
    </div>
  );
}
