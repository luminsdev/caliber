import { readFileSync } from "node:fs";

// Vitest replaces imported stylesheets with an empty string, so read the files instead.
const css = readFileSync("src/shared/ui/tokens.css", "utf8");
const tauriConfig = readFileSync("src-tauri/tauri.conf.json", "utf8");
const windowsSource = readFileSync("src-tauri/src/runtime/windows.rs", "utf8");
const explorerSource = readFileSync(
  "src/modules/processes/ProcessExplorerTab.tsx",
  "utf8",
);

type Theme = "light" | "dark";
type Rgb = [number, number, number];
type Oklab = [number, number, number];

const THEMES: Theme[] = ["light", "dark"];
const OKLCH = String.raw`oklch\(\s*([\d.]+)\s+([\d.]+)\s+([\d.]+)\s*\)`;

/** Reads a token that is an oklch color, a light-dark() pair, or an alias of another token. */
function token(name: string, theme: Theme): Oklab {
  const value = css.match(new RegExp(`\\n  --${name}:\\s*([^;]+);`))?.[1];
  if (!value) throw new Error(`--${name} is not declared`);

  const alias = value.match(/^var\(--([\w-]+)\)$/)?.[1];
  if (alias) return token(alias, theme);

  const color = [...value.matchAll(new RegExp(OKLCH, "g"))].at(
    theme === "dark" ? -1 : 0,
  );
  if (!color) throw new Error(`--${name} is not an oklch color`);
  const chroma = Number(color[2]);
  const hue = (Number(color[3]) * Math.PI) / 180;
  return [Number(color[1]), chroma * Math.cos(hue), chroma * Math.sin(hue)];
}

/** The same as color-mix(in oklab, a share%, b). */
function mix(a: Oklab, b: Oklab, share: number): Oklab {
  const channel = (i: 0 | 1 | 2) => a[i] * share + b[i] * (1 - share);
  return [channel(0), channel(1), channel(2)];
}

function toRgb([l, a, b]: Oklab): Rgb {
  const L = (l + 0.3963377774 * a + 0.2158037573 * b) ** 3;
  const M = (l - 0.1055613458 * a - 0.0638541728 * b) ** 3;
  const S = (l - 0.0894841775 * a - 1.291485548 * b) ** 3;
  const channel = (linear: number) => {
    const v = Math.min(1, Math.max(0, linear));
    return Math.round(
      255 * (v <= 0.0031308 ? 12.92 * v : 1.055 * v ** (1 / 2.4) - 0.055),
    );
  };
  return [
    channel(4.0767416621 * L - 3.3077115913 * M + 0.2309699292 * S),
    channel(-1.2684380046 * L + 2.6097574011 * M - 0.3413193965 * S),
    channel(-0.0041960863 * L - 0.7034186147 * M + 1.707614701 * S),
  ];
}

function luminance([r, g, b]: Rgb): number {
  const linear = (value: number) => {
    const v = value / 255;
    return v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4;
  };
  return 0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b);
}

function ratio(a: Rgb, b: Rgb): number {
  const x = luminance(a);
  const y = luminance(b);
  return (Math.max(x, y) + 0.05) / (Math.min(x, y) + 0.05);
}

function contrast(a: string, b: string, theme: Theme): number {
  return ratio(toRgb(token(a, theme)), toRgb(token(b, theme)));
}

