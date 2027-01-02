import * as fc from "fast-check";
import { describe, expect, it } from "vitest";
import type { PowerSnapshot } from "@/shared/ipc";
import {
  buildPaletteCommands,
  parseDynamicAwakeQuery,
  parseDynamicCleanQuery,
  parseDynamicLockQuery,
  parseDynamicPortQuery,
  parseDynamicTameQuery,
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

const allEnabledCtx = {
  monitorEnabled: true,
  fpsEnabled: false,
  prometheusEnabled: false,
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

    expect(parseDynamicCleanQuery("clean safe")?.targetId).toBe("safe");
    expect(parseDynamicCleanQuery("clean radar")?.targetId).toBe("radar");
    expect(parseDynamicCleanQuery("clean cargo")?.targetId).toBe("cargo_cache");
    const pnpmClean = parseDynamicCleanQuery("clean pnpm");
    expect(pnpmClean?.targetId).toBe("radar");
    expect(pnpmClean?.description).toContain("Space Radar");
    expect(pnpmClean?.description).toContain("pnpm store prune");
    const uvClean = parseDynamicCleanQuery("clean uv");
    expect(uvClean?.targetId).toBe("radar");
    expect(uvClean?.description).toContain("uv cache prune");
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

    const cleanSafeMatches = buildPaletteCommands("clean safe", allEnabledCtx);
    expect(cleanSafeMatches[0]?.action).toEqual({
      type: "clean_preview",
      targetId: "safe",
      label: "clean safe",
    });

    const cleanPnpmMatches = buildPaletteCommands("clean pnpm", allEnabledCtx);
    expect(cleanPnpmMatches[0]?.action).toEqual({
      type: "clean_preview",
      targetId: "radar",
      label: "clean pnpm",
    });
    expect(cleanPnpmMatches[0]?.description).toContain("Space Radar");
    expect(cleanPnpmMatches[0]?.description).toContain("pnpm store prune");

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
      monitorEnabled: true,
      fpsEnabled: false,
      prometheusEnabled: false,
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
      monitorEnabled: true,
      fpsEnabled: false,
      prometheusEnabled: false,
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
      monitorEnabled: true,
      fpsEnabled: false,
      prometheusEnabled: false,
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

  it("ranks top cpu and top ram/mem/memory commands when Processes is enabled", () => {
    const topCpu = buildPaletteCommands("top cpu", allEnabledCtx)[0];
    expect(topCpu?.id).toBe("processes-top-cpu");
    expect(topCpu?.group).toBe("Processes");
    expect(topCpu?.action).toEqual({
      type: "navigate",
      section: "processes",
      query: "top:cpu",
    });

    for (const q of ["top ram", "top mem", "top memory"]) {
      const topRam = buildPaletteCommands(q, allEnabledCtx)[0];
      expect(topRam?.id).toBe("processes-top-ram");
      expect(topRam?.group).toBe("Processes");
      expect(topRam?.action).toEqual({
        type: "navigate",
        section: "processes",
        query: "top:memory",
      });
    }
  });

  it("surfaces Enable Processes module first for top cpu and top ram when Processes is disabled", () => {
    const disabledProcCtx = {
      ...allEnabledCtx,
      processesEnabled: false,
    };

    expect(buildPaletteCommands("top cpu", disabledProcCtx)[0]?.id).toBe(
      "processes-enable",
    );
    expect(buildPaletteCommands("top ram", disabledProcCtx)[0]?.id).toBe(
      "processes-enable",
    );
    expect(buildPaletteCommands("top memory", disabledProcCtx)[0]?.id).toBe(
      "processes-enable",
    );
  });

  it("builds_fps_and_metrics_commands_when_monitor_enabled_and_enable_prompt_when_disabled", () => {
    const offCtx = {
      ...allEnabledCtx,
      monitorEnabled: true,
      fpsEnabled: false,
      prometheusEnabled: false,
    };

    const fpsOn = buildPaletteCommands("fps on", offCtx)[0];
    expect(fpsOn?.group).toBe("Monitor");
    expect(fpsOn?.icon).toBe("monitor");
    expect(fpsOn?.disabled).toBeFalsy();
    expect(fpsOn?.action).toEqual({ type: "fps_toggle", enabled: true });

    const fpsOff = buildPaletteCommands("fps off", offCtx)[0];
    expect(fpsOff?.group).toBe("Monitor");
    expect(fpsOff?.disabled).toBe(true);
    expect(fpsOff?.action).toEqual({ type: "fps_toggle", enabled: false });

    const metricsOn = buildPaletteCommands("metrics on", offCtx)[0];
    expect(metricsOn?.group).toBe("Monitor");
    expect(metricsOn?.disabled).toBeFalsy();
    expect(metricsOn?.action).toEqual({
      type: "prometheus_toggle",
      enabled: true,
    });

    const metricsOff = buildPaletteCommands("metrics off", offCtx)[0];
    expect(metricsOff?.group).toBe("Monitor");
    expect(metricsOff?.disabled).toBe(true);
    expect(metricsOff?.action).toEqual({
      type: "prometheus_toggle",
      enabled: false,
    });

    const activeCtx = {
      ...allEnabledCtx,
      monitorEnabled: true,
      fpsEnabled: true,
      prometheusEnabled: true,
    };

    const fpsOnWhenActive = buildPaletteCommands("fps on", activeCtx)[0];
    expect(fpsOnWhenActive?.disabled).toBe(true);
    expect(fpsOnWhenActive?.badge).toBe("Active");

    const fpsOffWhenActive = buildPaletteCommands("fps off", activeCtx)[0];
    expect(fpsOffWhenActive?.disabled).toBeFalsy();
    expect(fpsOffWhenActive?.action).toEqual({
      type: "fps_toggle",
      enabled: false,
    });

    const metricsOnWhenActive = buildPaletteCommands("metrics on", activeCtx)[0];
    expect(metricsOnWhenActive?.disabled).toBe(true);
    expect(metricsOnWhenActive?.badge).toBe("Active");

    const metricsOffWhenActive = buildPaletteCommands(
      "metrics off",
      activeCtx,
    )[0];
    expect(metricsOffWhenActive?.disabled).toBeFalsy();
    expect(metricsOffWhenActive?.action).toEqual({
      type: "prometheus_toggle",
      enabled: false,
    });

    const disabledMonitorCtx = {
      ...allEnabledCtx,
      monitorEnabled: false,
      fpsEnabled: false,
      prometheusEnabled: false,
    };

    for (const query of ["fps on", "fps off", "metrics on", "metrics off", "monitor"]) {
      const results = buildPaletteCommands(query, disabledMonitorCtx);
      expect(results[0]?.label).toBe("Enable Monitor module");
      expect(results[0]?.action).toEqual({
        type: "enable_module",
        module: "monitor",
      });
    }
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
      monitorEnabled: true,
      fpsEnabled: false,
      prometheusEnabled: false,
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

function arbCasing(word: string): fc.Arbitrary<string> {
  const lower = word.toLowerCase();
  const upper = word.toUpperCase();
  const title = lower.slice(0, 1).toUpperCase() + lower.slice(1);
  return fc.constantFrom(lower, upper, title);
}

const arbPad = fc.constantFrom("", " ", "  ");
const arbSpace = fc.constantFrom(" ", "  ");
const arbOptionalSpace = fc.constantFrom("", " ");

const arbPortString = fc
  .tuple(fc.integer({ min: 1, max: 65535 }), fc.boolean())
  .map(([port, zeroPad]) => ({
    port,
    text: zeroPad ? String(port).padStart(5, "0") : String(port),
  }));

const arbValidPortOrKillQuery = fc.oneof(
  // :port
  fc
    .tuple(arbPad, arbPortString, arbPad)
    .map(([lead, { port, text }, trail]) => ({
      query: `${lead}:${text}${trail}`,
      expectedPort: port,
    })),
  // port :<N>
  fc
    .tuple(arbPad, arbCasing("port"), arbSpace, arbPortString, arbPad)
    .map(([lead, keyword, sp, { port, text }, trail]) => ({
      query: `${lead}${keyword}${sp}:${text}${trail}`,
      expectedPort: port,
    })),
  // port <N>
  fc
    .tuple(arbPad, arbCasing("port"), arbSpace, arbPortString, arbPad)
    .map(([lead, keyword, sp, { port, text }, trail]) => ({
      query: `${lead}${keyword}${sp}${text}${trail}`,
      expectedPort: port,
    })),
  // kill <pid> (parsed by parseDynamicPortQuery within 1..65535)
  fc
    .tuple(arbPad, arbCasing("kill"), arbSpace, arbPortString, arbPad)
    .map(([lead, keyword, sp, { port, text }, trail]) => ({
      query: `${lead}${keyword}${sp}${text}${trail}`,
      expectedPort: port,
    })),
  // kill :<port>
  fc
    .tuple(arbPad, arbCasing("kill"), arbSpace, arbPortString, arbPad)
    .map(([lead, keyword, sp, { port, text }, trail]) => ({
      query: `${lead}${keyword}${sp}:${text}${trail}`,
      expectedPort: port,
    })),
);

const MINUTE_UNITS = ["m", "min", "mins", "minute", "minutes"] as const;
const HOUR_UNITS = ["h", "hr", "hrs", "hour", "hours"] as const;

const arbValidAwakeQuery = fc.oneof(
  // awake <N><m|min|mins|minute|minutes>
  fc
    .tuple(
      arbPad,
      arbCasing("awake"),
      arbSpace,
      fc.integer({ min: 1, max: 1440 }),
      arbOptionalSpace,
      fc.constantFrom(...MINUTE_UNITS).chain(arbCasing),
      arbPad,
    )
    .map(([lead, kw, sp, mins, gap, unit, trail]) => ({
      query: `${lead}${kw}${sp}${mins}${gap}${unit}${trail}`,
      expectedMinutes: mins as number | null,
    })),
  // awake <N><h|hr|hrs|hour|hours>
  fc
    .tuple(
      arbPad,
      arbCasing("awake"),
      arbSpace,
      fc.integer({ min: 1, max: 24 }),
      arbOptionalSpace,
      fc.constantFrom(...HOUR_UNITS).chain(arbCasing),
      arbPad,
    )
    .map(([lead, kw, sp, hours, gap, unit, trail]) => ({
      query: `${lead}${kw}${sp}${hours}${gap}${unit}${trail}`,
      expectedMinutes: (hours * 60) as number | null,
    })),
  // awake <decimal>h within 1..1440 rounded minutes (0.01h..24.00h)
  fc
    .tuple(
      arbPad,
      arbCasing("awake"),
      arbSpace,
      fc.integer({ min: 1, max: 2400 }),
      fc.boolean(),
      arbOptionalSpace,
      fc.constantFrom(...HOUR_UNITS).chain(arbCasing),
      arbPad,
    )
    .map(([lead, kw, sp, hundredths, singleDecimal, gap, unit, trail]) => {
      const valueStr = singleDecimal
        ? (Math.max(1, Math.round(hundredths / 10)) / 10).toFixed(1)
        : (hundredths / 100).toFixed(2);
      const expectedMinutes = Math.round(Number(valueStr) * 60);
      return {
        query: `${lead}${kw}${sp}${valueStr}${gap}${unit}${trail}`,
        expectedMinutes: expectedMinutes as number | null,
      };
    }),
  // awake on | awake indefinite
  fc
    .tuple(
      arbPad,
      arbCasing("awake"),
      arbSpace,
      fc.constantFrom("on", "indefinite").chain(arbCasing),
      arbPad,
    )
    .map(([lead, kw, sp, mode, trail]) => ({
      query: `${lead}${kw}${sp}${mode}${trail}`,
      expectedMinutes: null as number | null,
    })),
);

const KNOWN_CLEAN_TARGETS: ReadonlyArray<{
  alias: string;
  targetId: string | null;
}> = [
  { alias: "safe", targetId: "safe" },
  { alias: "radar", targetId: "radar" },
  { alias: "cargo", targetId: "cargo_cache" },
  { alias: "pnpm", targetId: "radar" },
  { alias: "npm", targetId: "npm_cache" },
  { alias: "pip", targetId: "pip_cache" },
  { alias: "nuget", targetId: "nuget_cache" },
  { alias: "uv", targetId: "radar" },
  { alias: "temp", targetId: "windows_temp" },
  { alias: "shaders", targetId: "directx_shaders" },
  { alias: "dx", targetId: "directx_shaders" },
  { alias: "all", targetId: null },
];

const arbValidCleanQuery = fc
  .tuple(
    arbPad,
    arbCasing("clean"),
    arbSpace,
    fc.constantFrom(...KNOWN_CLEAN_TARGETS).chain((entry) =>
      arbCasing(entry.alias).map((casedAlias) => ({
        casedAlias,
        alias: entry.alias,
        targetId: entry.targetId,
      })),
    ),
    arbPad,
  )
  .map(([lead, kw, sp, target, trail]) => ({
    query: `${lead}${kw}${sp}${target.casedAlias}${trail}`,
    expectedTargetId: target.targetId,
    expectedLabel: `clean ${target.alias}`,
  }));

describe("commandParser (fast-check properties)", () => {
  it("ranks every valid port/kill dynamic query at index 0 when enabled and surfaces enable_module(processes) when disabled", () => {
    fc.assert(
      fc.property(
        arbValidPortOrKillQuery,
        fc.boolean(),
        fc.boolean(),
        fc.boolean(),
        ({ query, expectedPort }, powerEnabled, hygieneEnabled, withSnapshot) => {
          const parsed = parseDynamicPortQuery(query);
          expect(parsed).not.toBeNull();
          expect(parsed?.port).toBe(expectedPort);

          // All-enabled context: exact inspect_port action at index 0, non-disabled.
          const enabledResults = buildPaletteCommands(query, allEnabledCtx);
          expect(enabledResults.length).toBeGreaterThan(0);
          expect(enabledResults[0]?.disabled).not.toBe(true);
          expect(enabledResults[0]?.action).toEqual({
            type: "inspect_port",
            port: expectedPort,
          });

          // Disabled-module context: top-ranked non-disabled enable_module action for processes.
          const disabledResults = buildPaletteCommands(query, {
            monitorEnabled: true,
            fpsEnabled: false,
            prometheusEnabled: false,
            powerEnabled,
            processesEnabled: false,
            hygieneEnabled,
            powerSnapshot: withSnapshot ? sampleSnapshot : null,
          });
          expect(disabledResults.length).toBeGreaterThan(0);
          expect(disabledResults[0]?.disabled).not.toBe(true);
          expect(disabledResults[0]?.action).toEqual({
            type: "enable_module",
            module: "processes",
          });
        },
      ),
      { numRuns: 150 },
    );
  });

  it("ranks every valid awake dynamic query at index 0 when enabled and surfaces enable_module(power) when disabled", () => {
    fc.assert(
      fc.property(
        arbValidAwakeQuery,
        fc.boolean(),
        fc.boolean(),
        ({ query, expectedMinutes }, processesEnabled, hygieneEnabled) => {
          const parsed = parseDynamicAwakeQuery(query);
          expect(parsed).not.toBeNull();
          expect(parsed?.durationMinutes).toBe(expectedMinutes);

          // All-enabled context: exact awake_start action at index 0, non-disabled.
          const enabledResults = buildPaletteCommands(query, allEnabledCtx);
          expect(enabledResults.length).toBeGreaterThan(0);
          expect(enabledResults[0]?.disabled).not.toBe(true);
          expect(enabledResults[0]?.action).toEqual({
            type: "awake_start",
            durationMinutes: expectedMinutes,
          });

          // Disabled-module context: top-ranked non-disabled enable_module action for power.
          const disabledResults = buildPaletteCommands(query, {
            monitorEnabled: true,
            fpsEnabled: false,
            prometheusEnabled: false,
            powerEnabled: false,
            processesEnabled,
            hygieneEnabled,
            powerSnapshot: null,
          });
          expect(disabledResults.length).toBeGreaterThan(0);
          expect(disabledResults[0]?.disabled).not.toBe(true);
          expect(disabledResults[0]?.action).toEqual({
            type: "enable_module",
            module: "power",
          });
        },
      ),
      { numRuns: 150 },
    );
  });

  it("ranks every valid clean dynamic query at index 0 when enabled and surfaces enable_module(hygiene) when disabled", () => {
    fc.assert(
      fc.property(
        arbValidCleanQuery,
        fc.boolean(),
        fc.boolean(),
        fc.boolean(),
        (
          { query, expectedTargetId, expectedLabel },
          powerEnabled,
          processesEnabled,
          withSnapshot,
        ) => {
          const parsed = parseDynamicCleanQuery(query);
          expect(parsed).not.toBeNull();
          expect(parsed?.targetId).toBe(expectedTargetId);
          expect(parsed?.label).toBe(expectedLabel);

          // All-enabled context: exact clean_preview action at index 0, non-disabled.
          const enabledResults = buildPaletteCommands(query, allEnabledCtx);
          expect(enabledResults.length).toBeGreaterThan(0);
          expect(enabledResults[0]?.disabled).not.toBe(true);
          expect(enabledResults[0]?.action).toEqual({
            type: "clean_preview",
            targetId: expectedTargetId,
            label: expectedLabel,
          });

          // Disabled-module context: top-ranked non-disabled enable_module action for hygiene.
          const disabledResults = buildPaletteCommands(query, {
            monitorEnabled: true,
            fpsEnabled: false,
            prometheusEnabled: false,
            powerEnabled,
            processesEnabled,
            hygieneEnabled: false,
            powerSnapshot: withSnapshot ? sampleSnapshot : null,
          });
          expect(disabledResults.length).toBeGreaterThan(0);
          expect(disabledResults[0]?.disabled).not.toBe(true);
          expect(disabledResults[0]?.action).toEqual({
            type: "enable_module",
            module: "hygiene",
          });
        },
      ),
      { numRuns: 150 },
    );
  });

  it("rejects out-of-range port and Keep Awake duration queries cleanly", () => {
    fc.assert(
      fc.property(
        fc.oneof(fc.constant(0), fc.integer({ min: 65536, max: 999_999 })),
        fc.constantFrom(":", "port ", "port :", "kill ", "kill :"),
        (invalidPort, prefix) => {
          expect(parseDynamicPortQuery(`${prefix}${invalidPort}`)).toBeNull();
        },
      ),
      { numRuns: 100 },
    );

    fc.assert(
      fc.property(
        fc.oneof(
          fc
            .oneof(fc.constant(0), fc.integer({ min: 1441, max: 10_000 }))
            .map((m) => `awake ${m}m`),
          fc
            .oneof(fc.constant(0), fc.integer({ min: 25, max: 500 }))
            .map((h) => `awake ${h}h`),
          // Decimal-hour clamp underflow: 0.001h..0.008h rounds to 0 minutes (< 1)
          fc
            .tuple(
              fc.integer({ min: 1, max: 8 }),
              arbOptionalSpace,
              fc.constantFrom(...HOUR_UNITS).chain(arbCasing),
            )
            .map(
              ([thousandths, gap, unit]) =>
                `awake ${(thousandths / 1000).toFixed(3)}${gap}${unit}`,
            ),
          // Decimal-hour clamp overflow: 24.01h..99.99h rounds to >= 1441 minutes (> 1440)
          fc
            .tuple(
              fc.integer({ min: 2401, max: 9999 }),
              arbOptionalSpace,
              fc.constantFrom(...HOUR_UNITS).chain(arbCasing),
            )
            .map(
              ([hundredths, gap, unit]) =>
                `awake ${(hundredths / 100).toFixed(2)}${gap}${unit}`,
            ),
        ),
        (invalidAwake) => {
          expect(parseDynamicAwakeQuery(invalidAwake)).toBeNull();
        },
      ),
      { numRuns: 150 },
    );
  });

  it("parses dynamic tame/untame/lock queries and surfaces top io and disabled prompts", () => {
    expect(parseDynamicTameQuery("tame chrome")).toEqual({
      query: "chrome",
      tamed: true,
      label: "tame chrome",
      description: "Put chrome processes into Windows Efficiency mode",
    });
    expect(parseDynamicTameQuery("untame Code.exe")).toEqual({
      query: "Code.exe",
      tamed: false,
      label: "untame Code.exe",
      description: "Restore Code.exe processes to normal priority",
    });
    expect(parseDynamicTameQuery("tame   ")).toBeNull();

    expect(parseDynamicLockQuery('lock "C:\\Dev\\My App\\target"')).toEqual({
      path: "C:\\Dev\\My App\\target",
      label: "lock C:\\Dev\\My App\\target",
      description: "Inspect processes holding locks on C:\\Dev\\My App\\target",
    });
    expect(parseDynamicLockQuery("lock   ")).toBeNull();

    const topIo = buildPaletteCommands("top io", allEnabledCtx)[0];
    expect(topIo?.id).toBe("processes-top-io");
    expect(topIo?.action).toEqual({
      type: "navigate",
      section: "processes",
      query: "top:io",
    });

    const quotedLock = buildPaletteCommands(
      'lock "C:\\Dev\\My App\\target"',
      allEnabledCtx,
    )[0];
    expect(quotedLock?.badge).toBe("Inspect");
    expect(quotedLock?.action).toEqual({
      type: "inspect_lock",
      path: "C:\\Dev\\My App\\target",
    });

    const tameCmd = buildPaletteCommands("tame chrome", allEnabledCtx)[0];
    expect(tameCmd?.badge).toBe("Efficiency");
    expect(tameCmd?.action).toEqual({
      type: "tame_process",
      query: "chrome",
      tamed: true,
    });

    const disabledCtx = { ...allEnabledCtx, processesEnabled: false };
    for (const q of ["top io", "tame chrome", "untame chrome", "lock C:\\a"]) {
      const top = buildPaletteCommands(q, disabledCtx)[0];
      expect(top?.id).toBe("processes-enable");
      expect(top?.priorityMatch).toBe(true);
    }
  });

  it("matches battery command with live wattage badge on laptops and omits badge on desktops", () => {
    const laptopCtx = {
      ...allEnabledCtx,
      powerSnapshot: {
        ...sampleSnapshot,
        battery: {
          ...sampleSnapshot.battery,
          availability: "ready" as const,
          powerSource: "battery" as const,
          chargeState: "discharging" as const,
          chargePercent: 78,
          powerMw: -11_400,
          healthPercent: 89,
          wearPercent: 11,
          batteryCount: 1,
        },
      },
    };

    const laptopCmd = buildPaletteCommands("battery", laptopCtx)[0];
    expect(laptopCmd?.id).toBe("power-battery");
    expect(laptopCmd?.label).toBe("battery");
    expect(laptopCmd?.badge).toBe("-11.4W · 78%");
    expect(laptopCmd?.description).toContain("78%");
    expect(laptopCmd?.description).toContain("-11.4 W");
    expect(laptopCmd?.action).toEqual({
      type: "navigate",
      section: "power",
    });

    // Desktop host (`not_present`) omits the battery badge.
    const desktopCmd = buildPaletteCommands("battery", allEnabledCtx)[0];
    expect(desktopCmd?.id).toBe("power-battery");
    expect(desktopCmd?.badge).toBeUndefined();

    // Disabled Power module routes `battery` query to Enable Power module.
    const disabledPowerCtx = { ...allEnabledCtx, powerEnabled: false };
    const enableCmd = buildPaletteCommands("battery", disabledPowerCtx)[0];
    expect(enableCmd?.id).toBe("power-enable");
    expect(enableCmd?.priorityMatch).toBe(true);
  });

  it("ranks mode focus/game/battery/present/off commands with active, idle, and recovered states", () => {
    const idleCtx = {
      ...allEnabledCtx,
      sessionState: {
        status: "idle" as const,
        mode: null,
        startedAt: null,
        knobs: [],
        notice: null,
      },
      sessionProfiles: {
        focus: { tameApps: ["discord", "slack"] },
        game: { tameApps: [] },
        battery: { tameApps: ["spotify"] },
        present: { tameApps: [] },
      },
    };

    const focusCmd = buildPaletteCommands("mode focus", idleCtx)[0];
    expect(focusCmd?.label).toBe("mode focus");
    expect(focusCmd?.group).toBe("Workbench");
    expect(focusCmd?.priorityMatch).toBe(true);
    expect(focusCmd?.disabled).toBeFalsy();
    expect(focusCmd?.description).toContain("2 Efficiency mode apps");
    expect(focusCmd?.action).toEqual({ type: "session_start", mode: "focus" });

    const gameCmd = buildPaletteCommands("mode game", idleCtx)[0];
    expect(gameCmd?.label).toBe("mode game");
    expect(gameCmd?.action).toEqual({ type: "session_start", mode: "game" });

    const batteryCmd = buildPaletteCommands("mode battery", idleCtx)[0];
    expect(batteryCmd?.label).toBe("mode battery");
    expect(batteryCmd?.description).toContain("1 Efficiency mode app");
    expect(batteryCmd?.action).toEqual({
      type: "session_start",
      mode: "battery",
    });

    const presentCmd = buildPaletteCommands("mode present", idleCtx)[0];
    expect(presentCmd?.label).toBe("mode present");
    expect(presentCmd?.action).toEqual({
      type: "session_start",
      mode: "present",
    });

    const idleOffCmd = buildPaletteCommands("mode off", idleCtx)[0];
    expect(idleOffCmd?.label).toBe("mode off");
    expect(idleOffCmd?.disabled).toBe(true);
    expect(idleOffCmd?.badge).toBe("Off");

    // Active Focus session disables mode focus with Active badge and enables mode off.
    const activeCtx = {
      ...idleCtx,
      sessionState: {
        status: "active" as const,
        mode: "focus" as const,
        startedAt: "2026-12-15T12:00:00Z",
        knobs: [],
        notice: null,
      },
    };
    const activeFocus = buildPaletteCommands("mode focus", activeCtx)[0];
    expect(activeFocus?.badge).toBe("Active");
    expect(activeFocus?.disabled).toBe(true);

    const activeOff = buildPaletteCommands("mode off", activeCtx)[0];
    expect(activeOff?.disabled).toBeFalsy();
    expect(activeOff?.badge).toBe("Active");
    expect(activeOff?.description).toContain("Focus");
    expect(activeOff?.action).toEqual({ type: "session_end" });

    // Recovered session enables mode off with Recovered badge and baseline restore copy.
    const recoveredCtx = {
      ...idleCtx,
      sessionState: {
        status: "recovered" as const,
        mode: "game" as const,
        startedAt: "2026-12-15T11:00:00Z",
        knobs: [],
        notice: null,
      },
    };
    const recoveredOff = buildPaletteCommands("mode off", recoveredCtx)[0];
    expect(recoveredOff?.disabled).toBeFalsy();
    expect(recoveredOff?.badge).toBe("Recovered");
    expect(recoveredOff?.description).toContain("baseline");
    expect(recoveredOff?.action).toEqual({ type: "session_end" });
  });

  it("matches_calibrate_and_setup_commands_to_calibration_view", () => {
    const ctx = {
      monitorEnabled: true,
      fpsEnabled: false,
      prometheusEnabled: false,
      powerEnabled: true,
      processesEnabled: true,
      hygieneEnabled: true,
      powerSnapshot: sampleSnapshot,
    };

    const calibrateMatch = buildPaletteCommands("calibrate", ctx)[0];
    expect(calibrateMatch?.label).toBe("System Calibration");
    expect(calibrateMatch?.action).toEqual({
      type: "navigate",
      section: "calibration",
    });

    const setupMatch = buildPaletteCommands("setup", ctx).find(
      (item) => item.id === "open-calibration",
    );
    expect(setupMatch?.label).toBe("System Calibration");
    expect(setupMatch?.action).toEqual({
      type: "navigate",
      section: "calibration",
    });
  });

  it("prevents lock from matching battery and pins active mode off and awake off at top", () => {
    const lockResults = buildPaletteCommands("lock", allEnabledCtx);
    expect(lockResults.some((item) => item.id === "power-battery")).toBe(false);
    expect(lockResults[0]?.id).toBe("hint-lock");

    const browseWithActive = buildPaletteCommands("", {
      ...allEnabledCtx,
      sessionState: {
        status: "active",
        mode: "focus",
        startedAt: "2026-12-15T12:00:00Z",
        knobs: [],
        notice: null,
      },
    });
    expect(browseWithActive[0]?.id).toBe("session-mode-off");
    expect(browseWithActive[0]?.group).toBe("Active");
    expect(browseWithActive[1]?.id).toBe("awake-off");
    expect(browseWithActive[1]?.group).toBe("Active");
    expect(
      browseWithActive.filter((item) => item.id === "awake-off"),
    ).toHaveLength(1);
    expect(
      browseWithActive.filter((item) => item.id === "session-mode-off"),
    ).toHaveLength(1);
  });

  it("surfaces syntax hints for dynamic commands and quit action", () => {
    const browse = buildPaletteCommands("", allEnabledCtx);
    for (const id of [
      "hint-awake",
      "hint-tame",
      "hint-untame",
      "hint-lock",
      "hint-clean",
      "quit-caliber",
    ]) {
      expect(browse.some((item) => item.id === id)).toBe(true);
    }

    const partialClean = buildPaletteCommands("clean xyz", allEnabledCtx);
    expect(partialClean[0]?.id).toBe("hint-clean");
    expect(partialClean[0]?.action).toEqual({
      type: "prefill_query",
      query: "clean ",
    });

    const partialAwake = buildPaletteCommands("awake 45", allEnabledCtx);
    expect(partialAwake[0]?.id).toBe("hint-awake");

    const quitMatches = buildPaletteCommands("quit", allEnabledCtx);
    expect(quitMatches[0]?.action).toEqual({ type: "quit_app" });
  });

  it("falls back to fuzzy matching for typos while rejecting gibberish", () => {
    const typoBattery = buildPaletteCommands("batery", allEnabledCtx);
    expect(typoBattery.some((item) => item.id === "power-battery")).toBe(true);

    const typoSettings = buildPaletteCommands("setings", allEnabledCtx);
    expect(typoSettings.some((item) => item.id === "open-settings")).toBe(true);

    const subseqProcesses = buildPaletteCommands("prcs", allEnabledCtx);
    expect(subseqProcesses.some((item) => item.id === "open-processes")).toBe(
      true,
    );

    expect(buildPaletteCommands("zzzzqqqq", allEnabledCtx)).toEqual([]);
  });
});
