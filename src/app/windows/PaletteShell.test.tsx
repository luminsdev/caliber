import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type {
  AppBootstrap,
  HotkeyStatusUpdatedEvent,
  PaletteOpenedEvent,
  PowerSnapshot,
  SessionStateEvent,
} from "@/shared/ipc";

type TauriWindow = Window & {
  __TAURI_INTERNALS__?: Record<string, unknown>;
};

const mockIsVisible = vi.hoisted(() => vi.fn<() => Promise<boolean>>());

vi.mock("@tauri-apps/api/window", () => ({
  getCurrentWindow: () => ({
    isVisible: mockIsVisible,
  }),
}));

const mockCommands = vi.hoisted(() => ({
  getAppBootstrap: vi.fn(),
  getPowerState: vi.fn(),
  hideWindow: vi.fn(),
  toggleWindow: vi.fn(),
  navigateMainView: vi.fn(),
  startKeepAwake: vi.fn(),
  stopKeepAwake: vi.fn(),
  switchPowerPlan: vi.fn(),
  updateSmartIdle: vi.fn(),
  runSmartIdleDryRun: vi.fn(),
  findPortBindings: vi.fn(),
  tameProcessesByName: vi.fn(),
  setModuleEnabled: vi.fn(),
  updateShellSettings: vi.fn(),
  setFpsTracking: vi.fn(),
  updateMonitorConfig: vi.fn(),
  startSessionMode: vi.fn(),
  endSessionMode: vi.fn(),
  quitApp: vi.fn(),
}));

const mockEvents = vi.hoisted(() => ({
  paletteOpenedEvent: { listen: vi.fn() },
  configUpdatedEvent: { listen: vi.fn() },
  powerStateEvent: { listen: vi.fn() },
  hotkeyStatusUpdatedEvent: { listen: vi.fn() },
  moduleHealthEvent: { listen: vi.fn() },
  sessionStateEvent: { listen: vi.fn() },
}));

vi.mock("@/shared/ipc", () => ({
  commands: mockCommands,
  events: mockEvents,
}));

import { PaletteShell } from "./PaletteShell";

