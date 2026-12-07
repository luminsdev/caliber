import { useEffect, useState } from "react";
import { X } from "lucide-react";
import type { HygieneConfig, ModuleStatus } from "@/shared/ipc";
import { ModuleStateView, type UiState } from "@/shared/ui/ModuleStateView";
import {
  SegmentedControl,
  type SegmentedOption,
} from "@/shared/ui/SegmentedControl";
import { StatusDot, type HealthTone } from "@/shared/ui/StatusDot";
import { CacheCleanerTab } from "./CacheCleanerTab";
import { formatBytes } from "./formatBytes";
import {
  CleanConfirmDialog,
  type CleanConfirmSummary,
} from "./CleanConfirmDialog";
import { StartupManagerTab } from "./StartupManagerTab";
import { useHygieneState } from "./useHygieneState";

type HygieneTab = "caches" | "startup";

const TAB_OPTIONS: readonly SegmentedOption<HygieneTab>[] = [
  { value: "caches", label: "Cache Cleaner" },
  { value: "startup", label: "Startup Manager" },
];

export interface HygieneViewProps {
  status: ModuleStatus;
  config: HygieneConfig;
  onEnable: () => void;
  initialQuery?: string | null;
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

export function HygieneView({
  status,
  config,
  onEnable,
  initialQuery,
  onConsumeInitialQuery,
}: HygieneViewProps) {
  const isModuleActive =
    status.enabled &&
    status.health.state !== "disabled" &&
    status.health.state !== "error";

  const state = useHygieneState(isModuleActive);
  const [tab, setTab] = useState<HygieneTab>("caches");
  const [prevInitialQuery, setPrevInitialQuery] = useState<
    string | null | undefined
  >(null);
  const [pendingClean, setPendingClean] = useState<CleanConfirmSummary | null>(
    null,
  );

  if (initialQuery && initialQuery !== prevInitialQuery) {
    setPrevInitialQuery(initialQuery);
    if (initialQuery === "startup") {
      setTab("startup");
    } else if (initialQuery.startsWith("clean:")) {
      setTab("caches");
    }
  } else if (!initialQuery && prevInitialQuery !== null) {
    setPrevInitialQuery(null);
  }

  const { runDryRunScan } = state;

  useEffect(() => {
    if (!initialQuery) return;
    if (isModuleActive && initialQuery.startsWith("clean:")) {
      const target = initialQuery.slice("clean:".length);
      const targetIds = target && target !== "all" ? [target] : null;
      void runDryRunScan(targetIds, config.projectScanRoots.length > 0);
    }
    onConsumeInitialQuery?.();
  }, [
    initialQuery,
    isModuleActive,
    runDryRunScan,
    config.projectScanRoots.length,
    onConsumeInitialQuery,
  ]);

  const badge = resolveTone(status);

  const uiState: UiState = (() => {
    if (!status.enabled || status.health.state === "disabled") return "empty";
    if (status.health.state === "error") return "error";
    if (tab === "startup" && state.loadingStartup && !state.startupSnapshot) {
      return "loading";
    }
    if (tab === "startup" && state.startupLoadError && !state.startupSnapshot) {
      return "error";
    }
    if (status.health.state === "degraded") return "degraded";
    if (
      tab === "startup" &&
      state.startupSnapshot &&
      state.startupSnapshot.readOnlyCount > 0
    ) {
      return "degraded";
    }
    return "ready";
  })();

  const degradedReason =
    status.health.state === "degraded"
      ? status.health.reason
      : tab === "startup" &&
          state.startupSnapshot &&
          state.startupSnapshot.readOnlyCount > 0
        ? `${state.startupSnapshot.readOnlyCount} system-wide startup entries are read-only under Standard User privileges.`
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
      : state.startupLoadError;

  const handleConfirmClean = async (permanent: boolean) => {
    if (!pendingClean) return;
    const ok = await state.cleanSelected(
      pendingClean.targetIds,
      pendingClean.artifactPaths,
      permanent,
    );
    if (ok) {
      setPendingClean(null);
    }
  };

  return (
    <div className="space-y-5">
      <header className="space-y-1.5 border-b border-[var(--border-subtle)] pb-4">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <h1
            tabIndex={-1}
            className="text-[1.125rem] font-semibold tracking-[-0.02em] text-[var(--ink-primary)] outline-none"
          >
            System Hygiene &amp; Startup
          </h1>
          <span className="inline-flex items-center gap-1.5 rounded-full border border-[var(--border-subtle)] bg-[var(--well)] px-2.5 py-0.5 text-[0.6875rem] font-medium text-[var(--ink-secondary)]">
            <StatusDot tone={badge.tone} />
            {badge.label}
          </span>
        </div>
        <p className="max-w-[65ch] text-[0.8125rem] text-[var(--ink-secondary)]">
          Dry-run dev &amp; system cache cleanup (Recycle Bin default) and
          reversible Windows startup control.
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
            aria-label="Dismiss hygiene error"
            onClick={state.clearActionError}
            className="cursor-pointer rounded p-1 text-[var(--signal-danger)] hover:bg-[var(--surface)]/50"
          >
            <X aria-hidden="true" className="h-3.5 w-3.5" />
          </button>
        </div>
      ) : null}

