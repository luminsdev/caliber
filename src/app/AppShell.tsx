import { useCallback, useEffect, useRef, useState } from "react";
import { flushSync } from "react-dom";
import {
  Activity,
  AlertTriangle,
  Copy,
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
} from "lucide-react";
import {
  commands,
  events,
  type AppError,
  type MainSection,
  type ModuleId,
  type ModuleStatus,
} from "@/shared/ipc";
import { useTauriEvent } from "@/shared/hooks/useTauriEvent";
import { useThemeSync } from "@/shared/hooks/useThemeSync";
import { useWindowControls } from "@/shared/hooks/useWindowControls";
import {
  encodeProcessesFocusLink,
  encodeProcessesLockLink,
  parseProcessesDeepLink,
} from "@/shared/navigation";
import { cn } from "@/shared/ui/cn";
import { ErrorBanner } from "@/shared/ui/ErrorBanner";
import { Kbd } from "@/shared/ui/Kbd";
import { resolveModuleHealthBadge } from "@/shared/ui/moduleState";
import { ModuleStateView } from "@/shared/ui/ModuleStateView";
import { StatusDot, type HealthTone } from "@/shared/ui/StatusDot";
import { ToastNotice } from "@/shared/ui/ToastNotice";
import { HygieneView, type HygieneTab } from "@/modules/hygiene/HygieneView";
import {
  EMPTY_HYGIENE_CACHE_STATE,
  type HygieneCacheState,
} from "@/modules/hygiene/useHygieneState";
import { MonitorView } from "@/modules/monitor/MonitorView";
import { PowerView } from "@/modules/power/PowerView";
import {
  ProcessesView,
  type ProcessesTab,
} from "@/modules/processes/ProcessesView";
import { SessionModePopover } from "./components/SessionModePopover";
import { formatBaselineRestore } from "./components/sessionModeMeta";
import { formatShortcutDisplay } from "./views/shortcutCapture";
import { useShellAuditLog } from "./useShellAuditLog";
import { useShellBootstrap } from "./useShellBootstrap";
import { useShellSession } from "./useShellSession";
import { AuditLogView } from "./views/AuditLogView";
import { CalibrationView } from "./views/CalibrationView";
import { SettingsView } from "./views/SettingsView";

type NavSection = MainSection;

interface NavigationRequest {
  section: MainSection;
  query: string | null;
  nonce: number;
}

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

const WORKBENCH_ITEMS = NAV_ITEMS.filter((item) => item.group === "workbench");
const SYSTEM_ITEMS = NAV_ITEMS.filter((item) => item.group === "system");