const samplePowerSnapshot: PowerSnapshot = {
  keepAwake: {
    active: false,
    mode: "off",
    keepDisplayOn: true,
    durationMinutes: null,
    startedAt: null,
    expiresAt: null,
  },
  plans: [
    {
      guid: "balanced-guid",
      name: "Balanced",
      kind: "balanced",
      isActive: true,
    },
    {
      guid: "balanced-turbo-guid",
      name: "Power Balanced Turbo",
      kind: "custom",
      isActive: false,
    },
    {
      guid: "balanced-quiet-guid",
      name: "Power Balanced Quiet",
      kind: "custom",
      isActive: false,
    },
  ],
  activePlanGuid: "balanced-guid",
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

const sampleBootstrap: AppBootstrap = {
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
      smartIdle: samplePowerSnapshot.smartIdle.config,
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
  modules: [],
  hotkeyStatus: { state: "registered", shortcut: "Alt+Space" },
  session: {
    status: "idle",
    mode: null,
    startedAt: null,
    knobs: [],
    notice: null,
  },
};

describe("PaletteShell", () => {
  let emitOpened: ((event: { payload: PaletteOpenedEvent }) => void) | undefined;
  let emitHotkey:
    | ((event: { payload: HotkeyStatusUpdatedEvent }) => void)
    | undefined;

  beforeEach(() => {
    vi.clearAllMocks();
    delete (window as TauriWindow).__TAURI_INTERNALS__;
    mockIsVisible.mockResolvedValue(false);
    emitOpened = undefined;
    emitHotkey = undefined;

    mockEvents.paletteOpenedEvent.listen.mockImplementation((cb) => {
      emitOpened = cb;
      return Promise.resolve(() => {});
    });
    mockEvents.configUpdatedEvent.listen.mockResolvedValue(() => {});
    mockEvents.powerStateEvent.listen.mockResolvedValue(() => {});
    mockEvents.moduleHealthEvent.listen.mockResolvedValue(() => {});
    mockEvents.sessionStateEvent.listen.mockResolvedValue(() => {});
    mockEvents.hotkeyStatusUpdatedEvent.listen.mockImplementation((cb) => {
      emitHotkey = cb;
      return Promise.resolve(() => {});
    });

    mockCommands.getAppBootstrap.mockResolvedValue({
      status: "ok",
      data: sampleBootstrap,
    });
    mockCommands.getPowerState.mockResolvedValue({
      status: "ok",
      data: samplePowerSnapshot,
    });
    mockCommands.hideWindow.mockResolvedValue({ status: "ok", data: null });
    mockCommands.quitApp.mockResolvedValue({ status: "ok", data: null });
    mockCommands.toggleWindow.mockResolvedValue({ status: "ok", data: false });
    mockCommands.navigateMainView.mockResolvedValue({
      status: "ok",
      data: null,
    });
    mockCommands.switchPowerPlan.mockResolvedValue({
      status: "ok",
      data: samplePowerSnapshot,
    });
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
    mockCommands.updateMonitorConfig.mockResolvedValue({
      status: "ok",
      data: {
        ...sampleBootstrap.config,
        monitor: {
          ...sampleBootstrap.config.monitor,
          prometheusEnabled: true,
        },
      },
    });
  });

  afterEach(() => {
    delete (window as TauriWindow).__TAURI_INTERNALS__;
  });

  it("defers boot-time IPC hydration until paletteOpenedEvent and falls back shortcut badge to Ctrl+K when not registered", async () => {
    render(<PaletteShell />);

    await waitFor(() => {
      expect(emitOpened).toBeDefined();
    });

    // Zero boot-time IPC calls while palette window is hidden.
    expect(mockCommands.getAppBootstrap).not.toHaveBeenCalled();
    expect(screen.getByText("Ctrl+K")).toBeInTheDocument();

    act(() => {
      emitOpened?.({ payload: { seq: 1 } });
    });

    await waitFor(() => {
      expect(mockCommands.getAppBootstrap).toHaveBeenCalledTimes(1);
      expect(screen.getByText("Alt+Space")).toBeInTheDocument();
    });

    act(() => {
      emitHotkey?.({
        payload: {
          status: {
            state: "conflict",
            shortcut: "Alt+Space",
            reason: "In use",
          },
        },
      });
    });

    expect(screen.getByText("Ctrl+K")).toBeInTheDocument();
  });

  it("uses hideWindow for dismissal and skips disabled options with valid ARIA combobox semantics", async () => {
    render(<PaletteShell />);

    await waitFor(() => {
      expect(emitOpened).toBeDefined();
    });

    act(() => {
      emitOpened?.({ payload: { seq: 1 } });
    });

    await waitFor(() => {
      expect(mockCommands.getPowerState).toHaveBeenCalledTimes(1);
    });

    const combobox = screen.getByRole("combobox", {
      name: "Command Palette query",
    });
    expect(combobox).toHaveAttribute("aria-autocomplete", "list");
    expect(combobox).toHaveAttribute("aria-expanded", "true");

    // Options must not nest interactive buttons inside role="option".
    const options = screen.getAllByRole("option");
    expect(options.length).toBeGreaterThan(0);
    for (const option of options) {
      expect(option.querySelector("button")).toBeNull();
    }

    // Filter to "power balanced": index 0 ("Balanced") is active/disabled (score +35),
    // while indices 1 & 2 ("Power Balanced Turbo" / "Quiet") are enabled (score +30).
    fireEvent.change(combobox, { target: { value: "power balanced" } });

    const planOptions = screen.getAllByRole("option");
    expect(planOptions).toHaveLength(3);
    expect(planOptions[0]).toHaveAttribute("aria-disabled", "true");
    expect(planOptions[0]).toHaveAttribute("aria-selected", "false");
    expect(planOptions[1]).toHaveAttribute("aria-selected", "true");
    expect(combobox.getAttribute("aria-activedescendant")).toBe(
      planOptions[1]?.id,
    );

    // ArrowDown advances to index 2, then wraps past disabled index 0 back to index 1.
    fireEvent.keyDown(combobox, { key: "ArrowDown" });
    expect(planOptions[2]).toHaveAttribute("aria-selected", "true");
    fireEvent.keyDown(combobox, { key: "ArrowDown" });
    expect(planOptions[1]).toHaveAttribute("aria-selected", "true");

    // ArrowUp wraps backwards past disabled index 0 to index 2.
    fireEvent.keyDown(combobox, { key: "ArrowUp" });
    expect(planOptions[2]).toHaveAttribute("aria-selected", "true");

    // Pressing Enter executes the selected enabled plan and dismisses via hideWindow("palette").
    fireEvent.keyDown(combobox, { key: "Enter" });
    await waitFor(() => {
      expect(mockCommands.switchPowerPlan).toHaveBeenCalledWith(
        "balanced-quiet-guid",
      );
      expect(mockCommands.hideWindow).toHaveBeenCalledWith("palette");
    });
    expect(mockCommands.toggleWindow).not.toHaveBeenCalled();

    // Pressing Escape dismisses via hideWindow("palette"), never toggleWindow("palette").
    fireEvent.keyDown(combobox, { key: "Escape" });
    expect(mockCommands.hideWindow).toHaveBeenCalledTimes(2);
    expect(mockCommands.toggleWindow).not.toHaveBeenCalled();

    // Clicking the X button clears the non-empty query first, then closes on empty.
    fireEvent.click(
      screen.getByRole("button", { name: "Clear search query" }),
    );
    expect(combobox).toHaveValue("");
    fireEvent.click(
      screen.getByRole("button", { name: "Close Command Palette" }),
    );
    expect(mockCommands.hideWindow).toHaveBeenCalledTimes(3);
    expect(mockCommands.toggleWindow).not.toHaveBeenCalled();
  });

  it("hydrates via one-shot window focus fallback if initial paletteOpenedEvent was missed", async () => {
    render(<PaletteShell />);

    await waitFor(() => {
      expect(emitOpened).toBeDefined();
    });
    expect(mockCommands.getAppBootstrap).not.toHaveBeenCalled();

    fireEvent.focus(window);
    await waitFor(() => {
      expect(mockCommands.getAppBootstrap).toHaveBeenCalledTimes(1);
    });

    // Subsequent window focus does not re-trigger the one-shot fallback.
    fireEvent.focus(window);
    await Promise.resolve();
    expect(mockCommands.getAppBootstrap).toHaveBeenCalledTimes(1);
  });

  it("does not re-trigger scrollIntoView when background powerStateEvent preserves active option ID", async () => {
    let emitPower:
      | ((event: { payload: { snapshot: PowerSnapshot } }) => void)
      | undefined;
    mockEvents.powerStateEvent.listen.mockImplementation((cb) => {
      emitPower = cb;
      return Promise.resolve(() => {});
    });

    const scrollSpy = vi.fn();
    const originalScrollIntoView = Element.prototype.scrollIntoView;
    Element.prototype.scrollIntoView = scrollSpy;

    try {
      render(<PaletteShell />);

      await waitFor(() => {
        expect(emitOpened).toBeDefined();
        expect(emitPower).toBeDefined();
      });

      act(() => {
        emitOpened?.({ payload: { seq: 1 } });
      });

      await waitFor(() => {
        expect(mockCommands.getPowerState).toHaveBeenCalledTimes(1);
      });

      const callsAfterOpen = scrollSpy.mock.calls.length;

      // Background powerStateEvent recreates filtered command items without changing activeItem.id.
      act(() => {
        emitPower?.({
          payload: {
            snapshot: {
              ...samplePowerSnapshot,
              modernStandbyLimited: true,
            },
          },
        });
      });

      expect(scrollSpy.mock.calls.length).toBe(callsAfterOpen);
    } finally {
      Element.prototype.scrollIntoView = originalScrollIntoView;
    }
  });

  it("hydrates immediately and focuses the combobox on mount when Tauri window isVisible() resolves to true", async () => {
    let resolveVisible: ((visible: boolean) => void) | undefined;
    mockIsVisible.mockImplementation(
      () =>
        new Promise<boolean>((resolve) => {
          resolveVisible = resolve;
        }),
    );

    (window as TauriWindow).__TAURI_INTERNALS__ = {};
    try {
      render(<PaletteShell />);

      await waitFor(() => {
        expect(mockIsVisible).toHaveBeenCalledTimes(1);
        expect(resolveVisible).toBeDefined();
      });

      const combobox = screen.getByRole("combobox", {
        name: "Command Palette query",
      });
      // Clear initial autoFocus so the assertion proves isVisible()->true triggers focusInput().
      combobox.blur();
      expect(combobox).not.toHaveFocus();
      expect(mockCommands.getAppBootstrap).not.toHaveBeenCalled();
      expect(mockCommands.getPowerState).not.toHaveBeenCalled();

      await act(async () => {
        resolveVisible?.(true);
      });

      await waitFor(() => {
        expect(mockCommands.getAppBootstrap).toHaveBeenCalledTimes(1);
        expect(mockCommands.getPowerState).toHaveBeenCalledTimes(1);
        expect(screen.getByText("Alt+Space")).toBeInTheDocument();
        expect(screen.getByText("power Power Balanced Turbo")).toBeInTheDocument();
        expect(combobox).toHaveFocus();
      });
    } finally {
      delete (window as TauriWindow).__TAURI_INTERNALS__;
    }
  });

  it("defers mount hydration when Tauri window isVisible() resolves to false until paletteOpenedEvent fires", async () => {
    mockIsVisible.mockResolvedValue(false);
    (window as TauriWindow).__TAURI_INTERNALS__ = {};

    try {
      render(<PaletteShell />);

      await waitFor(() => {
        expect(mockIsVisible).toHaveBeenCalledTimes(1);
        expect(emitOpened).toBeDefined();
      });

      // Allow the isVisible() promise chain to settle completely.
      await act(async () => {
        await Promise.resolve();
      });

      expect(mockCommands.getAppBootstrap).not.toHaveBeenCalled();
      expect(mockCommands.getPowerState).not.toHaveBeenCalled();

      act(() => {
        emitOpened?.({ payload: { seq: 1 } });
      });

      await waitFor(() => {
        expect(mockCommands.getAppBootstrap).toHaveBeenCalledTimes(1);
        expect(mockCommands.getPowerState).toHaveBeenCalledTimes(1);
        expect(screen.getByText("Alt+Space")).toBeInTheDocument();
        expect(screen.getByText("power Power Balanced Turbo")).toBeInTheDocument();
      });
    } finally {
      delete (window as TauriWindow).__TAURI_INTERNALS__;
    }
  });

  it("executes navigation commands via navigateMainView and dismisses with hideWindow without calling toggleWindow", async () => {
    render(<PaletteShell />);

    await waitFor(() => {
      expect(emitOpened).toBeDefined();
    });

    act(() => {
      emitOpened?.({ payload: { seq: 1 } });
    });

    await waitFor(() => {
      expect(mockCommands.getPowerState).toHaveBeenCalledTimes(1);
      expect(screen.getByText("power Power Balanced Turbo")).toBeInTheDocument();
    });

    const combobox = screen.getByRole("combobox", {
      name: "Command Palette query",
    });
    fireEvent.change(combobox, { target: { value: "open processes" } });

    const options = screen.getAllByRole("option");
    expect(options.length).toBeGreaterThan(0);
    expect(options[0]).toHaveTextContent("open processes");
    expect(options[0]).toHaveAttribute("aria-selected", "true");

    fireEvent.keyDown(combobox, { key: "Enter" });

    await waitFor(() => {
      expect(mockCommands.navigateMainView).toHaveBeenCalledTimes(1);
      expect(mockCommands.navigateMainView).toHaveBeenCalledWith(
        "processes",
        null,
      );
      expect(mockCommands.hideWindow).toHaveBeenCalledTimes(1);
      expect(mockCommands.hideWindow).toHaveBeenCalledWith("palette");
    });

    expect(mockCommands.toggleWindow).not.toHaveBeenCalled();
    const navOrder = mockCommands.navigateMainView.mock.invocationCallOrder[0];
    const hideOrder = mockCommands.hideWindow.mock.invocationCallOrder[0];
    expect(navOrder).toBeDefined();
    expect(hideOrder).toBeDefined();
    expect(navOrder!).toBeLessThan(hideOrder!);
  });

  it("executes fps on and metrics on commands via setFpsTracking and updateMonitorConfig", async () => {
    render(<PaletteShell />);

    await waitFor(() => {
      expect(emitOpened).toBeDefined();
    });

    act(() => {
      emitOpened?.({ payload: { seq: 1 } });
    });

    await waitFor(() => {
      expect(mockCommands.getAppBootstrap).toHaveBeenCalledTimes(1);
    });

    const combobox = screen.getByRole("combobox", {
      name: "Command Palette query",
    });

    fireEvent.change(combobox, { target: { value: "fps on" } });
    const fpsOption = screen.getAllByRole("option")[0];
    expect(fpsOption).toHaveTextContent("fps on");
    expect(fpsOption).toHaveAttribute("aria-selected", "true");

    fireEvent.keyDown(combobox, { key: "Enter" });

    await waitFor(() => {
      expect(mockCommands.setFpsTracking).toHaveBeenCalledWith(true);
      expect(mockCommands.hideWindow).toHaveBeenCalledWith("palette");
    });

    fireEvent.change(combobox, { target: { value: "metrics on" } });
    const metricsOption = screen.getAllByRole("option")[0];
    expect(metricsOption).toHaveTextContent("metrics on");
    expect(metricsOption).toHaveAttribute("aria-selected", "true");

    fireEvent.keyDown(combobox, { key: "Enter" });

    await waitFor(() => {
      expect(mockCommands.updateMonitorConfig).toHaveBeenCalledWith({
        ...sampleBootstrap.config.monitor,
        fpsEnabled: true,
        prometheusEnabled: true,
      });
    });
  });

  it("executes tame inline without hiding palette and routes lock commands to Processes File Locks", async () => {
    mockCommands.tameProcessesByName.mockResolvedValue({
      status: "ok",
      data: {
        targetName: "chrome.exe",
        tamed: true,
        appliedCount: 5,
        skippedProtectedCount: 0,
        skippedAccessDeniedCount: 1,
        skippedAlreadyInStateCount: 0,
        failedCount: 0,
      },
    });

    render(<PaletteShell />);
    await waitFor(() => {
      expect(emitOpened).toBeDefined();
    });
    act(() => {
      emitOpened?.({ payload: { seq: 1 } });
    });
    await waitFor(() => {
      expect(mockCommands.getAppBootstrap).toHaveBeenCalledTimes(1);
    });

    const combobox = screen.getByRole("combobox", {
      name: "Command Palette query",
    });

    // tame chrome executes inline and keeps Palette open with summary feedback
    fireEvent.change(combobox, { target: { value: "tame chrome" } });
    fireEvent.keyDown(combobox, { key: "Enter" });

    await waitFor(() => {
      expect(mockCommands.tameProcessesByName).toHaveBeenCalledWith(
        "chrome",
        true,
      );
      expect(
        screen.getByText(/Enabled Efficiency mode for 5 chrome\.exe processes/i),
      ).toBeInTheDocument();
    });
    expect(mockCommands.hideWindow).not.toHaveBeenCalled();

    // lock "C:\Dev\target" navigates to Processes File Locks and hides Palette
    fireEvent.change(combobox, {
      target: { value: 'lock "C:\\Dev\\target"' },
    });
    fireEvent.keyDown(combobox, { key: "Enter" });

    await waitFor(() => {
      expect(mockCommands.navigateMainView).toHaveBeenCalledWith(
        "processes",
        "lock:C%3A%5CDev%5Ctarget",
      );
      expect(mockCommands.hideWindow).toHaveBeenCalledWith("palette");
    });
  });

  it("does not hide a newly opened Palette session when an older session's slow command resolves", async () => {
    let resolveSlowFps:
      | ((value: {
          status: "ok";
          data: {
            enabled: boolean;
            status: "waiting_for_game";
            provider: "none";
            presentmonAvailable: boolean;
            sample: null;
          };
        }) => void)
      | null = null;
    mockCommands.setFpsTracking.mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          resolveSlowFps = resolve;
        }),
    );

    render(<PaletteShell />);
    await waitFor(() => {
      expect(emitOpened).toBeDefined();
    });

    // Session 1 opens and starts a slow `fps on` action
    act(() => {
      emitOpened?.({ payload: { seq: 1 } });
    });
    await waitFor(() => {
      expect(mockCommands.getAppBootstrap).toHaveBeenCalledTimes(1);
    });

    const combobox = screen.getByRole("combobox", {
      name: "Command Palette query",
    });
    fireEvent.change(combobox, { target: { value: "fps on" } });
    fireEvent.keyDown(combobox, { key: "Enter" });
    await waitFor(() => {
      expect(mockCommands.setFpsTracking).toHaveBeenCalledTimes(1);
    });

    // Before session 1 finishes, user reopens Palette (Session 2)
    act(() => {
      emitOpened?.({ payload: { seq: 2 } });
    });

    // Session 1's slow command now settles
    await act(async () => {
      resolveSlowFps?.({
        status: "ok",
        data: {
          enabled: true,
          status: "waiting_for_game",
          provider: "none",
          presentmonAvailable: true,
          sample: null,
        },
      });
      await Promise.resolve();
    });

    // Must NOT close Session 2
    expect(mockCommands.hideWindow).not.toHaveBeenCalled();

    // Session 2 must remain immediately interactive (not stuck in executing state)
    fireEvent.change(combobox, { target: { value: "open processes" } });
    fireEvent.keyDown(combobox, { key: "Enter" });
    await waitFor(() => {
      expect(mockCommands.navigateMainView).toHaveBeenCalledWith(
        "processes",
        null,
      );
      expect(mockCommands.hideWindow).toHaveBeenCalledTimes(1);
    });
  });

  it("hydrates session state, updates live via sessionStateEvent, and executes mode focus and mode off", async () => {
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
      knobs: [],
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
        summary: "Started Focus mode.",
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
        summary: "Ended Focus mode.",
        restoredCount: 2,
        preservedOverrideCount: 0,
        skippedCount: 0,
        warnings: [],
      },
    });

    render(<PaletteShell />);
    await waitFor(() => {
      expect(emitOpened).toBeDefined();
      expect(emitSession).toBeDefined();
    });

    act(() => {
      emitOpened?.({ payload: { seq: 1 } });
    });
    await waitFor(() => {
      expect(mockCommands.getAppBootstrap).toHaveBeenCalledTimes(1);
    });

    const combobox = screen.getByRole("combobox", {
      name: "Command Palette query",
    });

    fireEvent.change(combobox, { target: { value: "mode focus" } });
    fireEvent.keyDown(combobox, { key: "Enter" });
    await waitFor(() => {
      expect(mockCommands.startSessionMode).toHaveBeenCalledWith("focus");
      expect(mockCommands.hideWindow).toHaveBeenCalledWith("palette");
    });

    // Live event marks focus active; mode off now runs endSessionMode.
    act(() => {
      emitSession?.({ payload: { session: activeFocusState } });
    });
    fireEvent.change(combobox, { target: { value: "mode off" } });
    const offOption = screen.getAllByRole("option")[0];
    expect(offOption).toHaveTextContent("mode off");
    expect(offOption).not.toHaveAttribute("aria-disabled", "true");

    fireEvent.keyDown(combobox, { key: "Enter" });
    await waitFor(() => {
      expect(mockCommands.endSessionMode).toHaveBeenCalledTimes(1);
      expect(mockCommands.hideWindow).toHaveBeenCalledTimes(2);
    });
  });

  it("supports group headers, query clear button, feedback clearing on type, prefill hints, untruncated errors, executing indicator, and quit", async () => {
    mockCommands.getAppBootstrap.mockResolvedValueOnce({
      status: "ok",
      data: {
        ...sampleBootstrap,
        hotkeyStatus: { state: "registered", shortcut: "Ctrl+Super+K" },
      },
    });
    render(<PaletteShell />);
    await waitFor(() => {
      expect(emitOpened).toBeDefined();
    });

    act(() => {
      emitOpened?.({ payload: { seq: 1 } });
    });
    await waitFor(() => {
      expect(screen.getByText("Ctrl+Win+K")).toBeInTheDocument();
    });

    // Browse mode shows section group headers.
    expect(screen.getByText("Monitor", { selector: "li" })).toBeInTheDocument();
    expect(screen.getByText("Power", { selector: "li" })).toBeInTheDocument();
    expect(
      screen.getByText("Workbench", { selector: "li" }),
    ).toBeInTheDocument();

    const combobox = screen.getByRole("combobox", {
      name: "Command Palette query",
    });

    // X button clears query when non-empty and closes when empty.
    fireEvent.change(combobox, { target: { value: "port" } });
    const clearBtn = screen.getByRole("button", { name: "Clear search query" });
    fireEvent.click(clearBtn);
    expect(combobox).toHaveValue("");
    expect(mockCommands.hideWindow).not.toHaveBeenCalled();

    const closeBtn = screen.getByRole("button", {
      name: "Close Command Palette",
    });
    fireEvent.click(closeBtn);
    expect(mockCommands.hideWindow).toHaveBeenCalledWith("palette");

    // Hint prefill fills input without closing.
    fireEvent.change(combobox, { target: { value: "lock" } });
    const lockHint = screen.getAllByRole("option")[0];
    expect(lockHint).toHaveTextContent("lock <path>");
    fireEvent.keyDown(combobox, { key: "Enter" });
    expect(combobox).toHaveValue("lock ");

    // Session warnings keep palette open and typing clears feedback.
    let resolveStart!: (val: unknown) => void;
    mockCommands.startSessionMode.mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          resolveStart = resolve;
        }),
    );
    fireEvent.change(combobox, { target: { value: "mode focus" } });
    fireEvent.keyDown(combobox, { key: "Enter" });
    await waitFor(() => {
      expect(screen.getByText("Running...")).toBeInTheDocument();
    });
    await act(async () => {
      resolveStart({
        status: "ok",
        data: {
          session: {
            status: "active",
            mode: "focus",
            startedAt: "2026-12-15T12:00:00Z",
            knobs: [],
            notice: null,
          },
          summary: "Started Focus mode.",
          restoredCount: 0,
          preservedOverrideCount: 0,
          skippedCount: 1,
          warnings: ["Power plan skipped: Modern Standby device."],
        },
      });
    });
    expect(screen.getByRole("status")).toHaveTextContent(
      "Power plan skipped: Modern Standby device.",
    );
    fireEvent.change(combobox, { target: { value: "q" } });
    expect(screen.queryByRole("status")).not.toBeInTheDocument();

    // Quit invokes quitApp directly.
    fireEvent.change(combobox, { target: { value: "quit" } });
    fireEvent.keyDown(combobox, { key: "Enter" });
    await waitFor(() => {
      expect(mockCommands.quitApp).toHaveBeenCalledTimes(1);
    });
    // Enter is ignored until the first run has ended.
    await waitFor(() => {
      expect(screen.queryByText("Running...")).not.toBeInTheDocument();
    });

    // Error banner does not truncate long error messages.
    mockCommands.quitApp.mockResolvedValueOnce({
      status: "error",
      error: {
        code: "internal",
        category: "internal",
        message: "Shutdown timed out while stopping background worker thread",
        detail: null,
        recoverable: true,
      },
    });
    fireEvent.keyDown(combobox, { key: "Enter" });
    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent(
      "Shutdown timed out while stopping background worker thread",
    );
    expect(alert.querySelector(".truncate")).toBeNull();
  });
});
