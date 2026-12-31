import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type {
  AppBootstrap,
  AuditEntry,
  AuditLogUpdatedEvent,
  MainNavigateEvent,
  MonitorSnapshot,
  PowerSnapshot,
  ProcessesSnapshot,
  SessionStateEvent,
} from "@/shared/ipc";

const mockCommands = vi.hoisted(() => ({
  getAppBootstrap: vi.fn(),
  setModuleEnabled: vi.fn(),
  updateShellSettings: vi.fn(),
  getLaunchAtSignIn: vi.fn(),
  setLaunchAtSignIn: vi.fn(),
  updatePaletteShortcut: vi.fn(),
  listAuditEntries: vi.fn(),
  undoAuditEntry: vi.fn(),
  toggleWindow: vi.fn(),
  getProcessesSnapshot: vi.fn(),
  getProcessIcons: vi.fn(),
  inspectFileLocks: vi.fn(),
  pickLockTargetPath: vi.fn(),
  setProcessTamed: vi.fn(),
  getHygieneStorageOverview: vi.fn(),
  scanHygieneCaches: vi.fn(),
  cancelHygieneScan: vi.fn(),
  getHygieneProjectRootSuggestions: vi.fn(),
  cleanHygieneCaches: vi.fn(),
  revealHygienePath: vi.fn(),
  openRecycleBin: vi.fn(),
  listStartupEntries: vi.fn(),
  getStartupBootTax: vi.fn(),
  openWindowsStartupSettings: vi.fn(),
  getMonitorSnapshot: vi.fn(),
  getMonitorTopConsumers: vi.fn(),
  updateMonitorConfig: vi.fn(),
  setFpsTracking: vi.fn(),
  resumeFpsTracking: vi.fn(),
  getPowerState: vi.fn(),
  getPowerTelemetry: vi.fn(),
  getSelfDiagnostics: vi.fn(),
  checkForUpdates: vi.fn(),
  openReleasePage: vi.fn(),
  downloadAndInstallUpdate: vi.fn(),
  cancelUpdateDownload: vi.fn(),
  getCalibrationSnapshot: vi.fn(),
  setCalibrationDismissed: vi.fn(),
  pickHygieneProjectRoot: vi.fn(),
  updateHygieneConfig: vi.fn(),
  startSessionMode: vi.fn(),
  endSessionMode: vi.fn(),
  dismissRecoveredSession: vi.fn(),
  updateSessionProfiles: vi.fn(),
}));

const mockEvents = vi.hoisted(() => ({
  moduleHealthEvent: { listen: vi.fn().mockResolvedValue(() => {}) },
  auditLogUpdatedEvent: { listen: vi.fn().mockResolvedValue(() => {}) },
  auditLogSnapshotEvent: { listen: vi.fn().mockResolvedValue(() => {}) },
  windowVisibilityEvent: { listen: vi.fn().mockResolvedValue(() => {}) },
  configUpdatedEvent: { listen: vi.fn().mockResolvedValue(() => {}) },
  hotkeyStatusUpdatedEvent: { listen: vi.fn().mockResolvedValue(() => {}) },
  mainNavigateEvent: { listen: vi.fn().mockResolvedValue(() => {}) },
  monitorTelemetryEvent: { listen: vi.fn().mockResolvedValue(() => {}) },
  monitorFpsEvent: { listen: vi.fn().mockResolvedValue(() => {}) },
  monitorIncidentsEvent: { listen: vi.fn().mockResolvedValue(() => {}) },
  powerStateEvent: { listen: vi.fn().mockResolvedValue(() => {}) },
  sessionStateEvent: { listen: vi.fn().mockResolvedValue(() => {}) },
  trayActionErrorEvent: { listen: vi.fn().mockResolvedValue(() => {}) },
  updateDownloadProgressEvent: { listen: vi.fn().mockResolvedValue(() => {}) },
  hygieneScanProgressEvent: { listen: vi.fn().mockResolvedValue(() => {}) },
}));

vi.mock("@/shared/ipc", () => ({
  commands: mockCommands,
  events: mockEvents,
}));

import { AppShell } from "./AppShell";

