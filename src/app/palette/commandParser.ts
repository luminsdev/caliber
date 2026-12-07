import type {
  PowerPlan,
  PowerSnapshot,
  ThemeMode,
  WindowLabel,
} from "@/shared/ipc";

export type PaletteAction =
  | { type: "awake_start"; durationMinutes: number | null }
  | { type: "awake_stop" }
  | { type: "power_plan"; guid: string; name: string }
  | { type: "smart_idle_toggle"; enabled: boolean }
  | { type: "smart_idle_dry_run" }
  | { type: "enable_power" }
  | { type: "toggle_window"; label: WindowLabel }
  | { type: "navigate"; section: string }
  | { type: "set_theme"; theme: ThemeMode };

export type PaletteIconKind =
  | "awake"
  | "power"
  | "idle"
  | "mini"
  | "window"
  | "theme"
  | "processes"
  | "hygiene";

export interface PaletteCommandItem {
  id: string;
  label: string;
  description: string;
  keywords: string;
  group: "Power" | "Workbench" | "Upcoming";
  icon: PaletteIconKind;
  badge?: string;
  disabled?: boolean;
  action?: PaletteAction;
}

export interface PaletteContextState {
  powerEnabled: boolean;
  powerSnapshot: PowerSnapshot | null;
}

const PLAN_ALIASES: Record<PowerPlan["kind"], string> = {
  balanced: "power balanced",
  high_performance: "power high",
  power_saver: "power saver",
  ultimate_performance: "power ultimate",
  custom: "power",
};

/**
 * Parses natural Keep Awake duration queries such as:
 * `awake 30m`, `awake 2h`, `awake 90m`, `awake 1.5h`, `awake on`, `awake indefinite`.
 */
export function parseDynamicAwakeQuery(
  rawQuery: string,
): { durationMinutes: number | null; label: string; description: string } | null {
  const normalized = rawQuery.trim().toLowerCase();
  const match = normalized.match(
    /^awake\s+(?:(\d+(?:\.\d+)?)\s*(m|min|mins|minute|minutes|h|hr|hrs|hour|hours)|(on|indefinite))$/,
  );
  if (!match) return null;

  if (match[3]) {
    return {
      durationMinutes: null,
      label: "awake on",
      description: "Keep Windows awake indefinitely until stopped",
    };
  }

  const amount = Number(match[1]);
  const unit = match[2];
  if (!Number.isFinite(amount) || amount <= 0 || !unit) return null;

  const rawMinutes = unit.startsWith("h") ? Math.round(amount * 60) : Math.round(amount);
  if (rawMinutes < 1 || rawMinutes > 1440) return null;

  const pretty =
    rawMinutes % 60 === 0 && rawMinutes >= 60
      ? `${rawMinutes / 60}h`
      : `${rawMinutes}m`;

  return {
    durationMinutes: rawMinutes,
    label: `awake ${pretty}`,
    description: `Keep Windows awake for ${pretty} (${rawMinutes} minutes)`,
  };
}

