import { StrictMode } from "react";
import {
  act,
  fireEvent,
  render,
  renderHook,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type {
  AuditEntry,
  CacheScanOptions,
  CacheScanReport,
  CleanCachesResult,
  DriveStorageOverview,
  HygieneConfig,
  HygieneScanProgress,
  HygieneScanProgressEvent,
  ModuleStatus,
  SpaceRadarItem,
  StartupBootTaxSnapshot,
  StartupSnapshot,
} from "@/shared/ipc";

const mockCommands = vi.hoisted(() => ({
  getHygieneStorageOverview: vi.fn(),
  scanHygieneCaches: vi.fn(),
  cancelHygieneScan: vi.fn(),
  getHygieneProjectRootSuggestions: vi.fn(),
  cleanHygieneCaches: vi.fn(),
  revealHygienePath: vi.fn(),
  openRecycleBin: vi.fn(),
  updateHygieneConfig: vi.fn(),
  pickHygieneProjectRoot: vi.fn(),
  listStartupEntries: vi.fn(),
  setStartupEntryEnabled: vi.fn(),
  getStartupBootTax: vi.fn(),
  openWindowsStartupSettings: vi.fn(),
  undoAuditEntry: vi.fn(),
}));

const mockEvents = vi.hoisted(() => ({
  auditLogUpdatedEvent: { listen: vi.fn().mockResolvedValue(() => {}) },
  hygieneScanProgressEvent: { listen: vi.fn().mockResolvedValue(() => {}) },
}));

vi.mock("@/shared/ipc", () => ({
  commands: mockCommands,
  events: mockEvents,
}));

import { isModuleStatusActive } from "@/shared/ui/moduleState";
import {
  createHygieneSession,
  useHygieneSession,
  type HygieneSession,
} from "./hygieneSession";
import {
  HygieneView as SessionHygieneView,
  type HygieneViewProps,
} from "./HygieneView";
import { useHygieneState as useSessionHygieneState } from "./useHygieneState";

/** The view with its own session, which AppShell provides in the app. */
function HygieneView(props: Omit<HygieneViewProps, "session">) {
  const session = useHygieneSession(isModuleStatusActive(props.status));
  return <SessionHygieneView {...props} session={session} />;
}

function useHygieneState(active: boolean, startupTabActive: boolean) {
  const session = useHygieneSession(active);
  return useSessionHygieneState(active, startupTabActive, session);
}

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
  tempMinAgeHours: 24,
  radarThresholdMb: 250,
  radarExtraRoots: [],
};

const sampleOverview: DriveStorageOverview = {
  driveRoot: "C:\\",
  totalBytes: 500_000_000_000,
  freeBytes: 120_000_000_000,
  usedBytes: 380_000_000_000,
  otherDrives: [],
  recycleBinBytes: 12_582_912,
  recycleBinItems: 4,
  capturedAt: "2026-12-07T14:00:00Z",
};

const sampleScan: CacheScanReport = {
  storageOverview: sampleOverview,
  targets: [
    {
      id: "cargo_cache",
      name: "Cargo Registry Cache",
      description: "Downloaded Rust crate archives.",
      impact: "Crates re-download on next cargo build.",
      tier: "safe",
      category: "developer",
      rootPath: "C:\\Users\\Test\\.cargo\\registry\\cache",
      exists: true,
      fileCount: 42,
      totalBytes: 52_428_800,
      topEntries: [],
      reparseSkippedCount: 0,
      minAgeHours: null,
      skippedRecentCount: 0,
    },
  ],
  projectArtifacts: [],
  spaceRadar: [],
  spaceCoverage: null,
  totalReclaimableBytes: 52_428_800,
  totalSafeBytes: 52_428_800,
  totalReviewBytes: 0,
  totalActiveArtifactBytes: 0,
  scannedAt: "2026-12-07T14:00:00Z",
  warnings: [],
  incomplete: false,
  finishedLocations: 1,
  totalLocations: 1,
};

const wslDisk: SpaceRadarItem = {
  id: "radar:wsl",
  name: "WSL Ubuntu Disk",
  path: "C:\\Users\\Test\\AppData\\Local\\Packages\\Ubuntu\\ext4.vhdx",
  isFolder: false,
  bytes: 8_589_934_592,
  fileCount: 1,
  kind: "virtual_disk",
  reason: "Managed by WSL2.",
  recommendedCommand: "wsl --shutdown",
  daysSinceModified: 1,
  truncated: false,
  earlier: null,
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
      readOnlyKind: null,
      readOnlyReason: null,
      packageFamilyName: null,
    },
    {
      id: "hklm:securityhealth",
      name: "SecurityHealth",
      command: "C:\\Windows\\System32\\SecurityHealthSystray.exe",
      location: "HKLM\\Software\\Microsoft\\Windows\\CurrentVersion\\Run",
      source: "hklm_run",
      enabled: true,
      canModify: false,
      readOnlyKind: "admin_required",
      readOnlyReason: "Requires administrator privileges",
      packageFamilyName: null,
    },
  ],
  readOnlyCount: 1,
  migratedLegacyCount: 0,
  warnings: [],
  capturedAt: "2026-12-07T14:00:00Z",
};

const emptyBootTax: StartupBootTaxSnapshot = {
  cpuReady: true,
  footprints: [],
  uniqueRoots: [],
  capturedAt: "2026-12-07T14:00:00Z",
};

