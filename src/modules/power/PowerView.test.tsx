import {
  act,
  fireEvent,
  render,
  renderHook,
  screen,
  waitFor,
} from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type {
  ModuleStatus,
  PowerSnapshot,
  PowerTelemetry,
} from "@/shared/ipc";

const mockCommands = vi.hoisted(() => ({
  getPowerState: vi.fn(),
  getPowerTelemetry: vi.fn(),
  startKeepAwake: vi.fn(),
  setKeepAwakeDisplay: vi.fn(),
  stopKeepAwake: vi.fn(),
  switchPowerPlan: vi.fn(),
  updateSmartIdle: vi.fn(),
  cancelSmartIdleCountdown: vi.fn(),
  runSmartIdleDryRun: vi.fn(),
}));

const mockEvents = vi.hoisted(() => ({
  powerStateEvent: { listen: vi.fn().mockResolvedValue(() => {}) },
}));

vi.mock("@/shared/ipc", () => ({
  commands: mockCommands,
  events: mockEvents,
}));

import { PowerView } from "./PowerView";
import { usePowerState } from "./usePowerState";

const runningStatus: ModuleStatus = {
  id: "power",
  name: "Power",
  enabled: true,
  health: { state: "running" },
};

const baseSnapshot: PowerSnapshot = {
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
      guid: "381b4222-f694-41f0-9685-ff5bb260df2e",
      name: "Balanced",
      kind: "balanced",
      isActive: true,
    },
    {
      guid: "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c",
      name: "High performance",
      kind: "high_performance",
      isActive: false,
    },
  ],
  activePlanGuid: "381b4222-f694-41f0-9685-ff5bb260df2e",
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

