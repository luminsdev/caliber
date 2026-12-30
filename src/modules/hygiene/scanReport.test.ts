import { describe, expect, it } from "vitest";
import type {
  CacheScanReport,
  CacheTargetSummary,
  ProjectArtifactSummary,
} from "@/shared/ipc";
import {
  appendScanRows,
  dropOutdatedRows,
  markItemsCleaned,
  mergeScanReport,
} from "./scanReport";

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
    artifact("shared", 5_000, { sharedStorage: true }),
    artifact("stale", 40),
    artifact("active", 7, { isStale: false }),
  ],
  spaceRadar: [
    {
      id: "radar:a",
      name: "a",
      path: "C:\\a",
      isFolder: true,
      bytes: 900,
      fileCount: 1,
      kind: "app_data",
      reason: "",
      recommendedCommand: null,
      daysSinceModified: 0,
      truncated: false,
      earlier: null,
    },
  ],
  spaceCoverage: null,
  totalReclaimableBytes: 640,
  totalSafeBytes: 400,
  totalReviewBytes: 240,
  totalActiveArtifactBytes: 7,
  scannedAt: "2026-12-30T01:00:00Z",
  warnings: ["Skipped root"],
  incomplete: false,
  finishedLocations: 7,
  totalLocations: 7,
};

const fullScope = { projectArtifacts: true, spaceRadar: true };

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
      fullScope,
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
      fullScope,
    );

    expect(merged.targets.map((t) => t.id)).toEqual(["npm"]);
    expect(merged.projectArtifacts).toEqual([]);
    expect(merged.spaceRadar).toEqual(previous.spaceRadar);
    expect(merged.totalReclaimableBytes).toBe(50);
  });
});

describe("mergeScanReport for what Space Radar left out", () => {
  const coverage = (unreadableFolderCount: number) => ({
    skipped: [],
    unreadableFolderCount,
  });
  const merge = (
    before: CacheScanReport["spaceCoverage"],
    next: Partial<CacheScanReport>,
  ) =>
    mergeScanReport(
      { ...previous, spaceCoverage: before },
      partial(next),
      {
        targetIds: null,
        includeProjectArtifacts: false,
        includeSpaceRadar: true,
      },
      fullScope,
    ).spaceCoverage;

  it("follows the last scan that measured everything", () => {
    expect(merge(coverage(1), { spaceCoverage: coverage(2) })).toEqual(
      coverage(2),
    );
    // A scan without Space Radar says nothing about it.
    expect(merge(coverage(1), { spaceCoverage: null })).toEqual(coverage(1));
    // A cancelled scan did not reach every folder.
    expect(
      merge(coverage(1), { spaceCoverage: coverage(0), incomplete: true }),
    ).toEqual(coverage(1));
    expect(
      merge(null, { spaceCoverage: coverage(0), incomplete: true }),
    ).toEqual(coverage(0));
  });
});

describe("mergeScanReport after a cancelled scan", () => {
  const everything = {
    targetIds: null,
    includeProjectArtifacts: true,
    includeSpaceRadar: true,
  };

  it("updates finished rows and keeps earlier sizes for the rest", () => {
    const merged = mergeScanReport(
      previous,
      partial({
        incomplete: true,
        targets: [target("npm", "safe", 50)],
        projectArtifacts: [artifact("stale", 4_000), artifact("new", 1)],
      }),
      everything,
      fullScope,
    );

    expect(merged.targets.map((t) => [t.id, t.totalBytes])).toEqual([
      ["nuget", 200],
      ["cargo", 100],
      ["npm", 50],
    ]);
    expect(
      merged.projectArtifacts.map((a) => [a.path, a.totalBytes]),
    ).toEqual([
      ["shared", 5_000],
      ["stale", 4_000],
      ["active", 7],
      ["new", 1],
    ]);
    expect(merged.spaceRadar).toEqual(previous.spaceRadar);
    expect(merged.totalReclaimableBytes).toBe(150 + 200 + 4_001);
  });

  it.each([
    ["covers known sections again", fullScope, false, false],
    [
      "added a section",
      { projectArtifacts: true, spaceRadar: false },
      false,
      true,
    ],
    ["follows an incomplete report", fullScope, true, true],
  ])(
    "reports missing locations only when the scan %s",
    (_label, previousScope, previousIncomplete, expected) => {
      expect(
        mergeScanReport(
          { ...previous, incomplete: previousIncomplete },
          partial({ incomplete: true }),
          everything,
          previousScope,
        ).incomplete,
      ).toBe(expected);
    },
  );

  it.each([
    ["the whole report", everything, false],
    ["one cache", { ...everything, targetIds: ["npm"] }, true],
    ["fewer sections", { ...everything, includeSpaceRadar: false }, true],
  ])(
    "stays incomplete until a finished scan covers it: %s",
    (_label, options, expected) => {
      expect(
        mergeScanReport(
          { ...previous, incomplete: true },
          partial({}),
          options,
          fullScope,
        ).incomplete,
      ).toBe(expected);
    },
  );
});

describe("appendScanRows", () => {
  const progress = {
    scanId: "scan",
    finishedLocations: 1,
    totalLocations: 3,
    scannedItems: 10,
    measuredBytes: 10,
    currentLocation: "npm",
    targets: [],
    projectArtifacts: [],
    spaceRadar: [],
  };

  it("collects rows in size order without repeating one", () => {
    expect(appendScanRows(null, progress)).toBeNull();
    const first = appendScanRows(null, {
      ...progress,
      targets: [target("npm", "safe", 10)],
    });
    const second = appendScanRows(first, {
      ...progress,
      targets: [target("cargo", "safe", 20), target("npm", "safe", 10)],
    });
    expect(second?.targets.map((t) => t.id)).toEqual(["cargo", "npm"]);
    expect(second).toMatchObject({ totalSafeBytes: 30, incomplete: true });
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

describe("dropOutdatedRows", () => {
  const cleaned = { targetIds: ["npm", "cargo"], artifactPaths: ["stale"] };

  it("drops cleaned rows that were not measured again and marks the gap", () => {
    const next = partial({ incomplete: true, targets: [target("npm", "safe", 9)] });

    const result = dropOutdatedRows(previous, next, cleaned);

    expect(result.targets.map((t) => t.id)).toEqual(["npm", "nuget"]);
    expect(result.projectArtifacts.map((a) => a.path)).toEqual([
      "shared",
      "active",
    ]);
    expect(result).toMatchObject({
      incomplete: true,
      totalSafeBytes: 300,
      totalReviewBytes: 200,
      spaceRadar: previous.spaceRadar,
    });
  });

  it("returns the same report when every cleaned row was measured again", () => {
    const next = partial({
      incomplete: true,
      targets: [target("npm", "safe", 9), target("cargo", "safe", 0)],
      projectArtifacts: [artifact("stale", 1)],
    });

    expect(dropOutdatedRows(previous, next, cleaned)).toBe(previous);
  });
});
