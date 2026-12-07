import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type {
  CacheScanReport,
  HygieneConfig,
  ModuleStatus,
  StartupSnapshot,
} from "@/shared/ipc";

const mockCommands = vi.hoisted(() => ({
  scanHygieneCaches: vi.fn(),
  cleanHygieneCaches: vi.fn(),
  updateHygieneConfig: vi.fn(),
  listStartupEntries: vi.fn(),
  setStartupEntryEnabled: vi.fn(),
}));

vi.mock("@/shared/ipc", () => ({
  commands: mockCommands,
}));

import { HygieneView } from "./HygieneView";

const runningStatus: ModuleStatus = {
  id: "hygiene",
  name: "Hygiene",
  enabled: true,
  health: { state: "running" },
};

const disabledStatus: ModuleStatus = {
  id: "hygiene",
  name: "Hygiene",
  enabled: false,
  health: { state: "disabled" },
};

const defaultConfig: HygieneConfig = {
  projectScanRoots: ["C:\\Dev"],
  staleDays: 14,
};

const sampleScan: CacheScanReport = {
  targets: [
    {
      id: "cargo_cache",
      name: "Cargo Registry Cache",
      description: "Downloaded Rust crate archives.",
      category: "developer",
      rootPath: "C:\\Users\\Test\\.cargo\\registry\\cache",
      exists: true,
      fileCount: 42,
      totalBytes: 52_428_800,
      samplePaths: [],
      reparseSkippedCount: 0,
    },
  ],
  projectArtifacts: [],
  totalReclaimableBytes: 52_428_800,
  scannedAt: "2026-12-07T14:00:00Z",
  warnings: [],
};

const sampleStartup: StartupSnapshot = {
  entries: [
    {
      id: "hkcu:devhelper",
      name: "DevHelper",
      command: "C:\\Tools\\DevHelper.exe",
      location: "HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run",
      source: "hkcu_run",
      enabled: true,
      canModify: true,
      readOnlyReason: null,
    },
    {
      id: "hklm:securityhealth",
      name: "SecurityHealth",
      command: "C:\\Windows\\System32\\SecurityHealthSystray.exe",
      location: "HKLM\\Software\\Microsoft\\Windows\\CurrentVersion\\Run",
      source: "hklm_run",
      enabled: true,
      canModify: false,
      readOnlyReason: "Requires administrator privileges",
    },
  ],
  readOnlyCount: 1,
  capturedAt: "2026-12-07T14:00:00Z",
};

describe("HygieneView", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mockCommands.listStartupEntries.mockResolvedValue({
      status: "ok",
      data: sampleStartup,
    });
    mockCommands.scanHygieneCaches.mockResolvedValue({
      status: "ok",
      data: sampleScan,
    });
    mockCommands.cleanHygieneCaches.mockResolvedValue({
      status: "ok",
      data: {
        permanent: false,
        deletedCount: 40,
        skippedLockedCount: 2,
        failedCount: 0,
        reclaimedBytes: 50_000_000,
        failures: [
          {
            path: "C:\\Users\\Test\\.cargo\\registry\\cache\\locked.crate",
            reason: "File in use",
            locked: true,
          },
        ],
      },
    });
    mockCommands.setStartupEntryEnabled.mockResolvedValue({
      status: "ok",
      data: { ...sampleStartup.entries[0], enabled: false },
    });
  });

  it("renders disabled zero-cost state without touching IPC", () => {
    const onEnable = vi.fn();
    render(
      <HygieneView
        status={disabledStatus}
        config={defaultConfig}
        onEnable={onEnable}
      />,
    );

    expect(screen.getByText("Hygiene module is disabled")).toBeInTheDocument();
    expect(mockCommands.listStartupEntries).not.toHaveBeenCalled();

    fireEvent.click(screen.getByRole("button", { name: "Enable Hygiene" }));
    expect(onEnable).toHaveBeenCalledTimes(1);
  });

  it("runs dry-run scan, confirms Recycle Bin cleanup via dialog, and displays locked-file partial banner", async () => {
    render(
      <HygieneView
        status={runningStatus}
        config={defaultConfig}
        onEnable={vi.fn()}
      />,
    );

    fireEvent.click(
      screen.getByRole("button", { name: "Scan Caches (Dry Run)" }),
    );
    await waitFor(() => {
      expect(screen.getByText("Cargo Registry Cache")).toBeInTheDocument();
    });

    fireEvent.click(screen.getByLabelText("Select Cargo Registry Cache"));
    fireEvent.click(screen.getByRole("button", { name: /Clean Selected/i }));

    expect(mockCommands.cleanHygieneCaches).not.toHaveBeenCalled();
    expect(
      screen.getByRole("heading", { name: "Clean Selected Caches?" }),
    ).toBeInTheDocument();

    fireEvent.click(
      screen.getByRole("button", { name: "Move to Recycle Bin" }),
    );

    await waitFor(() => {
      expect(mockCommands.cleanHygieneCaches).toHaveBeenCalledWith(
        ["cargo_cache"],
        [],
        false,
      );
    });

    expect(screen.getByText(/2 locked skipped/i)).toBeInTheDocument();
  });

  it("toggles user startup entry while keeping HKLM entry read-only", async () => {
    render(
      <HygieneView
        status={runningStatus}
        config={defaultConfig}
        onEnable={vi.fn()}
      />,
    );

    fireEvent.click(screen.getByRole("button", { name: "Startup Manager" }));

    await waitFor(() => {
      expect(screen.getByText("DevHelper")).toBeInTheDocument();
    });
    expect(screen.getByText("SecurityHealth")).toBeInTheDocument();
    expect(screen.getByText("Admin required")).toBeInTheDocument();

    fireEvent.click(
      screen.getByRole("switch", { name: "Toggle startup entry DevHelper" }),
    );

    await waitFor(() => {
      expect(mockCommands.setStartupEntryEnabled).toHaveBeenCalledWith(
        "hkcu:devhelper",
        false,
      );
    });

    // Entry updates in-place without triggering a redundant list refetch and surfaces toast in Notifications region.
    expect(mockCommands.listStartupEntries).toHaveBeenCalledTimes(1);
    expect(screen.getByText("Disabled · Restorable")).toBeInTheDocument();
    expect(
      screen.getByRole("region", { name: "Notifications" }),
    ).toHaveTextContent('Disabled startup entry "DevHelper"');
  });
});
