import { useState } from "react";
import {
  AlertTriangle,
  ChevronDown,
  ChevronRight,
  ExternalLink,
  FolderOpen,
  Lock,
} from "lucide-react";
import { formatBytes, formatLocalTime } from "@/shared/format";
import type {
  CleanCachesResult,
  DriveStorageOverview,
  HygieneConfig,
  ProjectArtifactKind,
  ProjectArtifactSummary,
} from "@/shared/ipc";
import {
  SegmentedControl,
  type SegmentedOption,
} from "@/shared/ui/SegmentedControl";
import { cn } from "@/shared/ui/cn";
import { CacheTargetRow } from "./CacheTargetRow";
import type { CleanConfirmSummary } from "./CleanConfirmDialog";
import { ProjectFolderPrompt } from "./ProjectFolderPrompt";
import { ScanNotices } from "./ScanNotices";
import { ScannerSettingsPanel } from "./ScannerSettingsPanel";
import { ScanSkeleton } from "./ScanSkeleton";
import { ScanToolbar } from "./ScanToolbar";
import { SelectionBar } from "./SelectionBar";
import type { SectionScan } from "./useHygieneState";

export type CacheTierFilter = "all" | "safe" | "review";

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
/** Bytes that deleting the folder can free. Files shared through hard links stay on disk. */
function reclaimableArtifactBytes(
  artifacts: readonly ProjectArtifactSummary[],
): number {
  return artifacts.reduce(
    (sum, a) => sum + (a.sharedStorage ? 0 : (a.totalBytes ?? 0)),
    0,
  );
}

export interface CleanUpTabProps {
  config: HygieneConfig;
  scan: SectionScan;
  /** The shown rows cover project folders, or will once the running scan ends. */
  projectsCovered: boolean;
  lastIncludeProjects: boolean;
  storageOverview: DriveStorageOverview | null;
  cleaning: boolean;
  /** A cleanup is running without its dialog, because the user left Hygiene and came back. */
  cleaningInBackground: boolean;
  savingConfig: boolean;
  lastCleanResult: CleanCachesResult | null;
  tierFilter: CacheTierFilter;
  selectedTargetIds: string[];
  selectedArtifacts: string[];
  onTierFilterChange: (filter: CacheTierFilter) => void;
  onOpenRecycleBin: () => void;
  onRevealPath: (path: string) => void;
  onToggleTarget: (id: string) => void;
  onToggleArtifact: (path: string) => void;
  onToggleAllSafe: (safeTargetIds: string[]) => void;
  onClearSelection: () => void;
  onPruneSelectedArtifacts: (allowedPaths: Set<string>) => void;
  onScan: (includeProjects: boolean) => void;
  onCancelScan: () => void;
  onRequestClean: (summary: CleanConfirmSummary) => void;
  onSaveConfig: (config: HygieneConfig) => Promise<boolean>;
  onInspectLockedPaths?: (paths: string[]) => void;
}

