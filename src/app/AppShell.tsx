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
  type AppBootstrap,
  type AppError,
  type AuditEntry,
  type MainSection,
  type ModuleId,
  type ModuleStatus,
  type MonitorConfig,
  type ThemeMode,
  type WindowLabel,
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
import { AuditLogView } from "./views/AuditLogView";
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

const AUDIT_ENTRY_LIMIT = 100;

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

function resolveHealthTone(mod: ModuleStatus | undefined): HealthTone {
  if (!mod) {
    return "disabled";
  }
  if (mod.health.state === "error") {
    return "error";
  }
  if (!mod.enabled || mod.health.state === "disabled") {
    return "disabled";
  }
  return mod.health.state;
}

function formatModuleDisplayName(moduleId: string): string {
  switch (moduleId) {
    case "monitor":
      return "Monitor";
    case "power":
      return "Power";
    case "processes":
      return "Processes";
    case "hygiene":
      return "Hygiene";
    default:
      return moduleId;
  }
}

function formatShellAuditToast(entry: AuditEntry): string {
  switch (entry.action) {
    case "module.disable":
      return `Disabled ${formatModuleDisplayName(entry.target)} module.`;
    case "module.enable":
      return `Enabled ${formatModuleDisplayName(entry.target)} module.`;
    case "fps.enable":
      return "FPS tracking enabled.";
    case "fps.disable":
      return "FPS tracking disabled.";
    case "plan.switch": {
      const planName = entry.target.split(" (")[0]?.trim() || entry.target;
      return `Switched power plan to ${planName}.`;
    }
    case "keep_awake.start":
      return `Keep Awake enabled (${entry.target}).`;
    case "startup.disable":
      return `Disabled "${entry.target}" at sign-in.`;
    case "startup.restore":
      return `Enabled "${entry.target}" at sign-in.`;
    case "process.tame":
      return `Enabled Efficiency mode for ${entry.target}.`;
    case "process.priority":
      return `Updated priority for ${entry.target}.`;
    default:
      return `Applied ${entry.target}.`;
  }
}