describe("HygieneView", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mockCommands.getHygieneStorageOverview.mockResolvedValue({
      status: "ok",
      data: sampleOverview,
    });
    mockCommands.revealHygienePath.mockResolvedValue({
      status: "ok",
      data: null,
    });
    mockCommands.openRecycleBin.mockResolvedValue({
      status: "ok",
      data: null,
    });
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
    mockCommands.getStartupBootTax.mockResolvedValue({
      status: "ok",
      data: emptyBootTax,
    });
    mockCommands.openWindowsStartupSettings.mockResolvedValue({
      status: "ok",
      data: null,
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
    expect(mockCommands.getHygieneStorageOverview).not.toHaveBeenCalled();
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
      screen.getByRole("button", { name: "Scan Caches" }),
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

    fireEvent.click(screen.getByRole("button", { name: "Startup" }));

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
    expect(screen.getByText("Disabled")).toBeInTheDocument();
    expect(
      screen.getByRole("region", { name: "Notifications" }),
    ).toHaveTextContent(
      'Disabled "DevHelper" at sign-in (synced with Windows Task Manager).',
    );
  });

  it("closes the dialog when deletion ends, rescans in the background with the same scope, and clears cleaned selections", async () => {
    type ScanResult = { status: "ok"; data: CacheScanReport };
    type CleanResult = { status: "ok"; data: CleanCachesResult };
    let resolvePostCleanScan!: (value: ScanResult) => void;
    let resolveClean!: (value: CleanResult) => void;
    mockCommands.cleanHygieneCaches.mockImplementationOnce(
      () =>
        new Promise<CleanResult>((resolve) => {
          resolveClean = resolve;
        }),
    );

    const postCleanScan: CacheScanReport = {
      ...sampleScan,
      targets: [
        {
          ...sampleScan.targets[0]!,
          fileCount: 2,
          totalBytes: 2_048,
        },
      ],
      totalReclaimableBytes: 2_048,
    };

    mockCommands.scanHygieneCaches
      .mockResolvedValueOnce({ status: "ok", data: sampleScan })
      .mockImplementationOnce(
        () =>
          new Promise<ScanResult>((resolve) => {
            resolvePostCleanScan = resolve;
          }),
      );

    render(
      <HygieneView
        status={runningStatus}
        config={defaultConfig}
        onEnable={vi.fn()}
      />,
    );

    // defaultConfig has projectScanRoots, so includeProjects starts true.
    fireEvent.click(
      screen.getByRole("button", { name: "Scan Caches" }),
    );
    await waitFor(() => {
      expect(mockCommands.scanHygieneCaches).toHaveBeenCalledWith(expect.any(String), {
        targetIds: null,
        includeProjectArtifacts: true,
        includeSpaceRadar: false,
      });
      expect(screen.getByText("Cargo Registry Cache")).toBeInTheDocument();
    });

    const targetCheckbox = screen.getByLabelText("Select Cargo Registry Cache");
    fireEvent.click(targetCheckbox);
    expect(targetCheckbox).toBeChecked();

    fireEvent.click(screen.getByRole("button", { name: /Clean Selected/i }));

    const permanentCheckbox = screen.getByLabelText(
      "Bypass Recycle Bin and delete permanently",
    );
    fireEvent.click(permanentCheckbox);
    expect(permanentCheckbox).toBeChecked();
    expect(
      screen.getByRole("heading", { name: "Permanently Delete Selected Items?" }),
    ).toBeInTheDocument();

    fireEvent.click(
      screen.getByRole("button", { name: "Delete Permanently" }),
    );

    await waitFor(() => {
      expect(mockCommands.cleanHygieneCaches).toHaveBeenCalledWith(
        ["cargo_cache"],
        [],
        true,
      );
    });

    // The dialog stays busy and stable only while files are being deleted.
    expect(screen.getByRole("button", { name: "Cleaning..." })).toBeDisabled();
    expect(permanentCheckbox).toBeChecked();
    expect(permanentCheckbox).toBeDisabled();
    expect(mockCommands.scanHygieneCaches).toHaveBeenCalledTimes(1);

    await act(async () => {
      resolveClean({
        status: "ok",
        data: {
          permanent: true,
          deletedCount: 42,
          skippedLockedCount: 0,
          failedCount: 0,
          reclaimedBytes: 52_428_800,
          failures: [],
        },
      });
      await Promise.resolve();
    });

    // Deletion is done: the dialog closes although the rescan is still running.
    await waitFor(() => {
      expect(
        screen.queryByRole("heading", {
          name: "Permanently Delete Selected Items?",
        }),
      ).not.toBeInTheDocument();
    });
    expect(screen.getByRole("button", { name: "Scanning..." })).toBeDisabled();
    expect(mockCommands.scanHygieneCaches).toHaveBeenCalledTimes(2);
    // Cleaned caches no longer show their old size while the rescan runs.
    expect(
      screen.queryByLabelText("Select Cargo Registry Cache"),
    ).not.toBeInTheDocument();
    expect(screen.queryByText("50.0 MB")).not.toBeInTheDocument();

    // Post-clean rescan must preserve lastIncludeProjects = true even though artifactPaths was [].
    expect(mockCommands.scanHygieneCaches).toHaveBeenLastCalledWith(expect.any(String), {
      targetIds: null,
      includeProjectArtifacts: true,
      includeSpaceRadar: false,
    });

    await act(async () => {
      resolvePostCleanScan({ status: "ok", data: postCleanScan });
      await Promise.resolve();
    });

    expect(
      screen.getByRole("button", { name: "Scan Caches" }),
    ).toBeEnabled();
    // Cleaned target selection must be cleared after cleanup completes.
    expect(screen.getByLabelText("Select Cargo Registry Cache")).not.toBeChecked();
  });

  it("does not eagerly call listStartupEntries while on the default Clean Up tab and loads lazily on switching to Startup tab", async () => {
    render(
      <HygieneView
        status={runningStatus}
        config={defaultConfig}
        onEnable={vi.fn()}
      />,
    );

    await waitFor(() => {
      expect(mockCommands.getHygieneStorageOverview).toHaveBeenCalledTimes(1);
    });
    expect(mockCommands.listStartupEntries).not.toHaveBeenCalled();

    fireEvent.click(screen.getByRole("button", { name: "Startup" }));

    await waitFor(() => {
      expect(mockCommands.listStartupEntries).toHaveBeenCalledTimes(1);
      expect(screen.getByText("DevHelper")).toBeInTheDocument();
    });
  });

  it("prevents adding duplicate project scan roots (case/slash-insensitive), preserves root input on failed save, and allows backspacing staleDays cleanly", async () => {
    render(
      <HygieneView
        status={runningStatus}
        config={defaultConfig}
        onEnable={vi.fn()}
      />,
    );

    const scannerToggle = screen.getByRole("button", {
      name: "Scanner Settings",
    });
    expect(scannerToggle).toHaveAttribute("aria-expanded", "false");
    fireEvent.click(scannerToggle);

    const rootInput = screen.getByLabelText("Add project scan directory");

    // Duplicate root differing only in case and slashes must not trigger save IPC.
    fireEvent.change(rootInput, { target: { value: "c:/dev/" } });
    fireEvent.click(screen.getByRole("button", { name: "Add Folder" }));
    expect(mockCommands.updateHygieneConfig).not.toHaveBeenCalled();

    // Failed save must preserve the user's typed root input.
    mockCommands.updateHygieneConfig.mockResolvedValueOnce({
      status: "error",
      error: {
        code: "invalid_path",
        category: "user",
        message: "Directory does not exist",
        detail: null,
        recoverable: true,
      },
    });
    fireEvent.change(rootInput, { target: { value: "D:\\Work\\Repos" } });
    fireEvent.click(screen.getByRole("button", { name: "Add Folder" }));

    await waitFor(() => {
      expect(mockCommands.updateHygieneConfig).toHaveBeenCalledWith({
        projectScanRoots: ["C:\\Dev", "D:\\Work\\Repos"],
        staleDays: 14,
        tempMinAgeHours: 24,
        radarThresholdMb: 250,
        radarExtraRoots: [],
      });
    });
    expect(rootInput).toHaveValue("D:\\Work\\Repos");

    // Successful save clears the input.
    mockCommands.updateHygieneConfig.mockResolvedValueOnce({
      status: "ok",
      data: {
        schemaVersion: 7,
        theme: "dark",
        startMinimized: false,
        paletteShortcut: "Alt+Space",
        modules: {
          monitor: true,
          power: true,
          processes: true,
          hygiene: true,
        },
        power: {
          keepDisplayOn: true,
          smartIdle: {
            enabled: false,
            idleMinutes: 15,
            maxCpuPercent: 10,
            maxNetKbps: 50,
            action: "display_off",
          },
        },
        hygiene: {
          projectScanRoots: ["C:\\Dev", "D:\\Work\\Repos"],
          staleDays: 14,
          tempMinAgeHours: 24,
          radarThresholdMb: 250,
          radarExtraRoots: [],
        },
        monitor: {
          sampleIntervalMs: 1000,
          sensorsEnabled: true,
          acpiThermalFallback: true,
          fpsEnabled: false,
          prometheusEnabled: false,
          prometheusPort: 9464,
        },
        sessions: {
          focus: { tameApps: [] },
          game: { tameApps: [] },
          battery: { tameApps: [] },
          present: { tameApps: [] },
        },
        calibration: {
          dismissed: true,
        },
      },
    });
    fireEvent.click(screen.getByRole("button", { name: "Add Folder" }));
    await waitFor(() => {
      expect(rootInput).toHaveValue("");
    });
    expect(
      screen.getByRole("region", { name: "Notifications" }),
    ).toHaveTextContent("Saved scanner settings.");

    // Backspacing staleDays input clears cleanly to "" before typing a new value and committing on blur.
    const staleDaysInput = screen.getByLabelText(/Stale threshold \(days\)/i);
    fireEvent.change(staleDaysInput, { target: { value: "" } });
    expect(staleDaysInput).toHaveValue(null);

    fireEvent.change(staleDaysInput, { target: { value: "30" } });
    expect(staleDaysInput).toHaveValue(30);

    mockCommands.updateHygieneConfig.mockResolvedValueOnce({
      status: "ok",
      data: {
        schemaVersion: 7,
        theme: "dark",
        startMinimized: false,
        paletteShortcut: "Alt+Space",
        modules: {
          monitor: true,
          power: true,
          processes: true,
          hygiene: true,
        },
        power: {
          keepDisplayOn: true,
          smartIdle: {
            enabled: false,
            idleMinutes: 15,
            maxCpuPercent: 10,
            maxNetKbps: 50,
            action: "display_off",
          },
        },
        hygiene: {
          projectScanRoots: ["C:\\Dev"],
          staleDays: 30,
          tempMinAgeHours: 24,
          radarThresholdMb: 250,
          radarExtraRoots: [],
        },
        monitor: {
          sampleIntervalMs: 1000,
          sensorsEnabled: true,
          acpiThermalFallback: true,
          fpsEnabled: false,
          prometheusEnabled: false,
          prometheusPort: 9464,
        },
        sessions: {
          focus: { tameApps: [] },
          game: { tameApps: [] },
          battery: { tameApps: [] },
          present: { tameApps: [] },
        },
        calibration: {
          dismissed: true,
        },
      },
    });
    fireEvent.blur(staleDaysInput);
    await waitFor(() => {
      expect(mockCommands.updateHygieneConfig).toHaveBeenCalledWith({
        projectScanRoots: ["C:\\Dev"],
        staleDays: 30,
        tempMinAgeHours: 24,
        radarThresholdMb: 250,
        radarExtraRoots: [],
      });
    });
  });

  it("browses_and_adds_project_and_radar_folders_with_cancel_and_duplicate_guards", async () => {
    render(<HygieneView status={runningStatus} config={defaultConfig} onEnable={vi.fn()} />);

    fireEvent.click(screen.getByRole("button", { name: "Scanner Settings" }));

    const browseProjectBtn = screen.getByRole("button", {
      name: "Browse project scan directory",
    });

    // Cancelled picker is a silent no-op.
    mockCommands.pickHygieneProjectRoot.mockResolvedValueOnce({
      status: "ok",
      data: null,
    });
    fireEvent.click(browseProjectBtn);
    await waitFor(() => {
      expect(mockCommands.pickHygieneProjectRoot).toHaveBeenCalledTimes(1);
    });
    expect(mockCommands.updateHygieneConfig).not.toHaveBeenCalled();

    // Picking a duplicate project root warns inline without saving.
    mockCommands.pickHygieneProjectRoot.mockResolvedValueOnce({
      status: "ok",
      data: "c:/dev/",
    });
    fireEvent.click(browseProjectBtn);
    await waitFor(() => {
      expect(
        screen.getByText(
          "This directory is already included in your project scan roots.",
        ),
      ).toBeInTheDocument();
    });
    expect(mockCommands.updateHygieneConfig).not.toHaveBeenCalled();

    // Picking a new project root saves immediately.
    mockCommands.pickHygieneProjectRoot.mockResolvedValueOnce({
      status: "ok",
      data: "D:\\Repos",
    });
    mockCommands.updateHygieneConfig.mockResolvedValueOnce({
      status: "ok",
      data: {
        schemaVersion: 7,
        theme: "dark",
        startMinimized: false,
        paletteShortcut: "Alt+Space",
        modules: {
          monitor: true,
          power: true,
          processes: true,
          hygiene: true,
        },
        power: {
          keepDisplayOn: true,
          smartIdle: {
            enabled: false,
            idleMinutes: 15,
            maxCpuPercent: 10,
            maxNetKbps: 50,
            action: "display_off",
          },
        },
        hygiene: {
          ...defaultConfig,
          projectScanRoots: ["C:\\Dev", "D:\\Repos"],
        },
        monitor: {
          sampleIntervalMs: 1000,
          sensorsEnabled: true,
          acpiThermalFallback: true,
          fpsEnabled: false,
          prometheusEnabled: false,
          prometheusPort: 9464,
        },
        sessions: {
          focus: { tameApps: [] },
          game: { tameApps: [] },
          battery: { tameApps: [] },
          present: { tameApps: [] },
        },
        calibration: {
          dismissed: true,
        },
      },
    });
    fireEvent.click(browseProjectBtn);
    await waitFor(() => {
      expect(mockCommands.updateHygieneConfig).toHaveBeenCalledWith({
        ...defaultConfig,
        projectScanRoots: ["C:\\Dev", "D:\\Repos"],
      });
    });

    // Picking a new custom Space Radar directory saves cleanly.
    mockCommands.pickHygieneProjectRoot.mockResolvedValueOnce({
      status: "ok",
      data: "E:\\Downloads",
    });
    mockCommands.updateHygieneConfig.mockResolvedValueOnce({
      status: "ok",
      data: {
        schemaVersion: 7,
        theme: "dark",
        startMinimized: false,
        paletteShortcut: "Alt+Space",
        modules: {
          monitor: true,
          power: true,
          processes: true,
          hygiene: true,
        },
        power: {
          keepDisplayOn: true,
          smartIdle: {
            enabled: false,
            idleMinutes: 15,
            maxCpuPercent: 10,
            maxNetKbps: 50,
            action: "display_off",
          },
        },
        hygiene: {
          ...defaultConfig,
          radarExtraRoots: ["E:\\Downloads"],
        },
        monitor: {
          sampleIntervalMs: 1000,
          sensorsEnabled: true,
          acpiThermalFallback: true,
          fpsEnabled: false,
          prometheusEnabled: false,
          prometheusPort: 9464,
        },
        sessions: {
          focus: { tameApps: [] },
          game: { tameApps: [] },
          battery: { tameApps: [] },
          present: { tameApps: [] },
        },
        calibration: {
          dismissed: true,
        },
      },
    });
    fireEvent.click(screen.getByRole("button", { name: "Space" }));
    expect(
      screen.getByText("250 MB threshold · 0 custom folders"),
    ).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Scanner Settings" }));
    fireEvent.click(
      screen.getByRole("button", { name: "Browse Space Radar directory" }),
    );
    await waitFor(() => {
      expect(mockCommands.updateHygieneConfig).toHaveBeenLastCalledWith({
        ...defaultConfig,
        radarExtraRoots: ["E:\\Downloads"],
      });
    });
  });

  it("clears_duplicate_notice_on_root_removal_and_notifies_onConfigUpdated", async () => {
    const onConfigUpdated = vi.fn();
    render(
      <HygieneView
        status={runningStatus}
        config={defaultConfig}
        onEnable={vi.fn()}
        onConfigUpdated={onConfigUpdated}
      />,
    );

    fireEvent.click(screen.getByRole("button", { name: "Scanner Settings" }));

    // Trigger duplicate notice via Browse.
    mockCommands.pickHygieneProjectRoot.mockResolvedValueOnce({
      status: "ok",
      data: "C:\\Dev",
    });
    fireEvent.click(
      screen.getByRole("button", { name: "Browse project scan directory" }),
    );
    await waitFor(() => {
      expect(
        screen.getByText(
          "This directory is already included in your project scan roots.",
        ),
      ).toBeInTheDocument();
    });

    const updatedAppConfig = {
      schemaVersion: 7,
      theme: "dark" as const,
      startMinimized: false,
      paletteShortcut: "Alt+Space",
      modules: {
        monitor: true,
        power: true,
        processes: true,
        hygiene: true,
      },
      power: {
        keepDisplayOn: true,
        smartIdle: {
          enabled: false,
          idleMinutes: 15,
          maxCpuPercent: 10,
          maxNetKbps: 50,
          action: "display_off" as const,
        },
      },
      hygiene: {
        ...defaultConfig,
        projectScanRoots: [],
      },
      monitor: {
        sampleIntervalMs: 1000,
        sensorsEnabled: true,
        acpiThermalFallback: true,
        fpsEnabled: false,
        prometheusEnabled: false,
        prometheusPort: 9464,
      },
      sessions: {
        focus: { tameApps: [] },
        game: { tameApps: [] },
        battery: { tameApps: [] },
        present: { tameApps: [] },
      },
      calibration: {
        dismissed: true,
      },
    };
    mockCommands.updateHygieneConfig.mockResolvedValueOnce({
      status: "ok",
      data: updatedAppConfig,
    });

    fireEvent.click(
      screen.getByRole("button", { name: "Remove scan root C:\\Dev" }),
    );

    await waitFor(() => {
      expect(onConfigUpdated).toHaveBeenCalledWith(updatedAppConfig);
    });
    expect(
      screen.queryByText(
        "This directory is already included in your project scan roots.",
      ),
    ).not.toBeInTheDocument();
  });

  it("defers clean deep-link consumption while disabled and avoids StrictMode double-scan once active", async () => {
    const onConsume = vi.fn();
    const { rerender } = render(
      <StrictMode>
        <HygieneView
          status={disabledStatus}
          config={defaultConfig}
          onEnable={vi.fn()}
          initialQuery="clean:cargo_cache"
          initialQueryNonce={1}
          onConsumeInitialQuery={onConsume}
        />
      </StrictMode>,
    );

    await Promise.resolve();
    expect(onConsume).not.toHaveBeenCalled();
    expect(mockCommands.scanHygieneCaches).not.toHaveBeenCalled();

    rerender(
      <StrictMode>
        <HygieneView
          status={runningStatus}
          config={defaultConfig}
          onEnable={vi.fn()}
          initialQuery="clean:cargo_cache"
          initialQueryNonce={1}
          onConsumeInitialQuery={onConsume}
        />
      </StrictMode>,
    );

    await waitFor(() => {
      expect(screen.getByText("Cargo Registry Cache")).toBeInTheDocument();
    });
    expect(mockCommands.scanHygieneCaches).toHaveBeenCalledTimes(1);
    expect(mockCommands.scanHygieneCaches).toHaveBeenCalledWith(expect.any(String), {
      targetIds: ["cargo_cache"],
      includeProjectArtifacts: false,
      includeSpaceRadar: false,
    });
    expect(onConsume).toHaveBeenCalledTimes(1);
  });

  it("targeted_palette_scan_updates_its_own_row_and_does_not_cancel_a_running_full_scan", async () => {
    type ScanResult = { status: "ok"; data: CacheScanReport };
    const cargo = sampleScan.targets[0]!;
    const fullScan: CacheScanReport = {
      ...sampleScan,
      targets: [
        { ...cargo, id: "npm_cache", name: "npm Cache", totalBytes: 104_857_600 },
        cargo,
      ],
      projectArtifacts: [
        {
          path: "C:\\Dev\\old-app\\node_modules",
          projectName: "old-app",
          kind: "node_modules",
          fileCount: 5,
          totalBytes: 1_048_576,
          daysSinceModified: 45,
          isStale: true,
          sharedStorage: false,
        },
      ],
    };
    const cargoScan: CacheScanReport = {
      ...sampleScan,
      targets: [{ ...cargo, totalBytes: 209_715_200 }],
    };
    let resolveFull!: (value: ScanResult) => void;
    let resolveCargo!: (value: ScanResult) => void;
    mockCommands.scanHygieneCaches
      .mockImplementationOnce(
        () => new Promise<ScanResult>((resolve) => (resolveFull = resolve)),
      )
      .mockImplementationOnce(
        () => new Promise<ScanResult>((resolve) => (resolveCargo = resolve)),
      )
      .mockResolvedValueOnce({ status: "ok", data: cargoScan });

    const view = (query: string, nonce: number) => (
      <HygieneView
        status={runningStatus}
        config={defaultConfig}
        onEnable={vi.fn()}
        initialQuery={query}
        initialQueryNonce={nonce}
      />
    );
    const { rerender } = render(view("clean:all", 1));
    await waitFor(() => {
      expect(mockCommands.scanHygieneCaches).toHaveBeenCalledTimes(1);
    });
    rerender(view("clean:cargo_cache", 2));
    await waitFor(() => {
      expect(mockCommands.scanHygieneCaches).toHaveBeenCalledTimes(2);
    });

    // The backend runs scans one at a time, so the full scan answers first and must be kept.
    await act(async () => {
      resolveFull({ status: "ok", data: fullScan });
      await Promise.resolve();
    });
    expect(screen.getByText("npm Cache")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Scanning..." })).toBeDisabled();
    fireEvent.click(screen.getByLabelText("Select npm Cache"));

    await act(async () => {
      resolveCargo({ status: "ok", data: cargoScan });
      await Promise.resolve();
    });
    expect(
      screen.getByRole("button", { name: "Scan Caches" }),
    ).toBeEnabled();
    expect(screen.getByLabelText("Select npm Cache")).toBeChecked();
    expect(screen.getByText("old-app")).toBeInTheDocument();
    expect(screen.getByText("200.0 MB")).toBeInTheDocument();
    expect(
      screen.getAllByText("Updated Cargo Registry Cache: 200.0 MB."),
    ).not.toHaveLength(0);
    // The next full scan still includes project folders.
    expect(
      screen.getByRole("checkbox", { name: "Project folders" }),
    ).toBeChecked();

    // `clean safe` covers every cache but not projects, which must also stay.
    rerender(view("clean:safe", 3));
    await waitFor(() => {
      expect(screen.queryByText("npm Cache")).not.toBeInTheDocument();
    });
    fireEvent.click(screen.getByRole("button", { name: /^Review/i }));
    expect(screen.getByText("old-app")).toBeInTheDocument();
  });

  it("ignores out-of-order stale dry-run scan responses", async () => {
    type ScanResult = { status: "ok"; data: CacheScanReport };
    let resolveFirstScan!: (value: ScanResult) => void;
    let resolveSecondScan!: (value: ScanResult) => void;

    const staleScan: CacheScanReport = {
      ...sampleScan,
      targets: [
        {
          ...sampleScan.targets[0]!,
          name: "Stale Cache Target",
        },
      ],
    };
    const freshScan: CacheScanReport = {
      ...sampleScan,
      targets: [
        {
          ...sampleScan.targets[0]!,
          name: "Fresh Cache Target",
        },
      ],
    };

    mockCommands.scanHygieneCaches
      .mockImplementationOnce(
        () =>
          new Promise<ScanResult>((resolve) => {
            resolveFirstScan = resolve;
          }),
      )
      .mockImplementationOnce(
        () =>
          new Promise<ScanResult>((resolve) => {
            resolveSecondScan = resolve;
          }),
      );

    const { rerender } = render(
      <HygieneView
        status={runningStatus}
        config={defaultConfig}
        onEnable={vi.fn()}
        initialQuery="clean:all"
        initialQueryNonce={1}
      />,
    );

    await waitFor(() => {
      expect(mockCommands.scanHygieneCaches).toHaveBeenCalledTimes(1);
    });

    // Trigger a newer deep-link scan while scan #1 is still in flight.
    rerender(
      <HygieneView
        status={runningStatus}
        config={defaultConfig}
        onEnable={vi.fn()}
        initialQuery="clean:all"
        initialQueryNonce={2}
      />,
    );

    await waitFor(() => {
      expect(mockCommands.scanHygieneCaches).toHaveBeenCalledTimes(2);
    });

    // Scan #2 resolves first with freshScan.
    await act(async () => {
      resolveSecondScan({ status: "ok", data: freshScan });
      await Promise.resolve();
    });
    expect(screen.getByText("Fresh Cache Target")).toBeInTheDocument();

    // Older scan #1 resolves second with staleScan -> must be ignored.
    await act(async () => {
      resolveFirstScan({ status: "ok", data: staleScan });
      await Promise.resolve();
    });
    expect(screen.getByText("Fresh Cache Target")).toBeInTheDocument();
    expect(screen.queryByText("Stale Cache Target")).not.toBeInTheDocument();
  });

  it("ignores in-flight startup toggle completion from a previous session after rapid disable and re-enable", async () => {
    type ToggleResult = {
      status: "ok";
      data: StartupSnapshot["entries"][number];
    };
    let resolveSession1Toggle!: (value: ToggleResult) => void;

    mockCommands.setStartupEntryEnabled.mockImplementationOnce(
      () =>
        new Promise<ToggleResult>((resolve) => {
          resolveSession1Toggle = resolve;
        }),
    );

    const { rerender } = render(
      <HygieneView
        status={runningStatus}
        config={defaultConfig}
        onEnable={vi.fn()}
      />,
    );

    fireEvent.click(screen.getByRole("button", { name: "Startup" }));
    await waitFor(() => {
      expect(screen.getByText("DevHelper")).toBeInTheDocument();
    });

    // Session 1: toggle startup entry (remains pending).
    fireEvent.click(
      screen.getByRole("switch", { name: "Toggle startup entry DevHelper" }),
    );
    expect(mockCommands.setStartupEntryEnabled).toHaveBeenCalledTimes(1);

    // Rapid disable -> re-enable while toggle IPC is still in flight.
    rerender(
      <HygieneView
        status={disabledStatus}
        config={defaultConfig}
        onEnable={vi.fn()}
      />,
    );
    rerender(
      <HygieneView
        status={runningStatus}
        config={defaultConfig}
        onEnable={vi.fn()}
      />,
    );

    await waitFor(() => {
      expect(screen.getByText("DevHelper")).toBeInTheDocument();
    });

    // Session 1 toggle resolves late with enabled=false -> must NOT mutate session 2 state or emit stale toast.
    await act(async () => {
      resolveSession1Toggle({
        status: "ok",
        data: { ...sampleStartup.entries[0]!, enabled: false },
      });
      await Promise.resolve();
    });

    expect(
      screen.getByRole("switch", { name: "Toggle startup entry DevHelper" }),
    ).toHaveAttribute("aria-checked", "true");
    expect(
      screen.queryByText(/Disabled startup entry "DevHelper"/),
    ).not.toBeInTheDocument();
  });

  it("shows the drive and Recycle Bin on the Space tab and opens the Recycle Bin", async () => {
    const lowSpaceOverview: DriveStorageOverview = {
      driveRoot: "C:\\",
      totalBytes: 500_000_000_000,
      freeBytes: 30_000_000_000, // 6% free -> Low space (< 8%)
      usedBytes: 470_000_000_000,
      otherDrives: [],
      recycleBinBytes: 1_610_612_736, // 1.5 GB
      recycleBinItems: 12,
      capturedAt: "2026-12-09T03:00:00Z",
    };
    mockCommands.getHygieneStorageOverview.mockResolvedValueOnce({
      status: "ok",
      data: lowSpaceOverview,
    });

    render(
      <HygieneView
        status={runningStatus}
        config={defaultConfig}
        onEnable={vi.fn()}
      />,
    );

    fireEvent.click(screen.getByRole("button", { name: "Space" }));
    await waitFor(() => {
      expect(screen.getByText("C:\\")).toBeInTheDocument();
    });
    expect(screen.getByText("Low space")).toBeInTheDocument();
    expect(screen.getByText(/Recycle Bin:/i)).toBeInTheDocument();
    expect(screen.getByText(/12 items/i)).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: /Open Recycle Bin/i }));
    await waitFor(() => {
      expect(mockCommands.openRecycleBin).toHaveBeenCalledTimes(1);
    });
  });

  it("select_all_safe_toggles_tier_1_without_clobbering_review_and_clear_resets_all_selection", async () => {
    const multiTierScan: CacheScanReport = {
      storageOverview: sampleOverview,
      targets: [
        {
          id: "windows_temp",
          name: "Windows Temp",
          description: "Temporary files.",
          impact: "Files older than 24h are safe to remove.",
          tier: "safe",
          category: "system",
          rootPath: "C:\\Users\\Test\\AppData\\Local\\Temp",
          exists: true,
          fileCount: 25,
          totalBytes: 104_857_600,
          topEntries: [],
          reparseSkippedCount: 0,
          minAgeHours: 24,
          skippedRecentCount: 3,
        },
        {
          id: "empty_safe_target",
          name: "Chrome Code Cache",
          description: "Empty browser cache.",
          impact: "Rebuilt automatically.",
          tier: "safe",
          category: "browser",
          rootPath: "C:\\Users\\Test\\AppData\\Local\\Google\\Chrome\\Code Cache",
          exists: false,
          fileCount: 0,
          totalBytes: 0,
          topEntries: [],
          reparseSkippedCount: 0,
          minAgeHours: null,
          skippedRecentCount: 0,
        },
        {
          id: "nuget_cache",
          name: "NuGet Global Packages",
          description: "Cached .NET packages.",
          impact: "Packages re-download on next dotnet restore.",
          tier: "review",
          category: "developer",
          rootPath: "C:\\Users\\Test\\.nuget\\packages",
          exists: true,
          fileCount: 150,
          totalBytes: 314_572_800,
          topEntries: [],
          reparseSkippedCount: 0,
          minAgeHours: null,
          skippedRecentCount: 0,
        },
      ],
      projectArtifacts: [
        {
          path: "C:\\Dev\\old-app\\node_modules",
          projectName: "old-app",
          kind: "node_modules",
          fileCount: 500,
          totalBytes: 209_715_200,
          daysSinceModified: 45,
          isStale: true,
          sharedStorage: false,
        },
      ],
      spaceRadar: [],
      spaceCoverage: null,
      totalReclaimableBytes: 629_145_600,
      totalSafeBytes: 104_857_600,
      totalReviewBytes: 524_288_000,
      totalActiveArtifactBytes: 0,
      scannedAt: "2026-12-09T03:00:00Z",
      warnings: [],
      incomplete: false,
      finishedLocations: 1,
      totalLocations: 1,
    };

    mockCommands.scanHygieneCaches.mockResolvedValueOnce({
      status: "ok",
      data: multiTierScan,
    });

    render(
      <HygieneView
        status={runningStatus}
        config={defaultConfig}
        onEnable={vi.fn()}
      />,
    );

    fireEvent.click(
      screen.getByRole("button", { name: "Scan Caches" }),
    );
    await waitFor(() => {
      expect(screen.getByText("Windows Temp")).toBeInTheDocument();
    });

    // Empty/not-installed safe target is collapsed behind inline disclosure by default.
    expect(screen.queryByText("Chrome Code Cache")).not.toBeInTheDocument();
    const disclosure = screen.getByRole("button", {
      name: /1 empty or not-installed safe target/i,
    });
    expect(disclosure).toHaveAttribute("aria-expanded", "false");

    // Pre-select a Tier 2 Review target and a Project Artifact.
    const safeCheckbox = screen.getByLabelText("Select Windows Temp");
    const reviewCheckbox = screen.getByLabelText("Select NuGet Global Packages");
    const artifactCheckbox = screen.getByLabelText("Select old-app node_modules");
    fireEvent.click(reviewCheckbox);
    fireEvent.click(artifactCheckbox);
    expect(reviewCheckbox).toBeChecked();
    expect(artifactCheckbox).toBeChecked();

    // Select All Safe adds populated Tier 1 safe targets without clobbering existing Review/Artifact selections.
    const selectSafeButton = screen.getByRole("button", {
      name: "Select All Safe",
    });
    fireEvent.click(selectSafeButton);
    expect(safeCheckbox).toBeChecked();
    expect(reviewCheckbox).toBeChecked();
    expect(artifactCheckbox).toBeChecked();

    // Clicking the button again toggles Tier 1 safe targets off while keeping Review/Artifact selections intact.
    const deselectSafeButton = screen.getByRole("button", {
      name: "Deselect Safe",
    });
    fireEvent.click(deselectSafeButton);
    expect(safeCheckbox).not.toBeChecked();
    expect(reviewCheckbox).toBeChecked();
    expect(artifactCheckbox).toBeChecked();
    expect(
      screen.getByRole("button", { name: "Select All Safe" }),
    ).toBeInTheDocument();

    // Re-select safe targets, then Clear resets every selected target and artifact in one click.
    fireEvent.click(screen.getByRole("button", { name: "Select All Safe" }));
    expect(safeCheckbox).toBeChecked();
    fireEvent.click(
      screen.getByRole("button", { name: "Clear selected caches" }),
    );
    expect(safeCheckbox).not.toBeChecked();
    expect(reviewCheckbox).not.toBeChecked();
    expect(artifactCheckbox).not.toBeChecked();
    expect(
      screen.queryByRole("button", { name: "Clear selected caches" }),
    ).not.toBeInTheDocument();

    // Expanding disclosure reveals the empty safe target (checkbox disabled).
    fireEvent.click(disclosure);
    expect(disclosure).toHaveAttribute("aria-expanded", "true");
    expect(screen.getByText("Chrome Code Cache")).toBeInTheDocument();
    expect(screen.getByLabelText("Select Chrome Code Cache")).toBeDisabled();
  });

  it("expands_top_five_entries_and_reveals_folder_in_explorer", async () => {
    const scanWithEntries: CacheScanReport = {
      ...sampleScan,
      targets: [
        {
          ...sampleScan.targets[0]!,
          topEntries: [
            {
              name: "tokio-1.40.0.crate",
              path: "C:\\Users\\Test\\.cargo\\registry\\cache\\tokio-1.40.0.crate",
              bytes: 12_582_912,
              isDir: false,
              daysSinceModified: 19,
            },
            {
              name: "serde-1.0.200.crate",
              path: "C:\\Users\\Test\\.cargo\\registry\\cache\\serde-1.0.200.crate",
              bytes: 4_194_304,
              isDir: false,
              daysSinceModified: 7,
            },
          ],
        },
      ],
    };
    mockCommands.scanHygieneCaches.mockResolvedValueOnce({
      status: "ok",
      data: scanWithEntries,
    });

    render(
      <HygieneView
        status={runningStatus}
        config={defaultConfig}
        onEnable={vi.fn()}
      />,
    );

    fireEvent.click(
      screen.getByRole("button", { name: "Scan Caches" }),
    );
    await waitFor(() => {
      expect(screen.getByText("Cargo Registry Cache")).toBeInTheDocument();
    });

    expect(screen.queryByText("tokio-1.40.0.crate")).not.toBeInTheDocument();

    const expandBtn = screen.getByRole("button", { name: /2 items/i });
    expect(expandBtn).toHaveAttribute("aria-expanded", "false");
    fireEvent.click(expandBtn);
    expect(expandBtn).toHaveAttribute("aria-expanded", "true");

    expect(screen.getByText("tokio-1.40.0.crate")).toBeInTheDocument();
    expect(screen.getByText("19d ago")).toBeInTheDocument();
    expect(screen.getByText("serde-1.0.200.crate")).toBeInTheDocument();

    fireEvent.click(
      screen.getByRole("button", { name: "Open Cargo Registry Cache folder" }),
    );
    await waitFor(() => {
      expect(mockCommands.revealHygienePath).toHaveBeenCalledWith(
        "C:\\Users\\Test\\.cargo\\registry\\cache",
      );
    });
  });

  it("project_artifacts_stale_vs_all_toggle_updates_subtotals_and_prunes_hidden_active_selection", async () => {
    const scanWithArtifacts: CacheScanReport = {
      storageOverview: sampleOverview,
      targets: [],
      projectArtifacts: [
        {
          path: "C:\\Dev\\stale-app\\node_modules",
          projectName: "stale-app",
          kind: "node_modules",
          fileCount: 300,
          totalBytes: 104_857_600, // 100.0 MB
          daysSinceModified: 30,
          isStale: true,
          sharedStorage: false,
        },
        {
          path: "C:\\Dev\\active-app\\target",
          projectName: "active-app",
          kind: "cargo_target",
          fileCount: 900,
          totalBytes: 524_288_000, // 500.0 MB
          daysSinceModified: 1,
          isStale: false,
          sharedStorage: false,
        },
      ],
      spaceRadar: [],
      spaceCoverage: null,
      totalReclaimableBytes: 104_857_600,
      totalSafeBytes: 0,
      totalReviewBytes: 104_857_600,
      totalActiveArtifactBytes: 524_288_000,
      scannedAt: "2026-12-09T03:00:00Z",
      warnings: [],
      incomplete: false,
      finishedLocations: 1,
      totalLocations: 1,
    };
    mockCommands.scanHygieneCaches.mockResolvedValueOnce({
      status: "ok",
      data: scanWithArtifacts,
    });

    render(
      <HygieneView
        status={runningStatus}
        config={defaultConfig}
        onEnable={vi.fn()}
      />,
    );

    fireEvent.click(
      screen.getByRole("button", { name: "Scan Caches" }),
    );
    await waitFor(() => {
      expect(screen.getByText("stale-app")).toBeInTheDocument();
    });

    // Default is Stale-only: active-app is hidden and Review subtotal reflects 100.0 MB.
    expect(screen.queryByText("active-app")).not.toBeInTheDocument();
    const tierFilterGroup = screen.getByRole("group", {
      name: "Cache tier filter",
    });
    expect(
      within(tierFilterGroup).getByRole("button", { name: /Review/i }),
    ).toHaveTextContent("100.0 MB");

    // Switch to Show all: active-app appears with Active badge and Review subtotal rises to 600.0 MB.
    fireEvent.click(screen.getByRole("button", { name: /Show all/i }));
    expect(screen.getByText("active-app")).toBeInTheDocument();
    expect(screen.getByText("Active")).toBeInTheDocument();
    expect(
      within(tierFilterGroup).getByRole("button", { name: /Review/i }),
    ).toHaveTextContent("600.0 MB");

    // Select both stale and active artifacts.
    fireEvent.click(screen.getByLabelText("Select stale-app node_modules"));
    fireEvent.click(screen.getByLabelText("Select active-app target"));
    const selection = screen.getByRole("region", {
      name: "Selected for cleanup",
    });
    expect(selection).toHaveTextContent("2 selected · 600.0 MB");

    // Toggle back to Stale >= 14d -> active-app must be pruned from selection and excluded from Clean dialog!
    fireEvent.click(screen.getByRole("button", { name: /Stale >= 14d/i }));
    expect(screen.queryByText("active-app")).not.toBeInTheDocument();
    expect(selection).toHaveTextContent("1 selected · 100.0 MB");

    // Confirming Clean Selected only submits the stale path, NEVER the pruned active path.
    fireEvent.click(screen.getByRole("button", { name: /Clean Selected/i }));
    fireEvent.click(
      screen.getByRole("button", { name: "Move to Recycle Bin" }),
    );
    await waitFor(() => {
      expect(mockCommands.cleanHygieneCaches).toHaveBeenCalledWith(
        [],
        ["C:\\Dev\\stale-app\\node_modules"],
        false,
      );
    });
  });

  it("shared_pnpm_folders_show_their_size_but_stay_out_of_reclaimable_estimates", async () => {
    const artifact = {
      kind: "node_modules" as const,
      fileCount: 300,
      daysSinceModified: 30,
      isStale: true,
    };
    mockCommands.scanHygieneCaches.mockResolvedValueOnce({
      status: "ok",
      data: {
        storageOverview: sampleOverview,
        targets: [],
        projectArtifacts: [
          {
            ...artifact,
            path: "C:\\Dev\\pnpm-app\\node_modules",
            projectName: "pnpm-app",
            totalBytes: 524_288_000, // 500.0 MB
            sharedStorage: true,
          },
          {
            ...artifact,
            path: "C:\\Dev\\local-store\\.pnpm-store",
            projectName: "local-store",
            kind: "local_pnpm_store" as const,
            totalBytes: 209_715_200, // 200.0 MB
            sharedStorage: true,
          },
          {
            ...artifact,
            path: "C:\\Dev\\npm-app\\node_modules",
            projectName: "npm-app",
            totalBytes: 104_857_600, // 100.0 MB
            sharedStorage: false,
          },
        ],
        spaceRadar: [],
        spaceCoverage: null,
        totalReclaimableBytes: 104_857_600,
        totalSafeBytes: 0,
        totalReviewBytes: 104_857_600,
        totalActiveArtifactBytes: 0,
        scannedAt: "2026-12-09T03:00:00Z",
        warnings: [],
        incomplete: false,
        finishedLocations: 1,
        totalLocations: 1,
      },
    });

    render(
      <HygieneView
        status={runningStatus}
        config={defaultConfig}
        onEnable={vi.fn()}
      />,
    );
    fireEvent.click(
      screen.getByRole("button", { name: "Scan Caches" }),
    );
    await waitFor(() => {
      expect(screen.getByText("pnpm-app")).toBeInTheDocument();
    });

    // The size stays visible with its reason, but the Review subtotal counts only npm-app.
    expect(screen.getByText("500.0 MB")).toBeInTheDocument();
    expect(screen.getByText("Shared with pnpm store")).toBeInTheDocument();
    expect(screen.getByText("Shared with node_modules")).toBeInTheDocument();
    expect(
      screen.getByLabelText("Select pnpm-app node_modules"),
    ).toHaveAccessibleDescription(/not counted/i);
    expect(
      screen.getByLabelText("Select npm-app node_modules"),
    ).not.toHaveAccessibleDescription();
    expect(
      within(
        screen.getByRole("group", { name: "Cache tier filter" }),
      ).getByRole("button", { name: /Review/i }),
    ).toHaveTextContent("100.0 MB");

    fireEvent.click(screen.getByLabelText("Select npm-app node_modules"));
    const cleanButton = screen.getByRole("button", { name: "Clean Selected" });
    fireEvent.click(cleanButton);
    const dialog = document.querySelector("dialog.caliber-dialog") as HTMLElement;
    expect(within(dialog).queryByText(/pnpm store prune/)).toBeNull();
    fireEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));

    fireEvent.click(screen.getByLabelText("Select pnpm-app node_modules"));
    expect(
      screen.getByRole("region", { name: "Selected for cleanup" }),
    ).toHaveTextContent("2 selected · 100.0 MB");
    fireEvent.click(cleanButton);
    expect(within(dialog).getByText("100.0 MB")).toBeInTheDocument();
    expect(within(dialog).getAllByText("Shared")).toHaveLength(1);
    // Files in the Recycle Bin keep their hard links, so pruning helps only after emptying it.
    const note = within(dialog).getByText(/1 selected folder shares its files/i);
    expect(note).toHaveTextContent(
      "To free unused files, empty the Recycle Bin, then run pnpm store prune.",
    );
    fireEvent.click(
      within(dialog).getByRole("checkbox", { name: /delete permanently/i }),
    );
    expect(note).toHaveTextContent(
      "To free unused files, run pnpm store prune.",
    );
    fireEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));

    // Deleting a project-local store removes the store itself, so pruning is not suggested.
    fireEvent.click(screen.getByLabelText("Select pnpm-app node_modules"));
    fireEvent.click(screen.getByLabelText("Select local-store .pnpm-store"));
    fireEvent.click(cleanButton);
    expect(
      within(dialog).getByText(/1 selected folder shares its files/i),
    ).not.toHaveTextContent("pnpm store prune");
  });

  it("space_radar_is_strictly_read_only_with_copy_command_and_open_folder", async () => {
    const writeText = vi.fn().mockResolvedValue(undefined);
    const originalClipboard = navigator.clipboard;
    Object.defineProperty(navigator, "clipboard", {
      configurable: true,
      value: { writeText },
    });

    try {
      const radarScan: CacheScanReport = {
        storageOverview: sampleOverview,
        targets: [],
        projectArtifacts: [],
        spaceRadar: [
          {
            id: "radar:docker",
            name: "Docker Desktop Disk Image",
            path: "C:\\Users\\Test\\AppData\\Local\\Docker\\wsl\\disk\\docker_data.vhdx",
            isFolder: false,
            bytes: 12_884_901_888,
            fileCount: 1,
            kind: "virtual_disk",
            reason: "Managed by Docker Desktop. Prune unused images via CLI.",
            recommendedCommand: "docker system prune",
            daysSinceModified: 2,
            truncated: false,
            earlier: null,
          },
          {
            id: "radar:installer",
            name: "CUDAInstaller.exe",
            path: "C:\\Users\\Test\\Downloads\\CUDAInstaller.exe",
            isFolder: false,
            bytes: 3_221_225_472,
            fileCount: 1,
            kind: "large_installer",
            reason: "Large installer in Downloads.",
            recommendedCommand: null,
            daysSinceModified: 40,
            truncated: true,
            earlier: null,
          },
        ],
        spaceCoverage: null,
        totalReclaimableBytes: 0,
        totalSafeBytes: 0,
        totalReviewBytes: 0,
        totalActiveArtifactBytes: 0,
        scannedAt: "2026-12-09T03:00:00Z",
        warnings: [],
        incomplete: false,
        finishedLocations: 1,
        totalLocations: 1,
      };
      mockCommands.scanHygieneCaches.mockResolvedValueOnce({
        status: "ok",
        data: radarScan,
      });

      render(
        <HygieneView
          status={runningStatus}
          config={defaultConfig}
          onEnable={vi.fn()}
        />,
      );

      fireEvent.click(screen.getByRole("button", { name: "Space" }));
      expect(screen.getByText("See what fills your drive")).toBeInTheDocument();
      fireEvent.click(screen.getByRole("button", { name: "Measure Folders" }));
      const radarRegion = await screen.findByRole("region", {
        name: "Space Radar",
      });
      expect(mockCommands.scanHygieneCaches).toHaveBeenCalledExactlyOnceWith(
        expect.any(String),
        {
          targetIds: [],
          includeProjectArtifacts: false,
          includeSpaceRadar: true,
        },
      );
      expect(radarRegion).toHaveTextContent("15.0 GB in 2 places");
      // Strictly read-only: nothing on the tab can be selected or deleted.
      expect(screen.queryAllByRole("checkbox")).toHaveLength(0);
      expect(
        within(radarRegion).queryByRole("button", { name: /delete|clean|remove/i }),
      ).not.toBeInTheDocument();

      expect(screen.getByText("Docker Desktop Disk Image")).toBeInTheDocument();
      expect(screen.getByText("CUDAInstaller.exe")).toBeInTheDocument();
      expect(screen.getByText("Installer")).toBeInTheDocument();
      expect(screen.getByText("Partial count")).toBeInTheDocument();

      // Copy command works via clipboard API.
      fireEvent.click(
        screen.getByRole("button", {
          name: "Copy docker system prune for Docker Desktop Disk Image",
        }),
      );
      await waitFor(() => {
        expect(writeText).toHaveBeenCalledWith("docker system prune");
      });

      // Open folder calls revealHygienePath.
      fireEvent.click(
        screen.getByRole("button", { name: "Show CUDAInstaller.exe in folder" }),
      );
      await waitFor(() => {
        expect(mockCommands.revealHygienePath).toHaveBeenCalledWith(
          "C:\\Users\\Test\\Downloads\\CUDAInstaller.exe",
        );
      });
    } finally {
      Object.defineProperty(navigator, "clipboard", {
        configurable: true,
        value: originalClipboard,
      });
    }
  });

  it("clean_confirm_dialog_shows_recycle_bin_space_note_for_large_cleanups_while_keeping_safe_default", async () => {
    const largeScan: CacheScanReport = {
      ...sampleScan,
      targets: [
        {
          ...sampleScan.targets[0]!,
          totalBytes: 2_147_483_648, // 2.0 GB (>= 1 GiB)
        },
      ],
      totalReclaimableBytes: 2_147_483_648,
      totalSafeBytes: 2_147_483_648,
    };
    mockCommands.scanHygieneCaches.mockResolvedValueOnce({
      status: "ok",
      data: largeScan,
    });

    render(
      <HygieneView
        status={runningStatus}
        config={defaultConfig}
        onEnable={vi.fn()}
      />,
    );

    fireEvent.click(
      screen.getByRole("button", { name: "Scan Caches" }),
    );
    await waitFor(() => {
      expect(screen.getByText("Cargo Registry Cache")).toBeInTheDocument();
    });

    fireEvent.click(screen.getByLabelText("Select Cargo Registry Cache"));
    fireEvent.click(screen.getByRole("button", { name: /Clean Selected/i }));

    // Safe default: permanent delete checkbox is unchecked.
    const permanentCheckbox = screen.getByLabelText(
      "Bypass Recycle Bin and delete permanently",
    );
    expect(permanentCheckbox).not.toBeChecked();

    // Shows calm Recycle Bin space notice for >= 1 GiB cleanup, and copy says "project folder(s)" (not "stale project folder(s)").
    expect(
      screen.getByText(/still occupy drive space until the Recycle Bin is emptied/i),
    ).toBeInTheDocument();
    expect(screen.getByText(/project folder\(s\)/i)).toBeInTheDocument();
    expect(screen.queryByText(/stale project folder\(s\)/i)).not.toBeInTheDocument();

    // Toggling permanent delete hides the Recycle Bin space note.
    fireEvent.click(permanentCheckbox);
    expect(
      screen.queryByText(/still occupy drive space until the Recycle Bin is emptied/i),
    ).not.toBeInTheDocument();
  });

  it("opens the tab and filter that a palette link names", async () => {
    const cargo = sampleScan.targets[0]!;
    mockCommands.scanHygieneCaches.mockImplementation(
      (_scanId: string, options: CacheScanOptions) =>
        Promise.resolve({
          status: "ok",
          data: options.includeSpaceRadar
            ? { ...sampleScan, targets: [], spaceRadar: [wslDisk] }
            : {
                ...sampleScan,
                targets: [
                  cargo,
                  { ...cargo, id: "nuget", name: "NuGet Packages", tier: "review" },
                ],
              },
        }),
    );
    const view = (query: string, nonce: number) => (
      <HygieneView
        status={runningStatus}
        config={defaultConfig}
        onEnable={vi.fn()}
        initialQuery={query}
        initialQueryNonce={nonce}
      />
    );

    const { rerender } = render(view("clean:safe", 1));
    expect(await screen.findByText("Cargo Registry Cache")).toBeInTheDocument();
    expect(mockCommands.scanHygieneCaches).toHaveBeenLastCalledWith(
      expect.any(String),
      {
        targetIds: null,
        includeProjectArtifacts: false,
        includeSpaceRadar: false,
      },
    );
    expect(
      within(
        screen.getByRole("group", { name: "Cache tier filter" }),
      ).getByRole("button", { name: /^Safe/i }),
    ).toHaveAttribute("aria-pressed", "true");
    expect(screen.queryByText("NuGet Packages")).not.toBeInTheDocument();

    rerender(view("clean:radar", 2));
    expect(await screen.findByText("WSL Ubuntu Disk")).toBeInTheDocument();
    expect(mockCommands.scanHygieneCaches).toHaveBeenLastCalledWith(
      expect.any(String),
      {
        targetIds: [],
        includeProjectArtifacts: false,
        includeSpaceRadar: true,
      },
    );
    expect(screen.getByRole("button", { name: "Space" })).toHaveAttribute(
      "aria-pressed",
      "true",
    );

    rerender(view("clean:all", 3));
    expect(await screen.findByText("NuGet Packages")).toBeInTheDocument();
    expect(screen.queryByText("WSL Ubuntu Disk")).not.toBeInTheDocument();
    expect(mockCommands.scanHygieneCaches).toHaveBeenLastCalledWith(
      expect.any(String),
      {
        targetIds: null,
        includeProjectArtifacts: true,
        includeSpaceRadar: false,
      },
    );
  });

  it("offers existing project folders only while none are set, and adds one on request", async () => {
    mockCommands.getHygieneProjectRootSuggestions.mockResolvedValue({
      status: "ok",
      data: ["C:\\Dev", "C:\\Users\\Test\\source\\repos"],
    });
    mockCommands.updateHygieneConfig.mockResolvedValue({
      status: "ok",
      data: { hygiene: defaultConfig },
    });
    const view = (config: HygieneConfig) => (
      <HygieneView status={runningStatus} config={config} onEnable={vi.fn()} />
    );
    const withoutRoots = { ...defaultConfig, projectScanRoots: [] };
    const { rerender } = render(view(withoutRoots));

    const add = await screen.findByRole("button", {
      name: "Add project folder C:\\Dev",
    });
    expect(mockCommands.updateHygieneConfig).not.toHaveBeenCalled();
    expect(
      screen.queryByRole("checkbox", { name: "Project folders" }),
    ).not.toBeInTheDocument();

    fireEvent.click(add);
    await waitFor(() => {
      expect(mockCommands.updateHygieneConfig).toHaveBeenCalledExactlyOnceWith({
        ...withoutRoots,
        projectScanRoots: ["C:\\Dev"],
      });
    });

    rerender(view(defaultConfig));
    expect(
      screen.queryByRole("button", { name: /^Add project folder/ }),
    ).not.toBeInTheDocument();
    expect(
      screen.getByRole("checkbox", { name: "Project folders" }),
    ).toBeChecked();
  });
});

