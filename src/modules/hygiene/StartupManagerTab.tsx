import { useMemo, useState } from "react";
import {
  AlertTriangle,
  ArrowUpRight,
  ChevronDown,
  ExternalLink,
  Lock,
  RefreshCw,
  Search,
  Shield,
} from "lucide-react";
import { formatBytes } from "@/shared/format";
import type {
  AppError,
  StartupBootTaxSnapshot,
  StartupEntry,
  StartupEntryFootprint,
  StartupSnapshot,
} from "@/shared/ipc";
import { Switch } from "@/shared/ui/Switch";
import {
  computeEnabledBootTaxSummary,
  formatCpuPercentNullSafe,
  formatStartupSourceLabel,
} from "./bootTax";

export interface StartupManagerTabProps {
  snapshot: StartupSnapshot | null;
  bootTax: StartupBootTaxSnapshot | null;
  loadingBootTax?: boolean;
  bootTaxError?: AppError | null;
  busyEntryId: string | null;
  refreshing?: boolean;
  onRefresh: () => void;
  onToggleEntry: (entryId: string, enabled: boolean) => void;
  onInspectProcess?: (pid: number, processName: string) => void;
  onOpenWindowsSettings: () => void;
}

function formatFootprintMetrics(
  footprint: StartupEntryFootprint,
  cpuReady: boolean,
): string {
  const bytes =
    footprint.memoryBytes !== null && Number.isFinite(footprint.memoryBytes)
      ? Math.max(0, footprint.memoryBytes)
      : 0;

  if (footprint.accessLimited && bytes <= 0) {
    return "Metrics restricted";
  }

  const memLabel = footprint.accessLimited
    ? `${formatBytes(bytes)}+`
    : formatBytes(bytes);

  if (cpuReady) {
    return `${memLabel} · ${formatCpuPercentNullSafe(footprint.cpuUsagePercent)} CPU`;
  }
  return memLabel;
}

function formatContributorMetric(footprint: StartupEntryFootprint): string {
  const bytes =
    footprint.memoryBytes !== null && Number.isFinite(footprint.memoryBytes)
      ? Math.max(0, footprint.memoryBytes)
      : 0;

  if (footprint.accessLimited && bytes <= 0) {
    return "Restricted";
  }

  return footprint.accessLimited ? `${formatBytes(bytes)}+` : formatBytes(bytes);
}

function renderStatusChips(
  entry: StartupEntry,
  footprint: StartupEntryFootprint | undefined,
  cpuReady: boolean,
  onInspectProcess?: (pid: number, processName: string) => void,
) {
  const inspectButton =
    footprint && onInspectProcess ? (
      <button
        type="button"
        aria-label={`Inspect ${entry.name} in Processes`}
        onClick={() =>
          onInspectProcess(footprint.primaryPid, footprint.primaryProcessName)
        }
        className="caliber-pressable inline-flex shrink-0 cursor-pointer items-center gap-1 rounded-md border border-[var(--border-subtle)] bg-[var(--well)] px-2 py-0.5 text-xs font-medium text-[var(--ink-secondary)] transition-colors hover:border-[var(--border-default)] hover:bg-[var(--surface-hover)] hover:text-[var(--ink-primary)]"
      >
        Inspect
        <ArrowUpRight aria-hidden="true" className="h-3 w-3" />
      </button>
    ) : null;

  if (entry.enabled && footprint) {
    const metrics = formatFootprintMetrics(footprint, cpuReady);
    return (
      <>
        <span
          className="inline-flex shrink-0 items-center gap-1.5 rounded-full border border-[color-mix(in_oklab,var(--signal-ok)_32%,transparent)] bg-[var(--signal-ok-soft)] px-2 py-0.5 text-xs font-medium text-[var(--signal-ok)] tabular-nums"
          title={
            footprint.accessLimited
              ? "Elevated or protected processes cannot report full metrics in Standard User mode"
              : `${footprint.processCount} running ${footprint.processCount === 1 ? "process" : "processes"}`
          }
        >
          <span
            aria-hidden="true"
            className="h-1.5 w-1.5 rounded-full bg-[var(--signal-ok)]"
          />
          Running · {metrics}
        </span>
        {inspectButton}
      </>
    );
  }

  if (!entry.enabled && footprint) {
    const metrics = formatFootprintMetrics(footprint, cpuReady);
    return (
      <>
        <span className="inline-flex shrink-0 items-center rounded-full border border-[var(--border-subtle)] bg-[var(--well)] px-2 py-0.5 text-xs font-medium text-[var(--ink-secondary)]">
          Disabled for next sign-in
        </span>
        <span
          className="inline-flex shrink-0 items-center gap-1 rounded-full border border-[var(--border-subtle)] bg-[var(--well)] px-2 py-0.5 text-xs text-[var(--ink-muted)] tabular-nums"
          title={
            footprint.accessLimited
              ? "Currently running with restricted metrics under Standard User mode"
              : "Disabled for future sign-ins, still running from the current session"
          }
        >
          Running now · {metrics}
        </span>
        {inspectButton}
      </>
    );
  }

  if (!entry.enabled) {
    return (
      <span className="inline-flex shrink-0 items-center rounded-full border border-[var(--border-subtle)] bg-[var(--well)] px-2 py-0.5 text-xs font-medium text-[var(--ink-muted)]">
        Disabled
      </span>
    );
  }

  return null;
}

