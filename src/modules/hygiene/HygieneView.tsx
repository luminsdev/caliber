import { useCallback, useEffect, useRef, useState } from "react";
import type { AppConfig, HygieneConfig, ModuleStatus } from "@/shared/ipc";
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
import { CacheCleanerTab, type CacheTierFilter } from "./CacheCleanerTab";
import {
  CleanConfirmDialog,
  type CleanConfirmSummary,
} from "./CleanConfirmDialog";
import type { HygieneSession } from "./hygieneSession";
import { StartupManagerTab } from "./StartupManagerTab";
import { useHygieneState } from "./useHygieneState";

export type HygieneTab = "caches" | "startup";

const TAB_OPTIONS: readonly SegmentedOption<HygieneTab>[] = [
  { value: "caches", label: "Cache Cleaner" },
  { value: "startup", label: "Startup Manager" },
];

export interface HygieneViewProps {
  status: ModuleStatus;
  config: HygieneConfig;
  session: HygieneSession;
  onEnable: () => void;
  activeTab?: HygieneTab;
  onTabChange?: (tab: HygieneTab) => void;
  initialQuery?: string | null;
  initialQueryNonce?: number;
  onConsumeInitialQuery?: () => void;
  onInspectLockedPaths?: (paths: string[]) => void;
  onInspectProcess?: (pid: number, processName: string) => void;
  onConfigUpdated?: (config: AppConfig) => void;
}