      {state.actionNotice ? (
        <div
          role="status"
          className="flex items-center justify-between gap-3 rounded-xl border border-[color-mix(in_oklab,var(--signal-ok)_32%,transparent)] bg-[var(--signal-ok-soft)] px-4 py-2.5 text-xs text-[var(--ink-primary)]"
        >
          <span className="min-w-0">{state.actionNotice}</span>
          <button
            type="button"
            aria-label="Dismiss notice"
            onClick={state.clearActionNotice}
            className="cursor-pointer rounded p-1 text-[var(--ink-muted)] hover:text-[var(--ink-primary)]"
          >
            <X aria-hidden="true" className="h-3.5 w-3.5" />
          </button>
        </div>
      ) : null}

      <ModuleStateView
        state={uiState}
        title="Hygiene Module"
        disabled={!status.enabled}
        loadingLabel="Loading Windows startup entries..."
        emptyTitle="Hygiene module is disabled"
        emptyDescription="Zero filesystem scanners or startup monitors are active. Enable Hygiene to inspect caches and startup entries."
        degradedReason={degradedReason}
        error={moduleError}
        actionLabel={
          !status.enabled
            ? "Enable Hygiene"
            : uiState === "error"
              ? "Retry"
              : undefined
        }
        onAction={
          !status.enabled
            ? onEnable
            : uiState === "error"
              ? () => void state.refreshStartup()
              : undefined
        }
      >
        <div className="space-y-4">
          <div className="flex flex-wrap items-center justify-between gap-3">
            <SegmentedControl
              options={TAB_OPTIONS}
              value={tab}
              ariaLabel="Hygiene section"
              onChange={setTab}
            />
          </div>

          {tab === "caches" ? (
            <CacheCleanerTab
              config={config}
              scanReport={state.scanReport}
              scanning={state.scanning}
              cleaning={state.cleaning}
              savingConfig={state.savingConfig}
              lastCleanResult={state.lastCleanResult}
              onScan={(includeProjects) =>
                void state.runDryRunScan(null, includeProjects)
              }
              onRequestClean={setPendingClean}
              onSaveConfig={(next) => void state.updateHygieneConfig(next)}
            />
          ) : (
            <StartupManagerTab
              snapshot={state.startupSnapshot}
              busyEntryId={state.busyEntryId}
              onRefresh={() => void state.refreshStartup()}
              onToggleEntry={(id, enabled) =>
                void state.toggleStartupEntry(id, enabled)
              }
            />
          )}
        </div>
      </ModuleStateView>

      <CleanConfirmDialog
        summary={pendingClean}
        busy={state.cleaning}
        formatBytes={formatBytes}
        onCancel={() => setPendingClean(null)}
        onConfirm={(permanent) => void handleConfirmClean(permanent)}
      />
    </div>
  );
}
