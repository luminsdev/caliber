import { useEffect, useState } from "react";
import {
  Activity,
  AlertTriangle,
  Cpu,
  FileText,
  Settings,
  Sparkles,
  Zap,
} from "lucide-react";
import {
  commands,
  events,
  type AppBootstrap,
  type AppError,
  type AuditEntry,
  type ModuleId,
  type ThemeMode,
  type WindowLabel,
} from "@/shared/ipc";
import { useThemeSync } from "@/shared/hooks/useThemeSync";
import { ModuleStateView } from "@/shared/ui/ModuleStateView";
import { HygieneView } from "@/modules/hygiene/HygieneView";
import { MonitorView } from "@/modules/monitor/MonitorView";
import { PowerView } from "@/modules/power/PowerView";
import { ProcessesView } from "@/modules/processes/ProcessesView";
import { AuditLogView } from "./views/AuditLogView";
import { SettingsView } from "./views/SettingsView";

type NavSection = ModuleId | "audit" | "settings";

interface NavItem {
  id: NavSection;
  label: string;
  shortcut: string;
  icon: typeof Activity;
}

const NAV_ITEMS: NavItem[] = [
  { id: "monitor", label: "Monitor", shortcut: "1", icon: Activity },
  { id: "power", label: "Power", shortcut: "2", icon: Zap },
  { id: "processes", label: "Processes", shortcut: "3", icon: Cpu },
  { id: "hygiene", label: "Hygiene", shortcut: "4", icon: Sparkles },
  { id: "audit", label: "Audit Log", shortcut: "5", icon: FileText },
  { id: "settings", label: "Settings", shortcut: "6", icon: Settings },
];

export function AppShell() {
  const [active, setActive] = useState<NavSection>("monitor");
  const [bootstrap, setBootstrap] = useState<AppBootstrap | null>(null);
  const [bootError, setBootError] = useState<AppError | null>(null);
  const [loadingBoot, setLoadingBoot] = useState(true);
  const [actionError, setActionError] = useState<AppError | null>(null);
  const [busyModule, setBusyModule] = useState<ModuleId | null>(null);
  const [savingSettings, setSavingSettings] = useState(false);

  const [auditEntries, setAuditEntries] = useState<AuditEntry[]>([]);
  const [loadingAudit, setLoadingAudit] = useState(false);
  const [auditError, setAuditError] = useState<AppError | null>(null);

  const systemScheme = useThemeSync(bootstrap?.config.theme ?? "dark");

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
      const item = NAV_ITEMS.find((entry) => entry.shortcut === event.key);
      if (item) {
        event.preventDefault();
        setActive(item.id);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, []);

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
            setAuditEntries((prev) => [event.payload.entry, ...prev].slice(0, 100));
          },
        );
        unlisteners.push(unlistenAudit);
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

  const findModule = (id: ModuleId) =>
    bootstrap?.modules.find((m) => m.id === id) ?? {
      id,
      name: id,
      enabled: false,
      health: { state: "disabled" as const },
    };

  return (
    <div className="flex h-full w-full bg-[var(--chassis)] text-[var(--ink-primary)]">
      <aside className="flex w-56 shrink-0 flex-col border-r border-[var(--rule)] bg-[var(--surface)]">
        <div className="border-b border-[var(--rule)] px-4 py-4">
          <div className="flex items-center justify-between">
            <span className="text-sm font-semibold tracking-wide text-[var(--ink-primary)]">
              CALIBER
            </span>
            <span className="rounded bg-[var(--well)] px-1.5 py-0.5 font-mono text-[11px] tabular-nums text-[var(--ink-muted)]">
              v{bootstrap?.appVersion ?? "0.1.0"}
            </span>
          </div>
          <p className="mt-0.5 text-xs text-[var(--ink-muted)]">
            Windows System Workbench
          </p>
        </div>

        <nav aria-label="Workbench" className="flex-1 p-2">
          <ul className="space-y-1">
            {NAV_ITEMS.map((item) => {
              const Icon = item.icon;
              const isCurrent = active === item.id;
              return (
                <li key={item.id}>
                  <button
                    type="button"
                    aria-current={isCurrent ? "page" : undefined}
                    onClick={() => setActive(item.id)}
                    className={
                      isCurrent
                        ? "flex w-full items-center justify-between rounded-md bg-[var(--accent-soft)] px-3 py-2 text-left text-xs font-semibold text-[var(--ink-primary)]"
                        : "flex w-full items-center justify-between rounded-md px-3 py-2 text-left text-xs font-medium text-[var(--ink-secondary)] hover:bg-[var(--surface-hover)] hover:text-[var(--ink-primary)]"
                    }
                  >
                    <span className="flex items-center gap-2.5">
                      <Icon
                        aria-hidden="true"
                        className="h-4 w-4 shrink-0 text-[var(--accent)]"
                      />
                      {item.label}
                    </span>
                    <kbd className="font-mono text-[10px] text-[var(--ink-muted)]">
                      Ctrl+{item.shortcut}
                    </kbd>
                  </button>
                </li>
              );
            })}
          </ul>
        </nav>

        <footer className="border-t border-[var(--rule)] px-4 py-3 text-[11px] text-[var(--ink-muted)]">
          Standard User · Zero Drivers
        </footer>
      </aside>

      <main className="flex-1 overflow-y-auto p-6">
        {bootstrap?.configNotice ? (
          <div
            role="alert"
            className="mb-4 flex items-start gap-2.5 rounded-lg border border-[var(--signal-warn)]/40 bg-[var(--surface)] px-4 py-3 text-xs text-[var(--ink-primary)]"
          >
            <AlertTriangle
              aria-hidden="true"
              className="mt-0.5 h-4 w-4 shrink-0 text-[var(--signal-warn)]"
            />
            <div>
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
            className="mb-4 rounded-lg border border-[var(--signal-danger)]/40 bg-[var(--surface)] px-4 py-3 text-xs text-[var(--signal-danger)]"
          >
            {actionError.message} ({actionError.code})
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
          />
        ) : active === "hygiene" ? (
          <HygieneView
            status={findModule("hygiene")}
            onEnable={() => void handleToggleModule("hygiene", true)}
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
            systemScheme={systemScheme}
            busyModule={busyModule}
            savingSettings={savingSettings}
            onToggleModule={(id, enabled) => void handleToggleModule(id, enabled)}
            onUpdateShellSettings={(theme, min) =>
              void handleUpdateShellSettings(theme, min)
            }
            onToggleWindow={(label) => void handleToggleWindow(label)}
          />
        )}
      </main>
    </div>
  );
}