function renderReadOnlyControl(
  entry: StartupEntry,
  onOpenWindowsSettings: () => void,
) {
  if (entry.readOnlyKind === "policy_managed") {
    return (
      <span
        title={
          entry.readOnlyReason ?? "Managed by Windows or organization policy"
        }
        className="inline-flex shrink-0 items-center gap-1 rounded-full border border-[var(--border-subtle)] bg-[var(--well)] px-2.5 py-1 text-xs text-[var(--ink-muted)]"
      >
        <Shield aria-hidden="true" className="h-3 w-3" />
        Managed by policy
      </span>
    );
  }

  if (entry.readOnlyKind === "windows_settings_managed") {
    return (
      <button
        type="button"
        onClick={onOpenWindowsSettings}
        title={
          entry.readOnlyReason ?? "Manage this app in Windows Startup Settings"
        }
        className="caliber-pressable inline-flex shrink-0 cursor-pointer items-center gap-1.5 rounded-lg border border-[var(--border-default)] bg-[var(--surface)] px-2.5 py-1 text-xs font-medium text-[var(--ink-primary)] transition-colors hover:bg-[var(--surface-hover)]"
      >
        Windows Settings
        <ExternalLink aria-hidden="true" className="h-3 w-3" />
      </button>
    );
  }

  return (
    <span
      title={
        entry.readOnlyReason ??
        "System-wide startup entry requires administrator privileges"
      }
      className="inline-flex shrink-0 items-center gap-1 rounded-full border border-[var(--border-subtle)] bg-[var(--well)] px-2.5 py-1 text-xs text-[var(--ink-muted)]"
    >
      <Lock aria-hidden="true" className="h-3 w-3" />
      Admin required
    </span>
  );
}

type StartupSortOption = "name" | "memory" | "status" | "source";

const startupCollator = new Intl.Collator(undefined, {
  numeric: true,
  sensitivity: "base",
});

function entryStatusRank(
  entry: StartupEntry,
  footprintByEntryId: ReadonlyMap<string, StartupEntryFootprint>,
): number {
  const isRunning = footprintByEntryId.has(entry.id);
  if (entry.enabled && isRunning) return 0;
  if (entry.enabled) return 1;
  if (isRunning) return 2;
  return 3;
}

function sortStartupEntries(
  list: readonly StartupEntry[],
  sortBy: StartupSortOption,
  footprintByEntryId: ReadonlyMap<string, StartupEntryFootprint>,
): StartupEntry[] {
  return [...list].sort((a, b) => {
    if (sortBy === "memory") {
      const aMem = footprintByEntryId.get(a.id)?.memoryBytes ?? -1;
      const bMem = footprintByEntryId.get(b.id)?.memoryBytes ?? -1;
      if (aMem !== bMem) {
        return bMem - aMem;
      }
    } else if (sortBy === "status") {
      const aRank = entryStatusRank(a, footprintByEntryId);
      const bRank = entryStatusRank(b, footprintByEntryId);
      if (aRank !== bRank) {
        return aRank - bRank;
      }
    } else if (sortBy === "source") {
      const srcCmp = startupCollator.compare(
        formatStartupSourceLabel(a.source),
        formatStartupSourceLabel(b.source),
      );
      if (srcCmp !== 0) {
        return srcCmp;
      }
    }
    return startupCollator.compare(a.name, b.name);
  });
}

