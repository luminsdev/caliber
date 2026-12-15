import type {
  MainSection,
  ModuleId,
  PowerPlan,
  PowerSnapshot,
  SessionModeId,
  SessionProfilesConfig,
  SessionState,
  ThemeMode,
  WindowLabel,
} from "@/shared/ipc";
import { formatBatteryPaletteBadge, formatPowerWatts } from "@/shared/format";
import { encodeProcessesTopLink } from "@/shared/navigation";

export type PaletteAction =
  | { type: "session_start"; mode: SessionModeId }
  | { type: "session_end" }
  | { type: "fps_toggle"; enabled: boolean }
  | { type: "prometheus_toggle"; enabled: boolean }
  | { type: "awake_start"; durationMinutes: number | null }
  | { type: "awake_stop" }
  | { type: "power_plan"; guid: string; name: string }
  | { type: "smart_idle_toggle"; enabled: boolean }
  | { type: "smart_idle_dry_run" }
  | { type: "inspect_port"; port: number }
  | { type: "tame_process"; query: string; tamed: boolean }
  | { type: "inspect_lock"; path: string }
  | { type: "clean_preview"; targetId: string | null; label: string }
  | { type: "enable_module"; module: ModuleId }
  | { type: "toggle_window"; label: WindowLabel }
  | { type: "navigate"; section: MainSection; query?: string | null }
  | { type: "set_theme"; theme: ThemeMode };

export type PaletteIconKind =
  | "session"
  | "monitor"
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
  group: "Monitor" | "Power" | "Processes" | "Hygiene" | "Workbench";
  icon: PaletteIconKind;
  badge?: string;
  disabled?: boolean;
  priorityMatch?: boolean;
  action?: PaletteAction;
}

export interface PaletteContextState {
  monitorEnabled: boolean;
  fpsEnabled: boolean;
  prometheusEnabled: boolean;
  powerEnabled: boolean;
  processesEnabled: boolean;
  hygieneEnabled: boolean;
  powerSnapshot: PowerSnapshot | null;
  sessionState?: SessionState | null;
  sessionProfiles?: SessionProfilesConfig | null;
}

const SESSION_MODE_NAMES: Record<SessionModeId, string> = {
  focus: "Focus",
  game: "Game",
  battery: "Battery",
  present: "Presentation",
};

const SESSION_MODE_PRESETS: ReadonlyArray<{
  mode: SessionModeId;
  cmd: string;
  baseDescription: string;
  keywords: string;
}> = [
  {
    mode: "focus",
    cmd: "mode focus",
    baseDescription: "Start Focus session (High Performance, Keep Awake, FPS Off)",
    keywords: "session mode focus work deep performance awake profile",
  },
  {
    mode: "game",
    cmd: "mode game",
    baseDescription: "Start Game session (High Performance, Keep Awake, FPS On)",
    keywords: "session mode game gaming fps performance awake profile",
  },
  {
    mode: "battery",
    cmd: "mode battery",
    baseDescription: "Start Battery session (Power Saver, Keep Awake Off, FPS Off)",
    keywords: "session mode battery saver eco laptop power profile",
  },
  {
    mode: "present",
    cmd: "mode present",
    baseDescription: "Start Presentation session (Keep Awake, FPS Off)",
    keywords: "session mode present presentation meeting screen share awake profile",
  },
];

const PLAN_ALIASES: Record<PowerPlan["kind"], string> = {
  balanced: "power balanced",
  high_performance: "power high",
  power_saver: "power saver",
  ultimate_performance: "power ultimate",
  custom: "power",
};

const CLEAN_TARGET_ALIASES: Record<
  string,
  { id: string | null; name: string; description?: string }