function isModuleSection(id: NavSection): id is ModuleId {
  return (
    id === "monitor" ||
    id === "power" ||
    id === "processes" ||
    id === "hygiene"
  );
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

interface SidebarNavItemProps {
  item: NavItem;
  isCurrent: boolean;
  railCollapsed: boolean;
  healthTone?: HealthTone;
  badgeCount?: number;
  onSelect: (id: NavSection) => void;
}

function SidebarNavItem({
  item,
  isCurrent,
  railCollapsed,
  healthTone,
  badgeCount,
  onSelect,
}: SidebarNavItemProps) {
  const Icon = item.icon;

  return (
    <li>
      <button
        type="button"
        aria-current={isCurrent ? "page" : undefined}
        title={
          railCollapsed
            ? `${item.label} (Ctrl+${item.shortcut})`
            : `Ctrl+${item.shortcut}`
        }
        onClick={() => onSelect(item.id)}
        className={cn(
          "caliber-pressable group relative flex w-full cursor-pointer items-center rounded-lg border text-left text-[0.875rem]",
          railCollapsed
            ? "justify-center px-0 py-2"
            : "justify-between px-2.5 py-[0.4375rem]",
          isCurrent
            ? "border-[var(--border-subtle)] bg-[var(--surface-raised)] font-medium text-[var(--ink-primary)] shadow-[var(--shadow-control)] forced-colors:border-[Highlight] forced-colors:bg-[Highlight] forced-colors:text-[HighlightText]"
            : "border-transparent text-[var(--ink-secondary)] hover:bg-[var(--surface-hover)]/70 hover:text-[var(--ink-primary)] forced-colors:hover:border-[Highlight]",
        )}
      >
        <span className="flex min-w-0 items-center gap-2.5">
          <Icon
            aria-hidden="true"
            className={cn(
              "h-4 w-4 shrink-0 transition-colors duration-150",
              isCurrent
                ? "text-[var(--ink-primary)] forced-colors:text-[HighlightText]"
                : "text-[var(--ink-muted)] group-hover:text-[var(--ink-secondary)]",
            )}
          />
          {!railCollapsed ? (
            <span className="truncate">{item.label}</span>
          ) : (
            <span className="sr-only">{item.label}</span>
          )}
        </span>

        {healthTone ? (
          !railCollapsed ? (
            <StatusDot
              tone={healthTone}
              className={
                isCurrent ? "forced-colors:border-[HighlightText]" : undefined
              }
            />
          ) : (
            <StatusDot
              tone={healthTone}
              className={cn(
                "absolute right-1.5 bottom-1.5 h-1.5 w-1.5",
                isCurrent && "forced-colors:border-[HighlightText]",
              )}
            />
          )
        ) : !railCollapsed && badgeCount && badgeCount > 0 ? (
          <span
            className={cn(
              "rounded-md bg-[var(--well)] px-1.5 py-0.5 font-mono text-xs leading-none tabular-nums text-[var(--ink-muted)]",
              isCurrent &&
                "forced-colors:border forced-colors:border-[HighlightText] forced-colors:bg-transparent forced-colors:text-[HighlightText]",
            )}
          >
            {badgeCount}
          </span>
        ) : null}
      </button>
    </li>
  );
}

export function AppShell() {
  const [active, setActive] = useState<NavSection>("monitor");
  const [processesTab, setProcessesTab] = useState<ProcessesTab>("ports");
  const [hygieneTab, setHygieneTab] = useState<HygieneTab>("caches");
  const [hygieneCacheState, setHygieneCacheState] = useState<HygieneCacheState>(
    EMPTY_HYGIENE_CACHE_STATE,
  );
  const [navRequest, setNavRequest] = useState<NavigationRequest>({
    section: "monitor",
    query: null,
    nonce: 0,
  });
  const navNonceRef = useRef(0);
  const clearNavQuery = useCallback(() => {
    setNavRequest((prev) =>
      prev.query === null ? prev : { ...prev, query: null },
    );
  }, []);

  const [actionError, setActionError] = useState<AppError | null>(null);
  const {
    bootstrap,
    bootError,
    loadingBoot,
    busyModules,
    savingSettings,
    savingMonitorSettings,
    savingHotkey,
    hotkeyError,
    loadBootstrap,
    toggleModule,
    updateShellSettings,
    updateMonitorConfig,
    updateHygieneConfig,
    setCalibrationDismissed,
    toggleWindow,
    updatePaletteShortcut,
    clearHotkeyError,
    applyConfigUpdate,
  } = useShellBootstrap({ onActionError: setActionError });

  const {
    auditEntries,
    loadingAudit,
    auditError,
    undoingEntryId,
    auditUndoError,
    shellNotice,
    shellUndoing,
    loadAuditEntries,
    undoAuditEntry,
    dismissAuditUndoError,
    dismissShellNotice,
  } = useShellAuditLog({
    activeSection: active,
    onActionError: setActionError,
  });

  const {
    session,
    busySession,
    savingSessionProfiles,
    sessionNotice,
    startSessionMode,
    endSessionMode,
    dismissRecoveredSession,
    updateSessionProfiles,
    dismissSessionNotice,
  } = useShellSession({
    bootstrapSession: bootstrap?.session ?? null,
    onActionError: setActionError,
    onConfigUpdated: applyConfigUpdate,
    onNoticePushed: dismissShellNotice,
  });
  const [dismissedSessionResetNotice, setDismissedSessionResetNotice] =
    useState<string | null>(null);

  const hygieneModule = bootstrap?.modules.find((m) => m.id === "hygiene");
  const hygieneDisabled =
    hygieneModule !== undefined &&
    (!hygieneModule.enabled || hygieneModule.health.state === "disabled");
  const [prevHygieneDisabled, setPrevHygieneDisabled] =
    useState(hygieneDisabled);
  if (hygieneDisabled !== prevHygieneDisabled) {
    setPrevHygieneDisabled(hygieneDisabled);
    if (hygieneDisabled) {
      setHygieneCacheState(EMPTY_HYGIENE_CACHE_STATE);
    }
  }

  const [isCompactViewport, setIsCompactViewport] =
    useState<boolean>(getCompactBreakpoint);
  const [userRailCollapsed, setUserRailCollapsed] = useState<boolean | null>(
    null,
  );
  const railCollapsed = userRailCollapsed ?? isCompactViewport;

  const mainRef = useRef<HTMLElement | null>(null);
  const scrollPositionsRef = useRef<Partial<Record<NavSection, number>>>({});
  const systemScheme = useThemeSync(bootstrap?.config.theme);
  const windowControls = useWindowControls();

  const navigateTo = useCallback(
    (next: NavSection, query: string | null = null) => {
      if (next === "processes") {
        const parsed = parseProcessesDeepLink(query);
        if (parsed?.kind === "port") {
          setProcessesTab("ports");
        } else if (parsed?.kind === "top" || parsed?.kind === "focus") {
          setProcessesTab("processes");
        } else if (parsed?.kind === "lock") {
          setProcessesTab("locks");
        }
      } else if (next === "hygiene") {
        if (query === "startup") {
          setHygieneTab("startup");
        } else if (query?.startsWith("clean:")) {
          setHygieneTab("caches");
        }
      }

      const nonce = ++navNonceRef.current;
      setNavRequest({ section: next, query, nonce });

      const prefersReducedMotion =
        typeof window !== "undefined" &&
        typeof window.matchMedia === "function" &&
        window.matchMedia("(prefers-reduced-motion: reduce)").matches;

      if (next === active) {
        if (query === null && mainRef.current && mainRef.current.scrollTop > 0) {
          scrollPositionsRef.current[active] = 0;
          if (typeof mainRef.current.scrollTo === "function") {
            mainRef.current.scrollTo({
              top: 0,
              behavior: prefersReducedMotion ? "auto" : "smooth",
            });
          } else {
            mainRef.current.scrollTop = 0;
          }
        }
        return;
      }

      if (mainRef.current) {
        scrollPositionsRef.current[active] = mainRef.current.scrollTop;
      }
      const targetScrollTop =
        query !== null ? 0 : (scrollPositionsRef.current[next] ?? 0);

      const doc = document as Document & {
        startViewTransition?: (cb: () => void) => { finished: Promise<void> };
      };

      const routeFocus = () => {
        const heading = mainRef.current?.querySelector<HTMLElement>("h1");
        heading?.focus({ preventScroll: true });
      };

      if (
        !prefersReducedMotion &&
        typeof doc.startViewTransition === "function"
      ) {
        const transition = doc.startViewTransition(() => {
          flushSync(() => {
            setActive(next);
          });
          if (mainRef.current) {
            mainRef.current.scrollTop = targetScrollTop;
          }
        });
        void transition.finished.finally(routeFocus);
      } else {
        setActive(next);
        queueMicrotask(() => {
          if (mainRef.current) {
            mainRef.current.scrollTop = targetScrollTop;
          }
          routeFocus();
        });
      }
    },
    [active],
  );

  const handleOpenSettings = useCallback(() => {
    navigateTo("settings");
  }, [navigateTo]);

  const handleOpenPower = useCallback(() => {
    navigateTo("power");
  }, [navigateTo]);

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

  useEffect(() => {
    if (active === "calibration") {
      document.title = "System Calibration | Caliber";
      return;
    }
    const activeItem = NAV_ITEMS.find((item) => item.id === active);
    document.title = activeItem ? `${activeItem.label} | Caliber` : "Caliber";
  }, [active]);

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.defaultPrevented) return;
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
        navigateTo(item.id);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [isCompactViewport, navigateTo]);

  useTauriEvent(events.mainNavigateEvent, (payload) => {
    if (
      payload.section === "calibration" ||
      NAV_ITEMS.some((item) => item.id === payload.section)
    ) {
      navigateTo(payload.section, payload.query ?? null);
    }
  });

  useTauriEvent(events.trayActionErrorEvent, (payload) => {
    setActionError(payload.error);
  });

  const findModule = (id: ModuleId): ModuleStatus =>
    bootstrap?.modules.find((m) => m.id === id) ?? {
      id,
      name: id,
      enabled: false,
      health: { state: "disabled" },
    };

  const enabledCount =
    bootstrap?.modules.filter((m) => m.enabled).length ?? 0;

  const paletteShortcutBadge =
    bootstrap?.hotkeyStatus.state === "registered" &&
    bootstrap.hotkeyStatus.shortcut.trim()
      ? formatShortcutDisplay(bootstrap.hotkeyStatus.shortcut.trim())
      : "Ctrl+K";

  const recoverableKnobs =
    session.status === "recovered"
      ? session.knobs.filter(
          (k) => k.status !== "overridden" && k.undoAction !== null,
        )
      : [];

  return (
    <div className="flex h-full w-full flex-col bg-[var(--chassis)] text-[var(--ink-primary)]">
      {/* Unified Frameless 44px Titlebar */}
      <header
        data-tauri-drag-region
        onDoubleClick={(event) => {
          if (event.target === event.currentTarget) {
            windowControls.toggleMaximize();
          }
        }}
        className="caliber-drag-region grid h-11 shrink-0 grid-cols-[auto_minmax(0,1fr)_auto] min-[1080px]:grid-cols-[minmax(0,1fr)_minmax(220px,400px)_minmax(0,1fr)] items-center gap-2 px-2.5"
      >
        <div className="flex min-w-0 items-center gap-2 pl-1">
          <CaliberMark />
          <span className="truncate text-[0.875rem] font-semibold tracking-[-0.015em] text-[var(--ink-primary)]">
            Caliber
          </span>
          <span className="hidden rounded border border-[var(--border-subtle)] bg-[var(--well)] px-1.5 py-0.5 font-mono text-xs leading-none tabular-nums text-[var(--ink-muted)] md:inline-block">
            v{bootstrap?.appVersion ?? "1.1.2"}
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
          onClick={() => void toggleWindow("palette")}
          aria-label="Open Command Palette"
          className="caliber-no-drag caliber-pressable flex h-8 w-full min-w-0 max-w-[400px] cursor-pointer items-center justify-between gap-2 justify-self-center rounded-lg border border-[var(--border-subtle)] bg-[var(--surface)]/90 px-3 text-left text-[0.8125rem] text-[var(--ink-muted)] hover:border-[var(--border-default)] hover:bg-[var(--surface-raised)] hover:text-[var(--ink-secondary)]"
        >
          <span className="flex min-w-0 items-center gap-2">
            <Search aria-hidden="true" className="h-3.5 w-3.5 shrink-0" />
            <span className="truncate">Search commands, ports, power...</span>
          </span>
          <Kbd className="shrink-0">{paletteShortcutBadge}</Kbd>
        </button>

        {/* Right Controls: Session Mode + Mini Mode + Window Caption Controls */}
        <div className="flex shrink-0 items-center justify-end gap-1">
          <SessionModePopover
            session={session}
            profiles={bootstrap?.config.sessions ?? null}
            busy={busySession}
            onStartMode={startSessionMode}
            onEndSession={endSessionMode}
            onDismissRecovered={dismissRecoveredSession}
          />

          <button
            type="button"
            onClick={() => void toggleWindow("mini")}
            aria-label="Toggle Mini Mode overlay"
            title="Toggle Mini Mode"
            className="caliber-no-drag caliber-pressable flex h-8 cursor-pointer items-center gap-1.5 rounded-md px-2.5 text-[0.8125rem] font-medium text-[var(--ink-muted)] hover:bg-[var(--surface-hover)] hover:text-[var(--ink-primary)]"
          >
            <PictureInPicture2 aria-hidden="true" className="h-3.5 w-3.5" />
            <span className="hidden lg:inline">Mini</span>
          </button>

          <span
            aria-hidden="true"
            className="mx-1 h-4 w-px bg-[var(--border-subtle)]"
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
              className="flex h-8 w-9 cursor-pointer items-center justify-center rounded-md text-[var(--ink-muted)] transition-colors duration-100 hover:bg-[var(--surface-hover)] hover:text-[var(--ink-primary)]"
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
              className="flex h-8 w-9 cursor-pointer items-center justify-center rounded-md text-[var(--ink-muted)] transition-colors duration-100 hover:bg-[var(--surface-hover)] hover:text-[var(--ink-primary)]"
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
              className="flex h-8 w-9 cursor-pointer items-center justify-center rounded-md text-[var(--ink-muted)] transition-colors duration-100 hover:bg-[var(--signal-danger)] hover:text-white forced-colors:hover:bg-[Highlight] forced-colors:hover:text-[HighlightText]"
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
            "flex shrink-0 flex-col justify-between",
            railCollapsed ? "w-12" : "w-56",
          )}
        >
          <nav
            aria-label="Workbench"
            className="caliber-scroll flex flex-1 flex-col gap-4 py-1"
          >
            <div className="space-y-0.5">
              {!railCollapsed ? (
                <p className="px-2.5 pb-1 text-xs font-medium tracking-[0.04em] text-[var(--ink-muted)] uppercase">
                  Workbench
                </p>
              ) : null}
              <ul className="space-y-0.5">
                {WORKBENCH_ITEMS.map((item) => {
                  const mod = isModuleSection(item.id)
                    ? bootstrap?.modules.find((m) => m.id === item.id)
                    : undefined;
                  return (
                    <SidebarNavItem
                      key={item.id}
                      item={item}
                      isCurrent={active === item.id}
                      railCollapsed={railCollapsed}
                      healthTone={
                        mod ? resolveModuleHealthBadge(mod).tone : "disabled"
                      }
                      onSelect={navigateTo}
                    />
                  );
                })}
              </ul>
            </div>

            <div className="space-y-0.5">
              {!railCollapsed ? (
                <p className="px-2.5 pb-1 text-xs font-medium tracking-[0.04em] text-[var(--ink-muted)] uppercase">
                  System
                </p>
              ) : (
                <div
                  aria-hidden="true"
                  className="mx-2 my-1 h-px bg-[var(--border-subtle)]"
                />
              )}
              <ul className="space-y-0.5">
                {SYSTEM_ITEMS.map((item) => (
                  <SidebarNavItem
                    key={item.id}
                    item={item}
                    isCurrent={active === item.id}
                    railCollapsed={railCollapsed}
                    badgeCount={
                      item.id === "audit" ? auditEntries.length : undefined
                    }
                    onSelect={navigateTo}
                  />
                ))}
              </ul>
            </div>
          </nav>

          {/* Interactive Trust Footer (re-opens System Calibration) */}
          <footer className="mt-2">
            <button
              type="button"
              onClick={() => navigateTo("calibration")}
              aria-current={active === "calibration" ? "page" : undefined}
              title="Open System Calibration · Standard User · Zero Kernel Drivers"
              className={cn(
                "caliber-pressable flex w-full cursor-pointer items-center gap-2 rounded-lg border py-2 text-left text-xs transition-colors duration-100",
                railCollapsed ? "justify-center px-0" : "justify-between px-2.5",
                active === "calibration"
                  ? "border-[var(--border-default)] bg-[var(--surface-raised)] font-medium text-[var(--ink-primary)] shadow-[var(--shadow-control)] forced-colors:border-[Highlight] forced-colors:bg-[Highlight] forced-colors:text-[HighlightText]"
                  : "border-[var(--border-subtle)] bg-[var(--well)]/60 text-[var(--ink-muted)] hover:border-[var(--border-default)] hover:bg-[var(--surface-hover)]/70 hover:text-[var(--ink-primary)]",
              )}
            >
              <span className="flex min-w-0 items-center gap-1.5">
                <ShieldCheck
                  aria-hidden="true"
                  className={cn(
                    "h-3.5 w-3.5 shrink-0 text-[var(--signal-ok)]",
                    active === "calibration" && "forced-colors:text-[HighlightText]",
                  )}
                />
                {!railCollapsed ? (
                  <span className="truncate">Standard User · 0 Drivers</span>
                ) : (
                  <span className="sr-only">
                    Open System Calibration (Standard User · 0 Drivers)
                  </span>
                )}
              </span>
              {!railCollapsed ? (
                <span
                  className={cn(
                    "shrink-0 font-mono tabular-nums text-[var(--ink-muted)]",
                    active === "calibration" && "forced-colors:text-[HighlightText]",
                  )}
                >
                  {enabledCount}/4
                </span>
              ) : null}
            </button>
          </footer>
        </aside>

        {/* Elevated Inset Workspace Sheet */}
        <main
          ref={mainRef}
          data-session-mode={
            session.status === "active" && session.mode
              ? session.mode
              : session.status === "recovered"
                ? "recovered"
                : undefined
          }
          className="caliber-sheet caliber-workspace caliber-workspace-viewport caliber-scroll min-w-0 flex-1"
        >
          <div className="mx-auto w-full max-w-[1240px] px-5 py-5 @2xl:px-7 @2xl:py-6">
            {bootstrap?.configNotice ? (
              <div
                role="alert"
                className="mb-5 flex items-start gap-3 rounded-xl border border-[color-mix(in_oklab,var(--signal-warn)_32%,transparent)] bg-[var(--signal-warn-soft)] px-4 py-3 text-[0.8125rem] text-[var(--ink-primary)]"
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

            {session.status === "recovered" ? (
              <div
                role="alert"
                className="mb-5 flex flex-wrap items-center justify-between gap-3 rounded-xl border border-[color-mix(in_oklab,var(--signal-warn)_32%,transparent)] bg-[var(--signal-warn-soft)] px-4 py-3 text-[0.8125rem] text-[var(--ink-primary)]"
              >
                <div className="flex min-w-0 items-start gap-3">
                  <AlertTriangle
                    aria-hidden="true"
                    className="mt-0.5 h-4 w-4 shrink-0 text-[var(--signal-warn)]"
                  />
                  <div className="min-w-0 space-y-0.5">
                    <p className="font-semibold">Session Recovered</p>
                    <p className="text-[var(--ink-secondary)]">
                      Previous{" "}
                      {session.mode === "present"
                        ? "Presentation"
                        : session.mode
                          ? session.mode.charAt(0).toUpperCase() +
                            session.mode.slice(1)
                          : "Session"}{" "}
                      session was interrupted before ending.{" "}
                      <span className="tabular-nums">
                        {recoverableKnobs.length}
                      </span>{" "}
                      {recoverableKnobs.length === 1 ? "setting" : "settings"}{" "}
                      can be restored.
                    </p>
                    {recoverableKnobs.length > 0 ? (
                      <ul
                        aria-label="Recoverable session settings"
                        className="flex flex-wrap gap-1.5 pt-1"
                      >
                        {recoverableKnobs.map((knob) => (
                          <li
                            key={knob.id}
                            className="inline-flex items-center gap-1 rounded-md border border-[color-mix(in_oklab,var(--signal-warn)_28%,transparent)] bg-[var(--surface)]/75 px-2 py-0.5 text-xs text-[var(--ink-primary)]"
                          >
                            <span className="font-medium">{knob.label}</span>
                            <span
                              aria-hidden="true"
                              className="text-[var(--ink-muted)]"
                            >
                              →
                            </span>
                            <span className="text-[var(--ink-secondary)]">
                              {knob.undoAction
                                ? formatBaselineRestore(knob.undoAction)
                                : knob.targetSummary}
                            </span>
                          </li>
                        ))}
                      </ul>
                    ) : null}
                  </div>
                </div>
                <div className="flex shrink-0 items-center gap-2">
                  <button
                    type="button"
                    disabled={busySession}
                    onClick={() => void dismissRecoveredSession()}
                    className="caliber-pressable cursor-pointer rounded-lg border border-[var(--border-default)] bg-[var(--surface-raised)] px-3 py-1.5 text-xs font-medium text-[var(--ink-primary)] hover:bg-[var(--surface-hover)] disabled:cursor-not-allowed disabled:opacity-50"
                  >
                    Keep Current State
                  </button>
                  <button
                    type="button"
                    disabled={busySession}
                    onClick={() => void endSessionMode()}
                    className="caliber-pressable cursor-pointer rounded-lg bg-[var(--accent-solid)] px-3 py-1.5 text-xs font-medium text-[var(--accent-on-solid)] hover:bg-[var(--accent-solid-hover)] disabled:cursor-not-allowed disabled:opacity-50"
                  >
                    Restore Baseline
                  </button>
                </div>
              </div>
            ) : session.notice &&
              session.notice !== dismissedSessionResetNotice ? (
              <div
                role="alert"
                className="mb-5 flex items-start justify-between gap-3 rounded-xl border border-[color-mix(in_oklab,var(--signal-warn)_32%,transparent)] bg-[var(--signal-warn-soft)] px-4 py-3 text-[0.8125rem] text-[var(--ink-primary)]"
              >
                <div className="flex min-w-0 items-start gap-3">
                  <AlertTriangle
                    aria-hidden="true"
                    className="mt-0.5 h-4 w-4 shrink-0 text-[var(--signal-warn)]"
                  />
                  <div className="min-w-0 space-y-0.5">
                    <p className="font-semibold">Session State Reset</p>
                    <p className="text-[var(--ink-secondary)]">
                      {session.notice}
                    </p>
                  </div>
                </div>
                <button
                  type="button"
                  aria-label="Dismiss session state notice"
                  onClick={() => setDismissedSessionResetNotice(session.notice)}
                  className="caliber-pressable flex h-6 w-6 shrink-0 cursor-pointer items-center justify-center rounded-md text-[var(--ink-muted)] hover:bg-[var(--surface-hover)] hover:text-[var(--ink-primary)]"
                >
                  <X aria-hidden="true" className="h-3.5 w-3.5" />
                </button>
              </div>
            ) : null}

            {bootstrap &&
            !bootstrap.config.calibration.dismissed &&
            active !== "calibration" ? (
              <div
                role="region"
                aria-label="First-run system calibration"
                className="mb-5 flex flex-wrap items-center justify-between gap-3 rounded-xl border border-[var(--border-subtle)] bg-[var(--surface-raised)] px-4 py-2.5 text-[0.8125rem] text-[var(--ink-primary)]"
              >
                <div className="flex min-w-0 items-center gap-2.5">
                  <ShieldCheck
                    aria-hidden="true"
                    className="h-4 w-4 shrink-0 text-[var(--signal-ok)]"
                  />
                  <p className="min-w-0 truncate">
                    <span className="font-semibold">System Calibration</span>
                    <span className="text-[var(--ink-secondary)]">
                      {" "}
                      — Verify shortcuts, optional sensors, and reversible
                      controls.
                    </span>
                  </p>
                </div>
                <div className="flex shrink-0 items-center gap-2">
                  <button
                    type="button"
                    onClick={() => navigateTo("calibration")}
                    className="caliber-pressable cursor-pointer rounded-lg bg-[var(--accent-solid)] px-3 py-1 text-xs font-medium text-[var(--accent-on-solid)] hover:bg-[var(--accent-solid-hover)]"
                  >
                    Open Checklist
                  </button>
                  <button
                    type="button"
                    onClick={() => void setCalibrationDismissed(true)}
                    className="caliber-pressable cursor-pointer rounded-lg border border-[var(--border-default)] bg-[var(--surface)] px-2.5 py-1 text-xs font-medium text-[var(--ink-secondary)] hover:border-[var(--border-strong)] hover:bg-[var(--surface-hover)] hover:text-[var(--ink-primary)]"
                  >
                    Dismiss
                  </button>
                </div>
              </div>
            ) : null}

            <ErrorBanner
              error={actionError}
              onDismiss={() => setActionError(null)}
              className="mb-5"
            />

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
                config={bootstrap.config.monitor}
                onEnable={() => void toggleModule("monitor", true)}
                onOpenMini={() => void toggleWindow("mini")}
                onOpenSettings={handleOpenSettings}
                onInspectProcesses={(deepLinkQuery) =>
                  navigateTo("processes", deepLinkQuery)
                }
                onOpenPower={handleOpenPower}
              />
            ) : active === "power" ? (
              <PowerView
                status={findModule("power")}
                onEnable={() => void toggleModule("power", true)}
              />
            ) : active === "processes" ? (
              <ProcessesView
                status={findModule("processes")}
                onEnable={() => void toggleModule("processes", true)}
                activeTab={processesTab}
                onTabChange={setProcessesTab}
                initialQuery={
                  navRequest.section === "processes" ? navRequest.query : null
                }
                initialQueryNonce={
                  navRequest.section === "processes"
                    ? navRequest.nonce
                    : undefined
                }
                onConsumeInitialQuery={clearNavQuery}
              />
            ) : active === "hygiene" ? (
              <HygieneView
                status={findModule("hygiene")}
                config={bootstrap.config.hygiene}
                onEnable={() => void toggleModule("hygiene", true)}
                activeTab={hygieneTab}
                onTabChange={setHygieneTab}
                persistedCacheState={hygieneCacheState}
                onCacheStateChange={setHygieneCacheState}
                initialQuery={
                  navRequest.section === "hygiene" ? navRequest.query : null
                }
                initialQueryNonce={
                  navRequest.section === "hygiene"
                    ? navRequest.nonce
                    : undefined
                }
                onConsumeInitialQuery={clearNavQuery}
                onInspectLockedPaths={(paths) =>
                  navigateTo("processes", encodeProcessesLockLink(paths))
                }
                onInspectProcess={(pid, processName) =>
                  navigateTo(
                    "processes",
                    encodeProcessesFocusLink("memory", pid, processName),
                  )
                }
                onConfigUpdated={applyConfigUpdate}
              />
            ) : active === "audit" ? (
              <AuditLogView
                entries={auditEntries}
                loading={loadingAudit}
                error={auditError}
                undoingEntryId={undoingEntryId}
                undoError={auditUndoError}
                onRefresh={() => void loadAuditEntries()}
                onUndoEntry={(entry) =>
                  void undoAuditEntry(entry, "audit_view")
                }
                onDismissUndoError={dismissAuditUndoError}
              />
            ) : active === "calibration" ? (
              <CalibrationView
                config={bootstrap.config}
                hotkeyStatus={bootstrap.hotkeyStatus}
                hotkeyError={hotkeyError}
                session={session}
                auditEntries={auditEntries}
                savingHotkey={savingHotkey}
                busyModules={busyModules}
                onUpdatePaletteShortcut={updatePaletteShortcut}
                onDismissHotkeyError={clearHotkeyError}
                onUpdateHygieneConfig={updateHygieneConfig}
                onToggleModule={toggleModule}
                onToggleWindow={(label) => void toggleWindow(label)}
                onSetDismissed={setCalibrationDismissed}
                onNavigate={(section) => navigateTo(section)}
              />
            ) : (
              <SettingsView
                appVersion={bootstrap.appVersion}
                config={bootstrap.config}
                modules={bootstrap.modules}
                hotkeyStatus={bootstrap.hotkeyStatus}
                hotkeyError={hotkeyError}
                systemScheme={systemScheme}
                busyModules={busyModules}
                savingSettings={savingSettings}
                savingMonitorSettings={savingMonitorSettings}
                savingHotkey={savingHotkey}
                savingSessionProfiles={savingSessionProfiles}
                onToggleModule={(id, enabled) => void toggleModule(id, enabled)}
                onUpdateShellSettings={(theme, min) =>
                  void updateShellSettings(theme, min)
                }
                onUpdateMonitorConfig={updateMonitorConfig}
                onUpdatePaletteShortcut={updatePaletteShortcut}
                onDismissHotkeyError={clearHotkeyError}
                onUpdateSessionProfiles={updateSessionProfiles}
                onToggleWindow={(label) => void toggleWindow(label)}
                onOpenCalibration={() => navigateTo("calibration")}
              />
            )}
          </div>
        </main>
      </div>

      <ToastNotice
        message={sessionNotice?.message ?? shellNotice?.message ?? null}
        noticeKey={
          sessionNotice
            ? sessionNotice.key * 2 + 1
            : shellNotice
              ? shellNotice.key * 2
              : undefined
        }
        tone={sessionNotice?.tone ?? "ok"}
        details={sessionNotice?.details}
        regionLabel="System notifications"
        actionLabel={
          !sessionNotice && shellNotice?.undoEntry ? "Undo" : undefined
        }
        actionBusy={!sessionNotice && shellUndoing}
        onAction={
          !sessionNotice && shellNotice?.undoEntry
            ? () => {
                const target = shellNotice.undoEntry;
                if (target) {
                  void undoAuditEntry(target, "shell_toast");
                }
              }
            : undefined
        }
        onDismiss={
          sessionNotice ? dismissSessionNotice : dismissShellNotice
        }
      />
    </div>
  );
}
