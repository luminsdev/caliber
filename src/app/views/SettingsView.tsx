import { useState } from "react";
import {
  Activity,
  AlertTriangle,
  Command,
  Cpu,
  PictureInPicture2,
  Sparkles,
  Zap,
} from "lucide-react";
import type {
  AppConfig,
  HotkeyStatus,
  ModuleId,
  ModuleStatus,
  ThemeMode,
  WindowLabel,
} from "@/shared/ipc";
import { Kbd } from "@/shared/ui/Kbd";
import {
  SegmentedControl,
  type SegmentedOption,
} from "@/shared/ui/SegmentedControl";
import { StatusDot, type HealthTone } from "@/shared/ui/StatusDot";
import { Switch } from "@/shared/ui/Switch";

export interface SettingsViewProps {
  config: AppConfig;
  modules: ModuleStatus[];
  hotkeyStatus: HotkeyStatus;
  systemScheme: "dark" | "light";
  busyModule: ModuleId | null;
  savingSettings: boolean;
  savingHotkey: boolean;
  onToggleModule: (module: ModuleId, enabled: boolean) => void;
  onUpdateShellSettings: (theme: ThemeMode, startMinimized: boolean) => void;
  onUpdatePaletteShortcut: (shortcut: string) => Promise<boolean>;
  onToggleWindow: (label: WindowLabel) => void;
}

const HOTKEY_PRESETS = [
  "Alt+Space",
  "Ctrl+Alt+Space",
  "Alt+Shift+Space",
  "Ctrl+Shift+P",
] as const;

const MODULE_META: Record<
  ModuleId,
  { description: string; icon: typeof Activity }
> = {
  monitor: {
    description:
      "Hardware telemetry, HWiNFO64 sensors, FPS sidecar, and Mini Mode",
    icon: Activity,
  },
  power: {
    description: "Keep Awake locks, Windows Power Plans, and Smart Idle",
    icon: Zap,
  },
  processes: {
    description: "Process explorer and TCP/UDP Port Finder & Killer",
    icon: Cpu,
  },
  hygiene: {
    description: "Dry-run cache cleanup (Recycle Bin) and Startup Manager",
    icon: Sparkles,
  },
};

function resolveHealth(mod: ModuleStatus): { tone: HealthTone; label: string } {
  if (mod.health.state === "error") {
    return { tone: "error", label: `Error (${mod.health.code})` };
  }
  if (!mod.enabled || mod.health.state === "disabled") {
    return { tone: "disabled", label: "Disabled · Zero Cost" };
  }
  if (mod.health.state === "running") {
    return { tone: "running", label: "Running" };
  }
  return { tone: "degraded", label: "Degraded" };
}