const baseBootstrap: AppBootstrap = {
  appVersion: "0.1.0",
  config: {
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
      projectScanRoots: [],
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
  configNotice: {
    code: "config_corrupt",
    message: "Restored defaults after corrupt config.",
    backupPath: "C:\\Users\\Test\\AppData\\Roaming\\Caliber\\config.json.corrupt.2026",
  },
  modules: [
    {
      id: "monitor",
      name: "Monitor",
      enabled: true,
      health: { state: "degraded", reason: "Scheduled for M3" },
    },
    {
      id: "power",
      name: "Power",
      enabled: true,
      health: { state: "running" },
    },
    {
      id: "processes",
      name: "Processes",
      enabled: true,
      health: { state: "degraded", reason: "Scheduled for M2" },
    },
    {
      id: "hygiene",
      name: "Hygiene",
      enabled: false,
      health: { state: "disabled" },
    },
  ],
  hotkeyStatus: { state: "registered", shortcut: "Alt+Space" },
  session: {
    status: "idle",
    mode: null,
    startedAt: null,
    knobs: [],
    notice: null,
  },
};

const sampleProcessesSnapshot: ProcessesSnapshot = {
  processes: [
    {
      pid: 3120,
      parentPid: null,
      name: "node.exe",
      exePath: "C:\\Program Files\\nodejs\\node.exe",
      commandLine: "node dev-server.js",
      creationTime: "133800000000000002",
      cpuTenths: 145,
      memoryKb: 102400,
      ioBytesPerSec: 0,
      priority: "normal",
      protected: false,
      protectedReason: null,
      accessLimited: false,
      hasWindow: false,
      tamed: false,
      listeningPorts: [3000],
    },
  ],
  ports: [
    {
      protocol: "tcp",
      localAddr: "127.0.0.1",
      localPort: 3000,
      state: "LISTEN",
      pid: 3120,
      processName: "node.exe",
      exePath: "C:\\Program Files\\nodejs\\node.exe",
      creationTime: "133800000000000002",
      protected: false,
      protectedReason: null,
      accessLimited: false,
    },
    {
      protocol: "tcp",
      localAddr: "0.0.0.0",
      localPort: 445,
      state: "LISTEN",
      pid: 4,
      processName: "System",
      exePath: null,
      creationTime: null,
      protected: true,
      protectedReason: "Core Windows kernel process",
      accessLimited: true,
    },
  ],
  accessLimitedCount: 1,
  ioReady: true,
  capturedAt: "2026-12-07T14:00:00Z",
};

const sampleMonitorSnapshot: MonitorSnapshot = {
  tick: {
    cpu: {
      name: "AMD Ryzen 7 7800X3D",
      usagePercent: 28.5,
      frequencyMhz: 4500,
      physicalCores: 8,
      logicalCores: 16,
      perCoreUsage: [20, 35, 25, 30],
      temperatureC: 58,
      temperatureSource: "hwinfo",
      coreTemperaturesC: [],
      powerWatts: 48.0,
    },
    ram: {
      totalBytes: 34_359_738_368,
      usedBytes: 15_032_385_536,
      availableBytes: 19_327_352_832,
      usagePercent: 43.8,
      commit: null,
    },
    gpu: null,
    sensorStatus: {
      state: "running",
      provider: "hwinfo",
      detail: "HWiNFO64 sensors active",
    },
    uptimeSeconds: 3660,
    timestampMs: 1_765_200_000_000,
  },
  history: [],
  systemInfo: {
    cpuName: "AMD Ryzen 7 7800X3D",
    cpuCores: 8,
    cpuThreads: 16,
    ramTotalBytes: 34_359_738_368,
    gpuName: null,
    gpuVramTotalBytes: null,
    osName: "Windows 11",
    osVersion: "24H2",
    hostname: "WORKSTATION",
    uptimeSeconds: 3660,
  },
  fps: {
    enabled: false,
    status: { state: "disabled" },
    provider: "none",
    presentmonAvailable: false,
    sample: null,
  },
  prometheus: { state: "disabled" },
  config: baseBootstrap.config.monitor,
  incidents: [],
};

describe("AppShell", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mockEvents.moduleHealthEvent.listen.mockResolvedValue(() => {});
    mockEvents.auditLogUpdatedEvent.listen.mockResolvedValue(() => {});
    mockEvents.configUpdatedEvent.listen.mockResolvedValue(() => {});
    mockEvents.hotkeyStatusUpdatedEvent.listen.mockResolvedValue(() => {});
    mockEvents.mainNavigateEvent.listen.mockResolvedValue(() => {});
    mockEvents.monitorTelemetryEvent.listen.mockResolvedValue(() => {});
    mockEvents.monitorFpsEvent.listen.mockResolvedValue(() => {});
    mockEvents.monitorIncidentsEvent.listen.mockResolvedValue(() => {});
    mockEvents.powerStateEvent.listen.mockResolvedValue(() => {});
    mockEvents.sessionStateEvent.listen.mockResolvedValue(() => {});
    mockEvents.trayActionErrorEvent.listen.mockResolvedValue(() => {});
    mockCommands.getLaunchAtSignIn.mockResolvedValue({
      status: "ok",
      data: "off",
    });
    mockCommands.getCalibrationSnapshot.mockResolvedValue({
      status: "ok",
      data: {
        capturedAt: "2026-12-15T14:00:00Z",
        isElevated: false,
        hotkeyStatus: { state: "registered", shortcut: "Alt+Space" },
        monitorEnabled: true,
        sensorsEnabled: true,
        nvmlDetected: false,
        hwinfoShm: "not_running",
        fpsEnabled: false,
        rtssShm: "not_running",
        inPerfLogUsers: false,
        presentmonAvailable: true,
        hygieneEnabled: true,
        projectScanRoots: [],
        powerEnabled: true,
      },
    });
    mockCommands.setCalibrationDismissed.mockResolvedValue({
      status: "ok",
      data: {
        ...baseBootstrap.config,
        calibration: { dismissed: true },
      },
    });
    mockCommands.getHygieneProjectRootSuggestions.mockResolvedValue({ status: "ok", data: [] });
    mockCommands.pickHygieneProjectRoot.mockResolvedValue({
      status: "ok",
      data: null,
    });
    mockCommands.updateHygieneConfig.mockResolvedValue({
      status: "ok",
      data: baseBootstrap.config,
    });
    const samplePowerSnapshot: PowerSnapshot = {
      keepAwake: {
        active: false,
        mode: "off",
        keepDisplayOn: true,
        durationMinutes: null,
        startedAt: null,
        expiresAt: null,
      },
      plans: [],
      activePlanGuid: null,
      previousPlanGuid: null,
      previousPlanName: null,
      modernStandbyLimited: false,
      plansError: null,
      smartIdle: {
        config: baseBootstrap.config.power.smartIdle,
        phase: { state: "disabled" },
        lastIdleSeconds: null,
        lastCpuPercent: null,
        lastNetKbps: null,
      },
      battery: {
        availability: "not_present",
        powerSource: "ac",
        chargeState: "unknown",
        chargePercent: null,
        powerMw: null,
        estimatedRuntimeSeconds: null,
        designedCapacityMwh: null,
        fullChargedCapacityMwh: null,
        currentCapacityMwh: null,
        healthPercent: null,
        wearPercent: null,
        cycleCount: null,
        voltageMv: null,
        batteryCount: 0,
        capacityRelative: false,
        degradedReason: null,
      },
      sleepLock: {
        available: true,
        systemLock: "clear",
        displayLock: "clear",
        awayModeExternal: false,
        hasExternalLock: false,
        unavailableReason: null,
      },
    };
    mockCommands.getPowerState.mockResolvedValue({
      status: "ok",
      data: samplePowerSnapshot,
    });
    mockCommands.getPowerTelemetry.mockResolvedValue({
      status: "ok",
      data: {
        battery: samplePowerSnapshot.battery,
        sleepLock: samplePowerSnapshot.sleepLock,
      },
    });
    mockCommands.getMonitorSnapshot.mockResolvedValue({
      status: "ok",
      data: sampleMonitorSnapshot,
    });
    mockCommands.getMonitorTopConsumers.mockResolvedValue({
      status: "ok",
      data: {
        cpuReady: true,
        topCpu: [],
        topMemory: [],
        capturedAtMs: 1_765_200_000_000,
      },
    });
    mockCommands.updateMonitorConfig.mockResolvedValue({
      status: "ok",
      data: baseBootstrap.config,
    });
    mockCommands.setFpsTracking.mockResolvedValue({
      status: "ok",
      data: sampleMonitorSnapshot.fps,
    });
    mockCommands.resumeFpsTracking.mockResolvedValue({
      status: "ok",
      data: sampleMonitorSnapshot.fps,
    });
    mockCommands.getSelfDiagnostics.mockResolvedValue({
      status: "ok",
      data: {
        processes: [
          {
            pid: 1001,
            name: "caliber.exe",
            role: "caliber_host",
            memoryBytes: 25_165_824,
            cpuUsagePercent: 0.4,
          },
          {
            pid: 1002,
            name: "msedgewebview2.exe",
            role: "web_view",
            memoryBytes: 85_983_232,
            cpuUsagePercent: 1.2,
          },
          {
            pid: 1003,
            name: "PresentMon.exe",
            role: "present_mon",
            memoryBytes: 12_582_912,
            cpuUsagePercent: 0.3,
          },
        ],
        hostMemoryBytes: 25_165_824,
        webviewMemoryBytes: 85_983_232,
        childMemoryBytes: 12_582_912,
        totalMemoryBytes: 123_731_968,
        rustBudgetBytes: 52_428_800,
        capturedAt: "2026-12-09T10:00:00Z",
      },
    });
    mockCommands.getAppBootstrap.mockResolvedValue({
      status: "ok",
      data: baseBootstrap,
    });
    mockCommands.listAuditEntries.mockResolvedValue({
      status: "ok",
      data: [] satisfies AuditEntry[],
    });
    mockCommands.getProcessesSnapshot.mockResolvedValue({
      status: "ok",
      data: sampleProcessesSnapshot,
    });
    mockCommands.getProcessIcons.mockResolvedValue({
      status: "ok",
      data: {},
    });
    mockCommands.getHygieneStorageOverview.mockResolvedValue({
      status: "ok",
      data: {
        driveRoot: "C:\\",
        totalBytes: 500_000_000_000,
        freeBytes: 120_000_000_000,
        usedBytes: 380_000_000_000,
        otherDrives: [],
        recycleBinBytes: 12_582_912,
        recycleBinItems: 4,
        capturedAt: "2026-12-08T12:00:00Z",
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
  });

  it("changes the interface size with Ctrl and +, −, or 0", async () => {
    render(<AppShell />);
    await screen.findByRole("heading", { name: "Monitor" });
    fireEvent.keyDown(window, { key: "6", ctrlKey: true });
    const sizes = within(screen.getByRole("group", { name: "Interface Size" }));
    const press = (key: string, shiftKey = false) => {
      fireEvent.keyDown(window, { key, ctrlKey: true, shiftKey });
      return sizes.getByRole("button", { pressed: true }).textContent;
    };

    expect(press("0")).toBe("100%");
    expect(press("=")).toBe("110%");
    expect(press("+", true)).toBe("125%");
    expect(press("-")).toBe("110%");
    expect(press("0")).toBe("100%");
  });

  it("renders bootstrap view, config recovery notice, and keyboard navigation to Settings", async () => {
    render(<AppShell />);

    await waitFor(() => {
      expect(
        screen.getByRole("heading", { name: "Monitor" }),
      ).toBeInTheDocument();
    });

    expect(screen.getByText("Configuration Recovered")).toBeInTheDocument();

    fireEvent.keyDown(window, { key: "6", ctrlKey: true });
    expect(
      screen.getByRole("heading", { name: "Settings" }),
    ).toBeInTheDocument();

    mockCommands.setModuleEnabled.mockResolvedValueOnce({
      status: "ok",
      data: {
        id: "hygiene",
        name: "Hygiene",
        enabled: true,
        health: { state: "degraded", reason: "Scheduled for M2" },
      },
    });

    const hygieneSwitch = screen.getByRole("switch", {
      name: "Toggle Hygiene module",
    });
    expect(hygieneSwitch).toHaveAttribute("aria-checked", "false");
    fireEvent.click(hygieneSwitch);

    await waitFor(() => {
      expect(mockCommands.setModuleEnabled).toHaveBeenCalledWith(
        "hygiene",
        true,
      );
    });
  });

  it("shows neither an empty Audit Log nor a module count before they are known", async () => {
    const boot = await mockCommands.getAppBootstrap();
    let answerBoot!: (value: typeof boot) => void;
    mockCommands.getAppBootstrap.mockReturnValueOnce(
      new Promise((resolve) => {
        answerBoot = resolve;
      }),
    );
    let answerAudit!: (value: { status: "ok"; data: AuditEntry[] }) => void;
    mockCommands.listAuditEntries.mockReturnValueOnce(
      new Promise((resolve) => {
        answerAudit = resolve;
      }),
    );
    render(<AppShell />);
    expect(screen.queryByText(/of 4 on/)).not.toBeInTheDocument();

    await act(async () => answerBoot(boot));
    expect(screen.getByText(/of 4 on/)).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: /Audit Log/i }));
    expect(screen.getByText("Reading local audit log...")).toBeInTheDocument();
    expect(screen.queryByText("No recorded actions yet")).toBeNull();

    await act(async () => answerAudit({ status: "ok", data: [] }));
    expect(screen.getByText("No recorded actions yet")).toBeInTheDocument();
  });

  it("renders empty and populated Audit Log states", async () => {
    render(<AppShell />);
    await waitFor(() => {
      expect(
        screen.getByRole("heading", { name: "Monitor" }),
      ).toBeInTheDocument();
    });

    fireEvent.click(screen.getByRole("button", { name: /Audit Log/i }));
    expect(screen.getByText("No recorded actions yet")).toBeInTheDocument();

    mockCommands.listAuditEntries.mockResolvedValueOnce({
      status: "ok",
      data: [
        {
          id: "1",
          timestamp: "2026-12-07T12:00:00Z",
          module: "shell",
          action: "module.disable",
          target: "hygiene",
          dryRun: false,
          outcome: "success",
          undoHint: "Enable Hygiene in Settings",
          undoAction: null,
          undoesEntryId: null,
          errorCode: null,
        },
      ],
    });

    fireEvent.click(screen.getByRole("button", { name: "Refresh" }));
    await waitFor(() => {
      expect(screen.getByText("Disable module")).toHaveAttribute(
        "title",
        "module.disable",
      );
    });

    fireEvent.change(screen.getByLabelText("Filter audit entries"), {
      target: { value: "nonexistent" },
    });
    expect(screen.getByText("No matching audit entries")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Clear filters" }));
    expect(screen.getByText("Disable module")).toBeInTheDocument();
  });

  it("supports titlebar command palette trigger, sidebar collapse, and theme segmented control", async () => {
    mockCommands.toggleWindow.mockResolvedValue({ status: "ok", data: true });
    mockCommands.updateShellSettings.mockResolvedValue({
      status: "ok",
      data: { ...baseBootstrap.config, theme: "light" },
    });

    render(<AppShell />);
    await waitFor(() => {
      expect(
        screen.getByRole("heading", { name: "Monitor" }),
      ).toBeInTheDocument();
    });

    fireEvent.click(
      screen.getByRole("button", { name: /^Search commands, ports, power/ }),
    );
    expect(mockCommands.toggleWindow).toHaveBeenCalledWith("palette");

    const collapseBtn = screen.getByRole("button", { name: "Collapse sidebar" });
    fireEvent.click(collapseBtn);
    expect(
      screen.getByRole("button", { name: "Expand sidebar" }),
    ).toBeInTheDocument();

    fireEvent.keyDown(window, { key: "6", ctrlKey: true });
    fireEvent.click(screen.getByRole("button", { name: "Light" }));
    await waitFor(() => {
      expect(mockCommands.updateShellSettings).toHaveBeenCalledWith(
        "light",
        false,
      );
    });

    mockCommands.updatePaletteShortcut.mockResolvedValueOnce({
      status: "ok",
      data: { state: "registered", shortcut: "Ctrl+Alt+Space" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Ctrl+Alt+Space" }));
    await waitFor(() => {
      expect(mockCommands.updatePaletteShortcut).toHaveBeenCalledWith(
        "Ctrl+Alt+Space",
      );
    });
  });

  it("deduplicates audit entries when auditLogUpdatedEvent races with initial load", async () => {
    let emitAudit:
      | ((event: { payload: AuditLogUpdatedEvent }) => void)
      | undefined;
    mockEvents.auditLogUpdatedEvent.listen.mockImplementation((cb) => {
      emitAudit = cb;
      return Promise.resolve(() => {});
    });

    let resolveInitialAudit!: (value: {
      status: "ok";
      data: AuditEntry[];
    }) => void;
    mockCommands.listAuditEntries.mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          resolveInitialAudit = resolve;
        }),
    );

    const makeEntry = (id: string, action: string): AuditEntry => ({
      id,
      timestamp: `2026-12-08T12:00:0${id}Z`,
      module: "shell",
      action,
      target: `target-${id}`,
      dryRun: false,
      outcome: "success",
      undoHint: null,
      undoAction: null,
      undoesEntryId: null,
      errorCode: null,
    });

    const entry1 = makeEntry("1", "action.initial.older");
    const entry2 = makeEntry("2", "action.raced.overlap");
    const entry3 = makeEntry("3", "action.live.before.load");
    const entry4 = makeEntry("4", "action.live.after.load");

    render(<AppShell />);

    await waitFor(() => {
      expect(emitAudit).toBeDefined();
    });

    // Live events arrive before initial listAuditEntries resolves.
    act(() => {
      emitAudit?.({ payload: { entry: entry2 } });
      emitAudit?.({ payload: { entry: entry3 } });
    });

    // Initial load resolves with overlapping entry2 and older entry1.
    await act(async () => {
      resolveInitialAudit({ status: "ok", data: [entry2, entry1] });
      await Promise.resolve();
    });

    // Duplicate live event for entry2 + fresh live event for entry4 after initial load.
    act(() => {
      emitAudit?.({ payload: { entry: entry2 } });
      emitAudit?.({ payload: { entry: entry4 } });
    });

    fireEvent.click(screen.getByRole("button", { name: /Audit Log/i }));

    await waitFor(() => {
      expect(screen.getByText("Action Live After Load")).toHaveAttribute(
        "title",
        "action.live.after.load",
      );
    });

    expect(screen.getAllByText("Action Raced Overlap")).toHaveLength(1);
    expect(screen.getAllByText("Action Live Before Load")).toHaveLength(1);
    expect(screen.getAllByText("Action Initial Older")).toHaveLength(1);
    expect(screen.getAllByText("Action Live After Load")).toHaveLength(1);
  });

  it("preserves concurrent auditLogUpdatedEvent arrivals without duplicates during manual loadAuditEntries", async () => {
    let emitAudit:
      | ((event: { payload: AuditLogUpdatedEvent }) => void)
      | undefined;
    mockEvents.auditLogUpdatedEvent.listen.mockImplementation((cb) => {
      emitAudit = cb;
      return Promise.resolve(() => {});
    });

    const makeEntry = (id: string, action: string): AuditEntry => ({
      id,
      timestamp: `2026-12-08T12:10:0${id}Z`,
      module: "shell",
      action,
      target: `target-${id}`,
      dryRun: false,
      outcome: "success",
      undoHint: null,
      undoAction: null,
      undoesEntryId: null,
      errorCode: null,
    });

    const initialEntry = makeEntry("1", "action.boot");
    const backendEntry = makeEntry("2", "action.backend.refreshed");
    const concurrentLiveEntry = makeEntry("3", "action.live.during.refresh");

    type AuditResult = { status: "ok"; data: AuditEntry[] };
    let resolveManualRefresh!: (value: AuditResult) => void;

    mockCommands.listAuditEntries
      .mockResolvedValueOnce({ status: "ok", data: [initialEntry] })
      .mockImplementationOnce(
        () =>
          new Promise<AuditResult>((resolve) => {
            resolveManualRefresh = resolve;
          }),
      );

    render(<AppShell />);
    await waitFor(() => {
      expect(
        screen.getByRole("heading", { name: "Monitor" }),
      ).toBeInTheDocument();
      expect(emitAudit).toBeDefined();
    });

    fireEvent.click(screen.getByRole("button", { name: /Audit Log/i }));
    expect(screen.getByText("Action Boot")).toHaveAttribute(
      "title",
      "action.boot",
    );

    // Start manual Refresh while listAuditEntries stays pending.
    fireEvent.click(screen.getByRole("button", { name: "Refresh" }));
    expect(mockCommands.listAuditEntries).toHaveBeenCalledTimes(2);
    expect(screen.getByText("Reading local audit log...")).toBeInTheDocument();

    // Live audit events arrive while manual Refresh is still in flight (including one overlapping backendEntry).
    act(() => {
      emitAudit?.({ payload: { entry: backendEntry } });
      emitAudit?.({ payload: { entry: concurrentLiveEntry } });
    });

    // Manual Refresh resolves with backend snapshot missing concurrentLiveEntry -> must merge both cleanly.
    await act(async () => {
      resolveManualRefresh({
        status: "ok",
        data: [backendEntry, initialEntry],
      });
      await Promise.resolve();
    });

    expect(screen.getAllByText("Action Live During Refresh")).toHaveLength(1);
    expect(screen.getAllByText("Action Backend Refreshed")).toHaveLength(1);
    expect(screen.getAllByText("Action Boot")).toHaveLength(1);
  });

  it("routes mainNavigateEvent (including same-section deep-links) and Ctrl+1..6 through navigateTo with fresh nonce", async () => {
    let emitNavigate:
      | ((event: { payload: MainNavigateEvent }) => void)
      | undefined;
    mockEvents.mainNavigateEvent.listen.mockImplementation((cb) => {
      emitNavigate = cb;
      return Promise.resolve(() => {});
    });

    render(<AppShell />);

    await waitFor(() => {
      expect(
        screen.getByRole("heading", { name: "Monitor" }),
      ).toBeInTheDocument();
      expect(emitNavigate).toBeDefined();
    });

    // First deep-link navigates to Processes and filters to port 3000.
    act(() => {
      emitNavigate?.({
        payload: { section: "processes", query: "port:3000" },
      });
    });

    await waitFor(() => {
      expect(
        screen.getByRole("heading", { name: "Processes" }),
      ).toBeInTheDocument();
      expect(screen.getByText(":3000")).toBeInTheDocument();
    });
    expect(screen.queryByText(":445")).not.toBeInTheDocument();

    // User clears the search filter so port 445 becomes visible again.
    fireEvent.change(screen.getByLabelText("Filter processes and ports"), {
      target: { value: "" },
    });
    expect(screen.getByText(":445")).toBeInTheDocument();

    // Repeated same-section deep-link with identical query re-applies via fresh nonce.
    act(() => {
      emitNavigate?.({
        payload: { section: "processes", query: "port:3000" },
      });
    });

    await waitFor(() => {
      expect(screen.queryByText(":445")).not.toBeInTheDocument();
    });
    expect(screen.getByText(":3000")).toBeInTheDocument();

    // Ctrl+6 routes through navigateTo and moves focus to the Settings <h1>.
    fireEvent.keyDown(window, { key: "6", ctrlKey: true });
    const settingsHeading = await screen.findByRole("heading", {
      name: "Settings",
    });
    await waitFor(() => {
      expect(settingsHeading).toHaveFocus();
    });
  });

  it("shows failed-stop error badge even when disabled and preserves shortcut draft on conflict or error", async () => {
    mockCommands.getAppBootstrap.mockResolvedValueOnce({
      status: "ok",
      data: {
        ...baseBootstrap,
        modules: baseBootstrap.modules.map((mod) =>
          mod.id === "hygiene"
            ? {
                ...mod,
                enabled: false,
                health: {
                  state: "error",
                  code: "module_stop_failed",
                  message: "Stop hook timed out",
                },
              }
            : mod,
        ),
      },
    });

    render(<AppShell />);

    await waitFor(() => {
      expect(
        screen.getByRole("heading", { name: "Monitor" }),
      ).toBeInTheDocument();
    });

    fireEvent.keyDown(window, { key: "6", ctrlKey: true });
    await screen.findByRole("heading", { name: "Settings" });

    expect(screen.getByText("Error (module_stop_failed)")).toBeInTheDocument();

    const input = screen.getByLabelText(
      "Custom Command Palette global shortcut",
    );
    fireEvent.change(input, { target: { value: "Ctrl+Shift+Z" } });

    mockCommands.updatePaletteShortcut.mockResolvedValueOnce({
      status: "ok",
      data: {
        state: "conflict",
        shortcut: "Ctrl+Shift+Z",
        reason: "Already registered by another app",
      },
    });
    fireEvent.click(screen.getByRole("button", { name: "Apply" }));
    await waitFor(() => {
      expect(mockCommands.updatePaletteShortcut).toHaveBeenCalledWith(
        "Ctrl+Shift+Z",
      );
    });
    expect(input).toHaveValue("Ctrl+Shift+Z");

    mockCommands.updatePaletteShortcut.mockResolvedValueOnce({
      status: "error",
      error: {
        code: "shortcut_invalid",
        category: "user",
        message: "Unsupported shortcut syntax",
        detail: null,
        recoverable: true,
      },
    });
    fireEvent.click(screen.getByRole("button", { name: "Apply" }));
    await waitFor(() => {
      expect(
        screen.getByText(/Unsupported shortcut syntax/i),
      ).toBeInTheDocument();
    });
    expect(input).toHaveValue("Ctrl+Shift+Z");

    mockCommands.updatePaletteShortcut.mockResolvedValueOnce({
      status: "ok",
      data: { state: "registered", shortcut: "Ctrl+Shift+Z" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Apply" }));
    await waitFor(() => {
      expect(screen.getByRole("button", { name: "Apply" })).toBeDisabled();
    });
    expect(input).toHaveValue("Ctrl+Shift+Z");
  });

  it("retains Processes/Hygiene sub-tabs and Hygiene scan results across sidebar switches and clears Hygiene scan state on disable", async () => {
    const enabledBootstrap: AppBootstrap = {
      ...baseBootstrap,
      modules: baseBootstrap.modules.map((mod) =>
        mod.id === "hygiene"
          ? { ...mod, enabled: true, health: { state: "running" } }
          : mod,
      ),
    };
    mockCommands.getAppBootstrap.mockResolvedValueOnce({
      status: "ok",
      data: enabledBootstrap,
    });
    mockCommands.scanHygieneCaches.mockResolvedValue({
      status: "ok",
      data: {
        storageOverview: {
          driveRoot: "C:\\",
          totalBytes: 500_000_000_000,
          freeBytes: 120_000_000_000,
          usedBytes: 380_000_000_000,
          otherDrives: [],
          recycleBinBytes: 12_582_912,
          recycleBinItems: 4,
          capturedAt: "2026-12-08T12:00:00Z",
        },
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
        scannedAt: "2026-12-08T12:00:00Z",
        warnings: [],
        incomplete: false,
        finishedLocations: 1,
        totalLocations: 1,
      },
    });
    mockCommands.listStartupEntries.mockResolvedValue({
      status: "ok",
      data: {
        entries: [],
        readOnlyCount: 0,
        migratedLegacyCount: 0,
        warnings: [],
        capturedAt: "2026-12-08T12:00:00Z",
      },
    });
    mockCommands.getStartupBootTax.mockResolvedValue({
      status: "ok",
      data: {
        cpuReady: true,
        footprints: [],
        uniqueRoots: [],
        capturedAt: "2026-12-08T12:00:00Z",
      },
    });

    const consoleErrorSpy = vi
      .spyOn(console, "error")
      .mockImplementation(() => {});
    try {
      render(<AppShell />);

      await waitFor(() => {
        expect(
          screen.getByRole("heading", { name: "Monitor" }),
        ).toBeInTheDocument();
      });

      const nav = screen.getByRole("navigation", { name: "Workbench" });

      // Switch to Processes, pick Processes sub-tab, switch away to Monitor, then return.
      fireEvent.click(within(nav).getByRole("button", { name: "Processes" }));
      await waitFor(() => {
        expect(screen.getByText(":3000")).toBeInTheDocument();
      });
      const procTabs = screen.getByRole("group", {
        name: "Processes view mode",
      });
      fireEvent.click(within(procTabs).getByRole("button", { name: "Processes" }));
      expect(screen.getByText("node.exe")).toBeInTheDocument();

      fireEvent.click(within(nav).getByRole("button", { name: "Monitor" }));
      expect(
        screen.getByRole("heading", { name: "Monitor" }),
      ).toBeInTheDocument();

      fireEvent.click(within(nav).getByRole("button", { name: "Processes" }));
      await waitFor(() => {
        expect(screen.getByText("node.exe")).toBeInTheDocument();
      });
      expect(
        within(
          screen.getByRole("group", { name: "Processes view mode" }),
        ).getByRole("button", { name: "Processes" }),
      ).toHaveAttribute("aria-pressed", "true");

      // Switch to Hygiene, run dry-run scan, switch to Startup tab, navigate away and return.
      fireEvent.click(within(nav).getByRole("button", { name: "Hygiene" }));
      fireEvent.click(
        screen.getByRole("button", { name: "Scan Caches" }),
      );
      await waitFor(() => {
        expect(screen.getByText("Cargo Registry Cache")).toBeInTheDocument();
      });

      fireEvent.click(screen.getByRole("button", { name: "Startup" }));
      await waitFor(() => {
        expect(screen.getByText("No startup apps found")).toBeInTheDocument();
      });

      // Navigate away to Monitor and back to Hygiene: sub-tab and scan report both survive.
      fireEvent.click(within(nav).getByRole("button", { name: "Monitor" }));
      fireEvent.click(within(nav).getByRole("button", { name: "Hygiene" }));
      const startupTabBtn = await screen.findByRole("button", {
        name: "Startup",
      });
      expect(startupTabBtn).toHaveAttribute("aria-pressed", "true");

      fireEvent.click(screen.getByRole("button", { name: "Clean Up" }));
      expect(screen.getByText("Cargo Registry Cache")).toBeInTheDocument();

      // Disable Hygiene in Settings -> clears cached scan report so re-enable starts fresh.
      mockCommands.setModuleEnabled
        .mockResolvedValueOnce({
          status: "ok",
          data: {
            id: "hygiene",
            name: "Hygiene",
            enabled: false,
            health: { state: "disabled" },
          },
        })
        .mockResolvedValueOnce({
          status: "ok",
          data: {
            id: "hygiene",
            name: "Hygiene",
            enabled: true,
            health: { state: "running" },
          },
        });

      fireEvent.keyDown(window, { key: "6", ctrlKey: true });
      await screen.findByRole("heading", { name: "Settings" });

      fireEvent.click(
        screen.getByRole("switch", { name: "Toggle Hygiene module" }),
      );
      await waitFor(() => {
        expect(mockCommands.setModuleEnabled).toHaveBeenCalledWith(
          "hygiene",
          false,
        );
      });

      fireEvent.click(
        screen.getByRole("switch", { name: "Toggle Hygiene module" }),
      );
      await waitFor(() => {
        expect(mockCommands.setModuleEnabled).toHaveBeenCalledWith(
          "hygiene",
          true,
        );
      });

      fireEvent.click(within(nav).getByRole("button", { name: "Hygiene" }));
      expect(screen.getByText("Nothing is deleted by a scan")).toBeInTheDocument();
      expect(screen.queryByText("Cargo Registry Cache")).not.toBeInTheDocument();

      // Re-scan, then verify configUpdatedEvent disabling Hygiene also clears cached scan state.
      fireEvent.click(
        screen.getByRole("button", { name: "Scan Caches" }),
      );
      await waitFor(() => {
        expect(screen.getByText("Cargo Registry Cache")).toBeInTheDocument();
      });

      const configListenCall =
        mockEvents.configUpdatedEvent.listen.mock.calls[0]?.[0] as
          | ((event: { payload: { config: AppBootstrap["config"] } }) => void)
          | undefined;
      expect(configListenCall).toBeDefined();
      act(() => {
        configListenCall?.({
          payload: {
            config: {
              ...enabledBootstrap.config,
              modules: {
                ...enabledBootstrap.config.modules,
                hygiene: false,
              },
            },
          },
        });
      });

      expect(screen.getByText("Hygiene module is disabled")).toBeInTheDocument();
      expect(screen.queryByText("Cargo Registry Cache")).not.toBeInTheDocument();

      await act(async () => {
        configListenCall?.({
          payload: {
            config: {
              ...enabledBootstrap.config,
              modules: {
                ...enabledBootstrap.config.modules,
                hygiene: true,
              },
            },
          },
        });
        await Promise.resolve();
      });

      await waitFor(() => {
        expect(
          screen.getByText("Nothing is deleted by a scan"),
        ).toBeInTheDocument();
      });
      expect(screen.queryByText("Cargo Registry Cache")).not.toBeInTheDocument();

      // Re-scan, then verify moduleHealthEvent reporting Hygiene disabled also clears cached scan state.
      fireEvent.click(
        screen.getByRole("button", { name: "Scan Caches" }),
      );
      await waitFor(() => {
        expect(screen.getByText("Cargo Registry Cache")).toBeInTheDocument();
      });

      const healthListenCall =
        mockEvents.moduleHealthEvent.listen.mock.calls[0]?.[0] as
          | ((event: {
              payload: {
                module: string;
                health: { state: "running" | "disabled" };
              };
            }) => void)
          | undefined;
      expect(healthListenCall).toBeDefined();
      act(() => {
        healthListenCall?.({
          payload: { module: "hygiene", health: { state: "disabled" } },
        });
      });

      expect(screen.getByText("Hygiene module is disabled")).toBeInTheDocument();
      expect(screen.queryByText("Cargo Registry Cache")).not.toBeInTheDocument();

      await act(async () => {
        healthListenCall?.({
          payload: { module: "hygiene", health: { state: "running" } },
        });
        await Promise.resolve();
      });

      await waitFor(() => {
        expect(
          screen.getByText("Nothing is deleted by a scan"),
        ).toBeInTheDocument();
      });
      expect(screen.queryByText("Cargo Registry Cache")).not.toBeInTheDocument();

      expect(consoleErrorSpy).not.toHaveBeenCalled();
    } finally {
      consoleErrorSpy.mockRestore();
    }
  });

  it("preserves per-section scroll positions synchronously inside View Transitions and scrolls active section to top on re-click", async () => {
    const originalDescriptor = Object.getOwnPropertyDescriptor(
      document,
      "startViewTransition",
    );
    let scrollObservedInsideCallback: number | null = null;
    let resolveFinished!: () => void;

    Object.defineProperty(document, "startViewTransition", {
      configurable: true,
      writable: true,
      value: vi.fn((cb?: ViewTransitionUpdateCallback) => {
        if (typeof cb === "function") {
          void cb();
        }
        const mainEl = document.querySelector("main");
        scrollObservedInsideCallback = mainEl ? mainEl.scrollTop : null;
        const finished = new Promise<void>((resolve) => {
          resolveFinished = resolve;
        });
        return {
          finished,
          ready: Promise.resolve(),
          updateCallbackDone: Promise.resolve(),
          types: new Set<string>(),
          skipTransition: () => {},
        } as unknown as ViewTransition;
      }),
    });

    try {
      render(<AppShell />);

      await waitFor(() => {
        expect(
          screen.getByRole("heading", { name: "Monitor" }),
        ).toBeInTheDocument();
      });

      const nav = screen.getByRole("navigation", { name: "Workbench" });
      const main = screen.getByRole("main");
      const scrollToSpy = vi.fn((opts?: ScrollToOptions | number) => {
        if (typeof opts === "object" && opts && typeof opts.top === "number") {
          main.scrollTop = opts.top;
        }
      });
      main.scrollTo = scrollToSpy as typeof main.scrollTo;

      // Navigate to Audit Log and scroll down to 420px.
      fireEvent.click(within(nav).getByRole("button", { name: "Audit Log" }));
      await act(async () => {
        resolveFinished();
        await Promise.resolve();
      });
      expect(
        screen.getByRole("heading", { name: "Audit Log" }),
      ).toBeInTheDocument();

      main.scrollTop = 420;

      // Switch to Settings -> scrollTop must be set to 0 SYNCHRONOUSLY inside startViewTransition callback.
      fireEvent.click(within(nav).getByRole("button", { name: "Settings" }));
      expect(scrollObservedInsideCallback).toBe(0);
      expect(main.scrollTop).toBe(0);
      await act(async () => {
        resolveFinished();
        await Promise.resolve();
      });

      // Scroll Settings down to 180px, then switch back to Audit Log -> restores 420px synchronously.
      main.scrollTop = 180;
      fireEvent.click(within(nav).getByRole("button", { name: "Audit Log" }));
      expect(scrollObservedInsideCallback).toBe(420);
      expect(main.scrollTop).toBe(420);
      await act(async () => {
        resolveFinished();
        await Promise.resolve();
      });

      // Clicking the already-active Audit Log nav item smoothly scrolls back to top (0).
      fireEvent.click(within(nav).getByRole("button", { name: "Audit Log" }));
      expect(scrollToSpy).toHaveBeenCalledWith({ top: 0, behavior: "smooth" });
      expect(main.scrollTop).toBe(0);

      // Switching back to Settings still remembers its 180px position.
      fireEvent.click(within(nav).getByRole("button", { name: "Settings" }));
      expect(scrollObservedInsideCallback).toBe(180);
      expect(main.scrollTop).toBe(180);
      await act(async () => {
        resolveFinished();
        await Promise.resolve();
      });
    } finally {
      if (originalDescriptor) {
        Object.defineProperty(document, "startViewTransition", originalDescriptor);
      } else {
        Reflect.deleteProperty(document, "startViewTransition");
      }
    }
  });

  it("renders_settings_monitor_exporter_and_loads_self_diagnostics_on_demand", async () => {
    const monitorDisabledBootstrap: AppBootstrap = {
      ...baseBootstrap,
      config: {
        ...baseBootstrap.config,
        modules: {
          ...baseBootstrap.config.modules,
          monitor: false,
        },
      },
      modules: baseBootstrap.modules.map((mod) =>
        mod.id === "monitor"
          ? { ...mod, enabled: false, health: { state: "disabled" } }
          : mod,
      ),
    };
    mockCommands.getAppBootstrap.mockResolvedValueOnce({
      status: "ok",
      data: monitorDisabledBootstrap,
    });

    render(<AppShell />);

    await waitFor(() => {
      expect(
        screen.getByRole("heading", { name: "Monitor" }),
      ).toBeInTheDocument();
    });

    // Navigate to Settings via Ctrl+6
    fireEvent.keyDown(window, { key: "6", ctrlKey: true });
    await screen.findByRole("heading", { name: "Settings" });

    // Monitor description must remove sidecar wording and describe native FPS + Prometheus.
    expect(screen.queryByText(/sidecar/i)).not.toBeInTheDocument();
    expect(
      screen.getByText(
        "Hardware telemetry, read-only HWiNFO64 & ACPI sensors, native FPS tracking, Mini Mode, and local Prometheus exporter",
      ),
    ).toBeInTheDocument();

    // Monitor & Exporter section is usable even when Monitor module is disabled.
    expect(
      screen.getByRole("heading", { name: "Monitor & Exporter" }),
    ).toBeInTheDocument();

    mockCommands.updateMonitorConfig.mockResolvedValueOnce({
      status: "ok",
      data: {
        ...monitorDisabledBootstrap.config,
        monitor: {
          ...monitorDisabledBootstrap.config.monitor,
          prometheusEnabled: true,
        },
      },
    });

    const promSwitch = screen.getByRole("switch", {
      name: /Local Prometheus Exporter/i,
    });
    fireEvent.click(promSwitch);

    await waitFor(() => {
      expect(mockCommands.updateMonitorConfig).toHaveBeenCalledWith({
        ...monitorDisabledBootstrap.config.monitor,
        prometheusEnabled: true,
      });
    });

    // Port validation happens AFTER interaction; invalid port (80) shows aria-invalid="true" + error and never saves.
    const portInput = screen.getByLabelText("Prometheus Port");
    expect(portInput).not.toHaveAttribute("aria-invalid", "true");
    expect(portInput).toHaveAttribute("aria-describedby");

    fireEvent.change(portInput, { target: { value: "80" } });
    expect(portInput).toHaveAttribute("aria-invalid", "true");
    expect(
      screen.getByText(/Enter a whole port number between 1024 and 65535/i),
    ).toBeInTheDocument();

    fireEvent.submit(portInput.closest("form")!);
    expect(mockCommands.updateMonitorConfig).toHaveBeenCalledTimes(1);

    // Turning off Hardware Sensors disables ACPI Thermal Zone Fallback.
    const acpiSwitch = screen.getByRole("switch", {
      name: /ACPI Thermal Zone Fallback/i,
    });
    expect(acpiSwitch).not.toBeDisabled();
    mockCommands.updateMonitorConfig.mockResolvedValueOnce({
      status: "ok",
      data: {
        ...monitorDisabledBootstrap.config,
        monitor: {
          ...monitorDisabledBootstrap.config.monitor,
          prometheusEnabled: true,
          sensorsEnabled: false,
        },
      },
    });
    fireEvent.click(
      screen.getByRole("switch", {
        name: /Hardware Sensors/i,
      }),
    );
    await waitFor(() => {
      expect(acpiSwitch).toBeDisabled();
    });

    // Valid port saves cleanly.
    mockCommands.updateMonitorConfig.mockResolvedValueOnce({
      status: "ok",
      data: {
        ...monitorDisabledBootstrap.config,
        monitor: {
          ...monitorDisabledBootstrap.config.monitor,
          prometheusEnabled: true,
          sensorsEnabled: false,
          prometheusPort: 9500,
        },
      },
    });
    fireEvent.change(portInput, { target: { value: "9500" } });
    expect(portInput).not.toHaveAttribute("aria-invalid", "true");
    fireEvent.submit(portInput.closest("form")!);

    await waitFor(() => {
      expect(mockCommands.updateMonitorConfig).toHaveBeenCalledWith({
        ...monitorDisabledBootstrap.config.monitor,
        prometheusEnabled: true,
        sensorsEnabled: false,
        prometheusPort: 9500,
      });
    });

    // Self-Footprint Diagnostics: zero automatic polling until user clicks Refresh.
    expect(
      screen.getByRole("heading", { name: "Self-Footprint Diagnostics" }),
    ).toBeInTheDocument();
    expect(mockCommands.getSelfDiagnostics).not.toHaveBeenCalled();

    const diagnosticsSection = screen
      .getByRole("heading", { name: "Self-Footprint Diagnostics" })
      .closest("section")!;
    fireEvent.click(
      within(diagnosticsSection).getByRole("button", { name: /Refresh/i }),
    );

    await waitFor(() => {
      expect(mockCommands.getSelfDiagnostics).toHaveBeenCalledTimes(1);
      expect(screen.getByText("caliber.exe")).toBeInTheDocument();
    });

    // Verify <meter> and breakdown values (24 MB host / 50 MB budget / 82 MB WebView2 / 12 MB PresentMon / 118 MB total).
    expect(diagnosticsSection.querySelector("meter")).not.toBeNull();
    expect(screen.getAllByText(/24(\.0)? MB/).length).toBeGreaterThan(0);
    expect(screen.getByText(/50(\.0)? MB/)).toBeInTheDocument();
    expect(screen.getAllByText(/82(\.0)? MB/).length).toBeGreaterThan(0);
    expect(screen.getAllByText(/12(\.0)? MB/).length).toBeGreaterThan(0);
    expect(screen.getByText(/118(\.0)? MB/)).toBeInTheDocument();

    const headers = diagnosticsSection.querySelectorAll('th[scope="col"]');
    expect(headers).toHaveLength(5);
  });

  it("clicking Inspect CPU or a Top Active chip in Monitor opens Processes tab sorted by CPU with row spotlight (never Port Finder)", async () => {
    mockCommands.getMonitorTopConsumers.mockResolvedValue({
      status: "ok",
      data: {
        cpuReady: true,
        topCpu: [
          {
            pid: 3120,
            name: "node.exe",
            processCount: 1,
            cpuUsagePercent: 14.5,
            memoryBytes: 104_857_600,
          },
        ],
        topMemory: [],
        capturedAtMs: 1_765_200_000_000,
      },
    });

    render(<AppShell />);

    // Wait for Monitor Top Active chip to appear.
    const chip = await screen.findByRole("button", {
      name: "Inspect node.exe (14.5% CPU) in Processes",
    });
    fireEvent.click(chip);

    // Must land directly on Processes explorer tab (not Port Finder), sorted CPU desc, with PID 3120 spotlighted.
    await waitFor(() => {
      expect(
        screen.getByRole("columnheader", { name: "CPU" }),
      ).toHaveAttribute("aria-sort", "descending");
    });
    const nodeRow = screen
      .getByLabelText("CPU priority for node.exe PID 3120")
      .closest("tr");
    expect(nodeRow).toHaveAttribute("data-spotlight", "true");
    expect(screen.getByLabelText("Filter processes and ports")).toHaveValue("");
  });

  it("navigating away from disabled Processes clears pending deep-link so later enable opens normally", async () => {
    const disabledProcessesBootstrap: AppBootstrap = {
      ...baseBootstrap,
      config: {
        ...baseBootstrap.config,
        modules: {
          ...baseBootstrap.config.modules,
          processes: false,
        },
      },
      modules: baseBootstrap.modules.map((m) =>
        m.id === "processes"
          ? { ...m, enabled: false, health: { state: "disabled" } }
          : m,
      ),
    };
    mockCommands.getAppBootstrap.mockResolvedValue({
      status: "ok",
      data: disabledProcessesBootstrap,
    });
    mockCommands.getMonitorTopConsumers.mockResolvedValue({
      status: "ok",
      data: {
        cpuReady: true,
        topCpu: [
          {
            pid: 9999,
            name: "gone.exe",
            processCount: 1,
            cpuUsagePercent: 32.0,
            memoryBytes: 50_000_000,
          },
        ],
        topMemory: [],
        capturedAtMs: 1_765_200_000_000,
      },
    });
    mockCommands.setModuleEnabled.mockResolvedValue({
      status: "ok",
      data: {
        id: "processes",
        name: "Processes",
        enabled: true,
        health: { state: "running" },
      },
    });

    render(<AppShell />);

    // 1. Click Top Active chip while Processes is disabled -> lands on disabled Processes view.
    const chip = await screen.findByRole("button", {
      name: "Inspect gone.exe (32.0% CPU) in Processes",
    });
    fireEvent.click(chip);
    await waitFor(() => {
      expect(
        screen.getByText("Processes module is disabled"),
      ).toBeInTheDocument();
    });

    // 2. Navigate away to Power without enabling Processes (clears pending deep-link).
    fireEvent.click(screen.getByRole("button", { name: /^Power/i }));
    await waitFor(() => {
      expect(
        screen.getByRole("heading", { level: 1, name: /Power/i }),
      ).toBeInTheDocument();
    });

    // 3. Navigate back to Processes and enable it -> opens normally without stale exited-PID toast or spotlight.
    fireEvent.click(screen.getByRole("button", { name: /^Processes/i }));
    await waitFor(() => {
      expect(
        screen.getByRole("button", { name: "Enable Processes" }),
      ).toBeInTheDocument();
    });
    fireEvent.click(screen.getByRole("button", { name: "Enable Processes" }));

    await waitFor(() => {
      expect(mockCommands.getProcessesSnapshot).toHaveBeenCalled();
    });
    expect(
      screen.queryByText("gone.exe (PID 9999) has already exited."),
    ).not.toBeInTheDocument();
    expect(document.querySelector('tr[data-spotlight="true"]')).toBeNull();
  });

  it("routes lock deep-links via mainNavigateEvent directly to Processes File Locks tab", async () => {
    let emitNav: ((event: { payload: MainNavigateEvent }) => void) | undefined;
    mockEvents.mainNavigateEvent.listen.mockImplementation(
      (cb: (event: { payload: MainNavigateEvent }) => void) => {
        emitNav = cb;
        return Promise.resolve(() => {});
      },
    );
    mockCommands.inspectFileLocks.mockResolvedValue({
      status: "ok",
      data: {
        queriedPaths: ["C:\\Dev\\target"],
        registeredFileCount: 1,
        discoveredFileCount: 1,
        truncated: false,
        earlier: null,
        reparseSkippedCount: 0,
        missingPaths: [],
        hasDirectoryInput: true,
        holders: [],
        capturedAt: "2026-12-10T12:00:00Z",
      },
    });
    mockCommands.getAppBootstrap.mockResolvedValue({
      status: "ok",
      data: {
        ...baseBootstrap,
        modules: baseBootstrap.modules.map((m) =>
          m.id === "processes"
            ? { ...m, enabled: true, health: { state: "running" as const } }
            : m,
        ),
      },
    });

    render(<AppShell />);
    await waitFor(() => {
      expect(emitNav).toBeDefined();
    });

    act(() => {
      emitNav?.({
        payload: {
          section: "processes",
          query: "lock:C%3A%5CDev%5Ctarget",
        },
      });
    });

    await waitFor(() => {
      expect(mockCommands.inspectFileLocks).toHaveBeenCalledWith([
        "C:\\Dev\\target",
      ]);
    });
    expect(
      screen.getByRole("button", { name: "File Locks" }),
    ).toHaveAttribute("aria-pressed", "true");
    expect(mockCommands.getProcessesSnapshot).not.toHaveBeenCalled();
  });

  it("deep-links Inspect on a running startup app to Processes with focus:memory spotlight", async () => {
    mockCommands.getAppBootstrap.mockResolvedValue({
      status: "ok",
      data: {
        ...baseBootstrap,
        modules: baseBootstrap.modules.map((m) =>
          m.id === "hygiene" || m.id === "processes"
            ? { ...m, enabled: true, health: { state: "running" as const } }
            : m,
        ),
      },
    });
    mockCommands.listStartupEntries.mockResolvedValue({
      status: "ok",
      data: {
        entries: [
          {
            id: "msix:spotify/spotify",
            name: "Spotify",
            command: "C:\\Program Files\\WindowsApps\\Spotify",
            location: "Windows App Startup",
            source: "msix_startup_task",
            enabled: true,
            canModify: true,
            readOnlyKind: null,
            readOnlyReason: null,
            packageFamilyName: "SpotifyAB.SpotifyMusic_zpdnekdrzrea0",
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
        footprints: [
          {
            entryId: "msix:spotify/spotify",
            primaryPid: 4321,
            primaryProcessName: "Spotify.exe",
            matchedRootPids: [4321],
            processCount: 3,
            memoryBytes: 310 * 1024 * 1024,
            cpuUsagePercent: 1.2,
            accessLimited: false,
          },
        ],
        uniqueRoots: [
          {
            pid: 4321,
            memoryBytes: 310 * 1024 * 1024,
            cpuUsagePercent: 1.2,
            accessLimited: false,
          },
        ],
        capturedAt: "2026-12-12T00:00:00Z",
      },
    });
    mockCommands.getProcessesSnapshot.mockResolvedValue({
      status: "ok",
      data: {
        processes: [
          {
            pid: 4321,
            parentPid: null,
            name: "Spotify.exe",
            exePath: "C:\\Program Files\\WindowsApps\\Spotify\\Spotify.exe",
            commandLine: null,
            creationTime: "1000",
            cpuTenths: 12,
            memoryKb: 310 * 1024,
            ioBytesPerSec: 0,
            priority: "normal",
            protected: false,
            protectedReason: null,
            accessLimited: false,
            hasWindow: false,
            tamed: false,
            listeningPorts: [],
          },
        ],
        ports: [],
        accessLimitedCount: 0,
        ioReady: true,
        capturedAt: "2026-12-12T00:00:00Z",
      },
    });

    render(<AppShell />);
    await waitFor(() => {
      expect(
        screen.getByRole("heading", { name: "Monitor" }),
      ).toBeInTheDocument();
    });

    fireEvent.click(screen.getByRole("button", { name: /^Hygiene/i }));
    await screen.findByRole("heading", { name: "Hygiene" });
    fireEvent.click(screen.getByRole("button", { name: "Startup" }));

    const inspectBtn = await screen.findByRole("button", {
      name: /Inspect Spotify/i,
    });
    fireEvent.click(inspectBtn);

    await waitFor(() => {
      expect(
        screen.getByRole("heading", { name: "Processes" }),
      ).toBeInTheDocument();
    });
    await waitFor(() => {
      expect(document.querySelector('tr[data-spotlight="true"]')).not.toBeNull();
    });
    expect(screen.getByRole("columnheader", { name: "Memory" })).toHaveAttribute(
      "aria-sort",
      "descending",
    );
  });

  it("reconciles missed audit entries when auditLogSnapshotEvent arrives after EventBus lag", async () => {
    let snapshotCb:
      | ((event: {
          payload: {
            entries: Array<{
              id: string;
              timestamp: string;
              module: string;
              action: string;
              target: string;
              dryRun: boolean;
              outcome: "success" | "failed" | "dry_run";
              undoHint: string | null;
              undoAction: null;
              undoesEntryId: null;
              errorCode: null;
            }>;
          };
        }) => void)
      | null = null;
    mockEvents.auditLogSnapshotEvent.listen.mockImplementationOnce(
      async (cb: typeof snapshotCb) => {
        snapshotCb = cb;
        return () => {
          snapshotCb = null;
        };
      },
    );

    render(<AppShell />);
    await waitFor(() => {
      expect(
        screen.getByRole("heading", { name: "Monitor" }),
      ).toBeInTheDocument();
    });

    fireEvent.click(screen.getByRole("button", { name: /^Audit Log/i }));
    await screen.findByRole("heading", { name: "Audit Log" });

    await act(async () => {
      snapshotCb?.({
        payload: {
          entries: [
            {
              id: "lag-recovered-1",
              timestamp: "2026-12-12T12:00:00Z",
              module: "power",
              action: "power_plan.switch",
              target: "Balanced (lag resync)",
              dryRun: false,
              outcome: "success",
              undoHint: "Switch back",
              undoAction: null,
              undoesEntryId: null,
              errorCode: null,
            },
          ],
        },
      });
    });

    await waitFor(() => {
      expect(screen.getByText("Balanced (lag resync)")).toBeInTheDocument();
    });
  });

  it("tracks concurrent module toggles independently without clobbering busy state", async () => {
    let resolveMonitor:
      | ((value: { status: "ok"; data: (typeof baseBootstrap.modules)[0] }) => void)
      | null = null;
    let resolvePower:
      | ((value: { status: "ok"; data: (typeof baseBootstrap.modules)[0] }) => void)
      | null = null;

    mockCommands.setModuleEnabled
      .mockImplementationOnce(
        () =>
          new Promise((resolve) => {
            resolveMonitor = resolve;
          }),
      )
      .mockImplementationOnce(
        () =>
          new Promise((resolve) => {
            resolvePower = resolve;
          }),
      );

    render(<AppShell />);
    await waitFor(() => {
      expect(
        screen.getByRole("heading", { name: "Monitor" }),
      ).toBeInTheDocument();
    });

    fireEvent.click(screen.getByRole("button", { name: /^Settings/i }));
    await screen.findByRole("heading", { name: "Settings" });

    const monitorSwitch = screen.getByRole("switch", {
      name: "Toggle Monitor module",
    });
    const powerSwitch = screen.getByRole("switch", {
      name: "Toggle Power module",
    });

    // Trigger both toggles back-to-back while both are in flight.
    fireEvent.click(monitorSwitch);
    fireEvent.click(powerSwitch);

    expect(monitorSwitch).toBeDisabled();
    expect(powerSwitch).toBeDisabled();

    // Resolving Monitor must NOT clear Power's busy state!
    await act(async () => {
      resolveMonitor?.({
        status: "ok",
        data: {
          id: "monitor",
          name: "Hardware Monitor",
          enabled: false,
          health: { state: "disabled" },
        },
      });
      await Promise.resolve();
    });

    expect(monitorSwitch).not.toBeDisabled();
    expect(powerSwitch).toBeDisabled();

    await act(async () => {
      resolvePower?.({
        status: "ok",
        data: {
          id: "power",
          name: "Power",
          enabled: false,
          health: { state: "disabled" },
        },
      });
      await Promise.resolve();
    });

    expect(powerSwitch).not.toBeDisabled();
  });

  it("ignores stale loadBootstrap resolution when a newer configUpdatedEvent arrived in flight", async () => {
    let configCb:
      | ((event: { payload: { config: typeof baseBootstrap.config } }) => void)
      | null = null;
    mockEvents.configUpdatedEvent.listen.mockImplementationOnce(
      async (cb: typeof configCb) => {
        configCb = cb;
        return () => {
          configCb = null;
        };
      },
    );

    let resolveRetryBoot:
      | ((value: { status: "ok"; data: typeof baseBootstrap }) => void)
      | null = null;

    // First initial load fails so user sees Retry (calling loadBootstrap),
    // or wait: test initial hydrate race directly where initial boot is in flight
    // AND a live configUpdatedEvent with light theme arrives before stale dark boot resolves.
    mockCommands.getAppBootstrap.mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          resolveRetryBoot = resolve;
        }),
    );

    render(<AppShell />);
    await waitFor(() => {
      expect(configCb).not.toBeNull();
    });

    // Live configUpdatedEvent delivers newer theme "light" while initial bootstrap is still in flight.
    act(() => {
      configCb?.({
        payload: {
          config: { ...baseBootstrap.config, theme: "light" },
        },
      });
    });

    // Stale bootstrap with theme "dark" resolves afterwards.
    await act(async () => {
      resolveRetryBoot?.({
        status: "ok",
        data: {
          ...baseBootstrap,
          config: { ...baseBootstrap.config, theme: "dark" },
        },
      });
      await Promise.resolve();
    });

    await waitFor(() => {
      expect(
        screen.getByRole("heading", { name: "Monitor" }),
      ).toBeInTheDocument();
    });

    // The newer "light" theme from configUpdatedEvent must be preserved, not overwritten by stale "dark"!
    fireEvent.click(screen.getByRole("button", { name: /^Settings/i }));
    await screen.findByRole("heading", { name: "Settings" });
    expect(screen.getByRole("button", { name: "Light" })).toHaveAttribute(
      "aria-pressed",
      "true",
    );
  });

  it("executes 1-click Undo from AuditLogView and surfaces cross-tab Undo toast without duplicating active module toasts", async () => {
    let emitAudit:
      | ((event: { payload: AuditLogUpdatedEvent }) => void)
      | undefined;
    mockEvents.auditLogUpdatedEvent.listen.mockImplementation((cb) => {
      emitAudit = cb;
      return Promise.resolve(() => {});
    });

    const undoableEntry: AuditEntry = {
      id: "audit-plan-1",
      timestamp: "2026-12-15T10:00:00Z",
      module: "power",
      action: "plan.switch",
      target: "High Performance (8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c)",
      dryRun: false,
      outcome: "success",
      undoHint: "Switch back to Balanced",
      undoAction: {
        kind: "switch_power_plan",
        planGuid: "381b4222-f694-41f0-9685-ff5bb260df2e",
        planName: "Balanced",
      },
      undoesEntryId: null,
      errorCode: null,
    };

    const undoResultEntry: AuditEntry = {
      id: "audit-plan-1-undo",
      timestamp: "2026-12-15T10:00:05Z",
      module: "power",
      action: "plan.switch.undo",
      target: "Switched power plan back to Balanced.",
      dryRun: false,
      outcome: "success",
      undoHint: null,
      undoAction: null,
      undoesEntryId: "audit-plan-1",
      errorCode: null,
    };

    const awakeUndoResultEntry: AuditEntry = {
      id: "audit-awake-1-undo",
      timestamp: "2026-12-15T10:01:05Z",
      module: "power",
      action: "keep_awake.start.undo",
      target: "Stopped Keep Awake.",
      dryRun: false,
      outcome: "success",
      undoHint: null,
      undoAction: null,
      undoesEntryId: "audit-awake-1",
      errorCode: null,
    };

    mockCommands.listAuditEntries.mockResolvedValueOnce({
      status: "ok",
      data: [undoableEntry],
    });
    mockCommands.undoAuditEntry
      .mockResolvedValueOnce({
        status: "ok",
        data: {
          originalEntryId: "audit-awake-1",
          undoEntry: awakeUndoResultEntry,
          summary: "Stopped Keep Awake.",
        },
      })
      .mockResolvedValueOnce({
        status: "ok",
        data: {
          originalEntryId: "audit-plan-1",
          undoEntry: undoResultEntry,
          summary: "Switched power plan back to Balanced.",
        },
      });

    render(<AppShell />);
    await waitFor(() => {
      expect(
        screen.getByRole("heading", { name: "Monitor" }),
      ).toBeInTheDocument();
    });

    // Cross-tab undoable event (e.g. from Command Palette while on Monitor) shows shell Undo toast.
    const paletteAwakeEntry: AuditEntry = {
      id: "audit-awake-1",
      timestamp: "2026-12-15T10:01:00Z",
      module: "power",
      action: "keep_awake.start",
      target: "30m",
      dryRun: false,
      outcome: "success",
      undoHint: "Stop Keep Awake in Power or run 'awake off'",
      undoAction: { kind: "stop_keep_awake" },
      undoesEntryId: null,
      errorCode: null,
    };
    act(() => {
      emitAudit?.({ payload: { entry: paletteAwakeEntry } });
    });

    const notifications = screen.getByRole("region", {
      name: "System notifications",
    });
    expect(notifications).toHaveTextContent("Keep Awake enabled (30m).");
    fireEvent.click(within(notifications).getByRole("button", { name: "Undo" }));
    await waitFor(() => {
      expect(mockCommands.undoAuditEntry).toHaveBeenCalledWith("audit-awake-1");
    });

    // Navigating to Audit Log and clicking row Undo reverts entry and updates it to Reverted.
    fireEvent.click(screen.getByRole("button", { name: /^Audit Log/i }));
    await screen.findByRole("heading", { name: "Audit Log" });
    fireEvent.click(
      screen.getByRole("button", { name: "Undo: Switch back to Balanced" }),
    );
    await waitFor(() => {
      expect(mockCommands.undoAuditEntry).toHaveBeenCalledWith("audit-plan-1");
    });
    await waitFor(() => {
      expect(screen.getAllByText("Reverted")).toHaveLength(2);
    });
  });

  it("synchronizes module enabled status and footer count when configUpdatedEvent arrives from Undo", async () => {
    let emitConfig:
      | ((event: { payload: { config: AppBootstrap["config"] } }) => void)
      | undefined;
    mockEvents.configUpdatedEvent.listen.mockImplementation((cb) => {
      emitConfig = cb;
      return Promise.resolve(() => {});
    });

    render(<AppShell />);
    await waitFor(() => {
      expect(
        screen.getByRole("heading", { name: "Monitor" }),
      ).toBeInTheDocument();
    });
    expect(screen.getByText("3 of 4 on")).toBeInTheDocument();

    act(() => {
      emitConfig?.({
        payload: {
          config: {
            ...baseBootstrap.config,
            modules: { ...baseBootstrap.config.modules, hygiene: true },
          },
        },
      });
    });
    expect(screen.getByText("4 of 4 on")).toBeInTheDocument();

    act(() => {
      emitConfig?.({
        payload: {
          config: {
            ...baseBootstrap.config,
            modules: { ...baseBootstrap.config.modules, hygiene: false },
          },
        },
      });
    });
    expect(screen.getByText("3 of 4 on")).toBeInTheDocument();
  });

  it("controls Session Modes from the titlebar popover, syncs sessionStateEvent, and handles Recovered banner actions", async () => {
    let emitSession:
      | ((event: { payload: SessionStateEvent }) => void)
      | undefined;
    mockEvents.sessionStateEvent.listen.mockImplementation((cb) => {
      emitSession = cb;
      return Promise.resolve(() => {});
    });

    const activeFocusState = {
      status: "active" as const,
      mode: "focus" as const,
      startedAt: "2026-12-15T12:00:00Z",
      knobs: [
        {
          id: "power_plan",
          kind: "power_plan" as const,
          label: "Power plan",
          targetSummary: "High Performance",
          status: "applied" as const,
          detail: null,
          undoAction: {
            kind: "switch_power_plan" as const,
            planGuid: "381b4222-f694-41f0-9685-ff5bb260df2e",
            planName: "Balanced",
          },
        },
        {
          id: "keep_awake",
          kind: "keep_awake" as const,
          label: "Keep Awake",
          targetSummary: "On (display awake)",
          status: "overridden" as const,
          detail: "Keep Awake stopped manually.",
          undoAction: null,
        },
      ],
      notice: null,
    };

    const idleState = {
      status: "idle" as const,
      mode: null,
      startedAt: null,
      knobs: [],
      notice: null,
    };

    mockCommands.startSessionMode.mockResolvedValueOnce({
      status: "ok",
      data: {
        session: activeFocusState,
        summary: "Started Focus mode (Power plan -> High Performance).",
        restoredCount: 0,
        preservedOverrideCount: 0,
        skippedCount: 0,
        warnings: [],
      },
    });
    mockCommands.endSessionMode.mockResolvedValueOnce({
      status: "ok",
      data: {
        session: idleState,
        summary: "Ended Focus mode (1 restored, 1 manual kept).",
        restoredCount: 1,
        preservedOverrideCount: 1,
        skippedCount: 0,
        warnings: [],
      },
    });

    render(<AppShell />);
    await waitFor(() => {
      expect(
        screen.getByRole("heading", { name: "Monitor" }),
      ).toBeInTheDocument();
      expect(emitSession).toBeDefined();
    });

    // Idle titlebar trigger renders "Mode" and opens popover listing all 4 modes.
    const modeTrigger = screen.getByRole("button", { name: /Session mode/i });
    expect(modeTrigger).toHaveTextContent("Mode");
    fireEvent.click(modeTrigger);

    expect(screen.getByRole("button", { name: /Focus/i })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /Game/i })).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: /Battery/i }),
    ).toHaveTextContent("FPS Off");
    expect(
      screen.getByRole("button", { name: /Presentation/i }),
    ).toBeInTheDocument();

    // Start Focus mode -> active titlebar pill and workspace optical hairline update.
    fireEvent.click(screen.getByRole("button", { name: /Focus/i }));
    await waitFor(() => {
      expect(mockCommands.startSessionMode).toHaveBeenCalledWith("focus");
      expect(modeTrigger).toHaveTextContent("Focus");
      expect(modeTrigger).toHaveAttribute("data-session-status", "active");
      expect(modeTrigger).toHaveAttribute("data-session-mode", "focus");
      expect(screen.getByRole("main")).toHaveAttribute(
        "data-session-mode",
        "focus",
      );
    });

    expect(screen.getByText("Power plan")).toBeInTheDocument();
    expect(screen.getByText("Restores: Balanced")).toBeInTheDocument();
    expect(screen.getByText("Applied")).toBeInTheDocument();
    expect(screen.getByText("Overridden")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "End Session" }));
    await waitFor(() => {
      expect(mockCommands.endSessionMode).toHaveBeenCalledTimes(1);
      expect(modeTrigger).toHaveTextContent("Mode");
    });

    // Live sessionStateEvent switches to Recovered -> inline recovery banner appears with Restore & Keep actions.
    act(() => {
      emitSession?.({
        payload: {
          session: {
            status: "recovered",
            mode: "game",
            startedAt: "2026-12-15T11:00:00Z",
            knobs: [
              {
                id: "fps_tracking",
                kind: "fps_tracking",
                label: "FPS tracking",
                targetSummary: "On",
                status: "applied",
                detail: null,
                undoAction: { kind: "set_fps_tracking", enabled: false },
              },
            ],
            notice: null,
          },
        },
      });
    });

    expect(screen.getByText("Session Recovered")).toBeInTheDocument();
    expect(
      screen.getByLabelText("Recoverable session settings"),
    ).toHaveTextContent("FPS tracking");
    expect(
      screen.getByLabelText("Recoverable session settings"),
    ).toHaveTextContent("FPS Off");
    expect(modeTrigger).toHaveTextContent("Recovered");
    expect(modeTrigger).toHaveAttribute("data-session-status", "recovered");
    expect(screen.getByRole("main")).toHaveAttribute(
      "data-session-mode",
      "recovered",
    );

    mockCommands.dismissRecoveredSession.mockResolvedValueOnce({
      status: "ok",
      data: idleState,
    });
    fireEvent.click(screen.getByRole("button", { name: "Keep Current State" }));
    await waitFor(() => {
      expect(mockCommands.dismissRecoveredSession).toHaveBeenCalledTimes(1);
      expect(screen.queryByText("Session Recovered")).not.toBeInTheDocument();
    });
  });

  it("shows_first_run_calibration_strip_when_not_dismissed_and_hides_after_dismiss", async () => {
    mockCommands.getAppBootstrap.mockResolvedValueOnce({
      status: "ok",
      data: {
        ...baseBootstrap,
        configNotice: null,
        config: {
          ...baseBootstrap.config,
          calibration: { dismissed: false },
        },
      },
    });

    render(<AppShell />);

    await waitFor(() => {
      expect(
        screen.getByRole("button", { name: "Open Checklist" }),
      ).toBeInTheDocument();
    });

    fireEvent.click(screen.getByRole("button", { name: "Dismiss" }));

    await waitFor(() => {
      expect(mockCommands.setCalibrationDismissed).toHaveBeenCalledWith(true);
      expect(
        screen.queryByRole("button", { name: "Open Checklist" }),
      ).not.toBeInTheDocument();
    });
  });

  it("opens_calibration_from_first_run_strip_trust_footer_and_main_navigate_event", async () => {
    let emitNav: ((event: { payload: MainNavigateEvent }) => void) | undefined;
    mockEvents.mainNavigateEvent.listen.mockImplementationOnce(
      async (cb: (event: { payload: MainNavigateEvent }) => void) => {
        emitNav = cb;
        return () => {};
      },
    );

    mockCommands.getAppBootstrap.mockResolvedValueOnce({
      status: "ok",
      data: {
        ...baseBootstrap,
        configNotice: null,
        config: {
          ...baseBootstrap.config,
          calibration: { dismissed: false },
        },
      },
    });

    render(<AppShell />);

    await waitFor(() => {
      expect(
        screen.getByRole("button", { name: "Open Checklist" }),
      ).toBeInTheDocument();
    });

    // 1. Open from first-run strip
    fireEvent.click(screen.getByRole("button", { name: "Open Checklist" }));
    await waitFor(() => {
      expect(
        screen.getByRole("heading", { level: 1, name: "System Calibration" }),
      ).toBeInTheDocument();
    });
    expect(document.title).toBe("System Calibration | Caliber");

    // Navigate back to Monitor
    fireEvent.click(screen.getByRole("button", { name: "Back to Workbench" }));
    await waitFor(() => {
      expect(
        screen.getByRole("heading", { level: 1, name: /Monitor/i }),
      ).toBeInTheDocument();
    });

    // 2. Open from sidebar trust footer button
    fireEvent.click(
      screen.getByRole("button", { name: /Standard User/i }),
    );
    await waitFor(() => {
      expect(
        screen.getByRole("heading", { level: 1, name: "System Calibration" }),
      ).toBeInTheDocument();
    });

    // Navigate back to Monitor, then open via mainNavigateEvent("calibration")
    fireEvent.click(screen.getByRole("button", { name: "Back to Workbench" }));
    await waitFor(() => {
      expect(
        screen.getByRole("heading", { level: 1, name: /Monitor/i }),
      ).toBeInTheDocument();
    });

    act(() => {
      emitNav?.({ payload: { section: "calibration", query: null } });
    });
    await waitFor(() => {
      expect(
        screen.getByRole("heading", { level: 1, name: "System Calibration" }),
      ).toBeInTheDocument();
    });
    expect(document.title).toBe("System Calibration | Caliber");
  });

  it("hides_first_run_strip_when_already_dismissed", async () => {
    mockCommands.getAppBootstrap.mockResolvedValueOnce({
      status: "ok",
      data: {
        ...baseBootstrap,
        configNotice: null,
        config: {
          ...baseBootstrap.config,
          calibration: { dismissed: true },
        },
      },
    });

    render(<AppShell />);

    await waitFor(() => {
      expect(
        screen.getByRole("heading", { level: 1, name: /Monitor/i }),
      ).toBeInTheDocument();
    });
    expect(
      screen.queryByRole("button", { name: "Open Checklist" }),
    ).not.toBeInTheDocument();
  });

  it("surfaces tray action errors, session warning details, and guards Ctrl+K during hotkey recording", async () => {
    let emitTrayError:
      | ((event: {
          payload: {
            error: {
              code: string;
              category: string;
              message: string;
              detail: string | null;
              recoverable: boolean;
            };
          };
        }) => void)
      | undefined;
    mockEvents.trayActionErrorEvent.listen.mockImplementation((cb) => {
      emitTrayError = cb;
      return Promise.resolve(() => {});
    });

    mockCommands.startSessionMode.mockResolvedValueOnce({
      status: "ok",
      data: {
        session: {
          status: "active",
          mode: "focus",
          startedAt: "2026-12-15T12:00:00Z",
          knobs: [
            {
              id: "power_plan",
              kind: "power_plan",
              label: "Power plan",
              targetSummary: "High Performance",
              status: "skipped",
              detail: "Only Balanced power plan is available.",
              undoAction: null,
            },
          ],
          notice: null,
        },
        summary: "Started Focus mode.",
        restoredCount: 0,
        preservedOverrideCount: 0,
        skippedCount: 1,
        warnings: ["Power plan skipped: Only Balanced is available."],
      },
    });

    render(<AppShell />);
    await waitFor(() => {
      expect(
        screen.getByRole("heading", { name: "Monitor" }),
      ).toBeInTheDocument();
      expect(emitTrayError).toBeDefined();
    });

    fireEvent.click(screen.getByRole("button", { name: /Session mode/i }));
    fireEvent.click(screen.getByRole("button", { name: /Focus/i }));
    await waitFor(() => {
      expect(
        screen.getByText("Power plan skipped: Only Balanced is available."),
      ).toBeInTheDocument();
    });

    act(() => {
      emitTrayError?.({
        payload: {
          error: {
            code: "unavailable",
            category: "unavailable",
            message: "Tray toggle failed",
            detail: null,
            recoverable: true,
          },
        },
      });
    });
    expect(await screen.findByText(/Tray toggle failed/i)).toBeInTheDocument();

    fireEvent.keyDown(window, { key: "6", ctrlKey: true });
    await screen.findByRole("heading", { name: "Settings" });
    fireEvent.click(screen.getByRole("button", { name: "Record" }));
    mockCommands.updatePaletteShortcut.mockResolvedValueOnce({
      status: "ok",
      data: { state: "registered", shortcut: "Ctrl+K" },
    });
    fireEvent.keyDown(window, { key: "k", code: "KeyK", ctrlKey: true });
    await waitFor(() => {
      expect(mockCommands.updatePaletteShortcut).toHaveBeenCalledWith("Ctrl+K");
    });
    expect(mockCommands.toggleWindow).not.toHaveBeenCalled();
  });

  it("wires SessionModePopover to native popover API when supported, restores focus on close, and adds forced-colors classes on active nav", async () => {
    const proto = HTMLElement.prototype as HTMLElement & {
      togglePopover?: () => boolean;
      hidePopover?: () => void;
    };
    const originalToggle = proto.togglePopover;
    const originalHide = proto.hidePopover;
    proto.togglePopover = vi.fn(() => true);
    proto.hidePopover = vi.fn();

    try {
      mockCommands.getAppBootstrap.mockResolvedValueOnce({
        status: "ok",
        data: {
          ...baseBootstrap,
          session: {
            status: "active",
            mode: "focus",
            startedAt: "2026-12-15T11:00:00Z",
            knobs: [],
            notice: null,
          },
        },
      });
      mockCommands.endSessionMode.mockResolvedValueOnce({
        status: "ok",
        data: {
          session: {
            status: "idle",
            mode: null,
            startedAt: null,
            knobs: [],
            notice: null,
          },
          summary: "Ended Focus mode.",
          warnings: [],
        },
      });

      render(<AppShell />);
      await screen.findByRole("heading", { name: "Monitor" });

      // Active sidebar item and its StatusDot carry Forced Colors high-contrast styling.
      const monitorNav = screen.getByRole("button", { name: "Monitor" });
      expect(monitorNav.className).toContain("forced-colors:bg-[Highlight]");
      expect(monitorNav.className).toContain(
        "forced-colors:text-[HighlightText]",
      );
      const activeDot = monitorNav.querySelector("span.rounded-full");
      expect(activeDot?.className).toContain(
        "forced-colors:border-[HighlightText]",
      );

      // SessionModePopover uses native popover="auto" + popoverTarget.
      const modeTrigger = screen.getByRole("button", { name: /Session mode/i });
      const targetId = modeTrigger.getAttribute("popovertarget");
      expect(targetId).toBeTruthy();
      const popoverPanel = document.getElementById(targetId!)!;
      expect(popoverPanel).toHaveAttribute("popover", "auto");

      let popoverOpen = false;
      const originalMatches = popoverPanel.matches.bind(popoverPanel);
      popoverPanel.matches = (selector: string) =>
        selector === ":popover-open" ? popoverOpen : originalMatches(selector);
      proto.hidePopover = vi.fn(() => {
        popoverOpen = false;
      });

      // Simulate native popover toggle event -> aria-expanded syncs to true.
      act(() => {
        popoverOpen = true;
        const toggleEvent = new Event("toggle");
        Object.defineProperty(toggleEvent, "newState", { value: "open" });
        popoverPanel.dispatchEvent(toggleEvent);
      });
      expect(modeTrigger).toHaveAttribute("aria-expanded", "true");

      // Ending session calls native hidePopover() and restores focus to the titlebar trigger.
      const endBtn = within(popoverPanel).getByRole("button", {
        name: "End Session",
        hidden: true,
      });
      fireEvent.click(endBtn);
      await waitFor(() => {
        expect(mockCommands.endSessionMode).toHaveBeenCalledTimes(1);
        expect(proto.hidePopover).toHaveBeenCalledTimes(1);
        expect(modeTrigger).toHaveFocus();
      });

      // Moving focus past the open popover closes it, so it cannot cover the focused control.
      popoverOpen = true;
      act(() => monitorNav.focus());
      expect(proto.hidePopover).toHaveBeenCalledTimes(2);
      expect(monitorNav).toHaveFocus();
    } finally {
      if (originalToggle === undefined) {
        Reflect.deleteProperty(proto, "togglePopover");
      } else {
        proto.togglePopover = originalToggle;
      }
      if (originalHide === undefined) {
        Reflect.deleteProperty(proto, "hidePopover");
      } else {
        proto.hidePopover = originalHide;
      }
    }
  });
});
