import { describe, expect, it } from "vitest";
import {
  buildPlotPoints,
  buildTimeRules,
  spreadLabels,
  toAreaPath,
  toLinePath,
} from "./chartGeometry";

const SIZE = { width: 590, height: 200 };

function curveYs(path: string): number[][] {
  // Each cubic segment as [start, control 1, control 2, end] y values.
  const segments: number[][] = [];
  let lastY = Number.NaN;
  for (const [, command, args] of path.matchAll(/([MLC]) ([-\d. ]+)/g)) {
    const numbers = args!.trim().split(" ").map(Number);
    if (command === "C") {
      segments.push([lastY, numbers[1]!, numbers[3]!, numbers[5]!]);
    }
    lastY = numbers.at(-1)!;
  }
  return segments;
}

describe("buildPlotPoints", () => {
  it("puts the newest sample at the right edge and leaves unused slots at the left", () => {
    const points = buildPlotPoints([0, 50, 100], 60, 100, SIZE);
    expect(points.map((p) => p.x)).toEqual([570, 580, 590]);
    expect(points.map((p) => p.y)).toEqual([200, 100, 0]);
  });

  it("drops missing samples, keeps their index, and clamps values to the scale", () => {
    const points = buildPlotPoints([10, null, Number.NaN, 140], 4, 100, SIZE);
    expect(points.map((p) => p.index)).toEqual([0, 3]);
    expect(points[1]).toMatchObject({ y: 0, value: 140 });
  });
});

describe("toLinePath", () => {
  it("passes through every sample and never overshoots the samples it connects", () => {
    const values = [10, 12, 90, 91, 40, 40, 5, 60];
    const points = buildPlotPoints(values, values.length, 100, SIZE);
    const segments = curveYs(toLinePath(points));

    expect(segments).toHaveLength(values.length - 1);
    segments.forEach((ys, i) => {
      const low = Math.min(points[i]!.y, points[i + 1]!.y) - 0.1;
      const high = Math.max(points[i]!.y, points[i + 1]!.y) + 0.1;
      expect(ys[3]).toBeCloseTo(points[i + 1]!.y, 0);
      for (const y of ys) {
        expect(y).toBeGreaterThanOrEqual(low);
        expect(y).toBeLessThanOrEqual(high);
      }
    });
  });

  it("starts a new subpath after a missing sample instead of bridging the gap", () => {
    const points = buildPlotPoints([10, 20, null, 30, 40], 5, 100, SIZE);
    expect(toLinePath(points).match(/M /g)).toHaveLength(2);
    expect(toAreaPath(points, SIZE.height).match(/Z/g)).toHaveLength(2);
  });

  it("draws a lone sample as a visible tick and nothing for an empty series", () => {
    expect(toLinePath(buildPlotPoints([50], 60, 100, SIZE))).toBe(
      "M 584.0 100.0 L 590.0 100.0",
    );
    expect(toLinePath([])).toBe("");
    expect(toAreaPath([], SIZE.height)).toBe("");
  });
});

describe("buildTimeRules", () => {
  it("rules one-second minors and ten-second majors for a one-minute window", () => {
    const rules = buildTimeRules(59, 800);
    expect(rules).toHaveLength(60);
    expect(rules.filter((r) => r.major).map((r) => r.ageSeconds)).toEqual([
      0, 10, 20, 30, 40, 50,
    ]);
    expect(rules[0]).toMatchObject({ fraction: 1, ageSeconds: 0 });
  });

  it("widens the steps for a longer window or a narrow plot", () => {
    expect(
      buildTimeRules(238, 800)
        .filter((r) => r.major)
        .map((r) => r.ageSeconds),
    ).toEqual([0, 30, 60, 90, 120, 150, 180, 210]);
    const narrow = buildTimeRules(59, 200);
    expect(narrow[1]!.ageSeconds).toBeGreaterThan(1);
    expect(buildTimeRules(0, 800)).toEqual([]);
  });
});

describe("spreadLabels", () => {
  it("separates colliding labels, keeps their order, and stays inside the plot", () => {
    const placed = spreadLabels(
      [
        { id: "ram", y: 100 },
        { id: "gpu", y: 98 },
        { id: "cpu", y: 199 },
        { id: "temp", y: 200 },
      ],
      20,
      0,
      200,
    );
    const ordered = ["gpu", "ram", "cpu", "temp"].map((id) => placed.get(id)!);
    for (let i = 1; i < ordered.length; i += 1) {
      expect(ordered[i]! - ordered[i - 1]!).toBeGreaterThanOrEqual(19.9);
    }
    expect(ordered.at(-1)).toBeLessThanOrEqual(200);
    expect(ordered[0]).toBeGreaterThanOrEqual(0);
  });

  it("leaves labels alone when they already have room", () => {
    const placed = spreadLabels(
      [
        { id: "a", y: 10 },
        { id: "b", y: 90 },
      ],
      20,
      0,
      200,
    );
    expect([placed.get("a"), placed.get("b")]).toEqual([10, 90]);
  });
});