describe("Hygiene scan continuity", () => {
  const cargoOnly = {
    section: "cleanUp" as const,
    targetIds: ["cargo_cache"],
    includeProjects: false,
  };
  const cleanResult: CleanCachesResult = {
    permanent: false,
    deletedCount: 1,
    skippedLockedCount: 0,
    failedCount: 0,
    reclaimedBytes: 1_024,
    failures: [],
  };

  beforeEach(() => {
    vi.resetAllMocks();
    mockEvents.auditLogUpdatedEvent.listen.mockResolvedValue(() => {});
    mockEvents.hygieneScanProgressEvent.listen.mockResolvedValue(() => {});
    mockCommands.getHygieneStorageOverview.mockResolvedValue({
      status: "ok",
      data: sampleOverview,
    });
    mockCommands.listStartupEntries.mockResolvedValue({
      status: "ok",
      data: sampleStartup,
    });
    mockCommands.getStartupBootTax.mockResolvedValue({
      status: "ok",
      data: emptyBootTax,
    });
    mockCommands.scanHygieneCaches.mockResolvedValue({
      status: "ok",
      data: sampleScan,
    });
  });

  it("keeps the Undo offer when a targeted scan finishes after a startup change", async () => {
    type AuditPayload = { payload: { entry: Partial<AuditEntry> } };
    let emitAudit!: (event: AuditPayload) => void;
    mockEvents.auditLogUpdatedEvent.listen.mockImplementation(
      (handler: typeof emitAudit) => {
        emitAudit = handler;
        return Promise.resolve(() => {});
      },
    );
    mockCommands.setStartupEntryEnabled.mockResolvedValue({
      status: "ok",
      data: { ...sampleStartup.entries[0], enabled: false },
    });

    const { result, rerender } = renderHook(
      ({ startupTab }) => useHygieneState(true, startupTab),
      { initialProps: { startupTab: false } },
    );
    await act(async () => {
      await result.current.runScan(cargoOnly);
    });
    rerender({ startupTab: true });
    await waitFor(() => {
      expect(result.current.startupSnapshot).not.toBeNull();
    });
    await act(async () => {
      await result.current.toggleStartupEntry("hkcu:devhelper", false);
      emitAudit({
        payload: {
          entry: {
            id: "audit-1",
            module: "hygiene",
            action: "startup.disable",
            outcome: "success",
            undoAction: {} as AuditEntry["undoAction"],
          },
        },
      });
    });
    expect(result.current.canUndoNotice).toBe(true);

    // Also when the user is back on Clean Up while the toast is still offered.
    rerender({ startupTab: false });
    await act(async () => {
      await result.current.runScan(cargoOnly, "merge");
    });
    expect(result.current.canUndoNotice).toBe(true);
  });

  it("finishes a deep-link scan that starts while mounting under StrictMode", async () => {
    render(
      <StrictMode>
        <HygieneView
          status={runningStatus}
          config={defaultConfig}
          onEnable={vi.fn()}
          initialQuery="clean:cargo_cache"
          initialQueryNonce={1}
        />
      </StrictMode>,
    );
    expect(await screen.findByText("Cargo Registry Cache")).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "Scan Caches" }),
    ).toBeEnabled();
    expect(mockCommands.scanHygieneCaches).toHaveBeenCalledTimes(1);
  });

  it("keeps a scope checkbox that was changed before a targeted scan", async () => {
    const view = (query: string | null) => (
      <HygieneView
        status={runningStatus}
        config={defaultConfig}
        onEnable={vi.fn()}
        initialQuery={query}
        initialQueryNonce={1}
      />
    );
    const { rerender } = render(view(null));
    fireEvent.click(
      screen.getByRole("button", { name: "Scan Caches" }),
    );
    await screen.findByText("Cargo Registry Cache");
    const projects = screen.getByRole("checkbox", { name: "Project folders" });
    fireEvent.click(projects);
    expect(projects).not.toBeChecked();

    rerender(view("clean:cargo_cache"));
    await waitFor(() => {
      expect(
        screen.getAllByText("Updated Cargo Registry Cache: 50.0 MB."),
      ).not.toHaveLength(0);
    });
    expect(projects).not.toBeChecked();
  });

  it("widens the rescan after a cleanup to cover a scan it supersedes", async () => {
    let resolveClean!: (value: {
      status: "ok";
      data: CleanCachesResult;
    }) => void;
    mockCommands.cleanHygieneCaches.mockImplementation(
      () => new Promise((resolve) => (resolveClean = resolve)),
    );
    const { result } = renderHook(() => useHygieneState(true, false));
    await act(async () => {
      await result.current.runScan({ ...cargoOnly, targetIds: null });
    });

    mockCommands.scanHygieneCaches.mockReturnValueOnce(new Promise(() => {}));
    await act(async () => {
      void result.current.cleanSelected(["cargo_cache"], [], false);
      void result.current.runScan({
        section: "cleanUp",
        targetIds: null,
        includeProjects: true,
      });
    });
    await act(async () => {
      resolveClean({ status: "ok", data: cleanResult });
    });
    expect(mockCommands.scanHygieneCaches).toHaveBeenCalledTimes(3);
    expect(mockCommands.scanHygieneCaches).toHaveBeenLastCalledWith(expect.any(String), {
      targetIds: null,
      includeProjectArtifacts: true,
      includeSpaceRadar: false,
    });
  });

  it.each([
    ["some files were locked", { skippedLockedCount: 1 }],
    ["nothing was deleted", { deletedCount: 0 }],
  ])("keeps the old sizes until the rescan when %s", async (_label, partial) => {
    mockCommands.cleanHygieneCaches.mockResolvedValue({
      status: "ok",
      data: { ...cleanResult, ...partial },
    });
    const { result } = renderHook(() => useHygieneState(true, false));
    await act(async () => {
      await result.current.runScan({ ...cargoOnly, targetIds: null });
    });
    mockCommands.scanHygieneCaches.mockReturnValueOnce(new Promise(() => {}));
    await act(async () => {
      await result.current.cleanSelected(["cargo_cache"], [], false);
    });
    expect(result.current.cleanUp.scanning).toBe(true);
    expect(result.current.cleanUp.report?.targets[0]?.totalBytes).toBe(52_428_800);
  });
});

