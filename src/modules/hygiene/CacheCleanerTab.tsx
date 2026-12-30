import { useEffect, useRef, useState } from "react";
import {
  AlertTriangle,
  CheckSquare,
  ChevronDown,
  ChevronRight,
  FlaskConical,
  FolderOpen,
  Lock,
  Square,
  Trash2,
  X,
} from "lucide-react";
import { formatBytes } from "@/shared/format";
import type {
  CacheScanReport,
  CleanCachesResult,
  DriveStorageOverview,
  HygieneConfig,
  HygieneScanProgress,
  ProjectArtifactKind,
  ProjectArtifactSummary,
} from "@/shared/ipc";
import {
  SegmentedControl,
  type SegmentedOption,
} from "@/shared/ui/SegmentedControl";
import { CacheTargetRow } from "./CacheTargetRow";
import type { CleanConfirmSummary } from "./CleanConfirmDialog";
import { ScanProgress } from "./ScanProgress";
import { ScannerSettingsPanel } from "./ScannerSettingsPanel";
import type { ReportScope } from "./scanReport";
import { SpaceRadarSection } from "./SpaceRadarSection";
import { StorageOverviewStrip } from "./StorageOverviewStrip";

export type CacheTierFilter = "all" | "safe" | "review" | "radar";

type ArtifactFilterMode = "stale" | "all";

const ARTIFACT_KIND_LABELS: Record<ProjectArtifactKind, string> = {
  node_modules: "node_modules",
  cargo_target: "target",
  python_venv: ".venv",
  next_build: ".next",
  nuxt_build: ".nuxt",
  dotnet_build: "bin/obj",
  local_pnpm_store: ".pnpm-store",
};

const SHARED_ARTIFACTS_NOTE_ID = "shared-artifacts-note";
const INCOMPLETE_SCAN_NOTICE =
  "The last scan was cancelled before it finished, so some locations are missing and totals may be too low.";

/** Bytes that deleting the folder can free. Files shared through hard links stay on disk. */
function reclaimableArtifactBytes(
  artifacts: readonly ProjectArtifactSummary[],
): number {
  return artifacts.reduce(
    (sum, a) => sum + (a.sharedStorage ? 0 : (a.totalBytes ?? 0)),
    0,
  );
}

export interface CacheCleanerTabProps {
  config: HygieneConfig;
  storageOverview: DriveStorageOverview | null;
  loadingOverview: boolean;
  overviewError: string | null;
  scanReport: CacheScanReport | null;
  /** `scanReport` holds only the rows that the running scan has finished so far. */
  live: boolean;
  shownScope: ReportScope;
  lastIncludeProjects: boolean;
  lastIncludeSpaceRadar: boolean;
  scanning: boolean;
  scanProgress: HygieneScanProgress | null;
  cancellingScan: boolean;
  cleaning: boolean;
  /** A cleanup is running without its dialog, because the user left Hygiene and came back. */
  cleaningInBackground: boolean;
  savingConfig: boolean;
  lastCleanResult: CleanCachesResult | null;
  tierFilter: CacheTierFilter;
  selectedTargetIds: string[];
  selectedArtifacts: string[];
  onTierFilterChange: (filter: CacheTierFilter) => void;
  onRefreshOverview: () => void;
  onOpenRecycleBin: () => void;
  onRevealPath: (path: string) => void;
  onToggleTarget: (id: string) => void;
  onToggleArtifact: (path: string) => void;
  onToggleAllSafe: (safeTargetIds: string[]) => void;
  onClearSelection: () => void;
  onPruneSelectedArtifacts: (allowedPaths: Set<string>) => void;
  onScan: (includeProjectArtifacts: boolean, includeSpaceRadar: boolean) => void;
  onCancelScan: () => void;
  onRequestClean: (summary: CleanConfirmSummary) => void;
  onSaveConfig: (config: HygieneConfig) => Promise<boolean>;
  onInspectLockedPaths?: (paths: string[]) => void;
}

