import { describe, expect, it } from "vitest";
import {
  buildPlotPoints,
  buildSampleTimeline,
  buildTimeRules,
  nearestSample,
  sampleFraction,
  spreadLabels,
  toAreaPath,
  toLinePath,
  type SampleTimeline,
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

/** `count` samples one second apart, in a window with room for `slots` of them. */
function evenly(count: number, slots: number): SampleTimeline {
  return {
    ages: Array.from({ length: count }, (_, i) => count - 1 - i),
    spanSeconds: slots - 1,
    firstVisible: 0,
  };
}

const NOW = 1_765_200_000_000;
/** Timestamps for the given ages in seconds, oldest first. */
const taken = (...ages: number[]) => ages.map((age) => NOW - age * 1000);

describe("buildSampleTimeline", () => {
  it("places samples by their time, so the slow ones from the tray are not squeezed together", () => {
    const ages = Array.from({ length: 61 }, (_, i) => (60 - i) * 5);
    const timeline = buildSampleTimeline(taken(...ages), 1000);

    expect(timeline.spanSeconds).toBe(60);
    expect(timeline.ages.slice(timeline.firstVisible)).toEqual([
      60, 55, 50, 45, 40, 35, 30, 25, 20, 15, 10, 5, 0,
    ]);
    expect(sampleFraction(timeline, 54)).toBe(0.5);
  });

  it("keeps older samples at their distance after the interval changes", () => {
    const timeline = buildSampleTimeline(taken(6, 4, 2, 0.5, 0), 500);
    expect(timeline.spanSeconds).toBe(30);
    expect(timeline.ages).toEqual([6, 4, 2, 0.5, 0]);
  });

  it("keeps one sample just past the edge when timers run late", () => {
    const ages = Array.from({ length: 61 }, (_, i) => (60 - i) * 1.02);
    const timeline = buildSampleTimeline(taken(...ages), 1000);
    expect(timeline.ages[timeline.firstVisible]).toBeCloseTo(60.18, 2);
    expect(sampleFraction(timeline, timeline.firstVisible)).toBe(0);
  });

  it("assumes one interval where the time is missing or the clock was set back", () => {
    expect(buildSampleTimeline([null, null, null], 2000).ages).toEqual([
      4, 2, 0,
    ]);
    expect(
      buildSampleTimeline([NOW, NOW + 1000, NOW - 3_600_000], 1000).ages,
    ).toEqual([2, 1, 0]);
    expect(buildSampleTimeline([], 1000)).toEqual({
      ages: [],
      spanSeconds: 60,
      firstVisible: 0,
    });
  });
});

describe("nearestSample", () => {
  it("finds the sample under the pointer and never one outside the window", () => {
    const timeline = buildSampleTimeline(taken(300, 50, 10, 5, 0), 1000);
    expect(nearestSample(timeline, 1)).toBe(4);
    expect(nearestSample(timeline, 0.9)).toBe(3);
    expect(nearestSample(timeline, 0.75)).toBe(2);
    expect(nearestSample(timeline, 0)).toBe(1);
  });
});

describe("buildPlotPoints", () => {
  it("puts the newest sample at the right edge and leaves unused slots at the left", () => {
    const points = buildPlotPoints([0, 50, 100], evenly(3, 60), 100, SIZE);
    expect(points.map((p) => p.x)).toEqual([570, 580, 590]);
    expect(points.map((p) => p.y)).toEqual([200, 100, 0]);
  });

  it("drops missing samples, keeps their index, and clamps values to the scale", () => {
    const points = buildPlotPoints(
      [10, null, Number.NaN, 140],
      evenly(4, 4),
      100,
      SIZE,
    );
    expect(points.map((p) => p.index)).toEqual([0, 3]);
    expect(points[1]).toMatchObject({ y: 0, value: 140 });
  });
});

describe("a sample just past the edge", () => {
  it("is drawn where its line crosses the edge", () => {
    const timeline: SampleTimeline = {
      ages: [60.5, 59.5, 0],
      spanSeconds: 60,
      firstVisible: 0,
    };
    const points = buildPlotPoints([80, 40, 20], timeline, 100, SIZE);
    expect(points[0]).toMatchObject({ x: 0, value: 80 });
    expect(points[0]!.y).toBeCloseTo(80);
    const alone = buildPlotPoints([80, null, 20], timeline, 100, SIZE);
    expect(alone[0]).toMatchObject({ x: 0, value: 80 });
    expect(alone[0]!.y).toBeCloseTo(40);
  });
});

describe("toLinePath", () => {
  it("passes through every sample and never overshoots the samples it connects", () => {
    const values = [10, 12, 90, 91, 40, 40, 5, 60];
    const points = buildPlotPoints(
      values,
      evenly(values.length, values.length),
      100,
      SIZE,
    );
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
    const points = buildPlotPoints(
      [10, 20, null, 30, 40],
      evenly(5, 5),
      100,
      SIZE,
    );
    expect(toLinePath(points).match(/M /g)).toHaveLength(2);
    expect(toAreaPath(points, SIZE.height).match(/Z/g)).toHaveLength(2);
  });

  it("draws no line across the time the PC was asleep, but joins samples from the tray", () => {
    const values = [10, 20, 30, 40];
    const slept = buildSampleTimeline(taken(42, 41, 1, 0), 1000);
    const tray = buildSampleTimeline(taken(11, 6, 1, 0), 1000);
    const path = (timeline: SampleTimeline) =>
      toLinePath(buildPlotPoints(values, timeline, 100, SIZE));
    expect(path(slept).match(/M /g)).toHaveLength(2);
    expect(path(tray).match(/M /g)).toHaveLength(1);
  });

  it("draws a lone sample as a visible tick and nothing for an empty series", () => {
    expect(toLinePath(buildPlotPoints([50], evenly(1, 60), 100, SIZE))).toBe(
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
