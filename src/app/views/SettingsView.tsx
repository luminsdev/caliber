import {
  Activity,
  Command,
  Cpu,
  PictureInPicture2,
  Sparkles,
  Zap,
} from "lucide-react";
import type {
  AppConfig,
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
  systemScheme: "dark" | "light";
  busyModule: ModuleId | null;
  savingSettings: boolean;
  onToggleModule: (module: ModuleId, enabled: boolean) => void;
  onUpdateShellSettings: (theme: ThemeMode, startMinimized: boolean) => void;
  onToggleWindow: (label: WindowLabel) => void;
}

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
  if (!mod.enabled || mod.health.state === "disabled") {
    return { tone: "disabled", label: "Disabled · Zero Cost" };
  }
  if (mod.health.state === "running") {
    return { tone: "running", label: "Running" };
  }
  if (mod.health.state === "degraded") {
    return { tone: "degraded", label: "Degraded" };
  }
  return { tone: "error", label: `Error (${mod.health.code})` };
}

export function SettingsView({
  config,
  modules,
  systemScheme,
  busyModule,
  savingSettings,
  onToggleModule,
  onUpdateShellSettings,
  onToggleWindow,
}: SettingsViewProps) {
  const themeOptions: readonly SegmentedOption<ThemeMode>[] = [
    { value: "dark", label: "Dark" },
    { value: "light", label: "Light" },
    { value: "system", label: "System", hint: systemScheme },
  ];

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

      {/* Auxiliary Windows Group */}
      <section className="space-y-2.5">
        <h2 className="text-[0.875rem] font-semibold text-[var(--ink-primary)]">
          Auxiliary Windows
        </h2>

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

          <div className="flex flex-wrap items-center justify-between gap-3 px-4 py-3">
            <div className="flex items-center gap-3">
              <div className="flex h-8 w-8 shrink-0 items-center justify-center rounded-lg border border-[var(--border-subtle)] bg-[var(--surface)] text-[var(--ink-secondary)]">
                <Command aria-hidden="true" className="h-4 w-4" />
              </div>
              <div className="space-y-0.5">
                <div className="flex items-center gap-2">
                  <p className="text-[0.8125rem] font-medium text-[var(--ink-primary)]">
                    Command Palette
                  </p>
                  <Kbd>Alt+Space</Kbd>
                </div>
                <p className="text-xs text-[var(--ink-muted)]">
                  Keyboard-first launcher for power actions, ports, and cleanup.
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
        </div>
      </section>
    </div>
  );
}
