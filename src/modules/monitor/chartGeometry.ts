export interface PlotSize {
  width: number;
  height: number;
}

export interface PlotPoint {
  x: number;
  y: number;
  index: number;
  value: number;
  /** Nothing was measured for a while before this sample, so no line leads to it. */
  afterGap: boolean;
}

export interface TimeRule {
  /** Position from the oldest edge (0) to now (1). */
  fraction: number;
  ageSeconds: number;
  major: boolean;
}

export interface EndLabelInput {
  id: string;
  y: number;
}

export interface SampleTimeline {
  /** Seconds from each sample to the newest one. */
  ages: readonly number[];
  spanSeconds: number;
  /** The oldest sample that is still inside the window. */
  firstVisible: number;
}

/** 61 samples span 60 intervals, so the oldest edge lands on a labeled rule. */
export const MONITOR_WINDOW_SAMPLES = 61;

/** Longer than the 5 s between two samples in the tray, shorter than any real sleep. */
const MAX_JOINED_GAP_SECONDS = 15;

const MAJOR_STEPS_SECONDS = [5, 10, 15, 30, 60, 120, 300] as const;
const MAX_MAJOR_INTERVALS = 8;
const MIN_MINOR_SPACING_PX = 7;

/**
 * Places samples by the time they were taken. Their spacing changes with the sample
 * interval, while the window is in the tray, and when the PC sleeps.
 */
export function buildSampleTimeline(
  timestampsMs: readonly (number | null | undefined)[],
  sampleIntervalMs: number,
): SampleTimeline {
  const intervalMs = Math.max(250, sampleIntervalMs);
  const count = timestampsMs.length;
  const spanMs = (Math.max(MONITOR_WINDOW_SAMPLES, count) - 1) * intervalMs;

  const agesMs = new Array<number>(count).fill(0);
  for (let i = count - 2; i >= 0; i -= 1) {
    const step =
      (timestampsMs[i + 1] ?? Number.NaN) - (timestampsMs[i] ?? Number.NaN);
    // No usable time, for example after the clock was set back: assume one interval.
    agesMs[i] = agesMs[i + 1]! + (step > 0 ? step : intervalMs);
  }

  let firstVisible = Math.max(
    0,
    agesMs.findIndex((age) => age <= spanMs),
  );
  // A sample just past the edge keeps the line attached to it when timers run late.
  if (firstVisible > 0 && agesMs[firstVisible - 1]! <= spanMs + intervalMs) {
    firstVisible -= 1;
  }

  return {
    ages: agesMs.map((age) => age / 1000),
    spanSeconds: spanMs / 1000,
    firstVisible,
  };
}

/** Horizontal position from the oldest edge (0) to now (1). */
export function sampleFraction(timeline: SampleTimeline, index: number): number {
  const { ages, spanSeconds } = timeline;
  return Math.max(0, (spanSeconds - (ages[index] ?? 0)) / spanSeconds);
}

/** The visible sample closest to a horizontal position. */
export function nearestSample(
  timeline: SampleTimeline,
  fraction: number,
): number {
  const age = (1 - fraction) * timeline.spanSeconds;
  let nearest = timeline.firstVisible;
  for (let i = nearest + 1; i < timeline.ages.length; i += 1) {
    if (
      Math.abs(timeline.ages[i]! - age) <=
      Math.abs(timeline.ages[nearest]! - age)
    ) {
      nearest = i;
    }
  }
  return nearest;
}

/** The value where the line from a sample past the edge crosses into the window. */
function valueAtEdge(
  value: number,
  next: number | null | undefined,
  timeline: SampleTimeline,
  index: number,
): number {
  const { ages, spanSeconds } = timeline;
  const age = ages[index] ?? 0;
  if (age <= spanSeconds || next == null || !Number.isFinite(next)) return value;
  const step = age - (ages[index + 1] ?? 0);
  return value + ((next - value) * (age - spanSeconds)) / step;
}

export function buildPlotPoints(
  values: readonly (number | null | undefined)[],
  timeline: SampleTimeline,
  maxValue: number,
  size: PlotSize,
): PlotPoint[] {
  const safeMax = maxValue > 0 ? maxValue : 100;
  const points: PlotPoint[] = [];

  for (
    let index = timeline.firstVisible;
    index < values.length;
    index += 1
  ) {
    const value = values[index];
    if (value == null || !Number.isFinite(value)) continue;
    const drawn = valueAtEdge(value, values[index + 1], timeline, index);
    const clamped = Math.min(safeMax, Math.max(0, drawn));
    const previousAge = timeline.ages[index - 1];
    points.push({
      x: sampleFraction(timeline, index) * size.width,
      y: (1 - clamped / safeMax) * size.height,
      index,
      value,
      afterGap:
        previousAge !== undefined &&
        previousAge - timeline.ages[index]! > MAX_JOINED_GAP_SECONDS,
    });
  }
  return points;
}

/** Splits points into runs, so a missing sample or a long pause stays a gap. */
function splitRuns(points: readonly PlotPoint[]): PlotPoint[][] {
  const runs: PlotPoint[][] = [];
  for (const point of points) {
    const run = runs.at(-1);
    const previous = run?.at(-1);
    if (
      run &&
      previous &&
      !point.afterGap &&
      point.index === previous.index + 1
    ) {
      run.push(point);
    } else {
      runs.push([point]);
    }
  }
  return runs;
}