describe("PowerView", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mockCommands.getPowerTelemetry.mockResolvedValue({
      status: "ok",
      data: {
        battery: baseSnapshot.battery,
        sleepLock: baseSnapshot.sleepLock,
      },
    });
  });

  it("renders disabled empty state with Zero-Cost notice and enable CTA", () => {
    const onEnable = vi.fn();
    render(
      <PowerView
        status={{
          id: "power",
          name: "Power",
          enabled: false,
          health: { state: "disabled" },
        }}
        onEnable={onEnable}
      />,
    );

    expect(screen.getByText("Power module is disabled")).toBeInTheDocument();
    expect(
      screen.getByText("Zero threads · Zero timers · Zero OS handles"),
    ).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Enable Power" }));
    expect(onEnable).toHaveBeenCalledTimes(1);
    expect(mockCommands.getPowerState).not.toHaveBeenCalled();
  });

  it("renders loading shimmer, error state with retry, and degraded banner with working controls", async () => {
    mockCommands.getPowerState.mockResolvedValueOnce({
      status: "error",
      error: {
        code: "power_api_failed",
        category: "unavailable",
        message: "Power API failed",
        detail: "win32_error=5",
        recoverable: true,
      },
    });

    render(<PowerView status={runningStatus} onEnable={vi.fn()} />);
    expect(
      screen.getByText("Reading Windows Power Plans and power state..."),
    ).toBeInTheDocument();

    await waitFor(() => {
      expect(screen.getByText("Power API failed")).toBeInTheDocument();
    });
    expect(screen.getByText("power_api_failed")).toBeInTheDocument();

    mockCommands.getPowerState.mockResolvedValueOnce({
      status: "ok",
      data: {
        ...baseSnapshot,
        plans: [],
        plansError: "PowerEnumerate unavailable on this host",
      },
    });

    fireEvent.click(screen.getByRole("button", { name: "Retry" }));

    await waitFor(() => {
      expect(
        screen.getByText("PowerEnumerate unavailable on this host"),
      ).toBeInTheDocument();
    });
    // Keep Awake controls remain accessible in degraded mode
    expect(
      screen.getByRole("switch", { name: "Toggle Keep Awake" }),
    ).toBeInTheDocument();
  });

  it("supports Keep Awake toggle, Power Plan switch with Undo, Dry Run, and Sleep confirmation dialog", async () => {
    mockCommands.getPowerState.mockResolvedValueOnce({
      status: "ok",
      data: baseSnapshot,
    });

    render(<PowerView status={runningStatus} onEnable={vi.fn()} />);

    await waitFor(() => {
      expect(screen.getByText("High performance")).toBeInTheDocument();
    });
    expect(
      screen.queryByText("381b4222-f694-41f0-9685-ff5bb260df2e"),
    ).not.toBeInTheDocument();

    // Toggle Keep Awake on
    mockCommands.startKeepAwake.mockResolvedValueOnce({
      status: "ok",
      data: {
        ...baseSnapshot,
        keepAwake: {
          active: true,
          mode: "indefinite",
          keepDisplayOn: true,
          durationMinutes: null,
          startedAt: "2026-12-07T13:00:00Z",
          expiresAt: null,
        },
      },
    });

    fireEvent.click(screen.getByRole("switch", { name: "Toggle Keep Awake" }));
    await waitFor(() => {
      expect(mockCommands.startKeepAwake).toHaveBeenCalledWith(null, true);
    });

    // Switch Power Plan
    mockCommands.switchPowerPlan.mockResolvedValueOnce({
      status: "ok",
      data: {
        ...baseSnapshot,
        activePlanGuid: "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c",
        previousPlanGuid: "381b4222-f694-41f0-9685-ff5bb260df2e",
        previousPlanName: "Balanced",
        plans: [
          { ...baseSnapshot.plans[0]!, isActive: false },
          { ...baseSnapshot.plans[1]!, isActive: true },
        ],
      },
    });

    fireEvent.click(screen.getByRole("radio", { name: /High performance/i }));
    await waitFor(() => {
      expect(mockCommands.switchPowerPlan).toHaveBeenCalledWith(
        "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c",
      );
    });
    expect(
      screen.getByRole("button", { name: "Undo (Balanced)" }),
    ).toBeInTheDocument();

    // Smart Idle Dry Run
    mockCommands.runSmartIdleDryRun.mockResolvedValueOnce({
      status: "ok",
      data: {
        wouldTrigger: false,
        keepAwakeInhibiting: false,
        userIdleSeconds: 12,
        requiredIdleSeconds: 900,
        cpuPercent: 4,
        maxCpuPercent: 10,
        netKbps: 2,
        maxNetKbps: 50,
        action: "display_off",
        summary: "Would not trigger: user idle 12s < 900s.",
      },
    });

    fireEvent.click(screen.getByRole("button", { name: "Test (Dry Run)" }));
    await waitFor(() => {
      expect(
        screen.getByText("Would not trigger: user idle 12s < 900s."),
      ).toBeInTheDocument();
    });

    // Selecting Sleep while disabled saves immediately; enabling Sleep opens confirmation dialog
    mockCommands.updateSmartIdle.mockResolvedValueOnce({
      status: "ok",
      data: {
        ...baseSnapshot,
        smartIdle: {
          ...baseSnapshot.smartIdle,
          config: { ...baseSnapshot.smartIdle.config, action: "sleep" },
        },
      },
    });

    fireEvent.click(screen.getByRole("button", { name: "Sleep PC" }));
    await waitFor(() => {
      expect(mockCommands.updateSmartIdle).toHaveBeenCalledWith(
        expect.objectContaining({ action: "sleep", enabled: false }),
      );
    });

    fireEvent.click(screen.getByRole("switch", { name: "Toggle Smart Idle" }));
    expect(screen.getByText("Enable Smart Idle Sleep?")).toBeInTheDocument();
    expect(mockCommands.updateSmartIdle).toHaveBeenCalledTimes(1);

    mockCommands.updateSmartIdle.mockResolvedValueOnce({
      status: "ok",
      data: {
        ...baseSnapshot,
        smartIdle: {
          ...baseSnapshot.smartIdle,
          config: {
            ...baseSnapshot.smartIdle.config,
            action: "sleep",
            enabled: true,
          },
          phase: { state: "monitoring" },
        },
      },
    });

    fireEvent.click(screen.getByRole("button", { name: "Confirm Sleep Rule" }));
    await waitFor(() => {
      expect(mockCommands.updateSmartIdle).toHaveBeenCalledWith(
        expect.objectContaining({ action: "sleep", enabled: true }),
      );
    });
  });

  it.each([
    [
      "sleep",
      "paused_by_external_lock",
      "Paused · Another app is keeping this PC awake",
    ],
    [
      "display_off",
      "paused_by_external_lock",
      "Paused · Another app is keeping the display on",
    ],
    ["sleep", "paused_by_unknown_lock", "Paused · Sleep-lock state unknown"],
  ] as const)(
    "explains why Smart Idle %s is %s",
    async (action, state, label) => {
      mockCommands.getPowerState.mockResolvedValueOnce({
        status: "ok",
        data: {
          ...baseSnapshot,
          smartIdle: {
            ...baseSnapshot.smartIdle,
            config: { ...baseSnapshot.smartIdle.config, enabled: true, action },
            phase: { state },
          },
        },
      });
      render(
        <PowerView status={runningStatus} onEnable={vi.fn()} />,
      );
      expect(await screen.findByText(label)).toBeInTheDocument();
    },
  );

  it("renders loading skeleton (not blank ready state) when Power transitions from disabled to enabled", async () => {
    type PowerResult = { status: "ok"; data: PowerSnapshot };
    let resolvePower!: (value: PowerResult) => void;

    mockCommands.getPowerState.mockImplementationOnce(
      () =>
        new Promise<PowerResult>((resolve) => {
          resolvePower = resolve;
        }),
    );

    const disabledStatus: ModuleStatus = {
      id: "power",
      name: "Power",
      enabled: false,
      health: { state: "disabled" },
    };

    const { rerender } = render(
      <PowerView status={disabledStatus} onEnable={vi.fn()} />,
    );
    expect(screen.getByText("Power module is disabled")).toBeInTheDocument();
    expect(mockCommands.getPowerState).not.toHaveBeenCalled();

    rerender(<PowerView status={runningStatus} onEnable={vi.fn()} />);
    expect(
      screen.getByText("Reading Windows Power Plans and power state..."),
    ).toBeInTheDocument();

    await act(async () => {
      resolvePower({ status: "ok", data: baseSnapshot });
      await Promise.resolve();
    });
    expect(screen.getByText("High performance")).toBeInTheDocument();
  });

  it("highlights custom duration cleanly without a falsely active preset thumb for 45m Keep Awake and shows Custom badge", async () => {
    mockCommands.getPowerState.mockResolvedValueOnce({
      status: "ok",
      data: {
        ...baseSnapshot,
        keepAwake: {
          active: true,
          mode: "timed",
          keepDisplayOn: true,
          durationMinutes: 45,
          startedAt: "2026-12-07T13:00:00Z",
          expiresAt: "2026-12-07T13:45:00Z",
        },
      },
    });

    render(<PowerView status={runningStatus} onEnable={vi.fn()} />);

    await waitFor(() => {
      expect(screen.getByText("Custom (45m)")).toBeInTheDocument();
    });

    const durationGroup = screen.getByRole("group", {
      name: "Keep Awake duration",
    });
    const presetButtons = Array.from(
      durationGroup.querySelectorAll("button"),
    );
    expect(presetButtons).toHaveLength(5);
    for (const btn of presetButtons) {
      expect(btn).toHaveAttribute("aria-pressed", "false");
    }
    // No sliding thumb span should be rendered when value is null.
    expect(
      durationGroup.querySelector('[aria-hidden="true"]'),
    ).not.toBeInTheDocument();
  });

  it("supports PowerPlansSection keyboard arrow navigation across radio group without firing redundant IPC on active plan", async () => {
    mockCommands.getPowerState.mockResolvedValueOnce({
      status: "ok",
      data: baseSnapshot,
    });

    render(<PowerView status={runningStatus} onEnable={vi.fn()} />);

    const balancedRadio = await screen.findByRole("radio", {
      name: /Balanced/i,
    });
    const highPerfRadio = screen.getByRole("radio", {
      name: /High performance/i,
    });

    // Active plan stays enabled with roving tabIndex=0; inactive plan has tabIndex=-1.
    expect(balancedRadio).not.toBeDisabled();
    expect(balancedRadio).toHaveAttribute("tabindex", "0");
    expect(highPerfRadio).toHaveAttribute("tabindex", "-1");

    // Clicking the already-active plan must not fire redundant IPC.
    fireEvent.click(balancedRadio);
    expect(mockCommands.switchPowerPlan).not.toHaveBeenCalled();

    // ArrowDown moves focus to High performance WITHOUT mutating Windows Power Plan.
    act(() => {
      balancedRadio.focus();
    });
    fireEvent.keyDown(balancedRadio, { key: "ArrowDown" });

    expect(highPerfRadio).toHaveFocus();
    expect(mockCommands.switchPowerPlan).not.toHaveBeenCalled();

    // Clicking the focused plan switches once, keeps focus via aria-disabled while IPC is pending, and blocks duplicate activation.
    type PowerResult = { status: "ok"; data: PowerSnapshot };
    let resolvePlanSwitch!: (value: PowerResult) => void;
    mockCommands.switchPowerPlan.mockImplementationOnce(
      () =>
        new Promise<PowerResult>((resolve) => {
          resolvePlanSwitch = resolve;
        }),
    );

    fireEvent.click(highPerfRadio);

    expect(mockCommands.switchPowerPlan).toHaveBeenCalledWith(
      "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c",
    );
    expect(highPerfRadio).toHaveFocus();
    expect(highPerfRadio).toHaveAttribute("aria-disabled", "true");
    expect(highPerfRadio).not.toBeDisabled();
    expect(balancedRadio).toHaveAttribute("aria-disabled", "true");
    expect(balancedRadio).not.toBeDisabled();

    // Clicking another plan while busy must not fire a second switch IPC.
    fireEvent.click(balancedRadio);
    expect(mockCommands.switchPowerPlan).toHaveBeenCalledTimes(1);

    await act(async () => {
      resolvePlanSwitch({
        status: "ok",
        data: {
          ...baseSnapshot,
          activePlanGuid: "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c",
          previousPlanGuid: "381b4222-f694-41f0-9685-ff5bb260df2e",
          previousPlanName: "Balanced",
          plans: [
            { ...baseSnapshot.plans[0]!, isActive: false },
            { ...baseSnapshot.plans[1]!, isActive: true },
          ],
        },
      });
      await Promise.resolve();
    });

    expect(highPerfRadio).toHaveFocus();
    expect(highPerfRadio).not.toHaveAttribute("aria-disabled");
    expect(highPerfRadio).toHaveAttribute("aria-checked", "true");
  });

  it("allows backspacing and upper-clamping Smart Idle numeric inputs and preserves drafts when Sleep confirmation is canceled", async () => {
    mockCommands.getPowerState.mockResolvedValueOnce({
      status: "ok",
      data: {
        ...baseSnapshot,
        smartIdle: {
          ...baseSnapshot.smartIdle,
          config: {
            ...baseSnapshot.smartIdle.config,
            action: "sleep",
            enabled: false,
          },
        },
      },
    });

    render(<PowerView status={runningStatus} onEnable={vi.fn()} />);

    const idleInput = await screen.findByLabelText(/Idle minutes/i);
    const cpuInput = screen.getByLabelText(/Max CPU %/i);
    const netInput = screen.getByLabelText(/Max Network KB\/s/i);

    // Backspacing to empty string works cleanly.
    fireEvent.change(idleInput, { target: { value: "" } });
    expect(idleInput).toHaveValue(null);

    // Exceeding upper bounds clamps cleanly on blur (240 / 90 / 100000).
    fireEvent.change(idleInput, { target: { value: "999" } });
    fireEvent.blur(idleInput);
    expect(idleInput).toHaveValue(240);

    fireEvent.change(cpuInput, { target: { value: "150" } });
    fireEvent.blur(cpuInput);
    expect(cpuInput).toHaveValue(90);

    fireEvent.change(netInput, { target: { value: "500000" } });
    fireEvent.blur(netInput);
    expect(netInput).toHaveValue(100000);

    // Toggling Smart Idle with Sleep opens confirmation; canceling must preserve edited drafts.
    fireEvent.click(screen.getByRole("switch", { name: "Toggle Smart Idle" }));
    expect(screen.getByText("Enable Smart Idle Sleep?")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    expect(idleInput).toHaveValue(240);
    expect(cpuInput).toHaveValue(90);
    expect(netInput).toHaveValue(100000);
    expect(mockCommands.updateSmartIdle).not.toHaveBeenCalled();
  });

  it("ignores stale getPowerState response after newer powerStateEvent and announces mutation toast", async () => {
    type PowerResult = { status: "ok"; data: PowerSnapshot };
    let resolveInitialLoad!: (value: PowerResult) => void;
    let emitPowerEvent:
      | ((event: { payload: { snapshot: PowerSnapshot } }) => void)
      | undefined;

    mockEvents.powerStateEvent.listen.mockImplementationOnce((cb) => {
      emitPowerEvent = cb;
      return Promise.resolve(() => {});
    });
    mockCommands.getPowerState.mockImplementationOnce(
      () =>
        new Promise<PowerResult>((resolve) => {
          resolveInitialLoad = resolve;
        }),
    );

    render(<PowerView status={runningStatus} onEnable={vi.fn()} />);

    await waitFor(() => {
      expect(emitPowerEvent).toBeDefined();
    });

    const pushedSnapshot: PowerSnapshot = {
      ...baseSnapshot,
      keepAwake: {
        active: true,
        mode: "indefinite",
        keepDisplayOn: true,
        durationMinutes: null,
        startedAt: "2026-12-08T12:00:00Z",
        expiresAt: null,
      },
    };

    // Newer live event arrives before initial getPowerState resolves.
    act(() => {
      emitPowerEvent?.({ payload: { snapshot: pushedSnapshot } });
    });
    expect(
      screen.getByRole("switch", { name: "Toggle Keep Awake" }),
    ).toHaveAttribute("aria-checked", "true");

    // Older getPowerState resolves later with active=false -> must not clobber live state.
    await act(async () => {
      resolveInitialLoad({ status: "ok", data: baseSnapshot });
      await Promise.resolve();
    });
    expect(
      screen.getByRole("switch", { name: "Toggle Keep Awake" }),
    ).toHaveAttribute("aria-checked", "true");

    // Stopping Keep Awake surfaces toast feedback in Notifications region.
    mockCommands.stopKeepAwake.mockResolvedValueOnce({
      status: "ok",
      data: baseSnapshot,
    });
    fireEvent.click(screen.getByRole("switch", { name: "Toggle Keep Awake" }));
    await waitFor(() => {
      expect(
        screen.getByRole("region", { name: "Notifications" }),
      ).toHaveTextContent("Keep Awake stopped.");
    });
  });

  it("renders Retry Enable wired to onEnable for lifecycle health errors without calling dead refresh", () => {
    const onEnable = vi.fn();
    const { rerender } = render(
      <PowerView
        status={{
          id: "power",
          name: "Power",
          enabled: true,
          health: {
            state: "error",
            code: "module_start_failed",
            message: "Power watcher thread failed to start",
          },
        }}
        onEnable={onEnable}
      />,
    );

    expect(
      screen.getByText("Power watcher thread failed to start"),
    ).toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: "Retry" }),
    ).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Retry Enable" }));
    expect(onEnable).toHaveBeenCalledTimes(1);
    expect(mockCommands.getPowerState).not.toHaveBeenCalled();

    rerender(
      <PowerView
        status={{
          id: "power",
          name: "Power",
          enabled: false,
          health: {
            state: "error",
            code: "module_stop_failed",
            message: "Failed to release Keep Awake handle",
          },
        }}
        onEnable={onEnable}
      />,
    );

    fireEvent.click(screen.getByRole("button", { name: "Retry Enable" }));
    expect(onEnable).toHaveBeenCalledTimes(2);
    expect(mockCommands.getPowerState).not.toHaveBeenCalled();

    rerender(
      <PowerView
        status={{
          id: "power",
          name: "Power",
          enabled: true,
          health: {
            state: "error",
            code: "internal",
            message: "Unhandled internal fault",
          },
        }}
        onEnable={onEnable}
      />,
    );

    expect(
      screen.queryByRole("button", { name: /Retry/i }),
    ).not.toBeInTheDocument();
  });

  it("ignores in-flight mutation completion from a previous session after rapid disable and re-enable", async () => {
    type PowerResult = { status: "ok"; data: PowerSnapshot };
    let resolveSession1Start!: (value: PowerResult) => void;
    let resolveSession2Switch!: (value: PowerResult) => void;

    mockCommands.getPowerState
      .mockResolvedValueOnce({ status: "ok", data: baseSnapshot })
      .mockResolvedValueOnce({ status: "ok", data: baseSnapshot });
    mockCommands.startKeepAwake.mockImplementationOnce(
      () =>
        new Promise<PowerResult>((resolve) => {
          resolveSession1Start = resolve;
        }),
    );
    mockCommands.switchPowerPlan.mockImplementationOnce(
      () =>
        new Promise<PowerResult>((resolve) => {
          resolveSession2Switch = resolve;
        }),
    );

    const disabledStatus: ModuleStatus = {
      id: "power",
      name: "Power",
      enabled: false,
      health: { state: "disabled" },
    };

    const { rerender } = render(
      <PowerView status={runningStatus} onEnable={vi.fn()} />,
    );

    await waitFor(() => {
      expect(screen.getByText("High performance")).toBeInTheDocument();
    });

    // Session 1: initiate Keep Awake mutation (stays in flight).
    fireEvent.click(screen.getByRole("switch", { name: "Toggle Keep Awake" }));
    expect(mockCommands.startKeepAwake).toHaveBeenCalledTimes(1);

    // Rapid disable -> re-enable while session 1 mutation is still pending.
    rerender(<PowerView status={disabledStatus} onEnable={vi.fn()} />);
    rerender(<PowerView status={runningStatus} onEnable={vi.fn()} />);

    const highPerfRadio = await screen.findByRole("radio", {
      name: /High performance/i,
    });

    // Session 2: start a new plan switch mutation (stays pending).
    fireEvent.click(highPerfRadio);
    expect(highPerfRadio).toHaveAttribute("aria-disabled", "true");

    // Session 1's stale startKeepAwake resolves now -> must NOT overwrite session 2 state, emit toast, or clear session 2 busyAction!
    await act(async () => {
      resolveSession1Start({
        status: "ok",
        data: {
          ...baseSnapshot,
          keepAwake: {
            active: true,
            mode: "indefinite",
            keepDisplayOn: true,
            durationMinutes: null,
            startedAt: "2026-12-08T12:00:00Z",
            expiresAt: null,
          },
        },
      });
      await Promise.resolve();
    });

    expect(
      screen.getByRole("switch", { name: "Toggle Keep Awake" }),
    ).toHaveAttribute("aria-checked", "false");
    expect(
      screen.queryByText("Keep Awake enabled indefinitely."),
    ).not.toBeInTheDocument();
    expect(highPerfRadio).toHaveAttribute("aria-disabled", "true");

    // Session 2's own switch resolves cleanly and clears busy state.
    await act(async () => {
      resolveSession2Switch({
        status: "ok",
        data: {
          ...baseSnapshot,
          activePlanGuid: "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c",
          plans: [
            { ...baseSnapshot.plans[0]!, isActive: false },
            { ...baseSnapshot.plans[1]!, isActive: true },
          ],
        },
      });
      await Promise.resolve();
    });

    expect(highPerfRadio).not.toHaveAttribute("aria-disabled");
    expect(highPerfRadio).toHaveAttribute("aria-checked", "true");
  });

  it("polls getPowerTelemetry every 2s while visible, pauses while document.hidden, and resyncs immediately on restore", async () => {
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
      mockCommands.getPowerState.mockResolvedValueOnce({
        status: "ok",
        data: baseSnapshot,
      });

      const { result, unmount } = renderHook(() => usePowerState(true));
      await act(async () => {
        await Promise.resolve();
      });
      expect(result.current.snapshot).not.toBeNull();
      expect(mockCommands.getPowerTelemetry).toHaveBeenCalledTimes(0);

      // Visible: polls at 2s intervals
      await act(async () => {
        await vi.advanceTimersByTimeAsync(2000);
      });
      expect(mockCommands.getPowerTelemetry).toHaveBeenCalledTimes(1);

      await act(async () => {
        await vi.advanceTimersByTimeAsync(2000);
      });
      expect(mockCommands.getPowerTelemetry).toHaveBeenCalledTimes(2);

      // Hidden: pauses polling completely
      visibility = "hidden";
      await act(async () => {
        document.dispatchEvent(new Event("visibilitychange"));
        await vi.advanceTimersByTimeAsync(10_000);
      });
      expect(mockCommands.getPowerTelemetry).toHaveBeenCalledTimes(2);

      // Restored visible: triggers immediate resync
      visibility = "visible";
      await act(async () => {
        document.dispatchEvent(new Event("visibilitychange"));
        await Promise.resolve();
      });
      expect(mockCommands.getPowerTelemetry).toHaveBeenCalledTimes(3);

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

  it("ignores stale getPowerTelemetry response that resolves after a newer Keep Awake mutation", async () => {
    vi.useFakeTimers();
    type TelemetryResult = { status: "ok"; data: PowerTelemetry };
    let resolveStaleTelemetry!: (value: TelemetryResult) => void;

    try {
      mockCommands.getPowerState.mockResolvedValueOnce({
        status: "ok",
        data: {
          ...baseSnapshot,
          sleepLock: {
            available: true,
            systemLock: "external_active",
            displayLock: "clear",
            awayModeExternal: false,
            hasExternalLock: true,
            unavailableReason: null,
          },
        },
      });
      mockCommands.getPowerTelemetry.mockImplementationOnce(
        () =>
          new Promise<TelemetryResult>((resolve) => {
            resolveStaleTelemetry = resolve;
          }),
      );
      mockCommands.startKeepAwake.mockResolvedValueOnce({
        status: "ok",
        data: {
          ...baseSnapshot,
          keepAwake: {
            active: true,
            mode: "indefinite",
            keepDisplayOn: false,
            durationMinutes: null,
            startedAt: "2026-12-11T05:00:00Z",
            expiresAt: null,
          },
          sleepLock: {
            available: true,
            systemLock: "masked_by_caliber",
            displayLock: "clear",
            awayModeExternal: false,
            hasExternalLock: false,
            unavailableReason: null,
          },
        },
      });

      const { result, unmount } = renderHook(() => usePowerState(true));
      await act(async () => {
        await Promise.resolve();
      });

      // Trigger a slow telemetry poll at t=2s
      await act(async () => {
        await vi.advanceTimersByTimeAsync(2000);
      });
      expect(mockCommands.getPowerTelemetry).toHaveBeenCalledTimes(1);

      // Start Keep Awake while telemetry poll is still in flight
      await act(async () => {
        await result.current.startKeepAwake(null, false);
      });
      expect(result.current.snapshot?.sleepLock.systemLock).toBe(
        "masked_by_caliber",
      );

      // Stale telemetry poll resolves later with old external_active -> must be ignored!
      await act(async () => {
        resolveStaleTelemetry({
          status: "ok",
          data: {
            battery: baseSnapshot.battery,
            sleepLock: {
              available: true,
              systemLock: "external_active",
              displayLock: "clear",
              awayModeExternal: false,
              hasExternalLock: true,
              unavailableReason: null,
            },
          },
        });
        await Promise.resolve();
      });

      expect(result.current.snapshot?.sleepLock.systemLock).toBe(
        "masked_by_caliber",
      );
      expect(result.current.snapshot?.sleepLock.hasExternalLock).toBe(false);

      unmount();
    } finally {
      vi.useRealTimers();
    }
  });

  it("hides Battery & Energy section completely on desktops without a battery", async () => {
    mockCommands.getPowerState.mockResolvedValueOnce({
      status: "ok",
      data: baseSnapshot,
    });

    render(<PowerView status={runningStatus} onEnable={vi.fn()} />);

    await waitFor(() => {
      expect(screen.getByText("Keep Awake")).toBeInTheDocument();
    });
    expect(screen.queryByText("Battery & Energy")).not.toBeInTheDocument();
  });

  it("renders live discharging battery wattage, runtime, health/wear, capacity, and cycles on laptops", async () => {
    mockCommands.getPowerState.mockResolvedValueOnce({
      status: "ok",
      data: {
        ...baseSnapshot,
        battery: {
          availability: "ready",
          powerSource: "battery",
          chargeState: "discharging",
          chargePercent: 78,
          powerMw: -11_400,
          estimatedRuntimeSeconds: 15_120,
          designedCapacityMwh: 54_000,
          fullChargedCapacityMwh: 48_200,
          currentCapacityMwh: 37_596,
          healthPercent: 89,
          wearPercent: 11,
          cycleCount: 142,
          voltageMv: 15_400,
          batteryCount: 1,
          capacityRelative: false,
          degradedReason: null,
        },
      },
    });

    const { container } = render(
      <PowerView status={runningStatus} onEnable={vi.fn()} />,
    );

    await waitFor(() => {
      expect(screen.getByText("Battery & Energy")).toBeInTheDocument();
    });
    expect(screen.getByText("78%")).toBeInTheDocument();
    expect(screen.getByText("-11.4 W")).toBeInTheDocument();
    expect(screen.getByText("4h 12m remaining")).toBeInTheDocument();
    expect(screen.getByText("Discharging · On battery")).toBeInTheDocument();
    expect(screen.getByText("89%")).toBeInTheDocument();
    expect(screen.getByText("(11% wear)")).toBeInTheDocument();
    expect(screen.getByText("48.2 / 54.0 Wh")).toBeInTheDocument();
    expect(screen.getByText("142 cycles")).toBeInTheDocument();

    // Zero raw Win32 identifiers in visible copy
    const visibleText = container.textContent ?? "";
    expect(visibleText).not.toContain("IOCTL_BATTERY");
    expect(visibleText).not.toContain("ES_SYSTEM_REQUIRED");
    expect(visibleText).not.toContain("GUID_DEVICE_BATTERY");
    expect(visibleText).not.toContain("CallNtPowerInformation");
  });

  it("renders Plugged in · Not charging conservation mode and Not reported when cycleCount is null", async () => {
    mockCommands.getPowerState.mockResolvedValueOnce({
      status: "ok",
      data: {
        ...baseSnapshot,
        battery: {
          availability: "ready",
          powerSource: "ac",
          chargeState: "plugged_in_not_charging",
          chargePercent: 80,
          powerMw: 0,
          estimatedRuntimeSeconds: null,
          designedCapacityMwh: 54_000,
          fullChargedCapacityMwh: 50_000,
          currentCapacityMwh: 40_000,
          healthPercent: 93,
          wearPercent: 7,
          cycleCount: null,
          voltageMv: 16_200,
          batteryCount: 1,
          capacityRelative: false,
          degradedReason: null,
        },
      },
    });

    render(<PowerView status={runningStatus} onEnable={vi.fn()} />);

    await waitFor(() => {
      expect(screen.getByText("Plugged in · Not charging")).toBeInTheDocument();
    });
    expect(screen.getByText("80%")).toBeInTheDocument();
    expect(screen.getByText("0.0 W")).toBeInTheDocument();
    expect(screen.getByText("Not reported")).toBeInTheDocument();
  });

  it("renders relative-capacity battery cleanly without fabricated watts or Wh", async () => {
    mockCommands.getPowerState.mockResolvedValueOnce({
      status: "ok",
      data: {
        ...baseSnapshot,
        battery: {
          availability: "ready",
          powerSource: "battery",
          chargeState: "discharging",
          chargePercent: 80,
          powerMw: null,
          estimatedRuntimeSeconds: 9_000,
          designedCapacityMwh: null,
          fullChargedCapacityMwh: null,
          currentCapacityMwh: null,
          healthPercent: 85,
          wearPercent: 15,
          cycleCount: 25,
          voltageMv: null,
          batteryCount: 1,
          capacityRelative: true,
          degradedReason: null,
        },
      },
    });

    const { container } = render(
      <PowerView status={runningStatus} onEnable={vi.fn()} />,
    );

    await waitFor(() => {
      expect(screen.getByText("Battery & Energy")).toBeInTheDocument();
    });
    expect(screen.getByText("80%")).toBeInTheDocument();
    expect(screen.getByText("85%")).toBeInTheDocument();
    expect(
      screen.getByText("Detailed wattage not reported by battery firmware"),
    ).toBeInTheDocument();
    expect(container.textContent ?? "").not.toContain("Wh");
  });

  it("renders inline degraded battery banner with basic Windows charge status when IOCTLs fail", async () => {
    mockCommands.getPowerState.mockResolvedValueOnce({
      status: "ok",
      data: {
        ...baseSnapshot,
        battery: {
          availability: "degraded",
          powerSource: "battery",
          chargeState: "discharging",
          chargePercent: 64,
          powerMw: null,
          estimatedRuntimeSeconds: 7_200,
          designedCapacityMwh: null,
          fullChargedCapacityMwh: null,
          currentCapacityMwh: null,
          healthPercent: null,
          wearPercent: null,
          cycleCount: null,
          voltageMv: null,
          batteryCount: 1,
          capacityRelative: false,
          degradedReason:
            "Detailed battery wattage and wear sensors are unavailable on this device; showing basic Windows charge status.",
        },
      },
    });

    render(<PowerView status={runningStatus} onEnable={vi.fn()} />);

    await waitFor(() => {
      expect(screen.getByText("Battery & Energy")).toBeInTheDocument();
    });
    expect(
      screen.getByText(
        "Detailed battery wattage and wear sensors are unavailable on this device; showing basic Windows charge status.",
      ),
    ).toBeInTheDocument();
    expect(screen.getByText("64%")).toBeInTheDocument();
    expect(screen.getByText("Discharging · On battery")).toBeInTheDocument();
    expect(screen.getByText("2h 0m remaining")).toBeInTheDocument();
  });

  it("renders External Sleep Locks states and copies powercfg /requests to clipboard", async () => {
    const writeText = vi.fn().mockResolvedValue(undefined);
    const originalClipboard = navigator.clipboard;
    Object.defineProperty(navigator, "clipboard", {
      configurable: true,
      value: { writeText },
    });

    let emitPowerState: ((payload: { snapshot: PowerSnapshot }) => void) | null =
      null;
    mockEvents.powerStateEvent.listen.mockImplementationOnce(
      async (cb: (event: { payload: { snapshot: PowerSnapshot } }) => void) => {
        emitPowerState = (payload) => cb({ payload });
        return () => {};
      },
    );

    mockCommands.getPowerState.mockResolvedValueOnce({
      status: "ok",
      data: baseSnapshot,
    });

    try {
      render(<PowerView status={runningStatus} onEnable={vi.fn()} />);

      // 1. Clear
      await waitFor(() => {
        expect(screen.getByText("External Sleep Locks")).toBeInTheDocument();
      });
      expect(screen.getByText("None detected")).toBeInTheDocument();

      // 2. ExternalActive (system) + clipboard copy
      await act(async () => {
        emitPowerState?.({
          snapshot: {
            ...baseSnapshot,
            sleepLock: {
              available: true,
              systemLock: "external_active",
              displayLock: "clear",
              awayModeExternal: false,
              hasExternalLock: true,
              unavailableReason: null,
            },
          },
        });
      });
      expect(screen.getByText("System sleep blocked")).toBeInTheDocument();

      const copyBtn = screen.getByRole("button", {
        name: /Copy powercfg \/requests/i,
      });
      await act(async () => {
        fireEvent.click(copyBtn);
        await Promise.resolve();
      });
      expect(writeText).toHaveBeenCalledWith("powercfg /requests");
      expect(screen.getByText("Copied")).toBeInTheDocument();

      // 3. Hybrid (system masked by Caliber, display external)
      await act(async () => {
        emitPowerState?.({
          snapshot: {
            ...baseSnapshot,
            sleepLock: {
              available: true,
              systemLock: "masked_by_caliber",
              displayLock: "external_active",
              awayModeExternal: false,
              hasExternalLock: true,
              unavailableReason: null,
            },
          },
        });
      });
      expect(screen.getByText("Display sleep blocked")).toBeInTheDocument();
      expect(
        screen.getByText(/System lock is held by Caliber Keep Awake/i),
      ).toBeInTheDocument();

      // 4. MaskedByCaliber (no external lock)
      await act(async () => {
        emitPowerState?.({
          snapshot: {
            ...baseSnapshot,
            sleepLock: {
              available: true,
              systemLock: "masked_by_caliber",
              displayLock: "masked_by_caliber",
              awayModeExternal: false,
              hasExternalLock: false,
              unavailableReason: null,
            },
          },
        });
      });
      expect(screen.getByText("Held by Caliber")).toBeInTheDocument();

      // 5. Unavailable
      await act(async () => {
        emitPowerState?.({
          snapshot: {
            ...baseSnapshot,
            sleepLock: {
              available: false,
              systemLock: "clear",
              displayLock: "clear",
              awayModeExternal: false,
              hasExternalLock: false,
              unavailableReason: "Windows did not report sleep-lock state.",
            },
          },
        });
      });
      expect(screen.getByText("Unavailable")).toBeInTheDocument();
      expect(
        screen.getByText("Windows did not report sleep-lock state."),
      ).toBeInTheDocument();
    } finally {
      Object.defineProperty(navigator, "clipboard", {
        configurable: true,
        value: originalClipboard,
      });
    }
  });

  it("toggles Keep display turned on via setKeepAwakeDisplay without resetting active timer", async () => {
    const timedSnapshot: PowerSnapshot = {
      ...baseSnapshot,
      keepAwake: {
        active: true,
        mode: "timed",
        keepDisplayOn: true,
        durationMinutes: 120,
        startedAt: "2026-12-07T13:00:00Z",
        expiresAt: "2026-12-07T15:00:00Z",
      },
    };
    mockCommands.getPowerState.mockResolvedValueOnce({
      status: "ok",
      data: timedSnapshot,
    });
    mockCommands.setKeepAwakeDisplay.mockResolvedValueOnce({
      status: "ok",
      data: {
        ...timedSnapshot,
        keepAwake: {
          ...timedSnapshot.keepAwake,
          keepDisplayOn: false,
        },
      },
    });

    render(<PowerView status={runningStatus} onEnable={vi.fn()} />);
    await waitFor(() => {
      expect(
        screen.getByRole("switch", { name: "Keep display turned on" }),
      ).toBeChecked();
    });

    fireEvent.click(
      screen.getByRole("switch", { name: "Keep display turned on" }),
    );
    await waitFor(() => {
      expect(mockCommands.setKeepAwakeDisplay).toHaveBeenCalledWith(false);
    });
    expect(mockCommands.startKeepAwake).not.toHaveBeenCalled();
    await waitFor(() => {
      expect(
        screen.getAllByText(
          "Display allowed to sleep while Keep Awake is active.",
        ).length,
      ).toBeGreaterThanOrEqual(1);
    });
  });

  it("shows busy state and completion notice when refreshing Power Plans", async () => {
    type PowerResult = { status: "ok"; data: PowerSnapshot };
    let resolveRefresh!: (value: PowerResult) => void;
    mockCommands.getPowerState
      .mockResolvedValueOnce({ status: "ok", data: baseSnapshot })
      .mockImplementationOnce(
        () =>
          new Promise<PowerResult>((resolve) => {
            resolveRefresh = resolve;
          }),
      );

    render(<PowerView status={runningStatus} onEnable={vi.fn()} />);
    await waitFor(() => {
      expect(
        screen.getByRole("button", { name: "Refresh Power Plans" }),
      ).toBeEnabled();
    });

    fireEvent.click(
      screen.getByRole("button", { name: "Refresh Power Plans" }),
    );
    expect(screen.getByText("Refreshing...")).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "Refresh Power Plans" }),
    ).toBeDisabled();

    await act(async () => {
      resolveRefresh({ status: "ok", data: baseSnapshot });
      await Promise.resolve();
    });

    await waitFor(() => {
      expect(
        screen.getAllByText("Power plans refreshed.").length,
      ).toBeGreaterThanOrEqual(1);
    });
  });

  it("keeps unsaved Smart Idle drafts separate from toggle/action, guards dry-run when dirty, and clears stale results on save", async () => {
    mockCommands.getPowerState.mockResolvedValueOnce({
      status: "ok",
      data: baseSnapshot,
    });
    mockCommands.runSmartIdleDryRun.mockResolvedValueOnce({
      status: "ok",
      data: {
        wouldTrigger: false,
        keepAwakeInhibiting: false,
        userIdleSeconds: 10,
        requiredIdleSeconds: 900,
        cpuPercent: null,
        maxCpuPercent: 10,
        netKbps: null,
        maxNetKbps: 50,
        action: "display_off",
        summary: "Waiting for telemetry samples.",
      },
    });
    mockCommands.updateSmartIdle
      .mockResolvedValueOnce({
        status: "ok",
        data: {
          ...baseSnapshot,
          smartIdle: {
            ...baseSnapshot.smartIdle,
            config: { ...baseSnapshot.smartIdle.config, enabled: true },
            phase: { state: "monitoring" },
          },
        },
      })
      .mockResolvedValueOnce({
        status: "ok",
        data: {
          ...baseSnapshot,
          smartIdle: {
            ...baseSnapshot.smartIdle,
            config: {
              ...baseSnapshot.smartIdle.config,
              enabled: true,
              idleMinutes: 25,
            },
            phase: { state: "monitoring" },
          },
        },
      });

    render(<PowerView status={runningStatus} onEnable={vi.fn()} />);
    await waitFor(() => {
      expect(screen.getByLabelText("Idle minutes (1–240)")).toBeInTheDocument();
    });

    // Dry-run renders warming up (not "baseline") inside role="status".
    fireEvent.click(screen.getByRole("button", { name: "Test (Dry Run)" }));
    await waitFor(() => {
      const statusBox = screen.getByText("Waiting for telemetry samples.").closest('[role="status"]');
      expect(statusBox).not.toBeNull();
      expect(statusBox).toHaveTextContent("warming up");
      expect(statusBox).not.toHaveTextContent("baseline");
    });

    // Edit idle minutes without saving -> Dry Run disables with hint.
    const idleInput = screen.getByLabelText("Idle minutes (1–240)");
    fireEvent.change(idleInput, { target: { value: "25" } });
    expect(screen.getByRole("button", { name: "Test (Dry Run)" })).toBeDisabled();
    expect(
      screen.getByText("Save thresholds to test edited values"),
    ).toBeInTheDocument();

    // Toggling Smart Idle enabled must NOT commit the unsaved idleMinutes draft (25).
    fireEvent.click(screen.getByRole("switch", { name: "Toggle Smart Idle" }));
    await waitFor(() => {
      expect(mockCommands.updateSmartIdle).toHaveBeenCalledWith(
        expect.objectContaining({ enabled: true, idleMinutes: 15 }),
      );
    });
    expect(idleInput).toHaveValue(25);

    // Saving thresholds commits 25 and clears stale dry-run output.
    fireEvent.click(screen.getByRole("button", { name: "Save Thresholds" }));
    await waitFor(() => {
      expect(mockCommands.updateSmartIdle).toHaveBeenLastCalledWith(
        expect.objectContaining({ enabled: true, idleMinutes: 25 }),
      );
    });
    expect(
      screen.queryByText("Waiting for telemetry samples."),
    ).not.toBeInTheDocument();
  });

  it("treats a click right after the first snapshot appears as a refresh", async () => {
    mockCommands.getPowerState
      .mockResolvedValueOnce({ status: "ok", data: baseSnapshot })
      .mockImplementationOnce(() => new Promise(() => {}));
    const observer = new MutationObserver(() => {
      const button = screen.queryByRole("button", {
        name: "Refresh Power Plans",
      });
      if (!button) return;
      observer.disconnect();
      button.click();
    });
    observer.observe(document.body, { childList: true, subtree: true });
    render(<PowerView status={runningStatus} onEnable={vi.fn()} />);
    await waitFor(() =>
      expect(mockCommands.getPowerState).toHaveBeenCalledTimes(2),
    );
    await waitFor(() =>
      expect(
        screen.getByRole("button", { name: "Refresh Power Plans" }),
      ).toBeDisabled(),
    );
  });

  it("clears plans_refresh busy state if powerStateEvent arrives mid-refresh", async () => {
    let emitPowerState:
      | ((event: { payload: { snapshot: PowerSnapshot } }) => void)
      | null = null;
    mockEvents.powerStateEvent.listen.mockImplementationOnce(
      async (
        cb: (event: { payload: { snapshot: PowerSnapshot } }) => void,
      ) => {
        emitPowerState = cb;
        return () => {
          emitPowerState = null;
        };
      },
    );

    type PowerResult = { status: "ok"; data: PowerSnapshot };
    let resolveRefresh!: (value: PowerResult) => void;
    mockCommands.getPowerState
      .mockResolvedValueOnce({ status: "ok", data: baseSnapshot })
      .mockImplementationOnce(
        () =>
          new Promise<PowerResult>((resolve) => {
            resolveRefresh = resolve;
          }),
      );

    render(<PowerView status={runningStatus} onEnable={vi.fn()} />);
    await waitFor(() => {
      expect(
        screen.getByRole("button", { name: "Refresh Power Plans" }),
      ).toBeEnabled();
    });

    fireEvent.click(
      screen.getByRole("button", { name: "Refresh Power Plans" }),
    );
    expect(
      screen.getByRole("button", { name: "Refresh Power Plans" }),
    ).toBeDisabled();

    // Event supersedes the in-flight refresh -> must clear busyAction immediately.
    await act(async () => {
      emitPowerState?.({ payload: { snapshot: baseSnapshot } });
    });
    expect(
      screen.getByRole("button", { name: "Refresh Power Plans" }),
    ).toBeEnabled();

    await act(async () => {
      resolveRefresh({ status: "ok", data: baseSnapshot });
      await Promise.resolve();
    });
    expect(
      screen.getByRole("button", { name: "Refresh Power Plans" }),
    ).toBeEnabled();
  });

  it("keeps Keep display turned on switch aligned with persisted state when setKeepAwakeDisplay fails while inactive", async () => {
    mockCommands.getPowerState.mockResolvedValueOnce({
      status: "ok",
      data: baseSnapshot,
    });
    mockCommands.setKeepAwakeDisplay.mockResolvedValueOnce({
      status: "error",
      error: {
        code: "config_io",
        category: "unavailable",
        message: "Failed to save config.",
        detail: null,
        recoverable: true,
      },
    });

    render(<PowerView status={runningStatus} onEnable={vi.fn()} />);
    await waitFor(() => {
      expect(
        screen.getByRole("switch", { name: "Keep display turned on" }),
      ).toBeChecked();
    });

    fireEvent.click(
      screen.getByRole("switch", { name: "Keep display turned on" }),
    );
    await waitFor(() => {
      expect(screen.getByRole("alert")).toHaveTextContent(
        "Failed to save config.",
      );
    });
    expect(
      screen.getByRole("switch", { name: "Keep display turned on" }),
    ).toBeChecked();
  });

  it("expands Keep Awake duration preset control cleanly at narrow widths", async () => {
    mockCommands.getPowerState.mockResolvedValueOnce({
      status: "ok",
      data: baseSnapshot,
    });

    render(<PowerView status={runningStatus} onEnable={vi.fn()} />);
    const durationGroup = await screen.findByRole("group", {
      name: "Keep Awake duration",
    });
    expect(durationGroup.className).toContain("w-full");
    expect(durationGroup.className).toContain("@2xl:w-auto");
  });

  it("renders a layout-matching shimmer skeleton while Power state is loading", async () => {
    type PowerResult = { status: "ok"; data: PowerSnapshot };
    let resolvePower!: (value: PowerResult) => void;
    mockCommands.getPowerState.mockImplementationOnce(
      () =>
        new Promise<PowerResult>((resolve) => {
          resolvePower = resolve;
        }),
    );

    render(<PowerView status={runningStatus} onEnable={vi.fn()} />);

    const skeleton = screen.getByLabelText("Loading power settings");
    expect(skeleton).toHaveAttribute("aria-busy", "true");
    expect(skeleton.querySelectorAll(".caliber-skeleton").length).toBeGreaterThan(
      10,
    );

    await act(async () => {
      resolvePower({ status: "ok", data: baseSnapshot });
      await Promise.resolve();
    });
    expect(screen.queryByLabelText("Loading power settings")).toBeNull();
    expect(screen.getByText("High performance")).toBeInTheDocument();
  });
});