describe.each(THEMES)("design tokens, %s theme", (theme) => {
  const surfaces = ["chassis", "surface", "group", "surface-raised", "fill"];

  it.each(surfaces)("keeps every ink readable on --%s", (surface) => {
    for (const ink of ["ink-primary", "ink-secondary", "ink-muted"]) {
      expect(contrast(ink, surface, theme), ink).toBeGreaterThanOrEqual(4.5);
    }
  });

  it.each([
    ["primary-on", "primary"],
    ["primary-on", "primary-hover"],
    ["accent-on-solid", "accent-solid"],
    ["accent-on-solid", "accent-solid-hover"],
    ["signal-danger-on-solid", "signal-danger-solid"],
    ["signal-danger-on-solid", "signal-danger-solid-hover"],
  ])("keeps --%s readable on --%s", (ink, fill) => {
    expect(contrast(ink, fill, theme)).toBeGreaterThanOrEqual(4.5);
  });

  it.each(["surface", "group"])("keeps status text readable on --%s", (surface) => {
    for (const tone of ["ok", "info", "warn", "danger"]) {
      expect(
        contrast(`signal-${tone}`, surface, theme),
        tone,
      ).toBeGreaterThanOrEqual(4.5);
    }
  });

  it.each(["cpu", "gpu", "memory", "fps"])(
    "keeps a %s reading readable on the sheet, a group, and the selected row",
    (series) => {
      for (const surface of ["surface", "group", "surface-hover"]) {
        expect(
          contrast(`value-${series}`, surface, theme),
          surface,
        ).toBeGreaterThanOrEqual(4.5);
      }
    },
  );

  it.each(["ok", "info", "warn", "danger"])(
    "keeps the text of a %s status pill readable on its own tint",
    (tone) => {
      const share = css.match(
        /background-color: color-mix\(in oklab, var\(--status-tone\) (\d+)%, transparent\)/,
      )?.[1];
      const ink = token(`signal-${tone}`, theme);
      for (const surface of ["surface", "group", "surface-hover"]) {
        const tint = mix(ink, token(surface, theme), Number(share) / 100);
        expect(ratio(toRgb(ink), toRgb(tint)), surface).toBeGreaterThanOrEqual(
          4.5,
        );
      }
    },
  );

  it("keeps the accent readable where it carries an amount or a port", () => {
    for (const surface of ["surface", "group", "surface-raised"]) {
      expect(contrast("accent", surface, theme), surface).toBeGreaterThanOrEqual(
        4.5,
      );
    }
  });

  it.each(["cpu", "memory"])(
    "keeps a number readable on the strongest %s load tint",
    (series) => {
      const strength = Number(explorerSource.match(/\*\* 0\.7 \* (\d+)\)/)?.[1]);
      const tint = mix(
        token(`series-${series}`, theme),
        token("group", theme),
        strength / 100,
      );
      expect(
        ratio(toRgb(token("ink-primary", theme)), toRgb(tint)),
      ).toBeGreaterThanOrEqual(4.5);
    },
  );

  it.each([
    "focus-ring",
    "accent-solid",
    "border-strong",
    "series-cpu",
    "series-gpu",
    "series-memory",
    "series-fps",
  ])("keeps --%s visible against the sheet and its groups", (mark) => {
    for (const surface of ["surface", "group"]) {
      expect(contrast(mark, surface, theme), surface).toBeGreaterThanOrEqual(3);
    }
  });

  it.each(["cpu", "gpu", "memory", "fps"])(
    "keeps the Mini Mode %s label readable over a black and a white game",
    (series) => {
      const share = css.match(
        new RegExp(
          `--label-${series}: color-mix\\(in oklab, var\\(--series-${series}\\) (\\d+)%, var\\(--ink-primary\\)\\)`,
        ),
      )?.[1];
      const label = toRgb(
        mix(
          token(`series-${series}`, theme),
          token("ink-primary", theme),
          Number(share) / 100,
        ),
      );

      // Click-through mode keeps the pill 88% opaque, the thinnest it gets.
      const pill = toRgb(token("surface", theme));
      for (const game of [0, 255]) {
        const over = (channel: number) =>
          Math.round(channel * 0.88 + game * 0.12);
        const background: Rgb = [over(pill[0]), over(pill[1]), over(pill[2])];
        expect(
          ratio(label, background),
          game === 0 ? "black" : "white",
        ).toBeGreaterThanOrEqual(4.5);
      }
    },
  );
});

describe("window background before the first paint", () => {
  const hex = (rgb: Rgb) =>
    `#${rgb.map((v) => v.toString(16).padStart(2, "0")).join("")}`;

  it("matches --chassis, so the window does not flash another color", () => {
    const dark = toRgb(token("chassis", "dark"));
    const light = toRgb(token("chassis", "light"));

    expect(tauriConfig).toContain(`"backgroundColor": "${hex(dark)}"`);
    expect(windowsSource).toContain(
      `DARK_CHASSIS_COLOR: Color = Color(${dark.join(", ")}, 255)`,
    );
    expect(windowsSource).toContain(
      `LIGHT_CHASSIS_COLOR: Color = Color(${light.join(", ")}, 255)`,
    );
  });
});

describe("button classes", () => {
  const rule = (selector: string) => {
    const body = css.match(
      new RegExp(`\\n  \\.${selector} \\{([\\s\\S]*?)\\n  \\}`),
    )?.[1];
    if (!body) throw new Error(`.${selector} is not declared`);
    return body;
  };

  it.each([
    ["caliber-btn-primary", "primary", "primary-hover", "primary-on"],
    [
      "caliber-btn-danger",
      "signal-danger-solid",
      "signal-danger-solid-hover",
      "signal-danger-on-solid",
    ],
  ])("paints .%s with its checked token pair", (selector, fill, hover, ink) => {
    const body = rule(selector);
    expect(body).toContain(`background-color: var(--${fill});`);
    expect(body).toContain(`background-color: var(--${hover});`);
    expect(body).toContain(`  color: var(--${ink});`);
  });
});
