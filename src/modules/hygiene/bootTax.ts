import type {
  StartupBootTaxSnapshot,
  StartupEntry,
  StartupEntryFootprint,
  StartupRootFootprint,
  StartupSource,
} from "@/shared/ipc";

export interface EnabledBootTaxSummary {
  activeEnabledCount: number;
  restrictedEnabledCount: number;
  totalMemoryBytes: number;
  totalCpuPercent: number;
  cpuReady: boolean;
}

function safeNonNegativeFloat(value: number | null | undefined): number {
  if (
    value === null ||
    value === undefined ||
    !Number.isFinite(value) ||
    value <= 0
  ) {
    return 0;
  }
  return value;
}

/**
 * Computes the Live Always-On Boot-Tax aggregate banner strictly from **enabled**
 * running startup entries, deduplicating shared process-tree roots so RAM and CPU
 * are never double-counted across multiple startup entries for the same app.
 */
export function computeEnabledBootTaxSummary(
  entries: readonly StartupEntry[],
  bootTax: StartupBootTaxSnapshot | null,
): EnabledBootTaxSummary {
  if (!bootTax) {
    return {
      activeEnabledCount: 0,
      restrictedEnabledCount: 0,
      totalMemoryBytes: 0,
      totalCpuPercent: 0,
      cpuReady: false,
    };
  }

  const footprintByEntryId = new Map<string, StartupEntryFootprint>();
  for (const fp of bootTax.footprints) {
    footprintByEntryId.set(fp.entryId, fp);
  }

  const rootByPid = new Map<number, StartupRootFootprint>();
  for (const root of bootTax.uniqueRoots) {
    rootByPid.set(root.pid, root);
  }

  let activeEnabledCount = 0;
  let restrictedEnabledCount = 0;
  const matchedRootPids = new Set<number>();

  for (const entry of entries) {
    if (!entry.enabled) continue;
    const fp = footprintByEntryId.get(entry.id);
    if (!fp) continue;
    activeEnabledCount += 1;
    if (fp.accessLimited) {
      restrictedEnabledCount += 1;
    }
    for (const rootPid of fp.matchedRootPids) {
      matchedRootPids.add(rootPid);
    }
  }

  let totalMemoryBytes = 0;
  let rawCpuPercent = 0;
  for (const rootPid of matchedRootPids) {
    const root = rootByPid.get(rootPid);
    if (!root) continue;
    totalMemoryBytes += safeNonNegativeFloat(root.memoryBytes);
    rawCpuPercent += safeNonNegativeFloat(root.cpuUsagePercent);
  }

  return {
    activeEnabledCount,
    restrictedEnabledCount,
    totalMemoryBytes,
    totalCpuPercent: Math.min(100, rawCpuPercent),
    cpuReady: bootTax.cpuReady,
  };
}

export function formatStartupSourceLabel(source: StartupSource): string {
  switch (source) {
    case "hkcu_run":
      return "Current User";
    case "user_startup_folder":
      return "Startup Folder";
    case "msix_startup_task":
      return "Windows App";
    case "hklm_run":
      return "All Users";
    case "hklm_run_wow64":
      return "All Users (32-bit)";
    case "common_startup_folder":
      return "All-Users Folder";
  }
}

export function formatCpuPercentNullSafe(
  cpuPercent: number | null | undefined,
): string {
  const safe = Math.min(100, safeNonNegativeFloat(cpuPercent));
  return `${safe.toFixed(1)}%`;
}