/** Finds and deletes caches and build folders. The only tab that can delete. */
export function CleanUpTab({
  config,
  scan,
  projectsCovered,
  lastIncludeProjects,
  storageOverview,
  cleaning,
  cleaningInBackground,
  savingConfig,
  lastCleanResult,
  tierFilter,
  selectedTargetIds,
  selectedArtifacts,
  onTierFilterChange,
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
}: CleanUpTabProps) {
  const { report: scanReport, live, scanning } = scan;
  const [prevIncludeProjects, setPrevIncludeProjects] =
    useState(lastIncludeProjects);
  const [includeProjectsOverride, setIncludeProjectsOverride] = useState<
    boolean | null
  >(null);
  const [showEmptySafe, setShowEmptySafe] = useState(false);
  const [showEmptyReview, setShowEmptyReview] = useState(false);
  const [showAllArtifacts, setShowAllArtifacts] = useState(false);

  // A ticked but not yet scanned choice stays until a scan really changes that part of the scope.
  if (lastIncludeProjects !== prevIncludeProjects) {
    setPrevIncludeProjects(lastIncludeProjects);
    setIncludeProjectsOverride(null);
  }

  const hasProjectRoots = config.projectScanRoots.length > 0;
  const includeProjects =
    hasProjectRoots &&
    (includeProjectsOverride ??
      (scanReport !== null && !live ? lastIncludeProjects : true));

  // While locations are missing, an empty section does not mean that nothing was found.
  const missingLabel = live
    ? "Still measuring..."
    : scanReport?.incomplete
      ? "Not measured before the scan was cancelled."
      : null;

  const targets = scanReport?.targets ?? [];
  const artifacts = scanReport?.projectArtifacts ?? [];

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
  const tierFilterOptions: readonly SegmentedOption<CacheTierFilter>[] = [
    { value: "all", label: "All" },
    { value: "safe", label: "Safe", hint: formatBytes(safeTotalBytes) },
    { value: "review", label: "Review", hint: formatBytes(visibleReviewBytes) },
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

  const hiddenSelectedCount =
    validSelectedTargets.filter((t) =>
      t.tier === "safe" ? !showSafeSection : !showReviewSection,
    ).length + (showReviewSection ? 0 : validSelectedArtifacts.length);

  const handleRequestClean = () =>
    onRequestClean({
      targetIds: validSelectedTargets.map((t) => t.id),
      targetNames: validSelectedTargets.map((t) => t.name),
      artifactPaths: validSelectedArtifacts.map((a) => a.path),
      activeArtifactCount: selectedActiveArtifacts.length,
      activeArtifactPaths: selectedActiveArtifacts.map((a) => a.path),
      sharedArtifactPaths: selectedSharedArtifacts.map((a) => a.path),
      suggestPnpmPrune: selectedSharedArtifacts.some(
        (a) => a.kind === "node_modules",
      ),
      estimatedBytes: selectedBytes,
    });

  const handleAddProjectRoot = async (path: string) => {
    const saved = await onSaveConfig({ ...config, projectScanRoots: [path] });
    if (saved) setIncludeProjectsOverride(true);
  };

  return (
    <div className="space-y-5">
      <ScanToolbar
        scan={scan}
        label="Scan Caches"
        busyLabel="Scanning..."
        disabled={cleaning}
        onScan={() => onScan(includeProjects)}
        onCancel={onCancelScan}
        options={
          hasProjectRoots ? (
            <label className="inline-flex cursor-pointer items-center gap-2 text-[var(--ink-secondary)]">
              <input
                type="checkbox"
                checked={includeProjects}
                disabled={scanning || cleaning}
                onChange={(event) =>
                  setIncludeProjectsOverride(event.target.checked)
                }
                className="caliber-check"
              />
              Project folders
            </label>
          ) : null
        }
      >
        {storageOverview ? (
          <>
            <span className="tabular-nums">
              {formatBytes(storageOverview.freeBytes)} free on{" "}
              {storageOverview.driveRoot}
            </span>
            <button
              type="button"
              aria-label="Open Recycle Bin"
              onClick={onOpenRecycleBin}
              className="inline-flex cursor-pointer items-center gap-1.5 rounded-md tabular-nums text-[var(--ink-secondary)] underline decoration-[var(--border-strong)] underline-offset-4 hover:text-[var(--ink-primary)]"
            >
              Recycle Bin {formatBytes(storageOverview.recycleBinBytes)}
              <ExternalLink aria-hidden="true" className="h-3.5 w-3.5" />
            </button>
          </>
        ) : null}
      </ScanToolbar>

      {cleaningInBackground ? (
        <p
          role="status"
          className="text-[0.875rem] text-[var(--ink-secondary)]"
        >
          Cleanup is still running...
        </p>
      ) : null}

      {hasProjectRoots ? null : (
        <ProjectFolderPrompt
          disabled={savingConfig || cleaning}
          onAdd={(path) => void handleAddProjectRoot(path)}
        />
      )}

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
            className="space-y-2 caliber-notice px-4 py-3 text-[0.875rem]"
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
                  <Lock aria-hidden="true" className="h-3.5 w-3.5" />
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
                        className="shrink-0 cursor-pointer rounded bg-[var(--fill)] px-1.5 py-0.5 font-sans text-xs font-medium text-[var(--ink-primary)] hover:bg-[var(--fill-hover)]"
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
        <ScanSkeleton label="Scanning caches" />
      ) : !scanReport ? (
        <div
          className={cn(
            "border-b border-[var(--border-subtle)] px-6 py-12 text-center",
            // The project folder prompt above already ends in a rule.
            hasProjectRoots && "border-t",
          )}
        >
          <p className="text-[1.125rem] font-semibold tracking-[-0.01em] text-[var(--ink-primary)]">
            Nothing is deleted by a scan
          </p>
          <p className="mx-auto mt-1 max-w-[56ch] text-[0.875rem] text-[var(--ink-muted)]">
            Caliber measures caches first. You then choose what to clean, and it
            goes to the Recycle Bin unless you decide otherwise.
          </p>
        </div>
      ) : (
        <div className="space-y-5" aria-busy={live}>
          <ScanNotices {...scan} />

          <div className="flex flex-wrap items-center justify-between gap-3">
            <SegmentedControl
              options={tierFilterOptions}
              value={tierFilter}
              ariaLabel="Cache tier filter"
              onChange={onTierFilterChange}
              className="w-full tabular-nums @2xl:w-auto"
            />
            {scanReport.scannedAt ? (
              <span className="text-[0.875rem] tabular-nums text-[var(--ink-muted)]">
                Scanned {formatLocalTime(scanReport.scannedAt)}
              </span>
            ) : null}
          </div>

          {/* Tier 1: Safe Cleanup */}
          {showSafeSection ? (
            <section aria-labelledby="tier-safe-heading" className="space-y-2">
              <div className="flex flex-wrap items-baseline justify-between gap-2">
                <div className="flex flex-wrap items-baseline gap-2">
                  <h2
                    id="tier-safe-heading"
                    className="text-[1rem] font-semibold text-[var(--ink-primary)]"
                  >
                    Safe Cleanup
                  </h2>
                  <span className="text-[0.875rem] text-[var(--ink-muted)]">
                    Rebuilt automatically on next use
                  </span>
                </div>
                <div className="flex items-baseline gap-3 text-[0.875rem]">
                  <button
                    type="button"
                    disabled={
                      scanning || cleaning || populatedSafeTargets.length === 0
                    }
                    onClick={() =>
                      onToggleAllSafe(populatedSafeTargets.map((t) => t.id))
                    }
                    className="cursor-pointer rounded-md font-medium text-[var(--accent)] underline decoration-[var(--accent-border)] underline-offset-4 hover:decoration-[var(--accent)] disabled:cursor-not-allowed disabled:text-[var(--ink-muted)] disabled:no-underline"
                  >
                    {allSafeSelected ? "Deselect Safe" : "Select All Safe"}
                  </button>
                  <span className="text-[0.9375rem] font-semibold tabular-nums text-[var(--signal-ok)]">
                    {formatBytes(safeTotalBytes)}
                  </span>
                </div>
              </div>

              <div className="caliber-ledger">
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
                  <p className="px-4 py-4 text-[0.875rem] text-[var(--ink-muted)]">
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
                      className="flex w-full cursor-pointer items-center gap-2 bg-[var(--fill)] px-4 py-2.5 text-left text-[0.875rem] tabular-nums text-[var(--ink-muted)] hover:bg-[var(--fill)] hover:text-[var(--ink-secondary)]"
                    >
                      {showEmptySafe ? (
                        <ChevronDown aria-hidden="true" className="h-4 w-4" />
                      ) : (
                        <ChevronRight aria-hidden="true" className="h-4 w-4" />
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
                    className="text-[1rem] font-semibold text-[var(--ink-primary)]"
                  >
                    Review Before Cleaning
                  </h2>
                  <span className="text-[0.875rem] text-[var(--ink-muted)]">
                    May require re-downloading packages or rebuilding projects
                  </span>
                </div>
                <span className="text-[0.9375rem] font-semibold tabular-nums text-[var(--signal-warn)]">
                  {formatBytes(visibleReviewBytes)}
                </span>
              </div>

              {reviewTargets.length > 0 ? (
                <div className="caliber-ledger">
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
                        className="flex w-full cursor-pointer items-center gap-2 bg-[var(--fill)] px-4 py-2.5 text-left text-[0.875rem] tabular-nums text-[var(--ink-muted)] hover:bg-[var(--fill)] hover:text-[var(--ink-secondary)]"
                      >
                        {showEmptyReview ? (
                          <ChevronDown
                            aria-hidden="true"
                            className="h-4 w-4"
                          />
                        ) : (
                          <ChevronRight
                            aria-hidden="true"
                            className="h-4 w-4"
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
              {artifacts.length > 0 || projectsCovered ? (
                <div className="space-y-2">
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <div className="flex flex-wrap items-baseline gap-2">
                      <h3 className="text-[0.875rem] font-semibold text-[var(--ink-secondary)]">
                        Project Artifacts
                      </h3>
                      <span className="text-xs tabular-nums text-[var(--ink-muted)]">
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
                    <div className="rounded-xl border border-[var(--border-subtle)] bg-[var(--group)] px-4 py-5 text-center text-[0.875rem] text-[var(--ink-muted)]">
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
                    <div className="caliber-ledger">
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
                                className="caliber-check mt-0.5"
                              />
                              <div className="min-w-0 space-y-0.5">
                                <div className="flex flex-wrap items-center gap-1.5">
                                  <span className="text-[0.9375rem] font-medium text-[var(--ink-primary)]">
                                    {artifact.projectName}
                                  </span>
                                  <span className="rounded-md bg-[var(--fill)] px-1.5 py-0.5 font-mono text-xs text-[var(--ink-secondary)]">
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
                                <p
                                  className={cn(
                                    "text-[1rem] font-semibold tabular-nums",
                                    selectedArtifacts.includes(artifact.path)
                                      ? "text-[var(--accent)]"
                                      : "text-[var(--ink-primary)]",
                                  )}
                                >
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
                                className="caliber-pressable caliber-btn caliber-btn-icon caliber-btn-quiet caliber-btn-sm"
                              >
                                <FolderOpen
                                  aria-hidden="true"
                                  className="h-4 w-4"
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
              !projectsCovered ? (
                <div className="rounded-xl border border-[var(--border-subtle)] bg-[var(--group)] px-4 py-5 text-center text-[0.875rem] text-[var(--ink-muted)]">
                  {missingLabel ??
                    "No reviewable cache targets or project folders were included in this scan."}
                </div>
              ) : null}
            </section>
          ) : null}

        </div>
      )}

      <ScannerSettingsPanel
        section="cleanUp"
        config={config}
        savingConfig={savingConfig}
        onSaveConfig={onSaveConfig}
        onRootAdded={() => setIncludeProjectsOverride(true)}
      />

      {selectedCount > 0 ? (
        <SelectionBar
          count={selectedCount}
          bytes={selectedBytes}
          hiddenCount={hiddenSelectedCount}
          disabled={scanning || cleaning}
          onClear={onClearSelection}
          onClean={handleRequestClean}
        />
      ) : null}
    </div>
  );
}
