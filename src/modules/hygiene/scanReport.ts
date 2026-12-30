import type {
  CacheScanOptions,
  CacheScanReport,
  HygieneScanProgress,
} from "@/shared/ipc";

/** The optional sections that a report was asked to cover. */
export interface ReportScope {
  projectArtifacts: boolean;
  spaceRadar: boolean;
}

/** What one cleanup was asked to delete. */
export interface CleanedItems {
  targetIds: readonly string[];
  artifactPaths: readonly string[];
}

const EMPTY_REPORT: CacheScanReport = {
  storageOverview: null,
  targets: [],
  projectArtifacts: [],
  spaceRadar: [],
  spaceCoverage: null,
  totalReclaimableBytes: 0,
  totalSafeBytes: 0,
  totalReviewBytes: 0,
  totalActiveArtifactBytes: 0,
  scannedAt: "",
  warnings: [],
  incomplete: true,
  finishedLocations: 0,
  totalLocations: 0,
};

function sumBytes(items: readonly { totalBytes: number | null }[]): number {
  return items.reduce((sum, item) => sum + (item.totalBytes ?? 0), 0);
}

/** Sorts rows and recomputes totals with the same rules as the Rust `run_scan`. */
function finalizeReport(report: CacheScanReport): CacheScanReport {
  const targets = [...report.targets].sort(
    (a, b) =>
      (b.totalBytes ?? 0) - (a.totalBytes ?? 0) || a.name.localeCompare(b.name),
  );
  const projectArtifacts = [...report.projectArtifacts].sort(
    (a, b) => (b.totalBytes ?? 0) - (a.totalBytes ?? 0),
  );
  const unshared = projectArtifacts.filter((a) => !a.sharedStorage);
  const totalSafeBytes = sumBytes(targets.filter((t) => t.tier === "safe"));
  const totalReviewBytes =
    sumBytes(targets.filter((t) => t.tier === "review")) +
    sumBytes(unshared.filter((a) => a.isStale));
  return {
    ...report,
    targets,
    projectArtifacts,
    spaceRadar: [...report.spaceRadar].sort(
      (a, b) => (b.bytes ?? 0) - (a.bytes ?? 0),
    ),
    totalSafeBytes,
    totalReviewBytes,
    totalReclaimableBytes: totalSafeBytes + totalReviewBytes,
    totalActiveArtifactBytes: sumBytes(unshared.filter((a) => !a.isStale)),
  };
}

/** Adds `next` and keeps the `previous` rows that it does not replace. */
function updateRows<Row>(
  previous: readonly Row[],
  next: readonly Row[],
  keyOf: (row: Row) => string,
): Row[] {
  const updated = new Map(next.map((row) => [keyOf(row), row]));
  return [
    ...previous.filter((row) => !updated.has(keyOf(row))),
    ...updated.values(),
  ];
}

export function hasScanRows(report: CacheScanReport): boolean {
  return (
    report.targets.length > 0 ||
    report.projectArtifacts.length > 0 ||
    report.spaceRadar.length > 0
  );
}

/**
 * Applies a scan that covered only part of Hygiene, or that was cancelled, and keeps every result
 * it did not cover.
 */
export function mergeScanReport(
  previous: CacheScanReport,
  next: CacheScanReport,
  options: CacheScanOptions,
  previousScope: ReportScope,
): CacheScanReport {
  const { includeProjectArtifacts, includeSpaceRadar } = options;
  const allTargets = options.targetIds === null && !next.incomplete;
  const coversNewSection =
    (includeProjectArtifacts && !previousScope.projectArtifacts) ||
    (includeSpaceRadar && !previousScope.spaceRadar);
  const coversPreviousReport =
    options.targetIds === null &&
    (includeProjectArtifacts || !previousScope.projectArtifacts) &&
    (includeSpaceRadar || !previousScope.spaceRadar);

  return finalizeReport({
    ...next,
    targets: allTargets
      ? next.targets
      : updateRows(previous.targets, next.targets, (t) => t.id),
    projectArtifacts:
      includeProjectArtifacts && !next.incomplete
        ? next.projectArtifacts
        : updateRows(
            previous.projectArtifacts,
            next.projectArtifacts,
            (a) => a.path,
          ),
    spaceRadar:
      includeSpaceRadar && !next.incomplete
        ? next.spaceRadar
        : updateRows(previous.spaceRadar, next.spaceRadar, (item) => item.id),
    spaceCoverage: next.incomplete
      ? (previous.spaceCoverage ?? next.spaceCoverage)
      : (next.spaceCoverage ?? previous.spaceCoverage),
    warnings: [...new Set([...previous.warnings, ...next.warnings])],
    // Older sizes still count as measured. Only locations without any size are missing.
    incomplete: next.incomplete
      ? previous.incomplete || coversNewSection
      : previous.incomplete && !coversPreviousReport,
  });
}

/** Collects the rows of a running scan. */
export function appendScanRows(
  current: CacheScanReport | null,
  progress: HygieneScanProgress,
): CacheScanReport | null {
  const base = current ?? EMPTY_REPORT;
  const { targets, projectArtifacts, spaceRadar } = progress;
  if (
    targets.length === 0 &&
    projectArtifacts.length === 0 &&
    spaceRadar.length === 0
  ) {
    return current;
  }
  return finalizeReport({
    ...base,
    targets: updateRows(base.targets, targets, (t) => t.id),
    projectArtifacts: updateRows(
      base.projectArtifacts,
      projectArtifacts,
      (a) => a.path,
    ),
    spaceRadar: updateRows(base.spaceRadar, spaceRadar, (item) => item.id),
  });
}

/** Drops fully cleaned items so their old sizes do not stay visible until the rescan ends. */
export function markItemsCleaned(
  report: CacheScanReport,
  targetIds: readonly string[],
  artifactPaths: readonly string[],
): CacheScanReport {
  const cleanedIds = new Set(targetIds);
  const cleanedPaths = new Set(artifactPaths);
  return finalizeReport({
    ...report,
    targets: report.targets.map((t) =>
      cleanedIds.has(t.id)
        ? { ...t, fileCount: 0, totalBytes: 0, topEntries: [] }
        : t,
    ),
    projectArtifacts: report.projectArtifacts.filter(
      (a) => !cleanedPaths.has(a.path),
    ),
  });
}

/**
 * Drops `cleaned` rows that `next` did not measure again, because their sizes in `previous` are
 * from before the cleanup.
 */
export function dropOutdatedRows(
  previous: CacheScanReport,
  next: CacheScanReport,
  cleaned: CleanedItems,
): CacheScanReport {
  const outdatedIds = new Set(cleaned.targetIds);
  for (const target of next.targets) outdatedIds.delete(target.id);
  const outdatedPaths = new Set(cleaned.artifactPaths);
  for (const artifact of next.projectArtifacts) {
    outdatedPaths.delete(artifact.path);
  }

  const targets = previous.targets.filter((t) => !outdatedIds.has(t.id));
  const projectArtifacts = previous.projectArtifacts.filter(
    (a) => !outdatedPaths.has(a.path),
  );
  if (
    targets.length === previous.targets.length &&
    projectArtifacts.length === previous.projectArtifacts.length
  ) {
    return previous;
  }
  return finalizeReport({
    ...previous,
    targets,
    projectArtifacts,
    incomplete: true,
  });
}
