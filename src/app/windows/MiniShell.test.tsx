import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type {
  AppBootstrap,
  BatteryTelemetry,
  ConfigUpdatedEvent,
  FpsSnapshot,
  MiniOverlayStateEvent,
  ModuleHealthEvent,
  MonitorFpsEvent,
  MonitorSnapshot,
  MonitorTelemetryEvent,
  MonitorTelemetryTick,
  PowerSnapshot,
  PowerStateEvent,
  PowerTelemetry,
  SessionStateEvent,
  SessionTransitionResult,
} from "@/shared/ipc";

const mockCommands = vi.hoisted(() => ({
  getAppBootstrap: vi.fn(),
  getMonitorSnapshot: vi.fn(),
  getPowerTelemetry: vi.fn(),
  hideWindow: vi.fn(),
  navigateMainView: vi.fn(),
  endSessionMode: vi.fn(),
  getMiniOverlayState: vi.fn(),
  setMiniClickThrough: vi.fn(),
}));

const mockEvents = vi.hoisted(() => ({
  configUpdatedEvent: { listen: vi.fn() },
  miniOverlayStateEvent: { listen: vi.fn() },
  moduleHealthEvent: { listen: vi.fn() },
  monitorTelemetryEvent: { listen: vi.fn() },
  monitorFpsEvent: { listen: vi.fn() },
  powerStateEvent: { listen: vi.fn() },
  sessionStateEvent: { listen: vi.fn() },
}));

vi.mock("@/shared/ipc", () => ({
  commands: mockCommands,
  events: mockEvents,
}));

import { MiniShell } from "./MiniShell";