export function HygieneView({
  status,
  config,
  session,
  onEnable,
  activeTab,
  onTabChange,
  initialQuery,
  initialQueryNonce,
  onConsumeInitialQuery,
  onInspectLockedPaths,
  onInspectProcess,
  onConfigUpdated,
}: HygieneViewProps) {
  const isModuleActive = isModuleStatusActive(status);

  const [prevActive, setPrevActive] = useState(isModuleActive);
  const [localTab, setLocalTab] = useState<HygieneTab>("caches");
  const [tierFilter, setTierFilter] = useState<CacheTierFilter>("all");
  const [prevNav, setPrevNav] = useState<{
    query: string | null;
    nonce: number | undefined;
  }>({ query: null, nonce: undefined });
  const [selectedTargetIds, setSelectedTargetIds] = useState<string[]>([]);
  const [selectedArtifacts, setSelectedArtifacts] = useState<string[]>([]);
  const [pendingClean, setPendingClean] = useState<CleanConfirmSummary | null>(
    null,
  );

  if (isModuleActive !== prevActive) {
    setPrevActive(isModuleActive);
    if (!isModuleActive) {
      setTierFilter("all");
      setSelectedTargetIds([]);
      setSelectedArtifacts([]);
      setPendingClean(null);
    }
  }

  const isControlledTab = onTabChange !== undefined;
  const tab = activeTab ?? localTab;

  // Render-time deep-link sync (react-hooks/set-state-in-effect compliant).
  // tierFilter syncs unconditionally even when activeTab is controlled by AppShell.
  const normalizedInitialQuery = initialQuery ?? null;
  if (
    normalizedInitialQuery &&
    (normalizedInitialQuery !== prevNav.query ||
      initialQueryNonce !== prevNav.nonce)
  ) {
    setPrevNav({ query: normalizedInitialQuery, nonce: initialQueryNonce });
    if (!isControlledTab) {
      if (normalizedInitialQuery === "startup") {
        setLocalTab("startup");
      } else if (normalizedInitialQuery.startsWith("clean:")) {
        setLocalTab("caches");
      }
    }
    if (normalizedInitialQuery === "clean:safe") {
      setTierFilter("safe");
    } else if (normalizedInitialQuery === "clean:radar") {
      setTierFilter("radar");
    } else if (normalizedInitialQuery.startsWith("clean:")) {
      setTierFilter("all");
    }
  } else if (!normalizedInitialQuery && prevNav.query !== null) {
    setPrevNav({ query: null, nonce: initialQueryNonce });
  }

  const state = useHygieneState(isModuleActive, tab === "startup", session);

  const { runDryRunScan } = state;
  const lastConsumedKeyRef = useRef<string | null>(null);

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

    if (normalizedInitialQuery.startsWith("clean:")) {
      const target = normalizedInitialQuery.slice("clean:".length);
      if (target === "safe") {
        void runDryRunScan(
          {
            targetIds: null,
            includeProjectArtifacts: false,
            includeSpaceRadar: false,
          },
          "merge",
        );
      } else if (target === "radar" || target === "all") {
        void runDryRunScan({
          targetIds: null,
          includeProjectArtifacts: config.projectScanRoots.length > 0,
          includeSpaceRadar: true,
        });
      } else if (target) {
        void runDryRunScan(
          {
            targetIds: [target],
            includeProjectArtifacts: false,
            includeSpaceRadar: false,
          },
          "merge",
        );
      } else {
        void runDryRunScan({
          targetIds: null,
          includeProjectArtifacts: config.projectScanRoots.length > 0,
          includeSpaceRadar: true,
        });
      }
    }
    onConsumeInitialQuery?.();
  }, [
    normalizedInitialQuery,
    initialQueryNonce,
    isModuleActive,
    runDryRunScan,
    config.projectScanRoots.length,
    onConsumeInitialQuery,
  ]);

  const moduleUi = resolveModuleUiState(status, { hasData: true });
  const moduleAction = resolveModuleStateAction(status, moduleUi, {
    enableLabel: "Enable Hygiene",
    onEnable,
  });

  const startupUiState: UiState =
    state.loadingStartup && !state.startupSnapshot
      ? "loading"
      : state.startupLoadError && !state.startupSnapshot
        ? "error"
        : "ready";

  const handleTabChange = useCallback(
    (nextTab: HygieneTab) => {
      if (onTabChange) {
        onTabChange(nextTab);
      } else {
        setLocalTab(nextTab);
      }
    },
    [onTabChange],
  );

  const handleToggleTarget = useCallback((id: string) => {
    setSelectedTargetIds((prev) =>
      prev.includes(id) ? prev.filter((item) => item !== id) : [...prev, id],
    );
  }, []);

  const handleToggleArtifact = useCallback((path: string) => {
    setSelectedArtifacts((prev) =>
      prev.includes(path)
        ? prev.filter((item) => item !== path)
        : [...prev, path],
    );
  }, []);

  const handleToggleAllSafe = useCallback((safeTargetIds: string[]) => {
    if (safeTargetIds.length === 0) return;
    const safeSet = new Set(safeTargetIds);
    setSelectedTargetIds((prev) => {
      const allSafeSelected = safeTargetIds.every((id) => prev.includes(id));
      if (allSafeSelected) {
        return prev.filter((id) => !safeSet.has(id));
      }
      const next = [...prev];
      for (const id of safeTargetIds) {
        if (!next.includes(id)) {
          next.push(id);
        }
      }
      return next;
    });
  }, []);

  const handleClearSelection = useCallback(() => {
    setSelectedTargetIds([]);
    setSelectedArtifacts([]);
  }, []);

  const handlePruneSelectedArtifacts = useCallback(
    (allowedPaths: Set<string>) => {
      setSelectedArtifacts((prev) =>
        prev.filter((path) => allowedPaths.has(path)),
      );
    },
    [],
  );

  const handleRequestClean = useCallback(
    (summary: CleanConfirmSummary) => {
      state.clearActionError();
      setPendingClean(summary);
    },
    [state],
  );

  const handleCancelClean = useCallback(() => {
    state.clearActionError();
    setPendingClean(null);
  }, [state]);

  const handleConfirmClean = async (permanent: boolean) => {
    if (!pendingClean) return;
    const cleanedTargets = new Set(pendingClean.targetIds);
    const cleanedArtifacts = new Set(pendingClean.artifactPaths);
    const ok = await state.cleanSelected(
      pendingClean.targetIds,
      pendingClean.artifactPaths,
      permanent,
    );
    if (ok) {
      setSelectedTargetIds((prev) =>
        prev.filter((id) => !cleanedTargets.has(id)),
      );
      setSelectedArtifacts((prev) =>
        prev.filter((path) => !cleanedArtifacts.has(path)),
      );
      setPendingClean(null);
    }
  };

  return (
    <div className="space-y-5">
      <ModuleHeader
        title="System Hygiene & Startup"
        description="Dry-run dev & system cache cleanup (Recycle Bin default) and reversible Windows startup control."
        status={status}
      />

      <ErrorBanner
        error={pendingClean ? null : state.actionError}
        onDismiss={state.clearActionError}
        dismissLabel="Dismiss hygiene error"
      />

      <ModuleStateView
        state={moduleUi.state}
        title="Hygiene Module"
        disabled={moduleUi.isDisabled}
        loadingLabel="Loading Windows startup entries..."
        emptyTitle="Hygiene module is disabled"
        emptyDescription="Zero filesystem scanners or startup monitors are active. Enable Hygiene to inspect caches and startup entries."
        degradedReason={moduleUi.degradedReason}
        error={moduleUi.error}
        actionLabel={moduleAction.actionLabel}
        onAction={moduleAction.onAction}
      >
        <div className="space-y-4">
          <div className="flex flex-wrap items-center justify-between gap-3">
            <SegmentedControl
              options={TAB_OPTIONS}
              value={tab}
              ariaLabel="Hygiene section"
              onChange={handleTabChange}
            />
          </div>

          {tab === "caches" ? (
            <CacheCleanerTab
              config={config}
              storageOverview={state.storageOverview}
              loadingOverview={state.loadingOverview}
              overviewError={state.overviewError}
              scanReport={state.scanReport ?? state.liveReport}
              live={state.scanReport === null && state.liveReport !== null}
              shownScope={state.shownScope}
              lastIncludeProjects={state.lastIncludeProjects}
              lastIncludeSpaceRadar={state.lastIncludeSpaceRadar}
              scanning={state.scanning}
              scanProgress={state.scanProgress}
              cancellingScan={state.cancellingScan}
              cleaning={state.cleaning}
              cleaningInBackground={state.cleaning && pendingClean === null}
              savingConfig={state.savingConfig}
              lastCleanResult={state.lastCleanResult}
              tierFilter={tierFilter}
              selectedTargetIds={selectedTargetIds}
              selectedArtifacts={selectedArtifacts}
              onTierFilterChange={setTierFilter}
              onRefreshOverview={() => void state.refreshStorageOverview()}
              onOpenRecycleBin={() => void state.openRecycleBin()}
              onRevealPath={(path) => void state.revealPath(path)}
              onToggleTarget={handleToggleTarget}
              onToggleArtifact={handleToggleArtifact}
              onToggleAllSafe={handleToggleAllSafe}
              onClearSelection={handleClearSelection}
              onPruneSelectedArtifacts={handlePruneSelectedArtifacts}
              onScan={(includeProjects, includeSpaceRadar) =>
                void state.runDryRunScan({
                  targetIds: null,
                  includeProjectArtifacts: includeProjects,
                  includeSpaceRadar,
                })
              }
              onCancelScan={() => void state.cancelScan()}
              onRequestClean={handleRequestClean}
              onSaveConfig={async (next) => {
                const updated = await state.updateHygieneConfig(next);
                if (updated !== null) {
                  onConfigUpdated?.(updated);
                  return true;
                }
                return false;
              }}
              onInspectLockedPaths={onInspectLockedPaths}
            />
          ) : (
            <ModuleStateView
              state={startupUiState}
              title="Startup Manager"
              loadingLabel="Loading Windows startup entries..."
              error={state.startupLoadError}
              actionLabel={startupUiState === "error" ? "Retry" : undefined}
              onAction={
                startupUiState === "error"
                  ? () => void state.refreshStartup()
                  : undefined
              }
            >
              <StartupManagerTab
                snapshot={state.startupSnapshot}
                bootTax={state.bootTax}
                loadingBootTax={state.loadingBootTax}
                bootTaxError={state.bootTaxError}
                busyEntryId={state.busyEntryId}
                refreshing={state.refreshingStartup}
                onRefresh={() => void state.refreshStartup()}
                onToggleEntry={(id, enabled) =>
                  void state.toggleStartupEntry(id, enabled)
                }
                onInspectProcess={onInspectProcess}
                onOpenWindowsSettings={() =>
                  void state.openWindowsStartupSettings()
                }
              />
            </ModuleStateView>
          )}
        </div>
      </ModuleStateView>

      <CleanConfirmDialog
        summary={pendingClean}
        busy={state.cleaning}
        error={state.actionError}
        onDismissError={state.clearActionError}
        onCancel={handleCancelClean}
        onConfirm={(permanent) => void handleConfirmClean(permanent)}
      />

      <ToastNotice
        message={state.actionNotice}
        noticeKey={state.noticeKey}
        actionLabel={state.canUndoNotice ? "Undo" : undefined}
        actionBusy={state.undoingNotice}
        onAction={
          state.canUndoNotice ? () => void state.triggerUndoNotice() : undefined
        }
        onDismiss={state.clearActionNotice}
      />
    </div>
  );
}
