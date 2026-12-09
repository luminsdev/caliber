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
  ModuleStatus,
  MonitorConfig,
  MonitorFpsEvent,
  MonitorSnapshot,
  MonitorTelemetryEvent,
} from "@/shared/ipc";

const mockCommands = vi.hoisted(() => ({
  getMonitorSnapshot: vi.fn(),
  updateMonitorConfig: vi.fn(),
  setFpsTracking: vi.fn(),
  resumeFpsTracking: vi.fn(),
  toggleWindow: vi.fn(),
}));

const mockEvents = vi.hoisted(() => ({
  monitorTelemetryEvent: { listen: vi.fn().mockResolvedValue(() => {}) },
  monitorFpsEvent: { listen: vi.fn().mockResolvedValue(() => {}) },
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
        coreTemperaturesC: [60, 61],
        powerWatts: 54.2,
      },
      ram: {
        totalBytes: 34_359_738_368,
        usedBytes: 15_032_385_536,
        availableBytes: 19_327_352_832,
        usagePercent: 43.8,
      },
      gpu: {
        name: "NVIDIA GeForce RTX 4080",
        source: "nvml",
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
    ...overrides,
  };
}

function makeAppConfig(monitor: MonitorConfig): AppConfig {
  return {
    schemaVersion: 5,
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
  };
}

describe("MonitorView", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mockEvents.monitorTelemetryEvent.listen.mockResolvedValue(() => {});
    mockEvents.monitorFpsEvent.listen.mockResolvedValue(() => {});
    mockCommands.getMonitorSnapshot.mockResolvedValue({
      status: "ok",
      data: makeSnapshot(),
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

    // 1. Disabled / Zero-Cost state
    const { rerender, container } = render(
      <MonitorView
        status={disabledStatus}
        config={baseMonitorConfig}
        onEnable={onEnable}
        onOpenMini={onOpenMini}
        onOpenSettings={onOpenSettings}
      />,
    );

    expect(
      screen.getByRole("heading", { level: 1, name: "Hardware & FPS Monitor" }),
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
      />,
    );

    const busyRegion = container.querySelector('[aria-busy="true"]');
    expect(busyRegion).not.toBeNull();
    expect(container.querySelectorAll(".caliber-skeleton").length).toBeGreaterThanOrEqual(
      3,
    );
    expect(container.querySelector(".animate-spin")).toBeNull();

    // 3. Ready state (CPU/RAM/GPU + sparklines + <meter> elements + footer)
    await act(async () => {
      resolveSnapshot({ status: "ok", data: makeSnapshot() });
      await Promise.resolve();
    });

    await waitFor(() => {
      expect(screen.getByText("38%")).toBeInTheDocument();
    });
    expect(screen.getByText("4.65 GHz")).toBeInTheDocument();
    expect(screen.getByText("14.0 GB")).toBeInTheDocument();
    expect(screen.getByText("52%")).toBeInTheDocument();
    expect(screen.getByText("1d 1h 1m")).toBeInTheDocument();
    expect(screen.getByText("127.0.0.1:9464/metrics")).toBeInTheDocument();

    const sparklines = screen.getAllByRole("img", { name: /usage history/i });
    expect(sparklines).toHaveLength(3);
    expect(container.querySelectorAll("meter").length).toBeGreaterThanOrEqual(3);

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
      expect(
        screen.getByText(/No supported GPU telemetry detected/i),
      ).toBeInTheDocument();
    });
    const gpuHeading = screen.getByRole("heading", { level: 2, name: "GPU" });
    const gpuPanel = gpuHeading.closest("section");
    expect(gpuPanel).not.toBeNull();
    // Ensure zero nested bordered cards inside the GPU surface
    expect(
      gpuPanel?.querySelectorAll(".rounded-xl.border, .rounded-lg.border"),
    ).toHaveLength(0);
    // Inline sensor notice renders when status.health.state === "running"
    const sensorNotice = screen.getByTestId("sensor-degraded-banner");
    expect(within(sensorNotice).getByText(/HWiNFO64/i)).toBeInTheDocument();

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
    expect(screen.getByText("unavailable")).toBeInTheDocument();
    expect(
      screen.getByText("Hardware telemetry snapshot failed"),
    ).toBeInTheDocument();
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

    // ModuleStateView already renders the single degraded banner;
    // MonitorView MUST suppress its inline degraded sensor banner.
    expect(
      container.querySelectorAll('[data-testid="sensor-degraded-banner"]'),
    ).toHaveLength(0);
    expect(screen.getAllByText("Degraded")).toHaveLength(2); // Header badge + ModuleStateView banner only
    // Live metrics still remain accessible below the module-level degraded banner
    expect(screen.getByText("38%")).toBeInTheDocument();
  });

  it("displays_acpi_approximate_badge_and_accessible_toggletip_without_win32_jargon", async () => {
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

    // Plain-English permission guidance names RTSS and Performance Log Users
    expect(screen.getByText(/Performance Log Users/i)).toBeInTheDocument();
    expect(screen.getByText(/RTSS/i)).toBeInTheDocument();

    // HwinfoOnly GPU with usagePercent == null must never display NaN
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
      expect(screen.getByText("38%")).toBeInTheDocument();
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
    expect(screen.getByText("38%")).toBeInTheDocument();
    expect(screen.queryByText("91%")).not.toBeInTheDocument();

    // Clicking Resume immediately re-hydrates via getMonitorSnapshot()
    fireEvent.click(resumeButton);
    await waitFor(() => {
      expect(mockCommands.getMonitorSnapshot).toHaveBeenCalledTimes(2);
      expect(screen.getByText("77%")).toBeInTheDocument();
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
      expect(screen.getByText("38%")).toBeInTheDocument();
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
      expect(
        screen.getByRole("heading", { level: 2, name: "FPS Tracking" }),
      ).toBeInTheDocument();
    });

    // Resume from IdlePaused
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
    expect(screen.getByText("118 FPS")).toBeInTheDocument();
    expect(screen.getByText("8.4 ms")).toBeInTheDocument();
    expect(screen.getByText("92 FPS")).toBeInTheDocument();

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
    fireEvent.click(fpsSwitch);
    await waitFor(() => {
      expect(mockCommands.setFpsTracking).toHaveBeenCalledWith(false);
    });
    expect(screen.getByText(/Off · Zero Cost/i)).toBeInTheDocument();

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

    // Live 1Hz tick arrives BEFORE initial getMonitorSnapshot() resolves.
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

    // Loading skeleton must remain visible (must NOT prematurely clear loading while snapshot is null).
    expect(container.querySelector('[aria-busy="true"]')).not.toBeNull();

    // Now initial getMonitorSnapshot() resolves with an older tick (38.4%, timestamp 1_765_200_000_000).
    await act(async () => {
      resolveInitialSnapshot({ status: "ok", data: makeSnapshot() });
      await Promise.resolve();
    });

    // View hydrates cleanly with full snapshot metadata AND preserves the newer live tick (64%).
    await waitFor(() => {
      expect(screen.getByText("64%")).toBeInTheDocument();
    });
    expect(screen.getByText("127.0.0.1:9464/metrics")).toBeInTheDocument();
    expect(screen.getByText("AMD Ryzen 7 7800X3D")).toBeInTheDocument();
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
      expect(screen.getByText("38%")).toBeInTheDocument();
    });

    // Pause -> Resume (triggers pending getMonitorSnapshot) -> Pause again before it resolves.
    fireEvent.click(screen.getByRole("button", { name: "Pause" }));
    fireEvent.click(screen.getByRole("button", { name: "Resume" }));
    expect(mockCommands.getMonitorSnapshot).toHaveBeenCalledTimes(2);

    fireEvent.click(screen.getByRole("button", { name: "Pause" }));
    expect(screen.getByRole("button", { name: "Resume" })).toBeInTheDocument();

    // Now the stale Resume hydration resolves with 88% CPU -> must be ignored while paused.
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

    expect(screen.getByText("38%")).toBeInTheDocument();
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
      expect(screen.getByText("38%")).toBeInTheDocument();
    });
    expect(screen.queryByText("127.0.0.1:9464/metrics")).not.toBeInTheDocument();

    // External config update (e.g., Command Palette "metrics on" or Settings) flips prometheusEnabled -> true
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

    // Re-rendering with the same matching config must not trigger redundant snapshot fetches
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

      fireEvent.click(screen.getByRole("button", { name: /Copy/i }));

      expect(screen.getByRole("status")).toHaveTextContent(
        "Unable to copy metrics URL",
      );
      expect(screen.getByRole("status")).not.toHaveTextContent(
        "Metrics URL copied",
      );
    } finally {
      if (originalClipboard) {
        Object.defineProperty(navigator, "clipboard", originalClipboard);
      } else {
        delete (navigator as unknown as Record<string, unknown>).clipboard;
      }
    }
  });
});
