import { act, renderHook, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type {
  AppBootstrap,
  BatteryTelemetry,
  PowerSnapshot,
  PowerStateEvent,
  PowerTelemetry,
} from "@/shared/ipc";

const mockCommands = vi.hoisted(() => ({
  getPowerTelemetry: vi.fn(),
}));

const mockEvents = vi.hoisted(() => ({
  powerStateEvent: { listen: vi.fn() },
}));

vi.mock("@/shared/ipc", () => ({
  commands: mockCommands,
  events: mockEvents,
}));

import { useMiniPowerFeed } from "./useMiniPowerFeed";

function makeBootstrap(powerEnabled: boolean): AppBootstrap {
  return {
    appVersion: "0.1.0",
    config: {
      schemaVersion: 7,
      theme: "dark",
      startMinimized: false,
      paletteShortcut: "Alt+Space",
      modules: {
        monitor: true,
        power: powerEnabled,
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
        id: "power",
        name: "Power",
        enabled: powerEnabled,
        health: powerEnabled ? { state: "running" } : { state: "disabled" },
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

function makeBattery(overrides?: Partial<BatteryTelemetry>): BatteryTelemetry {
  return {
    availability: "ready",
    powerSource: "battery",
    chargeState: "discharging",
    chargePercent: 75,
    powerMw: -10_200,
    estimatedRuntimeSeconds: 14_400,
    designedCapacityMwh: null,
    fullChargedCapacityMwh: null,
    currentCapacityMwh: null,
    healthPercent: null,
    wearPercent: null,
    cycleCount: null,
    voltageMv: null,
    batteryCount: 1,
    capacityRelative: false,
    degradedReason: null,
    ...overrides,
  };
}

function makePowerTelemetry(
  overrides?: Partial<BatteryTelemetry>,
): PowerTelemetry {
  return {
    battery: makeBattery(overrides),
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
  overrides?: Partial<BatteryTelemetry>,
): PowerSnapshot {
  const telemetry = makePowerTelemetry(overrides);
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

describe("useMiniPowerFeed", () => {
  let emitPowerState:
    | ((event: { payload: PowerStateEvent }) => void)
    | undefined;

  beforeEach(() => {
    vi.clearAllMocks();
    emitPowerState = undefined;
    mockEvents.powerStateEvent.listen.mockImplementation((cb) => {
      emitPowerState = cb;
      return Promise.resolve(() => {});
    });
    mockCommands.getPowerTelemetry.mockResolvedValue({
      status: "ok",
      data: makePowerTelemetry(),
    });
  });

  it("discards stale in-flight getPowerTelemetry after a newer powerStateEvent", async () => {
    let resolveStale!: (value: { status: "ok"; data: PowerTelemetry }) => void;
    mockCommands.getPowerTelemetry.mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          resolveStale = resolve;
        }),
    );

    const { result } = renderHook(() => useMiniPowerFeed(true));

    await waitFor(() => {
      expect(emitPowerState).toBeDefined();
    });

    act(() => {
      result.current.applyBootstrap(makeBootstrap(true));
    });
    expect(mockCommands.getPowerTelemetry).toHaveBeenCalledTimes(1);

    act(() => {
      emitPowerState?.({
        payload: {
          snapshot: makePowerSnapshot({
            powerSource: "ac",
            chargeState: "charging",
            powerMw: 40_000,
          }),
        },
      });
    });
    expect(result.current.battery?.powerSource).toBe("ac");

    await act(async () => {
      resolveStale({
        status: "ok",
        data: makePowerTelemetry({ powerSource: "battery", powerMw: -12_000 }),
      });
      await Promise.resolve();
    });
    expect(result.current.battery?.powerSource).toBe("ac");
  });

  it("stops polling on desktop not_present and pauses when window becomes hidden or stopPolling is called", async () => {
    vi.useFakeTimers();
    try {
      mockCommands.getPowerTelemetry
        .mockResolvedValueOnce({
          status: "ok",
          data: makePowerTelemetry({ availability: "not_present" }),
        })
        .mockResolvedValue({
          status: "ok",
          data: makePowerTelemetry({ availability: "ready" }),
        });

      const { result, rerender, unmount } = renderHook(
        ({ visible }: { visible: boolean }) => useMiniPowerFeed(visible),
        { initialProps: { visible: true } },
      );

      act(() => {
        result.current.applyBootstrap(makeBootstrap(true));
      });
      await act(async () => {
        await Promise.resolve();
      });

      expect(mockCommands.getPowerTelemetry).toHaveBeenCalledTimes(1);

      // Desktop no-battery short-circuit prevents further interval polling.
      await act(async () => {
        await vi.advanceTimersByTimeAsync(9_000);
      });
      expect(mockCommands.getPowerTelemetry).toHaveBeenCalledTimes(1);

      // Hide then show again -> re-probes once and starts interval for ready battery.
      rerender({ visible: false });
      rerender({ visible: true });
      await act(async () => {
        await Promise.resolve();
      });
      expect(mockCommands.getPowerTelemetry).toHaveBeenCalledTimes(2);

      // Explicit stopPolling (e.g. Mini hide button) halts interval immediately.
      act(() => {
        result.current.stopPolling();
      });
      await act(async () => {
        await vi.advanceTimersByTimeAsync(9_000);
      });
      expect(mockCommands.getPowerTelemetry).toHaveBeenCalledTimes(2);

      unmount();
    } finally {
      vi.useRealTimers();
    }
  });
});
