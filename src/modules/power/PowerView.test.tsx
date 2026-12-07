import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { ModuleStatus, PowerSnapshot } from "@/shared/ipc";

const mockCommands = vi.hoisted(() => ({
  getPowerState: vi.fn(),
  startKeepAwake: vi.fn(),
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
};

describe("PowerView", () => {
  beforeEach(() => {
    vi.clearAllMocks();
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
});