export function CacheCleanerTab({
  config,
  storageOverview,
  loadingOverview,
  overviewError,
  scanReport,
  live,
  shownScope,
  lastIncludeProjects,
  lastIncludeSpaceRadar,
  scanning,
  scanProgress,
  cancellingScan,
  cleaning,
  cleaningInBackground,
  savingConfig,
  lastCleanResult,
  tierFilter,
  selectedTargetIds,
  selectedArtifacts,
  onTierFilterChange,
  onRefreshOverview,
  onOpenRecycleBin,
  onRevealPath,
  onToggleTarget,
  onToggleArtifact,
  onToggleAllSafe,
  onClearSelection,
  onPruneSelectedArtifacts,
  onScan,
  onCancelScan,
  onRequestClean,
  onSaveConfig,
  onInspectLockedPaths,
}: CacheCleanerTabProps) {
  const [prevIncludeProjects, setPrevIncludeProjects] =
    useState(lastIncludeProjects);
  const [prevIncludeSpaceRadar, setPrevIncludeSpaceRadar] = useState(
    lastIncludeSpaceRadar,
  );
  const [includeProjectsOverride, setIncludeProjectsOverride] = useState<
    boolean | null
  >(null);
  const [includeSpaceRadarOverride, setIncludeSpaceRadarOverride] = useState<
    boolean | null
  >(null);
  const [showEmptySafe, setShowEmptySafe] = useState(false);
  const [showEmptyReview, setShowEmptyReview] = useState(false);
  const [showAllArtifacts, setShowAllArtifacts] = useState(false);

  const scanButtonRef = useRef<HTMLButtonElement>(null);
  const cancelledFromHereRef = useRef(false);
  useEffect(() => {
    if (scanning || !cancelledFromHereRef.current) return;
    cancelledFromHereRef.current = false;
    // The Cancel button is gone, so keyboard focus would restart at the top of the page.
    if (document.activeElement === document.body) {
      scanButtonRef.current?.focus();
    }
  }, [scanning]);

  // A ticked but not yet scanned choice stays until a scan really changes that part of the scope.
  if (lastIncludeProjects !== prevIncludeProjects) {
    setPrevIncludeProjects(lastIncludeProjects);
    setIncludeProjectsOverride(null);
  }
  if (lastIncludeSpaceRadar !== prevIncludeSpaceRadar) {
    setPrevIncludeSpaceRadar(lastIncludeSpaceRadar);
    setIncludeSpaceRadarOverride(null);
  }

  const includeProjects =
    includeProjectsOverride ??
    (scanReport !== null && !live
      ? lastIncludeProjects
      : config.projectScanRoots.length > 0);
  const includeSpaceRadar =
    includeSpaceRadarOverride ??
    (scanReport !== null && !live ? lastIncludeSpaceRadar : false);

  // While locations are missing, an empty section does not mean that nothing was found.
  const missingLabel = live
    ? "Still measuring..."
    : scanReport?.incomplete
      ? "Not measured before the scan was cancelled."
      : null;
  const notices = [
    ...(scanReport?.incomplete && !live ? [INCOMPLETE_SCAN_NOTICE] : []),
    ...(scanReport?.warnings ?? []),
  ];

  const targets = scanReport?.targets ?? [];
  const artifacts = scanReport?.projectArtifacts ?? [];
  const spaceRadarItems = scanReport?.spaceRadar ?? [];

  const safeTargets = targets.filter((t) => t.tier === "safe");
  const populatedSafeTargets = safeTargets.filter(
    (t) => t.exists && (t.totalBytes ?? 0) > 0,
  );
  const emptySafeTargets = safeTargets.filter(
    (t) => !t.exists || (t.totalBytes ?? 0) <= 0,
  );

  const reviewTargets = targets.filter((t) => t.tier === "review");
  const populatedReviewTargets = reviewTargets.filter(
    (t) => t.exists && (t.totalBytes ?? 0) > 0,
  );
  const emptyReviewTargets = reviewTargets.filter(
    (t) => !t.exists || (t.totalBytes ?? 0) <= 0,
  );

  const staleArtifacts = artifacts.filter((a) => a.isStale);
  const visibleArtifacts = showAllArtifacts ? artifacts : staleArtifacts;

  // Strictly compute valid selected rows from populated targets and VISIBLE artifacts.
  const validSelectedTargets = targets.filter(
    (t) =>
      selectedTargetIds.includes(t.id) && t.exists && (t.totalBytes ?? 0) > 0,
  );
  const validSelectedArtifacts = visibleArtifacts.filter((a) =>
    selectedArtifacts.includes(a.path),
  );
  const selectedActiveArtifacts = validSelectedArtifacts.filter(
    (a) => !a.isStale,
  );
  const selectedSharedArtifacts = validSelectedArtifacts.filter(
    (a) => a.sharedStorage,
  );
  const selectedActiveArtifactCount = selectedActiveArtifacts.length;
  const selectedActiveArtifactPaths = selectedActiveArtifacts.map(
    (a) => a.path,
  );
  const selectedCount =
    validSelectedTargets.length + validSelectedArtifacts.length;
  const allSafeSelected =
    populatedSafeTargets.length > 0 &&
    populatedSafeTargets.every((t) => selectedTargetIds.includes(t.id));
  const selectedBytes =
    validSelectedTargets.reduce((sum, t) => sum + (t.totalBytes ?? 0), 0) +
    reclaimableArtifactBytes(validSelectedArtifacts);

  const safeTotalBytes = safeTargets.reduce(
    (sum, t) => sum + (t.totalBytes ?? 0),
    0,
  );
  const reviewTargetsBytes = reviewTargets.reduce(
    (sum, t) => sum + (t.totalBytes ?? 0),
    0,
  );
  const visibleArtifactsBytes = reclaimableArtifactBytes(visibleArtifacts);
  const visibleReviewBytes = reviewTargetsBytes + visibleArtifactsBytes;
  const spaceRadarTotalBytes = spaceRadarItems.reduce(
    (sum, item) => sum + (item.bytes ?? 0),
    0,
  );

  const tierFilterOptions: readonly SegmentedOption<CacheTierFilter>[] = [
    { value: "all", label: "All" },
    { value: "safe", label: "Safe", hint: formatBytes(safeTotalBytes) },
    { value: "review", label: "Review", hint: formatBytes(visibleReviewBytes) },
    {
      value: "radar",
      label: "Space Radar",
      hint: formatBytes(spaceRadarTotalBytes),
    },
  ];

  const artifactModeOptions: readonly SegmentedOption<ArtifactFilterMode>[] = [
    {
      value: "stale",
      label: `Stale >= ${config.staleDays}d`,
      hint: String(staleArtifacts.length),
    },
    {
      value: "all",
      label: "Show all",
      hint: String(artifacts.length),
    },
  ];

  const handleArtifactModeChange = (mode: ArtifactFilterMode) => {
    const nextShowAll = mode === "all";
    setShowAllArtifacts(nextShowAll);
    if (!nextShowAll) {
      const stalePaths = new Set(
        artifacts.filter((a) => a.isStale).map((a) => a.path),
      );
      onPruneSelectedArtifacts(stalePaths);
    }
  };

  const showSafeSection = tierFilter === "all" || tierFilter === "safe";
  const showReviewSection = tierFilter === "all" || tierFilter === "review";
  const showRadarSection = tierFilter === "all" || tierFilter === "radar";

  const hiddenSelectedCount =
    validSelectedTargets.filter((t) =>
      t.tier === "safe" ? !showSafeSection : !showReviewSection,
    ).length + (showReviewSection ? 0 : validSelectedArtifacts.length);

  return (
    <div className="space-y-5">
      {/* Drive Storage & Recycle Bin Strip */}
      <StorageOverviewStrip
        overview={storageOverview}
        loading={loadingOverview}
        error={overviewError}
        onRefresh={onRefreshOverview}
        onOpenRecycleBin={onOpenRecycleBin}
      />

      {/* Action Bar */}
      <div className="space-y-3 rounded-xl border border-[var(--border-subtle)] bg-[var(--surface-raised)] px-4 py-3">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="min-w-0 flex-1 space-y-0.5">
            <p className="text-[0.875rem] font-medium text-[var(--ink-primary)]">
              Dry-Run Preview First
            </p>
            <p className="max-w-[65ch] text-[0.8125rem] text-[var(--ink-muted)]">
              Inspect safe caches, review targets, and read-only Space Radar
              before removing anything. Cleanup moves files to the Windows
              Recycle Bin by default.
            </p>
          </div>

          <div className="flex flex-wrap items-center gap-2">
            <button
              ref={scanButtonRef}
              type="button"
              disabled={scanning || cleaning}
              onClick={() => onScan(includeProjects, includeSpaceRadar)}
              className="caliber-pressable inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-[var(--border-default)] bg-[var(--surface)] px-3 py-1.5 text-[0.8125rem] font-medium text-[var(--ink-primary)] hover:bg-[var(--surface-hover)] disabled:cursor-not-allowed disabled:opacity-50"
            >
              <FlaskConical aria-hidden="true" className="h-3.5 w-3.5" />
              {scanning ? "Scanning..." : "Scan Caches (Dry Run)"}
            </button>

            <button
              type="button"
              aria-pressed={allSafeSelected}
              disabled={
                scanning || cleaning || populatedSafeTargets.length === 0
              }
              onClick={() =>
                onToggleAllSafe(populatedSafeTargets.map((t) => t.id))
              }
              className={`caliber-pressable inline-flex cursor-pointer items-center gap-1.5 rounded-lg border px-3 py-1.5 text-[0.8125rem] font-medium disabled:cursor-not-allowed disabled:opacity-45 ${
                allSafeSelected
                  ? "border-[var(--accent-border)] bg-[var(--accent-soft)] text-[var(--ink-primary)] hover:bg-[var(--surface-hover)]"
                  : "border-[var(--border-default)] bg-[var(--surface)] text-[var(--ink-primary)] hover:bg-[var(--surface-hover)]"
              }`}
            >
              {allSafeSelected ? (
                <Square aria-hidden="true" className="h-3.5 w-3.5" />
              ) : (
                <CheckSquare aria-hidden="true" className="h-3.5 w-3.5" />
              )}
              {allSafeSelected ? "Deselect Safe" : "Select All Safe"}
            </button>

            {selectedCount > 0 ? (
              <button
                type="button"
                disabled={scanning || cleaning}
                onClick={onClearSelection}
                aria-label="Clear selected caches"
                className="caliber-pressable inline-flex cursor-pointer items-center gap-1 rounded-lg border border-[var(--border-subtle)] bg-[var(--surface)] px-2.5 py-1.5 text-[0.8125rem] font-medium text-[var(--ink-secondary)] hover:bg-[var(--surface-hover)] hover:text-[var(--ink-primary)] disabled:cursor-not-allowed disabled:opacity-45"
              >
                <X aria-hidden="true" className="h-3.5 w-3.5" />
                Clear
              </button>
            ) : null}

            <button
              type="button"
              disabled={cleaning || scanning || selectedCount === 0}
              onClick={() =>
                onRequestClean({
                  targetIds: validSelectedTargets.map((t) => t.id),
                  targetNames: validSelectedTargets.map((t) => t.name),
                  artifactPaths: validSelectedArtifacts.map((a) => a.path),
                  activeArtifactCount: selectedActiveArtifactCount,
                  activeArtifactPaths: selectedActiveArtifactPaths,
                  sharedArtifactPaths: selectedSharedArtifacts.map(
                    (a) => a.path,
                  ),
                  suggestPnpmPrune: selectedSharedArtifacts.some(
                    (a) => a.kind === "node_modules",
                  ),
                  estimatedBytes: selectedBytes,
                })
              }
              className="caliber-pressable inline-flex cursor-pointer items-center gap-1.5 rounded-lg bg-[var(--accent-solid)] px-3.5 py-1.5 text-[0.8125rem] font-medium tabular-nums text-[var(--accent-on-solid)] hover:bg-[var(--accent-solid-hover)] disabled:cursor-not-allowed disabled:opacity-45"
            >
              <Trash2 aria-hidden="true" className="h-3.5 w-3.5" />
              Clean Selected
              {selectedCount > 0
                ? ` (${selectedCount} · ${formatBytes(selectedBytes)})`
                : ""}
            </button>
          </div>
        </div>

        <div className="flex flex-wrap items-center gap-4 border-t border-[var(--border-subtle)] pt-2.5 text-[0.8125rem] text-[var(--ink-secondary)]">
          <label className="inline-flex cursor-pointer items-center gap-2">
            <input
              type="checkbox"
              checked={includeProjects}
              disabled={scanning || cleaning}
              onChange={(event) =>
                setIncludeProjectsOverride(event.target.checked)
              }
              className="h-3.5 w-3.5 rounded accent-[var(--accent-solid)]"
            />
            <span>Project Folders</span>
          </label>

          <label className="inline-flex cursor-pointer items-center gap-2">
            <input
              type="checkbox"
              checked={includeSpaceRadar}
              disabled={scanning || cleaning}
              onChange={(event) =>
                setIncludeSpaceRadarOverride(event.target.checked)
              }
              className="h-3.5 w-3.5 rounded accent-[var(--accent-solid)]"
            />
            <span>Space Radar</span>
          </label>

          {hiddenSelectedCount > 0 ? (
            <span
              role="status"
              className="ml-auto text-xs font-medium tabular-nums text-[var(--signal-info)]"
            >
              Includes {hiddenSelectedCount} selected{" "}
              {hiddenSelectedCount === 1 ? "item" : "items"} outside the current
              filter.
            </span>
          ) : null}
        </div>

        {cleaningInBackground ? (
          <p
            role="status"
            className="border-t border-[var(--border-subtle)] pt-2.5 text-[0.8125rem] text-[var(--ink-secondary)]"
          >
            Cleanup is still running...
          </p>
        ) : null}

        {scanning ? (
          <ScanProgress
            progress={scanProgress}
            cancelling={cancellingScan}
            onCancel={() => {
              cancelledFromHereRef.current = true;
              onCancelScan();
            }}
          />
        ) : null}
      </div>

      {/* Partial / Locked Files Banner after Clean */}
      {lastCleanResult &&
      (lastCleanResult.skippedLockedCount > 0 ||
        lastCleanResult.failedCount > 0) ? (() => {
        const lockedPaths = lastCleanResult.failures
          .filter((item) => item.locked)
          .map((item) => item.path)
          .slice(0, 64);

        return (
          <div
            role="status"
            className="space-y-2 rounded-xl border border-[color-mix(in_oklab,var(--signal-warn)_35%,transparent)] bg-[var(--signal-warn-soft)] px-4 py-3 text-[0.8125rem]"
          >
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div className="flex items-center gap-2 font-medium text-[var(--ink-primary)]">
                <AlertTriangle
                  aria-hidden="true"
                  className="h-4 w-4 shrink-0 text-[var(--signal-warn)]"
                />
                <span className="tabular-nums">
                  Reclaimed {formatBytes(lastCleanResult.reclaimedBytes)} (
                  {lastCleanResult.deletedCount} removed,{" "}
                  {lastCleanResult.skippedLockedCount} locked skipped
                  {lastCleanResult.failedCount > 0
                    ? `, ${lastCleanResult.failedCount} failed`
                    : ""}
                  )
                </span>
              </div>

              {lockedPaths.length > 0 && onInspectLockedPaths ? (
                <button
                  type="button"
                  onClick={() => onInspectLockedPaths(lockedPaths)}
                  className="caliber-pressable inline-flex shrink-0 cursor-pointer items-center gap-1.5 rounded-lg border border-[color-mix(in_oklab,var(--signal-warn)_40%,transparent)] bg-[var(--surface)] px-2.5 py-1 text-xs font-medium text-[var(--ink-primary)] hover:bg-[var(--surface-hover)]"
                >
                  <Lock aria-hidden="true" className="h-3 w-3" />
                  Inspect Locked Files
                </button>
              ) : null}
            </div>
            {lastCleanResult.failures.length > 0 ? (
              <ul className="space-y-1 pl-6 font-mono text-xs text-[var(--ink-secondary)]">
                {lastCleanResult.failures.slice(0, 5).map((item) => (
                  <li
                    key={item.path}
                    className="flex items-center justify-between gap-2"
                  >
                    <span className="min-w-0 truncate" title={item.path}>
                      {item.path} — {item.reason}
                    </span>
                    {item.locked && onInspectLockedPaths ? (
                      <button
                        type="button"
                        aria-label={`Inspect lock for ${item.path}`}
                        onClick={() => onInspectLockedPaths([item.path])}
                        className="shrink-0 cursor-pointer rounded border border-[var(--border-default)] bg-[var(--surface)] px-1.5 py-0.5 font-sans text-xs font-medium text-[var(--ink-primary)] hover:bg-[var(--surface-hover)]"
                      >
                        Inspect
                      </button>
                    ) : null}
                  </li>
                ))}
              </ul>
            ) : null}
          </div>
        );
      })() : null}

      {/* Dry-Run Results */}
      {!scanReport && scanning ? (
        <div
          aria-busy="true"
          aria-label="Scanning caches"
          className="divide-y divide-[var(--border-subtle)] overflow-hidden rounded-xl border border-[var(--border-subtle)] bg-[var(--surface-raised)]"
        >
          {[0, 1, 2].map((index) => (
            <div
              key={index}
              className="flex items-center justify-between gap-4 px-4 py-3.5"
            >
              <div className="space-y-1.5">
                <div className="caliber-skeleton h-4 w-44 rounded-md" />
                <div className="caliber-skeleton h-3 w-72 rounded-md" />
              </div>
              <div className="caliber-skeleton h-4 w-20 rounded-md" />
            </div>
          ))}
        </div>
      ) : !scanReport ? (
        <div className="rounded-xl border border-dashed border-[var(--border-default)] bg-[var(--well)]/60 px-6 py-10 text-center">
          <p className="text-[0.875rem] font-medium text-[var(--ink-primary)]">
            Ready for dry-run inspection
          </p>
          <p className="mt-1 text-[0.8125rem] text-[var(--ink-muted)]">
            Click{" "}
            <strong className="text-[var(--ink-primary)]">
              Scan Caches (Dry Run)
            </strong>{" "}
            to measure safe caches, reviewable stores, and Space Radar without
            modifying any files.
          </p>
        </div>
      ) : (
        <div className="space-y-5" aria-busy={live}>
          {notices.length > 0 ? (
            <div
              role="status"
              className="rounded-xl border border-[color-mix(in_oklab,var(--signal-warn)_30%,transparent)] bg-[var(--signal-warn-soft)] px-4 py-2.5 text-[0.8125rem] text-[var(--ink-secondary)]"
            >
              {notices.join(" · ")}
            </div>
          ) : null}

          <div className="flex flex-wrap items-center justify-between gap-3">
            <SegmentedControl
              options={tierFilterOptions}
              value={tierFilter}
              ariaLabel="Cache tier filter"
              onChange={onTierFilterChange}
              className="w-full tabular-nums @2xl:w-auto"
            />
          </div>

          {/* Tier 1: Safe Cleanup */}
          {showSafeSection ? (
            <section aria-labelledby="tier-safe-heading" className="space-y-2">
              <div className="flex flex-wrap items-baseline justify-between gap-2">
                <div className="flex flex-wrap items-baseline gap-2">
                  <h2
                    id="tier-safe-heading"
                    className="text-[0.9375rem] font-semibold text-[var(--ink-primary)]"
                  >
                    Safe Cleanup
                  </h2>
                  <span className="text-[0.8125rem] text-[var(--ink-muted)]">
                    Rebuilt automatically on next use
                  </span>
                </div>
                <span className="font-mono text-[0.8125rem] tabular-nums text-[var(--ink-muted)]">
                  {formatBytes(safeTotalBytes)}
                </span>
              </div>

              <div className="divide-y divide-[var(--border-subtle)] overflow-hidden rounded-xl border border-[var(--border-subtle)] bg-[var(--surface-raised)]">
                {populatedSafeTargets.map((target) => (
                  <CacheTargetRow
                    key={target.id}
                    target={target}
                    checked={selectedTargetIds.includes(target.id)}
                    disabled={cleaning || live}
                    onToggle={onToggleTarget}
                    onRevealPath={onRevealPath}
                  />
                ))}

                {populatedSafeTargets.length === 0 &&
                emptySafeTargets.length === 0 ? (
                  <p className="px-4 py-4 text-[0.8125rem] text-[var(--ink-muted)]">
                    {missingLabel ??
                      "No safe cache targets were included in this scan."}
                  </p>
                ) : null}

                {emptySafeTargets.length > 0 ? (
                  <div>
                    <button
                      type="button"
                      aria-expanded={showEmptySafe}
                      onClick={() => setShowEmptySafe((prev) => !prev)}
                      className="flex w-full cursor-pointer items-center gap-2 bg-[var(--well)]/45 px-4 py-2.5 text-left text-[0.8125rem] tabular-nums text-[var(--ink-muted)] hover:bg-[var(--well)]/80 hover:text-[var(--ink-secondary)]"
                    >
                      {showEmptySafe ? (
                        <ChevronDown aria-hidden="true" className="h-3.5 w-3.5" />
                      ) : (
                        <ChevronRight aria-hidden="true" className="h-3.5 w-3.5" />
                      )}
                      <span>
                        {showEmptySafe
                          ? `Hide ${emptySafeTargets.length} empty or not-installed safe ${emptySafeTargets.length === 1 ? "target" : "targets"}`
                          : `${emptySafeTargets.length} empty or not-installed safe ${emptySafeTargets.length === 1 ? "target" : "targets"} hidden`}
                      </span>
                    </button>
                    {showEmptySafe ? (
                      <div className="divide-y divide-[var(--border-subtle)] border-t border-[var(--border-subtle)]">
                        {emptySafeTargets.map((target) => (
                          <CacheTargetRow
                            key={target.id}
                            target={target}
                            checked={selectedTargetIds.includes(target.id)}
                            disabled={cleaning || live}
                            onToggle={onToggleTarget}
                            onRevealPath={onRevealPath}
                          />
                        ))}
                      </div>
                    ) : null}
                  </div>
                ) : null}
              </div>
            </section>
          ) : null}

          {/* Tier 2: Review Before Cleaning */}
          {showReviewSection ? (
            <section
              aria-labelledby="tier-review-heading"
              className="space-y-3"
            >
              <div className="flex flex-wrap items-baseline justify-between gap-2">
                <div className="flex flex-wrap items-baseline gap-2">
                  <h2
                    id="tier-review-heading"
                    className="text-[0.9375rem] font-semibold text-[var(--ink-primary)]"
                  >
                    Review Before Cleaning
                  </h2>
                  <span className="text-[0.8125rem] text-[var(--ink-muted)]">
                    May require re-downloading packages or rebuilding projects
                  </span>
                </div>
                <span className="font-mono text-[0.8125rem] tabular-nums text-[var(--ink-muted)]">
                  {formatBytes(visibleReviewBytes)}
                </span>
              </div>

              {reviewTargets.length > 0 ? (
                <div className="divide-y divide-[var(--border-subtle)] overflow-hidden rounded-xl border border-[var(--border-subtle)] bg-[var(--surface-raised)]">
                  {populatedReviewTargets.map((target) => (
                    <CacheTargetRow
                      key={target.id}
                      target={target}
                      checked={selectedTargetIds.includes(target.id)}
                      disabled={cleaning || live}
                      onToggle={onToggleTarget}
                      onRevealPath={onRevealPath}
                    />
                  ))}

                  {emptyReviewTargets.length > 0 ? (
                    <div>
                      <button
                        type="button"
                        aria-expanded={showEmptyReview}
                        onClick={() => setShowEmptyReview((prev) => !prev)}
                        className="flex w-full cursor-pointer items-center gap-2 bg-[var(--well)]/45 px-4 py-2.5 text-left text-[0.8125rem] tabular-nums text-[var(--ink-muted)] hover:bg-[var(--well)]/80 hover:text-[var(--ink-secondary)]"
                      >
                        {showEmptyReview ? (
                          <ChevronDown
                            aria-hidden="true"
                            className="h-3.5 w-3.5"
                          />
                        ) : (
                          <ChevronRight
                            aria-hidden="true"
                            className="h-3.5 w-3.5"
                          />
                        )}
                        <span>
                          {showEmptyReview
                            ? `Hide ${emptyReviewTargets.length} empty or not-installed review ${emptyReviewTargets.length === 1 ? "target" : "targets"}`
                            : `${emptyReviewTargets.length} empty or not-installed review ${emptyReviewTargets.length === 1 ? "target" : "targets"} hidden`}
                        </span>
                      </button>
                      {showEmptyReview ? (
                        <div className="divide-y divide-[var(--border-subtle)] border-t border-[var(--border-subtle)]">
                          {emptyReviewTargets.map((target) => (
                            <CacheTargetRow
                              key={target.id}
                              target={target}
                              checked={selectedTargetIds.includes(target.id)}
                              disabled={cleaning || live}
                              onToggle={onToggleTarget}
                              onRevealPath={onRevealPath}
                            />
                          ))}
                        </div>
                      ) : null}
                    </div>
                  ) : null}
                </div>
              ) : null}

              {/* Project Artifacts Subsection */}
              {artifacts.length > 0 || shownScope.projectArtifacts ? (
                <div className="space-y-2">
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <div className="flex flex-wrap items-baseline gap-2">
                      <h3 className="text-[0.8125rem] font-semibold text-[var(--ink-secondary)]">
                        Project Artifacts
                      </h3>
                      <span className="font-mono text-xs tabular-nums text-[var(--ink-muted)]">
                        {formatBytes(visibleArtifactsBytes)}
                      </span>
                    </div>

                    {artifacts.length > 0 ? (
                      <SegmentedControl
                        options={artifactModeOptions}
                        value={showAllArtifacts ? "all" : "stale"}
                        ariaLabel="Project artifact freshness filter"
                        onChange={handleArtifactModeChange}
                        className="tabular-nums"
                      />
                    ) : null}
                  </div>

                  {visibleArtifacts.some((a) => a.sharedStorage) ? (
                    <p
                      id={SHARED_ARTIFACTS_NOTE_ID}
                      className="text-xs text-[var(--ink-muted)]"
                    >
                      Shared folders are not counted: their files are
                      hard-linked, so deleting one alone frees little space.
                    </p>
                  ) : null}

                  {visibleArtifacts.length === 0 ? (
                    <div className="rounded-xl border border-dashed border-[var(--border-default)] bg-[var(--well)]/60 px-4 py-5 text-center text-[0.8125rem] text-[var(--ink-muted)]">
                      {artifacts.length > 0 ? (
                        <span>
                          No stale project folders older than{" "}
                          <span className="tabular-nums">
                            {config.staleDays}
                          </span>{" "}
                          days. Switch to{" "}
                          <strong className="text-[var(--ink-primary)]">
                            Show all
                          </strong>{" "}
                          to inspect{" "}
                          <span className="tabular-nums">
                            {artifacts.length}
                          </span>{" "}
                          active project folder(s).
                        </span>
                      ) : (
                        <span>
                          {missingLabel ??
                            "No project artifact folders were found in your configured scan directories."}
                        </span>
                      )}
                    </div>
                  ) : (
                    <div className="divide-y divide-[var(--border-subtle)] overflow-hidden rounded-xl border border-[var(--border-subtle)] bg-[var(--surface-raised)]">
                      {visibleArtifacts.map((artifact) => {
                        const kindLabel = ARTIFACT_KIND_LABELS[artifact.kind];
                        return (
                          <div
                            key={artifact.path}
                            className="flex flex-wrap items-start justify-between gap-3 px-4 py-3"
                          >
                            <label className="flex min-w-0 flex-1 basis-[240px] cursor-pointer items-start gap-3">
                              <input
                                type="checkbox"
                                checked={selectedArtifacts.includes(
                                  artifact.path,
                                )}
                                disabled={cleaning || live}
                                aria-label={`Select ${artifact.projectName} ${kindLabel}`}
                                aria-describedby={
                                  artifact.sharedStorage
                                    ? SHARED_ARTIFACTS_NOTE_ID
                                    : undefined
                                }
                                onChange={() => onToggleArtifact(artifact.path)}
                                className="mt-0.5 h-4 w-4 shrink-0 rounded border-[var(--border-default)] accent-[var(--accent-solid)]"
                              />
                              <div className="min-w-0 space-y-0.5">
                                <div className="flex flex-wrap items-center gap-1.5">
                                  <span className="text-[0.875rem] font-medium text-[var(--ink-primary)]">
                                    {artifact.projectName}
                                  </span>
                                  <span className="rounded-md bg-[var(--well)] px-1.5 py-0.5 font-mono text-xs text-[var(--ink-secondary)]">
                                    {kindLabel}
                                  </span>
                                  {!artifact.isStale ? (
                                    <span className="rounded-md bg-[var(--signal-warn-soft)] px-1.5 py-0.5 text-xs font-medium text-[var(--signal-warn)]">
                                      Active
                                    </span>
                                  ) : null}
                                  {artifact.sharedStorage ? (
                                    <span className="rounded-md bg-[var(--signal-info-soft)] px-1.5 py-0.5 text-xs font-medium text-[var(--signal-info)]">
                                      {artifact.kind === "local_pnpm_store"
                                        ? "Shared with node_modules"
                                        : "Shared with pnpm store"}
                                    </span>
                                  ) : null}
                                  <span className="text-xs tabular-nums text-[var(--ink-muted)]">
                                    {artifact.daysSinceModified.toLocaleString()}
                                    d untouched
                                  </span>
                                </div>
                                <p
                                  className="truncate font-mono text-xs text-[var(--ink-muted)]"
                                  title={artifact.path}
                                >
                                  {artifact.path}
                                </p>
                              </div>
                            </label>

                            <div className="flex shrink-0 items-center gap-2.5">
                              <div className="text-right tabular-nums">
                                <p className="font-mono text-[0.875rem] font-medium text-[var(--ink-primary)]">
                                  {formatBytes(artifact.totalBytes)}
                                </p>
                                <p className="text-xs text-[var(--ink-muted)]">
                                  {artifact.fileCount.toLocaleString()} files
                                </p>
                              </div>

                              <button
                                type="button"
                                aria-label={`Open ${artifact.projectName} ${kindLabel} folder`}
                                title="Open folder in File Explorer"
                                onClick={() => onRevealPath(artifact.path)}
                                className="caliber-pressable inline-flex h-7 w-7 cursor-pointer items-center justify-center rounded-lg border border-[var(--border-subtle)] bg-[var(--surface)] text-[var(--ink-secondary)] hover:bg-[var(--surface-hover)] hover:text-[var(--ink-primary)]"
                              >
                                <FolderOpen
                                  aria-hidden="true"
                                  className="h-3.5 w-3.5"
                                />
                              </button>
                            </div>
                          </div>
                        );
                      })}
                    </div>
                  )}
                </div>
              ) : null}

              {reviewTargets.length === 0 &&
              artifacts.length === 0 &&
              !shownScope.projectArtifacts ? (
                <div className="rounded-xl border border-dashed border-[var(--border-default)] bg-[var(--well)]/60 px-4 py-5 text-center text-[0.8125rem] text-[var(--ink-muted)]">
                  {missingLabel ??
                    "No reviewable cache targets or project folders were included in this scan."}
                </div>
              ) : null}
            </section>
          ) : null}

          {/* Tier 3: Space Radar (Strictly Read-Only) */}
          {showRadarSection ? (
            <SpaceRadarSection
              items={spaceRadarItems}
              radarThresholdMb={config.radarThresholdMb}
              radarRan={shownScope.spaceRadar}
              missingLabel={shownScope.spaceRadar ? missingLabel : null}
              onRevealPath={onRevealPath}
            />
          ) : null}
        </div>
      )}

      {/* Scanner Settings */}
      <ScannerSettingsPanel
        config={config}
        savingConfig={savingConfig}
        onSaveConfig={onSaveConfig}
        onProjectRootAdded={() => setIncludeProjectsOverride(true)}
        onProjectRootsEmptied={() => setIncludeProjectsOverride(null)}
      />
    </div>
  );
}