function makeBootstrap(monitorEnabled: boolean): AppBootstrap {
  return {
    appVersion: "0.1.0",
    config: {
      schemaVersion: 7,
      theme: "dark",
      startMinimized: false,
      paletteShortcut: "Alt+Space",
      modules: {
        monitor: monitorEnabled,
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
    configNotice: null,
    modules: [
      {
        id: "monitor",
        name: "Monitor",
        enabled: monitorEnabled,
        health: monitorEnabled ? { state: "running" } : { state: "disabled" },
      },
      {
        id: "power",
        name: "Power",
        enabled: true,
        health: { state: "running" },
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
}

function makeTick(overrides?: Partial<MonitorTelemetryTick>): MonitorTelemetryTick {
  return {
    cpu: {
      name: "AMD Ryzen 7 7800X3D",
      usagePercent: 24.4,
      frequencyMhz: 4500,
      physicalCores: 8,
      logicalCores: 16,
      perCoreUsage: [20, 28],
      temperatureC: 62.2,
      temperatureSource: "hwinfo",
      coreTemperaturesC: [],
      powerWatts: 48.0,
    },
    ram: {
      totalBytes: 34_359_738_368,
      usedBytes: 15_032_385_536,
      availableBytes: 19_327_352_832,
      usagePercent: 44.1,
      commit: null,
    },
    gpu: {
      name: "NVIDIA GeForce RTX 4080",
      source: "nvml",
      asleep: false,
      usagePercent: 18.2,
      memoryTotalBytes: 17_179_869_184,
      memoryUsedBytes: 4_294_967_296,
      temperatureC: 54.0,
      hotspotTemperatureC: 61.0,
      fanSpeedPercent: 35,
      powerWatts: 75.0,
      coreClockMhz: 2100,
      memoryClockMhz: 11200,
    },
    sensorStatus: {
      state: "running",
      provider: "hwinfo",
      detail: "HWiNFO64 sensors active",
    },
    uptimeSeconds: 3660,
    timestampMs: 1_765_200_000_000,
    ...overrides,
  };
}

function makeSnapshot(
  tick: MonitorTelemetryTick = makeTick(),
  fps?: FpsSnapshot,
): MonitorSnapshot {
  return {
    tick,
    history: [],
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
      uptimeSeconds: 3660,
    },
    fps: fps ?? {
      enabled: false,
      status: { state: "disabled" },
      provider: "none",
      presentmonAvailable: true,
      sample: null,
    },
    prometheus: { state: "disabled" },
    config: makeBootstrap(true).config.monitor,
    incidents: [],
  };
}

function makeBattery(overrides?: Partial<BatteryTelemetry>): BatteryTelemetry {
  return {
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
    ...overrides,
  };
}

function makePowerTelemetry(
  batteryOverrides?: Partial<BatteryTelemetry>,
): PowerTelemetry {
  return {
    battery: makeBattery(batteryOverrides),
    sleepLock: {
      available: true,
      systemLock: "clear",
      displayLock: "clear",
      awayModeExternal: false,
      hasExternalLock: false,
      unavailableReason: null,
    },
  };
}

function makePowerSnapshot(
  batteryOverrides?: Partial<BatteryTelemetry>,
): PowerSnapshot {
  const telemetry = makePowerTelemetry(batteryOverrides);
  return {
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
      config: {
        enabled: false,
        idleMinutes: 15,
        maxCpuPercent: 10,
        maxNetKbps: 50,
        action: "display_off",
      },
      phase: { state: "disabled" },
      lastIdleSeconds: null,
      lastCpuPercent: null,
      lastNetKbps: null,
    },
    battery: telemetry.battery,
    sleepLock: telemetry.sleepLock,
  };
}

describe("MiniShell", () => {
  let emitConfig:
    | ((event: { payload: ConfigUpdatedEvent }) => void)
    | undefined;
  let emitHealth:
    | ((event: { payload: ModuleHealthEvent }) => void)
    | undefined;
  let emitTelemetry:
    | ((event: { payload: MonitorTelemetryEvent }) => void)
    | undefined;
  let emitFps: ((event: { payload: MonitorFpsEvent }) => void) | undefined;
  let emitPowerState:
    | ((event: { payload: PowerStateEvent }) => void)
    | undefined;
  let emitOverlayState:
    | ((event: { payload: MiniOverlayStateEvent }) => void)
    | undefined;
  let emitSessionState:
    | ((event: { payload: SessionStateEvent }) => void)
    | undefined;

  beforeEach(() => {
    vi.clearAllMocks();
    emitConfig = undefined;
    emitHealth = undefined;
    emitTelemetry = undefined;
    emitFps = undefined;
    emitPowerState = undefined;
    emitSessionState = undefined;
    emitOverlayState = undefined;

    mockEvents.configUpdatedEvent.listen.mockImplementation((cb) => {
      emitConfig = cb;
      return Promise.resolve(() => {});
    });
    mockEvents.moduleHealthEvent.listen.mockImplementation((cb) => {
      emitHealth = cb;
      return Promise.resolve(() => {});
    });
    mockEvents.monitorTelemetryEvent.listen.mockImplementation((cb) => {
      emitTelemetry = cb;
      return Promise.resolve(() => {});
    });
    mockEvents.monitorFpsEvent.listen.mockImplementation((cb) => {
      emitFps = cb;
      return Promise.resolve(() => {});
    });
    mockEvents.powerStateEvent.listen.mockImplementation((cb) => {
      emitPowerState = cb;
      return Promise.resolve(() => {});
    });
    mockEvents.miniOverlayStateEvent.listen.mockImplementation((cb) => {
      emitOverlayState = cb;
      return Promise.resolve(() => {});
    });
    mockEvents.sessionStateEvent.listen.mockImplementation((cb) => {
      emitSessionState = cb;
      return Promise.resolve(() => {});
    });

    mockCommands.getAppBootstrap.mockResolvedValue({
      status: "ok",
      data: makeBootstrap(true),
    });
    mockCommands.getMonitorSnapshot.mockResolvedValue({
      status: "ok",
      data: makeSnapshot(),
    });
    mockCommands.getPowerTelemetry.mockResolvedValue({
      status: "ok",
      data: makePowerTelemetry(),
    });
    mockCommands.hideWindow.mockResolvedValue({ status: "ok", data: null });
    mockCommands.getMiniOverlayState.mockResolvedValue({
      status: "ok",
      data: { clickThrough: false, shortcut: "Ctrl+Alt+M" },
    });
    mockCommands.setMiniClickThrough.mockResolvedValue({
      status: "ok",
      data: { clickThrough: true, shortcut: "Ctrl+Alt+M" },
    });
    mockCommands.navigateMainView.mockResolvedValue({
      status: "ok",
      data: null,
    });
    mockCommands.endSessionMode.mockResolvedValue({
      status: "ok",
      data: {
        session: makeBootstrap(true).session,
        summary: "Session ended",
        warnings: [],
        restoredCount: 0,
        preservedOverrideCount: 0,
        skippedCount: 0,
      },
    });
  });

  it("hydrates_and_updates_live_cpu_gpu_ram_fps_metrics", async () => {
    render(<MiniShell />);

    await waitFor(() => {
      expect(mockCommands.getMonitorSnapshot).toHaveBeenCalledTimes(1);
      expect(screen.getByText("24%")).toBeInTheDocument();
    });

    // Placeholder badge from M1 must be completely removed.
    expect(screen.queryByText(/M3 Telemetry/i)).not.toBeInTheDocument();

    expect(screen.getByText("62°C")).toBeInTheDocument();
    expect(screen.getByText("18%")).toBeInTheDocument();
    expect(screen.getByText("54°C")).toBeInTheDocument();
    expect(screen.getByText("44%")).toBeInTheDocument();
    expect(screen.getByText("Off")).toBeInTheDocument();

    // CPU and GPU power sit beside their own load; RAM shows used/total next to its share.
    expect(screen.getByTestId("mini-slot-cpu")).toHaveTextContent("48W");
    expect(screen.getByTestId("mini-slot-gpu")).toHaveTextContent("75W");
    expect(screen.getByTestId("mini-slot-ram")).toHaveTextContent("14.0/32.0 GB");

    const liveMetricsRegion = screen.getByTestId("mini-metrics");
    expect(liveMetricsRegion).toHaveAttribute("aria-live", "off");
    expect(liveMetricsRegion).toHaveClass("tabular-nums");

    // Live telemetry tick updates CPU, RAM, and GPU (including null GPU fallback to em-dash).
    act(() => {
      emitTelemetry?.({
        payload: {
          tick: makeTick({
            cpu: {
              ...makeTick().cpu,
              usagePercent: 67.6,
              temperatureC: 71.4,
            },
            ram: {
              ...makeTick().ram,
              usagePercent: 58.2,
            },
            gpu: null,
            timestampMs: 1_765_200_001_000,
          }),
        },
      });
    });

    expect(screen.getByText("68%")).toBeInTheDocument();
    expect(screen.getByText("71°C")).toBeInTheDocument();
    expect(screen.getByText("58%")).toBeInTheDocument();
    expect(screen.getByTestId("mini-slot-gpu")).toHaveTextContent("—");

    // Live FPS event: waiting -> Idle, then running with sample -> live FPS number.
    act(() => {
      emitFps?.({
        payload: {
          fps: {
            enabled: true,
            status: { state: "waiting_for_game" },
            provider: "presentmon",
            presentmonAvailable: true,
            sample: null,
          },
        },
      });
    });
    expect(screen.getByTestId("mini-slot-fps")).toHaveTextContent("Idle");

    act(() => {
      emitFps?.({
        payload: {
          fps: {
            enabled: true,
            status: { state: "running" },
            provider: "presentmon",
            presentmonAvailable: true,
            sample: {
              processName: "game.exe",
              processId: 4200,
              fps: 118.4,
              frameTimeMs: 8.4,
              fps1PercentLow: 94.0,
              fps01PercentLow: 82.0,
              timestampMs: 1_765_200_002_000,
            },
          },
        },
      });
    });
    expect(screen.getByTestId("mini-slot-fps")).toHaveTextContent("118");

    // Hide button keeps min-h-6 min-w-6 and calls hideWindow("mini").
    const hideBtn = screen.getByRole("button", { name: "Hide Mini Mode" });
    expect(hideBtn).toHaveClass("min-h-6", "min-w-6");
    fireEvent.click(hideBtn);
    expect(mockCommands.hideWindow).toHaveBeenCalledWith("mini");
  });

  it("omits_power_and_memory_amounts_that_no_sensor_reports", async () => {
    const tick = makeTick();
    mockCommands.getMonitorSnapshot.mockResolvedValueOnce({
      status: "ok",
      data: makeSnapshot(
        makeTick({
          cpu: { ...tick.cpu, powerWatts: null },
          gpu: tick.gpu ? { ...tick.gpu, powerWatts: null } : null,
          ram: { ...tick.ram, usedBytes: null },
        }),
      ),
    });

    render(<MiniShell />);

    await waitFor(() => {
      expect(screen.getByText("24%")).toBeInTheDocument();
    });
    expect(screen.getByTestId("mini-slot-cpu")).not.toHaveTextContent("W");
    expect(screen.getByTestId("mini-slot-gpu")).not.toHaveTextContent("W");
    expect(screen.getByTestId("mini-slot-ram")).toHaveTextContent("44%");
    expect(screen.getByTestId("mini-slot-ram")).not.toHaveTextContent("GB");
  });

  it("keeps GPU temperature and power when the driver reports no load", async () => {
    const tick = makeTick();
    mockCommands.getMonitorSnapshot.mockResolvedValueOnce({
      status: "ok",
      data: makeSnapshot(
        makeTick({
          gpu: tick.gpu
            ? { ...tick.gpu, usagePercent: null, temperatureC: 45, powerWatts: 7.2 }
            : null,
        }),
      ),
    });

    render(<MiniShell />);

    await waitFor(() => {
      expect(screen.getByTestId("mini-slot-gpu")).toHaveTextContent("—45°C7W");
    });
    expect(screen.getByTestId("mini-slot-gpu")).toHaveAttribute(
      "title",
      "The driver is not reporting the GPU load. Click to open Monitor",
    );
  });

  it("says that the GPU is asleep instead of showing a missing reading", async () => {
    const tick = makeTick();
    mockCommands.getMonitorSnapshot.mockResolvedValueOnce({
      status: "ok",
      data: makeSnapshot(
        makeTick({
          gpu: tick.gpu
            ? {
                ...tick.gpu,
                asleep: true,
                usagePercent: 0,
                temperatureC: null,
                powerWatts: null,
              }
            : null,
        }),
      ),
    });

    render(<MiniShell />);

    await waitFor(() => {
      expect(screen.getByTestId("mini-slot-gpu").textContent).toBe("GPUAsleep");
    });
    expect(screen.getByTestId("mini-slot-gpu")).toHaveAttribute(
      "title",
      expect.stringContaining("Windows powered the GPU down"),
    );
  });

  it("replaces its buttons with the way back while clicks pass through", async () => {
    render(<MiniShell />);

    const button = await screen.findByRole("button", {
      name: "Let clicks pass through Mini Mode",
    });
    await waitFor(() => {
      expect(button).toHaveAttribute(
        "title",
        expect.stringContaining("Ctrl+Alt+M"),
      );
    });
    fireEvent.click(button);
    expect(mockCommands.setMiniClickThrough).toHaveBeenCalledWith(true);

    act(() => {
      emitOverlayState?.({
        payload: { state: { clickThrough: true, shortcut: "Ctrl+Alt+M" } },
      });
    });
    expect(screen.getByTestId("mini-click-through-hint")).toHaveTextContent(
      "Ctrl+Alt+M",
    );
    expect(
      screen.queryByRole("button", { name: "Hide Mini Mode" }),
    ).not.toBeInTheDocument();
    expect(screen.getByTestId("mini-slot-cpu")).toBeInTheDocument();

    act(() => {
      emitOverlayState?.({
        payload: { state: { clickThrough: false, shortcut: "Ctrl+Alt+M" } },
      });
    });
    expect(
      screen.getByRole("button", { name: "Hide Mini Mode" }),
    ).toBeInTheDocument();
  });

  it("points to the tray menu when another app owns the shortcut", async () => {
    mockCommands.getMiniOverlayState.mockResolvedValueOnce({
      status: "ok",
      data: { clickThrough: true, shortcut: null },
    });

    render(<MiniShell />);

    expect(
      await screen.findByTestId("mini-click-through-hint"),
    ).toHaveTextContent("Tray menu");
  });

  it("reports a failure to let clicks pass through", async () => {
    mockCommands.setMiniClickThrough.mockResolvedValueOnce({
      status: "error",
      error: {
        code: "unavailable",
        category: "unavailable",
        message: "Mini Mode is not open",
        detail: null,
        recoverable: true,
      },
    });

    render(<MiniShell />);
    fireEvent.click(
      await screen.findByRole("button", {
        name: "Let clicks pass through Mini Mode",
      }),
    );

    expect(await screen.findByTestId("mini-error-banner")).toHaveTextContent(
      "Mini Mode is not open",
    );
    expect(
      screen.getByRole("button", { name: "Hide Mini Mode" }),
    ).toBeInTheDocument();
  });

  it("shows_disabled_status_when_monitor_module_is_disabled", async () => {
    mockCommands.getAppBootstrap.mockResolvedValueOnce({
      status: "ok",
      data: makeBootstrap(false),
    });

    render(<MiniShell />);

    await waitFor(() => {
      expect(mockCommands.getAppBootstrap).toHaveBeenCalledTimes(1);
      expect(screen.getByText("Monitor status: Disabled")).toBeInTheDocument();
    });

    expect(mockCommands.getMonitorSnapshot).not.toHaveBeenCalled();
    expect(screen.getByTestId("mini-slot-cpu")).toHaveTextContent("—");
    expect(screen.getByTestId("mini-slot-gpu")).toHaveTextContent("—");
    expect(screen.getByTestId("mini-slot-ram")).toHaveTextContent("—");
    expect(screen.getByTestId("mini-slot-fps")).toHaveTextContent("—");

    // Re-enabling Monitor via moduleHealthEvent / configUpdatedEvent re-hydrates snapshot.
    act(() => {
      emitConfig?.({
        payload: { config: makeBootstrap(true).config },
      });
      emitHealth?.({
        payload: { module: "monitor", health: { state: "running" } },
      });
    });

    await waitFor(() => {
      expect(mockCommands.getMonitorSnapshot).toHaveBeenCalled();
      expect(screen.getByText("24%")).toBeInTheDocument();
    });
    expect(screen.getByText("Monitor status: Running")).toBeInTheDocument();
  });

  it("preserves newer live tick without dropping snapshot hydration when live tick races snapshot resolution", async () => {
    type SnapshotRes = { status: "ok"; data: MonitorSnapshot };
    let resolveSnapshot!: (res: SnapshotRes) => void;
    mockCommands.getMonitorSnapshot.mockImplementationOnce(
      () =>
        new Promise<SnapshotRes>((resolve) => {
          resolveSnapshot = resolve;
        }),
    );

    render(<MiniShell />);

    await waitFor(() => {
      expect(mockCommands.getMonitorSnapshot).toHaveBeenCalledTimes(1);
      expect(emitTelemetry).toBeDefined();
    });

    // Live tick arrives BEFORE getMonitorSnapshot resolves.
    act(() => {
      emitTelemetry?.({
        payload: {
          tick: makeTick({
            cpu: { ...makeTick().cpu, usagePercent: 77.0, temperatureC: 69.0 },
            timestampMs: 1_765_200_005_000,
          }),
        },
      });
    });

    expect(screen.getByText("77%")).toBeInTheDocument();

    // Older snapshot resolves with FPS info and older CPU 24% -> must keep 77% live CPU AND hydrate FPS ("Off") from snapshot.
    await act(async () => {
      resolveSnapshot({
        status: "ok",
        data: makeSnapshot(makeTick({ timestampMs: 1_765_200_000_000 }), {
          enabled: false,
          status: { state: "disabled" },
          provider: "none",
          presentmonAvailable: true,
          sample: null,
        }),
      });
      await Promise.resolve();
    });

    expect(screen.getByText("77%")).toBeInTheDocument();
    expect(screen.getByTestId("mini-slot-fps")).toHaveTextContent("Off");
  });

  it("does_not_mask_initial_degraded_health_when_config_event_races_bootstrap", async () => {
    const meta = document.createElement("meta");
    meta.name = "color-scheme";
    meta.content = "dark";
    document.head.appendChild(meta);

    try {
      type BootRes = { status: "ok"; data: AppBootstrap };
      let resolveBoot!: (res: BootRes) => void;
      mockCommands.getAppBootstrap.mockImplementationOnce(
        () =>
          new Promise<BootRes>((resolve) => {
            resolveBoot = resolve;
          }),
      );

      render(<MiniShell />);

      await waitFor(() => {
        expect(emitConfig).toBeDefined();
      });

      // An unrelated configUpdatedEvent (e.g., theme change) arrives BEFORE getAppBootstrap() resolves.
      act(() => {
        emitConfig?.({
          payload: {
            config: {
              ...makeBootstrap(true).config,
              theme: "light",
            },
          },
        });
      });

      // Bootstrap resolves with Monitor in initial "degraded" health.
      const degradedBootstrap: AppBootstrap = {
        ...makeBootstrap(true),
        modules: [
          {
            id: "monitor",
            name: "Monitor",
            enabled: true,
            health: {
              state: "degraded",
              reason: "Optional hardware sensors unavailable",
            },
          },
        ],
      };

      await act(async () => {
        resolveBoot({ status: "ok", data: degradedBootstrap });
        await Promise.resolve();
      });

      // Initial degraded health from bootstrap must NOT be masked as "Running".
      await waitFor(() => {
        expect(screen.getByText("Monitor status: Degraded")).toBeInTheDocument();
      });
      expect(meta).toHaveAttribute("content", "light");
    } finally {
      meta.remove();
    }
  });

  it("shows compact BAT -11.4W slot on DC battery with tooltip and hides it when switching to AC", async () => {
    mockCommands.getPowerTelemetry.mockResolvedValue({
      status: "ok",
      data: makePowerTelemetry({
        availability: "ready",
        powerSource: "battery",
        chargeState: "discharging",
        chargePercent: 78,
        powerMw: -11_400,
        estimatedRuntimeSeconds: 15_120,
        batteryCount: 1,
      }),
    });

    render(<MiniShell />);

    const batSlot = await screen.findByTestId("mini-slot-battery");
    expect(batSlot).toHaveTextContent("BAT");
    expect(batSlot).toHaveTextContent("-11.4W");
    expect(batSlot).toHaveAttribute("title", expect.stringContaining("78%"));
    expect(batSlot).toHaveAttribute("title", expect.stringContaining("-11.4 W"));
    expect(batSlot).toHaveAttribute("title", expect.stringContaining("4h 12m"));

    // Plugging in AC via powerStateEvent immediately hides the DC-only BAT slot.
    act(() => {
      emitPowerState?.({
        payload: {
          snapshot: makePowerSnapshot({
            availability: "ready",
            powerSource: "ac",
            chargeState: "charging",
            chargePercent: 79,
            powerMw: 42_000,
            batteryCount: 1,
          }),
        },
      });
    });

    expect(screen.queryByTestId("mini-slot-battery")).not.toBeInTheDocument();
  });

  it("falls back to battery percentage in MiniShell when DC powerMw is null", async () => {
    mockCommands.getPowerTelemetry.mockResolvedValue({
      status: "ok",
      data: makePowerTelemetry({
        availability: "degraded",
        powerSource: "battery",
        chargeState: "discharging",
        chargePercent: 64,
        powerMw: null,
        batteryCount: 1,
      }),
    });

    render(<MiniShell />);

    const batSlot = await screen.findByTestId("mini-slot-battery");
    expect(batSlot).toHaveTextContent("BAT");
    expect(batSlot).toHaveTextContent("64%");
  });

  it("hides BAT slot and stops polling on desktops without a battery", async () => {
    vi.useFakeTimers();
    const originalDescriptor = Object.getOwnPropertyDescriptor(
      Document.prototype,
      "visibilityState",
    );
    let visibility: DocumentVisibilityState = "visible";
    Object.defineProperty(document, "visibilityState", {
      configurable: true,
      get: () => visibility,
    });

    try {
      mockCommands.getPowerTelemetry.mockResolvedValue({
        status: "ok",
        data: makePowerTelemetry({ availability: "not_present" }),
      });

      const { unmount } = render(<MiniShell />);

      await act(async () => {
        await Promise.resolve();
        await Promise.resolve();
      });

      expect(mockCommands.getPowerTelemetry).toHaveBeenCalledTimes(1);
      expect(screen.queryByTestId("mini-slot-battery")).not.toBeInTheDocument();

      // Advance 15 seconds on a desktop host -> must NOT keep polling.
      await act(async () => {
        await vi.advanceTimersByTimeAsync(15_000);
      });
      expect(mockCommands.getPowerTelemetry).toHaveBeenCalledTimes(1);

      // Hide and restore visibility -> re-checks once.
      visibility = "hidden";
      await act(async () => {
        document.dispatchEvent(new Event("visibilitychange"));
      });
      visibility = "visible";
      await act(async () => {
        document.dispatchEvent(new Event("visibilitychange"));
        await Promise.resolve();
      });
      expect(mockCommands.getPowerTelemetry).toHaveBeenCalledTimes(2);

      unmount();
    } finally {
      if (originalDescriptor) {
        Object.defineProperty(document, "visibilityState", originalDescriptor);
      } else {
        delete (document as unknown as Record<string, unknown>).visibilityState;
      }
      vi.useRealTimers();
    }
  });

  it("hides BAT slot and stops polling when power module is disabled via configUpdatedEvent", async () => {
    vi.useFakeTimers();
    try {
      mockCommands.getPowerTelemetry.mockResolvedValue({
        status: "ok",
        data: makePowerTelemetry({
          availability: "ready",
          powerSource: "battery",
          chargeState: "discharging",
          chargePercent: 52,
          powerMw: -9_800,
          batteryCount: 1,
        }),
      });

      const { unmount } = render(<MiniShell />);

      await act(async () => {
        await Promise.resolve();
        await Promise.resolve();
      });

      expect(screen.getByTestId("mini-slot-battery")).toHaveTextContent("-9.8W");
      expect(screen.getByTestId("mini-slot-cpu")).toHaveTextContent("24%");
      const callsBeforeDisable = mockCommands.getPowerTelemetry.mock.calls.length;

      // Disable Power module only; Monitor remains enabled.
      act(() => {
        emitConfig?.({
          payload: {
            config: {
              ...makeBootstrap(true).config,
              modules: {
                ...makeBootstrap(true).config.modules,
                power: false,
              },
            },
          },
        });
      });

      expect(screen.queryByTestId("mini-slot-battery")).not.toBeInTheDocument();
      expect(screen.getByTestId("mini-slot-cpu")).toHaveTextContent("24%");

      await act(async () => {
        await vi.advanceTimersByTimeAsync(12_000);
      });
      expect(mockCommands.getPowerTelemetry).toHaveBeenCalledTimes(
        callsBeforeDisable,
      );

      unmount();
    } finally {
      vi.useRealTimers();
    }
  });

  it("does not poll or keep an idle interval running when mounted while document is hidden", async () => {
    vi.useFakeTimers();
    const originalDescriptor = Object.getOwnPropertyDescriptor(
      Document.prototype,
      "visibilityState",
    );
    let visibility: DocumentVisibilityState = "hidden";
    Object.defineProperty(document, "visibilityState", {
      configurable: true,
      get: () => visibility,
    });
    const setIntervalSpy = vi.spyOn(window, "setInterval");

    try {
      mockCommands.getPowerTelemetry.mockResolvedValue({
        status: "ok",
        data: makePowerTelemetry({
          availability: "ready",
          powerSource: "battery",
          chargeState: "discharging",
          chargePercent: 72,
          powerMw: -10_500,
          batteryCount: 1,
        }),
      });

      const { unmount } = render(<MiniShell />);
      await act(async () => {
        await Promise.resolve();
        await Promise.resolve();
      });

      expect(mockCommands.getPowerTelemetry).not.toHaveBeenCalled();
      expect(setIntervalSpy).not.toHaveBeenCalled();

      // Becoming visible starts polling and fetches once immediately.
      visibility = "visible";
      await act(async () => {
        document.dispatchEvent(new Event("visibilitychange"));
        await Promise.resolve();
      });
      expect(mockCommands.getPowerTelemetry).toHaveBeenCalledTimes(1);
      expect(setIntervalSpy).toHaveBeenCalledTimes(1);

      unmount();
    } finally {
      setIntervalSpy.mockRestore();
      if (originalDescriptor) {
        Object.defineProperty(document, "visibilityState", originalDescriptor);
      } else {
        delete (document as unknown as Record<string, unknown>).visibilityState;
      }
      vi.useRealTimers();
    }
  });

  it("ignores stale in-flight getPowerTelemetry that resolves after a newer powerStateEvent", async () => {
    type TelemetryRes = { status: "ok"; data: PowerTelemetry };
    let resolveStale!: (res: TelemetryRes) => void;
    mockCommands.getPowerTelemetry.mockImplementationOnce(
      () =>
        new Promise<TelemetryRes>((resolve) => {
          resolveStale = resolve;
        }),
    );

    render(<MiniShell />);

    await waitFor(() => {
      expect(mockCommands.getPowerTelemetry).toHaveBeenCalledTimes(1);
      expect(emitPowerState).toBeDefined();
    });

    // Newer powerStateEvent reports AC plugged in while initial getPowerTelemetry is still in flight.
    act(() => {
      emitPowerState?.({
        payload: {
          snapshot: makePowerSnapshot({
            availability: "ready",
            powerSource: "ac",
            chargeState: "charging",
            chargePercent: 81,
            powerMw: 45_000,
            batteryCount: 1,
          }),
        },
      });
    });
    expect(screen.queryByTestId("mini-slot-battery")).not.toBeInTheDocument();

    // Older getPowerTelemetry resolves with stale DC battery -> must be discarded!
    await act(async () => {
      resolveStale({
        status: "ok",
        data: makePowerTelemetry({
          availability: "ready",
          powerSource: "battery",
          chargeState: "discharging",
          chargePercent: 79,
          powerMw: -12_000,
          batteryCount: 1,
        }),
      });
      await Promise.resolve();
    });

    expect(screen.queryByTestId("mini-slot-battery")).not.toBeInTheDocument();
  });

  it("navigates_main_window_on_metric_single_click_and_shows_drag_affordance", async () => {
    mockCommands.getPowerTelemetry.mockResolvedValue({
      status: "ok",
      data: makePowerTelemetry({
        availability: "ready",
        powerSource: "battery",
        chargeState: "discharging",
        chargePercent: 52,
        powerMw: -9_800,
        batteryCount: 1,
      }),
    });

    render(<MiniShell />);

    const cpuSlot = await screen.findByTestId("mini-slot-cpu");
    const gpuSlot = screen.getByTestId("mini-slot-gpu");
    const ramSlot = screen.getByTestId("mini-slot-ram");
    const fpsSlot = screen.getByTestId("mini-slot-fps");
    const batSlot = await screen.findByTestId("mini-slot-battery");

    expect(cpuSlot).toHaveAttribute(
      "title",
      expect.stringContaining("Click to inspect top CPU"),
    );

    const dragGrip = screen.getByTitle(/Drag to move/i);
    expect(dragGrip).toHaveAttribute("data-tauri-drag-region");

    for (const slot of [cpuSlot, gpuSlot, ramSlot, fpsSlot, batSlot]) {
      expect(slot.tagName).toBe("BUTTON");
      expect(slot).toHaveAttribute("type", "button");
      expect(slot).toHaveClass("caliber-no-drag");
    }

    // Single-click navigates directly to the matching main diagnostic view.
    fireEvent.click(cpuSlot);
    expect(mockCommands.navigateMainView).toHaveBeenLastCalledWith(
      "processes",
      "top:cpu",
    );

    fireEvent.click(ramSlot);
    expect(mockCommands.navigateMainView).toHaveBeenLastCalledWith(
      "processes",
      "top:memory",
    );

    fireEvent.click(gpuSlot);
    expect(mockCommands.navigateMainView).toHaveBeenLastCalledWith(
      "monitor",
      null,
    );

    fireEvent.click(fpsSlot);
    expect(mockCommands.navigateMainView).toHaveBeenLastCalledWith(
      "monitor",
      null,
    );

    fireEvent.click(batSlot);
    expect(mockCommands.navigateMainView).toHaveBeenLastCalledWith(
      "power",
      null,
    );
    expect(mockCommands.navigateMainView).toHaveBeenCalledTimes(5);
  });

  it("displays_active_session_mode_hairline_and_ends_session_with_duplicate_click_guard", async () => {
    render(<MiniShell />);

    const mainEl = await screen.findByRole("main");
    await waitFor(() => {
      expect(mockCommands.getAppBootstrap).toHaveBeenCalledTimes(1);
    });
    expect(mainEl).not.toHaveAttribute("data-session-mode");
    expect(screen.getByText("Mini")).toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: /End .* Mode/i }),
    ).not.toBeInTheDocument();

    act(() => {
      emitSessionState?.({
        payload: {
          session: {
            status: "active",
            mode: "focus",
            startedAt: "2026-12-15T12:00:00Z",
            knobs: [],
            notice: null,
          },
        },
      });
    });

    expect(mainEl).toHaveAttribute("data-session-mode", "focus");
    expect(screen.getByText("Focus")).toBeInTheDocument();
    expect(screen.getByText("Monitor status: Running")).toBeInTheDocument();

    const endBtn = screen.getByRole("button", { name: "End Focus Mode" });
    let resolveEnd!: (res: {
      status: "ok";
      data: SessionTransitionResult;
    }) => void;
    mockCommands.endSessionMode.mockImplementationOnce(
      () =>
        new Promise<{ status: "ok"; data: SessionTransitionResult }>(
          (resolve) => {
            resolveEnd = resolve;
          },
        ),
    );

    // Rapid duplicate clicks while in flight must only invoke endSessionMode once.
    fireEvent.click(endBtn);
    fireEvent.click(endBtn);
    expect(mockCommands.endSessionMode).toHaveBeenCalledTimes(1);

    await act(async () => {
      resolveEnd({
        status: "ok",
        data: {
          session: {
            status: "idle",
            mode: null,
            startedAt: null,
            knobs: [],
            notice: null,
          },
          summary: "Ended Focus Mode",
          warnings: [],
          restoredCount: 1,
          preservedOverrideCount: 0,
          skippedCount: 0,
        },
      });
      await Promise.resolve();
    });

    expect(mainEl).not.toHaveAttribute("data-session-mode");
    expect(screen.getByText("Mini")).toBeInTheDocument();
  });

  it("displays_recovered_session_and_restores_baseline", async () => {
    const recoveredBootstrap = makeBootstrap(true);
    recoveredBootstrap.session = {
      status: "recovered",
      mode: "game",
      startedAt: "2026-12-15T11:30:00Z",
      knobs: [],
      notice: null,
    };
    mockCommands.getAppBootstrap.mockResolvedValueOnce({
      status: "ok",
      data: recoveredBootstrap,
    });

    render(<MiniShell />);

    const mainEl = await screen.findByRole("main");
    await waitFor(() => {
      expect(mainEl).toHaveAttribute("data-session-mode", "recovered");
    });
    expect(screen.getByText("Recovered")).toBeInTheDocument();

    const restoreBtn = screen.getByRole("button", {
      name: "Restore pre-session baseline",
    });
    fireEvent.click(restoreBtn);

    await waitFor(() => {
      expect(mockCommands.endSessionMode).toHaveBeenCalledTimes(1);
    });
  });

  it("preserves_live_session_event_arriving_before_bootstrap_resolves", async () => {
    let resolveBootstrap!: (res: { status: "ok"; data: AppBootstrap }) => void;
    mockCommands.getAppBootstrap.mockImplementationOnce(
      () =>
        new Promise<{ status: "ok"; data: AppBootstrap }>((resolve) => {
          resolveBootstrap = resolve;
        }),
    );

    render(<MiniShell />);

    await waitFor(() => {
      expect(emitSessionState).toBeDefined();
    });

    act(() => {
      emitSessionState?.({
        payload: {
          session: {
            status: "active",
            mode: "battery",
            startedAt: "2026-12-15T12:05:00Z",
            knobs: [],
            notice: null,
          },
        },
      });
    });

    const mainEl = screen.getByRole("main");
    expect(mainEl).toHaveAttribute("data-session-mode", "battery");
    expect(screen.getByText("Battery")).toBeInTheDocument();

    // Stale bootstrap resolving with idle must not overwrite the live session state.
    await act(async () => {
      resolveBootstrap({
        status: "ok",
        data: makeBootstrap(true),
      });
      await Promise.resolve();
    });

    expect(mainEl).toHaveAttribute("data-session-mode", "battery");
    expect(screen.getByText("Battery")).toBeInTheDocument();
  });

  it("surfaces inline errors when Mini Mode actions fail and allows dismissal", async () => {
    mockCommands.navigateMainView.mockResolvedValueOnce({
      status: "error",
      error: {
        code: "unavailable",
        category: "unavailable",
        message: "Main window is unavailable",
        detail: null,
        recoverable: true,
      },
    });

    render(<MiniShell />);
    const cpuSlot = await screen.findByTestId("mini-slot-cpu");
    fireEvent.click(cpuSlot);

    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent(
      "Main window is unavailable (unavailable)",
    );

    fireEvent.click(
      screen.getByRole("button", { name: "Dismiss Mini Mode error" }),
    );
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  });

  it("surfaces inline errors when navigate or hide IPC promises reject", async () => {
    mockCommands.navigateMainView.mockRejectedValueOnce(
      new Error("IPC bridge disconnected"),
    );
    mockCommands.hideWindow.mockRejectedValueOnce(new Error("Hide rejected"));

    render(<MiniShell />);
    const cpuSlot = await screen.findByTestId("mini-slot-cpu");
    fireEvent.click(cpuSlot);

    const navAlert = await screen.findByRole("alert");
    expect(navAlert).toHaveTextContent("IPC bridge disconnected (internal)");

    fireEvent.click(screen.getByRole("button", { name: "Hide Mini Mode" }));
    await waitFor(() => {
      expect(screen.getByRole("alert")).toHaveTextContent(
        "Hide rejected (internal)",
      );
    });
  });
});
