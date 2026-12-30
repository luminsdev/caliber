import type { CacheScanOptions, CacheScanReport } from "@/shared/ipc";

function sumBytes(items: readonly { totalBytes: number | null }[]): number {
  return items.reduce((sum, item) => sum + (item.totalBytes ?? 0), 0);
}

/** Sorts targets and recomputes totals with the same rules as the Rust `scan_caches`. */
function finalizeReport(report: CacheScanReport): CacheScanReport {
  const targets = [...report.targets].sort(
    (a, b) =>
      (b.totalBytes ?? 0) - (a.totalBytes ?? 0) || a.name.localeCompare(b.name),
  );
  const unshared = report.projectArtifacts.filter((a) => !a.sharedStorage);
  const totalSafeBytes = sumBytes(targets.filter((t) => t.tier === "safe"));
  const totalReviewBytes =
    sumBytes(targets.filter((t) => t.tier === "review")) +
    sumBytes(unshared.filter((a) => a.isStale));
  return {
    ...report,
    targets,
    totalSafeBytes,
    totalReviewBytes,
    totalReclaimableBytes: totalSafeBytes + totalReviewBytes,
    totalActiveArtifactBytes: sumBytes(unshared.filter((a) => !a.isStale)),
  };
}

/** Applies a scan that covered only part of Hygiene and keeps every result it did not cover. */
export function mergeScanReport(
  previous: CacheScanReport,
  next: CacheScanReport,
  options: CacheScanOptions,
): CacheScanReport {
  const scannedIds = new Set(next.targets.map((t) => t.id));
  return finalizeReport({
    ...next,
    targets:
      options.targetIds === null
        ? next.targets
        : [
            ...previous.targets.filter((t) => !scannedIds.has(t.id)),
            ...next.targets,
          ],
    projectArtifacts: options.includeProjectArtifacts
      ? next.projectArtifacts
      : previous.projectArtifacts,
    spaceRadar: options.includeSpaceRadar
      ? next.spaceRadar
      : previous.spaceRadar,
    warnings: [...new Set([...previous.warnings, ...next.warnings])],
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