export function buildPaletteCommands(
  query: string,
  ctx: PaletteContextState,
): PaletteCommandItem[] {
  const normalized = query.trim().toLowerCase();
  const items: PaletteCommandItem[] = [];

  if (!ctx.powerEnabled) {
    items.push({
      id: "power-enable",
      label: "Enable Power module",
      description:
        "Power is currently disabled (Zero Cost). Enable to use Keep Awake, Power Plans, and Smart Idle.",
      keywords: "power awake idle enable start",
      group: "Power",
      icon: "power",
      badge: "Disabled",
      action: { type: "enable_power" },
    });
  } else {
    const snap = ctx.powerSnapshot;
    const awakeActive = snap?.keepAwake.active ?? false;

    // Dynamic parsed `awake <duration>` command surfaces at the top when matched.
    const dynamicAwake = parseDynamicAwakeQuery(query);
    if (dynamicAwake) {
      items.push({
        id: `awake-dynamic-${dynamicAwake.durationMinutes ?? "indefinite"}`,
        label: dynamicAwake.label,
        description: dynamicAwake.description,
        keywords: `awake keep sleep ${dynamicAwake.label}`,
        group: "Power",
        icon: "awake",
        badge: "Run",
        action: {
          type: "awake_start",
          durationMinutes: dynamicAwake.durationMinutes,
        },
      });
    }

    if (awakeActive) {
      items.push({
        id: "awake-off",
        label: "awake off",
        description: "Stop Keep Awake and restore normal Windows sleep policy",
        keywords: "awake off stop disable sleep",
        group: "Power",
        icon: "awake",
        badge: "Active",
        action: { type: "awake_stop" },
      });
    }

    const presets: Array<{ mins: number | null; cmd: string; desc: string }> = [
      {
        mins: 30,
        cmd: "awake 30m",
        desc: "Keep Windows awake for 30 minutes",
      },
      {
        mins: 120,
        cmd: "awake 2h",
        desc: "Keep Windows awake for 2 hours",
      },
      {
        mins: null,
        cmd: "awake on",
        desc: "Keep Windows awake indefinitely until stopped",
      },
    ];

    for (const preset of presets) {
      if (dynamicAwake && dynamicAwake.durationMinutes === preset.mins) {
        continue;
      }
      items.push({
        id: `awake-preset-${preset.mins ?? "indefinite"}`,
        label: preset.cmd,
        description: preset.desc,
        keywords: `keep awake coffee sleep prevent ${preset.cmd}`,
        group: "Power",
        icon: "awake",
        action: { type: "awake_start", durationMinutes: preset.mins },
      });
    }

    // Installed Windows Power Plans from host snapshot
    const plans = snap?.plans ?? [];
    for (const plan of plans) {
      const alias = PLAN_ALIASES[plan.kind];
      const label =
        plan.kind === "custom" ? `power ${plan.name}` : `${alias} — ${plan.name}`;
      items.push({
        id: `plan-${plan.guid}`,
        label,
        description: plan.isActive
          ? `Currently active Windows Power Plan (${plan.name})`
          : `Switch active Windows Power Plan to ${plan.name}`,
        keywords: `power plan scheme ${alias} ${plan.name.toLowerCase()}`,
        group: "Power",
        icon: "power",
        badge: plan.isActive ? "Active" : undefined,
        disabled: plan.isActive,
        action: { type: "power_plan", guid: plan.guid, name: plan.name },
      });
    }

    const idleEnabled = snap?.smartIdle.config.enabled ?? false;
    items.push({
      id: idleEnabled ? "idle-off" : "idle-on",
      label: idleEnabled ? "idle off" : "idle on",
      description: idleEnabled
        ? "Disable automatic Smart Idle monitoring (zero background threads)"
        : "Enable Smart Idle monitoring with saved thresholds",
      keywords: "smart idle sleep display auto",
      group: "Power",
      icon: "idle",
      badge: idleEnabled ? "On" : "Off",
      action: { type: "smart_idle_toggle", enabled: !idleEnabled },
    });

    items.push({
      id: "idle-test",
      label: "idle test",
      description: "Run Smart Idle dry-run evaluation without sleeping",
      keywords: "smart idle dry run test check",
      group: "Power",
      icon: "idle",
      action: { type: "smart_idle_dry_run" },
    });
  }

  // Workbench & Window Navigation
  items.push(
    {
      id: "open-power",
      label: "open power",
      description: "Focus Caliber and navigate to Power & Keep Awake",
      keywords: "open view navigate power awake",
      group: "Workbench",
      icon: "power",
      action: { type: "navigate", section: "power" },
    },
    {
      id: "open-monitor",
      label: "open monitor",
      description: "Focus Caliber and navigate to Hardware & FPS Monitor",
      keywords: "open view navigate monitor cpu gpu fps",
      group: "Workbench",
      icon: "window",
      action: { type: "navigate", section: "monitor" },
    },
    {
      id: "open-audit",
      label: "open audit",
      description: "Focus Caliber and inspect local Action Audit Log",
      keywords: "open view navigate audit log history",
      group: "Workbench",
      icon: "window",
      action: { type: "navigate", section: "audit" },
    },
    {
      id: "open-settings",
      label: "open settings",
      description: "Focus Caliber and open Settings & global hotkeys",
      keywords: "open view navigate settings hotkey theme",
      group: "Workbench",
      icon: "window",
      action: { type: "navigate", section: "settings" },
    },
    {
      id: "toggle-mini",
      label: "mini",
      description: "Show or hide the always-on-top compact Mini Mode overlay",
      keywords: "toggle mini mode overlay compact",
      group: "Workbench",
      icon: "mini",
      action: { type: "toggle_window", label: "mini" },
    },
    {
      id: "toggle-main",
      label: "main",
      description: "Show or hide the primary Caliber desktop workbench window",
      keywords: "toggle main workbench window",
      group: "Workbench",
      icon: "window",
      action: { type: "toggle_window", label: "main" },
    },
    {
      id: "theme-dark",
      label: "theme dark",
      description: "Switch Caliber surfaces to Mineral Basalt dark mode",
      keywords: "theme dark color scheme basalt",
      group: "Workbench",
      icon: "theme",
      action: { type: "set_theme", theme: "dark" },
    },
    {
      id: "theme-light",
      label: "theme light",
      description: "Switch Caliber surfaces to Warm Stone light mode",
      keywords: "theme light color scheme stone",
      group: "Workbench",
      icon: "theme",
      action: { type: "set_theme", theme: "light" },
    },
    {
      id: "theme-system",
      label: "theme system",
      description: "Follow Windows system light/dark color scheme",
      keywords: "theme system auto color scheme",
      group: "Workbench",
      icon: "theme",
      action: { type: "set_theme", theme: "system" },
    },
  );

  // Upcoming Milestone 2 previews (non-executable)
  items.push(
    {
      id: "port-3000",
      label: "port 3000",
      description: "Inspect TCP/UDP owner of port 3000 with guarded termination",
      keywords: "port kill process tcp udp 3000",
      group: "Upcoming",
      icon: "processes",
      badge: "M2",
      disabled: true,
    },
    {
      id: "clean-cargo",
      label: "clean cargo",
      description: "Run dry-run preview on safe local developer cache targets",
      keywords: "clean cache hygiene cargo pnpm temp",
      group: "Upcoming",
      icon: "hygiene",
      badge: "M2",
      disabled: true,
    },
  );

  if (!normalized) {
    return items;
  }

  const tokens = normalized.split(/\s+/).filter(Boolean);
  const scored = items
    .map((item) => {
      const labelLower = item.label.toLowerCase();
      const haystack = `${labelLower} ${item.description.toLowerCase()} ${item.keywords.toLowerCase()}`;
      const matchesAll = tokens.every((tok) => haystack.includes(tok));
      if (!matchesAll) return null;

      let score = 0;
      if (labelLower === normalized) score += 100;
      else if (labelLower.startsWith(normalized)) score += 60;
      else if (labelLower.includes(normalized)) score += 30;
      if (item.disabled) score -= 25;
      return { item, score };
    })
    .filter(
      (entry): entry is { item: PaletteCommandItem; score: number } =>
        entry !== null,
    );

  scored.sort((a, b) => b.score - a.score);
  return scored.map((entry) => entry.item);
}
