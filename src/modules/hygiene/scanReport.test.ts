import { describe, expect, it } from "vitest";
import type {
  CacheScanReport,
  CacheTargetSummary,
  ProjectArtifactSummary,
} from "@/shared/ipc";
import { markItemsCleaned, mergeScanReport } from "./scanReport";

function target(
  id: string,
  tier: CacheTargetSummary["tier"],
  totalBytes: number,
): CacheTargetSummary {
  return {
    id,
    name: id,
    description: "",
    impact: "",
    tier,
    category: "developer",
    rootPath: `C:\\${id}`,
    exists: true,
    fileCount: 1,
    totalBytes,
    topEntries: [],
    reparseSkippedCount: 0,
    minAgeHours: null,
    skippedRecentCount: 0,
  };
}

function artifact(
  path: string,
  totalBytes: number,
  overrides: Partial<ProjectArtifactSummary> = {},
): ProjectArtifactSummary {
  return {
    path,
    projectName: path,
    kind: "node_modules",
    fileCount: 1,
    totalBytes,
    daysSinceModified: 30,
    isStale: true,
    sharedStorage: false,
    ...overrides,
  };
}

const previous: CacheScanReport = {
  storageOverview: null,
  targets: [
    target("npm", "safe", 300),
    target("nuget", "review", 200),
    target("cargo", "safe", 100),
  ],
  projectArtifacts: [
    artifact("stale", 40),
    artifact("shared", 5_000, { sharedStorage: true }),
    artifact("active", 7, { isStale: false }),
  ],
  spaceRadar: [
    {
      id: "radar:a",
      name: "a",
      path: "C:\\a",
      bytes: 900,
      fileCount: 1,
      kind: "app_data",
      reason: "",
      recommendedCommand: null,
      daysSinceModified: 0,
      truncated: false,
    },
  ],
  totalReclaimableBytes: 640,
  totalSafeBytes: 400,
  totalReviewBytes: 240,
  totalActiveArtifactBytes: 7,
  scannedAt: "2026-12-30T01:00:00Z",
  warnings: ["Skipped root"],
};

function partial(overrides: Partial<CacheScanReport>): CacheScanReport {
  return {
    ...previous,
    targets: [],
    projectArtifacts: [],
    spaceRadar: [],
    warnings: [],
    scannedAt: "2026-12-30T02:00:00Z",
    ...overrides,
  };
}

describe("mergeScanReport", () => {
  it("replaces only the scanned target and recomputes totals", () => {
    const merged = mergeScanReport(
      previous,
      partial({
        targets: [target("cargo", "safe", 1_000)],
        warnings: ["Skipped root", "New warning"],
      }),
      {
        targetIds: ["cargo"],
        includeProjectArtifacts: false,
        includeSpaceRadar: false,
      },
    );

    expect(merged.targets.map((t) => [t.id, t.totalBytes])).toEqual([
      ["cargo", 1_000],
      ["npm", 300],
      ["nuget", 200],
    ]);
    expect(merged.projectArtifacts).toEqual(previous.projectArtifacts);
    expect(merged.spaceRadar).toEqual(previous.spaceRadar);
    expect(merged).toMatchObject({
      totalSafeBytes: 1_300,
      totalReviewBytes: 240,
      totalReclaimableBytes: 1_540,
      totalActiveArtifactBytes: 7,
      warnings: ["Skipped root", "New warning"],
    });
  });

  it("replaces every section that the new scan covered", () => {
    const merged = mergeScanReport(
      previous,
      partial({
        targets: [target("npm", "safe", 50)],
        projectArtifacts: [],
      }),
      {
        targetIds: null,
        includeProjectArtifacts: true,
        includeSpaceRadar: false,
      },
    );

    expect(merged.targets.map((t) => t.id)).toEqual(["npm"]);
    expect(merged.projectArtifacts).toEqual([]);
    expect(merged.spaceRadar).toEqual(previous.spaceRadar);
    expect(merged.totalReclaimableBytes).toBe(50);
  });
});

describe("markItemsCleaned", () => {
  it("empties cleaned caches, drops cleaned folders and keeps the rest", () => {
    const next = markItemsCleaned(previous, ["npm"], ["stale"]);

    expect(next.targets.map((t) => [t.id, t.totalBytes, t.fileCount])).toEqual([
      ["nuget", 200, 1],
      ["cargo", 100, 1],
      ["npm", 0, 0],
    ]);
    expect(next.projectArtifacts.map((a) => a.path)).toEqual([
      "shared",
      "active",
    ]);
    expect(next).toMatchObject({
      totalSafeBytes: 100,
      totalReviewBytes: 200,
      totalReclaimableBytes: 300,
      spaceRadar: previous.spaceRadar,
    });
  });
});
