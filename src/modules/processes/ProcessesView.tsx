import { useEffect, useState } from "react";
import { Pause, RefreshCw, Search, X } from "lucide-react";
import type { ModuleStatus } from "@/shared/ipc";
import { ModuleStateView, type UiState } from "@/shared/ui/ModuleStateView";
import {
  SegmentedControl,
  type SegmentedOption,
} from "@/shared/ui/SegmentedControl";
import { StatusDot, type HealthTone } from "@/shared/ui/StatusDot";
import { ToastNotice } from "@/shared/ui/ToastNotice";
import { PortsTab } from "./PortsTab";
import { ProcessExplorerTab } from "./ProcessExplorerTab";
import { formatCpuTenths } from "./processTree";
import { TerminateDialog, type TerminateTarget } from "./TerminateDialog";
import {
  useProcessesState,
  type RefreshSpeedMs,
} from "./useProcessesState";

type ProcessesTab = "ports" | "processes";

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
  initialQuery?: string | null;
  initialQueryNonce?: number;
  onConsumeInitialQuery?: () => void;
}

function resolveTone(status: ModuleStatus): { tone: HealthTone; label: string } {
  if (!status.enabled || status.health.state === "disabled") {
    return { tone: "disabled", label: "Disabled" };
  }
  if (status.health.state === "running") {
    return { tone: "running", label: "Running" };
  }
  if (status.health.state === "degraded") {
    return { tone: "degraded", label: "Degraded" };
  }
  return { tone: "error", label: "Error" };
}

