import { describe, expect, it } from "vitest";
import type { PowerSnapshot } from "@/shared/ipc";
import {
  buildPaletteCommands,
  parseDynamicAwakeQuery,
  parseDynamicCleanQuery,
  parseDynamicPortQuery,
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

const allEnabledCtx = {
  powerEnabled: true,
  processesEnabled: true,
  hygieneEnabled: true,
  powerSnapshot: sampleSnapshot,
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

  it("parses dynamic port and dry-run clean queries accurately", () => {
    expect(parseDynamicPortQuery("port 5173")?.port).toBe(5173);
    expect(parseDynamicPortQuery(":8080")?.port).toBe(8080);
    expect(parseDynamicPortQuery("kill 3000")?.port).toBe(3000);
    expect(parseDynamicPortQuery("port 0")).toBeNull();
    expect(parseDynamicPortQuery("port 70000")).toBeNull();

    expect(parseDynamicCleanQuery("clean cargo")?.targetId).toBe("cargo_cache");
    expect(parseDynamicCleanQuery("clean pnpm")?.targetId).toBe("pnpm_store");
    expect(parseDynamicCleanQuery("clean all")?.targetId).toBeNull();
    expect(parseDynamicCleanQuery("clean unknown")).toBeNull();
  });

  it("ranks live Power, Processes, and Hygiene commands cleanly", () => {
    const awakeMatches = buildPaletteCommands("awake 45m", allEnabledCtx);
    expect(awakeMatches[0]?.label).toBe("awake 45m");
    expect(awakeMatches[0]?.action).toEqual({
      type: "awake_start",
      durationMinutes: 45,
    });

    const planMatches = buildPaletteCommands("power high", allEnabledCtx);
    expect(planMatches[0]?.action).toEqual({
      type: "power_plan",
      guid: "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c",
      name: "High performance",
    });

    const offMatches = buildPaletteCommands("awake off", allEnabledCtx);
    expect(offMatches[0]?.action).toEqual({ type: "awake_stop" });

    const portMatches = buildPaletteCommands("port 5173", allEnabledCtx);
    expect(portMatches[0]?.action).toEqual({
      type: "inspect_port",
      port: 5173,
    });
    expect(portMatches[0]?.disabled).toBeFalsy();

    const cleanMatches = buildPaletteCommands("clean cargo", allEnabledCtx);
    expect(cleanMatches[0]?.action).toEqual({
      type: "clean_preview",
      targetId: "cargo_cache",
      label: "clean cargo",
    });

    const startupMatches = buildPaletteCommands("startup", allEnabledCtx);
    expect(startupMatches[0]?.action).toEqual({
      type: "navigate",
      section: "hygiene",
      query: "startup",
    });
  });

  it("surfaces Enable Module actions when modules are disabled", () => {
    const powerItems = buildPaletteCommands("awake", {
      powerEnabled: false,
      processesEnabled: true,
      hygieneEnabled: true,
      powerSnapshot: null,
    });
    expect(powerItems[0]?.action).toEqual({
      type: "enable_module",
      module: "power",
    });

    const portItems = buildPaletteCommands("port 3000", {
      powerEnabled: true,
      processesEnabled: false,
      hygieneEnabled: true,
      powerSnapshot: null,
    });
    expect(portItems[0]?.action).toEqual({
      type: "enable_module",
      module: "processes",
    });

    const cleanItems = buildPaletteCommands("clean cargo", {
      powerEnabled: true,
      processesEnabled: true,
      hygieneEnabled: false,
      powerSnapshot: null,
    });
    expect(cleanItems[0]?.action).toEqual({
      type: "enable_module",
      module: "hygiene",
    });
  });

  it("dynamic queries with shorthand/unit rewrites always match at index 0 when modules are enabled", () => {
    const cases: Array<{
      query: string;
      expectedAction: NonNullable<
        ReturnType<typeof buildPaletteCommands>[number]["action"]
      >;
    }> = [
      { query: ":8080", expectedAction: { type: "inspect_port", port: 8080 } },
      {
        query: "port :5173",
        expectedAction: { type: "inspect_port", port: 5173 },
      },
      {
        query: "kill :3000",
        expectedAction: { type: "inspect_port", port: 3000 },
      },
      {
        query: "port 00080",
        expectedAction: { type: "inspect_port", port: 80 },
      },
      {
        query: "awake 1.5h",
        expectedAction: { type: "awake_start", durationMinutes: 90 },
      },
      {
        query: "awake 60m",
        expectedAction: { type: "awake_start", durationMinutes: 60 },
      },
      {
        query: "awake 120m",
        expectedAction: { type: "awake_start", durationMinutes: 120 },
      },
      {
        query: "awake 2 hours",
        expectedAction: { type: "awake_start", durationMinutes: 120 },
      },
      {
        query: "awake 30 mins",
        expectedAction: { type: "awake_start", durationMinutes: 30 },
      },
      {
        query: "awake 45min",
        expectedAction: { type: "awake_start", durationMinutes: 45 },
      },
    ];

    for (const { query, expectedAction } of cases) {
      const results = buildPaletteCommands(query, allEnabledCtx);
      expect(results.length, `expected matches for "${query}"`).toBeGreaterThan(
        0,
      );
      expect(results[0]?.action, `index 0 mismatch for "${query}"`).toEqual(
        expectedAction,
      );
    }

    const oneMinuteParsed = parseDynamicAwakeQuery("awake 1m");
    expect(oneMinuteParsed).toEqual({
      durationMinutes: 1,
      label: "awake 1m",
      description: "Keep Windows awake for 1m (1 minute)",
    });

    const oneMinuteMatches = buildPaletteCommands("awake 1m", allEnabledCtx);
    expect(oneMinuteMatches[0]?.action).toEqual({
      type: "awake_start",
      durationMinutes: 1,
    });
    expect(oneMinuteMatches[0]?.description).toBe(
      "Keep Windows awake for 1m (1 minute)",
    );
  });

  it("disabled power fallback still surfaces enable action for awake off and power high", () => {
    const disabledPowerCtx = {
      powerEnabled: false,
      processesEnabled: true,
      hygieneEnabled: true,
      powerSnapshot: null,
    };

    for (const query of [
      "awake off",
      "power high",
      "power balanced",
      "power saver",
    ]) {
      const results = buildPaletteCommands(query, disabledPowerCtx);
      expect(results.length, `expected matches for "${query}"`).toBeGreaterThan(
        0,
      );
      expect(results[0]?.action, `index 0 mismatch for "${query}"`).toEqual({
        type: "enable_module",
        module: "power",
      });
    }
  });
});