const px = (value: number) => value.toFixed(1);

/**
 * Monotone cubic segments (Fritsch–Butland tangents). The curve passes through every
 * sample and never rises above or falls below the two samples it connects.
 */
function curveThrough(run: readonly PlotPoint[]): string {
  const slopes: number[] = [];
  for (let i = 1; i < run.length; i += 1) {
    const from = run[i - 1]!;
    const to = run[i]!;
    slopes.push(to.x === from.x ? 0 : (to.y - from.y) / (to.x - from.x));
  }

  const tangents = run.map((_, i) => {
    const before = slopes[i - 1];
    const after = slopes[i];
    if (before === undefined) return after ?? 0;
    if (after === undefined) return before;
    return before * after <= 0 ? 0 : (2 * before * after) / (before + after);
  });

  let path = "";
  for (let i = 1; i < run.length; i += 1) {
    const from = run[i - 1]!;
    const to = run[i]!;
    const third = (to.x - from.x) / 3;
    path += ` C ${px(from.x + third)} ${px(from.y + tangents[i - 1]! * third)} ${px(to.x - third)} ${px(to.y - tangents[i]! * third)} ${px(to.x)} ${px(to.y)}`;
  }
  return path;
}

export function toLinePath(points: readonly PlotPoint[]): string {
  return splitRuns(points)
    .map((run) => {
      const first = run[0]!;
      // A lone sample has no segment to draw, so it gets a short tick.
      return run.length === 1
        ? `M ${px(Math.max(0, first.x - 6))} ${px(first.y)} L ${px(first.x)} ${px(first.y)}`
        : `M ${px(first.x)} ${px(first.y)}${curveThrough(run)}`;
    })
    .join(" ");
}

export function toAreaPath(
  points: readonly PlotPoint[],
  baseline: number,
): string {
  const base = px(baseline);
  return splitRuns(points)
    .map((run) => {
      const first = run[0]!;
      const last = run.at(-1)!;
      if (run.length === 1) {
        const left = px(Math.max(0, first.x - 6));
        return `M ${left} ${base} L ${left} ${px(first.y)} L ${px(first.x)} ${px(first.y)} L ${px(first.x)} ${base} Z`;
      }
      return `M ${px(first.x)} ${base} L ${px(first.x)} ${px(first.y)}${curveThrough(run)} L ${px(last.x)} ${base} Z`;
    })
    .join(" ");
}

/** Vertical rules counted back from now. Every major rule carries a time label. */
export function buildTimeRules(spanSeconds: number, width: number): TimeRule[] {
  if (!Number.isFinite(spanSeconds) || spanSeconds <= 0) return [];
  const major =
    MAJOR_STEPS_SECONDS.find(
      (step) => spanSeconds / step <= MAX_MAJOR_INTERVALS,
    ) ?? Math.ceil(spanSeconds / MAX_MAJOR_INTERVALS);
  const minor =
    [major / 10, major / 5, major / 2].find(
      (step) =>
        step >= 1 && (step / spanSeconds) * width >= MIN_MINOR_SPACING_PX,
    ) ?? major;

  const rules: TimeRule[] = [];
  const perMajor = Math.round(major / minor);
  for (let i = 0; i * minor <= spanSeconds; i += 1) {
    const ageSeconds = i * minor;
    rules.push({
      fraction: 1 - ageSeconds / spanSeconds,
      ageSeconds,
      major: i % perMajor === 0,
    });
  }
  return rules;
}

/**
 * Moves labels apart vertically until each has `gap` pixels to itself, keeping their
 * order and staying between `min` and `max`.
 */
export function spreadLabels(
  labels: readonly EndLabelInput[],
  gap: number,
  min: number,
  max: number,
): Map<string, number> {
  const sorted = [...labels].sort((a, b) => a.y - b.y);
  const positions = sorted.map((label) => Math.min(max, Math.max(min, label.y)));

  for (let pass = 0; pass < sorted.length * 2; pass += 1) {
    let moved = false;
    for (let i = 1; i < positions.length; i += 1) {
      const overlap = gap - (positions[i]! - positions[i - 1]!);
      if (overlap <= 0.01) continue;
      positions[i - 1] = Math.max(min, positions[i - 1]! - overlap / 2);
      positions[i] = Math.min(max, positions[i]! + overlap / 2);
      moved = true;
    }
    if (!moved) break;
  }
  // Labels pinned against an edge can still overlap after the symmetric passes.
  for (let i = 1; i < positions.length; i += 1) {
    positions[i] = Math.max(positions[i]!, positions[i - 1]! + gap);
  }
  const overflow = (positions.at(-1) ?? max) - max;
  if (overflow > 0) {
    for (let i = positions.length - 1; i >= 0; i -= 1) {
      const ceiling = i === positions.length - 1 ? max : positions[i + 1]! - gap;
      positions[i] = Math.min(positions[i]!, ceiling);
    }
  }

  return new Map(sorted.map((label, i) => [label.id, positions[i]!]));
}
