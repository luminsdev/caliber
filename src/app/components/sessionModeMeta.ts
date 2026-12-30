import type { SessionModeId, UndoAction } from "@/shared/ipc";

export interface ModeCardMeta {
  id: SessionModeId;
  label: string;
  shortLabel: string;
  specLine: string;
  activeToneClass: string;
  hoverToneClass: string;
}

export const SESSION_MODES: readonly ModeCardMeta[] = [
  {
    id: "focus",
    label: "Focus",
    shortLabel: "Focus",
    specLine: "High Perf · Awake · FPS Off",
    activeToneClass: "text-[var(--mode-focus)]",
    hoverToneClass:
      "group-hover:text-[var(--mode-focus)] group-focus-visible:text-[var(--mode-focus)]",
  },
  {
    id: "game",
    label: "Game",
    shortLabel: "Game",
    specLine: "High Perf · Awake · FPS On",
    activeToneClass: "text-[var(--mode-game)]",
    hoverToneClass:
      "group-hover:text-[var(--mode-game)] group-focus-visible:text-[var(--mode-game)]",
  },
  {
    id: "battery",
    label: "Battery",
    shortLabel: "Battery",
    specLine: "Power Saver · Awake Off · FPS Off",
    activeToneClass: "text-[var(--mode-battery)]",
    hoverToneClass:
      "group-hover:text-[var(--mode-battery)] group-focus-visible:text-[var(--mode-battery)]",
  },
  {
    id: "present",
    label: "Presentation",
    shortLabel: "Present",
    specLine: "Awake · Plan untouched",
    activeToneClass: "text-[var(--mode-present)]",
    hoverToneClass:
      "group-hover:text-[var(--mode-present)] group-focus-visible:text-[var(--mode-present)]",
  },
];

export function modeMeta(mode: SessionModeId | null): ModeCardMeta | null {
  if (!mode) return null;
  return SESSION_MODES.find((m) => m.id === mode) ?? null;
}

export function formatBaselineRestore(action: UndoAction): string {
  switch (action.kind) {
    case "switch_power_plan":
      return action.planName;
    case "stop_keep_awake":
      return "Keep Awake Off";
    case "start_keep_awake":
      return action.durationMinutes != null
        ? `Keep Awake On (${action.durationMinutes}m)`
        : "Keep Awake On";
    case "set_fps_tracking":
      return action.enabled ? "FPS On" : "FPS Off";
    case "untame_processes": {
      const count = action.targets.length;
      return `${action.targetName} normal priority (${count} ${count === 1 ? "process" : "processes"})`;
    }
    case "set_startup_enabled":
      return action.enabled
        ? `Re-enable ${action.entryName}`
        : `Disable ${action.entryName}`;
    case "set_process_priority":
      return `${action.processName} priority ${action.priority}`;
    case "set_module_enabled":
      return action.enabled
        ? `Enable ${action.module}`
        : `Disable ${action.module}`;
    case "set_launch_at_sign_in":
      return action.enabled ? "Start at sign-in" : "Do not start at sign-in";
  }
}