export function ProcessesView({
  status,
  onEnable,
  initialQuery,
  initialQueryNonce,
  onConsumeInitialQuery,
}: ProcessesViewProps) {
  const isModuleActive =
    status.enabled &&
    status.health.state !== "disabled" &&
    status.health.state !== "error";

  const [tab, setTab] = useState<ProcessesTab>("ports");
  const [query, setQuery] = useState("");
  const [prevNav, setPrevNav] = useState<{
    query: string | null;
    nonce: number | undefined;
  }>({ query: null, nonce: undefined });
  const [pendingTerminate, setPendingTerminate] =
    useState<TerminateTarget | null>(null);

  const state = useProcessesState(isModuleActive, pendingTerminate !== null);

  const normalizedInitialQuery = initialQuery ?? null;
  if (
    normalizedInitialQuery &&
    (normalizedInitialQuery !== prevNav.query ||
      initialQueryNonce !== prevNav.nonce)
  ) {
    setPrevNav({ query: normalizedInitialQuery, nonce: initialQueryNonce });
    if (normalizedInitialQuery.startsWith("port:")) {
      setTab("ports");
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

  const badge = resolveTone(status);

  const uiState: UiState = (() => {
    if (!status.enabled || status.health.state === "disabled") return "empty";
    if (status.health.state === "error") return "error";
    if (state.loading && !state.snapshot) return "loading";
    if (state.loadError && !state.snapshot) return "error";
    if (status.health.state === "degraded") return "degraded";
    if (state.snapshot && state.snapshot.accessLimitedCount > 0) {
      return "degraded";
    }
    return "ready";
  })();

  const degradedReason =
    status.health.state === "degraded"
      ? status.health.reason
      : state.snapshot && state.snapshot.accessLimitedCount > 0
        ? `${state.snapshot.accessLimitedCount} system or elevated processes are read-only under Standard User privileges.`
        : undefined;

  const moduleError =
    status.health.state === "error"
      ? {
          code: status.health.code,
          category: "internal" as const,
          message: status.health.message,
          detail: null,
          recoverable: true,
        }
      : state.loadError;

  const handleConfirmTerminate = async (target: TerminateTarget) => {
    const ok = await state.terminateProcess(
      target.pid,
      target.name,
      target.creationTime,
    );
    if (ok) {
      setPendingTerminate(null);
    }
  };

  const totalCpuTenths = state.snapshot
    ? Math.min(
        1000,
        state.snapshot.processes.reduce((sum, p) => sum + p.cpuTenths, 0),
      )
    : 0;

  return (
    <div className="space-y-5">
      <header className="space-y-1.5 border-b border-[var(--border-subtle)] pb-4">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <h1
            tabIndex={-1}
            className="text-[1.125rem] font-semibold tracking-[-0.02em] text-[var(--ink-primary)] outline-none"
          >
            Processes &amp; Ports
          </h1>
          <span className="inline-flex items-center gap-1.5 rounded-full border border-[var(--border-subtle)] bg-[var(--well)] px-2.5 py-0.5 text-[0.6875rem] font-medium text-[var(--ink-secondary)]">
            <StatusDot tone={badge.tone} />
            {badge.label}
          </span>
        </div>
        <p className="max-w-[65ch] text-[0.8125rem] text-[var(--ink-secondary)]">
          Inspect live processes and listening TCP/UDP ports, adjust CPU
          priority, and terminate stuck tasks with protected-process safeguards.
        </p>
      </header>

      {state.actionError ? (
        <div
          role="alert"
          className="flex items-center justify-between gap-3 rounded-xl border border-[color-mix(in_oklab,var(--signal-danger)_32%,transparent)] bg-[var(--signal-danger-soft)] px-4 py-2.5 text-xs text-[var(--signal-danger)]"
        >
          <span className="min-w-0">
            {state.actionError.message}{" "}
            <code className="font-mono">({state.actionError.code})</code>
          </span>
          <button
            type="button"
            aria-label="Dismiss process error"
            onClick={state.clearActionError}
            className="cursor-pointer rounded p-1 text-[var(--signal-danger)] hover:bg-[var(--surface)]/50"
          >
            <X aria-hidden="true" className="h-3.5 w-3.5" />
          </button>
        </div>
      ) : null}

      <ModuleStateView
        state={uiState}
        title="Processes Module"
        disabled={!status.enabled}
        loadingLabel="Scanning active processes and TCP/UDP ports..."
        emptyTitle="Processes module is disabled"
        emptyDescription="No process or port scanning is active. Enable Processes when you need live inspection."
        degradedReason={degradedReason}
        error={moduleError}
        actionLabel={
          !status.enabled
            ? "Enable Processes"
            : uiState === "error"
              ? "Retry"
              : undefined
        }
        onAction={
          !status.enabled
            ? onEnable
            : uiState === "error"
              ? () => void state.refresh()
              : undefined
        }
      >
        {state.snapshot ? (
          <div className="space-y-4">
            {/* Filter & Live Update Controls */}
            <div className="flex flex-wrap items-center justify-between gap-3">
              <SegmentedControl
                options={TAB_OPTIONS}
                value={tab}
                ariaLabel="Processes view mode"
                onChange={setTab}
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
                    className="w-full rounded-lg border border-[var(--border-default)] bg-[var(--surface-raised)] py-1.5 pr-3 pl-8 text-xs text-[var(--ink-primary)] outline-none placeholder:text-[var(--ink-muted)] focus:border-[var(--accent)]"
                  />
                </div>

                <select
                  aria-label="Live update speed"
                  title="Update cadence (automatically pauses on hover, when holding Ctrl, or when hidden)"
                  value={state.refreshSpeedMs}
                  onChange={(event) =>
                    state.setRefreshSpeedMs(
                      Number(event.target.value) as RefreshSpeedMs,
                    )
                  }
                  className="rounded-lg border border-[var(--border-default)] bg-[var(--surface-raised)] px-2.5 py-1.5 text-xs font-medium text-[var(--ink-primary)] outline-none focus:border-[var(--accent)]"
                >
                  {REFRESH_SPEED_OPTIONS.map((opt) => (
                    <option key={opt.value} value={opt.value}>
                      {opt.label}
                    </option>
                  ))}
                </select>

                <button
                  type="button"
                  disabled={state.refreshing}
                  onClick={() => void state.refresh()}
                  className="caliber-pressable inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-[var(--border-default)] bg-[var(--surface-raised)] px-3 py-1.5 text-xs font-medium text-[var(--ink-primary)] hover:bg-[var(--surface-hover)] disabled:opacity-50"
                >
                  <RefreshCw
                    aria-hidden="true"
                    className={
                      state.refreshing ? "h-3.5 w-3.5 animate-spin" : "h-3.5 w-3.5"
                    }
                  />
                  Refresh
                </button>
              </div>
            </div>

            {/* Summary Strip */}
            <div className="flex flex-wrap items-center justify-between gap-2 text-xs text-[var(--ink-muted)] tabular-nums">
              <div className="flex flex-wrap items-center gap-4">
                <span>
                  <strong className="font-mono text-[var(--ink-primary)]">
                    {state.snapshot.ports.length}
                  </strong>{" "}
                  listening ports
                </span>
                <span>
                  <strong className="font-mono text-[var(--ink-primary)]">
                    {state.snapshot.processes.length}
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

              {state.pauseReason ? (
                <span className="inline-flex items-center gap-1 rounded-full border border-[var(--border-subtle)] bg-[var(--well)] px-2 py-0.5 text-[0.6875rem] text-[var(--ink-secondary)]">
                  <Pause aria-hidden="true" className="h-2.5 w-2.5" />
                  {state.pauseReason}
                </span>
              ) : state.refreshSpeedMs > 0 ? (
                <span className="text-[0.6875rem] text-[var(--ink-muted)]">
                  Hold <kbd className="font-mono">Ctrl</kbd> or hover table to
                  freeze
                </span>
              ) : null}
            </div>

            {tab === "ports" ? (
              <PortsTab
                ports={state.snapshot.ports}
                query={query}
                busyAction={state.busyAction}
                onRevealFolder={(pid) => void state.revealProcessFolder(pid)}
                onRequestTerminate={setPendingTerminate}
                onInteractionPauseChange={state.setInteractionPaused}
              />
            ) : (
              <ProcessExplorerTab
                processes={state.snapshot.processes}
                query={query}
                busyAction={state.busyAction}
                onChangePriority={(pid, name, creationTime, prio) =>
                  void state.setProcessPriority(pid, name, creationTime, prio)
                }
                onRevealFolder={(pid) => void state.revealProcessFolder(pid)}
                onRequestTerminate={setPendingTerminate}
                onInteractionPauseChange={state.setInteractionPaused}
              />
            )}
          </div>
        ) : null}
      </ModuleStateView>

      <TerminateDialog
        target={pendingTerminate}
        busy={state.busyAction?.startsWith("terminate:") ?? false}
        onCancel={() => setPendingTerminate(null)}
        onConfirm={(target) => void handleConfirmTerminate(target)}
      />

      <ToastNotice
        message={state.actionNotice}
        onDismiss={state.clearActionNotice}
      />
    </div>
  );
}
