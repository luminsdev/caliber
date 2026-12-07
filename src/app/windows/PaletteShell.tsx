import { useEffect, useRef, useState } from "react";
import {
  AlertCircle,
  AppWindow,
  Coffee,
  CornerDownLeft,
  Cpu,
  Moon,
  Palette,
  PictureInPicture2,
  Search,
  Sparkles,
  X,
  Zap,
} from "lucide-react";
import {
  commands,
  events,
  type AppConfig,
  type AppError,
  type PowerSnapshot,
} from "@/shared/ipc";
import { useThemeSync } from "@/shared/hooks/useThemeSync";
import { cn } from "@/shared/ui/cn";
import { Kbd } from "@/shared/ui/Kbd";
import {
  buildPaletteCommands,
  type PaletteCommandItem,
  type PaletteIconKind,
} from "../palette/commandParser";

function iconFor(kind: PaletteIconKind) {
  switch (kind) {
    case "awake":
      return Coffee;
    case "power":
      return Zap;
    case "idle":
      return Moon;
    case "mini":
      return PictureInPicture2;
    case "window":
      return AppWindow;
    case "theme":
      return Palette;
    case "processes":
      return Cpu;
    case "hygiene":
      return Sparkles;
  }
}

export function PaletteShell() {
  const [query, setQuery] = useState("");
  const [selectedIndex, setSelectedIndex] = useState(0);
  const [config, setConfig] = useState<AppConfig | null>(null);
  const [powerSnapshot, setPowerSnapshot] = useState<PowerSnapshot | null>(
    null,
  );
  const [executing, setExecuting] = useState(false);
  const [feedback, setFeedback] = useState<string | null>(null);
  const [error, setError] = useState<AppError | null>(null);
  const inputRef = useRef<HTMLInputElement | null>(null);

  useThemeSync(config?.theme ?? "dark");

  const reloadPaletteContext = async () => {
    const boot = await commands.getAppBootstrap();
    if (boot.status === "ok") {
      setConfig(boot.data.config);
      if (boot.data.config.modules.power) {
        const power = await commands.getPowerState();
        if (power.status === "ok") {
          setPowerSnapshot(power.data);
        }
      } else {
        setPowerSnapshot(null);
      }
    }
  };

  useEffect(() => {
    document.title = "Caliber Command Palette";
    document.documentElement.classList.add("window-transparent");
    document.body.classList.add("window-transparent");

    let active = true;
    const unlisteners: Array<() => void> = [];

    const hydrate = async () => {
      const boot = await commands.getAppBootstrap();
      if (!active || boot.status !== "ok") return;
      setConfig(boot.data.config);
      if (boot.data.config.modules.power) {
        const power = await commands.getPowerState();
        if (active && power.status === "ok") {
          setPowerSnapshot(power.data);
        }
      } else {
        setPowerSnapshot(null);
      }
    };
    void hydrate();

    const subscribe = async () => {
      try {
        const uOpened = await events.paletteOpenedEvent.listen(() => {
          if (!active) return;
          setQuery("");
          setSelectedIndex(0);
          setError(null);
          setFeedback(null);
          void hydrate();
          queueMicrotask(() => {
            inputRef.current?.focus();
            inputRef.current?.select();
          });
        });
        unlisteners.push(uOpened);

        const uConfig = await events.configUpdatedEvent.listen((evt) => {
          if (!active) return;
          setConfig(evt.payload.config);
        });
        unlisteners.push(uConfig);

        const uPower = await events.powerStateEvent.listen((evt) => {
          if (!active) return;
          setPowerSnapshot(evt.payload.snapshot);
        });
        unlisteners.push(uPower);
      } catch (err) {
        console.warn("Failed to subscribe to Palette runtime events:", err);
      }
    };

    void subscribe();

    return () => {
      active = false;
      for (const unlisten of unlisteners) {
        unlisten();
      }
      document.documentElement.classList.remove("window-transparent");
      document.body.classList.remove("window-transparent");
    };
  }, []);

  const powerEnabled = config?.modules.power ?? true;
  const processesEnabled = config?.modules.processes ?? true;
  const hygieneEnabled = config?.modules.hygiene ?? true;
  const filtered = buildPaletteCommands(query, {
    powerEnabled,
    processesEnabled,
    hygieneEnabled,
    powerSnapshot,
  });

  const clampedIndex =
    filtered.length === 0 ? 0 : Math.min(selectedIndex, filtered.length - 1);

  const runItem = async (item: PaletteCommandItem | undefined) => {
    if (!item || item.disabled || !item.action || executing) return;

    setExecuting(true);
    setError(null);
    setFeedback(null);

    try {
      const action = item.action;
      let hideAfter = true;

      if (action.type === "awake_start") {
        const keepDisplay = config?.power.keepDisplayOn ?? true;
        const res = await commands.startKeepAwake(
          action.durationMinutes,
          keepDisplay,
        );
        if (res.status === "error") {
          setError(res.error);
          return;
        }
        setPowerSnapshot(res.data);
      } else if (action.type === "awake_stop") {
        const res = await commands.stopKeepAwake();
        if (res.status === "error") {
          setError(res.error);
          return;
        }
        setPowerSnapshot(res.data);
      } else if (action.type === "power_plan") {
        const res = await commands.switchPowerPlan(action.guid);
        if (res.status === "error") {
          setError(res.error);
          return;
        }
        setPowerSnapshot(res.data);
      } else if (action.type === "smart_idle_toggle") {
        const base = powerSnapshot?.smartIdle.config ??
          config?.power.smartIdle ?? {
            enabled: false,
            idleMinutes: 15,
            maxCpuPercent: 10,
            maxNetKbps: 50,
            action: "display_off" as const,
          };
        const res = await commands.updateSmartIdle({
          ...base,
          enabled: action.enabled,
        });
        if (res.status === "error") {
          setError(res.error);
          return;
        }
        setPowerSnapshot(res.data);
      } else if (action.type === "smart_idle_dry_run") {
        hideAfter = false;
        const res = await commands.runSmartIdleDryRun();
        if (res.status === "error") {
          setError(res.error);
          return;
        }
        setFeedback(res.data.summary);
      } else if (action.type === "inspect_port") {
        const res = await commands.findPortBindings(action.port);
        if (res.status === "error") {
          setError(res.error);
          return;
        }
        if (res.data.length === 0) {
          hideAfter = false;
          setFeedback(`Port ${action.port} is not currently in use.`);
        } else {
          const navRes = await commands.navigateMainView(
            "processes",
            `port:${action.port}`,
          );
          if (navRes.status === "error") {
            setError(navRes.error);
            return;
          }
        }
      } else if (action.type === "clean_preview") {
        const queryArg = `clean:${action.targetId ?? "all"}`;
        const navRes = await commands.navigateMainView("hygiene", queryArg);
        if (navRes.status === "error") {
          setError(navRes.error);
          return;
        }
      } else if (action.type === "enable_module") {
        hideAfter = false;
        const res = await commands.setModuleEnabled(action.module, true);
        if (res.status === "error") {
          setError(res.error);
          return;
        }
        await reloadPaletteContext();
        setFeedback(`${res.data.name} module enabled.`);
      } else if (action.type === "toggle_window") {
        const res = await commands.toggleWindow(action.label);
        if (res.status === "error") {
          setError(res.error);
          return;
        }
      } else if (action.type === "navigate") {
        const res = await commands.navigateMainView(
          action.section,
          action.query ?? null,
        );
        if (res.status === "error") {
          setError(res.error);
          return;
        }
      } else if (action.type === "set_theme") {
        const res = await commands.updateShellSettings(
          action.theme,
          config?.startMinimized ?? false,
        );
        if (res.status === "error") {
          setError(res.error);
          return;
        }
        setConfig(res.data);
      }

      if (hideAfter) {
        await commands.toggleWindow("palette");
      }
    } finally {
      setExecuting(false);
    }
  };

  const handleKeyDown = (event: React.KeyboardEvent) => {
    if (event.key === "Escape") {
      event.preventDefault();
      void commands.toggleWindow("palette");
      return;
    }
    if (event.key === "ArrowDown") {
      event.preventDefault();
      if (filtered.length > 0) {
        setSelectedIndex((prev) => (prev + 1) % filtered.length);
      }
      return;
    }
    if (event.key === "ArrowUp") {
      event.preventDefault();
      if (filtered.length > 0) {
        setSelectedIndex(
          (prev) => (prev - 1 + filtered.length) % filtered.length,
        );
      }
      return;
    }
    if (event.key === "Enter") {
      event.preventDefault();
      void runItem(filtered[clampedIndex]);
    }
  };

  const shortcutLabel = config?.paletteShortcut?.trim() || "Ctrl+K";

  return (
    <div className="h-full w-full p-1.5" onKeyDown={handleKeyDown}>
      <main className="caliber-squircle flex h-full w-full flex-col overflow-hidden rounded-2xl border border-[var(--border-default)] bg-[color-mix(in_oklab,var(--surface)_96%,transparent)] shadow-[var(--shadow-overlay)] backdrop-blur-xl">
        {/* Search Input Row */}
        <div className="flex h-13 shrink-0 items-center gap-3 border-b border-[var(--border-subtle)] px-4">
          <Search
            aria-hidden="true"
            className="h-4 w-4 shrink-0 text-[var(--ink-muted)]"
          />
          <label htmlFor="palette-input" className="sr-only">
            Command Palette query
          </label>
          <input
            ref={inputRef}
            id="palette-input"
            type="text"
            autoFocus
            value={query}
            onChange={(event) => {
              setQuery(event.target.value);
              setSelectedIndex(0);
              setError(null);
            }}
            placeholder="Type a command (e.g. port 3000, awake 2h, clean cargo, startup)..."
            className="w-full bg-transparent text-[0.875rem] text-[var(--ink-primary)] outline-none placeholder:text-[var(--ink-muted)]"
          />
          <button
            type="button"
            aria-label="Close Command Palette"
            onClick={() => void commands.toggleWindow("palette")}
            className="caliber-pressable flex h-6 w-6 shrink-0 cursor-pointer items-center justify-center rounded-md text-[var(--ink-muted)] hover:bg-[var(--surface-hover)] hover:text-[var(--ink-primary)]"
          >
            <X aria-hidden="true" className="h-3.5 w-3.5" />
          </button>
        </div>

        {/* Inline Error or Dry-Run Feedback */}
        {error ? (
          <div
            role="alert"
            className="flex items-center justify-between gap-2 border-b border-[color-mix(in_oklab,var(--signal-danger)_30%,transparent)] bg-[var(--signal-danger-soft)] px-4 py-2 text-xs text-[var(--signal-danger)]"
          >
            <span className="flex min-w-0 items-center gap-2">
              <AlertCircle aria-hidden="true" className="h-3.5 w-3.5 shrink-0" />
              <span className="truncate">
                {error.message} <code className="font-mono">({error.code})</code>
              </span>
            </span>
            <button
              type="button"
              aria-label="Dismiss palette error"
              onClick={() => setError(null)}
              className="cursor-pointer rounded p-0.5 hover:bg-[var(--surface)]/50"
            >
              <X aria-hidden="true" className="h-3 w-3" />
            </button>
          </div>
        ) : feedback ? (
          <div
            role="status"
            className="flex items-center justify-between gap-2 border-b border-[color-mix(in_oklab,var(--signal-info)_30%,transparent)] bg-[var(--signal-info-soft)] px-4 py-2 text-xs text-[var(--ink-primary)]"
          >
            <span className="min-w-0 truncate">{feedback}</span>
            <button
              type="button"
              aria-label="Dismiss feedback"
              onClick={() => setFeedback(null)}
              className="cursor-pointer rounded p-0.5 text-[var(--ink-muted)] hover:text-[var(--ink-primary)]"
            >
              <X aria-hidden="true" className="h-3 w-3" />
            </button>
          </div>
        ) : null}

        {/* Filtered Command Results */}
        <div className="caliber-scroll flex-1 p-2">
          {filtered.length === 0 ? (
            <div className="flex h-full flex-col items-center justify-center gap-1 text-center">
              <p className="text-[0.8125rem] font-medium text-[var(--ink-primary)]">
                No matching commands
              </p>
              <p className="text-xs text-[var(--ink-muted)]">
                Try <code className="font-mono">port 3000</code>,{" "}
                <code className="font-mono">awake 45m</code>,{" "}
                <code className="font-mono">clean cargo</code>, or{" "}
                <code className="font-mono">startup</code>.
              </p>
            </div>
          ) : (
            <ul role="listbox" aria-label="Commands" className="space-y-0.5">
              {filtered.map((item, index) => {
                const Icon = iconFor(item.icon);
                const isSelected = index === clampedIndex;
                return (
                  <li key={item.id} role="option" aria-selected={isSelected}>
                    <button
                      type="button"
                      disabled={item.disabled || executing}
                      onMouseEnter={() => setSelectedIndex(index)}
                      onClick={() => void runItem(item)}
                      className={cn(
                        "flex w-full items-center justify-between gap-3 rounded-lg px-3 py-2 text-left transition-colors duration-100",
                        item.disabled
                          ? "cursor-default opacity-60"
                          : "cursor-pointer",
                        isSelected
                          ? "bg-[var(--surface-hover)] text-[var(--ink-primary)]"
                          : "text-[var(--ink-secondary)] hover:bg-[var(--surface-hover)]/60",
                      )}
                    >
                      <span className="flex min-w-0 items-center gap-3">
                        <span className="flex h-7 w-7 shrink-0 items-center justify-center rounded-md border border-[var(--border-subtle)] bg-[var(--surface-raised)] text-[var(--ink-secondary)]">
                          <Icon aria-hidden="true" className="h-3.5 w-3.5" />
                        </span>
                        <span className="min-w-0">
                          <span className="block truncate text-[0.8125rem] font-medium text-[var(--ink-primary)]">
                            {item.label}
                          </span>
                          <span className="block truncate text-xs text-[var(--ink-muted)]">
                            {item.description}
                          </span>
                        </span>
                      </span>

                      <span className="flex shrink-0 items-center gap-2">
                        {item.badge ? (
                          <span className="rounded-md border border-[var(--border-subtle)] bg-[var(--well)] px-1.5 py-0.5 font-mono text-[0.6875rem] text-[var(--ink-muted)]">
                            {item.badge}
                          </span>
                        ) : isSelected && !item.disabled ? (
                          <CornerDownLeft
                            aria-hidden="true"
                            className="h-3.5 w-3.5 text-[var(--ink-muted)]"
                          />
                        ) : null}
                      </span>
                    </button>
                  </li>
                );
              })}
            </ul>
          )}
        </div>

        {/* Shortcut Legend Footer */}
        <footer className="flex h-8 shrink-0 items-center justify-between border-t border-[var(--border-subtle)] bg-[var(--well)]/75 px-4 text-[0.6875rem] text-[var(--ink-muted)]">
          <div className="flex items-center gap-3">
            <span className="inline-flex items-center gap-1">
              <Kbd>↑↓</Kbd> Navigate
            </span>
            <span className="inline-flex items-center gap-1">
              <Kbd>↵</Kbd> Run
            </span>
            <span className="inline-flex items-center gap-1">
              <Kbd>Esc</Kbd> Dismiss
            </span>
          </div>
          <span className="inline-flex items-center gap-1.5">
            <Kbd>{shortcutLabel}</Kbd>
          </span>
        </footer>
      </main>
    </div>
  );
}