export function SettingsView({
  config,
  modules,
  hotkeyStatus,
  systemScheme,
  busyModule,
  savingSettings,
  savingHotkey,
  onToggleModule,
  onUpdateShellSettings,
  onUpdatePaletteShortcut,
  onToggleWindow,
}: SettingsViewProps) {
  const [shortcutOverride, setShortcutOverride] = useState<string | null>(null);
  const shortcutDraft = shortcutOverride ?? config.paletteShortcut;

  const themeOptions: readonly SegmentedOption<ThemeMode>[] = [
    { value: "dark", label: "Dark" },
    { value: "light", label: "Light" },
    { value: "system", label: "System", hint: systemScheme },
  ];

  const hotkeyBadge: { tone: HealthTone; label: string } = (() => {
    if (hotkeyStatus.state === "registered") {
      return { tone: "running", label: "Registered" };
    }
    if (hotkeyStatus.state === "conflict") {
      return { tone: "degraded", label: "Conflict" };
    }
    return { tone: "disabled", label: "Disabled" };
  })();

  const applyShortcut = async (nextShortcut: string) => {
    const saved = await onUpdatePaletteShortcut(nextShortcut);
    if (saved) {
      setShortcutOverride(null);
    }
  };

  const handleShortcutSubmit = (event: React.FormEvent) => {
    event.preventDefault();
    void applyShortcut(shortcutDraft.trim());
  };

  return (
    <div className="space-y-7">
      <header className="space-y-1.5 border-b border-[var(--border-subtle)] pb-4">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <h1
            tabIndex={-1}
            className="text-[1.125rem] font-semibold tracking-[-0.02em] text-[var(--ink-primary)] outline-none"
          >
            Settings
          </h1>
          <span className="rounded-md border border-[var(--border-subtle)] bg-[var(--well)] px-2 py-0.5 font-mono text-[0.6875rem] tabular-nums text-[var(--ink-muted)]">
            schema v{config.schemaVersion}
          </span>
        </div>
        <p className="max-w-[65ch] text-[0.8125rem] text-[var(--ink-secondary)]">
          Local-first configuration persisted atomically in{" "}
          <code className="rounded bg-[var(--well)] px-1.5 py-0.5 font-mono text-xs text-[var(--ink-primary)]">
            %APPDATA%\Caliber\config.json
          </code>
          .
        </p>
      </header>

      {/* Modules Group */}
      <section className="space-y-2.5">
        <div className="flex flex-wrap items-baseline justify-between gap-2">
          <h2 className="text-[0.875rem] font-semibold text-[var(--ink-primary)]">
            Modules
          </h2>
          <p className="text-xs text-[var(--ink-muted)]">
            Disabled modules hold zero threads, timers, or OS handles.
          </p>
        </div>

        <ul className="divide-y divide-[var(--border-subtle)] overflow-hidden rounded-xl border border-[var(--border-subtle)] bg-[var(--surface-raised)]">
          {modules.map((mod) => {
            const isBusy = busyModule === mod.id;
            const meta = MODULE_META[mod.id];
            const Icon = meta.icon;
            const health = resolveHealth(mod);

            return (
              <li
                key={mod.id}
                className="flex flex-wrap items-center justify-between gap-3 px-4 py-3 transition-colors duration-100 hover:bg-[var(--surface-hover)]/50"
              >
                <div className="flex min-w-0 flex-1 items-start gap-3">
                  <div className="mt-0.5 flex h-8 w-8 shrink-0 items-center justify-center rounded-lg border border-[var(--border-subtle)] bg-[var(--surface)] text-[var(--ink-secondary)]">
                    <Icon aria-hidden="true" className="h-4 w-4" />
                  </div>
                  <div className="min-w-0 space-y-0.5">
                    <div className="flex flex-wrap items-center gap-2">
                      <p className="text-[0.8125rem] font-medium text-[var(--ink-primary)]">
                        {mod.name}
                      </p>
                      <span className="inline-flex items-center gap-1.5 text-[0.6875rem] text-[var(--ink-muted)]">
                        <StatusDot tone={health.tone} />
                        {health.label}
                      </span>
                    </div>
                    <p className="text-xs text-[var(--ink-muted)]">
                      {meta.description}
                    </p>
                  </div>
                </div>

                <Switch
                  checked={mod.enabled}
                  busy={isBusy}
                  ariaLabel={`Toggle ${mod.name} module`}
                  onChange={(enabled) => onToggleModule(mod.id, enabled)}
                />
              </li>
            );
          })}
        </ul>
      </section>

      {/* Appearance & Startup Group */}
      <section className="space-y-2.5">
        <h2 className="text-[0.875rem] font-semibold text-[var(--ink-primary)]">
          Appearance &amp; Startup
        </h2>

        <div className="divide-y divide-[var(--border-subtle)] overflow-hidden rounded-xl border border-[var(--border-subtle)] bg-[var(--surface-raised)]">
          <div className="flex flex-wrap items-center justify-between gap-3 px-4 py-3.5">
            <div className="space-y-0.5">
              <p className="text-[0.8125rem] font-medium text-[var(--ink-primary)]">
                Color Scheme
              </p>
              <p className="text-xs text-[var(--ink-muted)]">
                Switch between Mineral Basalt dark and Warm Stone light surfaces.
              </p>
            </div>
            <SegmentedControl
              options={themeOptions}
              value={config.theme}
              disabled={savingSettings}
              ariaLabel="Color Scheme"
              onChange={(theme) =>
                onUpdateShellSettings(theme, config.startMinimized)
              }
            />
          </div>

          <div className="flex items-center justify-between gap-4 px-4 py-3.5">
            <div className="space-y-0.5">
              <label
                htmlFor="start-minimized-toggle"
                className="block cursor-pointer text-[0.8125rem] font-medium text-[var(--ink-primary)]"
              >
                Start minimized to system tray
              </label>
              <p className="text-xs text-[var(--ink-muted)]">
                Launch quietly into the Windows notification area without opening
                the workbench window.
              </p>
            </div>
            <Switch
              id="start-minimized-toggle"
              checked={config.startMinimized}
              disabled={savingSettings}
              ariaLabel="Start minimized to system tray"
              onChange={(checked) =>
                onUpdateShellSettings(config.theme, checked)
              }
            />
          </div>
        </div>
      </section>

      {/* Auxiliary Windows & Global Hotkey Group */}
      <section className="space-y-2.5">
        <h2 className="text-[0.875rem] font-semibold text-[var(--ink-primary)]">
          Auxiliary Windows &amp; Global Hotkey
        </h2>

        {hotkeyStatus.state === "conflict" ? (
          <div
            role="alert"
            className="flex items-start gap-2.5 rounded-xl border border-[color-mix(in_oklab,var(--signal-warn)_35%,transparent)] bg-[var(--signal-warn-soft)] px-3.5 py-2.5 text-xs text-[var(--ink-primary)]"
          >
            <AlertTriangle
              aria-hidden="true"
              className="mt-0.5 h-4 w-4 shrink-0 text-[var(--signal-warn)]"
            />
            <div className="space-y-0.5">
              <p className="font-semibold">
                Global shortcut conflict ({hotkeyStatus.shortcut})
              </p>
              <p className="text-[var(--ink-secondary)]">
                {hotkeyStatus.reason} Pick an alternative preset below; in-app{" "}
                <Kbd>Ctrl+K</Kbd> still works.
              </p>
            </div>
          </div>
        ) : null}

        <div className="divide-y divide-[var(--border-subtle)] overflow-hidden rounded-xl border border-[var(--border-subtle)] bg-[var(--surface-raised)]">
          <div className="flex flex-wrap items-center justify-between gap-3 px-4 py-3">
            <div className="flex items-center gap-3">
              <div className="flex h-8 w-8 shrink-0 items-center justify-center rounded-lg border border-[var(--border-subtle)] bg-[var(--surface)] text-[var(--ink-secondary)]">
                <PictureInPicture2 aria-hidden="true" className="h-4 w-4" />
              </div>
              <div className="space-y-0.5">
                <p className="text-[0.8125rem] font-medium text-[var(--ink-primary)]">
                  Mini Mode Overlay
                </p>
                <p className="text-xs text-[var(--ink-muted)]">
                  Always-on-top compact telemetry pill docked to your desktop.
                </p>
              </div>
            </div>
            <button
              type="button"
              onClick={() => onToggleWindow("mini")}
              className="caliber-pressable cursor-pointer rounded-lg border border-[var(--border-default)] bg-[var(--surface)] px-3 py-1.5 text-xs font-medium text-[var(--ink-primary)] hover:border-[var(--border-strong)] hover:bg-[var(--surface-hover)]"
            >
              Toggle Mini Mode
            </button>
          </div>

          <div className="space-y-3 px-4 py-3.5">
            <div className="flex flex-wrap items-center justify-between gap-3">
              <div className="flex items-center gap-3">
                <div className="flex h-8 w-8 shrink-0 items-center justify-center rounded-lg border border-[var(--border-subtle)] bg-[var(--surface)] text-[var(--ink-secondary)]">
                  <Command aria-hidden="true" className="h-4 w-4" />
                </div>
                <div className="space-y-0.5">
                  <div className="flex flex-wrap items-center gap-2">
                    <p className="text-[0.8125rem] font-medium text-[var(--ink-primary)]">
                      Command Palette
                    </p>
                    {config.paletteShortcut ? (
                      <Kbd>{config.paletteShortcut}</Kbd>
                    ) : null}
                    <span className="inline-flex items-center gap-1.5 text-[0.6875rem] text-[var(--ink-muted)]">
                      <StatusDot tone={hotkeyBadge.tone} />
                      {hotkeyBadge.label}
                    </span>
                  </div>
                  <p className="text-xs text-[var(--ink-muted)]">
                    Keyboard-first launcher for Keep Awake, Power Plans, and
                    navigation.
                  </p>
                </div>
              </div>
              <button
                type="button"
                onClick={() => onToggleWindow("palette")}
                className="caliber-pressable cursor-pointer rounded-lg border border-[var(--border-default)] bg-[var(--surface)] px-3 py-1.5 text-xs font-medium text-[var(--ink-primary)] hover:border-[var(--border-strong)] hover:bg-[var(--surface-hover)]"
              >
                Toggle Command Palette
              </button>
            </div>

            {/* Global Hotkey Rebinding Form */}
            <form
              onSubmit={handleShortcutSubmit}
              className="flex flex-wrap items-center justify-between gap-2 pt-1"
            >
              <div className="flex flex-wrap items-center gap-1.5">
                {HOTKEY_PRESETS.map((preset) => {
                  const isCurrent =
                    config.paletteShortcut.toLowerCase() ===
                    preset.toLowerCase();
                  return (
                    <button
                      key={preset}
                      type="button"
                      disabled={savingHotkey}
                      onClick={() => {
                        void applyShortcut(preset);
                      }}
                      className={
                        isCurrent
                          ? "cursor-pointer rounded-md border border-[var(--accent)] bg-[var(--accent-soft)] px-2 py-1 font-mono text-[0.6875rem] font-medium text-[var(--accent)]"
                          : "cursor-pointer rounded-md border border-[var(--border-subtle)] bg-[var(--well)] px-2 py-1 font-mono text-[0.6875rem] text-[var(--ink-secondary)] hover:border-[var(--border-default)] hover:text-[var(--ink-primary)] disabled:opacity-50"
                      }
                    >
                      {preset}
                    </button>
                  );
                })}
                <button
                  type="button"
                  disabled={savingHotkey || !config.paletteShortcut}
                  onClick={() => {
                    void applyShortcut("");
                  }}
                  className="cursor-pointer rounded-md border border-[var(--border-subtle)] bg-[var(--surface)] px-2 py-1 text-[0.6875rem] text-[var(--ink-muted)] hover:border-[var(--border-default)] hover:text-[var(--ink-primary)] disabled:cursor-not-allowed disabled:opacity-45"
                >
                  Disable
                </button>
              </div>

              <div className="flex items-center gap-1.5">
                <label htmlFor="palette-shortcut-input" className="sr-only">
                  Custom Command Palette global shortcut
                </label>
                <input
                  id="palette-shortcut-input"
                  type="text"
                  value={shortcutDraft}
                  disabled={savingHotkey}
                  onChange={(e) => setShortcutOverride(e.target.value)}
                  placeholder="e.g. Ctrl+Alt+Space"
                  className="w-36 rounded-lg border border-[var(--border-default)] bg-[var(--surface)] px-2.5 py-1 font-mono text-xs text-[var(--ink-primary)] outline-none focus:border-[var(--accent)]"
                />
                <button
                  type="submit"
                  disabled={
                    savingHotkey ||
                    shortcutDraft.trim() === config.paletteShortcut
                  }
                  className="caliber-pressable cursor-pointer rounded-lg bg-[var(--accent-solid)] px-3 py-1 text-xs font-medium text-white hover:brightness-110 disabled:cursor-not-allowed disabled:opacity-45"
                >
                  Apply
                </button>
              </div>
            </form>
          </div>
        </div>
      </section>
    </div>
  );
}