describe("Hygiene scan cancellation and progress", () => {
  type ScanResult = { status: "ok"; data: CacheScanReport };
  type ProgressPayload = { payload: HygieneScanProgressEvent };
  let emitProgress!: (event: ProgressPayload) => void;
  let finishScan!: (report: Partial<CacheScanReport>) => Promise<void>;

  const cargo = sampleScan.targets[0]!;
  const npm = { ...cargo, id: "npm_cache", name: "npm Cache", totalBytes: 1_024 };

  beforeEach(() => {
    vi.resetAllMocks();
    mockEvents.auditLogUpdatedEvent.listen.mockResolvedValue(() => {});
    mockEvents.hygieneScanProgressEvent.listen.mockImplementation(
      (handler: typeof emitProgress) => {
        emitProgress = handler;
        return Promise.resolve(() => {});
      },
    );
    mockCommands.getHygieneStorageOverview.mockResolvedValue({
      status: "ok",
      data: sampleOverview,
    });
    mockCommands.cancelHygieneScan.mockResolvedValue({
      status: "ok",
      data: null,
    });
    mockCommands.scanHygieneCaches.mockImplementation(
      () =>
        new Promise<ScanResult>((resolve) => {
          finishScan = (report) =>
            act(async () => {
              resolve({ status: "ok", data: { ...sampleScan, ...report } });
            });
        }),
    );
  });

  const lastScanId = () =>
    mockCommands.scanHygieneCaches.mock.lastCall?.[0] as string;

  const reportProgress = (progress: Partial<HygieneScanProgress>) =>
    act(async () =>
      emitProgress({
        payload: {
          progress: {
            scanId: lastScanId(),
            finishedLocations: 1,
            totalLocations: 4,
            scannedItems: 1_200,
            measuredBytes: 52_428_800,
            currentLocation: "npm Cache",
            targets: [],
            projectArtifacts: [],
            spaceRadar: [],
            ...progress,
          },
        },
      }),
    );

  const startScan = () =>
    fireEvent.click(
      screen.getByRole("button", { name: "Scan Caches" }),
    );

  const view = (session: HygieneSession) => (
    <SessionHygieneView
      status={runningStatus}
      config={defaultConfig}
      session={session}
      onEnable={vi.fn()}
    />
  );

  it("shows finished rows while scanning and keeps them after Cancel", async () => {
    render(
      <HygieneView
        status={runningStatus}
        config={defaultConfig}
        onEnable={vi.fn()}
      />,
    );
    startScan();
    expect(screen.getByText("Starting scan...")).toBeInTheDocument();
    expect(screen.getByLabelText("Scanning caches")).toBeInTheDocument();

    await reportProgress({ targets: [cargo] });
    expect(screen.getByText("Measuring npm Cache")).toBeInTheDocument();
    expect(
      screen.getByRole("progressbar", { name: "Scan progress" }),
    ).toHaveAttribute("aria-valuenow", "25");
    // Rows still move while results arrive, so they cannot be selected yet.
    expect(screen.getByLabelText("Select Cargo Registry Cache")).toBeDisabled();
    expect(screen.getByText("Still measuring...")).toBeInTheDocument();
    expect(screen.queryByText(/No project artifact folders/)).toBeNull();
    const cancel = screen.getByRole("button", { name: "Cancel scan" });
    cancel.focus();
    fireEvent.click(cancel);
    expect(mockCommands.cancelHygieneScan).toHaveBeenCalledExactlyOnceWith(
      lastScanId(),
    );
    expect(screen.getByText("Cancelling scan...")).toBeInTheDocument();
    expect(cancel).toBeDisabled();

    await finishScan({
      incomplete: true,
      storageOverview: null,
      finishedLocations: 1,
      totalLocations: 4,
    });
    expect(screen.queryByRole("progressbar", { name: "Scan progress" })).toBeNull();
    expect(screen.getByLabelText("Select Cargo Registry Cache")).toBeEnabled();
    expect(
      screen.getByText(/some locations are missing/i),
    ).toBeInTheDocument();
    expect(
      screen.getByText("Not measured before the scan was cancelled."),
    ).toBeInTheDocument();
    expect(screen.getByRole("region", { name: "Notifications" })).toHaveTextContent(
      "Scan cancelled after 1 of 4 locations.",
    );
    expect(
      screen.getByRole("button", { name: "Scan Caches" }),
    ).toHaveFocus();
  });

  it("returns to the start state when a first scan is cancelled at once", async () => {
    render(
      <HygieneView
        status={runningStatus}
        config={defaultConfig}
        onEnable={vi.fn()}
      />,
    );
    const projects = screen.getByRole("checkbox", { name: "Project folders" });
    fireEvent.click(projects);
    startScan();
    fireEvent.click(screen.getByRole("button", { name: "Cancel scan" }));
    await finishScan({ incomplete: true, targets: [], finishedLocations: 0 });

    expect(screen.getByText("Nothing is deleted by a scan")).toBeInTheDocument();
    expect(projects).not.toBeChecked();
    expect(screen.getByRole("region", { name: "Notifications" })).toHaveTextContent(
      "Scan cancelled. No locations were measured.",
    );
  });

  it("keeps earlier sizes for the locations that a cancelled rescan did not reach", async () => {
    const { result } = renderHook(() => useHygieneState(true, false));
    const scan = {
      section: "cleanUp" as const,
      targetIds: null,
      includeProjects: false,
    };
    act(() => void result.current.runScan(scan));
    await finishScan({ targets: [cargo, npm] });

    act(() => void result.current.runScan(scan));
    await reportProgress({ targets: [{ ...npm, totalBytes: 4_096 }] });
    expect(result.current.cleanUp.live).toBe(false);
    await act(() => result.current.cancelScan("cleanUp"));
    expect(result.current.cleanUp.cancelling).toBe(true);
    await finishScan({
      incomplete: true,
      targets: [{ ...npm, totalBytes: 4_096 }],
    });

    expect(
      result.current.cleanUp.report?.targets.map((t) => [t.id, t.totalBytes]),
    ).toEqual([
      ["cargo_cache", 52_428_800],
      ["npm_cache", 4_096],
    ]);
    expect(result.current.cleanUp.report?.incomplete).toBe(false);
    expect(result.current.actionNotice).toMatch(/earlier scans/);
    expect(result.current.cleanUp.scanning).toBe(false);
  });

  it("does not keep sizes from before a partial cleanup when its rescan is cancelled", async () => {
    mockCommands.cleanHygieneCaches.mockResolvedValue({
      status: "ok",
      data: {
        permanent: false,
        deletedCount: 9,
        skippedLockedCount: 1,
        failedCount: 0,
        reclaimedBytes: 50_000_000,
        failures: [],
      },
    });
    const { result } = renderHook(() => useHygieneState(true, false));
    const scan = {
      section: "cleanUp" as const,
      targetIds: null,
      includeProjects: false,
    };
    act(() => void result.current.runScan(scan));
    await finishScan({ targets: [cargo, npm] });

    await act(async () => {
      await result.current.cleanSelected(["cargo_cache"], [], false);
    });
    expect(result.current.cleanUp.scanning).toBe(true);
    expect(result.current.cleanUp.report?.targets).toHaveLength(2);
    await act(() => result.current.cancelScan("cleanUp"));
    await finishScan({ incomplete: true, targets: [], storageOverview: null });

    expect(result.current.cleanUp.report?.targets.map((t) => t.id)).toEqual([
      "npm_cache",
    ]);
    expect(result.current.cleanUp.report?.totalSafeBytes).toBe(1_024);
    expect(result.current.cleanUp.report?.incomplete).toBe(true);
    expect(result.current.actionNotice).toMatch(/scan again/i);

    act(() => void result.current.runScan(scan));
    await finishScan({ targets: [{ ...cargo, totalBytes: 2_048 }, npm] });
    act(() => void result.current.runScan(scan));
    await act(() => result.current.cancelScan("cleanUp"));
    await finishScan({ incomplete: true, targets: [] });
    expect(result.current.cleanUp.report?.targets).toHaveLength(2);
    expect(result.current.cleanUp.report?.incomplete).toBe(false);
  });

  it("keeps the notice with the result when one Cancel ends several scans", async () => {
    const { result } = renderHook(() => useHygieneState(true, false));
    act(
      () =>
        void result.current.runScan({
          section: "cleanUp",
          targetIds: null,
          includeProjects: false,
        }),
    );
    const finishRunning = finishScan;
    act(
      () =>
        void result.current.runScan(
          {
            section: "cleanUp",
            targetIds: ["npm_cache"],
            includeProjects: false,
          },
          "merge",
        ),
    );
    await act(() => result.current.cancelScan("cleanUp"));
    expect(mockCommands.cancelHygieneScan).toHaveBeenCalledTimes(2);

    await finishRunning({
      incomplete: true,
      finishedLocations: 7,
      totalLocations: 30,
    });
    await finishScan({ incomplete: true, targets: [], finishedLocations: 0 });

    expect(result.current.actionNotice).toMatch(/after 7 of 30 locations/);
    expect(result.current.cleanUp.scanning).toBe(false);
  });

  it("merges a targeted scan into liveReport without wiping rows streamed by a running full scan", async () => {
    const { result } = renderHook(() => useHygieneState(true, false));

    // Start a full Clean Up scan from an empty state and stream one row into liveReport.
    act(
      () =>
        void result.current.runScan({
          section: "cleanUp",
          targetIds: null,
          includeProjects: false,
        }),
    );
    const fullScanId = lastScanId();
    const finishFull = finishScan;
    await reportProgress({ scanId: fullScanId, targets: [npm] });
    expect(result.current.cleanUp.live).toBe(true);
    expect(result.current.cleanUp.report?.targets.map((t) => t.id)).toEqual([
      "npm_cache",
    ]);

    // Trigger a targeted Command Palette scan (mode = "merge") that finishes first.
    act(
      () =>
        void result.current.runScan(
          {
            section: "cleanUp",
            targetIds: ["cargo_cache"],
            includeProjects: false,
          },
          "merge",
        ),
    );
    const finishTargeted = finishScan;
    await finishTargeted({ targets: [cargo], finishedLocations: 1, totalLocations: 1 });

    // Both the streamed row and the targeted row remain visible while the full scan streams.
    expect(result.current.cleanUp.live).toBe(true);
    expect(result.current.cleanUp.report?.targets.map((t) => t.id)).toEqual([
      "cargo_cache",
      "npm_cache",
    ]);

    // Subsequent progress from the still-running full scan continues to append to liveReport.
    const nuget = {
      ...npm,
      id: "nuget_cache",
      name: "NuGet Cache",
      totalBytes: 2_048,
    };
    await reportProgress({ scanId: fullScanId, targets: [nuget] });
    expect(result.current.cleanUp.report?.targets.map((t) => t.id)).toEqual([
      "cargo_cache",
      "nuget_cache",
      "npm_cache",
    ]);

    // Cancelling the full scan preserves both its own rows and the already-completed targeted row.
    await act(() => result.current.cancelScan("cleanUp"));
    await finishFull({
      incomplete: true,
      targets: [npm],
      finishedLocations: 1,
      totalLocations: 4,
    });
    expect(result.current.cleanUp.live).toBe(false);
    expect(result.current.cleanUp.scanning).toBe(false);
    expect(result.current.cleanUp.report?.targets.map((t) => t.id)).toEqual([
      "cargo_cache",
      "nuget_cache",
      "npm_cache",
    ]);
  });

  it("stops a superseded scan and ignores its progress and result", async () => {
    const { result } = renderHook(() => useHygieneState(true, false));
    const scan = {
      section: "cleanUp" as const,
      targetIds: null,
      includeProjects: false,
    };
    act(() => void result.current.runScan(scan));
    const firstId = lastScanId();
    const finishFirst = finishScan;
    act(() => void result.current.runScan(scan));
    expect(mockCommands.cancelHygieneScan).toHaveBeenCalledExactlyOnceWith(
      firstId,
    );

    await reportProgress({ scanId: firstId, targets: [npm] });
    await finishFirst({ incomplete: true, targets: [npm] });
    expect(result.current.cleanUp.progress).toBeNull();
    expect(result.current.cleanUp.live).toBe(false);
    expect(result.current.cleanUp.report).toBeNull();
    expect(result.current.cleanUp.scanning).toBe(true);

    await finishScan({});
    expect(result.current.cleanUp.report?.targets).toHaveLength(1);
  });

  it("keeps the scans of Clean Up and Space apart", async () => {
    const { result } = renderHook(() => useHygieneState(true, false));
    act(
      () =>
        void result.current.runScan({
          section: "cleanUp",
          targetIds: null,
          includeProjects: false,
        }),
    );
    const cleanUpId = lastScanId();
    const finishCleanUp = finishScan;
    act(() => void result.current.runScan({ section: "space" }));
    const spaceId = lastScanId();
    const finishSpace = finishScan;
    // Starting one does not stop the other.
    expect(mockCommands.cancelHygieneScan).not.toHaveBeenCalled();

    await reportProgress({ scanId: cleanUpId, targets: [cargo] });
    expect(result.current.cleanUp.live).toBe(true);
    expect(result.current.space.progress).toBeNull();
    expect(result.current.space.report).toBeNull();

    await act(() => result.current.cancelScan("space"));
    expect(mockCommands.cancelHygieneScan).toHaveBeenCalledExactlyOnceWith(
      spaceId,
    );
    expect(result.current.space.cancelling).toBe(true);
    expect(result.current.cleanUp.cancelling).toBe(false);

    await finishSpace({ incomplete: true, targets: [], spaceRadar: [wslDisk] });
    await finishCleanUp({});
    expect(result.current.cleanUp.report?.incomplete).toBe(false);
    expect(result.current.cleanUp.report?.spaceRadar).toEqual([]);
    expect(result.current.space.report?.incomplete).toBe(true);
    expect(result.current.space.report?.spaceRadar).toEqual([wslDisk]);

    // A cancelled second measurement keeps the earlier rows.
    act(() => void result.current.runScan({ section: "space" }));
    await act(() => result.current.cancelScan("space"));
    await finishScan({ incomplete: true, targets: [], spaceRadar: [] });
    expect(result.current.space.report?.spaceRadar).toEqual([wslDisk]);
  });

  it("applies a scan that ends while another section is open", async () => {
    const session = createHygieneSession();
    const { unmount } = render(view(session));
    startScan();
    unmount();
    await finishScan({});

    render(view(session));
    expect(screen.getByLabelText("Select Cargo Registry Cache")).toBeEnabled();
    expect(
      screen.getByRole("button", { name: "Scan Caches" }),
    ).toBeEnabled();
  });

  it("can cancel a scan after leaving and reopening Hygiene", async () => {
    const session = createHygieneSession();
    const { unmount } = render(view(session));
    startScan();
    unmount();

    render(view(session));
    fireEvent.click(screen.getByRole("button", { name: "Cancel scan" }));
    expect(mockCommands.cancelHygieneScan).toHaveBeenCalledWith(lastScanId());
    await finishScan({ incomplete: true, targets: [] });
    expect(screen.getByRole("region", { name: "Notifications" })).toHaveTextContent(
      "Scan cancelled.",
    );
  });

  it("finishes a cleanup and its rescan while another section is open", async () => {
    let finishClean!: () => Promise<void>;
    mockCommands.cleanHygieneCaches.mockImplementation(
      () =>
        new Promise((resolve) => {
          finishClean = () =>
            act(async () =>
              resolve({
                status: "ok",
                data: {
                  permanent: false,
                  deletedCount: 1,
                  skippedLockedCount: 1,
                  failedCount: 0,
                  reclaimedBytes: 1_024,
                  failures: [],
                },
              }),
            );
        }),
    );
    const session = createHygieneSession();
    const { unmount } = render(view(session));
    startScan();
    await finishScan({});
    fireEvent.click(screen.getByLabelText("Select Cargo Registry Cache"));
    fireEvent.click(screen.getByRole("button", { name: /Clean Selected/i }));
    fireEvent.click(
      screen.getByRole("button", { name: "Move to Recycle Bin" }),
    );
    unmount();

    const reopened = render(view(session));
    expect(screen.getByText("Cleanup is still running...")).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "Scan Caches" }),
    ).toBeDisabled();
    reopened.unmount();

    await finishClean();
    expect(mockCommands.scanHygieneCaches).toHaveBeenCalledTimes(2);
    await finishScan({ targets: [{ ...cargo, totalBytes: 2_048 }] });

    render(view(session));
    expect(screen.getByText(/1 locked skipped/)).toBeInTheDocument();
    expect(session.getState().results.cleanUp.report?.targets[0]?.totalBytes).toBe(2_048);
  });

  it("drops results that arrive after Hygiene was turned off", async () => {
    const { result, rerender } = renderHook(
      ({ active }: { active: boolean }) => useHygieneState(active, false),
      { initialProps: { active: true } },
    );
    act(
      () =>
        void result.current.runScan({
          section: "cleanUp",
          targetIds: null,
          includeProjects: false,
        }),
    );
    rerender({ active: false });
    await finishScan({ incomplete: true });
    rerender({ active: true });
    expect(result.current.cleanUp.report).toBeNull();
    expect(result.current.cleanUp.scanning).toBe(false);
  });

  it("shows a scan error that happened while another section was open", async () => {
    const session = createHygieneSession();
    let failScan!: () => Promise<void>;
    mockCommands.scanHygieneCaches.mockImplementation(
      () =>
        new Promise((resolve) => {
          failScan = () =>
            act(async () =>
              resolve({
                status: "error",
                error: {
                  code: "internal",
                  category: "internal",
                  message: "Cache scan task failed",
                  detail: null,
                  recoverable: true,
                },
              }),
            );
        }),
    );
    const first = render(view(session));
    startScan();
    first.unmount();
    await failScan();

    const second = render(view(session));
    expect(screen.getByText("Cache scan task failed")).toBeInTheDocument();
    second.unmount();
    render(view(session));
    expect(screen.queryByText("Cache scan task failed")).toBeNull();
  });
});

