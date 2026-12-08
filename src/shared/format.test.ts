import { describe, expect, it } from "vitest";
import { formatBytes, formatCpuTenths, formatMemoryKb } from "./format";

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
