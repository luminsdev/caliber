import {
  Fragment,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import {
  Activity,
  AlertCircle,
  AppWindow,
  Coffee,
  CornerDownLeft,
  Cpu,
  Layers,
  Loader2,
  Moon,
  Palette,
  PictureInPicture2,
  Power,
  Search,
  Sparkles,
  X,
  Zap,
} from "lucide-react";
import { formatTameSummary } from "@/shared/format";
import {
  commands,
  events,
  type AppConfig,
  type AppError,
  type HotkeyStatus,
  type ModuleHealth,
  type PowerSnapshot,
  type SessionState,
} from "@/shared/ipc";
import { encodeProcessesLockLink } from "@/shared/navigation";
import { useTauriEvent } from "@/shared/hooks/useTauriEvent";
import { useApplyInterfaceScale } from "@/shared/hooks/useInterfaceScale";
import { useThemeSync } from "@/shared/hooks/useThemeSync";
import { cn } from "@/shared/ui/cn";
import { Kbd } from "@/shared/ui/Kbd";
import { formatShortcutDisplay } from "../views/shortcutCapture";
import {
  buildPaletteCommands,
  type PaletteCommandItem,
  type PaletteIconKind,
} from "../palette/commandParser";

function iconFor(kind: PaletteIconKind) {
  switch (kind) {
    case "session":
      return Layers;
    case "monitor":
      return Activity;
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
    case "quit":
      return Power;
  }
}

function findFirstSelectableIndex(items: readonly PaletteCommandItem[]): number {
  return items.findIndex((item) => !item.disabled);
}

function findNextSelectableIndex(
  items: readonly PaletteCommandItem[],
  current: number,
  step: 1 | -1,
): number {
  const len = items.length;
  if (len === 0) return -1;
  const start = current >= 0 && current < len ? current : step === 1 ? -1 : 0;
  for (let offset = 1; offset <= len; offset++) {
    const idx = (start + step * offset + len * 2) % len;
    if (!items[idx]?.disabled) {
      return idx;
    }
  }
  return -1;
}

export function PaletteShell() {
  const [query, setQuery] = useState("");
  const [selectedIndex, setSelectedIndex] = useState(0);
  const [config, setConfig] = useState<AppConfig | null>(null);
  const [hotkeyStatus, setHotkeyStatus] = useState<HotkeyStatus | null>(null);
  const [monitorHealth, setMonitorHealth] = useState<ModuleHealth | null>(null);
  const [powerSnapshot, setPowerSnapshot] = useState<PowerSnapshot | null>(
    null,
  );
  const [sessionState, setSessionState] = useState<SessionState | null>(null);
  const [executing, setExecuting] = useState(false);
  const [executingId, setExecutingId] = useState<string | null>(null);
  const [feedback, setFeedback] = useState<string | null>(null);
  const [error, setError] = useState<AppError | null>(null);

  const inputRef = useRef<HTMLInputElement | null>(null);
  const optionRefs = useRef<Map<string, HTMLLIElement>>(new Map());
  const mountedRef = useRef(true);
  const hydratedRef = useRef(false);
  const hydratingRef = useRef(false);
  const hydrateSeqRef = useRef(0);
  const openSeqRef = useRef(0);

  useThemeSync(config?.theme);
  useApplyInterfaceScale();

  const focusInput = useCallback(() => {
    queueMicrotask(() => {
      inputRef.current?.focus();
      inputRef.current?.select();
    });
  }, []);

  const hydrate = useCallback(async () => {
    hydratingRef.current = true;
    const seq = ++hydrateSeqRef.current;
    try {
      const boot = await commands.getAppBootstrap();
      if (
        !mountedRef.current ||
        seq !== hydrateSeqRef.current ||
        boot.status !== "ok"
      ) {
        return;
      }
      hydratedRef.current = true;
      setConfig(boot.data.config);
      setHotkeyStatus(boot.data.hotkeyStatus);
      setSessionState(boot.data.session);
      const monitorMod = boot.data.modules.find((m) => m.id === "monitor");
      setMonitorHealth(monitorMod?.health ?? null);
      if (boot.data.config.modules.power) {
        const power = await commands.getPowerState();
        if (
          mountedRef.current &&
          seq === hydrateSeqRef.current &&
          power.status === "ok"
        ) {
          setPowerSnapshot(power.data);
        }
      } else {
        setPowerSnapshot(null);
      }
    } finally {
      if (seq === hydrateSeqRef.current) {
        hydratingRef.current = false;
      }
    }
  }, []);

  useTauriEvent(events.paletteOpenedEvent, () => {
    openSeqRef.current += 1;
    setExecuting(false);
    setExecutingId(null);
    setQuery("");
    setSelectedIndex(0);
    setError(null);
    setFeedback(null);
    void hydrate();
    focusInput();
  });

  useTauriEvent(events.configUpdatedEvent, (payload) => {
    setConfig(payload.config);
    setMonitorHealth((prev) => {
      if (!payload.config.modules.monitor) {
        return { state: "disabled" };
      }
      return prev?.state === "disabled" ? null : prev;
    });
  });

  useTauriEvent(events.moduleHealthEvent, (payload) => {
    if (payload.module === "monitor") {
      setMonitorHealth(payload.health);
    }
  });

  useTauriEvent(events.powerStateEvent, (payload) => {
    setPowerSnapshot(payload.snapshot);
  });

  useTauriEvent(events.hotkeyStatusUpdatedEvent, (payload) => {
    setHotkeyStatus(payload.status);
  });

  useTauriEvent(events.sessionStateEvent, (payload) => {
    setSessionState(payload.session);
  });

  useEffect(() => {
    mountedRef.current = true;
    document.title = "Caliber Command Palette";
    document.documentElement.classList.add("window-transparent");
    document.body.classList.add("window-transparent");

    let effectActive = true;

    const onWindowFocus = () => {
      if (!effectActive || hydratedRef.current || hydratingRef.current) return;
      void hydrate();
      focusInput();
    };
    window.addEventListener("focus", onWindowFocus, { once: true });

    if ("__TAURI_INTERNALS__" in window) {
      void getCurrentWindow()
        .isVisible()
        .then((visible) => {
          if (
            effectActive &&
            visible &&
            !hydratedRef.current &&
            !hydratingRef.current
          ) {
            void hydrate();
            focusInput();
          }
        })
        .catch((err: unknown) => {
          console.warn("Failed to check Palette visibility:", err);
        });
    }

    return () => {
      effectActive = false;
      mountedRef.current = false;
      window.removeEventListener("focus", onWindowFocus);
    };
  }, [hydrate, focusInput]);

  const monitorEnabled =
    (config?.modules.monitor ?? true) && monitorHealth?.state !== "disabled";
  const fpsEnabled = config?.monitor.fpsEnabled ?? false;
  const prometheusEnabled = config?.monitor.prometheusEnabled ?? false;
  const powerEnabled = config?.modules.power ?? true;
  const processesEnabled = config?.modules.processes ?? true;
  const hygieneEnabled = config?.modules.hygiene ?? true;

  const filtered = useMemo(
    () =>
      buildPaletteCommands(query, {
        monitorEnabled,
        fpsEnabled,
        prometheusEnabled,
        powerEnabled,
        processesEnabled,
        hygieneEnabled,
        powerSnapshot,
        sessionState,
        sessionProfiles: config?.sessions ?? null,
      }),
    [
      query,
      monitorEnabled,
      fpsEnabled,
      prometheusEnabled,
      powerEnabled,
      processesEnabled,
      hygieneEnabled,
      powerSnapshot,
      sessionState,
      config?.sessions,
    ],
  );

  const activeIndex = (() => {
    if (filtered.length === 0) return -1;
    if (
      selectedIndex >= 0 &&
      selectedIndex < filtered.length &&
      !filtered[selectedIndex]?.disabled
    ) {
      return selectedIndex;
    }
    return findFirstSelectableIndex(filtered);
  })();

  const activeItem = activeIndex >= 0 ? filtered[activeIndex] : undefined;
  const activeId = activeItem?.id ?? null;
  const activeOptionId = activeId ? `palette-option-${activeId}` : undefined;

  useEffect(() => {
    if (!activeId) return;
    const el = optionRefs.current.get(activeId);
    el?.scrollIntoView?.({ block: "nearest" });
  }, [activeId]);

  const runItem = async (item: PaletteCommandItem | undefined) => {
    if (!item || item.disabled || !item.action || executing) return;

    const sessionSeq = openSeqRef.current;
    const isCurrentSession = () =>
      mountedRef.current && openSeqRef.current === sessionSeq;

    setExecuting(true);
    setExecutingId(item.id);
    setError(null);
    setFeedback(null);

    try {
      const action = item.action;
      let hideAfter = true;

      if (action.type === "prefill_query") {
        hideAfter = false;
        setQuery(action.query);
        setSelectedIndex(0);
        queueMicrotask(() => {
          const input = inputRef.current;
          if (!input) return;
          input.focus();
          const len = action.query.length;
          input.setSelectionRange(len, len);
        });
      } else if (action.type === "quit_app") {
        hideAfter = false;
        const res = await commands.quitApp();
        if (!isCurrentSession()) return;
        if (res.status === "error") {
          setError(res.error);
          return;
        }
      } else if (action.type === "session_start") {
        const res = await commands.startSessionMode(action.mode);
        if (!isCurrentSession()) return;
        if (res.status === "error") {
          setError(res.error);
          return;
        }
        setSessionState(res.data.session);
        if (res.data.warnings.length > 0) {
          hideAfter = false;
          setFeedback(
            `${res.data.summary} — ${res.data.warnings.join(" · ")}`,
          );
        }
      } else if (action.type === "session_end") {
        const res = await commands.endSessionMode();
        if (!isCurrentSession()) return;
        if (res.status === "error") {
          setError(res.error);
          return;
        }
        setSessionState(res.data.session);
        if (res.data.warnings.length > 0) {
          hideAfter = false;
          setFeedback(
            `${res.data.summary} — ${res.data.warnings.join(" · ")}`,
          );
        }
      } else if (action.type === "fps_toggle") {
        const res = await commands.setFpsTracking(action.enabled);
        if (!isCurrentSession()) return;
        if (res.status === "error") {
          setError(res.error);
          return;
        }
        setConfig((prev) =>
          prev
            ? {
                ...prev,
                monitor: { ...prev.monitor, fpsEnabled: res.data.enabled },
              }
            : prev,
        );
      } else if (action.type === "prometheus_toggle") {
        const baseMonitor = config?.monitor ?? {
          sampleIntervalMs: 1000,
          sensorsEnabled: true,
          acpiThermalFallback: true,
          fpsEnabled: false,
          prometheusEnabled: false,
          prometheusPort: 9464,
        };
        const res = await commands.updateMonitorConfig({
          ...baseMonitor,
          prometheusEnabled: action.enabled,
        });
        if (!isCurrentSession()) return;
        if (res.status === "error") {
          setError(res.error);
          return;
        }
        setConfig(res.data);
      } else if (action.type === "awake_start") {
        const keepDisplay = config?.power.keepDisplayOn ?? true;
        const res = await commands.startKeepAwake(
          action.durationMinutes,
          keepDisplay,
        );
        if (!isCurrentSession()) return;
        if (res.status === "error") {
          setError(res.error);
          return;
        }
        setPowerSnapshot(res.data);
      } else if (action.type === "awake_stop") {
        const res = await commands.stopKeepAwake();
        if (!isCurrentSession()) return;
        if (res.status === "error") {
          setError(res.error);
          return;
        }
        setPowerSnapshot(res.data);
      } else if (action.type === "power_plan") {
        const res = await commands.switchPowerPlan(action.guid);
        if (!isCurrentSession()) return;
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
        if (!isCurrentSession()) return;
        if (res.status === "error") {
          setError(res.error);
          return;
        }
        setPowerSnapshot(res.data);
      } else if (action.type === "smart_idle_dry_run") {
        hideAfter = false;
        const res = await commands.runSmartIdleDryRun();
        if (!isCurrentSession()) return;
        if (res.status === "error") {
          setError(res.error);
          return;
        }
        setFeedback(res.data.summary);
      } else if (action.type === "inspect_port") {
        const res = await commands.findPortBindings(action.port);
        if (!isCurrentSession()) return;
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
          if (!isCurrentSession()) return;
          if (navRes.status === "error") {
            setError(navRes.error);
            return;
          }
        }
      } else if (action.type === "tame_process") {
        hideAfter = false;
        const res = await commands.tameProcessesByName(
          action.query,
          action.tamed,
        );
        if (!isCurrentSession()) return;
        if (res.status === "error") {
          setError(res.error);
          return;
        }
        setFeedback(formatTameSummary(res.data));
      } else if (action.type === "inspect_lock") {
        const navRes = await commands.navigateMainView(
          "processes",
          encodeProcessesLockLink([action.path]),
        );
        if (!isCurrentSession()) return;
        if (navRes.status === "error") {
          setError(navRes.error);
          return;
        }
      } else if (action.type === "clean_preview") {
        const queryArg = `clean:${action.targetId ?? "all"}`;
        const navRes = await commands.navigateMainView("hygiene", queryArg);
        if (!isCurrentSession()) return;
        if (navRes.status === "error") {
          setError(navRes.error);
          return;
        }
      } else if (action.type === "enable_module") {
        hideAfter = false;
        const res = await commands.setModuleEnabled(action.module, true);
        if (!isCurrentSession()) return;
        if (res.status === "error") {
          setError(res.error);
          return;
        }
        await hydrate();
        if (!isCurrentSession()) return;
        setFeedback(`${res.data.name} module enabled.`);
      } else if (action.type === "toggle_window") {
        const res = await commands.toggleWindow(action.label);
        if (!isCurrentSession()) return;
        if (res.status === "error") {
          setError(res.error);
          return;
        }
      } else if (action.type === "navigate") {
        const res = await commands.navigateMainView(
          action.section,
          action.query ?? null,
        );
        if (!isCurrentSession()) return;
        if (res.status === "error") {
          setError(res.error);
          return;
        }
      } else if (action.type === "set_theme") {
        const res = await commands.updateShellSettings(
          action.theme,
          config?.startMinimized ?? false,
        );
        if (!isCurrentSession()) return;
        if (res.status === "error") {
          setError(res.error);
          return;
        }
        setConfig(res.data);
      }

      if (hideAfter && isCurrentSession()) {
        await commands.hideWindow("palette");
      }
    } finally {
      if (isCurrentSession()) {
        setExecuting(false);
        setExecutingId(null);
      }
    }
  };

  const handleKeyDown = (event: React.KeyboardEvent) => {
    if (event.key === "Escape") {
      event.preventDefault();
      openSeqRef.current += 1;
      setExecuting(false);
      setExecutingId(null);
      void commands.hideWindow("palette");
      return;
    }
    if (event.key === "ArrowDown") {
      event.preventDefault();
      const next = findNextSelectableIndex(filtered, activeIndex, 1);
      if (next !== -1) {
        setSelectedIndex(next);
      }
      return;
    }
    if (event.key === "ArrowUp") {
      event.preventDefault();
      const next = findNextSelectableIndex(filtered, activeIndex, -1);
      if (next !== -1) {
        setSelectedIndex(next);
      }
      return;
    }
    if (event.key === "Enter") {
      event.preventDefault();
      if (activeItem) {
        void runItem(activeItem);
      }
    }
  };

  const shortcutLabel =
    hotkeyStatus?.state === "registered" && hotkeyStatus.shortcut.trim()
      ? formatShortcutDisplay(hotkeyStatus.shortcut.trim())
      : "Ctrl+K";
  const isBrowsing = query.trim().length === 0;

  return (
    <div className="h-full w-full p-1.5" onKeyDown={handleKeyDown}>
      <main
        aria-busy={executing || undefined}
        className="caliber-squircle flex h-full w-full flex-col overflow-hidden rounded-2xl border border-[var(--border-default)] bg-[var(--surface-raised)] shadow-[0_1px_4px_var(--overlay-far)]"
      >
        {/* Search Input Row */}
        <div className="flex h-14 shrink-0 items-center gap-3 border-b border-[var(--border-subtle)] px-[1.125rem] forced-colors:focus-within:outline forced-colors:focus-within:outline-2 forced-colors:focus-within:-outline-offset-2 forced-colors:focus-within:outline-[Highlight]">
          {executing ? (
            <Loader2
              aria-hidden="true"
              className="h-4 w-4 shrink-0 animate-spin text-[var(--ink-secondary)]"
            />
          ) : (
            <Search
              aria-hidden="true"
              className="h-4 w-4 shrink-0 text-[var(--ink-muted)]"
            />
          )}
          <label htmlFor="palette-input" className="sr-only">
            Command Palette query
          </label>
          <input
            ref={inputRef}
            id="palette-input"
            type="text"
            role="combobox"
            aria-autocomplete="list"
            aria-expanded={filtered.length > 0}
            aria-controls={
              filtered.length > 0 ? "palette-listbox" : undefined
            }
            aria-activedescendant={activeOptionId}
            autoComplete="off"
            autoFocus
            value={query}
            onChange={(event) => {
              setQuery(event.target.value);
              setSelectedIndex(0);
              setError(null);
              setFeedback(null);
            }}
            placeholder="Type a command (e.g. mode focus, port 3000, awake 2h, clean cargo)..."
            className="w-full bg-transparent text-[1.0625rem] tracking-[-0.01em] text-[var(--ink-primary)] outline-none! placeholder:text-[var(--ink-muted)]"
          />
          <button
            type="button"
            aria-label={
              query.length > 0 ? "Clear search query" : "Close Command Palette"
            }
            title={
              query.length > 0 ? "Clear search query" : "Close Command Palette"
            }
            onClick={() => {
              if (query.length > 0) {
                setQuery("");
                setSelectedIndex(0);
                setError(null);
                setFeedback(null);
                inputRef.current?.focus();
              } else {
                void commands.hideWindow("palette");
              }
            }}
            className="caliber-pressable flex h-6 w-6 shrink-0 cursor-pointer items-center justify-center rounded-md text-[var(--ink-muted)] hover:bg-[var(--surface-hover)] hover:text-[var(--ink-primary)]"
          >
            <X aria-hidden="true" className="h-4 w-4" />
          </button>
        </div>

        {/* Inline Error or Dry-Run Feedback */}
        {error ? (
          <div
            role="alert"
            className="flex items-start justify-between gap-2 border-b border-[color-mix(in_oklab,var(--signal-danger)_30%,transparent)] bg-[var(--signal-danger-soft)] px-4 py-2 text-[0.875rem] text-[var(--signal-danger)]"
          >
            <span className="flex min-w-0 items-start gap-2">
              <AlertCircle
                aria-hidden="true"
                className="mt-0.5 h-4 w-4 shrink-0"
              />
              <span className="min-w-0 break-words leading-snug">
                {error.message}{" "}
                <code className="font-mono">({error.code})</code>
              </span>
            </span>
            <button
              type="button"
              aria-label="Dismiss palette error"
              onClick={() => setError(null)}
              className="mt-0.5 shrink-0 cursor-pointer rounded p-0.5 hover:bg-[var(--surface)]/50"
            >
              <X aria-hidden="true" className="h-3.5 w-3.5" />
            </button>
          </div>
        ) : feedback ? (
          <div
            role="status"
            className="flex items-start justify-between gap-2 border-b border-[color-mix(in_oklab,var(--signal-info)_30%,transparent)] bg-[var(--signal-info-soft)] px-4 py-2 text-[0.875rem] text-[var(--ink-primary)]"
          >
            <span className="min-w-0 break-words leading-snug">{feedback}</span>
            <button
              type="button"
              aria-label="Dismiss feedback"
              onClick={() => setFeedback(null)}
              className="mt-0.5 shrink-0 cursor-pointer rounded p-0.5 text-[var(--ink-muted)] hover:text-[var(--ink-primary)]"
            >
              <X aria-hidden="true" className="h-3.5 w-3.5" />
            </button>
          </div>
        ) : null}

        {/* Filtered Command Results */}
        <div className="caliber-scroll flex-1 p-2">
          {filtered.length === 0 ? (
            <div className="flex h-full flex-col items-center justify-center gap-1 text-center">
              <p className="text-[0.9375rem] font-medium text-[var(--ink-primary)]">
                No matching commands
              </p>
              <p className="text-[0.875rem] text-[var(--ink-muted)]">
                Try <code className="font-mono">mode focus</code>,{" "}
                <code className="font-mono">port 3000</code>,{" "}
                <code className="font-mono">awake 45m</code>, or{" "}
                <code className="font-mono">clean cargo</code>.
              </p>
            </div>
          ) : (
            <ul
              id="palette-listbox"
              role="listbox"
              aria-label="Commands"
              className="space-y-0.5"
            >
              {filtered.map((item, index) => {
                const Icon = iconFor(item.icon);
                const isSelected = index === activeIndex;
                const isExecutingItem = executingId === item.id;
                const isItemDisabled = Boolean(item.disabled) || executing;
                const prevGroup = index > 0 ? filtered[index - 1]?.group : null;
                const showGroupHeader = isBrowsing && item.group !== prevGroup;
                return (
                  <Fragment key={item.id}>
                    {showGroupHeader ? (
                      <li
                        role="presentation"
                        aria-hidden="true"
                        className={cn(
                          "px-2.5 pb-1 text-xs font-medium text-[var(--ink-muted)]",
                          index === 0 ? "pt-1" : "pt-2.5",
                        )}
                      >
                        {item.group}
                      </li>
                    ) : null}
                    <li
                      id={`palette-option-${item.id}`}
                      ref={(node) => {
                        if (node) {
                          optionRefs.current.set(item.id, node);
                        } else {
                          optionRefs.current.delete(item.id);
                        }
                      }}
                      role="option"
                      aria-selected={isSelected}
                      aria-disabled={isItemDisabled || undefined}
                      onMouseEnter={() => {
                        if (!item.disabled) {
                          setSelectedIndex(index);
                        }
                      }}
                      onMouseDown={(event) => {
                        event.preventDefault();
                      }}
                      onClick={() => {
                        if (!isItemDisabled) {
                          void runItem(item);
                        }
                      }}
                      className={cn(
                        "flex h-10 w-full items-center justify-between gap-3 rounded-[0.625rem] px-2.5 text-left select-none",
                        isItemDisabled
                          ? "cursor-default opacity-60"
                          : "cursor-pointer",
                        isSelected
                          ? "bg-[var(--surface-active)] text-[var(--ink-primary)] forced-colors:outline-2 forced-colors:-outline-offset-2 forced-colors:outline-[Highlight]"
                          : "text-[var(--ink-secondary)] hover:bg-[var(--surface-hover)]/60",
                      )}
                    >
                      <span className="flex min-w-0 items-center gap-3">
                        <span
                          className={cn(
                            "flex h-7 w-7 shrink-0 items-center justify-center rounded-md",
                            isSelected && !isItemDisabled
                              ? "bg-[var(--accent-solid)] text-[var(--accent-on-solid)]"
                              : "bg-[var(--fill)] text-[var(--ink-secondary)]",
                          )}
                        >
                          <Icon aria-hidden="true" className="h-4 w-4" />
                        </span>
                        <span className="flex min-w-0 items-baseline gap-2.5">
                          <span className="max-w-[60%] shrink-0 truncate text-[0.9375rem] font-medium text-[var(--ink-primary)]">
                            {item.label}
                          </span>
                          <span className="min-w-0 truncate text-[0.875rem] text-[var(--ink-muted)]">
                            {item.description}
                          </span>
                        </span>
                      </span>

                      <span className="flex shrink-0 items-center gap-2">
                        {!isBrowsing ? (
                          <span className="text-xs text-[var(--ink-muted)]">
                            {item.group}
                          </span>
                        ) : null}
                        {isExecutingItem ? (
                          <span className="inline-flex items-center gap-1 rounded-md bg-[var(--accent-soft)] px-1.5 py-0.5 text-xs font-medium text-[var(--accent)]">
                            <Loader2
                              aria-hidden="true"
                              className="h-3.5 w-3.5 animate-spin"
                            />
                            Running...
                          </span>
                        ) : item.badge ? (
                          <span className="rounded-md bg-[var(--fill)] px-1.5 py-0.5 text-xs text-[var(--ink-muted)]">
                            {item.badge}
                          </span>
                        ) : isSelected && !item.disabled ? (
                          <CornerDownLeft
                            aria-hidden="true"
                            className="h-4 w-4 text-[var(--ink-muted)]"
                          />
                        ) : null}
                      </span>
                    </li>
                  </Fragment>
                );
              })}
            </ul>
          )}
        </div>

        {/* Shortcut Legend Footer */}
        <footer className="flex h-10 shrink-0 items-center justify-between border-t border-[var(--border-subtle)] bg-[var(--fill)]/40 px-[1.125rem] text-xs text-[var(--ink-muted)]">
          <div className="flex items-center gap-4">
            <span className="inline-flex items-center gap-1.5">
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
