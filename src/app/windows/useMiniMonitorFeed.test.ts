import { act, renderHook, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type {
  AppBootstrap,
  FpsSnapshot,
  MonitorFpsEvent,
  MonitorSnapshot,
  MonitorTelemetryEvent,
  MonitorTelemetryTick,
} from "@/shared/ipc";

const mockCommands = vi.hoisted(() => ({
  getMonitorSnapshot: vi.fn(),
}));

const mockEvents = vi.hoisted(() => ({
  monitorTelemetryEvent: { listen: vi.fn() },
  monitorFpsEvent: { listen: vi.fn() },
}));

vi.mock("@/shared/ipc", () => ({
  commands: mockCommands,
  events: mockEvents,
}));

import { useMiniMonitorFeed } from "./useMiniMonitorFeed";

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

function makeTick(
  overrides?: Partial<MonitorTelemetryTick>,
): MonitorTelemetryTick {
  return {
    cpu: {
      name: "AMD Ryzen 7 7800X3D",
      usagePercent: 25,
      frequencyMhz: 4500,
      physicalCores: 8,
      logicalCores: 16,
      perCoreUsage: [20, 30],
      temperatureC: 60,
      temperatureSource: "hwinfo",
      coreTemperaturesC: [],
      powerWatts: 45,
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
    uptimeSeconds: 3600,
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
      gpuName: null,
      gpuVramTotalBytes: null,
      osName: "Windows 11",
      osVersion: "24H2",
      hostname: "WORKSTATION",
      uptimeSeconds: 3600,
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

describe("useMiniMonitorFeed", () => {
  let emitTelemetry:
    | ((event: { payload: MonitorTelemetryEvent }) => void)
    | undefined;
  let emitFps: ((event: { payload: MonitorFpsEvent }) => void) | undefined;

  beforeEach(() => {
    vi.clearAllMocks();
    emitTelemetry = undefined;
    emitFps = undefined;

    mockEvents.monitorTelemetryEvent.listen.mockImplementation((cb) => {
      emitTelemetry = cb;
      return Promise.resolve(() => {});
    });
    mockEvents.monitorFpsEvent.listen.mockImplementation((cb) => {
      emitFps = cb;
      return Promise.resolve(() => {});
    });
    mockCommands.getMonitorSnapshot.mockResolvedValue({
      status: "ok",
      data: makeSnapshot(),
    });
  });

  it("preserves newer live tick and FPS when getMonitorSnapshot resolves late, and clears telemetry on module_disabled", async () => {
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

    const { result } = renderHook(() => useMiniMonitorFeed());

    await waitFor(() => {
      expect(emitTelemetry).toBeDefined();
      expect(emitFps).toBeDefined();
    });

    act(() => {
      result.current.applyBootstrap(makeBootstrap(true));
    });

    // Live tick arrives while snapshot hydration is still in flight.
    act(() => {
      emitTelemetry?.({
        payload: {
          tick: makeTick({
            cpu: { ...makeTick().cpu, usagePercent: 81 },
            timestampMs: 1_765_200_005_000,
          }),
        },
      });
    });

    await act(async () => {
      resolveSnapshot({
        status: "ok",
        data: makeSnapshot(makeTick({ timestampMs: 1_765_200_000_000 })),
      });
      await Promise.resolve();
    });

    expect(result.current.tick?.cpu.usagePercent).toBe(81);
    expect(result.current.fps?.status.state).toBe("disabled");

    // Re-enabling after disable triggers a snapshot; if backend replies module_disabled, feed resets cleanly.
    act(() => {
      result.current.applyConfigEnabled(false);
    });
    expect(result.current.enabled).toBe(false);
    expect(result.current.tick).toBeNull();

    mockCommands.getMonitorSnapshot.mockResolvedValueOnce({
      status: "error",
      error: {
        code: "module_disabled",
        category: "user",
        message: "Monitor disabled",
        detail: null,
        recoverable: true,
      },
    });
    await act(async () => {
      result.current.applyConfigEnabled(true);
      await Promise.resolve();
    });
    expect(result.current.enabled).toBe(false);
    expect(result.current.health).toEqual({ state: "disabled" });
    expect(result.current.tick).toBeNull();
  });

  it("keeps bootstrap degraded health when a config event arrives before bootstrap resolves", async () => {
    const { result } = renderHook(() => useMiniMonitorFeed());

    await act(async () => {
      result.current.applyConfigEnabled(true);
      await Promise.resolve();
    });
    expect(result.current.health).toEqual({ state: "running" });

    const degradedBoot: AppBootstrap = {
      ...makeBootstrap(true),
      modules: [
        {
          id: "monitor",
          name: "Monitor",
          enabled: true,
          health: { state: "degraded", reason: "HWiNFO64 unavailable" },
        },
      ],
    };

    act(() => {
      result.current.applyBootstrap(degradedBoot);
    });
    expect(result.current.health).toEqual({
      state: "degraded",
      reason: "HWiNFO64 unavailable",
    });
  });
});
