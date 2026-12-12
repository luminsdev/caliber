import { describe, expect, it } from "vitest";
import type { StartupBootTaxSnapshot, StartupEntry } from "@/shared/ipc";
import {
  computeEnabledBootTaxSummary,
  formatCpuPercentNullSafe,
  formatStartupSourceLabel,
} from "./bootTax";

function makeEntry(overrides: Partial<StartupEntry> & { id: string }): StartupEntry {
  return {
    name: overrides.id,
    command: "C:\\Apps\\app.exe",
    location: "Current User",
    source: "hkcu_run",
    enabled: true,
    canModify: true,
    readOnlyKind: null,
    readOnlyReason: null,
    packageFamilyName: null,
    ...overrides,
  };
}

describe("bootTax helpers", () => {
  it("sums only enabled running entries and updates reactively when toggled off", () => {
    const entries: StartupEntry[] = [
      makeEntry({ id: "hkcu:app1", name: "App 1", enabled: true }),
      makeEntry({ id: "hkcu:app2", name: "App 2", enabled: true }),
      makeEntry({ id: "hkcu:idle", name: "Idle App", enabled: true }),
    ];
    const bootTax: StartupBootTaxSnapshot = {
      cpuReady: true,
      footprints: [
        {
          entryId: "hkcu:app1",
          primaryPid: 100,
          primaryProcessName: "app1.exe",
          matchedRootPids: [100],
          processCount: 2,
          memoryBytes: 200 * 1024 * 1024,
          cpuUsagePercent: 1.5,
          accessLimited: false,
        },
        {
          entryId: "hkcu:app2",
          primaryPid: 200,
          primaryProcessName: "app2.exe",
          matchedRootPids: [200],
          processCount: 1,
          memoryBytes: 300 * 1024 * 1024,
          cpuUsagePercent: 2.2,
          accessLimited: false,
        },
      ],
      uniqueRoots: [
        {
          pid: 100,
          memoryBytes: 200 * 1024 * 1024,
          cpuUsagePercent: 1.5,
          accessLimited: false,
        },
        {
          pid: 200,
          memoryBytes: 300 * 1024 * 1024,
          cpuUsagePercent: 2.2,
          accessLimited: false,
        },
      ],
      capturedAt: "2026-12-12T00:00:00Z",
    };

    const initial = computeEnabledBootTaxSummary(entries, bootTax);
    expect(initial.activeEnabledCount).toBe(2);
    expect(initial.restrictedEnabledCount).toBe(0);
    expect(initial.totalMemoryBytes).toBe(500 * 1024 * 1024);
    expect(initial.totalCpuPercent).toBeCloseTo(3.7, 2);
    expect(initial.cpuReady).toBe(true);
    expect(initial.hasSharedRoots).toBe(false);
    expect(initial.contributors.map((c) => c.entry.id)).toEqual([
      "hkcu:app2",
      "hkcu:app1",
    ]);

    // Toggle App 2 off -> drops immediately without re-fetching.
    const afterToggle = computeEnabledBootTaxSummary(
      entries.map((e) => (e.id === "hkcu:app2" ? { ...e, enabled: false } : e)),
      bootTax,
    );
    expect(afterToggle.activeEnabledCount).toBe(1);
    expect(afterToggle.totalMemoryBytes).toBe(200 * 1024 * 1024);
    expect(afterToggle.totalCpuPercent).toBeCloseTo(1.5, 2);
    expect(afterToggle.contributors.map((c) => c.entry.id)).toEqual([
      "hkcu:app1",
    ]);
  });

  it("deduplicates shared root PIDs across multiple enabled startup entries", () => {
    const entries: StartupEntry[] = [
      makeEntry({
        id: "msix:spotify/task1",
        name: "Spotify",
        source: "msix_startup_task",
        enabled: true,
      }),
      makeEntry({
        id: "msix:spotify/task2",
        name: "Spotify (Launcher)",
        source: "msix_startup_task",
        enabled: true,
      }),
    ];
    const bootTax: StartupBootTaxSnapshot = {
      cpuReady: true,
      footprints: [
        {
          entryId: "msix:spotify/task1",
          primaryPid: 500,
          primaryProcessName: "Spotify.exe",
          matchedRootPids: [500],
          processCount: 4,
          memoryBytes: 350 * 1024 * 1024,
          cpuUsagePercent: 1.4,
          accessLimited: false,
        },
        {
          entryId: "msix:spotify/task2",
          primaryPid: 500,
          primaryProcessName: "Spotify.exe",
          matchedRootPids: [500],
          processCount: 4,
          memoryBytes: 350 * 1024 * 1024,
          cpuUsagePercent: 1.4,
          accessLimited: false,
        },
      ],
      uniqueRoots: [
        {
          pid: 500,
          memoryBytes: 350 * 1024 * 1024,
          cpuUsagePercent: 1.4,
          accessLimited: false,
        },
      ],
      capturedAt: "2026-12-12T00:00:00Z",
    };

    const summary = computeEnabledBootTaxSummary(entries, bootTax);
    expect(summary.activeEnabledCount).toBe(2);
    expect(summary.totalMemoryBytes).toBe(350 * 1024 * 1024);
    expect(summary.totalCpuPercent).toBeCloseTo(1.4, 2);
    expect(summary.hasSharedRoots).toBe(true);
    expect(summary.contributors.map((c) => c.entry.name)).toEqual([
      "Spotify",
      "Spotify (Launcher)",
    ]);
  });

  it("tracks restrictedEnabledCount and handles null/NaN/overflow floats safely", () => {
    const entries: StartupEntry[] = [
      makeEntry({
        id: "hklm:defender",
        name: "SecurityHealth",
        source: "hklm_run",
        enabled: true,
        canModify: false,
        readOnlyKind: "admin_required",
      }),
      makeEntry({ id: "hkcu:heavy1", enabled: true }),
      makeEntry({ id: "hkcu:heavy2", enabled: true }),
    ];
    const bootTax: StartupBootTaxSnapshot = {
      cpuReady: true,
      footprints: [
        {
          entryId: "hklm:defender",
          primaryPid: 400,
          primaryProcessName: "SecurityHealthSystray.exe",
          matchedRootPids: [400],
          processCount: 1,
          memoryBytes: null,
          cpuUsagePercent: null,
          accessLimited: true,
        },
        {
          entryId: "hkcu:heavy1",
          primaryPid: 401,
          primaryProcessName: "heavy1.exe",
          matchedRootPids: [401],
          processCount: 1,
          memoryBytes: Number.NaN,
          cpuUsagePercent: 70,
          accessLimited: false,
        },
        {
          entryId: "hkcu:heavy2",
          primaryPid: 402,
          primaryProcessName: "heavy2.exe",
          matchedRootPids: [402],
          processCount: 1,
          memoryBytes: -50,
          cpuUsagePercent: 60,
          accessLimited: false,
        },
      ],
      uniqueRoots: [
        { pid: 400, memoryBytes: null, cpuUsagePercent: null, accessLimited: true },
        { pid: 401, memoryBytes: Number.NaN, cpuUsagePercent: 70, accessLimited: false },
        { pid: 402, memoryBytes: -50, cpuUsagePercent: 60, accessLimited: false },
      ],
      capturedAt: "2026-12-12T00:00:00Z",
    };

    const summary = computeEnabledBootTaxSummary(entries, bootTax);
    expect(summary.activeEnabledCount).toBe(3);
    expect(summary.restrictedEnabledCount).toBe(1);
    expect(summary.totalMemoryBytes).toBe(0);
    expect(summary.totalCpuPercent).toBe(100);
  });

  it("formats all 6 StartupSource variants cleanly without Win32 jargon", () => {
    expect(formatStartupSourceLabel("hkcu_run")).toBe("Current User");
    expect(formatStartupSourceLabel("user_startup_folder")).toBe("Startup Folder");
    expect(formatStartupSourceLabel("msix_startup_task")).toBe("Windows App");
    expect(formatStartupSourceLabel("hklm_run")).toBe("All Users");
    expect(formatStartupSourceLabel("hklm_run_wow64")).toBe("All Users (32-bit)");
    expect(formatStartupSourceLabel("common_startup_folder")).toBe("All-Users Folder");
  });

  it("formats CPU percentages null-safely", () => {
    expect(formatCpuPercentNullSafe(1.46)).toBe("1.5%");
    expect(formatCpuPercentNullSafe(null)).toBe("0.0%");
    expect(formatCpuPercentNullSafe(undefined)).toBe("0.0%");
    expect(formatCpuPercentNullSafe(Number.NaN)).toBe("0.0%");
    expect(formatCpuPercentNullSafe(140)).toBe("100.0%");
    expect(formatCpuPercentNullSafe(-5)).toBe("0.0%");
  });
});
