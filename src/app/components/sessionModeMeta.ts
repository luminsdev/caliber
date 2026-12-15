import type { SessionModeId } from "@/shared/ipc";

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
    specLine: "Power Saver · Awake Off",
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
