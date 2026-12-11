import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type {
  AppBootstrap,
  ConfigUpdatedEvent,
  FpsSnapshot,
  ModuleHealthEvent,
  MonitorFpsEvent,
  MonitorSnapshot,
  MonitorTelemetryEvent,
  MonitorTelemetryTick,
} from "@/shared/ipc";

const mockCommands = vi.hoisted(() => ({
  getAppBootstrap: vi.fn(),
  getMonitorSnapshot: vi.fn(),
  hideWindow: vi.fn(),
}));

const mockEvents = vi.hoisted(() => ({
  configUpdatedEvent: { listen: vi.fn() },
  moduleHealthEvent: { listen: vi.fn() },
  monitorTelemetryEvent: { listen: vi.fn() },
  monitorFpsEvent: { listen: vi.fn() },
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
      schemaVersion: 5,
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
    },
    configNotice: null,
    modules: [
      {
        id: "monitor",
        name: "Monitor",
        enabled: monitorEnabled,
        health: monitorEnabled ? { state: "running" } : { state: "disabled" },
      },
    ],
    hotkeyStatus: { state: "registered", shortcut: "Alt+Space" },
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

  beforeEach(() => {
    vi.clearAllMocks();
    emitConfig = undefined;
    emitHealth = undefined;
    emitTelemetry = undefined;
    emitFps = undefined;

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

    mockCommands.getAppBootstrap.mockResolvedValue({
      status: "ok",
      data: makeBootstrap(true),
    });
    mockCommands.getMonitorSnapshot.mockResolvedValue({
      status: "ok",
      data: makeSnapshot(),
    });
    mockCommands.hideWindow.mockResolvedValue({ status: "ok", data: null });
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
});
