import { useCallback, useEffect, useRef, useState } from "react";
import { flushSync } from "react-dom";
import {
  Activity,
  AlertTriangle,
  Cpu,
  FileText,
  Minus,
  PanelLeftClose,
  PanelLeftOpen,
  PictureInPicture2,
  Search,
  Settings,
  ShieldCheck,
  Sparkles,
  Square,
  X,
  Zap,
  Copy,
} from "lucide-react";
import {
  commands,
  events,
  type AppBootstrap,
  type AppError,
  type AuditEntry,
  type MainSection,
  type ModuleId,
  type ModuleStatus,
  type ThemeMode,
  type WindowLabel,
} from "@/shared/ipc";
import { useThemeSync } from "@/shared/hooks/useThemeSync";
import { useWindowControls } from "@/shared/hooks/useWindowControls";
import { cn } from "@/shared/ui/cn";
import { Kbd } from "@/shared/ui/Kbd";
import { ModuleStateView } from "@/shared/ui/ModuleStateView";
import { StatusDot, type HealthTone } from "@/shared/ui/StatusDot";
import { HygieneView } from "@/modules/hygiene/HygieneView";
import { MonitorView } from "@/modules/monitor/MonitorView";
import { PowerView } from "@/modules/power/PowerView";
import { ProcessesView } from "@/modules/processes/ProcessesView";
import { AuditLogView } from "./views/AuditLogView";
import { SettingsView } from "./views/SettingsView";

type NavSection = MainSection;

interface NavItem {
  id: NavSection;
  label: string;
  shortcut: string;
  group: "workbench" | "system";
  icon: typeof Activity;
}

const NAV_ITEMS: readonly NavItem[] = [
  {
    id: "monitor",
    label: "Monitor",
    shortcut: "1",
    group: "workbench",
    icon: Activity,
  },
  {
    id: "power",
    label: "Power",
    shortcut: "2",
    group: "workbench",
    icon: Zap,
  },
  {
    id: "processes",
    label: "Processes",
    shortcut: "3",
    group: "workbench",
    icon: Cpu,
  },
  {
    id: "hygiene",
    label: "Hygiene",
    shortcut: "4",
    group: "workbench",
    icon: Sparkles,
  },
  {
    id: "audit",
    label: "Audit Log",
    shortcut: "5",
    group: "system",
    icon: FileText,
  },
  {
    id: "settings",
    label: "Settings",
    shortcut: "6",
    group: "system",
    icon: Settings,
  },
];

function isModuleSection(id: NavSection): id is ModuleId {
  return (
    id === "monitor" ||
    id === "power" ||
    id === "processes" ||
    id === "hygiene"
  );
}

function resolveHealthTone(mod: ModuleStatus | undefined): HealthTone {
  if (!mod || !mod.enabled || mod.health.state === "disabled") {
    return "disabled";
  }
  return mod.health.state;
}

function getCompactBreakpoint(): boolean {
  if (typeof window === "undefined" || typeof window.matchMedia !== "function") {
    return false;
  }
  return window.matchMedia("(max-width: 840px)").matches;
}

function CaliberMark() {
  return (
    <svg
      aria-hidden="true"
      viewBox="0 0 20 20"
      fill="none"
      className="h-4 w-4 shrink-0 text-[var(--ink-primary)]"
    >
      <circle
        cx="10"
        cy="10"
        r="7.25"
        stroke="currentColor"
        strokeWidth="1.5"
        opacity="0.85"
      />
      <path
        d="M10 2.75V5.25M10 14.75V17.25M2.75 10H5.25M14.75 10H17.25"
        stroke="currentColor"
        strokeWidth="1.5"
        strokeLinecap="round"
      />
      <circle cx="10" cy="10" r="2" fill="var(--accent)" />
    </svg>
  );
}

