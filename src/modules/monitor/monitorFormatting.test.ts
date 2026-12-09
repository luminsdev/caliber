import fc from "fast-check";
import { describe, expect, it } from "vitest";
import {
  computeFpsPacingVerdict,
  computeSeriesStats,
  formatBytesGb,
  formatClockMhz,
  formatFps,
  formatFrameTimeMs,
  formatFrequencyGhz,
  formatPercent,
  formatRelativeAgeSeconds,
  formatSignedDeltaBytes,
  formatTemperature,
  formatUptime,
  formatWatts,
} from "./monitorFormatting";

describe("monitorFormatting", () => {
  it("formats exact telemetry units and handles nullish or non-finite inputs", () => {
    expect(formatFrequencyGhz(4650)).toBe("4.65 GHz");
    expect(formatFrequencyGhz(0)).toBe("—");
    expect(formatFrequencyGhz(-120)).toBe("—");
    expect(formatFrequencyGhz(null)).toBe("—");
    expect(formatFrequencyGhz(undefined)).toBe("—");
    expect(formatFrequencyGhz(Number.NaN)).toBe("—");
    expect(formatFrequencyGhz(Number.POSITIVE_INFINITY)).toBe("—");

    expect(formatBytesGb(15_032_385_536)).toBe("14.0 GB");
    expect(formatBytesGb(0)).toBe("0.0 GB");
    expect(formatBytesGb(-1)).toBe("—");
    expect(formatBytesGb(null)).toBe("—");
    expect(formatBytesGb(Number.NaN)).toBe("—");
    expect(formatBytesGb(Number.POSITIVE_INFINITY)).toBe("—");

    expect(formatSignedDeltaBytes(0)).toBe("Steady");
    expect(formatSignedDeltaBytes(5 * 1_048_576)).toBe("Steady");
    expect(formatSignedDeltaBytes(256 * 1_048_576)).toBe("+256 MB");
    expect(formatSignedDeltaBytes(-128 * 1_048_576)).toBe("-128 MB");
    expect(formatSignedDeltaBytes(1.5 * 1_073_741_824)).toBe("+1.50 GB");
    expect(formatSignedDeltaBytes(null)).toBe("—");
    expect(formatSignedDeltaBytes(Number.NaN)).toBe("—");

    expect(formatRelativeAgeSeconds(0)).toBe("Now");
    expect(formatRelativeAgeSeconds(18)).toBe("-18s");
    expect(formatRelativeAgeSeconds(60)).toBe("-1m");
    expect(formatRelativeAgeSeconds(75)).toBe("-1m 15s");
    expect(formatRelativeAgeSeconds(null)).toBe("Now");

    expect(formatPercent(42.6)).toBe("43%");
    expect(formatPercent(42.44, 1)).toBe("42.4%");
    expect(formatPercent(-5)).toBe("0%");
    expect(formatPercent(128)).toBe("100%");
    expect(formatPercent(null)).toBe("—");
    expect(formatPercent(undefined)).toBe("—");
    expect(formatPercent(Number.NaN)).toBe("—");
    expect(formatPercent(Number.POSITIVE_INFINITY)).toBe("—");

    expect(formatTemperature(63.4)).toBe("63°C");
    expect(formatTemperature(-0)).toBe("0°C");
    expect(formatTemperature(null)).toBe("—");
    expect(formatTemperature(Number.NaN)).toBe("—");
    expect(formatTemperature(Number.NEGATIVE_INFINITY)).toBe("—");

    expect(formatWatts(65.24)).toBe("65.2 W");
    expect(formatWatts(0)).toBe("0.0 W");
    expect(formatWatts(-3)).toBe("—");
    expect(formatWatts(null)).toBe("—");
    expect(formatWatts(Number.NaN)).toBe("—");

    expect(formatClockMhz(2520.4)).toBe("2520 MHz");
    expect(formatClockMhz(0)).toBe("—");
    expect(formatClockMhz(-50)).toBe("—");
    expect(formatClockMhz(null)).toBe("—");

    expect(formatFps(143.6)).toBe("144 FPS");
    expect(formatFps(0)).toBe("0 FPS");
    expect(formatFps(-1)).toBe("—");
    expect(formatFps(null)).toBe("—");
    expect(formatFps(Number.NaN)).toBe("—");

    expect(formatFrameTimeMs(6.94)).toBe("6.9 ms");
    expect(formatFrameTimeMs(-2)).toBe("—");
    expect(formatFrameTimeMs(null)).toBe("—");
    expect(formatFrameTimeMs(Number.POSITIVE_INFINITY)).toBe("—");

    expect(formatUptime(90_061)).toBe("1d 1h 1m");
    expect(formatUptime(3660)).toBe("1h 1m");
    expect(formatUptime(120)).toBe("2m");
    expect(formatUptime(45)).toBe("45s");
    expect(formatUptime(0)).toBe("0s");
    expect(formatUptime(-10)).toBe("—");
    expect(formatUptime(null)).toBe("—");
    expect(formatUptime(undefined)).toBe("—");
    expect(formatUptime(Number.NaN)).toBe("—");
    expect(formatUptime(Number.POSITIVE_INFINITY)).toBe("—");
  });

  it("computes series stats and fps pacing verdicts cleanly", () => {
    expect(computeSeriesStats([null, 20, 80, 50, undefined])).toEqual({
      min: 20,
      avg: 50,
      peak: 80,
      peakIndex: 2,
    });
    expect(computeSeriesStats([])).toEqual({
      min: null,
      avg: null,
      peak: null,
      peakIndex: null,
    });

    expect(computeFpsPacingVerdict(120, 96)).toEqual({
      label: "Smooth",
      tone: "ok",
      ratioPercent: 80,
    });
    expect(computeFpsPacingVerdict(120, 72)).toEqual({
      label: "Variable",
      tone: "warn",
      ratioPercent: 60,
    });
    expect(computeFpsPacingVerdict(120, 48)).toEqual({
      label: "Stutter",
      tone: "danger",
      ratioPercent: 40,
    });
    expect(computeFpsPacingVerdict(0, 0)).toBeNull();
    expect(computeFpsPacingVerdict(120, null)).toBeNull();
  });

  it("never returns NaN or Infinity for any arbitrary finite or non-finite number", () => {
    const anyNumberArb = fc.option(
      fc.double({ noNaN: false, noDefaultInfinity: false }),
      { nil: undefined },
    );

    const formatters: Array<(value: number | null | undefined) => string> = [
      formatPercent,
      formatFrequencyGhz,
      formatBytesGb,
      formatSignedDeltaBytes,
      formatRelativeAgeSeconds,
      formatTemperature,
      formatWatts,
      formatClockMhz,
      formatFps,
      formatFrameTimeMs,
      formatUptime,
    ];

    fc.assert(
      fc.property(anyNumberArb, (value) => {
        for (const formatter of formatters) {
          const out = formatter(value);
          expect(out).not.toContain("NaN");
          expect(out).not.toContain("Infinity");
          expect(out.length).toBeGreaterThan(0);
        }
      }),
      { numRuns: 200 },
    );
  });
});