describe("useHygieneState v2", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mockCommands.getHygieneStorageOverview.mockResolvedValue({
      status: "ok",
      data: sampleOverview,
    });
    mockCommands.scanHygieneCaches.mockResolvedValue({
      status: "ok",
      data: sampleScan,
    });
    mockCommands.cleanHygieneCaches.mockResolvedValue({
      status: "ok",
      data: {
        permanent: false,
        deletedCount: 3,
        skippedLockedCount: 0,
        failedCount: 0,
        reclaimedBytes: 1024,
        failures: [],
      },
    });
    mockCommands.revealHygienePath.mockResolvedValue({
      status: "ok",
      data: null,
    });
    mockCommands.openRecycleBin.mockResolvedValue({
      status: "ok",
      data: null,
    });
    mockCommands.listStartupEntries.mockResolvedValue({
      status: "ok",
      data: sampleStartup,
    });
    mockCommands.setStartupEntryEnabled.mockResolvedValue({
      status: "ok",
      data: { ...sampleStartup.entries[0], enabled: false },
    });
    mockCommands.getStartupBootTax.mockResolvedValue({
      status: "ok",
      data: emptyBootTax,
    });
    mockCommands.openWindowsStartupSettings.mockResolvedValue({
      status: "ok",
      data: null,
    });
  });

  it("auto-fetches storageOverview while Clean Up is open, avoids loading flash when hydrated, and resets cleanly on disable", async () => {
    const session = createHygieneSession();
    session.update({ storageOverview: sampleOverview });

    const { result: hydratedHook } = renderHook(() =>
      useSessionHygieneState(true, false, session),
    );
    expect(hydratedHook.current.loadingOverview).toBe(false);
    expect(hydratedHook.current.storageOverview).toEqual(sampleOverview);

    await waitFor(() => {
      expect(mockCommands.getHygieneStorageOverview).toHaveBeenCalledTimes(1);
    });

    const { result, rerender } = renderHook(
      ({ active }: { active: boolean }) => useHygieneState(active, false),
      { initialProps: { active: true } },
    );
    expect(result.current.loadingOverview).toBe(true);
    await waitFor(() => {
      expect(result.current.storageOverview).toEqual(sampleOverview);
      expect(result.current.loadingOverview).toBe(false);
    });

    rerender({ active: false });
    expect(result.current.storageOverview).toBeNull();
    expect(result.current.overviewError).toBeNull();
    expect(result.current.loadingOverview).toBe(false);
  });

  it("captures getHygieneStorageOverview errors into overviewError without blocking and ignores stale overview responses after disable", async () => {
    type OverviewResult = { status: "ok"; data: DriveStorageOverview };
    let resolveStaleOverview!: (value: OverviewResult) => void;

    mockCommands.getHygieneStorageOverview
      .mockResolvedValueOnce({
        status: "error",
        error: {
          code: "unavailable",
          category: "unavailable",
          message: "Volume metadata unavailable",
          detail: null,
          recoverable: true,
        },
      })
      .mockImplementationOnce(
        () =>
          new Promise<OverviewResult>((resolve) => {
            resolveStaleOverview = resolve;
          }),
      );

    const { result } = renderHook(() => useHygieneState(true, false));
    await waitFor(() => {
      expect(result.current.overviewError).toBe("Volume metadata unavailable");
      expect(result.current.loadingOverview).toBe(false);
    });

    const { result: staleResult, rerender } = renderHook(
      ({ active }: { active: boolean }) => useHygieneState(active, false),
      { initialProps: { active: true } },
    );
    await waitFor(() => {
      expect(mockCommands.getHygieneStorageOverview).toHaveBeenCalledTimes(2);
    });

    rerender({ active: false });
    await act(async () => {
      resolveStaleOverview({ status: "ok", data: sampleOverview });
      await Promise.resolve();
    });
    expect(staleResult.current.storageOverview).toBeNull();
  });

  it("rescans project folders after a cleanup but not Space, falls back to refreshStorageOverview when scan omits overview, and surfaces reveal/recycle errors", async () => {
    const refreshedOverview: DriveStorageOverview = {
      ...sampleOverview,
      freeBytes: 125_000_000_000,
    };
    const scanWithoutOverview: CacheScanReport = {
      ...sampleScan,
      storageOverview: null,
    };
    mockCommands.scanHygieneCaches
      .mockResolvedValueOnce({ status: "ok", data: sampleScan })
      .mockResolvedValueOnce({ status: "ok", data: scanWithoutOverview });
    mockCommands.getHygieneStorageOverview
      .mockResolvedValueOnce({ status: "ok", data: sampleOverview })
      .mockResolvedValueOnce({ status: "ok", data: refreshedOverview });

    const { result } = renderHook(() => useHygieneState(true, false));
    await waitFor(() => {
      expect(result.current.storageOverview).toEqual(sampleOverview);
    });

    await act(async () => {
      await result.current.runScan({
        section: "cleanUp",
        targetIds: null,
        includeProjects: true,
      });
    });
    expect(result.current.lastIncludeProjects).toBe(true);

    await act(async () => {
      await result.current.cleanSelected(["cargo_cache"], [], false);
    });
    expect(mockCommands.scanHygieneCaches).toHaveBeenLastCalledWith(expect.any(String), {
      targetIds: null,
      includeProjectArtifacts: true,
      includeSpaceRadar: false,
    });
    expect(mockCommands.getHygieneStorageOverview).toHaveBeenCalledTimes(2);
    expect(result.current.storageOverview).toEqual(refreshedOverview);

    mockCommands.revealHygienePath.mockResolvedValueOnce({
      status: "error",
      error: {
        code: "path_not_allowed",
        category: "user",
        message: "Path outside allowlist",
        detail: null,
        recoverable: true,
      },
    });
    await act(async () => {
      await result.current.revealPath("C:\\Windows\\System32");
    });
    expect(result.current.actionError?.code).toBe("path_not_allowed");

    mockCommands.openRecycleBin.mockResolvedValueOnce({
      status: "error",
      error: {
        code: "unavailable",
        category: "unavailable",
        message: "Shell open failed",
        detail: null,
        recoverable: true,
      },
    });
    await act(async () => {
      await result.current.openRecycleBin();
    });
    expect(result.current.actionError?.code).toBe("unavailable");
  });

  it("clears loadingOverview when a scan supersedes an in-flight refreshStorageOverview", async () => {
    type OverviewResult = { status: "ok"; data: DriveStorageOverview };
    let resolveManualRefresh!: (value: OverviewResult) => void;

    const scanOverview: DriveStorageOverview = {
      ...sampleOverview,
      freeBytes: 130_000_000_000,
    };
    const staleManualOverview: DriveStorageOverview = {
      ...sampleOverview,
      freeBytes: 99_000_000_000,
    };

    mockCommands.getHygieneStorageOverview
      .mockResolvedValueOnce({ status: "ok", data: sampleOverview })
      .mockImplementationOnce(
        () =>
          new Promise<OverviewResult>((resolve) => {
            resolveManualRefresh = resolve;
          }),
      );
    mockCommands.scanHygieneCaches.mockResolvedValueOnce({
      status: "ok",
      data: {
        ...sampleScan,
        storageOverview: scanOverview,
      },
    });

    const { result } = renderHook(() => useHygieneState(true, false));
    await waitFor(() => {
      expect(result.current.storageOverview).toEqual(sampleOverview);
      expect(result.current.loadingOverview).toBe(false);
    });

    let manualRefreshPromise!: Promise<void>;
    act(() => {
      manualRefreshPromise = result.current.refreshStorageOverview();
    });
    expect(result.current.loadingOverview).toBe(true);

    await act(async () => {
      await result.current.runScan({
        section: "cleanUp",
        targetIds: null,
        includeProjects: false,
      });
    });

    expect(result.current.loadingOverview).toBe(false);
    expect(result.current.storageOverview).toEqual(scanOverview);

    await act(async () => {
      resolveManualRefresh({ status: "ok", data: staleManualOverview });
      await manualRefreshPromise;
    });

    expect(result.current.loadingOverview).toBe(false);
    expect(result.current.storageOverview).toEqual(scanOverview);
  });

  it("hands off all locked failure paths (beyond 5 preview rows) and per-row locked inspect actions", async () => {
    const onInspectLockedPaths = vi.fn();
    mockCommands.scanHygieneCaches.mockResolvedValueOnce({
      status: "ok",
      data: sampleScan,
    });
    mockCommands.cleanHygieneCaches.mockResolvedValueOnce({
      status: "ok",
      data: {
        deletedCount: 1,
        reclaimedBytes: 1024,
        skippedLockedCount: 6,
        failedCount: 1,
        permanent: false,
        failures: [
          { path: "C:\\Temp\\locked_1.log", reason: "File is in use", locked: true },
          { path: "C:\\Temp\\failed_only.bin", reason: "Access denied", locked: false },
          { path: "C:\\Temp\\locked_2.log", reason: "File is in use", locked: true },
          { path: "C:\\Temp\\locked_3.log", reason: "File is in use", locked: true },
          { path: "C:\\Temp\\locked_4.log", reason: "File is in use", locked: true },
          { path: "C:\\Temp\\locked_5.log", reason: "File is in use", locked: true },
          { path: "C:\\Temp\\locked_6.log", reason: "File is in use", locked: true },
        ],
      },
    });

    render(
      <HygieneView
        status={runningStatus}
        config={defaultConfig}
        onEnable={vi.fn()}
        onInspectLockedPaths={onInspectLockedPaths}
      />,
    );

    fireEvent.click(
      screen.getByRole("button", { name: "Scan Caches" }),
    );
    await waitFor(() => {
      expect(screen.getByText("Cargo Registry Cache")).toBeInTheDocument();
    });
    fireEvent.click(screen.getByLabelText("Select Cargo Registry Cache"));
    fireEvent.click(screen.getByRole("button", { name: /Clean Selected/i }));
    fireEvent.click(screen.getByRole("button", { name: /Move to Recycle Bin/i }));

    await waitFor(() => {
      expect(
        screen.getByRole("button", { name: /Inspect Locked Files/i }),
      ).toBeInTheDocument();
    });

    // Clicking banner CTA hands off ALL 6 locked paths (excluding the locked: false row)
    fireEvent.click(
      screen.getByRole("button", { name: /Inspect Locked Files/i }),
    );
    expect(onInspectLockedPaths).toHaveBeenCalledWith([
      "C:\\Temp\\locked_1.log",
      "C:\\Temp\\locked_2.log",
      "C:\\Temp\\locked_3.log",
      "C:\\Temp\\locked_4.log",
      "C:\\Temp\\locked_5.log",
      "C:\\Temp\\locked_6.log",
    ]);

    // Per-row Inspect button appears only on locked: true rows (4 of the 5 preview rows)
    const rowInspectButtons = screen.getAllByRole("button", {
      name: /^Inspect lock for /i,
    });
    expect(rowInspectButtons).toHaveLength(4);
    fireEvent.click(rowInspectButtons[0]!);
    expect(onInspectLockedPaths).toHaveBeenLastCalledWith([
      "C:\\Temp\\locked_1.log",
    ]);
  });

  it("primes Boot-Tax with 2 samples (instant + 400ms CPU prime) and makes zero further polls", async () => {
    vi.useFakeTimers();
    try {
      const sample1: StartupBootTaxSnapshot = {
        cpuReady: false,
        footprints: [
          {
            entryId: "hkcu:devhelper",
            primaryPid: 900,
            primaryProcessName: "DevHelper.exe",
            matchedRootPids: [900],
            processCount: 1,
            memoryBytes: 128 * 1024 * 1024,
            cpuUsagePercent: 0,
            accessLimited: false,
          },
        ],
        uniqueRoots: [
          {
            pid: 900,
            memoryBytes: 128 * 1024 * 1024,
            cpuUsagePercent: 0,
            accessLimited: false,
          },
        ],
        capturedAt: "2026-12-12T00:00:00Z",
      };
      const sample2: StartupBootTaxSnapshot = {
        ...sample1,
        cpuReady: true,
        footprints: [{ ...sample1.footprints[0]!, cpuUsagePercent: 1.6 }],
        uniqueRoots: [{ ...sample1.uniqueRoots[0]!, cpuUsagePercent: 1.6 }],
      };

      mockCommands.getStartupBootTax
        .mockResolvedValueOnce({ status: "ok", data: sample1 })
        .mockResolvedValueOnce({ status: "ok", data: sample2 });

      const { result } = renderHook(() => useHygieneState(true, true));

      await act(async () => {
        await Promise.resolve();
        await Promise.resolve();
      });

      expect(mockCommands.listStartupEntries).toHaveBeenCalledTimes(1);
      expect(mockCommands.getStartupBootTax).toHaveBeenCalledTimes(1);
      expect(result.current.bootTax?.cpuReady).toBe(false);

      await act(async () => {
        await vi.advanceTimersByTimeAsync(400);
      });

      expect(mockCommands.getStartupBootTax).toHaveBeenCalledTimes(2);
      expect(result.current.bootTax?.cpuReady).toBe(true);
      expect(result.current.bootTax?.footprints[0]?.cpuUsagePercent).toBe(1.6);

      // Zero background polling: advancing 30s triggers no additional calls.
      await act(async () => {
        await vi.advanceTimersByTimeAsync(30_000);
      });
      expect(mockCommands.getStartupBootTax).toHaveBeenCalledTimes(2);
    } finally {
      vi.useRealTimers();
    }
  });

  it("cancels pending 400ms Boot-Tax timer and discards stale responses on tab switch, disable, unmount, or double refresh", async () => {
    vi.useFakeTimers();
    try {
      const sample1: StartupBootTaxSnapshot = {
        cpuReady: false,
        footprints: [],
        uniqueRoots: [],
        capturedAt: "2026-12-12T00:00:00Z",
      };
      mockCommands.getStartupBootTax.mockResolvedValue({
        status: "ok",
        data: sample1,
      });

      // 1. Switching away from Startup tab cancels pending 400ms prime.
      const { rerender, unmount } = renderHook(
        ({ active, startupTab }: { active: boolean; startupTab: boolean }) =>
          useHygieneState(active, startupTab),
        { initialProps: { active: true, startupTab: true } },
      );

      await act(async () => {
        await Promise.resolve();
        await Promise.resolve();
      });
      expect(mockCommands.getStartupBootTax).toHaveBeenCalledTimes(1);

      rerender({ active: true, startupTab: false });
      await act(async () => {
        await vi.advanceTimersByTimeAsync(500);
      });
      expect(mockCommands.getStartupBootTax).toHaveBeenCalledTimes(1);

      // 2. Switching back and disabling module before 400ms cancels timer.
      rerender({ active: true, startupTab: true });
      await act(async () => {
        await Promise.resolve();
        await Promise.resolve();
      });
      expect(mockCommands.getStartupBootTax).toHaveBeenCalledTimes(2);

      rerender({ active: false, startupTab: true });
      await act(async () => {
        await vi.advanceTimersByTimeAsync(500);
      });
      expect(mockCommands.getStartupBootTax).toHaveBeenCalledTimes(2);

      unmount();

      // 3. Rapid double refreshStartup cancels earlier timer and ignores stale sequence response.
      type TaxResult = { status: "ok"; data: StartupBootTaxSnapshot };
      let resolveStaleTax!: (value: TaxResult) => void;
      const staleTax: StartupBootTaxSnapshot = {
        cpuReady: true,
        footprints: [
          {
            entryId: "hkcu:stale",
            primaryPid: 111,
            primaryProcessName: "stale.exe",
            matchedRootPids: [111],
            processCount: 1,
            memoryBytes: 1024,
            cpuUsagePercent: 9,
            accessLimited: false,
          },
        ],
        uniqueRoots: [
          { pid: 111, memoryBytes: 1024, cpuUsagePercent: 9, accessLimited: false },
        ],
        capturedAt: "2026-12-12T00:00:00Z",
      };
      const freshTax: StartupBootTaxSnapshot = {
        cpuReady: true,
        footprints: [],
        uniqueRoots: [],
        capturedAt: "2026-12-12T00:00:01Z",
      };

      mockCommands.getStartupBootTax.mockReset();
      mockCommands.getStartupBootTax
        .mockResolvedValueOnce({ status: "ok", data: freshTax })
        .mockImplementationOnce(
          () =>
            new Promise<TaxResult>((resolve) => {
              resolveStaleTax = resolve;
            }),
        )
        .mockResolvedValueOnce({ status: "ok", data: freshTax });

      const { result } = renderHook(() => useHygieneState(true, true));
      await act(async () => {
        await Promise.resolve();
        await Promise.resolve();
      });

      let firstRefresh!: Promise<void>;
      await act(async () => {
        firstRefresh = result.current.refreshStartup();
        await Promise.resolve();
      });
      let secondRefresh!: Promise<void>;
      await act(async () => {
        secondRefresh = result.current.refreshStartup();
        await secondRefresh;
      });
      await act(async () => {
        resolveStaleTax({ status: "ok", data: staleTax });
        await firstRefresh;
      });

      expect(result.current.bootTax?.footprints).toHaveLength(0);
    } finally {
      vi.useRealTimers();
    }
  });

  it("emits migration notice, running-vs-idle disable toasts, and delegates openWindowsStartupSettings", async () => {
    mockCommands.listStartupEntries.mockResolvedValueOnce({
      status: "ok",
      data: {
        ...sampleStartup,
        migratedLegacyCount: 2,
      },
    });
    mockCommands.getStartupBootTax.mockResolvedValueOnce({
      status: "ok",
      data: {
        cpuReady: true,
        footprints: [
          {
            entryId: "hkcu:devhelper",
            primaryPid: 800,
            primaryProcessName: "DevHelper.exe",
            matchedRootPids: [800],
            processCount: 1,
            memoryBytes: 64 * 1024 * 1024,
            cpuUsagePercent: 0.4,
            accessLimited: false,
          },
        ],
        uniqueRoots: [
          {
            pid: 800,
            memoryBytes: 64 * 1024 * 1024,
            cpuUsagePercent: 0.4,
            accessLimited: false,
          },
        ],
        capturedAt: "2026-12-12T00:00:00Z",
      },
    });

    const { result } = renderHook(() => useHygieneState(true, true));
    await waitFor(() => {
      expect(result.current.startupSnapshot).not.toBeNull();
      expect(result.current.bootTax).not.toBeNull();
    });
    expect(result.current.actionNotice).toBe(
      "Migrated 2 disabled startup entries to Windows Task Manager sync.",
    );

    // Disabling a currently running entry explains it is still running now.
    await act(async () => {
      await result.current.toggleStartupEntry("hkcu:devhelper", false);
    });
    expect(result.current.actionNotice).toBe(
      'Disabled "DevHelper" for next sign-in (still running now).',
    );

    // Re-enabling emits concise sign-in toast.
    mockCommands.setStartupEntryEnabled.mockResolvedValueOnce({
      status: "ok",
      data: { ...sampleStartup.entries[0]!, enabled: true },
    });
    await act(async () => {
      await result.current.toggleStartupEntry("hkcu:devhelper", true);
    });
    expect(result.current.actionNotice).toBe('Enabled "DevHelper" at sign-in.');

    // Disabling a non-running entry mentions Windows Task Manager sync.
    mockCommands.getStartupBootTax.mockResolvedValueOnce({
      status: "ok",
      data: emptyBootTax,
    });
    await act(async () => {
      await result.current.refreshStartup();
    });
    mockCommands.setStartupEntryEnabled.mockResolvedValueOnce({
      status: "ok",
      data: { ...sampleStartup.entries[0]!, enabled: false },
    });
    await act(async () => {
      await result.current.toggleStartupEntry("hkcu:devhelper", false);
    });
    expect(result.current.actionNotice).toBe(
      'Disabled "DevHelper" at sign-in (synced with Windows Task Manager).',
    );

    // openWindowsStartupSettings delegates and surfaces errors via actionError.
    await act(async () => {
      await result.current.openWindowsStartupSettings();
    });
    expect(mockCommands.openWindowsStartupSettings).toHaveBeenCalledTimes(1);

    mockCommands.openWindowsStartupSettings.mockResolvedValueOnce({
      status: "error",
      error: {
        code: "unavailable",
        category: "unavailable",
        message: "Settings app unavailable",
        detail: null,
        recoverable: true,
      },
    });
    await act(async () => {
      await result.current.openWindowsStartupSettings();
    });
    expect(result.current.actionError?.message).toBe("Settings app unavailable");
  });

  it("renders Live Boot-Tax banner states (loading shimmer, measuring CPU, ready, restricted, zero, error), warnings, honest read-only badges, and zero Win32 jargon", async () => {
    const richStartup: StartupSnapshot = {
      entries: [
        {
          id: "hkcu:devhelper",
          name: "DevHelper",
          command: "C:\\Tools\\DevHelper.exe",
          location: "Current User",
          source: "hkcu_run",
          enabled: true,
          canModify: true,
          readOnlyKind: null,
          readOnlyReason: null,
          packageFamilyName: null,
        },
        {
          id: "msix:msteams_8wekyb3d8bbwe/teams",
          name: "Microsoft Teams",
          command: "C:\\Program Files\\WindowsApps\\MSTeams_26260",
          location: "Windows App Startup",
          source: "msix_startup_task",
          enabled: true,
          canModify: true,
          readOnlyKind: null,
          readOnlyReason: null,
          packageFamilyName: "MSTeams_8wekyb3d8bbwe",
        },
        {
          id: "hklm:securityhealth",
          name: "SecurityHealth",
          command: "C:\\Windows\\System32\\SecurityHealthSystray.exe",
          location: "All Users",
          source: "hklm_run",
          enabled: true,
          canModify: false,
          readOnlyKind: "admin_required",
          readOnlyReason: "System-wide startup entry requires administrator privileges",
          packageFamilyName: null,
        },
        {
          id: "msix:orgapp_pub/policy",
          name: "Enterprise Sync",
          command: "C:\\Program Files\\WindowsApps\\OrgApp",
          location: "Windows App Startup",
          source: "msix_startup_task",
          enabled: true,
          canModify: false,
          readOnlyKind: "policy_managed",
          readOnlyReason: "Managed by Windows or organization policy",
          packageFamilyName: "OrgApp_pub",
        },
        {
          id: "msix:future_pub/task",
          name: "Future Store App",
          command: "C:\\Program Files\\WindowsApps\\Future",
          location: "Windows App Startup",
          source: "msix_startup_task",
          enabled: false,
          canModify: false,
          readOnlyKind: "windows_settings_managed",
          readOnlyReason: "Manage this app in Windows Startup Settings",
          packageFamilyName: "Future_pub",
        },
      ],
      readOnlyCount: 3,
      migratedLegacyCount: 0,
      warnings: ["Could not migrate disabled startup shortcut 'OldTool': backup file missing."],
      capturedAt: "2026-12-12T00:00:00Z",
    };

    type TaxResult = { status: "ok"; data: StartupBootTaxSnapshot };
    let resolveTax1!: (v: TaxResult) => void;
    const taxSample1: StartupBootTaxSnapshot = {
      cpuReady: false,
      footprints: [
        {
          entryId: "hkcu:devhelper",
          primaryPid: 700,
          primaryProcessName: "DevHelper.exe",
          matchedRootPids: [700],
          processCount: 1,
          memoryBytes: 256 * 1024 * 1024,
          cpuUsagePercent: 0,
          accessLimited: false,
        },
        {
          entryId: "hklm:securityhealth",
          primaryPid: 800,
          primaryProcessName: "SecurityHealthSystray.exe",
          matchedRootPids: [800],
          processCount: 1,
          memoryBytes: 0,
          cpuUsagePercent: 0,
          accessLimited: true,
        },
      ],
      uniqueRoots: [
        { pid: 700, memoryBytes: 256 * 1024 * 1024, cpuUsagePercent: 0, accessLimited: false },
        { pid: 800, memoryBytes: 0, cpuUsagePercent: 0, accessLimited: true },
      ],
      capturedAt: "2026-12-12T00:00:00Z",
    };
    const taxSample2: StartupBootTaxSnapshot = {
      ...taxSample1,
      cpuReady: true,
      footprints: [
        { ...taxSample1.footprints[0]!, cpuUsagePercent: 1.4 },
        taxSample1.footprints[1]!,
      ],
      uniqueRoots: [
        { ...taxSample1.uniqueRoots[0]!, cpuUsagePercent: 1.4 },
        taxSample1.uniqueRoots[1]!,
      ],
    };

    mockCommands.listStartupEntries.mockResolvedValue({
      status: "ok",
      data: richStartup,
    });
    mockCommands.getStartupBootTax
      .mockImplementationOnce(
        () =>
          new Promise<TaxResult>((resolve) => {
            resolveTax1 = resolve;
          }),
      )
      .mockResolvedValueOnce({ status: "ok", data: taxSample2 });

    const onInspectProcess = vi.fn();
    const { container } = render(
      <HygieneView
        status={runningStatus}
        config={defaultConfig}
        onEnable={vi.fn()}
        activeTab="startup"
        onTabChange={vi.fn()}
        onInspectProcess={onInspectProcess}
      />,
    );

    // Loading state for Boot-Tax banner renders shimmer skeleton with aria-busy="true".
    await waitFor(() => {
      expect(screen.getByText("DevHelper")).toBeInTheDocument();
    });
    expect(container.querySelector('[aria-busy="true"]')).not.toBeNull();

    // Migration warning alert renders cleanly.
    expect(
      screen.getByText(/Could not migrate disabled startup shortcut 'OldTool'/i),
    ).toBeInTheDocument();

    // Honest read-only controls for all 3 readOnlyKind variants.
    expect(screen.getByText("Admin required")).toBeInTheDocument();
    expect(screen.getByText("Managed by policy")).toBeInTheDocument();
    const settingsButtons = screen.getAllByRole("button", {
      name: /Windows Settings/i,
    });
    expect(settingsButtons.length).toBeGreaterThanOrEqual(2);
    fireEvent.click(settingsButtons[0]!);
    expect(mockCommands.openWindowsStartupSettings).toHaveBeenCalledTimes(1);

    // Sample #1 resolves (cpuReady: false) -> Measuring CPU... + 1 restricted + Metrics restricted.
    await act(async () => {
      resolveTax1({ status: "ok", data: taxSample1 });
      await Promise.resolve();
    });
    await waitFor(() => {
      expect(screen.getByText(/2 enabled startup apps running/i)).toBeInTheDocument();
    });
    expect(screen.getByText(/Measuring CPU/i)).toBeInTheDocument();
    expect(screen.getByText(/1 restricted/i)).toBeInTheDocument();
    expect(screen.getByText(/Running · Metrics restricted/i)).toBeInTheDocument();

    // Wait for 400ms Sample #2 (cpuReady: true) -> 1.4% CPU shown.
    await waitFor(
      () => {
        expect(screen.getAllByText(/1\.4% CPU/i).length).toBeGreaterThanOrEqual(1);
      },
      { timeout: 1500 },
    );

    // Inspect button invokes onInspectProcess(primaryPid, primaryProcessName).
    const inspectDevHelper = screen.getByRole("button", {
      name: /Inspect DevHelper/i,
    });
    fireEvent.click(inspectDevHelper);
    expect(onInspectProcess).toHaveBeenCalledWith(700, "DevHelper.exe");

    // Toggling DevHelper off updates banner count reactively (2 -> 1) and shows Disabled for next sign-in + Running now.
    mockCommands.setStartupEntryEnabled.mockResolvedValueOnce({
      status: "ok",
      data: { ...richStartup.entries[0]!, enabled: false },
    });
    fireEvent.click(
      screen.getByRole("switch", { name: "Toggle startup entry DevHelper" }),
    );
    await waitFor(() => {
      expect(screen.getByText(/1 enabled startup app running/i)).toBeInTheDocument();
    });
    expect(screen.queryByText(/0 B RAM/i)).not.toBeInTheDocument();
    expect(screen.getByText("Disabled for next sign-in")).toBeInTheDocument();
    expect(screen.getByText(/Running now · 256\.0 MB/i)).toBeInTheDocument();

    // Zero raw Win32 jargon anywhere in visible rendered text.
    const visibleText = container.textContent ?? "";
    for (const forbidden of [
      "HKCU",
      "HKLM",
      "StartupApproved",
      "SystemAppData",
      "REG_BINARY",
      "ms-resource:",
    ]) {
      expect(visibleText).not.toContain(forbidden);
    }

    // Boot-Tax error degrades gracefully while startup switches stay interactive.
    mockCommands.getStartupBootTax.mockResolvedValueOnce({
      status: "error",
      error: {
        code: "internal",
        category: "internal",
        message: "ToolHelp failed",
        detail: null,
        recoverable: true,
      },
    });
    fireEvent.click(screen.getByRole("button", { name: "Refresh" }));
    await waitFor(() => {
      expect(
        screen.getByText("Live resource footprint unavailable"),
      ).toBeInTheDocument();
    });
    expect(
      screen.getByRole("switch", { name: "Toggle startup entry Microsoft Teams" }),
    ).not.toBeDisabled();
  });

  it("renders zero running enabled startup apps banner cleanly", async () => {
    render(
      <HygieneView
        status={runningStatus}
        config={defaultConfig}
        onEnable={vi.fn()}
        activeTab="startup"
        onTabChange={vi.fn()}
      />,
    );

    await waitFor(() => {
      expect(
        screen.getByText("0 enabled startup apps currently running"),
      ).toBeInTheDocument();
    });
  });

  it("supports collapsible Boot-Tax breakdown and Running-only filter without duplicating rows by default", async () => {
    const startup: StartupSnapshot = {
      entries: [
        {
          id: "hkcu:unikey",
          name: "UniKey",
          command: "C:\\Tools\\UniKeyNT.exe",
          location: "Current User",
          source: "hkcu_run",
          enabled: true,
          canModify: true,
          readOnlyKind: null,
          readOnlyReason: null,
          packageFamilyName: null,
        },
        {
          id: "msix:spotify/launcher",
          name: "SpotifyLauncher",
          command: "C:\\Program Files\\WindowsApps\\Spotify",
          location: "Windows App Startup",
          source: "msix_startup_task",
          enabled: true,
          canModify: true,
          readOnlyKind: null,
          readOnlyReason: null,
          packageFamilyName: "SpotifyAB.SpotifyMusic_zpdnekdrzrea0",
        },
        {
          id: "hkcu:idleapp",
          name: "IdleTool",
          command: "C:\\Tools\\IdleTool.exe",
          location: "Current User",
          source: "hkcu_run",
          enabled: true,
          canModify: true,
          readOnlyKind: null,
          readOnlyReason: null,
          packageFamilyName: null,
        },
        {
          id: "hklm:securityhealth",
          name: "SecurityHealth",
          command: "C:\\Windows\\System32\\SecurityHealthSystray.exe",
          location: "All Users",
          source: "hklm_run",
          enabled: true,
          canModify: false,
          readOnlyKind: "admin_required",
          readOnlyReason: "System-wide startup entry requires administrator privileges",
          packageFamilyName: null,
        },
      ],
      readOnlyCount: 1,
      migratedLegacyCount: 0,
      warnings: [],
      capturedAt: "2026-12-12T00:00:00Z",
    };

    const tax: StartupBootTaxSnapshot = {
      cpuReady: true,
      footprints: [
        {
          entryId: "hkcu:unikey",
          primaryPid: 101,
          primaryProcessName: "UniKeyNT.exe",
          matchedRootPids: [101],
          processCount: 1,
          memoryBytes: 20 * 1024 * 1024,
          cpuUsagePercent: 0.1,
          accessLimited: false,
        },
        {
          entryId: "msix:spotify/launcher",
          primaryPid: 202,
          primaryProcessName: "SpotifyXboxGamebarWebView.exe",
          matchedRootPids: [202],
          processCount: 9,
          memoryBytes: 420 * 1024 * 1024,
          cpuUsagePercent: 0.4,
          accessLimited: false,
        },
        {
          entryId: "hklm:securityhealth",
          primaryPid: 303,
          primaryProcessName: "SecurityHealthSystray.exe",
          matchedRootPids: [303],
          processCount: 1,
          memoryBytes: 0,
          cpuUsagePercent: 0,
          accessLimited: true,
        },
      ],
      uniqueRoots: [
        { pid: 101, memoryBytes: 20 * 1024 * 1024, cpuUsagePercent: 0.1, accessLimited: false },
        { pid: 202, memoryBytes: 420 * 1024 * 1024, cpuUsagePercent: 0.4, accessLimited: false },
        { pid: 303, memoryBytes: 0, cpuUsagePercent: 0, accessLimited: true },
      ],
      capturedAt: "2026-12-12T00:00:00Z",
    };

    mockCommands.listStartupEntries.mockResolvedValue({ status: "ok", data: startup });
    mockCommands.getStartupBootTax.mockResolvedValue({ status: "ok", data: tax });

    const onInspectProcess = vi.fn();
    render(
      <HygieneView
        status={runningStatus}
        config={defaultConfig}
        onEnable={vi.fn()}
        activeTab="startup"
        onTabChange={vi.fn()}
        onInspectProcess={onInspectProcess}
      />,
    );

    await waitFor(() => {
      expect(screen.getByText(/3 enabled startup apps running/i)).toBeInTheDocument();
    });

    // Collapsed by default: breakdown region is not rendered, and idle app is visible.
    expect(document.getElementById("boot-tax-breakdown")).toBeNull();
    expect(screen.getByText("IdleTool")).toBeInTheDocument();

    // Expanding Breakdown shows contributors sorted by RAM descending (Spotify -> UniKey -> SecurityHealth restricted).
    const breakdownToggle = screen.getByRole("button", { name: /Breakdown/i });
    expect(breakdownToggle).toHaveAttribute("aria-expanded", "false");
    fireEvent.click(breakdownToggle);
    expect(breakdownToggle).toHaveAttribute("aria-expanded", "true");

    const breakdownRegion = document.getElementById("boot-tax-breakdown");
    expect(breakdownRegion).not.toBeNull();
    const breakdownButtons = Array.from(
      breakdownRegion!.querySelectorAll("button"),
    ).map((btn) => btn.textContent ?? "");
    expect(breakdownButtons[0]).toContain("SpotifyLauncher");
    expect(breakdownButtons[0]).toContain("420.0 MB");
    expect(breakdownButtons[1]).toContain("UniKey");
    expect(breakdownButtons[1]).toContain("20.0 MB");
    expect(breakdownButtons[2]).toContain("SecurityHealth");
    expect(breakdownButtons[2]).toContain("Restricted");

    // Clicking a contributor pill inspects that process directly.
    fireEvent.click(breakdownRegion!.querySelectorAll("button")[0]!);
    expect(onInspectProcess).toHaveBeenCalledWith(
      202,
      "SpotifyXboxGamebarWebView.exe",
    );

    // Toggling Running only hides idle apps (IdleTool) while keeping all 3 active rows across both sections.
    const runningFilter = screen.getByRole("button", { name: /Running only/i });
    expect(runningFilter).toHaveAttribute("aria-pressed", "false");
    fireEvent.click(runningFilter);
    expect(runningFilter).toHaveAttribute("aria-pressed", "true");
    expect(screen.queryByText("IdleTool")).not.toBeInTheDocument();
    expect(screen.getAllByText("SpotifyLauncher").length).toBeGreaterThanOrEqual(1);
    expect(screen.getAllByText("SecurityHealth").length).toBeGreaterThanOrEqual(1);

    // Turning Running only back off restores IdleTool.
    fireEvent.click(runningFilter);
    expect(screen.getByText("IdleTool")).toBeInTheDocument();
  });

  it("keeps Running-only filter clearable and hides stale per-row footprints when Boot-Tax refresh fails", async () => {
    const startup: StartupSnapshot = {
      entries: [
        {
          id: "hkcu:spotify",
          name: "SpotifyLauncher",
          command: "C:\\Apps\\Spotify.exe",
          location: "Current User",
          source: "hkcu_run",
          enabled: true,
          canModify: true,
          readOnlyKind: null,
          readOnlyReason: null,
          packageFamilyName: null,
        },
        {
          id: "hkcu:idleapp",
          name: "IdleTool",
          command: "C:\\Tools\\IdleTool.exe",
          location: "Current User",
          source: "hkcu_run",
          enabled: true,
          canModify: true,
          readOnlyKind: null,
          readOnlyReason: null,
          packageFamilyName: null,
        },
      ],
      readOnlyCount: 0,
      migratedLegacyCount: 0,
      warnings: [],
      capturedAt: "2026-12-12T00:00:00Z",
    };

    const tax: StartupBootTaxSnapshot = {
      cpuReady: true,
      footprints: [
        {
          entryId: "hkcu:spotify",
          primaryPid: 202,
          primaryProcessName: "Spotify.exe",
          matchedRootPids: [202],
          processCount: 1,
          memoryBytes: 420 * 1024 * 1024,
          cpuUsagePercent: 0.4,
          accessLimited: false,
        },
      ],
      uniqueRoots: [
        {
          pid: 202,
          memoryBytes: 420 * 1024 * 1024,
          cpuUsagePercent: 0.4,
          accessLimited: false,
        },
      ],
      capturedAt: "2026-12-12T00:00:00Z",
    };

    mockCommands.listStartupEntries.mockResolvedValue({
      status: "ok",
      data: startup,
    });
    mockCommands.getStartupBootTax
      .mockResolvedValueOnce({ status: "ok", data: tax })
      .mockResolvedValueOnce({
        status: "error",
        error: {
          code: "unavailable",
          category: "unavailable",
          message: "Process snapshot failed",
          detail: null,
          recoverable: true,
        },
      });

    render(
      <HygieneView
        status={runningStatus}
        config={defaultConfig}
        onEnable={vi.fn()}
        activeTab="startup"
        onTabChange={vi.fn()}
      />,
    );

    await waitFor(() => {
      expect(screen.getByText(/Running · 420\.0 MB/i)).toBeInTheDocument();
    });

    // Enable Running only while Boot-Tax is healthy.
    fireEvent.click(screen.getByRole("button", { name: /Running only/i }));
    expect(screen.queryByText("IdleTool")).not.toBeInTheDocument();

    // Refresh now fails Boot-Tax: Running-only toggle must stay visible and stale pills must clear.
    fireEvent.click(screen.getByRole("button", { name: /^Refresh$/i }));

    await waitFor(() => {
      expect(
        screen.getByText("Live resource footprint unavailable"),
      ).toBeInTheDocument();
    });
    expect(screen.queryByText(/Running · 420\.0 MB/i)).not.toBeInTheDocument();
    expect(document.getElementById("boot-tax-breakdown")).toBeNull();

    const runningFilter = screen.getByRole("button", { name: /Running only/i });
    expect(runningFilter).toHaveAttribute("aria-pressed", "true");
    expect(
      screen.getByText("Live running status is currently unavailable"),
    ).toBeInTheDocument();

    // Toggling Running only off immediately restores all startup entries without stale pills.
    fireEvent.click(runningFilter);
    expect(screen.getByText("SpotifyLauncher")).toBeInTheDocument();
    expect(screen.getByText("IdleTool")).toBeInTheDocument();
    expect(screen.queryByText(/Running · 420\.0 MB/i)).not.toBeInTheDocument();
  });

  it("surfaces structured startup load error with Retry recovery and cache scan failure banner", async () => {
    mockCommands.listStartupEntries
      .mockResolvedValueOnce({
        status: "error",
        error: {
          code: "unavailable",
          category: "unavailable",
          message: "Unable to read Windows startup registry entries",
          detail: null,
          recoverable: true,
        },
      })
      .mockResolvedValueOnce({
        status: "ok",
        data: {
          entries: [
            {
              id: "hkcu:RecoveredApp",
              name: "RecoveredApp",
              command: "C:\\Apps\\RecoveredApp.exe",
              location: "HKCU\\Run",
              source: "hkcu_run",
              enabled: true,
              canModify: true,
              readOnlyKind: null,
              readOnlyReason: null,
              packageFamilyName: null,
            },
          ],
          readOnlyCount: 0,
          migratedLegacyCount: 0,
          warnings: [],
          capturedAt: "2026-12-12T00:00:00Z",
        },
      });
    mockCommands.getStartupBootTax.mockResolvedValue({
      status: "ok",
      data: {
        cpuReady: true,
        footprints: [],
        uniqueRoots: [],
        capturedAt: "2026-12-12T00:00:00Z",
      },
    });

    render(
      <HygieneView
        status={runningStatus}
        config={defaultConfig}
        onEnable={vi.fn()}
        activeTab="startup"
        onTabChange={vi.fn()}
      />,
    );

    await waitFor(() => {
      expect(screen.getByRole("alert")).toHaveTextContent(
        "Unable to read Windows startup registry entries",
      );
    });

    fireEvent.click(screen.getByRole("button", { name: "Retry" }));

    await waitFor(() => {
      expect(mockCommands.listStartupEntries).toHaveBeenCalledTimes(2);
      expect(screen.getByText("RecoveredApp")).toBeInTheDocument();
    });

    // Also verify Clean Up surfaces scan errors in ErrorBanner and recovers on re-scan.
    mockCommands.scanHygieneCaches.mockResolvedValueOnce({
      status: "error",
      error: {
        code: "unavailable",
        category: "unavailable",
        message: "Disk scan interrupted while reading temporary cache",
        detail: null,
        recoverable: true,
      },
    });

    render(
      <HygieneView
        status={runningStatus}
        config={defaultConfig}
        onEnable={vi.fn()}
        activeTab="cleanUp"
        onTabChange={vi.fn()}
      />,
    );

    fireEvent.click(
      screen.getByRole("button", { name: "Scan Caches" }),
    );
    await waitFor(() => {
      expect(screen.getByRole("alert")).toHaveTextContent(
        "Disk scan interrupted while reading temporary cache",
      );
    });

    fireEvent.click(screen.getByRole("button", { name: "Dismiss hygiene error" }));
    expect(
      screen.queryByText("Disk scan interrupted while reading temporary cache"),
    ).not.toBeInTheDocument();
  });

  it("shows clean failure inside CleanConfirmDialog, lists artifact paths with active badge, and warns on filtered selection", async () => {
    const scanWithArtifacts = {
      storageOverview: null,
      targets: [
        {
          id: "cargo_cache",
          name: "Cargo Registry Cache",
          description: "Cached crates",
          impact: "Re-downloads on next build",
          category: "developer" as const,
          tier: "safe" as const,
          rootPath: "C:\\Users\\test\\.cargo\\registry",
          exists: true,
          fileCount: 10,
          totalBytes: 500_000,
          topEntries: [],
          reparseSkippedCount: 0,
          minAgeHours: null,
          skippedRecentCount: 0,
        },
        {
          id: "browser_cache",
          name: "Browser Cache",
          description: "Cached assets",
          impact: "Re-fetches web assets",
          category: "browser" as const,
          tier: "review" as const,
          rootPath: "C:\\Users\\test\\AppData\\Local\\Browser",
          exists: true,
          fileCount: 5,
          totalBytes: 200_000,
          topEntries: [],
          reparseSkippedCount: 0,
          minAgeHours: null,
          skippedRecentCount: 0,
        },
      ],
      projectArtifacts: [
        {
          path: "C:\\Dev\\active-app\\node_modules",
          projectName: "active-app",
          kind: "node_modules" as const,
          totalBytes: 1_000_000,
          fileCount: 120,
          daysSinceModified: 1,
          isStale: false,
          sharedStorage: false,
        },
      ],
      spaceRadar: [],
      spaceCoverage: null,
      totalReclaimableBytes: 700_000,
      totalSafeBytes: 500_000,
      totalReviewBytes: 200_000,
      totalActiveArtifactBytes: 1_000_000,
      scannedAt: "2026-12-18T10:00:00Z",
      warnings: [],
      incomplete: false,
      finishedLocations: 1,
      totalLocations: 1,
    };

    mockCommands.scanHygieneCaches.mockResolvedValueOnce({
      status: "ok",
      data: scanWithArtifacts,
    });
    mockCommands.cleanHygieneCaches.mockResolvedValueOnce({
      status: "error",
      error: {
        code: "unavailable",
        category: "unavailable",
        message: "Target folder is locked by another process.",
        detail: null,
        recoverable: true,
      },
    });

    render(
      <HygieneView
        status={runningStatus}
        config={defaultConfig}
        onEnable={vi.fn()}
      />,
    );

    fireEvent.click(
      screen.getByRole("button", { name: "Scan Caches" }),
    );
    await waitFor(() => {
      expect(screen.getByText("Cargo Registry Cache")).toBeInTheDocument();
    });

    // Select safe target + show all artifacts and select active artifact.
    fireEvent.click(screen.getByLabelText("Select Cargo Registry Cache"));
    fireEvent.click(screen.getByRole("button", { name: /Show all/i }));
    fireEvent.click(
      screen.getByLabelText("Select active-app node_modules"),
    );

    // Filter to Safe -> warns about hidden selected Review artifact.
    fireEvent.click(screen.getByRole("button", { name: /^Safe\b/i }));
    expect(
      screen.getByText(/Includes 1 selected item outside the current filter\./i),
    ).toBeInTheDocument();

    // Open confirmation dialog -> focuses Cancel (NOT permanent delete checkbox), lists artifact path + Active pill.
    fireEvent.click(screen.getByRole("button", { name: /Clean Selected/i }));
    expect(screen.getByRole("button", { name: "Cancel" })).toHaveFocus();
    const dialog = document.querySelector("dialog.caliber-dialog") as HTMLElement;
    expect(
      within(dialog).getByText("C:\\Dev\\active-app\\node_modules"),
    ).toBeInTheDocument();
    expect(within(dialog).getByText("Active")).toBeInTheDocument();

    // Failing clean renders error inside the open dialog (not duplicated behind it).
    fireEvent.click(
      within(dialog).getByRole("button", { name: "Move to Recycle Bin" }),
    );
    await waitFor(() => {
      expect(within(dialog).getByRole("alert")).toHaveTextContent(
        "Target folder is locked by another process.",
      );
    });
    expect(screen.getAllByRole("alert")).toHaveLength(1);
  });

  it("keeps Clean Up accessible when Startup fails to load and shows read-only count inline", async () => {
    mockCommands.listStartupEntries.mockResolvedValueOnce({
      status: "error",
      error: {
        code: "unavailable",
        category: "unavailable",
        message: "Startup registry query failed.",
        detail: null,
        recoverable: true,
      },
    });

    const { unmount } = render(
      <HygieneView
        status={runningStatus}
        config={defaultConfig}
        onEnable={vi.fn()}
      />,
    );

    fireEvent.click(screen.getByRole("button", { name: "Startup" }));
    await waitFor(() => {
      expect(
        screen.getByText("Startup registry query failed."),
      ).toBeInTheDocument();
    });

    // Tab switcher must stay accessible so the user can return to Clean Up.
    fireEvent.click(screen.getByRole("button", { name: "Clean Up" }));
    expect(
      screen.getByRole("button", { name: "Scan Caches" }),
    ).toBeInTheDocument();

    // Standard-User readOnlyCount > 0 displays inline, NOT as a degraded banner.
    mockCommands.listStartupEntries.mockResolvedValueOnce({
      status: "ok",
      data: {
        entries: [
          {
            id: "hklm-1",
            name: "SecurityHealth",
            command: "SecurityHealthSystray.exe",
            location: "HKLM\\...\\Run",
            source: "hklm_run" as const,
            enabled: true,
            canModify: false,
            readOnlyKind: "admin_required" as const,
            readOnlyReason: "Requires administrator privileges",
            packageFamilyName: null,
          },
        ],
        readOnlyCount: 1,
        migratedLegacyCount: 0,
        warnings: [],
        capturedAt: "2026-12-18T10:00:00Z",
      },
    });

    fireEvent.click(screen.getByRole("button", { name: "Startup" }));
    fireEvent.click(screen.getByRole("button", { name: "Retry" }));
    await waitFor(() => {
      expect(screen.getByText("1 read-only")).toBeInTheDocument();
    });
    expect(screen.queryByText(/Degraded/i)).not.toBeInTheDocument();
    unmount();
  });

  it("uses container-query responsive dividers on StorageOverviewStrip and wraps the Clean Up tier control", async () => {
    mockCommands.getHygieneStorageOverview.mockResolvedValueOnce({
      status: "ok",
      data: sampleOverview,
    });
    mockCommands.scanHygieneCaches.mockResolvedValueOnce({
      status: "ok",
      data: sampleScan,
    });

    render(
      <HygieneView
        status={runningStatus}
        config={defaultConfig}
        onEnable={vi.fn()}
      />,
    );

    fireEvent.click(screen.getByRole("button", { name: "Space" }));
    const overview = await screen.findByRole("region", {
      name: "Drive storage overview",
    });
    expect(overview.className).toContain("@3xl:flex-row");
    const recycleBlock = screen.getByText(/Recycle Bin:/i).closest("div")!;
    expect(recycleBlock.className).toContain("border-t");
    expect(recycleBlock.className).toContain("@3xl:border-l");
    expect(recycleBlock.className).not.toContain("sm:border-l");

    fireEvent.click(screen.getByRole("button", { name: "Clean Up" }));
    fireEvent.click(
      screen.getByRole("button", { name: "Scan Caches" }),
    );
    const tierGroup = await screen.findByRole("group", {
      name: "Cache tier filter",
    });
    expect(tierGroup.className).toContain("w-full");
    expect(tierGroup.className).toContain("@2xl:w-auto");
  });

  it("collapses ScannerSettingsPanel by default with inline config summary and supports Startup search and sort", async () => {
    mockCommands.listStartupEntries.mockResolvedValueOnce({
      status: "ok",
      data: {
        entries: [
          {
            id: "hkcu:zeta",
            name: "ZetaHelper",
            command: "C:\\Tools\\Zeta.exe",
            location: "HKCU\\Run",
            source: "hkcu_run" as const,
            enabled: true,
            canModify: true,
            readOnlyKind: null,
            readOnlyReason: null,
            packageFamilyName: null,
          },
          {
            id: "hkcu:alpha",
            name: "AlphaSync",
            command: "C:\\Tools\\Alpha.exe",
            location: "HKCU\\Run",
            source: "user_startup_folder" as const,
            enabled: false,
            canModify: true,
            readOnlyKind: null,
            readOnlyReason: null,
            packageFamilyName: null,
          },
        ],
        readOnlyCount: 0,
        migratedLegacyCount: 0,
        warnings: [],
        capturedAt: "2026-12-18T10:00:00Z",
      },
    });
    mockCommands.getStartupBootTax.mockResolvedValueOnce({
      status: "ok",
      data: {
        cpuReady: true,
        footprints: [
          {
            entryId: "hkcu:zeta",
            primaryPid: 111,
            primaryProcessName: "Zeta.exe",
            matchedRootPids: [111],
            processCount: 1,
            memoryBytes: 50 * 1024 * 1024,
            cpuUsagePercent: 1.2,
            accessLimited: false,
          },
          {
            entryId: "hkcu:alpha",
            primaryPid: 222,
            primaryProcessName: "Alpha.exe",
            matchedRootPids: [222],
            processCount: 1,
            memoryBytes: 300 * 1024 * 1024,
            cpuUsagePercent: 0.5,
            accessLimited: false,
          },
        ],
        uniqueRoots: [],
        capturedAt: "2026-12-18T10:00:00Z",
      },
    });

    render(
      <HygieneView
        status={runningStatus}
        config={defaultConfig}
        onEnable={vi.fn()}
      />,
    );

    const toggle = screen.getByRole("button", { name: "Scanner Settings" });
    expect(toggle).toHaveAttribute("aria-expanded", "false");
    expect(
      screen.getByText("1 project folder · 14d stale · 24h guard"),
    ).toBeInTheDocument();
    expect(
      screen.queryByLabelText("Add project scan directory"),
    ).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Startup" }));
    await waitFor(() => {
      expect(screen.getByText("AlphaSync")).toBeInTheDocument();
      expect(screen.getByText("ZetaHelper")).toBeInTheDocument();
    });

    // Default sort is Name (A-Z): AlphaSync appears before ZetaHelper.
    const orderedByName = () =>
      screen
        .getAllByText(/AlphaSync|ZetaHelper/)
        .map((el) => el.textContent)
        .filter((txt) => txt === "AlphaSync" || txt === "ZetaHelper");
    expect(orderedByName()).toEqual(["AlphaSync", "ZetaHelper"]);

    // Sorting by Status puts enabled+running ZetaHelper before disabled AlphaSync.
    fireEvent.change(screen.getByLabelText("Sort startup apps"), {
      target: { value: "status" },
    });
    expect(orderedByName()).toEqual(["ZetaHelper", "AlphaSync"]);

    // Filtering matches source label and shows empty recovery when unmatched.
    const searchInput = screen.getByLabelText("Filter startup apps");
    fireEvent.change(searchInput, { target: { value: "alpha" } });
    expect(screen.getByText("Showing 1 of 2")).toBeInTheDocument();
    expect(screen.queryByText("ZetaHelper")).not.toBeInTheDocument();

    fireEvent.change(searchInput, { target: { value: "no-such-startup" } });
    expect(screen.getByText("No matching startup apps")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Clear filters" }));
    expect(screen.getByText("ZetaHelper")).toBeInTheDocument();
  });
});