export function AppShell() {
  const [active, setActive] = useState<NavSection>("monitor");
  const [navQuery, setNavQuery] = useState<string | null>(null);
  const clearNavQuery = useCallback(() => setNavQuery(null), []);
  const [bootstrap, setBootstrap] = useState<AppBootstrap | null>(null);
  const [bootError, setBootError] = useState<AppError | null>(null);
  const [loadingBoot, setLoadingBoot] = useState(true);
  const [actionError, setActionError] = useState<AppError | null>(null);
  const [busyModule, setBusyModule] = useState<ModuleId | null>(null);
  const [savingSettings, setSavingSettings] = useState(false);
  const [savingHotkey, setSavingHotkey] = useState(false);

  const [auditEntries, setAuditEntries] = useState<AuditEntry[]>([]);
  const [loadingAudit, setLoadingAudit] = useState(false);
  const [auditError, setAuditError] = useState<AppError | null>(null);

  const [isCompactViewport, setIsCompactViewport] =
    useState<boolean>(getCompactBreakpoint);
  const [userRailCollapsed, setUserRailCollapsed] = useState<boolean | null>(
    null,
  );
  const railCollapsed = userRailCollapsed ?? isCompactViewport;

  const mainRef = useRef<HTMLElement | null>(null);
  const systemScheme = useThemeSync(bootstrap?.config.theme ?? "dark");
  const windowControls = useWindowControls();

  const navigateTo = (next: NavSection) => {
    if (next === active) return;

    const prefersReducedMotion =
      typeof window !== "undefined" &&
      typeof window.matchMedia === "function" &&
      window.matchMedia("(prefers-reduced-motion: reduce)").matches;

    const doc = document as Document & {
      startViewTransition?: (cb: () => void) => { finished: Promise<void> };
    };

    const routeFocus = () => {
      if (mainRef.current) {
        mainRef.current.scrollTop = 0;
      }
      const heading = mainRef.current?.querySelector<HTMLElement>("h1");
      heading?.focus({ preventScroll: true });
    };

    if (!prefersReducedMotion && typeof doc.startViewTransition === "function") {
      const transition = doc.startViewTransition(() => {
        flushSync(() => {
          setActive(next);
        });
      });
      void transition.finished.finally(routeFocus);
    } else {
      setActive(next);
      queueMicrotask(routeFocus);
    }
  };

  useEffect(() => {
    if (
      typeof window === "undefined" ||
      typeof window.matchMedia !== "function"
    ) {
      return;
    }
    const mq = window.matchMedia("(max-width: 840px)");
    const onChange = (event: MediaQueryListEvent) => {
      setIsCompactViewport(event.matches);
    };
    mq.addEventListener("change", onChange);
    return () => mq.removeEventListener("change", onChange);
  }, []);

  const loadBootstrap = async () => {
    setLoadingBoot(true);
    setBootError(null);
    const result = await commands.getAppBootstrap();
    if (result.status === "ok") {
      setBootstrap(result.data);
    } else {
      setBootError(result.error);
    }
    setLoadingBoot(false);
  };

  const loadAuditEntries = async () => {
    setLoadingAudit(true);
    setAuditError(null);
    const result = await commands.listAuditEntries(100);
    if (result.status === "ok") {
      setAuditEntries(result.data);
    } else {
      setAuditError(result.error);
    }
    setLoadingAudit(false);
  };

  useEffect(() => {
    let cancelled = false;

    const hydrate = async () => {
      const [bootResult, auditResult] = await Promise.all([
        commands.getAppBootstrap(),
        commands.listAuditEntries(100),
      ]);
      if (cancelled) return;

      if (bootResult.status === "ok") {
        setBootstrap(bootResult.data);
        setBootError(null);
      } else {
        setBootError(bootResult.error);
      }
      setLoadingBoot(false);

      if (auditResult.status === "ok") {
        setAuditEntries(auditResult.data);
        setAuditError(null);
      } else {
        setAuditError(auditResult.error);
      }
    };

    void hydrate();
    return () => {
      cancelled = true;
    };
  }, []);

  useEffect(() => {
    const activeItem = NAV_ITEMS.find((item) => item.id === active);
    document.title = activeItem ? `${activeItem.label} | Caliber` : "Caliber";
  }, [active]);

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (!event.ctrlKey || event.altKey || event.shiftKey) return;

      if (event.key.toLowerCase() === "k") {
        event.preventDefault();
        void commands.toggleWindow("palette");
        return;
      }

      if (event.key.toLowerCase() === "b") {
        event.preventDefault();
        setUserRailCollapsed((prev) => !(prev ?? isCompactViewport));
        return;
      }

      const item = NAV_ITEMS.find((entry) => entry.shortcut === event.key);
      if (item) {
        event.preventDefault();
        setActive(item.id);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [isCompactViewport]);

  useEffect(() => {
    let activeListener = true;
    const unlisteners: Array<() => void> = [];

    const subscribe = async () => {
      try {
        const unlistenHealth = await events.moduleHealthEvent.listen(
          (event) => {
            if (!activeListener) return;
            setBootstrap((prev) => {
              if (!prev) return prev;
              return {
                ...prev,
                modules: prev.modules.map((mod) =>
                  mod.id === event.payload.module
                    ? { ...mod, health: event.payload.health }
                    : mod,
                ),
              };
            });
          },
        );
        unlisteners.push(unlistenHealth);

        const unlistenAudit = await events.auditLogUpdatedEvent.listen(
          (event) => {
            if (!activeListener) return;
            setAuditEntries((prev) =>
              [event.payload.entry, ...prev].slice(0, 100),
            );
          },
        );
        unlisteners.push(unlistenAudit);

        const unlistenConfig = await events.configUpdatedEvent.listen(
          (event) => {
            if (!activeListener) return;
            setBootstrap((prev) =>
              prev ? { ...prev, config: event.payload.config } : prev,
            );
          },
        );
        unlisteners.push(unlistenConfig);

        const unlistenHotkey = await events.hotkeyStatusUpdatedEvent.listen(
          (event) => {
            if (!activeListener) return;
            setBootstrap((prev) =>
              prev ? { ...prev, hotkeyStatus: event.payload.status } : prev,
            );
          },
        );
        unlisteners.push(unlistenHotkey);

        const unlistenNavigate = await events.mainNavigateEvent.listen(
          (event) => {
            if (!activeListener) return;
            const target = event.payload.section;
            if (NAV_ITEMS.some((item) => item.id === target)) {
              setActive(target);
              setNavQuery(event.payload.query ?? null);
            }
          },
        );
        unlisteners.push(unlistenNavigate);
      } catch (err) {
        console.warn("Failed to subscribe to Caliber runtime events:", err);
      }
    };

    void subscribe();
    return () => {
      activeListener = false;
      for (const unlisten of unlisteners) {
        unlisten();
      }
    };
  }, []);

  const handleToggleModule = async (module: ModuleId, enabled: boolean) => {
    setBusyModule(module);
    setActionError(null);
    const result = await commands.setModuleEnabled(module, enabled);
    if (result.status === "ok") {
      setBootstrap((prev) => {
        if (!prev) return prev;
        return {
          ...prev,
          config: {
            ...prev.config,
            modules: { ...prev.config.modules, [module]: enabled },
          },
          modules: prev.modules.map((m) =>
            m.id === module ? result.data : m,
          ),
        };
      });
      void loadAuditEntries();
    } else {
      setActionError(result.error);
    }
    setBusyModule(null);
  };

  const handleUpdateShellSettings = async (
    theme: ThemeMode,
    startMinimized: boolean,
  ) => {
    setSavingSettings(true);
    setActionError(null);
    const result = await commands.updateShellSettings(theme, startMinimized);
    if (result.status === "ok") {
      setBootstrap((prev) =>
        prev ? { ...prev, config: result.data } : prev,
      );
      void loadAuditEntries();
    } else {
      setActionError(result.error);
    }
    setSavingSettings(false);
  };

  const handleToggleWindow = async (label: WindowLabel) => {
    setActionError(null);
    const result = await commands.toggleWindow(label);
    if (result.status === "error") {
      setActionError(result.error);
    }
  };

  const handleUpdatePaletteShortcut = async (shortcut: string) => {
    setSavingHotkey(true);
    setActionError(null);
    const result = await commands.updatePaletteShortcut(shortcut);
    if (result.status === "ok") {
      setBootstrap((prev) =>
        prev
          ? {
              ...prev,
              hotkeyStatus: result.data,
              config: {
                ...prev.config,
                paletteShortcut:
                  result.data.state === "registered"
                    ? result.data.shortcut
                    : result.data.state === "disabled"
                      ? ""
                      : prev.config.paletteShortcut,
              },
            }
          : prev,
      );
      void loadAuditEntries();
    } else {
      setActionError(result.error);
    }
    setSavingHotkey(false);
  };

  const findModule = (id: ModuleId): ModuleStatus =>
    bootstrap?.modules.find((m) => m.id === id) ?? {
      id,
      name: id,
      enabled: false,
      health: { state: "disabled" },
    };

  const workbenchItems = NAV_ITEMS.filter((i) => i.group === "workbench");
  const systemItems = NAV_ITEMS.filter((i) => i.group === "system");
  const enabledCount =
    bootstrap?.modules.filter((m) => m.enabled).length ?? 0;

  return (
    <div className="flex h-full w-full flex-col bg-[var(--chassis)] text-[var(--ink-primary)]">
      {/* Unified Frameless 40px Titlebar */}
      <header
        data-tauri-drag-region
        onDoubleClick={(event) => {
          if (event.target === event.currentTarget) {
            windowControls.toggleMaximize();
          }
        }}
        className="caliber-drag-region grid h-10 shrink-0 grid-cols-[minmax(140px,1fr)_minmax(200px,360px)_minmax(140px,1fr)] items-center gap-2 px-2.5"
      >
        <div className="flex min-w-0 items-center gap-2 pl-1">
          <CaliberMark />
          <span className="truncate text-[0.8125rem] font-semibold tracking-[-0.015em] text-[var(--ink-primary)]">
            Caliber
          </span>
          <span className="hidden rounded border border-[var(--border-subtle)] bg-[var(--well)] px-1.5 py-0.5 font-mono text-[0.6875rem] leading-none tabular-nums text-[var(--ink-muted)] sm:inline-block">
            v{bootstrap?.appVersion ?? "0.1.0"}
          </span>
          <button
            type="button"
            aria-label={railCollapsed ? "Expand sidebar" : "Collapse sidebar"}
            title={
              railCollapsed
                ? "Expand sidebar (Ctrl+B)"
                : "Collapse sidebar (Ctrl+B)"
            }
            onClick={() => setUserRailCollapsed(!railCollapsed)}
            className="caliber-no-drag caliber-pressable ml-1 flex h-6 w-6 cursor-pointer items-center justify-center rounded-md text-[var(--ink-muted)] hover:bg-[var(--surface-hover)] hover:text-[var(--ink-primary)]"
          >
            {railCollapsed ? (
              <PanelLeftOpen aria-hidden="true" className="h-3.5 w-3.5" />
            ) : (
              <PanelLeftClose aria-hidden="true" className="h-3.5 w-3.5" />
            )}
          </button>
        </div>

        {/* Centered Command Trigger Pill */}
        <button
          type="button"
          onClick={() => void handleToggleWindow("palette")}
          aria-label="Open Command Palette"
          className="caliber-no-drag caliber-pressable flex h-7 w-full cursor-pointer items-center justify-between gap-2 rounded-lg border border-[var(--border-subtle)] bg-[var(--surface)]/90 px-2.5 text-left text-xs text-[var(--ink-muted)] hover:border-[var(--border-default)] hover:bg-[var(--surface-raised)] hover:text-[var(--ink-secondary)]"
        >
          <span className="flex min-w-0 items-center gap-2">
            <Search aria-hidden="true" className="h-3.5 w-3.5 shrink-0" />
            <span className="truncate">Search commands, ports, power...</span>
          </span>
          <Kbd className="shrink-0">
            {bootstrap?.config.paletteShortcut?.trim() || "Ctrl+K"}
          </Kbd>
        </button>

        {/* Right Controls: Mini Mode + Window Caption Controls */}
        <div className="flex items-center justify-end gap-1">
          <button
            type="button"
            onClick={() => void handleToggleWindow("mini")}
            aria-label="Toggle Mini Mode overlay"
            title="Toggle Mini Mode"
            className="caliber-no-drag caliber-pressable flex h-7 cursor-pointer items-center gap-1.5 rounded-md px-2 text-xs font-medium text-[var(--ink-muted)] hover:bg-[var(--surface-hover)] hover:text-[var(--ink-primary)]"
          >
            <PictureInPicture2 aria-hidden="true" className="h-3.5 w-3.5" />
            <span className="hidden lg:inline">Mini</span>
          </button>

          <span
            aria-hidden="true"
            className="mx-1 h-3.5 w-px bg-[var(--border-subtle)]"
          />

          <div
            role="group"
            aria-label="Window controls"
            className="caliber-no-drag flex items-center gap-0.5"
          >
            <button
              type="button"
              aria-label="Minimize window"
              onClick={windowControls.minimize}
              className="flex h-7 w-8 cursor-pointer items-center justify-center rounded-md text-[var(--ink-muted)] transition-colors duration-100 hover:bg-[var(--surface-hover)] hover:text-[var(--ink-primary)]"
            >
              <Minus aria-hidden="true" className="h-3.5 w-3.5" />
            </button>
            <button
              type="button"
              aria-label={
                windowControls.isMaximized
                  ? "Restore window"
                  : "Maximize window"
              }
              onClick={windowControls.toggleMaximize}
              className="flex h-7 w-8 cursor-pointer items-center justify-center rounded-md text-[var(--ink-muted)] transition-colors duration-100 hover:bg-[var(--surface-hover)] hover:text-[var(--ink-primary)]"
            >
              {windowControls.isMaximized ? (
                <Copy aria-hidden="true" className="h-3 w-3" />
              ) : (
                <Square aria-hidden="true" className="h-3 w-3" />
              )}
            </button>
            <button
              type="button"
              aria-label="Close to tray"
              title="Close to tray"
              onClick={windowControls.close}
              className="flex h-7 w-8 cursor-pointer items-center justify-center rounded-md text-[var(--ink-muted)] transition-colors duration-100 hover:bg-[var(--signal-danger)] hover:text-white"
            >
              <X aria-hidden="true" className="h-3.5 w-3.5" />
            </button>
          </div>
        </div>
      </header>

      {/* Recessed Shell Body */}
      <div className="flex min-h-0 flex-1 gap-2 px-2 pb-2">
        {/* Collapsible Navigation Rail */}
        <aside
          className={cn(
            "flex shrink-0 flex-col justify-between transition-[width] duration-180 ease-[var(--ease-snappy)]",
            railCollapsed ? "w-12" : "w-52",
          )}
        >
          <nav
            aria-label="Workbench"
            className="caliber-scroll flex flex-1 flex-col gap-4 py-1"
          >
            <div className="space-y-0.5">
              {!railCollapsed ? (
                <p className="px-2.5 pb-1 text-[0.6875rem] font-medium tracking-[0.04em] text-[var(--ink-muted)] uppercase">
                  Workbench
                </p>
              ) : null}
              <ul className="space-y-0.5">
                {workbenchItems.map((item) => {
                  const Icon = item.icon;
                  const isCurrent = active === item.id;
                  const mod = isModuleSection(item.id)
                    ? bootstrap?.modules.find((m) => m.id === item.id)
                    : undefined;
                  const tone = resolveHealthTone(mod);

                  return (
                    <li key={item.id}>
                      <button
                        type="button"
                        aria-current={isCurrent ? "page" : undefined}
                        title={
                          railCollapsed
                            ? `${item.label} (Ctrl+${item.shortcut})`
                            : `Ctrl+${item.shortcut}`
                        }
                        onClick={() => navigateTo(item.id)}
                        className={cn(
                          "caliber-pressable group relative flex w-full cursor-pointer items-center rounded-lg border text-left text-[0.8125rem]",
                          railCollapsed
                            ? "justify-center px-0 py-2"
                            : "justify-between px-2.5 py-[0.4375rem]",
                          isCurrent
                            ? "border-[var(--border-subtle)] bg-[var(--surface-raised)] font-medium text-[var(--ink-primary)] shadow-[var(--shadow-control)]"
                            : "border-transparent text-[var(--ink-secondary)] hover:bg-[var(--surface-hover)]/70 hover:text-[var(--ink-primary)]",
                        )}
                      >
                        <span className="flex min-w-0 items-center gap-2.5">
                          <Icon
                            aria-hidden="true"
                            className={cn(
                              "h-4 w-4 shrink-0 transition-colors duration-150",
                              isCurrent
                                ? "text-[var(--ink-primary)]"
                                : "text-[var(--ink-muted)] group-hover:text-[var(--ink-secondary)]",
                            )}
                          />
                          {!railCollapsed ? (
                            <span className="truncate">{item.label}</span>
                          ) : (
                            <span className="sr-only">{item.label}</span>
                          )}
                        </span>

                        {!railCollapsed ? (
                          <StatusDot tone={tone} />
                        ) : (
                          <StatusDot
                            tone={tone}
                            className="absolute right-1.5 bottom-1.5 h-1.5 w-1.5"
                          />
                        )}
                      </button>
                    </li>
                  );
                })}
              </ul>
            </div>

            <div className="space-y-0.5">
              {!railCollapsed ? (
                <p className="px-2.5 pb-1 text-[0.6875rem] font-medium tracking-[0.04em] text-[var(--ink-muted)] uppercase">
                  System
                </p>
              ) : (
                <div
                  aria-hidden="true"
                  className="mx-2 my-1 h-px bg-[var(--border-subtle)]"
                />
              )}
              <ul className="space-y-0.5">
                {systemItems.map((item) => {
                  const Icon = item.icon;
                  const isCurrent = active === item.id;

                  return (
                    <li key={item.id}>
                      <button
                        type="button"
                        aria-current={isCurrent ? "page" : undefined}
                        title={
                          railCollapsed
                            ? `${item.label} (Ctrl+${item.shortcut})`
                            : `Ctrl+${item.shortcut}`
                        }
                        onClick={() => navigateTo(item.id)}
                        className={cn(
                          "caliber-pressable group flex w-full cursor-pointer items-center rounded-lg border text-left text-[0.8125rem]",
                          railCollapsed
                            ? "justify-center px-0 py-2"
                            : "justify-between px-2.5 py-[0.4375rem]",
                          isCurrent
                            ? "border-[var(--border-subtle)] bg-[var(--surface-raised)] font-medium text-[var(--ink-primary)] shadow-[var(--shadow-control)]"
                            : "border-transparent text-[var(--ink-secondary)] hover:bg-[var(--surface-hover)]/70 hover:text-[var(--ink-primary)]",
                        )}
                      >
                        <span className="flex min-w-0 items-center gap-2.5">
                          <Icon
                            aria-hidden="true"
                            className={cn(
                              "h-4 w-4 shrink-0 transition-colors duration-150",
                              isCurrent
                                ? "text-[var(--ink-primary)]"
                                : "text-[var(--ink-muted)] group-hover:text-[var(--ink-secondary)]",
                            )}
                          />
                          {!railCollapsed ? (
                            <span className="truncate">{item.label}</span>
                          ) : (
                            <span className="sr-only">{item.label}</span>
                          )}
                        </span>

                        {!railCollapsed &&
                        item.id === "audit" &&
                        auditEntries.length > 0 ? (
                          <span className="rounded-md bg-[var(--well)] px-1.5 py-0.5 font-mono text-[0.6875rem] leading-none tabular-nums text-[var(--ink-muted)]">
                            {auditEntries.length}
                          </span>
                        ) : null}
                      </button>
                    </li>
                  );
                })}
              </ul>
            </div>
          </nav>

          {/* Compact Trust Footer */}
          <footer
            className={cn(
              "mt-2 flex items-center gap-2 rounded-lg border border-[var(--border-subtle)] bg-[var(--well)]/60 py-2 text-[0.6875rem] text-[var(--ink-muted)]",
              railCollapsed ? "justify-center px-0" : "justify-between px-2.5",
            )}
            title="Standard User · Zero Kernel Drivers"
          >
            <span className="flex min-w-0 items-center gap-1.5">
              <ShieldCheck
                aria-hidden="true"
                className="h-3.5 w-3.5 shrink-0 text-[var(--signal-ok)]"
              />
              {!railCollapsed ? (
                <span className="truncate">Standard User · 0 Drivers</span>
              ) : null}
            </span>
            {!railCollapsed ? (
              <span className="shrink-0 font-mono tabular-nums text-[var(--ink-muted)]">
                {enabledCount}/4
              </span>
            ) : null}
          </footer>
        </aside>

        {/* Elevated Inset Workspace Sheet */}
        <main
          ref={mainRef}
          className="caliber-sheet caliber-workspace caliber-scroll min-w-0 flex-1"
        >
          <div className="caliber-view-pane mx-auto w-full max-w-[980px] px-5 py-5 @2xl:px-7 @2xl:py-6">
            {bootstrap?.configNotice ? (
              <div
                role="alert"
                className="mb-5 flex items-start gap-3 rounded-xl border border-[color-mix(in_oklab,var(--signal-warn)_32%,transparent)] bg-[var(--signal-warn-soft)] px-4 py-3 text-xs text-[var(--ink-primary)]"
              >
                <AlertTriangle
                  aria-hidden="true"
                  className="mt-0.5 h-4 w-4 shrink-0 text-[var(--signal-warn)]"
                />
                <div className="min-w-0 space-y-0.5">
                  <p className="font-semibold">Configuration Recovered</p>
                  <p className="text-[var(--ink-secondary)]">
                    {bootstrap.configNotice.message}
                  </p>
                </div>
              </div>
            ) : null}

            {actionError ? (
              <div
                role="alert"
                className="mb-5 flex items-center justify-between gap-3 rounded-xl border border-[color-mix(in_oklab,var(--signal-danger)_32%,transparent)] bg-[var(--signal-danger-soft)] px-4 py-2.5 text-xs text-[var(--signal-danger)]"
              >
                <span className="min-w-0">
                  {actionError.message}{" "}
                  <code className="font-mono">({actionError.code})</code>
                </span>
                <button
                  type="button"
                  aria-label="Dismiss error"
                  onClick={() => setActionError(null)}
                  className="cursor-pointer rounded p-1 text-[var(--signal-danger)] hover:bg-[var(--surface)]/50"
                >
                  <X aria-hidden="true" className="h-3.5 w-3.5" />
                </button>
              </div>
            ) : null}

            {loadingBoot ? (
              <ModuleStateView
                state="loading"
                title="Initializing Caliber"
                loadingLabel="Loading configuration and module health..."
              />
            ) : bootError || !bootstrap ? (
              <ModuleStateView
                state="error"
                title="Bootstrap Failed"
                error={bootError}
                actionLabel="Retry"
                onAction={() => void loadBootstrap()}
              />
            ) : active === "monitor" ? (
              <MonitorView
                status={findModule("monitor")}
                onEnable={() => void handleToggleModule("monitor", true)}
              />
            ) : active === "power" ? (
              <PowerView
                status={findModule("power")}
                onEnable={() => void handleToggleModule("power", true)}
              />
            ) : active === "processes" ? (
              <ProcessesView
                status={findModule("processes")}
                onEnable={() => void handleToggleModule("processes", true)}
                initialQuery={navQuery}
                onConsumeInitialQuery={clearNavQuery}
              />
            ) : active === "hygiene" ? (
              <HygieneView
                status={findModule("hygiene")}
                config={bootstrap.config.hygiene}
                onEnable={() => void handleToggleModule("hygiene", true)}
                initialQuery={navQuery}
                onConsumeInitialQuery={clearNavQuery}
              />
            ) : active === "audit" ? (
              <AuditLogView
                entries={auditEntries}
                loading={loadingAudit}
                error={auditError}
                onRefresh={() => void loadAuditEntries()}
              />
            ) : (
              <SettingsView
                config={bootstrap.config}
                modules={bootstrap.modules}
                hotkeyStatus={bootstrap.hotkeyStatus}
                systemScheme={systemScheme}
                busyModule={busyModule}
                savingSettings={savingSettings}
                savingHotkey={savingHotkey}
                onToggleModule={(id, enabled) =>
                  void handleToggleModule(id, enabled)
                }
                onUpdateShellSettings={(theme, min) =>
                  void handleUpdateShellSettings(theme, min)
                }
                onUpdatePaletteShortcut={(shortcut) =>
                  void handleUpdatePaletteShortcut(shortcut)
                }
                onToggleWindow={(label) => void handleToggleWindow(label)}
              />
            )}
          </div>
        </main>
      </div>
    </div>
  );
}