export function StartupManagerTab({
  snapshot,
  bootTax,
  loadingBootTax = false,
  bootTaxError = null,
  busyEntryId,
  refreshing = false,
  onRefresh,
  onToggleEntry,
  onInspectProcess,
  onOpenWindowsSettings,
}: StartupManagerTabProps) {
  const [showBreakdown, setShowBreakdown] = useState(false);
  const [runningOnly, setRunningOnly] = useState(false);
  const [searchQuery, setSearchQuery] = useState("");
  const [sortBy, setSortBy] = useState<StartupSortOption>("name");

  const entries = useMemo(() => snapshot?.entries ?? [], [snapshot?.entries]);
  const warnings = snapshot?.warnings ?? [];
  const editable = useMemo(
    () => entries.filter((e) => e.canModify),
    [entries],
  );
  const systemOnly = useMemo(
    () => entries.filter((e) => !e.canModify),
    [entries],
  );

  const footprintByEntryId = useMemo(() => {
    const map = new Map<string, StartupEntryFootprint>();
    if (bootTax) {
      for (const fp of bootTax.footprints) {
        map.set(fp.entryId, fp);
      }
    }
    return map;
  }, [bootTax]);

  const summary = computeEnabledBootTaxSummary(entries, bootTax);
  const cpuReady = bootTax?.cpuReady ?? false;
  const allRestrictedWithoutMetrics =
    summary.activeEnabledCount > 0 &&
    summary.restrictedEnabledCount === summary.activeEnabledCount &&
    summary.totalMemoryBytes <= 0;
  const breakdownOpen = showBreakdown && summary.activeEnabledCount > 0;
  const normalizedSearch = searchQuery.trim().toLowerCase();
  const isFiltered = runningOnly || normalizedSearch.length > 0;

  const { visibleEditable, visibleSystemOnly } = useMemo(() => {
    const activeIds = new Set(summary.contributors.map((c) => c.entry.id));
    const matchesFilters = (entry: StartupEntry) => {
      if (runningOnly && !activeIds.has(entry.id)) {
        return false;
      }
      if (!normalizedSearch) {
        return true;
      }
      const sourceLabel = formatStartupSourceLabel(entry.source);
      return (
        entry.name.toLowerCase().includes(normalizedSearch) ||
        entry.command.toLowerCase().includes(normalizedSearch) ||
        entry.location.toLowerCase().includes(normalizedSearch) ||
        sourceLabel.toLowerCase().includes(normalizedSearch)
      );
    };
    return {
      visibleEditable: sortStartupEntries(
        editable.filter(matchesFilters),
        sortBy,
        footprintByEntryId,
      ),
      visibleSystemOnly: sortStartupEntries(
        systemOnly.filter(matchesFilters),
        sortBy,
        footprintByEntryId,
      ),
    };
  }, [
    editable,
    systemOnly,
    summary.contributors,
    runningOnly,
    normalizedSearch,
    sortBy,
    footprintByEntryId,
  ]);
  const totalVisibleCount = visibleEditable.length + visibleSystemOnly.length;

  return (
    <div className="space-y-5">
      <div className="rounded-xl border border-[var(--border-subtle)] bg-[var(--surface-raised)] px-4 py-3">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="min-w-0 flex-1 space-y-1.5">
            {loadingBootTax ? (
              <div
                aria-busy="true"
                aria-live="polite"
                className="flex flex-wrap items-center gap-2.5"
              >
                <div className="caliber-skeleton h-4 w-52 rounded" />
                <div className="caliber-skeleton h-4 w-24 rounded" />
              </div>
            ) : bootTaxError ? (
              <p className="text-[0.875rem] font-medium text-[var(--ink-muted)]">
                Live resource footprint unavailable
              </p>
            ) : summary.activeEnabledCount === 0 ? (
              <p className="text-[0.875rem] font-medium text-[var(--ink-secondary)] tabular-nums">
                0 enabled startup apps currently running
              </p>
            ) : (
              <p className="flex flex-wrap items-center gap-x-2 gap-y-1 text-[0.875rem] font-medium text-[var(--ink-primary)] tabular-nums">
                <span>
                  {summary.activeEnabledCount} enabled startup{" "}
                  {summary.activeEnabledCount === 1 ? "app" : "apps"} running
                </span>
                {allRestrictedWithoutMetrics ? (
                  <>
                    <span aria-hidden="true" className="text-[var(--ink-muted)]">
                      ·
                    </span>
                    <span
                      className="text-[0.8125rem] font-normal text-[var(--ink-muted)]"
                      title="Elevated or protected apps cannot report RAM and CPU in Standard User mode"
                    >
                      Metrics restricted
                    </span>
                  </>
                ) : (
                  <>
                    <span aria-hidden="true" className="text-[var(--ink-muted)]">
                      ·
                    </span>
                    <span>{formatBytes(summary.totalMemoryBytes)} RAM</span>
                    <span aria-hidden="true" className="text-[var(--ink-muted)]">
                      ·
                    </span>
                    <span
                      className={
                        summary.cpuReady ? undefined : "text-[var(--ink-muted)]"
                      }
                    >
                      {summary.cpuReady
                        ? `${formatCpuPercentNullSafe(summary.totalCpuPercent)} CPU`
                        : "Measuring CPU..."}
                    </span>
                    {summary.restrictedEnabledCount > 0 ? (
                      <>
                        <span
                          aria-hidden="true"
                          className="text-[var(--ink-muted)]"
                        >
                          ·
                        </span>
                        <span
                          className="text-[0.8125rem] font-normal text-[var(--ink-muted)]"
                          title="Elevated or protected apps cannot report RAM and CPU in Standard User mode"
                        >
                          {summary.restrictedEnabledCount} restricted
                        </span>
                      </>
                    ) : null}
                  </>
                )}
              </p>
            )}
            <div className="flex flex-wrap items-center gap-x-2.5 gap-y-1.5 text-xs text-[var(--ink-muted)] tabular-nums">
              <span>
                {editable.length} user-editable · {systemOnly.length} system or
                managed
                {snapshot && snapshot.readOnlyCount > 0 ? (
                  <>
                    {" "}
                    ·{" "}
                    <span title="System-wide or policy-managed entries require Administrator privileges">
                      {snapshot.readOnlyCount} read-only
                    </span>
                  </>
                ) : null}
              </span>
              {!loadingBootTax &&
              !bootTaxError &&
              (summary.activeEnabledCount > 0 || runningOnly) ? (
                <div className="inline-flex flex-wrap items-center gap-1.5">
                  {summary.activeEnabledCount > 0 ? (
                    <button
                      type="button"
                      aria-expanded={breakdownOpen}
                      aria-controls="boot-tax-breakdown"
                      onClick={() => setShowBreakdown((prev) => !prev)}
                      className="caliber-pressable inline-flex cursor-pointer items-center gap-1 rounded-md border border-[var(--border-subtle)] bg-[var(--well)] px-2 py-0.5 text-xs font-medium text-[var(--ink-secondary)] transition-colors hover:border-[var(--border-default)] hover:bg-[var(--surface-hover)] hover:text-[var(--ink-primary)]"
                    >
                      Breakdown
                      <ChevronDown
                        aria-hidden="true"
                        className={`h-3 w-3 transition-transform duration-150 ${breakdownOpen ? "rotate-180" : ""}`}
                      />
                    </button>
                  ) : null}
                  <button
                    type="button"
                    aria-pressed={runningOnly}
                    onClick={() => setRunningOnly((prev) => !prev)}
                    className={
                      runningOnly
                        ? "caliber-pressable inline-flex cursor-pointer items-center gap-1.5 rounded-md border border-[color-mix(in_oklab,var(--signal-ok)_36%,transparent)] bg-[var(--signal-ok-soft)] px-2 py-0.5 text-xs font-medium text-[var(--signal-ok)] transition-colors"
                        : "caliber-pressable inline-flex cursor-pointer items-center gap-1.5 rounded-md border border-[var(--border-subtle)] bg-[var(--well)] px-2 py-0.5 text-xs font-medium text-[var(--ink-secondary)] transition-colors hover:border-[var(--border-default)] hover:bg-[var(--surface-hover)] hover:text-[var(--ink-primary)]"
                    }
                  >
                    <span
                      aria-hidden="true"
                      className={
                        runningOnly
                          ? "h-1.5 w-1.5 rounded-full bg-[var(--signal-ok)]"
                          : "h-1.5 w-1.5 rounded-full bg-[var(--ink-muted)]/60"
                      }
                    />
                    Running only
                  </button>
                </div>
              ) : null}
            </div>
          </div>

          <div className="flex shrink-0 flex-wrap items-center gap-2">
            <button
              type="button"
              onClick={onOpenWindowsSettings}
              className="caliber-pressable inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-[var(--border-default)] bg-[var(--surface)] px-3 py-1.5 text-[0.8125rem] font-medium text-[var(--ink-primary)] hover:bg-[var(--surface-hover)]"
            >
              Windows Settings
              <ExternalLink aria-hidden="true" className="h-3.5 w-3.5" />
            </button>
            <button
              type="button"
              disabled={refreshing}
              onClick={onRefresh}
              className="caliber-pressable inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-[var(--border-default)] bg-[var(--surface)] px-3 py-1.5 text-[0.8125rem] font-medium text-[var(--ink-primary)] hover:bg-[var(--surface-hover)] disabled:opacity-50"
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

        {breakdownOpen ? (
          <div
            id="boot-tax-breakdown"
            className="mt-3 space-y-2 border-t border-[var(--border-subtle)] pt-3"
          >
            <div className="flex flex-wrap items-center gap-1.5">
              {summary.contributors.map(({ entry, footprint }) => {
                const metricLabel = formatContributorMetric(footprint);
                const fullMetrics = formatFootprintMetrics(footprint, cpuReady);
                if (onInspectProcess) {
                  return (
                    <button
                      key={entry.id}
                      type="button"
                      onClick={() =>
                        onInspectProcess(
                          footprint.primaryPid,
                          footprint.primaryProcessName,
                        )
                      }
                      aria-label={`Inspect ${entry.name} in Processes (${metricLabel})`}
                      title={`${entry.name} · ${fullMetrics} — open in Processes`}
                      className="caliber-pressable inline-flex max-w-full cursor-pointer items-center gap-1.5 rounded-lg border border-[var(--border-subtle)] bg-[var(--well)] px-2.5 py-1 text-xs text-[var(--ink-primary)] transition-colors hover:border-[var(--border-default)] hover:bg-[var(--surface-hover)] tabular-nums"
                    >
                      <span className="max-w-[14rem] truncate font-medium">
                        {entry.name}
                      </span>
                      <span
                        aria-hidden="true"
                        className="shrink-0 text-[var(--ink-muted)]"
                      >
                        ·
                      </span>
                      <span className="shrink-0 text-[var(--ink-secondary)]">
                        {metricLabel}
                      </span>
                      <ArrowUpRight
                        aria-hidden="true"
                        className="h-3 w-3 shrink-0 text-[var(--ink-muted)]"
                      />
                    </button>
                  );
                }
                return (
                  <span
                    key={entry.id}
                    title={`${entry.name} · ${fullMetrics}`}
                    className="inline-flex max-w-full items-center gap-1.5 rounded-lg border border-[var(--border-subtle)] bg-[var(--well)] px-2.5 py-1 text-xs text-[var(--ink-primary)] tabular-nums"
                  >
                    <span className="max-w-[14rem] truncate font-medium">
                      {entry.name}
                    </span>
                    <span
                      aria-hidden="true"
                      className="shrink-0 text-[var(--ink-muted)]"
                    >
                      ·
                    </span>
                    <span className="shrink-0 text-[var(--ink-secondary)]">
                      {metricLabel}
                    </span>
                  </span>
                );
              })}
            </div>
            {summary.hasSharedRoots ? (
              <p className="text-xs text-[var(--ink-muted)]">
                Shared processes are counted once in the total.
              </p>
            ) : null}
          </div>
        ) : null}
      </div>

      {warnings.length > 0 ? (
        <div
          role="status"
          className="flex items-start gap-3 rounded-xl border border-[color-mix(in_oklab,var(--signal-warn)_32%,transparent)] bg-[var(--signal-warn-soft)] px-4 py-3 text-[0.8125rem] text-[var(--ink-secondary)]"
        >
          <AlertTriangle
            aria-hidden="true"
            className="mt-0.5 h-4 w-4 shrink-0 text-[var(--signal-warn)]"
          />
          <ul className="min-w-0 flex-1 space-y-1">
            {warnings.map((warning, index) => (
              <li key={`${index}-${warning}`}>{warning}</li>
            ))}
          </ul>
        </div>
      ) : null}

      {entries.length > 0 ? (
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="relative min-w-[200px] flex-1 @lg:max-w-sm">
            <Search
              aria-hidden="true"
              className="pointer-events-none absolute top-1/2 left-2.5 h-3.5 w-3.5 -translate-y-1/2 text-[var(--ink-muted)]"
            />
            <input
              type="search"
              aria-label="Filter startup apps"
              value={searchQuery}
              onChange={(event) => setSearchQuery(event.target.value)}
              placeholder="Filter by app name, command, or source..."
              className="w-full rounded-lg border border-[var(--border-default)] bg-[var(--surface-raised)] py-1.5 pr-3 pl-8 text-[0.8125rem] text-[var(--ink-primary)] outline-none placeholder:text-[var(--ink-muted)] focus:border-[var(--accent)]"
            />
          </div>

          <div className="flex flex-wrap items-center gap-2">
            {isFiltered ? (
              <span className="text-xs tabular-nums text-[var(--ink-muted)]">
                Showing {totalVisibleCount} of {entries.length}
              </span>
            ) : null}
            <select
              aria-label="Sort startup apps"
              value={sortBy}
              onChange={(event) =>
                setSortBy(event.target.value as StartupSortOption)
              }
              className="rounded-lg border border-[var(--border-default)] bg-[var(--surface-raised)] px-2.5 py-1.5 text-[0.8125rem] font-medium text-[var(--ink-primary)] outline-none focus:border-[var(--accent)]"
            >
              <option value="name">Name (A–Z)</option>
              <option value="memory">RAM usage</option>
              <option value="status">Status</option>
              <option value="source">Source</option>
            </select>
          </div>
        </div>
      ) : null}

      {entries.length === 0 ? (
        <div className="rounded-xl border border-dashed border-[var(--border-default)] bg-[var(--well)]/60 px-6 py-10 text-center">
          <p className="text-[0.875rem] font-medium text-[var(--ink-primary)]">
            No startup apps found
          </p>
          <p className="mt-1 text-[0.8125rem] text-[var(--ink-muted)]">
            No applications are currently registered to launch at Windows
            sign-in.
          </p>
        </div>
      ) : normalizedSearch.length > 0 && totalVisibleCount === 0 ? (
        <div className="rounded-xl border border-dashed border-[var(--border-default)] bg-[var(--well)]/60 px-6 py-8 text-center">
          <p className="text-[0.875rem] font-medium text-[var(--ink-primary)]">
            No matching startup apps
          </p>
          <p className="mt-1 text-[0.8125rem] text-[var(--ink-muted)]">
            No startup entries match your current filter.
          </p>
          <button
            type="button"
            onClick={() => {
              setSearchQuery("");
              setRunningOnly(false);
            }}
            className="caliber-pressable mt-3 inline-flex cursor-pointer items-center rounded-lg border border-[var(--border-default)] bg-[var(--surface)] px-3 py-1.5 text-[0.8125rem] font-medium text-[var(--ink-primary)] hover:bg-[var(--surface-hover)]"
          >
            Clear filters
          </button>
        </div>
      ) : runningOnly && totalVisibleCount === 0 ? (
        <div className="rounded-xl border border-dashed border-[var(--border-default)] bg-[var(--well)]/60 px-6 py-8 text-center">
          <p className="text-[0.875rem] font-medium text-[var(--ink-primary)]">
            No enabled startup apps are currently running
          </p>
          <p className="mt-1 text-[0.8125rem] text-[var(--ink-muted)]">
            All running startup apps have been disabled or stopped.
          </p>
          <button
            type="button"
            onClick={() => setRunningOnly(false)}
            className="caliber-pressable mt-3 inline-flex cursor-pointer items-center rounded-lg border border-[var(--border-default)] bg-[var(--surface)] px-3 py-1.5 text-[0.8125rem] font-medium text-[var(--ink-primary)] hover:bg-[var(--surface-hover)]"
          >
            Show all startup apps
          </button>
        </div>
      ) : (
        <div className="space-y-5">
          {visibleEditable.length > 0 ? (
            <section className="space-y-2">
              <h2 className="text-[0.9375rem] font-semibold text-[var(--ink-primary)]">
                Current User Startup Apps
              </h2>
              <div className="divide-y divide-[var(--border-subtle)] overflow-hidden rounded-xl border border-[var(--border-subtle)] bg-[var(--surface-raised)]">
                {visibleEditable.map((entry) => {
                  const footprint = footprintByEntryId.get(entry.id);
                  return (
                    <div
                      key={entry.id}
                      className="flex items-center justify-between gap-3 px-4 py-3"
                    >
                      <div className="min-w-0 flex-1 space-y-1">
                        <div className="flex min-w-0 flex-wrap items-center gap-2">
                          <span className="truncate text-[0.875rem] font-medium text-[var(--ink-primary)]">
                            {entry.name}
                          </span>
                          <span className="shrink-0 rounded-md border border-[var(--border-subtle)] bg-[var(--well)] px-1.5 py-0.5 text-xs text-[var(--ink-secondary)]">
                            {formatStartupSourceLabel(entry.source)}
                          </span>
                          {renderStatusChips(
                            entry,
                            footprint,
                            cpuReady,
                            onInspectProcess,
                          )}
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
                  );
                })}
              </div>
            </section>
          ) : null}

          {visibleSystemOnly.length > 0 ? (
            <section className="space-y-2">
              <div className="flex flex-wrap items-baseline justify-between gap-2">
                <h2 className="text-[0.9375rem] font-semibold text-[var(--ink-primary)]">
                  System &amp; Managed Startup Apps
                </h2>
                <span className="text-[0.8125rem] text-[var(--ink-muted)]">
                  Read-only in Standard User mode
                </span>
              </div>
              <div className="divide-y divide-[var(--border-subtle)] overflow-hidden rounded-xl border border-[var(--border-subtle)] bg-[var(--surface-raised)]">
                {visibleSystemOnly.map((entry) => {
                  const footprint = footprintByEntryId.get(entry.id);
                  return (
                    <div
                      key={entry.id}
                      className="flex flex-wrap items-center justify-between gap-3 px-4 py-3"
                    >
                      <div className="min-w-0 flex-1 space-y-1">
                        <div className="flex min-w-0 flex-wrap items-center gap-2">
                          <span className="truncate text-[0.875rem] font-medium text-[var(--ink-primary)]">
                            {entry.name}
                          </span>
                          <span className="rounded-md border border-[var(--border-subtle)] bg-[var(--well)] px-1.5 py-0.5 text-xs text-[var(--ink-secondary)]">
                            {formatStartupSourceLabel(entry.source)}
                          </span>
                          {renderStatusChips(
                            entry,
                            footprint,
                            cpuReady,
                            onInspectProcess,
                          )}
                        </div>
                        <p
                          className="truncate font-mono text-xs text-[var(--ink-muted)]"
                          title={entry.command}
                        >
                          {entry.command}
                        </p>
                      </div>

                      {renderReadOnlyControl(entry, onOpenWindowsSettings)}
                    </div>
                  );
                })}
              </div>
            </section>
          ) : null}
        </div>
      )}
    </div>
  );
}
