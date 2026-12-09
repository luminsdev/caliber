import { useCallback, useEffect, useMemo, useState } from "react";
import { Pause, Play, RefreshCw, Search } from "lucide-react";
import type { ModuleStatus, ProcessPriority } from "@/shared/ipc";
import { ErrorBanner } from "@/shared/ui/ErrorBanner";
import { ModuleHeader } from "@/shared/ui/ModuleHeader";
import { ModuleStateView } from "@/shared/ui/ModuleStateView";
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
import { PortsTab } from "./PortsTab";
import { ProcessExplorerTab } from "./ProcessExplorerTab";
import { formatCpuTenths } from "./processTree";
import { TerminateDialog, type TerminateTarget } from "./TerminateDialog";
import { useProcessIcons } from "./useProcessIcons";
import {
  useProcessesState,
  type RefreshSpeedMs,
} from "./useProcessesState";

export type ProcessesTab = "ports" | "processes";

const TAB_OPTIONS: readonly SegmentedOption<ProcessesTab>[] = [
  { value: "ports", label: "Port Finder" },
  { value: "processes", label: "Processes" },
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
  const [prevNav, setPrevNav] = useState<{
    query: string | null;
    nonce: number | undefined;
  }>({ query: null, nonce: undefined });
  const [pendingTerminate, setPendingTerminate] =
    useState<TerminateTarget | null>(null);

  const {
    snapshot,
    loading,
    refreshing,
    loadError,
    pollError,
    actionError,
    actionNotice,
    noticeKey,
    busyAction,
    refreshSpeedMs,
    setRefreshSpeedMs,
    toggleLivePause,
    pauseMode,
    pauseReason,
    setInteractionPaused,
    refresh,
    terminateProcess,
    setProcessPriority,
    revealProcessFolder,
    clearActionError,
    clearActionNotice,
  } = useProcessesState(isModuleActive, pendingTerminate !== null);

  const { getIcon, requestIcons } = useProcessIcons(isModuleActive);

  const normalizedInitialQuery = initialQuery ?? null;
  if (
    normalizedInitialQuery &&
    (normalizedInitialQuery !== prevNav.query ||
      initialQueryNonce !== prevNav.nonce)
  ) {
    setPrevNav({ query: normalizedInitialQuery, nonce: initialQueryNonce });
    if (normalizedInitialQuery.startsWith("port:")) {
      if (!isControlledTab) {
        setLocalTab("ports");
      }
      setQuery(normalizedInitialQuery.slice("port:".length));
    } else {
      setQuery(normalizedInitialQuery);
    }
  } else if (!normalizedInitialQuery && prevNav.query !== null) {
    setPrevNav({ query: null, nonce: initialQueryNonce });
  }

  useEffect(() => {
    if (normalizedInitialQuery) {
      onConsumeInitialQuery?.();
    }
  }, [normalizedInitialQuery, initialQueryNonce, onConsumeInitialQuery]);

  const degradedReason = useMemo(() => {
    const parts: string[] = [];
    if (pollError) {
      parts.push(`Live refresh failed: ${pollError.message}`);
    }
    if (snapshot && snapshot.accessLimitedCount > 0) {
      parts.push(
        `${snapshot.accessLimitedCount} system or elevated processes are read-only under Standard User privileges.`,
      );
    }
    return parts.length > 0 ? parts.join(" ") : undefined;
  }, [pollError, snapshot]);

  const resolvedUi = resolveModuleUiState(status, {
    loading,
    hasData: snapshot !== null,
    loadError,
    degradedReason,
  });

  const stateAction = resolveModuleStateAction(status, resolvedUi, {
    enableLabel: "Enable Processes",
    onEnable,
    onRetry: () => void refresh(),
  });

  const handleTabChange = useCallback(
    (nextTab: ProcessesTab) => {
      setInteractionPaused(false);
      if (onTabChange) {
        onTabChange(nextTab);
      } else {
        setLocalTab(nextTab);
      }
    },
    [onTabChange, setInteractionPaused],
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

  const handleRevealFolder = useCallback(
    (pid: number) => {
      void revealProcessFolder(pid);
    },
    [revealProcessFolder],
  );

  const handleCancelTerminate = useCallback(() => {
    setPendingTerminate(null);
  }, []);

  const handleConfirmTerminate = useCallback(
    async (target: TerminateTarget) => {
      const ok = await terminateProcess(
        target.pid,
        target.name,
        target.creationTime,
      );
      if (ok) {
        setPendingTerminate(null);
      }
    },
    [terminateProcess],
  );

  const totalCpuTenths = useMemo(() => {
    if (!snapshot) return 0;
    return Math.min(
      1000,
      snapshot.processes.reduce((sum, p) => sum + p.cpuTenths, 0),
    );
  }, [snapshot]);

  return (
    <div className="space-y-5">
      <ModuleHeader
        title="Processes & Ports"
        description="Inspect live processes and listening TCP/UDP ports, adjust CPU priority, and terminate stuck tasks with protected-process safeguards."
        status={status}
      />

      <ErrorBanner
        error={actionError}
        onDismiss={clearActionError}
        dismissLabel="Dismiss process error"
      />

      <ModuleStateView
        state={resolvedUi.state}
        title="Processes Module"
        disabled={resolvedUi.isDisabled}
        loadingLabel="Scanning active processes and TCP/UDP ports..."
        emptyTitle="Processes module is disabled"
        emptyDescription="No process or port scanning is active. Enable Processes when you need live inspection."
        degradedReason={resolvedUi.degradedReason}
        error={resolvedUi.error}
        actionLabel={stateAction.actionLabel}
        onAction={stateAction.onAction}
      >
        {snapshot ? (
          <div className="space-y-4">
            {/* Filter & Live Update Controls */}
            <div className="flex flex-wrap items-center justify-between gap-3">
              <SegmentedControl
                options={TAB_OPTIONS}
                value={tab}
                ariaLabel="Processes view mode"
                onChange={handleTabChange}
              />

              <div className="flex flex-1 flex-wrap items-center justify-end gap-2">
                <div className="relative min-w-[190px] max-w-xs flex-1">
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
                      tab === "ports"
                        ? "Filter by port, protocol, or process..."
                        : "Filter by name, PID, or command..."
                    }
                    className="w-full rounded-lg border border-[var(--border-default)] bg-[var(--surface-raised)] py-1.5 pr-3 pl-8 text-[0.8125rem] text-[var(--ink-primary)] outline-none placeholder:text-[var(--ink-muted)] focus:border-[var(--accent)]"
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
                  className="rounded-lg border border-[var(--border-default)] bg-[var(--surface-raised)] px-2.5 py-1.5 text-[0.8125rem] font-medium text-[var(--ink-primary)] outline-none focus:border-[var(--accent)]"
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
            </div>

            {/* Summary Strip (fixed min-h-6 status slot prevents layout shift on state changes) */}
            <div className="flex min-h-6 flex-wrap items-center justify-between gap-2 text-[0.8125rem] text-[var(--ink-muted)] tabular-nums">
              <div className="flex flex-wrap items-center gap-4">
                <span>
                  <strong className="font-mono text-[var(--ink-primary)]">
                    {snapshot.ports.length}
                  </strong>{" "}
                  listening ports
                </span>
                <span>
                  <strong className="font-mono text-[var(--ink-primary)]">
                    {snapshot.processes.length}
                  </strong>{" "}
                  processes
                </span>
                <span>
                  <strong className="font-mono text-[var(--ink-primary)]">
                    {formatCpuTenths(totalCpuTenths)}
                  </strong>{" "}
                  CPU
                </span>
              </div>

              {pauseMode === "ctrl" || pauseMode === "editing" ? (
                <span
                  aria-live="polite"
                  className="inline-flex h-6 shrink-0 items-center gap-1.5 whitespace-nowrap rounded-full border border-[var(--border-default)] bg-[var(--well)] px-2.5 text-xs font-medium text-[var(--ink-primary)]"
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
                      ? "caliber-pressable inline-flex h-6 shrink-0 cursor-pointer items-center gap-1.5 whitespace-nowrap rounded-full border border-[var(--border-default)] bg-[var(--well)] px-2.5 text-xs font-medium text-[var(--ink-primary)] hover:bg-[var(--surface-hover)]"
                      : "caliber-pressable inline-flex h-6 shrink-0 cursor-pointer items-center gap-1.5 whitespace-nowrap rounded-full border border-[var(--border-subtle)] bg-[var(--surface-raised)] px-2.5 text-xs font-medium text-[var(--ink-secondary)] hover:border-[var(--border-default)] hover:bg-[var(--surface-hover)] hover:text-[var(--ink-primary)]"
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

            {tab === "ports" ? (
              <PortsTab
                ports={snapshot.ports}
                query={query}
                busyAction={busyAction}
                getIcon={getIcon}
                onRequestIcons={requestIcons}
                onRevealFolder={handleRevealFolder}
                onRequestTerminate={setPendingTerminate}
                onInteractionPauseChange={setInteractionPaused}
              />
            ) : (
              <ProcessExplorerTab
                processes={snapshot.processes}
                query={query}
                busyAction={busyAction}
                getIcon={getIcon}
                onRequestIcons={requestIcons}
                onChangePriority={handleChangePriority}
                onRevealFolder={handleRevealFolder}
                onRequestTerminate={setPendingTerminate}
                onInteractionPauseChange={setInteractionPaused}
              />
            )}
          </div>
        ) : null}
      </ModuleStateView>

      <TerminateDialog
        target={pendingTerminate}
        iconSrc={pendingTerminate ? getIcon(pendingTerminate.exePath) : null}
        busy={busyAction?.startsWith("terminate:") ?? false}
        onCancel={handleCancelTerminate}
        onConfirm={(target) => void handleConfirmTerminate(target)}
      />

      <ToastNotice
        message={actionNotice}
        noticeKey={noticeKey}
        onDismiss={clearActionNotice}
      />
    </div>
  );
}
