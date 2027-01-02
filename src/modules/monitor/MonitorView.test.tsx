import {
  act,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type {
  AppConfig,
  AppError,
  FlightIncident,
  ModuleStatus,
  MonitorConfig,
  MonitorFpsEvent,
  MonitorSnapshot,
  MonitorTelemetryEvent,
  MonitorTopConsumers,
} from "@/shared/ipc";

const mockCommands = vi.hoisted(() => ({
  getMonitorSnapshot: vi.fn(),
  getMonitorTopConsumers: vi.fn(),
  updateMonitorConfig: vi.fn(),
  setFpsTracking: vi.fn(),
  resumeFpsTracking: vi.fn(),
  clearMonitorIncidents: vi.fn(),
  renderMonitorIncidentsReport: vi.fn(),
  saveMonitorIncidentsReport: vi.fn(),
  toggleWindow: vi.fn(),
}));

const mockEvents = vi.hoisted(() => ({
  monitorTelemetryEvent: { listen: vi.fn().mockResolvedValue(() => {}) },
  monitorFpsEvent: { listen: vi.fn().mockResolvedValue(() => {}) },
  monitorIncidentsEvent: { listen: vi.fn().mockResolvedValue(() => {}) },
}));

vi.mock("@/shared/ipc", () => ({
  commands: mockCommands,
  events: mockEvents,
}));

import { MonitorView } from "./MonitorView";

const baseMonitorConfig: MonitorConfig = {
  sampleIntervalMs: 1000,
  sensorsEnabled: true,
  acpiThermalFallback: true,
  fpsEnabled: false,
  prometheusEnabled: true,
  prometheusPort: 9464,
};

const runningStatus: ModuleStatus = {
  id: "monitor",
  name: "Monitor",
  enabled: true,
  health: { state: "running" },
};

const disabledStatus: ModuleStatus = {
  id: "monitor",
  name: "Monitor",
  enabled: false,
  health: { state: "disabled" },
};

function makeSnapshot(
  overrides?: Partial<MonitorSnapshot>,
): MonitorSnapshot {
  return {
    tick: {
      cpu: {
        name: "AMD Ryzen 7 7800X3D",
        usagePercent: 38.4,
        frequencyMhz: 4650,
        physicalCores: 8,
        logicalCores: 16,
        perCoreUsage: [22, 41, 64, 30, 18, 52, 85, 19],
        temperatureC: 61.5,
        temperatureSource: "hwinfo",
        coreTemperaturesC: [58, 59, 62, 60, 57, 61, 68, 59],
        powerWatts: 54.2,
      },
      ram: {
        totalBytes: 34_359_738_368,
        usedBytes: 15_032_385_536,
        availableBytes: 19_327_352_832,
        usagePercent: 43.8,
        commit: {
          usedBytes: 21_474_836_480,
          limitBytes: 42_949_672_960,
          peakBytes: 25_769_803_776,
          systemCacheBytes: 3_221_225_472,
          usagePercent: 50.0,
        },
      },
      gpu: {
        name: "NVIDIA GeForce RTX 4080",
        source: "nvml",
        asleep: false,
        usagePercent: 52.0,
        memoryTotalBytes: 17_179_869_184,
        memoryUsedBytes: 6_442_450_944,
        temperatureC: 58.0,
        hotspotTemperatureC: 69.0,
        fanSpeedPercent: 45,
        powerWatts: 182.5,
        coreClockMhz: 2520,
        memoryClockMhz: 11200,
      },
      sensorStatus: {
        state: "running",
        provider: "hwinfo",
        detail: "HWiNFO64 sensors active",
      },
      uptimeSeconds: 90_061,
      timestampMs: 1_765_200_000_000,
    },
    history: [
      {
        timestampMs: 1_765_199_998_000,
        cpuUsagePercent: 21.0,
        cpuTemperatureC: 56.0,
        cpuPowerWatts: 40.0,
        ramUsagePercent: 42.0,
        ramUsedBytes: 14_495_514_624,
        commitUsagePercent: 48.0,
        gpuUsagePercent: 30.0,
        gpuTemperatureC: 51.0,
        gpuVramUsedBytes: 5_368_709_120,
        fps: null,
        frameTimeMs: null,
        fps1PercentLow: null,
      },
      {
        timestampMs: 1_765_199_999_000,
        cpuUsagePercent: 74.0,
        cpuTemperatureC: 71.0,
        cpuPowerWatts: 81.5,
        ramUsagePercent: 43.0,
        ramUsedBytes: 14_763_950_080,
        commitUsagePercent: 49.0,
        gpuUsagePercent: 48.0,
        gpuTemperatureC: 56.0,
        gpuVramUsedBytes: 6_000_000_000,
        fps: null,
        frameTimeMs: null,
        fps1PercentLow: null,
      },
      {
        timestampMs: 1_765_200_000_000,
        cpuUsagePercent: 38.4,
        cpuTemperatureC: 61.5,
        cpuPowerWatts: 54.2,
        ramUsagePercent: 43.8,
        ramUsedBytes: 15_032_385_536,
        commitUsagePercent: 50.0,
        gpuUsagePercent: 52.0,
        gpuTemperatureC: 58.0,
        gpuVramUsedBytes: 6_442_450_944,
        fps: null,
        frameTimeMs: null,
        fps1PercentLow: null,
      },
    ],
    systemInfo: {
      cpuName: "AMD Ryzen 7 7800X3D",
      cpuCores: 8,
      cpuThreads: 16,
      ramTotalBytes: 34_359_738_368,
      gpuName: "NVIDIA GeForce RTX 4080",
      gpuVramTotalBytes: 17_179_869_184,
      osName: "Windows 11",
      osVersion: "24H2",
      hostname: "WORKSTATION",
      uptimeSeconds: 90_061,
    },
    fps: {
      enabled: false,
      status: { state: "disabled" },
      provider: "none",
      presentmonAvailable: true,
      sample: null,
    },
    prometheus: {
      state: "listening",
      url: "http://127.0.0.1:9464/metrics",
      port: 9464,
    },
    config: baseMonitorConfig,
    incidents: [],
    ...overrides,
  };
}

function makeAppConfig(monitor: MonitorConfig): AppConfig {
  return {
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
    monitor,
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
}

describe("MonitorView", () => {
  beforeEach(() => {
    vi.resetAllMocks();
    mockEvents.monitorTelemetryEvent.listen.mockResolvedValue(() => {});
    mockEvents.monitorFpsEvent.listen.mockResolvedValue(() => {});
    mockEvents.monitorIncidentsEvent.listen.mockResolvedValue(() => {});
    mockCommands.clearMonitorIncidents.mockResolvedValue({
      status: "ok",
      data: null,
    });
    mockCommands.renderMonitorIncidentsReport.mockResolvedValue({
      status: "ok",
      data: "# Caliber Flight Recorder Report\n",
    });
    mockCommands.saveMonitorIncidentsReport.mockResolvedValue({
      status: "ok",
      data: null,
    });
    mockCommands.getMonitorSnapshot.mockResolvedValue({
      status: "ok",
      data: makeSnapshot(),
    });
    mockCommands.getMonitorTopConsumers.mockResolvedValue({
      status: "ok",
      data: {
        cpuReady: true,
        topCpu: [],
        topMemory: [],
        capturedAtMs: 1_765_200_000_000,
      } satisfies MonitorTopConsumers,
    });
    mockCommands.updateMonitorConfig.mockImplementation(
      async (monitorConfig: MonitorConfig) => ({
        status: "ok",
        data: makeAppConfig(monitorConfig),
      }),
    );
    mockCommands.setFpsTracking.mockResolvedValue({
      status: "ok",
      data: {
        enabled: true,
        status: { state: "waiting_for_game" },
        provider: "presentmon",
        presentmonAvailable: true,
        sample: null,
      },
    });
    mockCommands.resumeFpsTracking.mockResolvedValue({
      status: "ok",
      data: {
        enabled: true,
        status: { state: "waiting_for_game" },
        provider: "presentmon",
        presentmonAvailable: true,
        sample: null,
      },
    });
  });

  it("renders_all_five_states_disabled_loading_ready_degraded_and_error", async () => {
    const onEnable = vi.fn();
    const onOpenMini = vi.fn();
    const onOpenSettings = vi.fn();
    const onInspectProcesses = vi.fn();
    const onOpenPower = vi.fn();

    // 1. Disabled / Zero-Cost state
    const { rerender, container } = render(
      <MonitorView
        status={disabledStatus}
        config={baseMonitorConfig}
        onEnable={onEnable}
        onOpenMini={onOpenMini}
        onOpenSettings={onOpenSettings}
        onInspectProcesses={onInspectProcesses}
        onOpenPower={onOpenPower}
      />,
    );

    expect(
      screen.getByRole("heading", { level: 1, name: "Monitor" }),
    ).toBeInTheDocument();
    expect(screen.getByText("Monitor is disabled")).toBeInTheDocument();
    expect(
      screen.getByText(/Zero threads · Zero timers · Zero OS handles/i),
    ).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Enable Monitor" }));
    expect(onEnable).toHaveBeenCalledTimes(1);

    // 2. Loading state (layout-matching shimmer skeleton, zero spinners)
    let resolveSnapshot!: (value: {
      status: "ok";
      data: MonitorSnapshot;
    }) => void;
    mockCommands.getMonitorSnapshot.mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          resolveSnapshot = resolve;
        }),
    );

    rerender(
      <MonitorView
        status={runningStatus}
        config={baseMonitorConfig}
        onEnable={onEnable}
        onOpenMini={onOpenMini}
        onOpenSettings={onOpenSettings}
        onInspectProcesses={onInspectProcesses}
        onOpenPower={onOpenPower}
      />,
    );

    const busyRegion = container.querySelector('[aria-busy="true"]');
    expect(busyRegion).not.toBeNull();
    expect(
      container.querySelectorAll(".caliber-skeleton").length,
    ).toBeGreaterThanOrEqual(4);
    expect(container.querySelector(".animate-spin")).toBeNull();

    // 3. Ready state (Unified Scope + 4-Channel Strip + Focus Lens + Status Bar)
    await act(async () => {
      resolveSnapshot({ status: "ok", data: makeSnapshot() });
      await Promise.resolve();
    });

    await waitFor(() => {
      expect(
        within(screen.getByRole("tab", { name: /CPU/i })).getByText("38%"),
      ).toBeInTheDocument();
    });
    expect(screen.getAllByText("4.65 GHz").length).toBeGreaterThanOrEqual(1);
    expect(screen.getByRole("tab", { name: /^GPU, Now 52%/ })).toBeVisible();
    expect(screen.getByText("1d 1h 1m")).toBeInTheDocument();
    expect(screen.getByText("127.0.0.1:9464/metrics")).toBeInTheDocument();
    expect(screen.getByTestId("monitor-posture-pill")).toHaveTextContent(
      "Active Load",
    );

    // Workbench Action Bridge from CPU lens -> Processes (contextual top:cpu)
    fireEvent.click(screen.getByRole("button", { name: /Inspect CPU/i }));
    expect(onInspectProcesses).toHaveBeenCalledWith("top:cpu");

    // Switch to GPU channel -> inspect Fan Speed & Memory Clock + Power Plans bridge
    fireEvent.click(screen.getByRole("tab", { name: /GPU/i }));
    expect(screen.getByText("11200 MHz")).toBeInTheDocument();
    expect(screen.getByText("45%")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: /Power Plans/i }));
    expect(onOpenPower).toHaveBeenCalledTimes(1);

    // Switch to Memory channel -> inspect allocation meter + Window Drift
    fireEvent.click(screen.getByRole("tab", { name: /Memory/i }));
    expect(screen.getByText("+512 MB")).toBeInTheDocument();
    expect(container.querySelector("meter")).not.toBeNull();

    fireEvent.click(screen.getByRole("button", { name: "Mini Mode" }));
    expect(onOpenMini).toHaveBeenCalledTimes(1);
    fireEvent.click(screen.getByRole("button", { name: "Configure" }));
    expect(onOpenSettings).toHaveBeenCalledTimes(1);

    // 4. Degraded missing-GPU inline state (zero nested bordered cards)
    const noGpuSnapshot = makeSnapshot({
      tick: {
        ...makeSnapshot().tick,
        gpu: null,
        sensorStatus: {
          state: "degraded",
          reason: "HWiNFO64 sensors not detected",
        },
      },
    });
    mockCommands.getMonitorSnapshot.mockResolvedValueOnce({
      status: "ok",
      data: noGpuSnapshot,
    });

    rerender(
      <MonitorView
        status={disabledStatus}
        config={baseMonitorConfig}
        onEnable={onEnable}
        onOpenMini={onOpenMini}
        onOpenSettings={onOpenSettings}
      />,
    );
    rerender(
      <MonitorView
        status={runningStatus}
        config={baseMonitorConfig}
        onEnable={onEnable}
        onOpenMini={onOpenMini}
        onOpenSettings={onOpenSettings}
      />,
    );

    await waitFor(() => {
      expect(screen.getByTestId("sensor-degraded-banner")).toBeInTheDocument();
    });
    fireEvent.click(screen.getByRole("tab", { name: /GPU/i }));
    expect(
      screen.getByText(/No supported GPU telemetry detected/i),
    ).toBeInTheDocument();

    const lensPanel = screen.getByRole("tabpanel");
    // Ensure zero nested bordered cards inside the Focus Lens panel
    expect(
      lensPanel.querySelectorAll(".rounded-xl.border, .rounded-lg.border"),
    ).toHaveLength(0);
    const sensorNotice = screen.getByTestId("sensor-degraded-banner");
    expect(within(sensorNotice).getByText(/HWiNFO64/i)).toBeInTheDocument();
    // Windows already reports the package power here, so only temperatures need HWiNFO64.
    expect(sensorNotice).toHaveTextContent(/enabled for CPU temperatures\.$/);

    // 5. Error state with structured ErrorCode alert
    const loadErr: AppError = {
      code: "unavailable",
      category: "unavailable",
      message: "Hardware telemetry snapshot failed",
      detail: "Collector unavailable",
      recoverable: true,
    };
    mockCommands.getMonitorSnapshot.mockResolvedValueOnce({
      status: "error",
      error: loadErr,
    });

    rerender(
      <MonitorView
        status={disabledStatus}
        config={baseMonitorConfig}
        onEnable={onEnable}
        onOpenMini={onOpenMini}
        onOpenSettings={onOpenSettings}
      />,
    );
    rerender(
      <MonitorView
        status={runningStatus}
        config={baseMonitorConfig}
        onEnable={onEnable}
        onOpenMini={onOpenMini}
        onOpenSettings={onOpenSettings}
      />,
    );

    await waitFor(() => {
      expect(screen.getByRole("alert")).toBeInTheDocument();
    });
    expect(screen.getByText("Unavailable")).toHaveAttribute(
      "title",
      "unavailable",
    );
    expect(
      screen.getByText("Hardware telemetry snapshot failed"),
    ).toBeInTheDocument();
  });

  it("supports_keyboard_time_scrubbing_core_inspection_and_peak_reset", async () => {
    render(
      <MonitorView
        status={runningStatus}
        config={baseMonitorConfig}
        onEnable={vi.fn()}
        onOpenMini={vi.fn()}
        onOpenSettings={vi.fn()}
      />,
    );

    await waitFor(() => {
      expect(
        within(screen.getByRole("tab", { name: /CPU/i })).getByText("38%"),
      ).toBeInTheDocument();
    });

    // Keyboard scrub backward on the Telemetry Scope -> reveals historical spike (74%, 71°C, 81.5 W)
    const scopeCanvas = screen.getByRole("application", {
      name: /telemetry scope/i,
    });
    fireEvent.keyDown(scopeCanvas, { key: "ArrowLeft" });

    const cpuRow = screen.getByRole("tab", { name: /CPU/i });
    expect(cpuRow).toHaveAccessibleName(/^CPU, -1s 74%, .*Temperature 71°C, Power 81\.5 W$/);
    expect(within(cpuRow).getByText("71°C")).toBeInTheDocument();
    expect(within(cpuRow).getByText("81.5 W")).toBeInTheDocument();
    expect(within(cpuRow).queryByText("4.65 GHz")).not.toBeInTheDocument();

    // Escape returns the row to live values
    fireEvent.keyDown(scopeCanvas, { key: "Escape" });
    expect(cpuRow).toHaveAccessibleName(/^CPU, Now 38%/);
    expect(within(cpuRow).getByText("4.65 GHz")).toBeInTheDocument();

    // Core Matrix shows busiest core (C6 · 85% · 68°C) and responds to focus inspection
    expect(screen.getByText(/C6 · 85%/i)).toBeInTheDocument();
    fireEvent.focus(screen.getByRole("button", { name: /Core 2: 64%, 62°C/i }));
    expect(screen.getByText(/C2 · 64%/i)).toBeInTheDocument();

    // Reset session peaks resets peak marker to current 38%
    fireEvent.click(
      screen.getByRole("button", { name: "Reset session peaks" }),
    );
    expect(screen.getByRole("status")).toHaveTextContent(
      "Session history and peaks reset",
    );
  });

  it("places samples from the tray by their real age and leaves out those older than the chart", async () => {
    const base = makeSnapshot();
    const sample = base.history[0]!;
    mockCommands.getMonitorSnapshot.mockResolvedValue({
      status: "ok",
      data: makeSnapshot({
        history: [
          { ...sample, timestampMs: 1_765_199_700_000, cpuUsagePercent: 97 },
          { ...sample, timestampMs: 1_765_199_955_000, cpuUsagePercent: 74 },
          { ...sample, timestampMs: 1_765_199_970_000, cpuUsagePercent: 20 },
          { ...base.history[2]!, cpuUsagePercent: 38.4 },
        ],
      }),
    });
    render(
      <MonitorView
        status={runningStatus}
        config={baseMonitorConfig}
        onEnable={vi.fn()}
        onOpenMini={vi.fn()}
        onOpenSettings={vi.fn()}
      />,
    );

    const cpuRow = await screen.findByRole("tab", { name: /CPU/i });
    expect(cpuRow).toHaveAccessibleName(/^CPU, Now 38%, Average 44%, Peak 74%/);

    const scopeCanvas = screen.getByRole("application", {
      name: /telemetry scope/i,
    });
    fireEvent.keyDown(scopeCanvas, { key: "Home" });
    expect(cpuRow).toHaveAccessibleName(/^CPU, -45s 74%/);
    expect(screen.getByTestId("scope-scrub-dot").style.left).toBe("25%");
    fireEvent.keyDown(scopeCanvas, { key: "ArrowRight" });
    expect(cpuRow).toHaveAccessibleName(/^CPU, -30s 20%/);
    expect(screen.getByTestId("scope-scrub-dot").style.left).toBe("50%");
  });

  it("does_not_duplicate_degraded_banner_when_module_health_is_degraded", async () => {
    const degradedStatus: ModuleStatus = {
      id: "monitor",
      name: "Monitor",
      enabled: true,
      health: {
        state: "degraded",
        reason: "Telemetry sensors are temporarily limited.",
      },
    };

    const degradedSnapshot = makeSnapshot({
      tick: {
        ...makeSnapshot().tick,
        sensorStatus: {
          state: "degraded",
          reason: "Optional sensor source unavailable",
        },
      },
    });
    mockCommands.getMonitorSnapshot.mockResolvedValueOnce({
      status: "ok",
      data: degradedSnapshot,
    });

    const { container } = render(
      <MonitorView
        status={degradedStatus}
        config={baseMonitorConfig}
        onEnable={vi.fn()}
        onOpenMini={vi.fn()}
        onOpenSettings={vi.fn()}
      />,
    );

    await waitFor(() => {
      expect(
        screen.getByText("Telemetry sensors are temporarily limited."),
      ).toBeInTheDocument();
    });

    expect(
      container.querySelectorAll('[data-testid="sensor-degraded-banner"]'),
    ).toHaveLength(0);
    expect(screen.getAllByText("Degraded")).toHaveLength(2);
    expect(
      within(screen.getByRole("tab", { name: /CPU/i })).getByText("38%"),
    ).toBeInTheDocument();
  });

  it("says why the GPU load is missing while its other readings are live", async () => {
    const tick = makeSnapshot().tick;
    mockCommands.getMonitorSnapshot.mockResolvedValueOnce({
      status: "ok",
      data: makeSnapshot({
        tick: {
          ...tick,
          gpu: tick.gpu ? { ...tick.gpu, usagePercent: null } : null,
        },
      }),
    });

    render(
      <MonitorView
        status={runningStatus}
        config={baseMonitorConfig}
        onEnable={vi.fn()}
        onOpenMini={vi.fn()}
        onOpenSettings={vi.fn()}
      />,
    );

    const gpuTab = await screen.findByRole("tab", { name: /GPU/i });
    expect(gpuTab).toHaveAccessibleName(/Now —.*58°C.*Load not reported/);

    fireEvent.click(gpuTab);
    expect(screen.getByRole("tabpanel")).toHaveTextContent(
      /The NVIDIA driver is not reporting the load right now/,
    );
  });

  it("explains a sleeping GPU instead of listing empty readings", async () => {
    const tick = makeSnapshot().tick;
    mockCommands.getMonitorSnapshot.mockResolvedValueOnce({
      status: "ok",
      data: makeSnapshot({
        tick: {
          ...tick,
          gpu: tick.gpu
            ? {
                ...tick.gpu,
                asleep: true,
                usagePercent: 0,
                memoryUsedBytes: null,
                temperatureC: null,
                powerWatts: null,
              }
            : null,
        },
      }),
    });

    render(
      <MonitorView
        status={runningStatus}
        config={baseMonitorConfig}
        onEnable={vi.fn()}
        onOpenMini={vi.fn()}
        onOpenSettings={vi.fn()}
      />,
    );

    const gpuTab = await screen.findByRole("tab", { name: /GPU/i });
    expect(gpuTab).toHaveAccessibleName(
      /Now Asleep.*Powered down while idle/,
    );

    fireEvent.click(gpuTab);
    const panel = screen.getByRole("tabpanel");
    expect(panel).toHaveTextContent(/reading its sensors would wake it up/);
    expect(panel).not.toHaveTextContent("Core clock");
  });

  it("displays_acpi_approximate_badge_and_accessible_popovers_without_win32_jargon", async () => {
    const acpiSnapshot = makeSnapshot({
      tick: {
        ...makeSnapshot().tick,
        cpu: {
          ...makeSnapshot().tick.cpu,
          temperatureC: 54,
          temperatureSource: "acpi_thermal_zone",
        },
        gpu: {
          name: "AMD Radeon RX 7900 XTX",
          source: "hwinfo_only",
          asleep: false,
          usagePercent: null,
          memoryTotalBytes: null,
          memoryUsedBytes: null,
          temperatureC: 57,
          hotspotTemperatureC: 68,
          fanSpeedPercent: null,
          powerWatts: 120.5,
          coreClockMhz: 2100,
          memoryClockMhz: null,
        },
      },
      fps: {
        enabled: true,
        status: {
          state: "permission_required",
          reason: "Access denied for frame capture",
        },
        provider: "none",
        presentmonAvailable: true,
        sample: null,
      },
    });
    mockCommands.getMonitorSnapshot.mockResolvedValueOnce({
      status: "ok",
      data: acpiSnapshot,
    });

    const { container } = render(
      <MonitorView
        status={runningStatus}
        config={{ ...baseMonitorConfig, fpsEnabled: true }}
        onEnable={vi.fn()}
        onOpenMini={vi.fn()}
        onOpenSettings={vi.fn()}
      />,
    );

    await waitFor(() => {
      expect(screen.getByText("ACPI")).toBeInTheDocument();
    });

    const toggletipTrigger = screen.getByRole("button", {
      name: /approximate ACPI temperature/i,
    });
    const targetId = toggletipTrigger.getAttribute("popovertarget");
    expect(targetId).toBeTruthy();
    const popoverEl = container.querySelector(`#${CSS.escape(targetId!)}`);
    expect(popoverEl).not.toBeNull();
    expect(popoverEl).toHaveAttribute("popover", "auto");

    // Verify Specs popover also uses native [popover="auto"] with distinct ID
    const specsTrigger = screen.getByRole("button", {
      name: "Specs",
    });
    const specsId = specsTrigger.getAttribute("popovertarget");
    expect(specsId).toBeTruthy();
    expect(specsId).not.toBe(targetId);
    expect(container.querySelector(`#${CSS.escape(specsId!)}`)).toHaveAttribute(
      "popover",
      "auto",
    );

    // Inspect FPS tab for permission guidance
    fireEvent.click(screen.getByRole("tab", { name: /FPS/i }));
    expect(screen.getByText(/Performance Log Users/i)).toBeInTheDocument();
    expect(screen.getByText(/RTSS/i)).toBeInTheDocument();

    // HwinfoOnly GPU with usagePercent == null must never display NaN
    fireEvent.click(screen.getByRole("tab", { name: /GPU/i }));
    const fullText = container.textContent ?? "";
    expect(fullText).not.toContain("NaN");

    // Strictly zero Win32 jargon in rendered copy
    for (const forbidden of [
      "PDH",
      "SHM",
      "OpenFileMappingW",
      "ETW",
      "Job Object",
      "HRESULT",
    ]) {
      expect(fullText).not.toContain(forbidden);
    }
  });

  it("pause_button_freezes_live_ticks_without_setting_aria_pressed_and_resets_on_disable", async () => {
    let emitTelemetry:
      | ((event: { payload: MonitorTelemetryEvent }) => void)
      | undefined;
    mockEvents.monitorTelemetryEvent.listen.mockImplementation((cb) => {
      emitTelemetry = cb;
      return Promise.resolve(() => {});
    });

    const initialSnapshot = makeSnapshot();
    const refreshedSnapshot = makeSnapshot({
      tick: {
        ...makeSnapshot().tick,
        cpu: {
          ...makeSnapshot().tick.cpu,
          usagePercent: 77.0,
        },
      },
    });

    mockCommands.getMonitorSnapshot
      .mockResolvedValueOnce({ status: "ok", data: initialSnapshot })
      .mockResolvedValueOnce({ status: "ok", data: refreshedSnapshot })
      .mockResolvedValueOnce({ status: "ok", data: initialSnapshot });

    const { rerender } = render(
      <MonitorView
        status={runningStatus}
        config={baseMonitorConfig}
        onEnable={vi.fn()}
        onOpenMini={vi.fn()}
        onOpenSettings={vi.fn()}
      />,
    );

    await waitFor(() => {
      expect(
        within(screen.getByRole("tab", { name: /CPU/i })).getByText("38%"),
      ).toBeInTheDocument();
      expect(emitTelemetry).toBeDefined();
    });

    const pauseButton = screen.getByRole("button", { name: "Pause" });
    expect(pauseButton).not.toHaveAttribute("aria-pressed");

    fireEvent.click(pauseButton);

    const resumeButton = screen.getByRole("button", { name: "Resume" });
    expect(resumeButton).not.toHaveAttribute("aria-pressed");

    // Emit live tick while paused -> UI must remain frozen at 38%
    act(() => {
      emitTelemetry?.({
        payload: {
          tick: {
            ...initialSnapshot.tick,
            cpu: {
              ...initialSnapshot.tick.cpu,
              usagePercent: 91.0,
            },
          },
        },
      });
    });
    expect(
      within(screen.getByRole("tab", { name: /CPU/i })).getByText("38%"),
    ).toBeInTheDocument();
    expect(screen.queryByText("91%")).not.toBeInTheDocument();

    // Clicking Resume immediately re-hydrates via getMonitorSnapshot()
    fireEvent.click(resumeButton);
    await waitFor(() => {
      expect(mockCommands.getMonitorSnapshot).toHaveBeenCalledTimes(2);
      expect(screen.getByRole("tab", { name: /^CPU, Now 77%/ })).toBeVisible();
    });
    expect(screen.getByRole("button", { name: "Pause" })).not.toHaveAttribute(
      "aria-pressed",
    );

    // Pause again, then disable Monitor -> cached snapshot and paused state reset cleanly
    fireEvent.click(screen.getByRole("button", { name: "Pause" }));
    expect(screen.getByRole("button", { name: "Resume" })).toBeInTheDocument();

    rerender(
      <MonitorView
        status={disabledStatus}
        config={baseMonitorConfig}
        onEnable={vi.fn()}
        onOpenMini={vi.fn()}
        onOpenSettings={vi.fn()}
      />,
    );
    expect(screen.getByText("Monitor is disabled")).toBeInTheDocument();
    expect(screen.queryByText("77%")).not.toBeInTheDocument();

    // Re-enabling starts fresh (unpaused) and hydrates cleanly
    rerender(
      <MonitorView
        status={runningStatus}
        config={baseMonitorConfig}
        onEnable={vi.fn()}
        onOpenMini={vi.fn()}
        onOpenSettings={vi.fn()}
      />,
    );

    await waitFor(() => {
      expect(
        within(screen.getByRole("tab", { name: /CPU/i })).getByText("38%"),
      ).toBeInTheDocument();
    });
    expect(screen.getByRole("button", { name: "Pause" })).toBeInTheDocument();
  });

  it("toggles_fps_tracking_resumes_from_idle_paused_and_updates_sample_interval", async () => {
    let emitFps: ((event: { payload: MonitorFpsEvent }) => void) | undefined;
    mockEvents.monitorFpsEvent.listen.mockImplementation((cb) => {
      emitFps = cb;
      return Promise.resolve(() => {});
    });

    const idlePausedSnapshot = makeSnapshot({
      fps: {
        enabled: true,
        status: { state: "idle_paused", idleSeconds: 180 },
        provider: "presentmon",
        presentmonAvailable: true,
        sample: null,
      },
      config: { ...baseMonitorConfig, fpsEnabled: true },
    });

    mockCommands.getMonitorSnapshot.mockResolvedValueOnce({
      status: "ok",
      data: idlePausedSnapshot,
    });

    render(
      <MonitorView
        status={runningStatus}
        config={{ ...baseMonitorConfig, fpsEnabled: true }}
        onEnable={vi.fn()}
        onOpenMini={vi.fn()}
        onOpenSettings={vi.fn()}
      />,
    );

    await waitFor(() => {
      expect(screen.getByRole("tab", { name: /FPS/i })).toBeInTheDocument();
    });

    // Focus FPS channel to inspect IdlePaused & Resume button
    fireEvent.click(screen.getByRole("tab", { name: /FPS/i }));
    expect(
      screen.getByRole("heading", { level: 2, name: "FPS tracking" }),
    ).toBeInTheDocument();

    const resumeFpsBtn = screen.getByRole("button", {
      name: /Resume Tracking/i,
    });
    fireEvent.click(resumeFpsBtn);
    await waitFor(() => {
      expect(mockCommands.resumeFpsTracking).toHaveBeenCalledTimes(1);
    });

    // Emit live FPS sample from RTSS
    act(() => {
      emitFps?.({
        payload: {
          fps: {
            enabled: true,
            status: { state: "running" },
            provider: "rtss",
            presentmonAvailable: true,
            sample: {
              processName: "cyberpunk2077.exe",
              processId: 4412,
              fps: 118.4,
              frameTimeMs: 8.4,
              fps1PercentLow: 92.2,
              fps01PercentLow: null,
              timestampMs: 1_765_200_005_000,
            },
          },
        },
      });
    });

    expect(screen.getByText("cyberpunk2077.exe")).toBeInTheDocument();
    expect(screen.getByText("RTSS")).toBeInTheDocument();
    expect(screen.getAllByText("118 FPS").length).toBeGreaterThanOrEqual(1);
    expect(screen.getByText("8.4 ms")).toBeInTheDocument();
    expect(screen.getByText("92 FPS")).toBeInTheDocument();
    expect(screen.getByText(/Smooth · 78% floor/i)).toBeInTheDocument();
    expect(screen.getByTestId("monitor-posture-pill")).toHaveTextContent(
      "In Game · 118 FPS",
    );

    // Toggle FPS tracking off via Switch
    mockCommands.setFpsTracking.mockResolvedValueOnce({
      status: "ok",
      data: {
        enabled: false,
        status: { state: "disabled" },
        provider: "none",
        presentmonAvailable: true,
        sample: null,
      },
    });
    const fpsSwitch = screen.getByRole("switch", {
      name: "Toggle FPS tracking",
    });
    const tablist = screen.getByRole("tablist", {
      name: "Hardware telemetry channels",
    });
    expect(tablist.contains(fpsSwitch)).toBe(false);
    expect(fpsSwitch.parentElement).not.toHaveClass("absolute");
    fireEvent.click(fpsSwitch);
    await waitFor(() => {
      expect(mockCommands.setFpsTracking).toHaveBeenCalledWith(false);
    });
    expect(
      screen.getByRole("tab", {
        name: "FPS, Now Off, No capture process runs",
      }),
    ).toBeVisible();

    // Update sample interval via SegmentedControl
    const intervalGroup = screen.getByRole("group", {
      name: "Telemetry sample interval",
    });
    fireEvent.click(within(intervalGroup).getByRole("button", { name: "0.5s" }));
    await waitFor(() => {
      expect(mockCommands.updateMonitorConfig).toHaveBeenCalledWith(
        expect.objectContaining({ sampleIntervalMs: 500 }),
      );
    });
  });

  it("hydrates_cleanly_when_live_telemetry_arrives_before_initial_snapshot_resolves", async () => {
    let emitTelemetry:
      | ((event: { payload: MonitorTelemetryEvent }) => void)
      | undefined;
    mockEvents.monitorTelemetryEvent.listen.mockImplementation((cb) => {
      emitTelemetry = cb;
      return Promise.resolve(() => {});
    });

    let resolveInitialSnapshot!: (value: {
      status: "ok";
      data: MonitorSnapshot;
    }) => void;
    mockCommands.getMonitorSnapshot.mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          resolveInitialSnapshot = resolve;
        }),
    );

    const { container } = render(
      <MonitorView
        status={runningStatus}
        config={baseMonitorConfig}
        onEnable={vi.fn()}
        onOpenMini={vi.fn()}
        onOpenSettings={vi.fn()}
      />,
    );

    await waitFor(() => {
      expect(emitTelemetry).toBeDefined();
    });

    const newerLiveTick = {
      ...makeSnapshot().tick,
      cpu: {
        ...makeSnapshot().tick.cpu,
        usagePercent: 64.0,
      },
      timestampMs: 1_765_200_005_000,
    };
    act(() => {
      emitTelemetry?.({ payload: { tick: newerLiveTick } });
    });

    expect(container.querySelector('[aria-busy="true"]')).not.toBeNull();

    await act(async () => {
      resolveInitialSnapshot({ status: "ok", data: makeSnapshot() });
      await Promise.resolve();
    });

    await waitFor(() => {
      expect(
        within(screen.getByRole("tab", { name: /CPU/i })).getByText("64%"),
      ).toBeInTheDocument();
    });
    expect(screen.getByText("127.0.0.1:9464/metrics")).toBeInTheDocument();
    expect(
      screen.getAllByText("AMD Ryzen 7 7800X3D").length,
    ).toBeGreaterThanOrEqual(1);
    expect(container.querySelector('[aria-busy="true"]')).toBeNull();
  });

  it("ignores_inflight_resume_hydration_when_paused_again_before_it_resolves", async () => {
    const initialSnapshot = makeSnapshot();
    let resolveResumeSnapshot!: (value: {
      status: "ok";
      data: MonitorSnapshot;
    }) => void;

    mockCommands.getMonitorSnapshot
      .mockResolvedValueOnce({ status: "ok", data: initialSnapshot })
      .mockImplementationOnce(
        () =>
          new Promise((resolve) => {
            resolveResumeSnapshot = resolve;
          }),
      );

    render(
      <MonitorView
        status={runningStatus}
        config={baseMonitorConfig}
        onEnable={vi.fn()}
        onOpenMini={vi.fn()}
        onOpenSettings={vi.fn()}
      />,
    );

    await waitFor(() => {
      expect(
        within(screen.getByRole("tab", { name: /CPU/i })).getByText("38%"),
      ).toBeInTheDocument();
    });

    fireEvent.click(screen.getByRole("button", { name: "Pause" }));
    fireEvent.click(screen.getByRole("button", { name: "Resume" }));
    expect(mockCommands.getMonitorSnapshot).toHaveBeenCalledTimes(2);

    fireEvent.click(screen.getByRole("button", { name: "Pause" }));
    expect(screen.getByRole("button", { name: "Resume" })).toBeInTheDocument();

    await act(async () => {
      resolveResumeSnapshot({
        status: "ok",
        data: makeSnapshot({
          tick: {
            ...initialSnapshot.tick,
            cpu: {
              ...initialSnapshot.tick.cpu,
              usagePercent: 88.0,
            },
          },
        }),
      });
      await Promise.resolve();
    });

    expect(
      within(screen.getByRole("tab", { name: /CPU/i })).getByText("38%"),
    ).toBeInTheDocument();
    expect(screen.queryByText("88%")).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Resume" })).toBeInTheDocument();
  });

  it("rehydrates_prometheus_status_when_external_config_updates_prometheus_enabled", async () => {
    const initialSnapshot = makeSnapshot({
      prometheus: { state: "disabled" },
      config: { ...baseMonitorConfig, prometheusEnabled: false },
    });
    const enabledSnapshot = makeSnapshot({
      prometheus: {
        state: "listening",
        url: "http://127.0.0.1:9464/metrics",
        port: 9464,
      },
      config: { ...baseMonitorConfig, prometheusEnabled: true },
    });

    mockCommands.getMonitorSnapshot
      .mockResolvedValueOnce({ status: "ok", data: initialSnapshot })
      .mockResolvedValueOnce({ status: "ok", data: enabledSnapshot });

    const { rerender } = render(
      <MonitorView
        status={runningStatus}
        config={{ ...baseMonitorConfig, prometheusEnabled: false }}
        onEnable={vi.fn()}
        onOpenMini={vi.fn()}
        onOpenSettings={vi.fn()}
      />,
    );

    await waitFor(() => {
      expect(mockCommands.getMonitorSnapshot).toHaveBeenCalledTimes(1);
      expect(
        within(screen.getByRole("tab", { name: /CPU/i })).getByText("38%"),
      ).toBeInTheDocument();
    });
    expect(screen.queryByText("127.0.0.1:9464/metrics")).not.toBeInTheDocument();

    rerender(
      <MonitorView
        status={runningStatus}
        config={{ ...baseMonitorConfig, prometheusEnabled: true }}
        onEnable={vi.fn()}
        onOpenMini={vi.fn()}
        onOpenSettings={vi.fn()}
      />,
    );

    await waitFor(() => {
      expect(mockCommands.getMonitorSnapshot).toHaveBeenCalledTimes(2);
      expect(screen.getByText("127.0.0.1:9464/metrics")).toBeInTheDocument();
    });

    rerender(
      <MonitorView
        status={runningStatus}
        config={{ ...baseMonitorConfig, prometheusEnabled: true }}
        onEnable={vi.fn()}
        onOpenMini={vi.fn()}
        onOpenSettings={vi.fn()}
      />,
    );
    expect(mockCommands.getMonitorSnapshot).toHaveBeenCalledTimes(2);
  });

  it("announces_copy_failure_when_clipboard_api_is_unavailable", async () => {
    const originalClipboard = Object.getOwnPropertyDescriptor(
      navigator,
      "clipboard",
    );
    Object.defineProperty(navigator, "clipboard", {
      value: undefined,
      configurable: true,
    });

    try {
      render(
        <MonitorView
          status={runningStatus}
          config={baseMonitorConfig}
          onEnable={vi.fn()}
          onOpenMini={vi.fn()}
          onOpenSettings={vi.fn()}
        />,
      );

      await waitFor(() => {
        expect(screen.getByText("127.0.0.1:9464/metrics")).toBeInTheDocument();
      });

      fireEvent.click(screen.getByRole("button", { name: "Copy URL" }));

      expect(screen.getByRole("status")).toHaveTextContent(
        "Unable to copy metrics URL",
      );
      expect(screen.getByRole("status")).not.toHaveTextContent(
        "Metrics URL copied",
      );

      fireEvent.click(screen.getByRole("button", { name: "Copy snapshot" }));
      expect(screen.getByRole("status")).toHaveTextContent(
        "Unable to copy hardware snapshot",
      );
    } finally {
      if (originalClipboard) {
        Object.defineProperty(navigator, "clipboard", originalClipboard);
      } else {
        delete (navigator as unknown as Record<string, unknown>).clipboard;
      }
    }
  });

  it("renders Top Active chips on CPU and Memory channels, emits focus deep-links on click, and polls 400ms once when cpuReady is false", async () => {
    vi.useFakeTimers();
    try {
      const onInspectProcesses = vi.fn();
      const coldMemoryOnly: MonitorTopConsumers = {
        cpuReady: false,
        topCpu: [],
        topMemory: [
          {
            pid: 4100,
            name: "Code.exe",
            processCount: 14,
            cpuUsagePercent: 0,
            memoryBytes: 2_147_483_648,
          },
        ],
        capturedAtMs: 1_765_200_000_000,
      };
      const warmConsumers: MonitorTopConsumers = {
        cpuReady: true,
        topCpu: [
          {
            pid: 8820,
            name: "cargo.exe",
            processCount: 3,
            cpuUsagePercent: 41.2,
            memoryBytes: 536_870_912,
          },
        ],
        topMemory: coldMemoryOnly.topMemory,
        capturedAtMs: 1_765_200_002_400,
      };
      const quietConsumers: MonitorTopConsumers = {
        cpuReady: true,
        topCpu: [],
        topMemory: [],
        capturedAtMs: 1_765_200_004_400,
      };

      // Poll 1: cold (cpuReady: false) -> primes at 400ms.
      // Poll 2 (at 400ms): still cold -> MUST back off to 2000ms (1-shot cap).
      // Poll 3 (at 2400ms): warm with cargo.exe (3) 41.2%.
      // Poll 4 (at 4400ms): transient error -> MUST preserve cached cargo.exe chip and never show ErrorBanner.
      // Poll 5 (at 6400ms): quiet idle state -> "No active processes above 0.1% CPU".
      mockCommands.getMonitorTopConsumers
        .mockResolvedValueOnce({ status: "ok", data: coldMemoryOnly })
        .mockResolvedValueOnce({ status: "ok", data: coldMemoryOnly })
        .mockResolvedValueOnce({ status: "ok", data: warmConsumers })
        .mockResolvedValueOnce({
          status: "error",
          error: {
            code: "unavailable",
            category: "unavailable",
            message: "Transient usage error",
            detail: null,
            recoverable: true,
          },
        })
        .mockResolvedValueOnce({ status: "ok", data: quietConsumers });

      const { unmount } = render(
        <MonitorView
          status={runningStatus}
          config={baseMonitorConfig}
          onEnable={vi.fn()}
          onOpenMini={vi.fn()}
          onOpenSettings={vi.fn()}
          onInspectProcesses={onInspectProcesses}
        />,
      );

      await act(async () => {
        await Promise.resolve();
      });

      expect(mockCommands.getMonitorTopConsumers).toHaveBeenCalledTimes(1);
      expect(
        screen.getByText("Sampling active processes..."),
      ).toBeInTheDocument();

      // At 400ms: single fast cold prime fires.
      await act(async () => {
        vi.advanceTimersByTime(400);
        await Promise.resolve();
      });
      expect(mockCommands.getMonitorTopConsumers).toHaveBeenCalledTimes(2);

      // Still cpuReady: false -> advancing another 400ms MUST NOT fire a second fast prime!
      await act(async () => {
        vi.advanceTimersByTime(400);
        await Promise.resolve();
      });
      expect(mockCommands.getMonitorTopConsumers).toHaveBeenCalledTimes(2);

      // Advancing the remaining 1600ms (total 2000ms backoff) triggers Poll 3 -> warm chip renders.
      await act(async () => {
        vi.advanceTimersByTime(1600);
        await Promise.resolve();
      });
      expect(mockCommands.getMonitorTopConsumers).toHaveBeenCalledTimes(3);

      const cpuChip = screen.getByRole("button", {
        name: "Inspect cargo.exe (41.2% CPU) in Processes",
      });
      expect(cpuChip).toHaveTextContent("cargo.exe");
      expect(cpuChip).toHaveTextContent("(3)");
      expect(cpuChip).toHaveTextContent("41.2%");
      fireEvent.click(cpuChip);
      expect(onInspectProcesses).toHaveBeenCalledWith(
        "focus:cpu:8820:cargo.exe",
      );

      // Poll 4 errors -> cached chip stays intact and main ErrorBanner is NOT shown.
      await act(async () => {
        vi.advanceTimersByTime(2000);
        await Promise.resolve();
      });
      expect(mockCommands.getMonitorTopConsumers).toHaveBeenCalledTimes(4);
      expect(
        screen.getByRole("button", {
          name: "Inspect cargo.exe (41.2% CPU) in Processes",
        }),
      ).toBeInTheDocument();
      expect(
        screen.queryByText("Transient usage error"),
      ).not.toBeInTheDocument();

      // Switch to Memory channel -> shows Inspect Memory + Code.exe chip.
      fireEvent.click(screen.getByRole("tab", { name: /Memory/i }));
      fireEvent.click(screen.getByRole("button", { name: /Inspect Memory/i }));
      expect(onInspectProcesses).toHaveBeenCalledWith("top:memory");

      const memChip = screen.getByRole("button", {
        name: "Inspect Code.exe (2.0 GB memory) in Processes",
      });
      expect(memChip).toHaveTextContent("Code.exe");
      expect(memChip).toHaveTextContent("(14)");
      expect(memChip).toHaveTextContent("2.0 GB");
      fireEvent.click(memChip);
      expect(onInspectProcesses).toHaveBeenCalledWith(
        "focus:memory:4100:Code.exe",
      );

      // Switch back to CPU and advance to Poll 5 -> quiet idle copy renders.
      fireEvent.click(screen.getByRole("tab", { name: /CPU/i }));
      await act(async () => {
        vi.advanceTimersByTime(2000);
        await Promise.resolve();
      });
      expect(
        screen.getByText("No active processes above 0.1% CPU"),
      ).toBeInTheDocument();

      unmount();

      // Initial error with zero cached data -> muted fallback copy, zero ErrorBanner.
      mockCommands.getMonitorTopConsumers.mockReset();
      mockCommands.getMonitorTopConsumers.mockResolvedValue({
        status: "error",
        error: {
          code: "unavailable",
          category: "unavailable",
          message: "Usage reader unavailable",
          detail: null,
          recoverable: true,
        },
      });
      render(
        <MonitorView
          status={runningStatus}
          config={baseMonitorConfig}
          onEnable={vi.fn()}
          onOpenMini={vi.fn()}
          onOpenSettings={vi.fn()}
          onInspectProcesses={onInspectProcesses}
        />,
      );
      await act(async () => {
        await Promise.resolve();
      });
      expect(
        screen.getByText("Process attribution unavailable"),
      ).toBeInTheDocument();
      expect(
        screen.queryByText("Usage reader unavailable"),
      ).not.toBeInTheDocument();
    } finally {
      vi.useRealTimers();
    }
  });

  it("stops polling getMonitorTopConsumers when paused, hidden, disabled, or viewing GPU/FPS", async () => {
    vi.useFakeTimers();
    const originalVisibility = Object.getOwnPropertyDescriptor(
      Document.prototype,
      "visibilityState",
    );
    let currentVisibility: DocumentVisibilityState = "visible";
    Object.defineProperty(document, "visibilityState", {
      configurable: true,
      get: () => currentVisibility,
    });

    try {
      const { rerender } = render(
        <MonitorView
          status={runningStatus}
          config={baseMonitorConfig}
          onEnable={vi.fn()}
          onOpenMini={vi.fn()}
          onOpenSettings={vi.fn()}
        />,
      );

      await act(async () => {
        await Promise.resolve();
      });
      expect(mockCommands.getMonitorTopConsumers).toHaveBeenCalledTimes(1);

      // 1. Pause stops polling.
      fireEvent.click(screen.getByRole("button", { name: "Pause" }));
      await act(async () => {
        vi.advanceTimersByTime(6000);
        await Promise.resolve();
      });
      expect(mockCommands.getMonitorTopConsumers).toHaveBeenCalledTimes(1);

      // Resume resumes polling cleanly.
      fireEvent.click(screen.getByRole("button", { name: "Resume" }));
      await act(async () => {
        await Promise.resolve();
      });
      expect(mockCommands.getMonitorTopConsumers).toHaveBeenCalledTimes(2);

      // 2. Document hidden stops polling.
      currentVisibility = "hidden";
      await act(async () => {
        document.dispatchEvent(new Event("visibilitychange"));
      });
      await act(async () => {
        vi.advanceTimersByTime(6000);
        await Promise.resolve();
      });
      expect(mockCommands.getMonitorTopConsumers).toHaveBeenCalledTimes(2);

      currentVisibility = "visible";
      await act(async () => {
        document.dispatchEvent(new Event("visibilitychange"));
        await Promise.resolve();
      });
      expect(mockCommands.getMonitorTopConsumers).toHaveBeenCalledTimes(3);

      // 3. Switching to GPU or FPS stops polling and hides Top Active strip.
      fireEvent.click(screen.getByRole("tab", { name: /GPU/i }));
      expect(screen.queryByText("Top Active")).not.toBeInTheDocument();
      await act(async () => {
        vi.advanceTimersByTime(6000);
        await Promise.resolve();
      });
      expect(mockCommands.getMonitorTopConsumers).toHaveBeenCalledTimes(3);

      fireEvent.click(screen.getByRole("tab", { name: /FPS/i }));
      expect(screen.queryByText("Top Active")).not.toBeInTheDocument();
      await act(async () => {
        vi.advanceTimersByTime(6000);
        await Promise.resolve();
      });
      expect(mockCommands.getMonitorTopConsumers).toHaveBeenCalledTimes(3);

      // 4. Disabling Monitor causes zero polling.
      rerender(
        <MonitorView
          status={disabledStatus}
          config={baseMonitorConfig}
          onEnable={vi.fn()}
          onOpenMini={vi.fn()}
          onOpenSettings={vi.fn()}
        />,
      );
      await act(async () => {
        vi.advanceTimersByTime(6000);
        await Promise.resolve();
      });
      expect(mockCommands.getMonitorTopConsumers).toHaveBeenCalledTimes(3);
    } finally {
      if (originalVisibility) {
        Object.defineProperty(
          Document.prototype,
          "visibilityState",
          originalVisibility,
        );
      }
      delete (document as unknown as Record<string, unknown>).visibilityState;
      vi.useRealTimers();
    }
  });

  it("upgrades active FPS game badge to clickable button emitting focus:cpu deep-link", async () => {
    const onInspectProcesses = vi.fn();
    mockCommands.getMonitorSnapshot.mockResolvedValueOnce({
      status: "ok",
      data: makeSnapshot({
        fps: {
          enabled: true,
          status: { state: "running" },
          provider: "presentmon",
          presentmonAvailable: true,
          sample: {
            processName: "cyberpunk2077.exe",
            processId: 4242,
            fps: 118.4,
            frameTimeMs: 8.45,
            fps1PercentLow: 94.2,
            fps01PercentLow: 81.0,
            timestampMs: 1_765_200_000_000,
          },
        },
      }),
    });

    render(
      <MonitorView
        status={runningStatus}
        config={{ ...baseMonitorConfig, fpsEnabled: true }}
        onEnable={vi.fn()}
        onOpenMini={vi.fn()}
        onOpenSettings={vi.fn()}
        onInspectProcesses={onInspectProcesses}
      />,
    );

    await waitFor(() => {
      expect(
        screen.getByRole("tab", { name: /FPS/i }),
      ).toBeInTheDocument();
    });

    fireEvent.click(screen.getByRole("tab", { name: /FPS/i }));
    const gameButton = screen.getByRole("button", {
      name: "Inspect cyberpunk2077.exe (PID 4242) in Processes",
    });
    expect(gameButton).toHaveTextContent("cyberpunk2077.exe");
    expect(gameButton).toHaveTextContent("#4242");

    fireEvent.click(gameButton);
    expect(onInspectProcesses).toHaveBeenCalledWith(
      "focus:cpu:4242:cyberpunk2077.exe",
    );
  });

  it("renders_commit_meter_and_system_cache_in_memory_lens_and_degrades_when_null", async () => {
    const { rerender, container } = render(
      <MonitorView
        status={runningStatus}
        config={baseMonitorConfig}
        onEnable={vi.fn()}
        onOpenMini={vi.fn()}
        onOpenSettings={vi.fn()}
      />,
    );

    await waitFor(() => {
      expect(screen.getByRole("tab", { name: /Memory/i })).toBeInTheDocument();
    });

    // The Memory row shows commit next to used and total memory.
    expect(
      within(screen.getByRole("tab", { name: /Memory/i })).getByText(
        /Commit 50%/i,
      ),
    ).toBeInTheDocument();

    // Switch to Memory lens -> shows Committed Memory meter, Commit Peak, System Cache, and plain-language popover.
    fireEvent.click(screen.getByRole("tab", { name: /Memory/i }));
    expect(
      screen.getByLabelText("Committed memory usage"),
    ).toBeInTheDocument();
    expect(screen.getByText("20.0 GB committed")).toBeInTheDocument();
    expect(screen.getByText(/50% of 40\.0 GB limit/i)).toBeInTheDocument();
    expect(screen.getByText("Commit peak")).toBeInTheDocument();
    expect(screen.getByText("24.0 GB")).toBeInTheDocument();
    expect(screen.getByText("System cache")).toBeInTheDocument();
    expect(screen.getByText("3.0 GB")).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: /About committed memory/i }),
    ).toBeInTheDocument();
    expect(container.textContent).not.toContain("K32GetPerformanceInfo");
    expect(container.textContent).not.toContain("PERFORMANCE_INFORMATION");
    expect(container.textContent).not.toContain("CommitTotal");

    // Degraded state when commit is null -> renders graceful fallback without crashing.
    const degradedSnap = makeSnapshot();
    degradedSnap.tick.ram.commit = null;
    mockCommands.getMonitorSnapshot.mockResolvedValueOnce({
      status: "ok",
      data: degradedSnap,
    });

    rerender(
      <MonitorView
        status={disabledStatus}
        config={baseMonitorConfig}
        onEnable={vi.fn()}
        onOpenMini={vi.fn()}
        onOpenSettings={vi.fn()}
      />,
    );
    rerender(
      <MonitorView
        status={runningStatus}
        config={baseMonitorConfig}
        onEnable={vi.fn()}
        onOpenMini={vi.fn()}
        onOpenSettings={vi.fn()}
      />,
    );

    await waitFor(() => {
      expect(
        screen.getByText("Commit details unavailable"),
      ).toBeInTheDocument();
    });
    expect(
      screen.queryByLabelText("Committed memory usage"),
    ).not.toBeInTheDocument();
  });

  it("memory_scope_plots_commit_trace_and_filters_out_of_window_markers", async () => {
    const inWindowIncident: FlightIncident = {
      id: 7,
      kind: "commit_pressure",
      severity: "critical",
      timestampMs: 1_765_199_999_000,
      title: "Committed memory saturated",
      summary:
        "Committed memory reached 96% (41.2 GB / 42.9 GB) while physical RAM was at 44%.",
      triggerValueLabel: "Commit 96%",
      metrics: {
        cpuUsagePercent: 38.4,
        cpuTemperatureC: 61.5,
        ramUsagePercent: 43.8,
        ramUsedBytes: 15_032_385_536,
        commitUsagePercent: 96.0,
        commitUsedBytes: 44_238_162_739,
        commitLimitBytes: 46_063_524_249,
        gpuUsagePercent: 52.0,
        gpuTemperatureC: 58.0,
        fps: null,
        fps1PercentLow: null,
        frameTimeMs: null,
        fpsProcessName: null,
      },
      topCpu: [],
      topMemory: [],
    };
    const oldIncident: FlightIncident = {
      ...inWindowIncident,
      id: 5,
      timestampMs: 1_765_199_900_000,
      title: "Older out-of-window spike",
    };
    const nullTimestampIncident: FlightIncident = {
      ...inWindowIncident,
      id: 4,
      timestampMs: null,
      title: "Null timestamp incident",
    };

    mockCommands.getMonitorSnapshot.mockResolvedValueOnce({
      status: "ok",
      data: makeSnapshot({
        incidents: [inWindowIncident, oldIncident, nullTimestampIncident],
      }),
    });

    const { container } = render(
      <MonitorView
        status={runningStatus}
        config={baseMonitorConfig}
        onEnable={vi.fn()}
        onOpenMini={vi.fn()}
        onOpenSettings={vi.fn()}
      />,
    );

    await waitFor(() => {
      expect(screen.getByTestId("incident-marker-7")).toBeInTheDocument();
    });

    // Out-of-window and null-timestamp incidents must be filtered out from SVG overlay markers.
    expect(screen.queryByTestId("incident-marker-5")).not.toBeInTheDocument();
    expect(screen.queryByTestId("incident-marker-4")).not.toBeInTheDocument();

    const marker = screen.getByTestId("incident-marker-7");
    expect(marker.getAttribute("style")).not.toContain("NaN");
    expect(marker.getAttribute("style")).toMatch(/left:\s*\d+(\.\d+)?%/);

    // Switch scope lens to Memory -> the Commit dashed trace and its end label appear.
    const scopeFilter = screen.getByRole("group", {
      name: "Scope channel filter",
    });
    fireEvent.click(within(scopeFilter).getByRole("button", { name: "Memory" }));
    expect(screen.getByTestId("scope-commit-trace")).toBeInTheDocument();
    expect(
      screen.getByTestId("scope-end-labels"),
    ).toHaveTextContent(/50%Commit/);

    // Pressing Space on a focused incident marker must not bubble to pause the scope.
    marker.focus();
    fireEvent.keyDown(marker, { key: " ", code: "Space" });
    expect(screen.getByRole("button", { name: "Pause" })).toBeInTheDocument();

    // Clicking the marker opens FlightRecorderPanel with incident #7 selected.
    fireEvent.click(marker);
    expect(screen.getByTestId("flight-recorder-panel")).toBeInTheDocument();
    expect(
      within(screen.getByTestId("flight-recorder-panel")).getByText(
        "Committed memory reached 96% (41.2 GB / 42.9 GB) while physical RAM was at 44%.",
      ),
    ).toBeInTheDocument();
    // Out-of-window incident remains selectable inside the panel list.
    expect(
      within(screen.getByTestId("flight-recorder-panel")).getByText(
        "Older out-of-window spike",
      ),
    ).toBeInTheDocument();
    expect(container.textContent).not.toContain("K32GetPerformanceInfo");
  });

  it("flight_recorder_panel_collapsed_by_default_and_handles_empty_state", async () => {
    render(
      <MonitorView
        status={runningStatus}
        config={baseMonitorConfig}
        onEnable={vi.fn()}
        onOpenMini={vi.fn()}
        onOpenSettings={vi.fn()}
      />,
    );

    await waitFor(() => {
      expect(
        screen.getByRole("button", { name: /Flight Recorder/i }),
      ).toBeInTheDocument();
    });

    // Collapsed by default -> 0 px (not mounted).
    const toggle = screen.getByRole("button", { name: /Flight Recorder/i });
    expect(toggle).toHaveAttribute("aria-expanded", "false");
    expect(
      screen.queryByTestId("flight-recorder-panel"),
    ).not.toBeInTheDocument();

    // Clicking toggle opens empty state explaining zero disk writes.
    fireEvent.click(toggle);
    expect(toggle).toHaveAttribute("aria-expanded", "true");
    const panel = screen.getByTestId("flight-recorder-panel");
    expect(panel).toBeInTheDocument();
    expect(
      within(panel).getByText(/In-memory · Zero disk writes/i),
    ).toBeInTheDocument();
    expect(
      within(panel).getByText(/No anomalies recorded in this session/i),
    ).toBeInTheDocument();
  });

  it("flight_recorder_panel_supports_single_and_session_export_clear_and_process_handoff", async () => {
    const onInspectProcesses = vi.fn();
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, "clipboard", {
      configurable: true,
      value: { writeText },
    });

    const incident: FlightIncident = {
      id: 12,
      kind: "cpu_spike",
      severity: "warning",
      timestampMs: 1_765_199_999_000,
      title: "Sustained CPU spike",
      summary:
        "CPU utilization stayed at 95% at 4.65 GHz across 16 logical threads.",
      triggerValueLabel: "CPU 95%",
      metrics: {
        cpuUsagePercent: 95.0,
        cpuTemperatureC: 79.0,
        ramUsagePercent: 52.0,
        ramUsedBytes: 17_179_869_184,
        commitUsagePercent: 60.0,
        commitUsedBytes: 25_769_803_776,
        commitLimitBytes: 42_949_672_960,
        gpuUsagePercent: 20.0,
        gpuTemperatureC: 48.0,
        fps: null,
        fps1PercentLow: null,
        frameTimeMs: null,
        fpsProcessName: null,
      },
      topCpu: [
        {
          pid: 9100,
          name: "rustc.exe",
          processCount: 3,
          cpuUsagePercent: 68.5,
          memoryBytes: 1_610_612_736,
        },
      ],
      topMemory: [
        {
          pid: 4200,
          name: "vmmemWSL",
          processCount: 1,
          cpuUsagePercent: 4.0,
          memoryBytes: 8_589_934_592,
        },
      ],
    };

    mockCommands.getMonitorSnapshot.mockResolvedValueOnce({
      status: "ok",
      data: makeSnapshot({ incidents: [incident] }),
    });
    mockCommands.renderMonitorIncidentsReport.mockResolvedValueOnce({
      status: "ok",
      data: "# Incident #12 Markdown",
    });
    mockCommands.saveMonitorIncidentsReport
      .mockResolvedValueOnce({
        status: "ok",
        data: "C:\\Reports\\caliber-incident-12.md",
      })
      .mockResolvedValueOnce({
        status: "ok",
        data: "C:\\Reports\\caliber-incidents-session.json",
      });

    render(
      <MonitorView
        status={runningStatus}
        config={baseMonitorConfig}
        onEnable={vi.fn()}
        onOpenMini={vi.fn()}
        onOpenSettings={vi.fn()}
        onInspectProcesses={onInspectProcesses}
      />,
    );

    await waitFor(() => {
      expect(
        screen.getByRole("button", { name: /Flight Recorder/i }),
      ).toBeInTheDocument();
    });

    fireEvent.click(screen.getByRole("button", { name: /Flight Recorder/i }));
    const panel = screen.getByTestId("flight-recorder-panel");

    // Culprit chip deep-links into Processes.
    fireEvent.click(
      within(panel).getByRole("button", {
        name: /Inspect rustc\.exe .*CPU.* in Processes/i,
      }),
    );
    expect(onInspectProcesses).toHaveBeenCalledWith("focus:cpu:9100:rustc.exe");

    fireEvent.click(
      within(panel).getByRole("button", {
        name: /Inspect vmmemWSL .*memory.* in Processes/i,
      }),
    );
    expect(onInspectProcesses).toHaveBeenCalledWith(
      "focus:memory:4200:vmmemWSL",
    );

    // Per-incident Copy Markdown.
    fireEvent.click(
      within(panel).getByRole("button", { name: "Copy Markdown" }),
    );
    await waitFor(() => {
      expect(mockCommands.renderMonitorIncidentsReport).toHaveBeenCalledWith(
        12,
        "markdown",
      );
      expect(writeText).toHaveBeenCalledWith("# Incident #12 Markdown");
    });

    // Per-incident Save .md.
    fireEvent.click(within(panel).getByRole("button", { name: "Save .md" }));
    await waitFor(() => {
      expect(mockCommands.saveMonitorIncidentsReport).toHaveBeenCalledWith(
        12,
        "markdown",
      );
    });

    // Header Export Session -> verify native [popover="auto"] target and trigger Save Session .json (incidentId: null).
    const exportSessionBtn = within(panel).getByRole("button", {
      name: "Export Session",
    });
    const exportPopoverId = exportSessionBtn.getAttribute("popovertarget");
    expect(exportPopoverId).toBeTruthy();
    const exportPopover = panel.querySelector(
      `#${CSS.escape(exportPopoverId!)}`,
    );
    expect(exportPopover).not.toBeNull();
    expect(exportPopover).toHaveAttribute("popover", "auto");
    fireEvent.click(exportSessionBtn);
    fireEvent.click(
      within(exportPopover as HTMLElement).getByRole("button", {
        name: "Save Session .json",
        hidden: true,
      }),
    );
    await waitFor(() => {
      expect(mockCommands.saveMonitorIncidentsReport).toHaveBeenCalledWith(
        null,
        "json",
      );
    });

    // Clear opens confirmation dialog before deleting incidents.
    fireEvent.click(within(panel).getByRole("button", { name: "Clear" }));
    expect(mockCommands.clearMonitorIncidents).not.toHaveBeenCalled();
    const confirmDialog = await screen.findByRole("heading", {
      name: "Clear Captured Incidents?",
    });
    expect(confirmDialog).toBeInTheDocument();
    fireEvent.click(
      screen.getByRole("button", { name: "Clear Incidents" }),
    );
    await waitFor(() => {
      expect(mockCommands.clearMonitorIncidents).toHaveBeenCalledTimes(1);
    });
  });

  it("resyncs_incidents_and_history_on_visibility_restore_after_tray_hide", async () => {
    const originalVisibility = Object.getOwnPropertyDescriptor(
      Document.prototype,
      "visibilityState",
    );
    let currentVisibility: DocumentVisibilityState = "visible";
    Object.defineProperty(document, "visibilityState", {
      configurable: true,
      get: () => currentVisibility,
    });

    const trayIncident: FlightIncident = {
      id: 19,
      kind: "commit_pressure",
      severity: "critical",
      timestampMs: 1_765_200_000_000,
      title: "Committed memory saturated",
      summary:
        "Committed memory reached 96% while Caliber was minimized to the tray.",
      triggerValueLabel: "Commit 96%",
      metrics: {
        cpuUsagePercent: 40.0,
        cpuTemperatureC: 65.0,
        ramUsagePercent: 58.0,
        ramUsedBytes: 19_000_000_000,
        commitUsagePercent: 96.0,
        commitUsedBytes: 41_000_000_000,
        commitLimitBytes: 42_949_672_960,
        gpuUsagePercent: 20.0,
        gpuTemperatureC: 50.0,
        fps: null,
        fps1PercentLow: null,
        frameTimeMs: null,
        fpsProcessName: null,
      },
      topCpu: [],
      topMemory: [],
    };

    try {
      mockCommands.getMonitorSnapshot
        .mockResolvedValueOnce({
          status: "ok",
          data: makeSnapshot({ incidents: [] }),
        })
        .mockResolvedValueOnce({
          status: "ok",
          data: makeSnapshot({ incidents: [trayIncident] }),
        });

      render(
        <MonitorView
          status={runningStatus}
          config={baseMonitorConfig}
          onEnable={vi.fn()}
          onOpenMini={vi.fn()}
          onOpenSettings={vi.fn()}
        />,
      );

      await waitFor(() => {
        expect(
          screen.getByRole("button", { name: /Flight Recorder/i }),
        ).toBeInTheDocument();
      });
      expect(mockCommands.getMonitorSnapshot).toHaveBeenCalledTimes(1);
      expect(screen.queryByTestId("incident-marker-19")).not.toBeInTheDocument();

      // Hide to tray -> no hydration call.
      currentVisibility = "hidden";
      await act(async () => {
        document.dispatchEvent(new Event("visibilitychange"));
      });
      expect(mockCommands.getMonitorSnapshot).toHaveBeenCalledTimes(1);

      // Restore from tray -> re-hydrates snapshot and surfaces missed incident.
      currentVisibility = "visible";
      await act(async () => {
        document.dispatchEvent(new Event("visibilitychange"));
        await Promise.resolve();
      });

      await waitFor(() => {
        expect(mockCommands.getMonitorSnapshot).toHaveBeenCalledTimes(2);
        expect(screen.getByTestId("incident-marker-19")).toBeInTheDocument();
      });

      // When paused, visibility restore must not overwrite frozen telemetry.
      fireEvent.click(screen.getByRole("button", { name: "Pause" }));
      currentVisibility = "hidden";
      await act(async () => {
        document.dispatchEvent(new Event("visibilitychange"));
      });
      currentVisibility = "visible";
      await act(async () => {
        document.dispatchEvent(new Event("visibilitychange"));
        await Promise.resolve();
      });
      expect(mockCommands.getMonitorSnapshot).toHaveBeenCalledTimes(2);
    } finally {
      if (originalVisibility) {
        Object.defineProperty(
          Document.prototype,
          "visibilityState",
          originalVisibility,
        );
      }
      delete (document as unknown as Record<string, unknown>).visibilityState;
    }
  });

  it("ignores delayed clipboard copy resolution and timers after MonitorView unmounts", async () => {
    let resolveCopy: (() => void) | null = null;
    const writeText = vi.fn(
      () =>
        new Promise<void>((resolve) => {
          resolveCopy = resolve;
        }),
    );
    const originalClipboard = navigator.clipboard;
    Object.defineProperty(navigator, "clipboard", {
      configurable: true,
      value: { writeText },
    });

    const consoleErrorSpy = vi
      .spyOn(console, "error")
      .mockImplementation(() => {});

    try {
      const { unmount } = render(
        <MonitorView
          status={runningStatus}
          config={baseMonitorConfig}
          onEnable={vi.fn()}
          onOpenMini={vi.fn()}
          onOpenSettings={vi.fn()}
        />,
      );

      await waitFor(() => {
        expect(
          screen.getByRole("button", { name: "Copy snapshot" }),
        ).toBeInTheDocument();
      });

      fireEvent.click(
        screen.getByRole("button", { name: "Copy snapshot" }),
      );
      expect(writeText).toHaveBeenCalledTimes(1);

      // Unmount while navigator.clipboard.writeText is still pending.
      unmount();

      await act(async () => {
        resolveCopy?.();
        await Promise.resolve();
      });

      expect(consoleErrorSpy).not.toHaveBeenCalled();
    } finally {
      consoleErrorSpy.mockRestore();
      Object.defineProperty(navigator, "clipboard", {
        configurable: true,
        value: originalClipboard,
      });
    }
  });

  it("places posture pill beside the heading, normalizes header action heights, and renders scope scrub dot and y-axis ticks", async () => {
    render(
      <MonitorView
        status={runningStatus}
        config={baseMonitorConfig}
        onEnable={vi.fn()}
        onOpenMini={vi.fn()}
        onOpenSettings={vi.fn()}
      />,
    );

    await waitFor(() => {
      expect(screen.getByTestId("monitor-posture-pill")).toBeInTheDocument();
    });

    const heading = screen.getByRole("heading", {
      level: 1,
      name: "Monitor",
    });
    const posture = screen.getByTestId("monitor-posture-pill");
    expect(heading.parentElement).toContainElement(posture);

    // One button class sets one height. No header action may override it.
    for (const name of [
      "Pause",
      "Reset session peaks",
      "Copy snapshot",
      "Mini Mode",
    ]) {
      const action = screen.getByRole("button", { name });
      expect(action).toHaveClass("caliber-btn");
      expect(action).not.toHaveClass("caliber-btn-sm");
      expect(action.className).not.toMatch(/(?:^|\s)(?:min-)?h-/);
    }
    for (const name of ["Reset session peaks", "Copy snapshot"]) {
      expect(screen.getByRole("button", { name })).toHaveClass(
        "caliber-btn-icon",
      );
    }

    const scopeCanvas = screen.getByRole("application", {
      name: /telemetry scope/i,
    });
    for (const tick of ["100", "50", "0"]) {
      expect(within(scopeCanvas).getByText(tick)).toBeInTheDocument();
    }
    expect(screen.queryByTestId("scope-scrub-dot")).not.toBeInTheDocument();

    fireEvent.keyDown(scopeCanvas, { key: "ArrowLeft" });
    expect(screen.getByTestId("scope-scrub-dot")).toBeInTheDocument();
    expect(screen.getByText("Esc returns to live values")).toBeInTheDocument();

    fireEvent.keyDown(scopeCanvas, { key: "Escape" });
    expect(screen.queryByTestId("scope-scrub-dot")).not.toBeInTheDocument();
  });

  it("splits area fill path across null FPS gaps instead of bridging missing samples", async () => {
    const gappedSnapshot = makeSnapshot({
      history: [
        {
          timestampMs: 1_765_199_996_000,
          cpuUsagePercent: 20,
          cpuTemperatureC: 55,
          cpuPowerWatts: 40,
          ramUsagePercent: 40,
          ramUsedBytes: 14_000_000_000,
          commitUsagePercent: 45,
          gpuUsagePercent: 30,
          gpuTemperatureC: 50,
          gpuVramUsedBytes: 5_000_000_000,
          fps: 60,
          frameTimeMs: 16.7,
          fps1PercentLow: 52,
        },
        {
          timestampMs: 1_765_199_997_000,
          cpuUsagePercent: 25,
          cpuTemperatureC: 56,
          cpuPowerWatts: 42,
          ramUsagePercent: 40,
          ramUsedBytes: 14_000_000_000,
          commitUsagePercent: 45,
          gpuUsagePercent: 32,
          gpuTemperatureC: 51,
          gpuVramUsedBytes: 5_000_000_000,
          fps: 62,
          frameTimeMs: 16.1,
          fps1PercentLow: 54,
        },
        {
          timestampMs: 1_765_199_998_000,
          cpuUsagePercent: 22,
          cpuTemperatureC: 55,
          cpuPowerWatts: 41,
          ramUsagePercent: 40,
          ramUsedBytes: 14_000_000_000,
          commitUsagePercent: 45,
          gpuUsagePercent: 31,
          gpuTemperatureC: 50,
          gpuVramUsedBytes: 5_000_000_000,
          fps: null,
          frameTimeMs: null,
          fps1PercentLow: null,
        },
        {
          timestampMs: 1_765_199_999_000,
          cpuUsagePercent: 28,
          cpuTemperatureC: 57,
          cpuPowerWatts: 44,
          ramUsagePercent: 40,
          ramUsedBytes: 14_000_000_000,
          commitUsagePercent: 45,
          gpuUsagePercent: 35,
          gpuTemperatureC: 52,
          gpuVramUsedBytes: 5_000_000_000,
          fps: 118,
          frameTimeMs: 8.5,
          fps1PercentLow: 95,
        },
        {
          timestampMs: 1_765_200_000_000,
          cpuUsagePercent: 30,
          cpuTemperatureC: 58,
          cpuPowerWatts: 45,
          ramUsagePercent: 40,
          ramUsedBytes: 14_000_000_000,
          commitUsagePercent: 45,
          gpuUsagePercent: 36,
          gpuTemperatureC: 52,
          gpuVramUsedBytes: 5_000_000_000,
          fps: 120,
          frameTimeMs: 8.3,
          fps1PercentLow: 98,
        },
      ],
    });
    mockCommands.getMonitorSnapshot.mockResolvedValueOnce({
      status: "ok",
      data: gappedSnapshot,
    });

    render(
      <MonitorView
        status={runningStatus}
        config={baseMonitorConfig}
        onEnable={vi.fn()}
        onOpenMini={vi.fn()}
        onOpenSettings={vi.fn()}
      />,
    );

    await waitFor(() => {
      expect(screen.getByTestId("scope-end-labels")).toBeInTheDocument();
    });

    const lensGroup = screen.getByRole("group", {
      name: "Scope channel filter",
    });
    fireEvent.click(within(lensGroup).getByRole("button", { name: "FPS" }));

    const scopeCanvas = screen.getByRole("application", {
      name: /FPS telemetry scope/i,
    });
    const areaPath = scopeCanvas.querySelector('path[fill^="url(#"]');
    expect(areaPath).not.toBeNull();
    const d = areaPath!.getAttribute("d") ?? "";
    expect((d.match(/\bM\b/g) ?? []).length).toBe(2);
  });

  it("supports roving tabIndex in CoreMatrix, ChannelTable, and TelemetryScope lens filter plus keyboard-only aria-live announcements", async () => {
    render(
      <MonitorView
        status={runningStatus}
        config={baseMonitorConfig}
        onEnable={vi.fn()}
        onOpenMini={vi.fn()}
        onOpenSettings={vi.fn()}
      />,
    );

    const cpuTab = await screen.findByRole("tab", { name: /CPU/i });
    const memTab = screen.getByRole("tab", { name: /Memory/i });
    const gpuTab = screen.getByRole("tab", { name: /GPU/i });
    const fpsTab = screen.getByRole("tab", { name: /FPS/i });

    expect(cpuTab).toHaveAttribute("tabindex", "0");
    expect(memTab).toHaveAttribute("tabindex", "-1");
    expect(gpuTab).toHaveAttribute("tabindex", "-1");
    expect(fpsTab).toHaveAttribute("tabindex", "-1");

    act(() => {
      cpuTab.focus();
    });
    // Rows are stacked, so Down/Up is the natural pair; Right/Left works too.
    fireEvent.keyDown(cpuTab, { key: "ArrowDown" });
    expect(gpuTab).toHaveFocus();
    expect(gpuTab).toHaveAttribute("tabindex", "0");
    expect(cpuTab).toHaveAttribute("tabindex", "-1");
    fireEvent.keyDown(gpuTab, { key: "ArrowRight" });
    expect(memTab).toHaveFocus();
    fireEvent.keyDown(memTab, { key: "ArrowUp" });
    expect(gpuTab).toHaveFocus();

    fireEvent.keyDown(gpuTab, { key: "End" });
    expect(fpsTab).toHaveFocus();
    fireEvent.keyDown(fpsTab, { key: "Home" });
    expect(cpuTab).toHaveFocus();

    // CoreMatrix exposes a single Tab stop and handles Arrow/Home/End navigation.
    const coreButtons = screen.getAllByRole("button", { name: /^Core \d+:/i });
    expect(coreButtons.filter((b) => b.getAttribute("tabindex") === "0")).toHaveLength(1);
    act(() => {
      coreButtons[0]!.focus();
    });
    fireEvent.keyDown(coreButtons[0]!, { key: "ArrowRight" });
    expect(coreButtons[1]).toHaveFocus();
    expect(coreButtons[1]).toHaveAttribute("tabindex", "0");
    expect(coreButtons[0]).toHaveAttribute("tabindex", "-1");
    fireEvent.keyDown(coreButtons[1]!, { key: "End" });
    expect(coreButtons[coreButtons.length - 1]).toHaveFocus();
    fireEvent.keyDown(coreButtons[coreButtons.length - 1]!, { key: "Home" });
    expect(coreButtons[0]).toHaveFocus();

    // TelemetryScope lens filter exposes a single Tab stop and moves focus without forcing lens change.
    const lensGroup = screen.getByRole("group", {
      name: "Scope channel filter",
    });
    const allLens = within(lensGroup).getByRole("button", { name: "All" });
    const cpuLens = within(lensGroup).getByRole("button", { name: "CPU" });
    expect(allLens).toHaveAttribute("tabindex", "0");
    expect(cpuLens).toHaveAttribute("tabindex", "-1");
    act(() => {
      allLens.focus();
    });
    fireEvent.keyDown(allLens, { key: "ArrowRight" });
    expect(cpuLens).toHaveFocus();
    expect(allLens).toHaveAttribute("aria-pressed", "true");

    // Keyboard-scrub polite live region announces scrub/pause transitions without conflicting with role="status".
    const liveAnnouncement = screen.getByTestId("scope-live-announcement");
    expect(liveAnnouncement).toHaveAttribute("aria-live", "polite");
    expect(liveAnnouncement).not.toHaveAttribute("role", "status");
    expect(liveAnnouncement).toHaveTextContent("");

    const scopeCanvas = screen.getByRole("application", {
      name: /telemetry scope/i,
    });
    fireEvent.keyDown(scopeCanvas, { key: "ArrowLeft" });
    expect(liveAnnouncement).toHaveTextContent(/CPU 74%/i);
    expect(liveAnnouncement).toHaveTextContent(/71°C/i);

    fireEvent.keyDown(scopeCanvas, { key: "Escape" });
    expect(liveAnnouncement).toHaveTextContent("Returned to live telemetry.");

    fireEvent.keyDown(scopeCanvas, { key: " " });
    expect(liveAnnouncement).toHaveTextContent("Telemetry paused.");
  });
});
