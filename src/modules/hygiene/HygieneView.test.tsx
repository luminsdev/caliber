import { StrictMode } from "react";
import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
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

  it("keeps cleaning busy until post-clean rescan completes, preserves includeProjects flag, keeps permanent state stable while busy, and clears cleaned selections", async () => {
    type ScanResult = { status: "ok"; data: CacheScanReport };
    let resolvePostCleanScan!: (value: ScanResult) => void;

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
      screen.getByRole("button", { name: "Scan Caches (Dry Run)" }),
    );
    await waitFor(() => {
      expect(mockCommands.scanHygieneCaches).toHaveBeenCalledWith(null, true);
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

    fireEvent.click(
      screen.getByRole("button", { name: "Delete Permanently" }),
    );

    await waitFor(() => {
      expect(mockCommands.cleanHygieneCaches).toHaveBeenCalledWith(
        ["cargo_cache"],
        [],
        true,
      );
      expect(mockCommands.scanHygieneCaches).toHaveBeenCalledTimes(2);
    });

    // Post-clean rescan must preserve lastIncludeProjects = true even though artifactPaths was [].
    expect(mockCommands.scanHygieneCaches).toHaveBeenLastCalledWith(null, true);

    // Cleaning must remain busy and permanent checkbox stable until post-clean rescan resolves.
    expect(screen.getByRole("button", { name: "Cleaning..." })).toBeDisabled();
    expect(permanentCheckbox).toBeChecked();
    expect(permanentCheckbox).toBeDisabled();

    await act(async () => {
      resolvePostCleanScan({ status: "ok", data: postCleanScan });
      await Promise.resolve();
    });

    await waitFor(() => {
      expect(
        screen.queryByRole("heading", { name: "Clean Selected Caches?" }),
      ).not.toBeInTheDocument();
    });

    // Cleaned target selection must be cleared after cleanup completes.
    expect(screen.getByLabelText("Select Cargo Registry Cache")).not.toBeChecked();
  });

  it("does not eagerly call listStartupEntries while on default Caches tab and loads lazily on switching to Startup tab", async () => {
    render(
      <HygieneView
        status={runningStatus}
        config={defaultConfig}
        onEnable={vi.fn()}
      />,
    );

    await Promise.resolve();
    expect(mockCommands.listStartupEntries).not.toHaveBeenCalled();

    fireEvent.click(screen.getByRole("button", { name: "Startup Manager" }));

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
      });
    });
    expect(rootInput).toHaveValue("D:\\Work\\Repos");

    // Successful save clears the input.
    mockCommands.updateHygieneConfig.mockResolvedValueOnce({
      status: "ok",
      data: {
        schemaVersion: 3,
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
        },
      },
    });
    fireEvent.click(screen.getByRole("button", { name: "Add Folder" }));
    await waitFor(() => {
      expect(rootInput).toHaveValue("");
    });

    // Backspacing staleDays input clears cleanly to "" before typing a new value and committing on blur.
    const staleDaysInput = screen.getByLabelText(/Stale threshold \(days\)/i);
    fireEvent.change(staleDaysInput, { target: { value: "" } });
    expect(staleDaysInput).toHaveValue(null);

    fireEvent.change(staleDaysInput, { target: { value: "30" } });
    expect(staleDaysInput).toHaveValue(30);

    mockCommands.updateHygieneConfig.mockResolvedValueOnce({
      status: "ok",
      data: {
        schemaVersion: 3,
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
        },
      },
    });
    fireEvent.blur(staleDaysInput);
    await waitFor(() => {
      expect(mockCommands.updateHygieneConfig).toHaveBeenCalledWith({
        projectScanRoots: ["C:\\Dev"],
        staleDays: 30,
      });
    });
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
    expect(mockCommands.scanHygieneCaches).toHaveBeenCalledWith(
      ["cargo_cache"],
      true,
    );
    expect(onConsume).toHaveBeenCalledTimes(1);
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

    fireEvent.click(screen.getByRole("button", { name: "Startup Manager" }));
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
});
