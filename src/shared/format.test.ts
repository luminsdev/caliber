import { describe, expect, it } from "vitest";
import type { BatteryTelemetry } from "@/shared/ipc";
import {
  formatAuditActionLabel,
  formatAuditModuleLabel,
  formatBatteryPaletteBadge,
  formatBatteryRuntime,
  formatBytes,
  formatCapacityWh,
  formatCpuTenths,
  formatDaysAgo,
  formatErrorCodeLabel,
  formatIoRate,
  formatLocalTimestamp,
  formatMemoryKb,
  formatPowerWatts,
  formatTameSummary,
} from "./format";

describe("formatBytes", () => {
  it("handles null, undefined, zero, negative, and non-finite inputs as 0 B", () => {
    expect(formatBytes(null)).toBe("0 B");
    expect(formatBytes(undefined)).toBe("0 B");
    expect(formatBytes(0)).toBe("0 B");
    expect(formatBytes(-128)).toBe("0 B");
    expect(formatBytes(Number.NaN)).toBe("0 B");
    expect(formatBytes(Number.POSITIVE_INFINITY)).toBe("0 B");
  });

  it("scales bytes cleanly across B, KB, MB, GB, and TB", () => {
    expect(formatBytes(512)).toBe("512 B");
    expect(formatBytes(1024)).toBe("1.0 KB");
    expect(formatBytes(52_428_800)).toBe("50.0 MB");
    expect(formatBytes(2 * 1024 ** 3)).toBe("2.0 GB");
    expect(formatBytes(1024 ** 4)).toBe("1.0 TB");
  });
});

describe("formatMemoryKb", () => {
  it("scales KB to MB to GB and formats 100..1023 MB as whole MB", () => {
    expect(formatMemoryKb(512)).toBe("512 KB");
    expect(formatMemoryKb(12_800)).toBe("12.5 MB");
    expect(formatMemoryKb(307_200)).toBe("300 MB");
    expect(formatMemoryKb(4_404_019)).toBe("4.20 GB");
  });

  it("handles zero, negative, and non-finite inputs cleanly", () => {
    expect(formatMemoryKb(0)).toBe("0 KB");
    expect(formatMemoryKb(-50)).toBe("0 KB");
    expect(formatMemoryKb(Number.NaN)).toBe("0 KB");
  });
});

describe("formatCpuTenths", () => {
  it("clamps tenths to 0..1000 and formats to one decimal place", () => {
    expect(formatCpuTenths(0)).toBe("0.0%");
    expect(formatCpuTenths(482)).toBe("48.2%");
    expect(formatCpuTenths(1500)).toBe("100.0%");
    expect(formatCpuTenths(-25)).toBe("0.0%");
    expect(formatCpuTenths(Number.NaN)).toBe("0.0%");
  });
});

describe("formatIoRate", () => {
  it("returns em-dash when cold baseline is not ready and formats B/KB/MB/GB per second when ready", () => {
    expect(formatIoRate(1_048_576, false)).toBe("—");
    expect(formatIoRate(null, false)).toBe("—");
    expect(formatIoRate(null, true)).toBe("0 B/s");
    expect(formatIoRate(undefined, true)).toBe("0 B/s");
    expect(formatIoRate(0, true)).toBe("0 B/s");
    expect(formatIoRate(-5, true)).toBe("0 B/s");
    expect(formatIoRate(Number.NaN, true)).toBe("0 B/s");
    expect(formatIoRate(512, true)).toBe("512 B/s");
    expect(formatIoRate(1536, true)).toBe("1.5 KB/s");
    expect(formatIoRate(10_485_760, true)).toBe("10.0 MB/s");
    expect(formatIoRate(2 * 1024 ** 3, true)).toBe("2.0 GB/s");
  });
});

describe("formatTameSummary", () => {
  it("formats single, group, skipped, and already-in-state summaries without Win32 jargon", () => {
    const singleTame = formatTameSummary(
      {
        targetName: "node.exe",
        tamed: true,
        appliedCount: 1,
        skippedProtectedCount: 0,
        skippedAccessDeniedCount: 0,
        skippedAlreadyInStateCount: 0,
        failedCount: 0,
      },
      3120,
    );
    expect(singleTame).toBe("Enabled Efficiency mode for node.exe (PID 3120).");
    expect(singleTame).not.toContain("EcoQoS");

    const singleUntame = formatTameSummary(
      {
        targetName: "node.exe",
        tamed: false,
        appliedCount: 1,
        skippedProtectedCount: 0,
        skippedAccessDeniedCount: 0,
        skippedAlreadyInStateCount: 0,
        failedCount: 0,
      },
      3120,
    );
    expect(singleUntame).toBe("Restored normal priority for node.exe (PID 3120).");

    const groupTame = formatTameSummary({
      targetName: "chrome.exe",
      tamed: true,
      appliedCount: 12,
      skippedProtectedCount: 1,
      skippedAccessDeniedCount: 1,
      skippedAlreadyInStateCount: 0,
      failedCount: 0,
    });
    expect(groupTame).toBe(
      "Enabled Efficiency mode for 12 chrome.exe processes (2 read-only/protected skipped).",
    );

    const alreadyInState = formatTameSummary({
      targetName: "chrome.exe",
      tamed: true,
      appliedCount: 0,
      skippedProtectedCount: 0,
      skippedAccessDeniedCount: 0,
      skippedAlreadyInStateCount: 5,
      failedCount: 0,
    });
    expect(alreadyInState).toBe(
      "All eligible chrome.exe processes are already in Efficiency mode.",
    );
  });
});