> = {
  safe: {
    id: "safe",
    name: "Safe Cleanup",
    description: "Preview zero-risk Tier 1 caches in Hygiene",
  },
  radar: {
    id: "radar",
    name: "Space Radar",
    description:
      "Inspect heavy folders & tool-managed stores in Hygiene Space Radar",
  },
  pnpm: {
    id: "radar",
    name: "pnpm store",
    description:
      "Inspect pnpm store in Hygiene Space Radar (`pnpm store prune`)",
  },
  cargo: { id: "cargo_cache", name: "Cargo Registry Cache" },
  npm: { id: "npm_cache", name: "npm Cache" },
  pip: { id: "pip_cache", name: "pip Cache" },
  nuget: { id: "nuget_cache", name: "NuGet HTTP Cache" },
  uv: { id: "uv_cache", name: "uv cache" },
  temp: { id: "windows_temp", name: "Windows User Temp" },
  shaders: { id: "directx_shaders", name: "DirectX Shader Cache" },
  dx: { id: "directx_shaders", name: "DirectX Shader Cache" },
  all: { id: null, name: "all verified caches" },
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

  const rawMinutes = unit.startsWith("h")
    ? Math.round(amount * 60)
    : Math.round(amount);
  if (rawMinutes < 1 || rawMinutes > 1440) return null;

  const pretty =
    rawMinutes % 60 === 0 && rawMinutes >= 60
      ? `${rawMinutes / 60}h`
      : `${rawMinutes}m`;

  const minuteWord = rawMinutes === 1 ? "minute" : "minutes";

  return {
    durationMinutes: rawMinutes,
    label: `awake ${pretty}`,
    description: `Keep Windows awake for ${pretty} (${rawMinutes} ${minuteWord})`,
  };
}

/**
 * Parses port lookup queries such as `port 3000`, `port :5173`, `:8080`, or `kill 3000`.
 */
export function parseDynamicPortQuery(
  rawQuery: string,
): { port: number; label: string; description: string } | null {
  const normalized = rawQuery.trim().toLowerCase();
  const match = normalized.match(/^(?:(?:port|kill)\s+:?|:)(\d{1,5})$/);
  if (!match || !match[1]) return null;

  const port = Number(match[1]);
  if (!Number.isInteger(port) || port < 1 || port > 65535) return null;

  return {
    port,
    label: `port ${port}`,
    description: `Check TCP/UDP owner of port ${port} and open in Processes`,
  };
}

/**
 * Parses dry-run cache clean queries such as `clean safe`, `clean radar`, `clean cargo`, `clean pnpm`, `clean temp`, `clean all`.
 */
export function parseDynamicCleanQuery(
  rawQuery: string,
): { targetId: string | null; label: string; description: string } | null {
  const normalized = rawQuery.trim().toLowerCase();
  const match = normalized.match(/^clean\s+([a-z0-9_-]+)$/);
  if (!match || !match[1]) return null;

  const alias = CLEAN_TARGET_ALIASES[match[1]];
  if (!alias) return null;

  return {
    targetId: alias.id,
    label: `clean ${match[1]}`,
    description:
      alias.description ??
      `Run safe dry-run scan on ${alias.name} in Hygiene (no files deleted automatically)`,
  };
}

/**
 * Parses process Efficiency mode commands such as `tame chrome` or `untame Code.exe`.
 */
export function parseDynamicTameQuery(
  rawQuery: string,
): { query: string; tamed: boolean; label: string; description: string } | null {
  const trimmed = rawQuery.trim();
  const match = trimmed.match(/^(tame|untame)\s+(.+)$/i);
  if (!match || !match[1] || !match[2]) return null;

  const verb = match[1].toLowerCase();
  const target = match[2].trim();
  if (target.length === 0) return null;

  const tamed = verb === "tame";
  return {
    query: target,
    tamed,
    label: `${verb} ${target}`,
    description: tamed
      ? `Put ${target} processes into Windows Efficiency mode`
      : `Restore ${target} processes to normal priority`,
  };
}

/**
 * Parses file/folder lock inspection queries such as `lock C:\Dev\target` or `lock "C:\Dev\My App"`.
 */
