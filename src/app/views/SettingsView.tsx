import type {
  AppConfig,
  ModuleId,
  ModuleStatus,
  ThemeMode,
  WindowLabel,
} from "@/shared/ipc";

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

const THEME_OPTIONS: { value: ThemeMode; label: string }[] = [
  { value: "dark", label: "Dark (Cosmos)" },
  { value: "light", label: "Light (Frost)" },
  { value: "system", label: "System" },
];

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
  return (
    <div className="space-y-6">
      <header className="border-b border-[var(--rule)] pb-3">
        <h1 className="text-lg font-semibold text-[var(--ink-primary)]">
          Settings
        </h1>
        <p className="text-sm text-[var(--ink-secondary)]">
          Versioned local configuration stored in{" "}
          <code className="rounded bg-[var(--well)] px-1.5 py-0.5 text-xs">
            %APPDATA%\Caliber\config.json
          </code>{" "}
          (schema v{config.schemaVersion}).
        </p>
      </header>

      <section className="space-y-3 rounded-lg border border-[var(--rule)] bg-[var(--surface)] p-4">
        <div>
          <h2 className="text-sm font-semibold text-[var(--ink-primary)]">
            Modules (Zero-Cost When Disabled)
          </h2>
          <p className="text-xs text-[var(--ink-muted)]">
            Disabling a module stops its workers immediately with zero active
            threads, timers, or OS handles.
          </p>
        </div>

        <ul className="divide-y divide-[var(--rule)]">
          {modules.map((mod) => {
            const isBusy = busyModule === mod.id;
            const healthLabel =
              mod.health.state === "running"
                ? "Running"
                : mod.health.state === "degraded"
                  ? "Degraded"
                  : mod.health.state === "error"
                    ? `Error (${mod.health.code})`
                    : "Disabled";

            return (
              <li
                key={mod.id}
                className="flex items-center justify-between gap-4 py-3 first:pt-1 last:pb-1"
              >
                <div>
                  <p className="text-sm font-medium text-[var(--ink-primary)]">
                    {mod.name}
                  </p>
                  <p className="text-xs text-[var(--ink-muted)]">
                    Status: {healthLabel}
                  </p>
                </div>
                <button
                  type="button"
                  role="switch"
                  aria-checked={mod.enabled}
                  aria-label={`Toggle ${mod.name} module`}
                  disabled={isBusy}
                  onClick={() => onToggleModule(mod.id, !mod.enabled)}
                  className="min-w-20 rounded-md border border-[var(--rule)] px-3 py-1.5 text-xs font-medium text-[var(--ink-primary)] hover:bg-[var(--surface-hover)] disabled:opacity-50"
                >
                  {isBusy ? "Updating..." : mod.enabled ? "Enabled" : "Disabled"}
                </button>
              </li>
            );
          })}
        </ul>
      </section>

      <section className="space-y-4 rounded-lg border border-[var(--rule)] bg-[var(--surface)] p-4">
        <h2 className="text-sm font-semibold text-[var(--ink-primary)]">
          Appearance &amp; Startup
        </h2>

        <fieldset className="space-y-2">
          <legend className="text-xs font-medium text-[var(--ink-secondary)]">
            Color Scheme
          </legend>
          <div className="flex flex-wrap gap-2">
            {THEME_OPTIONS.map((option) => {
              const selected = config.theme === option.value;
              const label =
                option.value === "system"
                  ? `${option.label} (Currently ${systemScheme})`
                  : option.label;
              return (
                <button
                  key={option.value}
                  type="button"
                  aria-pressed={selected}
                  disabled={savingSettings}
                  onClick={() =>
                    onUpdateShellSettings(option.value, config.startMinimized)
                  }
                  className={
                    selected
                      ? "rounded-md border border-[var(--accent)] bg-[var(--accent-soft)] px-3 py-1.5 text-xs font-medium text-[var(--ink-primary)]"
                      : "rounded-md border border-[var(--rule)] bg-[var(--well)] px-3 py-1.5 text-xs font-medium text-[var(--ink-secondary)] hover:bg-[var(--surface-hover)]"
                  }
                >
                  {label}
                </button>
              );
            })}
          </div>
        </fieldset>

        <div className="flex items-center gap-2.5 pt-1">
          <input
            id="start-minimized-toggle"
            type="checkbox"
            checked={config.startMinimized}
            disabled={savingSettings}
            onChange={(event) =>
              onUpdateShellSettings(config.theme, event.target.checked)
            }
            className="h-4 w-4 accent-[var(--accent)]"
          />
          <label
            htmlFor="start-minimized-toggle"
            className="text-sm text-[var(--ink-secondary)]"
          >
            Start minimized to system tray
          </label>
        </div>
      </section>

      <section className="space-y-3 rounded-lg border border-[var(--rule)] bg-[var(--surface)] p-4">
        <h2 className="text-sm font-semibold text-[var(--ink-primary)]">
          Auxiliary Windows
        </h2>
        <div className="flex flex-wrap gap-2">
          <button
            type="button"
            onClick={() => onToggleWindow("mini")}
            className="rounded-md border border-[var(--rule)] bg-[var(--well)] px-3 py-1.5 text-xs font-medium text-[var(--ink-primary)] hover:bg-[var(--surface-hover)]"
          >
            Toggle Mini Mode
          </button>
          <button
            type="button"
            onClick={() => onToggleWindow("palette")}
            className="rounded-md border border-[var(--rule)] bg-[var(--well)] px-3 py-1.5 text-xs font-medium text-[var(--ink-primary)] hover:bg-[var(--surface-hover)]"
          >
            Toggle Command Palette
          </button>
        </div>
      </section>
    </div>
  );
}