function mergeAuditEntries(
  primary: readonly AuditEntry[],
  secondary: readonly AuditEntry[],
  limit = AUDIT_ENTRY_LIMIT,
): AuditEntry[] {
  const seen = new Set<string>();
  const merged: AuditEntry[] = [];

  for (const entry of primary) {
    if (seen.has(entry.id)) continue;
    seen.add(entry.id);
    merged.push(entry);
    if (merged.length >= limit) return merged;
  }

  for (const entry of secondary) {
    if (seen.has(entry.id)) continue;
    seen.add(entry.id);
    merged.push(entry);
    if (merged.length >= limit) return merged;
  }

  return merged;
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

        {healthTone ? (
          !railCollapsed ? (
            <StatusDot tone={healthTone} />
          ) : (
            <StatusDot
              tone={healthTone}
              className="absolute right-1.5 bottom-1.5 h-1.5 w-1.5"
            />
          )
        ) : !railCollapsed && badgeCount && badgeCount > 0 ? (
          <span className="rounded-md bg-[var(--well)] px-1.5 py-0.5 font-mono text-xs leading-none tabular-nums text-[var(--ink-muted)]">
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

  const [bootstrap, setBootstrap] = useState<AppBootstrap | null>(null);
  const [bootError, setBootError] = useState<AppError | null>(null);
  const [loadingBoot, setLoadingBoot] = useState(true);
  const [actionError, setActionError] = useState<AppError | null>(null);
  const [busyModules, setBusyModules] = useState<ReadonlySet<ModuleId>>(
    () => new Set(),
  );
  const [savingSettings, setSavingSettings] = useState(false);
  const [savingMonitorSettings, setSavingMonitorSettings] = useState(false);
  const [savingHotkey, setSavingHotkey] = useState(false);

  const [auditEntries, setAuditEntries] = useState<AuditEntry[]>([]);
  const [loadingAudit, setLoadingAudit] = useState(false);
  const [auditError, setAuditError] = useState<AppError | null>(null);
  const [undoingEntryId, setUndoingEntryId] = useState<string | null>(null);
  const [auditUndoError, setAuditUndoError] = useState<AppError | null>(null);
  const [shellNotice, setShellNotice] = useState<{
    message: string;
    key: number;
    undoEntry: AuditEntry | null;
  } | null>(null);
  const [shellUndoing, setShellUndoing] = useState(false);

  const [isCompactViewport, setIsCompactViewport] =
    useState<boolean>(getCompactBreakpoint);
  const [userRailCollapsed, setUserRailCollapsed] = useState<boolean | null>(
    null,
  );
  const railCollapsed = userRailCollapsed ?? isCompactViewport;

  const mainRef = useRef<HTMLElement | null>(null);
  const scrollPositionsRef = useRef<Partial<Record<NavSection, number>>>({});
  const mountedRef = useRef(true);
  const busyModulesRef = useRef<Set<ModuleId>>(new Set());
  const bootLoadSeqRef = useRef(0);
  const bootInFlightRef = useRef(false);
  const pendingBootOverlayRef = useRef<{
    config?: AppBootstrap["config"];
    hotkeyStatus?: AppBootstrap["hotkeyStatus"];
    moduleHealth?: Partial<Record<ModuleId, ModuleStatus["health"]>>;
  }>({});
  const auditLoadSeqRef = useRef(0);
  const auditInFlightRef = useRef(false);
  const pendingAuditEventsRef = useRef<AuditEntry[]>([]);
  const activeSectionRef = useRef<NavSection>(active);
  const shellNoticeRef = useRef(shellNotice);
  const undoingEntryIdRef = useRef<string | null>(null);
  const shellNoticeKeyRef = useRef(0);
  const systemScheme = useThemeSync(bootstrap?.config.theme);
  const windowControls = useWindowControls();

  useEffect(() => {
    activeSectionRef.current = active;
  }, [active]);

  useEffect(() => {
    shellNoticeRef.current = shellNotice;
  }, [shellNotice]);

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

  const mergePendingBootOverlay = (data: AppBootstrap): AppBootstrap => {
    const overlay = pendingBootOverlayRef.current;
    const nextConfig = overlay.config ?? data.config;
    const nextHotkey = overlay.hotkeyStatus ?? data.hotkeyStatus;
    const healthOverrides = overlay.moduleHealth;
    const nextModules =
      overlay.config || healthOverrides
        ? data.modules.map((mod) => {
            const override = healthOverrides?.[mod.id];
            return {
              ...mod,
              enabled: nextConfig.modules[mod.id],
              health: override ?? mod.health,
            };
          })
        : data.modules;
    return {
      ...data,
      config: nextConfig,
      hotkeyStatus: nextHotkey,
      modules: nextModules,
    };
  };

  const loadBootstrap = async () => {
    const seq = ++bootLoadSeqRef.current;
    if (!bootInFlightRef.current) {
      pendingBootOverlayRef.current = {};
    }
    bootInFlightRef.current = true;
    setLoadingBoot(true);
    setBootError(null);
    try {
      const result = await commands.getAppBootstrap();
      if (!mountedRef.current || seq !== bootLoadSeqRef.current) return;
      if (result.status === "ok") {
        setBootstrap(mergePendingBootOverlay(result.data));
        setBootError(null);
      } else {
        setBootError(result.error);
      }
    } finally {
      if (mountedRef.current && seq === bootLoadSeqRef.current) {
        pendingBootOverlayRef.current = {};
        bootInFlightRef.current = false;
        setLoadingBoot(false);
      }
    }
  };

  const loadAuditEntries = async () => {
    const seq = ++auditLoadSeqRef.current;
    if (!auditInFlightRef.current) {
      pendingAuditEventsRef.current = [];
    }
    auditInFlightRef.current = true;
    setLoadingAudit(true);
    setAuditError(null);
    try {
      const result = await commands.listAuditEntries(AUDIT_ENTRY_LIMIT);
      if (!mountedRef.current || seq !== auditLoadSeqRef.current) return;
      if (result.status === "ok") {
        const arrivals = pendingAuditEventsRef.current;
        setAuditEntries(mergeAuditEntries(arrivals, result.data));
        setAuditError(null);
      } else {
        setAuditError(result.error);
      }
    } finally {
      if (mountedRef.current && seq === auditLoadSeqRef.current) {
        pendingAuditEventsRef.current = [];
        auditInFlightRef.current = false;
        setLoadingAudit(false);
      }
    }
  };

  useEffect(() => {
    mountedRef.current = true;
    let cancelled = false;
    const bootSeq = ++bootLoadSeqRef.current;
    if (!bootInFlightRef.current) {
      pendingBootOverlayRef.current = {};
    }
    bootInFlightRef.current = true;
    const auditSeq = ++auditLoadSeqRef.current;
    if (!auditInFlightRef.current) {
      pendingAuditEventsRef.current = [];
    }
    auditInFlightRef.current = true;

    const hydrate = async () => {
      try {
        const [bootResult, auditResult] = await Promise.all([
          commands.getAppBootstrap(),
          commands.listAuditEntries(AUDIT_ENTRY_LIMIT),
        ]);
        if (cancelled) return;

        if (bootSeq === bootLoadSeqRef.current) {
          if (bootResult.status === "ok") {
            setBootstrap(mergePendingBootOverlay(bootResult.data));
            setBootError(null);
          } else {
            setBootError(bootResult.error);
          }
          setLoadingBoot(false);
        }

        if (auditSeq !== auditLoadSeqRef.current) return;

        if (auditResult.status === "ok") {
          const arrivals = pendingAuditEventsRef.current;
          setAuditEntries(mergeAuditEntries(arrivals, auditResult.data));
          setAuditError(null);
        } else {
          setAuditError(auditResult.error);
        }
      } finally {
        if (!cancelled && bootSeq === bootLoadSeqRef.current) {
          pendingBootOverlayRef.current = {};
          bootInFlightRef.current = false;
        }
        if (!cancelled && auditSeq === auditLoadSeqRef.current) {
          pendingAuditEventsRef.current = [];
          auditInFlightRef.current = false;
        }
      }
    };

    void hydrate();
    return () => {
      cancelled = true;
      mountedRef.current = false;
      if (bootSeq === bootLoadSeqRef.current) {
        bootLoadSeqRef.current += 1;
        pendingBootOverlayRef.current = {};
        bootInFlightRef.current = false;
      }
      if (auditSeq === auditLoadSeqRef.current) {
        auditLoadSeqRef.current += 1;
        pendingAuditEventsRef.current = [];
        auditInFlightRef.current = false;
      }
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
        navigateTo(item.id);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [isCompactViewport, navigateTo]);

  useTauriEvent(events.moduleHealthEvent, (payload) => {
    if (
      payload.module === "hygiene" &&
      payload.health.state === "disabled"
    ) {
      setHygieneCacheState(EMPTY_HYGIENE_CACHE_STATE);
    }
    if (bootInFlightRef.current) {
      pendingBootOverlayRef.current = {
        ...pendingBootOverlayRef.current,
        moduleHealth: {
          ...pendingBootOverlayRef.current.moduleHealth,
          [payload.module]: payload.health,
        },
      };
    }
    setBootstrap((prev) => {
      if (!prev) return prev;
      return {
        ...prev,
        modules: prev.modules.map((mod) =>
          mod.id === payload.module ? { ...mod, health: payload.health } : mod,
        ),
      };
    });
  });

  useTauriEvent(events.auditLogUpdatedEvent, (payload) => {
    const entry = payload.entry;
    if (auditInFlightRef.current) {
      pendingAuditEventsRef.current = mergeAuditEntries(
        [entry],
        pendingAuditEventsRef.current,
      );
    }
    setAuditEntries((prev) => mergeAuditEntries([entry], prev));

    if (
      entry.outcome === "success" &&
      entry.undoesEntryId &&
      shellNoticeRef.current?.undoEntry?.id === entry.undoesEntryId
    ) {
      setShellNotice((prev) => (prev ? { ...prev, undoEntry: null } : null));
    }

    if (entry.outcome === "success" && entry.undoAction !== null) {
      const currentTab = activeSectionRef.current;
      const handledByActiveModuleView =
        (currentTab === "power" && entry.module === "power") ||
        (currentTab === "processes" && entry.module === "processes") ||
        (currentTab === "hygiene" && entry.module === "hygiene");
      if (!handledByActiveModuleView) {
        shellNoticeKeyRef.current += 1;
        setShellUndoing(false);
        setShellNotice({
          message: formatShellAuditToast(entry),
          key: shellNoticeKeyRef.current,
          undoEntry: entry,
        });
      }
    }
  });

  useTauriEvent(events.auditLogSnapshotEvent, (payload) => {
    if (auditInFlightRef.current) {
      pendingAuditEventsRef.current = mergeAuditEntries(
        payload.entries,
        pendingAuditEventsRef.current,
      );
    }
    setAuditEntries((prev) => mergeAuditEntries(payload.entries, prev));
    setAuditError(null);
  });

  useTauriEvent(events.configUpdatedEvent, (payload) => {
    if (!payload.config.modules.hygiene) {
      setHygieneCacheState(EMPTY_HYGIENE_CACHE_STATE);
    }
    if (bootInFlightRef.current) {
      pendingBootOverlayRef.current = {
        ...pendingBootOverlayRef.current,
        config: payload.config,
      };
    }
    setBootstrap((prev) =>
      prev
        ? {
            ...prev,
            config: payload.config,
            modules: prev.modules.map((mod) => ({
              ...mod,
              enabled: payload.config.modules[mod.id],
            })),
          }
        : prev,
    );
  });

  useTauriEvent(events.hotkeyStatusUpdatedEvent, (payload) => {
    if (bootInFlightRef.current) {
      pendingBootOverlayRef.current = {
        ...pendingBootOverlayRef.current,
        hotkeyStatus: payload.status,
      };
    }
    setBootstrap((prev) =>
      prev ? { ...prev, hotkeyStatus: payload.status } : prev,
    );
  });

  useTauriEvent(events.mainNavigateEvent, (payload) => {
    if (NAV_ITEMS.some((item) => item.id === payload.section)) {
      navigateTo(payload.section, payload.query ?? null);
    }
  });

  const handleUndoAuditEntry = async (
    entry: AuditEntry,
    source: "audit_view" | "shell_toast",
  ) => {
    if (undoingEntryIdRef.current !== null) return;
    undoingEntryIdRef.current = entry.id;
    setUndoingEntryId(entry.id);
    if (source === "shell_toast") {
      setShellUndoing(true);
    }
    setAuditUndoError(null);
    setActionError(null);

    try {
      const result = await commands.undoAuditEntry(entry.id);
      if (!mountedRef.current) return;
      if (result.status === "ok") {
        setAuditEntries((prev) =>
          mergeAuditEntries([result.data.undoEntry], prev),
        );
        shellNoticeKeyRef.current += 1;
        setShellNotice({
          message: result.data.summary,
          key: shellNoticeKeyRef.current,
          undoEntry: null,
        });
      } else {
        if (source === "audit_view") {
          setAuditUndoError(result.error);
        } else {
          setShellNotice(null);
          setActionError(result.error);
        }
      }
    } catch (err: unknown) {
      if (!mountedRef.current) return;
      const fallbackError: AppError = {
        code: "internal",
        category: "internal",
        message: "Failed to undo the selected audit entry.",
        detail: err instanceof Error ? err.message : String(err),
        recoverable: true,
      };
      if (source === "audit_view") {
        setAuditUndoError(fallbackError);
      } else {
        setShellNotice(null);
        setActionError(fallbackError);
      }
    } finally {
      undoingEntryIdRef.current = null;
      if (mountedRef.current) {
        setUndoingEntryId(null);
        setShellUndoing(false);
      }
    }
  };

  const handleToggleModule = async (module: ModuleId, enabled: boolean) => {
    if (busyModulesRef.current.has(module)) return;
    busyModulesRef.current.add(module);
    setBusyModules(new Set(busyModulesRef.current));
    setActionError(null);
    try {
      const result = await commands.setModuleEnabled(module, enabled);
      if (!mountedRef.current) return;
      if (result.status === "ok") {
        if (module === "hygiene" && !result.data.enabled) {
          setHygieneCacheState(EMPTY_HYGIENE_CACHE_STATE);
        }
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
      } else {
        setActionError(result.error);
      }
    } finally {
      busyModulesRef.current.delete(module);
      if (mountedRef.current) {
        setBusyModules(new Set(busyModulesRef.current));
      }
    }
  };

  const handleUpdateShellSettings = async (
    theme: ThemeMode,
    startMinimized: boolean,
  ) => {
    setSavingSettings(true);
    setActionError(null);
    try {
      const result = await commands.updateShellSettings(theme, startMinimized);
      if (!mountedRef.current) return;
      if (result.status === "ok") {
        setBootstrap((prev) =>
          prev ? { ...prev, config: result.data } : prev,
        );
      } else {
        setActionError(result.error);
      }
    } finally {
      if (mountedRef.current) {
        setSavingSettings(false);
      }
    }
  };

  const handleUpdateMonitorConfig = async (next: MonitorConfig) => {
    setSavingMonitorSettings(true);
    setActionError(null);
    try {
      const result = await commands.updateMonitorConfig(next);
      if (result.status === "ok") {
        setBootstrap((prev) =>
          prev ? { ...prev, config: result.data } : prev,
        );
      } else {
        setActionError(result.error);
      }
    } finally {
      setSavingMonitorSettings(false);
    }
  };

  const handleToggleWindow = async (label: WindowLabel) => {
    setActionError(null);
    const result = await commands.toggleWindow(label);
    if (result.status === "error") {
      setActionError(result.error);
    }
  };

  const handleUpdatePaletteShortcut = async (
    shortcut: string,
  ): Promise<boolean> => {
    setSavingHotkey(true);
    setActionError(null);
    try {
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
        return result.data.state !== "conflict";
      }
      setActionError(result.error);
      return false;
    } finally {
      setSavingHotkey(false);
    }
  };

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
      ? bootstrap.hotkeyStatus.shortcut.trim()
      : "Ctrl+K";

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
        className="caliber-drag-region grid h-11 shrink-0 grid-cols-[minmax(150px,1fr)_minmax(220px,400px)_minmax(150px,1fr)] items-center gap-2 px-2.5"
      >
        <div className="flex min-w-0 items-center gap-2 pl-1">
          <CaliberMark />
          <span className="truncate text-[0.875rem] font-semibold tracking-[-0.015em] text-[var(--ink-primary)]">
            Caliber
          </span>
          <span className="hidden rounded border border-[var(--border-subtle)] bg-[var(--well)] px-1.5 py-0.5 font-mono text-xs leading-none tabular-nums text-[var(--ink-muted)] sm:inline-block">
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
          className="caliber-no-drag caliber-pressable flex h-8 w-full cursor-pointer items-center justify-between gap-2 rounded-lg border border-[var(--border-subtle)] bg-[var(--surface)]/90 px-3 text-left text-[0.8125rem] text-[var(--ink-muted)] hover:border-[var(--border-default)] hover:bg-[var(--surface-raised)] hover:text-[var(--ink-secondary)]"
        >
          <span className="flex min-w-0 items-center gap-2">
            <Search aria-hidden="true" className="h-3.5 w-3.5 shrink-0" />
            <span className="truncate">Search commands, ports, power...</span>
          </span>
          <Kbd className="shrink-0">{paletteShortcutBadge}</Kbd>
        </button>

        {/* Right Controls: Mini Mode + Window Caption Controls */}
        <div className="flex items-center justify-end gap-1">
          <button
            type="button"
            onClick={() => void handleToggleWindow("mini")}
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
              className="flex h-8 w-9 cursor-pointer items-center justify-center rounded-md text-[var(--ink-muted)] transition-colors duration-100 hover:bg-[var(--signal-danger)] hover:text-white"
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
                      healthTone={resolveHealthTone(mod)}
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

          {/* Compact Trust Footer */}
          <footer
            className={cn(
              "mt-2 flex items-center gap-2 rounded-lg border border-[var(--border-subtle)] bg-[var(--well)]/60 py-2 text-xs text-[var(--ink-muted)]",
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
                onEnable={() => void handleToggleModule("monitor", true)}
                onOpenMini={() => void handleToggleWindow("mini")}
                onOpenSettings={() => navigateTo("settings")}
                onInspectProcesses={(deepLinkQuery) =>
                  navigateTo("processes", deepLinkQuery)
                }
                onOpenPower={() => navigateTo("power")}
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
                onEnable={() => void handleToggleModule("hygiene", true)}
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
                  void handleUndoAuditEntry(entry, "audit_view")
                }
                onDismissUndoError={() => setAuditUndoError(null)}
              />
            ) : (
              <SettingsView
                config={bootstrap.config}
                modules={bootstrap.modules}
                hotkeyStatus={bootstrap.hotkeyStatus}
                systemScheme={systemScheme}
                busyModules={busyModules}
                savingSettings={savingSettings}
                savingMonitorSettings={savingMonitorSettings}
                savingHotkey={savingHotkey}
                onToggleModule={(id, enabled) =>
                  void handleToggleModule(id, enabled)
                }
                onUpdateShellSettings={(theme, min) =>
                  void handleUpdateShellSettings(theme, min)
                }
                onUpdateMonitorConfig={handleUpdateMonitorConfig}
                onUpdatePaletteShortcut={handleUpdatePaletteShortcut}
                onToggleWindow={(label) => void handleToggleWindow(label)}
              />
            )}
          </div>
        </main>
      </div>

      <ToastNotice
        message={shellNotice?.message ?? null}
        noticeKey={shellNotice?.key}
        regionLabel="System notifications"
        actionLabel={shellNotice?.undoEntry ? "Undo" : undefined}
        actionBusy={shellUndoing}
        onAction={
          shellNotice?.undoEntry
            ? () => {
                const target = shellNotice.undoEntry;
                if (target) {
                  void handleUndoAuditEntry(target, "shell_toast");
                }
              }
            : undefined
        }
        onDismiss={() => setShellNotice(null)}
      />
    </div>
  );
}