export function parseDynamicLockQuery(
  rawQuery: string,
): { path: string; label: string; description: string } | null {
  const trimmed = rawQuery.trim();
  const match = trimmed.match(/^lock\s+(.+)$/i);
  if (!match || !match[1]) return null;

  let path = match[1].trim();
  if (
    path.length >= 2 &&
    ((path.startsWith('"') && path.endsWith('"')) ||
      (path.startsWith("'") && path.endsWith("'")))
  ) {
    path = path.slice(1, -1).trim();
  }
  if (path.length === 0) return null;

  return {
    path,
    label: `lock ${path}`,
    description: `Inspect processes holding locks on ${path}`,
  };
}

export function buildPaletteCommands(
  query: string,
  ctx: PaletteContextState,
): PaletteCommandItem[] {
  const normalized = query.trim().toLowerCase();
  const items: PaletteCommandItem[] = [];

  // --- Monitor ---
  if (!ctx.monitorEnabled) {
    const isMonitorActionQuery = /^(?:fps|metrics|prometheus)\b/.test(
      normalized,
    );
    items.push({
      id: "monitor-enable",
      label: "Enable Monitor module",
      description:
        "Monitor is currently disabled (Zero Cost). Enable to track hardware telemetry, FPS, and Prometheus metrics.",
      keywords:
        "monitor fps metrics prometheus telemetry cpu gpu sensors enable start on off",
      group: "Monitor",
      icon: "monitor",
      badge: "Disabled",
      priorityMatch: isMonitorActionQuery,
      action: { type: "enable_module", module: "monitor" },
    });
  } else {
    items.push(
      {
        id: "fps-on",
        label: "fps on",
        description: ctx.fpsEnabled
          ? "Native FPS tracking is already active"
          : "Enable native FPS and frame-time tracking",
        keywords: "monitor fps frames frametime presentmon rtss enable start on",
        group: "Monitor",
        icon: "monitor",
        badge: ctx.fpsEnabled ? "Active" : undefined,
        disabled: ctx.fpsEnabled,
        action: { type: "fps_toggle", enabled: true },
      },
      {
        id: "fps-off",
        label: "fps off",
        description: !ctx.fpsEnabled
          ? "Native FPS tracking is already off"
          : "Disable native FPS tracking (zero background capture)",
        keywords: "monitor fps frames frametime stop disable off",
        group: "Monitor",
        icon: "monitor",
        badge: !ctx.fpsEnabled ? "Off" : undefined,
        disabled: !ctx.fpsEnabled,
        action: { type: "fps_toggle", enabled: false },
      },
      {
        id: "metrics-on",
        label: "metrics on",
        description: ctx.prometheusEnabled
          ? "Local Prometheus exporter is already active"
          : "Start local Prometheus metrics exporter on 127.0.0.1",
        keywords: "monitor metrics prometheus exporter localhost enable start on",
        group: "Monitor",
        icon: "monitor",
        badge: ctx.prometheusEnabled ? "Active" : undefined,
        disabled: ctx.prometheusEnabled,
        action: { type: "prometheus_toggle", enabled: true },
      },
      {
        id: "metrics-off",
        label: "metrics off",
        description: !ctx.prometheusEnabled
          ? "Local Prometheus exporter is already off"
          : "Stop local Prometheus metrics exporter",
        keywords: "monitor metrics prometheus exporter localhost stop disable off",
        group: "Monitor",
        icon: "monitor",
        badge: !ctx.prometheusEnabled ? "Off" : undefined,
        disabled: !ctx.prometheusEnabled,
        action: { type: "prometheus_toggle", enabled: false },
      },
    );
  }

  // --- Power ---
  if (!ctx.powerEnabled) {
    const dynAwake = parseDynamicAwakeQuery(query);
    const isBatteryQuery = /^battery\b/.test(normalized);
    items.push({
      id: "power-enable",
      label: "Enable Power module",
      description:
        "Power is currently disabled (Zero Cost). Enable to use Keep Awake, Battery telemetry, Power Plans, and Smart Idle.",
      keywords: `power awake idle battery wattage watts wear health cycles energy sleep lock enable start off stop plan high balanced saver ultimate ${dynAwake ? normalized : ""}`,
      group: "Power",
      icon: "power",
      badge: "Disabled",
      priorityMatch: Boolean(dynAwake) || isBatteryQuery,
      action: { type: "enable_module", module: "power" },
    });
  } else {
    const snap = ctx.powerSnapshot;
    const awakeActive = snap?.keepAwake.active ?? false;
    const battery = snap?.battery;
    const batteryBadge = formatBatteryPaletteBadge(battery) ?? undefined;
    const batterySummaryParts: string[] = [];
    if (battery && battery.availability !== "not_present") {
      if (battery.chargePercent !== null) {
        batterySummaryParts.push(`${battery.chargePercent}%`);
      }
      const watts = formatPowerWatts(battery.powerMw);
      if (watts !== null) {
        batterySummaryParts.push(watts);
      }
      if (battery.healthPercent !== null) {
        batterySummaryParts.push(`${battery.healthPercent}% health`);
      }
    }

    items.push({
      id: "power-battery",
      label: "battery",
      description:
        batterySummaryParts.length > 0
          ? `Open Battery & Energy telemetry (${batterySummaryParts.join(" · ")})`
          : "Open Power & Battery telemetry",
      keywords: "battery wattage watts wear health cycles energy sleep lock power",
      group: "Power",
      icon: "power",
      badge: batteryBadge,
      action: { type: "navigate", section: "power" },
    });

    const dynamicAwake = parseDynamicAwakeQuery(query);
    if (dynamicAwake) {
      items.push({
        id: `awake-dynamic-${dynamicAwake.durationMinutes ?? "indefinite"}`,
        label: dynamicAwake.label,
        description: dynamicAwake.description,
        keywords: `awake keep sleep ${dynamicAwake.label} ${normalized}`,
        group: "Power",
        icon: "awake",
        badge: "Run",
        priorityMatch: true,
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

  // --- Processes & Ports ---
  if (!ctx.processesEnabled) {
    const dynPort = parseDynamicPortQuery(query);
    const dynTame = parseDynamicTameQuery(query);
    const dynLock = parseDynamicLockQuery(query);
    const topIntent = /^top\s+(?:cpu|ram|mem|memory|io)\b/.test(normalized);
    const procIntent =
      Boolean(dynPort) || Boolean(dynTame) || Boolean(dynLock) || topIntent;
    items.push({
      id: "processes-enable",
      label: "Enable Processes module",
      description:
        "Processes is currently disabled (Zero Cost). Enable to inspect ports, I/O, file locks, and Efficiency mode.",
      keywords: `port kill process tcp udp processes top cpu ram memory io tame untame efficiency lock file culprit enable start ${procIntent ? normalized : ""}`,
      group: "Processes",
      icon: "processes",
      badge: "Disabled",
      priorityMatch: procIntent,
      action: { type: "enable_module", module: "processes" },
    });
  } else {
    items.push(
      {
        id: "processes-top-cpu",
        label: "top cpu",
        description: "Open Processes ranked by highest CPU usage",
        keywords: "top cpu high processor culprit spike usage processes",
        group: "Processes",
        icon: "processes",
        priorityMatch: /^top\s+cpu\b/.test(normalized),
        action: {
          type: "navigate",
          section: "processes",
          query: encodeProcessesTopLink("cpu"),
        },
      },
      {
        id: "processes-top-ram",
        label: "top ram",
        description: "Open Processes ranked by highest memory usage",
        keywords: "top ram memory high culprit leak usage processes",
        group: "Processes",
        icon: "processes",
        priorityMatch: /^top\s+(?:ram|mem|memory)\b/.test(normalized),
        action: {
          type: "navigate",
          section: "processes",
          query: encodeProcessesTopLink("memory"),
        },
      },
      {
        id: "processes-top-io",
        label: "top io",
        description: "Open Processes ranked by highest I/O activity",
        keywords: "top io disk throughput read write culprit usage processes",
        group: "Processes",
        icon: "processes",
        priorityMatch: /^top\s+io\b/.test(normalized),
        action: {
          type: "navigate",
          section: "processes",
          query: encodeProcessesTopLink("io"),
        },
      },
    );

    const dynamicTame = parseDynamicTameQuery(query);
    if (dynamicTame) {
      items.push({
        id: `tame-dynamic-${dynamicTame.tamed ? "on" : "off"}`,
        label: dynamicTame.label,
        description: dynamicTame.description,
        keywords: `tame untame efficiency throttle process ${dynamicTame.query} ${normalized}`,
        group: "Processes",
        icon: "processes",
        badge: dynamicTame.tamed ? "Efficiency" : "Restore",
        priorityMatch: true,
        action: {
          type: "tame_process",
          query: dynamicTame.query,
          tamed: dynamicTame.tamed,
        },
      });
    }

    const dynamicLock = parseDynamicLockQuery(query);
    if (dynamicLock) {
      items.push({
        id: "lock-dynamic",
        label: dynamicLock.label,
        description: dynamicLock.description,
        keywords: `lock file folder handle inspect processes ${dynamicLock.path} ${normalized}`,
        group: "Processes",
        icon: "processes",
        badge: "Inspect",
        priorityMatch: true,
        action: {
          type: "inspect_lock",
          path: dynamicLock.path,
        },
      });
    }

    const dynamicPort = parseDynamicPortQuery(query);
    if (dynamicPort) {
      items.push({
        id: `port-dynamic-${dynamicPort.port}`,
        label: dynamicPort.label,
        description: dynamicPort.description,
        keywords: `port kill process tcp udp ${dynamicPort.port} ${normalized}`,
        group: "Processes",
        icon: "processes",
        badge: "Inspect",
        priorityMatch: true,
        action: { type: "inspect_port", port: dynamicPort.port },
      });
    }

    if (!dynamicPort || dynamicPort.port !== 3000) {
      items.push({
        id: "port-3000",
        label: "port 3000",
        description: "Check TCP/UDP owner of port 3000 and open in Processes",
        keywords: "port kill process tcp udp 3000",
        group: "Processes",
        icon: "processes",
        action: { type: "inspect_port", port: 3000 },
      });
    }
  }

  // --- Hygiene & Startup ---
  if (!ctx.hygieneEnabled) {
    const dynClean = parseDynamicCleanQuery(query);
    items.push({
      id: "hygiene-enable",
      label: "Enable Hygiene module",
      description:
        "Hygiene is currently disabled (Zero Cost). Enable to scan caches and manage Windows Startup.",
      keywords: `clean cache hygiene safe radar cargo pnpm uv temp startup enable start ${dynClean ? normalized : ""}`,
      group: "Hygiene",
      icon: "hygiene",
      badge: "Disabled",
      priorityMatch: Boolean(dynClean),
      action: { type: "enable_module", module: "hygiene" },
    });
  } else {
    const dynamicClean = parseDynamicCleanQuery(query);
    if (dynamicClean) {
      items.push({
        id: `clean-dynamic-${dynamicClean.targetId ?? "all"}`,
        label: dynamicClean.label,
        description: dynamicClean.description,
        keywords: `clean cache hygiene dry run ${dynamicClean.label} ${normalized}`,
        group: "Hygiene",
        icon: "hygiene",
        badge: "Dry Run",
        priorityMatch: true,
        action: {
          type: "clean_preview",
          targetId: dynamicClean.targetId,
          label: dynamicClean.label,
        },
      });
    }

    const cleanPresets: Array<{
      id: string;
      cmd: string;
      targetId: string | null;
      desc: string;
    }> = [
      {
        id: "clean-safe",
        cmd: "clean safe",
        targetId: "safe",
        desc: "Preview zero-risk Tier 1 caches in Hygiene",
      },
      {
        id: "clean-cargo",
        cmd: "clean cargo",
        targetId: "cargo_cache",
        desc: "Run safe dry-run scan on Cargo Registry Cache in Hygiene",
      },
      {
        id: "clean-pnpm",
        cmd: "clean pnpm",
        targetId: "radar",
        desc: "Inspect pnpm store in Hygiene Space Radar (`pnpm store prune`)",
      },
      {
        id: "clean-temp",
        cmd: "clean temp",
        targetId: "windows_temp",
        desc: "Run safe dry-run scan on Windows User Temp in Hygiene",
      },
    ];

    for (const preset of cleanPresets) {
      if (dynamicClean && dynamicClean.label === preset.cmd) continue;
      items.push({
        id: preset.id,
        label: preset.cmd,
        description: preset.desc,
        keywords: `clean cache hygiene dry run ${preset.cmd}`,
        group: "Hygiene",
        icon: "hygiene",
        badge: "Dry Run",
        action: {
          type: "clean_preview",
          targetId: preset.targetId,
          label: preset.cmd,
        },
      });
    }

    items.push({
      id: "open-startup",
      label: "startup",
      description:
        "Open Windows Startup Manager with live Boot-Tax and app controls",
      keywords:
        "startup run keys boot apps boot tax msix windows apps hygiene",
      group: "Hygiene",
      icon: "hygiene",
      action: { type: "navigate", section: "hygiene", query: "startup" },
    });
  }

  // --- Workbench & Window Navigation ---
  const sessionState = ctx.sessionState ?? null;
  const sessionStatus = sessionState?.status ?? "idle";
  const activeSessionMode =
    sessionStatus === "active" ? (sessionState?.mode ?? null) : null;
  const isModeQuery = /^mode\b/.test(normalized);

  for (const preset of SESSION_MODE_PRESETS) {
    const isRunningThisMode = activeSessionMode === preset.mode;
    const configuredApps =
      ctx.sessionProfiles?.[preset.mode]?.tameApps.length ?? 0;
    const appsSuffix =
      configuredApps > 0
        ? ` · ${configuredApps} Efficiency mode ${configuredApps === 1 ? "app" : "apps"}`
        : "";
    items.push({
      id: `session-mode-${preset.mode}`,
      label: preset.cmd,
      description: isRunningThisMode
        ? `${SESSION_MODE_NAMES[preset.mode]} session is currently active`
        : `${preset.baseDescription}${appsSuffix}`,
      keywords: preset.keywords,
      group: "Workbench",
      icon: "session",
      badge: isRunningThisMode ? "Active" : undefined,
      disabled: isRunningThisMode,
      priorityMatch: isModeQuery,
      action: { type: "session_start", mode: preset.mode },
    });
  }

  const modeOffActiveLabel = sessionState?.mode
    ? SESSION_MODE_NAMES[sessionState.mode]
    : "Session";
  items.push({
    id: "session-mode-off",
    label: "mode off",
    description:
      sessionStatus === "active"
        ? `End active ${modeOffActiveLabel} session and restore baseline`
        : sessionStatus === "recovered"
          ? `Restore baseline from interrupted ${modeOffActiveLabel} session`
          : "No active session running",
    keywords: "session mode off end stop restore baseline cancel",
    group: "Workbench",
    icon: "session",
    badge:
      sessionStatus === "active"
        ? "Active"
        : sessionStatus === "recovered"
          ? "Recovered"
          : "Off",
    disabled: sessionStatus === "idle",
    priorityMatch: isModeQuery,
    action: { type: "session_end" },
  });

  items.push(
    {
      id: "open-processes",
      label: "open processes",
      description: "Focus Caliber and navigate to Processes & Ports",
      keywords: "open view navigate processes ports pid kill",
      group: "Workbench",
      icon: "processes",
      action: { type: "navigate", section: "processes" },
    },
    {
      id: "open-hygiene",
      label: "open hygiene",
      description: "Focus Caliber and navigate to System Hygiene & Startup",
      keywords: "open view navigate hygiene clean cache startup",
      group: "Workbench",
      icon: "hygiene",
      action: { type: "navigate", section: "hygiene" },
    },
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
      icon: "monitor",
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
      id: "open-calibration",
      label: "System Calibration",
      description:
        "Verify standard-user posture, hotkeys, optional sensors, FPS, and reversible controls",
      keywords:
        "calibrate calibration setup first run checklist hwinfo fps permissions standard user",
      group: "Workbench",
      icon: "window",
      action: { type: "navigate", section: "calibration" },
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
      if (item.priorityMatch) score += 200;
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