describe("power battery formatters", () => {
  const baseBattery: BatteryTelemetry = {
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
  };

  it("formats signed milliwatts cleanly in standard and compact forms", () => {
    expect(formatPowerWatts(-11_400)).toBe("-11.4 W");
    expect(formatPowerWatts(-11_400, { compact: true })).toBe("-11.4W");
    expect(formatPowerWatts(42_050)).toBe("+42.1 W");
    expect(formatPowerWatts(42_050, { compact: true })).toBe("+42.1W");
    expect(formatPowerWatts(0)).toBe("0.0 W");
    expect(formatPowerWatts(0, { compact: true })).toBe("0.0W");
    expect(formatPowerWatts(null)).toBeNull();
    expect(formatPowerWatts(undefined)).toBeNull();
    expect(formatPowerWatts(Number.NaN)).toBeNull();
  });

  it("formats capacity milliwatt-hours into Wh", () => {
    expect(formatCapacityWh(48_240)).toBe("48.2 Wh");
    expect(formatCapacityWh(54_000)).toBe("54.0 Wh");
    expect(formatCapacityWh(0)).toBeNull();
    expect(formatCapacityWh(null)).toBeNull();
  });

  it("formats remaining discharge runtime in hours and minutes", () => {
    expect(formatBatteryRuntime(15_120)).toBe("4h 12m");
    expect(formatBatteryRuntime(3_600)).toBe("1h 0m");
    expect(formatBatteryRuntime(2_700)).toBe("45m");
    expect(formatBatteryRuntime(40)).toBe("< 1m");
    expect(formatBatteryRuntime(0)).toBeNull();
    expect(formatBatteryRuntime(null)).toBeNull();
  });

  it("formats compact Command Palette battery badges across desktop, DC, charging, conservation, and degraded states", () => {
    expect(
      formatBatteryPaletteBadge({
        ...baseBattery,
        availability: "not_present",
      }),
    ).toBeNull();
    expect(formatBatteryPaletteBadge(baseBattery)).toBe("-11.4W · 78%");
    expect(
      formatBatteryPaletteBadge({
        ...baseBattery,
        powerSource: "ac",
        chargeState: "charging",
        chargePercent: 64,
        powerMw: 42_000,
      }),
    ).toBe("+42.0W · 64%");
    expect(
      formatBatteryPaletteBadge({
        ...baseBattery,
        powerSource: "ac",
        chargeState: "plugged_in_not_charging",
        chargePercent: 80,
        powerMw: 0,
      }),
    ).toBe("80% AC");
    expect(
      formatBatteryPaletteBadge({
        ...baseBattery,
        availability: "degraded",
        powerSource: "battery",
        chargePercent: 64,
        powerMw: null,
      }),
    ).toBe("64%");
  });
});

describe("human-readable timestamp and label formatters", () => {
  it("formats valid ISO timestamps and preserves invalid inputs", () => {
    const formatted = formatLocalTimestamp("2026-12-12T08:00:00Z");
    expect(formatted).not.toBe("2026-12-12T08:00:00Z");
    expect(formatted.length).toBeGreaterThan(5);
    expect(formatLocalTimestamp("not-a-date")).toBe("not-a-date");
  });

  it("says today instead of zero days", () => {
    expect(formatDaysAgo(0)).toBe("today");
    expect(formatDaysAgo(1)).toBe("1d ago");
    expect(formatDaysAgo(1234)).toBe(`${(1234).toLocaleString()}d ago`);
  });

  it("maps error codes, audit modules, and audit actions with .undo and fallback handling", () => {
    expect(formatErrorCodeLabel("permission_denied")).toBe("Permission denied");
    expect(formatErrorCodeLabel("power_api_failed")).toBe("Power API error");
    expect(formatAuditModuleLabel("processes")).toBe("Processes");
    expect(formatAuditModuleLabel("custom_area")).toBe("Custom Area");
    expect(formatAuditActionLabel("power_plan.switch")).toBe(
      "Switch power plan",
    );
    expect(formatAuditActionLabel("power_plan.switch.undo")).toBe(
      "Undo: Switch power plan",
    );
    expect(formatAuditActionLabel("custom_domain.new_action")).toBe(
      "Custom Domain New Action",
    );
  });
});
