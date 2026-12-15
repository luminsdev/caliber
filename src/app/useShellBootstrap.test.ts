import { act, renderHook, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type {
  AppBootstrap,
  AppError,
  ConfigUpdatedEvent,
  HotkeyStatus,
  HotkeyStatusUpdatedEvent,
  ModuleHealthEvent,
} from "@/shared/ipc";

const mockCommands = vi.hoisted(() => ({
  getAppBootstrap: vi.fn(),
  setModuleEnabled: vi.fn(),
  updateShellSettings: vi.fn(),
  updateMonitorConfig: vi.fn(),
  toggleWindow: vi.fn(),
  updatePaletteShortcut: vi.fn(),
}));

const mockEvents = vi.hoisted(() => ({
  moduleHealthEvent: { listen: vi.fn() },
  configUpdatedEvent: { listen: vi.fn() },
  hotkeyStatusUpdatedEvent: { listen: vi.fn() },
}));

vi.mock("@/shared/ipc", () => ({
  commands: mockCommands,
  events: mockEvents,
}));

import { useShellBootstrap } from "./useShellBootstrap";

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
      dismissed: false,
    },
  },
  configNotice: null,
  modules: [
    {
      id: "monitor",
      name: "Monitor",
      enabled: true,
      health: { state: "running" },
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
      health: { state: "running" },
    },
    {
      id: "hygiene",
      name: "Hygiene",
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

const sampleError: AppError = {
  code: "internal",
  category: "internal",
  message: "Simulated IPC failure",
  detail: null,
  recoverable: true,
};

describe("useShellBootstrap", () => {
  let emitHealth:
    | ((event: { payload: ModuleHealthEvent }) => void)
    | undefined;
  let emitConfig:
    | ((event: { payload: ConfigUpdatedEvent }) => void)
    | undefined;
  let emitHotkey:
    | ((event: { payload: HotkeyStatusUpdatedEvent }) => void)
    | undefined;

  beforeEach(() => {
    vi.clearAllMocks();
    emitHealth = undefined;
    emitConfig = undefined;
    emitHotkey = undefined;

    mockEvents.moduleHealthEvent.listen.mockImplementation((cb) => {
      emitHealth = cb;
      return Promise.resolve(() => {});
    });
    mockEvents.configUpdatedEvent.listen.mockImplementation((cb) => {
      emitConfig = cb;
      return Promise.resolve(() => {});
    });
    mockEvents.hotkeyStatusUpdatedEvent.listen.mockImplementation((cb) => {
      emitHotkey = cb;
      return Promise.resolve(() => {});
    });

    mockCommands.getAppBootstrap.mockResolvedValue({
      status: "ok",
      data: baseBootstrap,
    });
  });

  it("preserves in-flight config, module health, and hotkey overlays when initial bootstrap resolves later", async () => {
    let resolveBoot!: (value: { status: "ok"; data: AppBootstrap }) => void;
    mockCommands.getAppBootstrap.mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          resolveBoot = resolve;
        }),
    );

    const onActionError = vi.fn();
    const { result } = renderHook(() => useShellBootstrap({ onActionError }));

    await waitFor(() => {
      expect(emitConfig).toBeDefined();
      expect(emitHealth).toBeDefined();
      expect(emitHotkey).toBeDefined();
    });

    act(() => {
      emitConfig?.({
        payload: {
          config: {
            ...baseBootstrap.config,
            theme: "light",
            modules: { ...baseBootstrap.config.modules, hygiene: false },
          },
        },
      });
      emitHealth?.({
        payload: {
          module: "monitor",
          health: { state: "degraded", reason: "HWiNFO64 not running" },
        },
      });
      emitHotkey?.({
        payload: {
          status: { state: "registered", shortcut: "Ctrl+Shift+P" },
        },
      });
    });

    await act(async () => {
      resolveBoot({ status: "ok", data: baseBootstrap });
      await Promise.resolve();
    });

    expect(result.current.loadingBoot).toBe(false);
    expect(result.current.bootstrap?.config.theme).toBe("light");
    expect(result.current.bootstrap?.hotkeyStatus).toEqual({
      state: "registered",
      shortcut: "Ctrl+Shift+P",
    });
    expect(
      result.current.bootstrap?.modules.find((m) => m.id === "hygiene")
        ?.enabled,
    ).toBe(false);
    expect(
      result.current.bootstrap?.modules.find((m) => m.id === "monitor")?.health,
    ).toEqual({ state: "degraded", reason: "HWiNFO64 not running" });
  });

  it("ignores late updateMonitorConfig, toggleWindow, and updatePaletteShortcut resolutions after unmount", async () => {
    let resolveMonitorConfig!: (value: {
      status: "error";
      error: AppError;
    }) => void;
    let resolveToggleWindow!: (value: {
      status: "error";
      error: AppError;
    }) => void;
    let resolveShortcut!: (value: {
      status: "error";
      error: AppError;
    }) => void;

    mockCommands.updateMonitorConfig.mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          resolveMonitorConfig = resolve;
        }),
    );
    mockCommands.toggleWindow.mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          resolveToggleWindow = resolve;
        }),
    );
    mockCommands.updatePaletteShortcut.mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          resolveShortcut = resolve;
        }),
    );

    const onActionError = vi.fn();
    const { result, unmount } = renderHook(() =>
      useShellBootstrap({ onActionError }),
    );

    await waitFor(() => {
      expect(result.current.loadingBoot).toBe(false);
    });

    let monitorPromise!: Promise<void>;
    let windowPromise!: Promise<void>;
    let shortcutPromise!: Promise<boolean>;

    act(() => {
      monitorPromise = result.current.updateMonitorConfig({
        ...baseBootstrap.config.monitor,
        fpsEnabled: true,
      });
      windowPromise = result.current.toggleWindow("mini");
      shortcutPromise = result.current.updatePaletteShortcut("Ctrl+Alt+Space");
    });

    // Clear initial null calls made on action start.
    onActionError.mockClear();

    unmount();

    await act(async () => {
      resolveMonitorConfig({ status: "error", error: sampleError });
      resolveToggleWindow({ status: "error", error: sampleError });
      resolveShortcut({ status: "error", error: sampleError });
      await Promise.all([monitorPromise, windowPromise]);
    });

    await expect(shortcutPromise).resolves.toBe(false);
    expect(onActionError).not.toHaveBeenCalled();
  });

  it("updates paletteShortcut config for registered and disabled hotkey states and preserves previous shortcut on conflict", async () => {
    const onActionError = vi.fn();
    const { result } = renderHook(() => useShellBootstrap({ onActionError }));

    await waitFor(() => {
      expect(result.current.loadingBoot).toBe(false);
    });

    const conflictStatus: HotkeyStatus = {
      state: "conflict",
      shortcut: "Ctrl+Shift+Z",
      reason: "Already registered",
    };
    mockCommands.updatePaletteShortcut.mockResolvedValueOnce({
      status: "ok",
      data: conflictStatus,
    });

    let accepted = true;
    await act(async () => {
      accepted = await result.current.updatePaletteShortcut("Ctrl+Shift+Z");
    });
    expect(accepted).toBe(false);
    expect(result.current.bootstrap?.config.paletteShortcut).toBe("Alt+Space");

    mockCommands.updatePaletteShortcut.mockResolvedValueOnce({
      status: "ok",
      data: { state: "disabled" } satisfies HotkeyStatus,
    });
    await act(async () => {
      accepted = await result.current.updatePaletteShortcut("");
    });
    expect(accepted).toBe(true);
    expect(result.current.bootstrap?.config.paletteShortcut).toBe("");
  });
});
