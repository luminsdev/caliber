import { describe, expect, it } from "vitest";
import type { PowerSnapshot } from "@/shared/ipc";
import {
  buildPaletteCommands,
  parseDynamicAwakeQuery,
} from "./commandParser";

const sampleSnapshot: PowerSnapshot = {
  keepAwake: {
    active: true,
    mode: "timed",
    keepDisplayOn: true,
    durationMinutes: 120,
    startedAt: "2026-12-07T12:00:00Z",
    expiresAt: "2026-12-07T14:00:00Z",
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
    phase: { state: "paused_by_keep_awake" },
    lastIdleSeconds: null,
    lastCpuPercent: null,
    lastNetKbps: null,
  },
};

describe("commandParser", () => {
  it("parses dynamic awake durations and rejects out-of-range inputs", () => {
    expect(parseDynamicAwakeQuery("awake 45m")).toEqual({
      durationMinutes: 45,
      label: "awake 45m",
      description: "Keep Windows awake for 45m (45 minutes)",
    });

    expect(parseDynamicAwakeQuery("awake 2h")).toEqual({
      durationMinutes: 120,
      label: "awake 2h",
      description: "Keep Windows awake for 2h (120 minutes)",
    });

    expect(parseDynamicAwakeQuery("awake 1.5h")?.durationMinutes).toBe(90);
    expect(parseDynamicAwakeQuery("awake on")?.durationMinutes).toBeNull();
    expect(parseDynamicAwakeQuery("awake 0m")).toBeNull();
    expect(parseDynamicAwakeQuery("awake 30h")).toBeNull();
  });

  it("ranks dynamic awake and active power plan commands cleanly", () => {
    const awakeMatches = buildPaletteCommands("awake 45m", {
      powerEnabled: true,
      powerSnapshot: sampleSnapshot,
    });
    expect(awakeMatches[0]?.label).toBe("awake 45m");
    expect(awakeMatches[0]?.action).toEqual({
      type: "awake_start",
      durationMinutes: 45,
    });

    const planMatches = buildPaletteCommands("power high", {
      powerEnabled: true,
      powerSnapshot: sampleSnapshot,
    });
    expect(planMatches[0]?.action).toEqual({
      type: "power_plan",
      guid: "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c",
      name: "High performance",
    });
    expect(planMatches[0]?.disabled).toBeFalsy();

    // Active Keep Awake exposes `awake off`
    const offMatches = buildPaletteCommands("awake off", {
      powerEnabled: true,
      powerSnapshot: sampleSnapshot,
    });
    expect(offMatches[0]?.action).toEqual({ type: "awake_stop" });
  });

  it("surfaces Enable Power action when power module is disabled", () => {
    const items = buildPaletteCommands("awake", {
      powerEnabled: false,
      powerSnapshot: null,
    });
    expect(items[0]?.action).toEqual({ type: "enable_power" });
  });
});
