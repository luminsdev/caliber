import { useEffect, useRef, useState } from "react";
import {
  Activity,
  AlertTriangle,
  ArrowUpRight,
  ChevronDown,
  ChevronRight,
  Command,
  Cpu,
  Download,
  ExternalLink,
  PictureInPicture2,
  Plus,
  RefreshCw,
  ShieldCheck,
  Sparkles,
  X,
  Zap,
} from "lucide-react";
import { formatLocalTimestamp } from "@/shared/format";
import {
  commands,
  events,
  type AppConfig,
  type AppError,
  type DiagnosticProcessRole,
  type HotkeyStatus,
  type ModuleId,
  type ModuleStatus,
  type MonitorConfig,
  type SelfDiagnosticsSnapshot,
  type SessionModeId,
  type SessionProfilesConfig,
  type ThemeMode,
  type UpdateCheckResult,
  type UpdateProgress,
  type WindowLabel,
} from "@/shared/ipc";
import { cn } from "@/shared/ui/cn";
import { ErrorBanner } from "@/shared/ui/ErrorBanner";
import { Kbd } from "@/shared/ui/Kbd";
import {
  SegmentedControl,
  type SegmentedOption,
} from "@/shared/ui/SegmentedControl";
import { StatusDot, type HealthTone } from "@/shared/ui/StatusDot";
import { Switch } from "@/shared/ui/Switch";
import {
  captureShortcutFromKeyEvent,
  formatShortcutDisplay,
} from "./shortcutCapture";

export interface SettingsViewProps {
  appVersion: string;
  config: AppConfig;
  modules: ModuleStatus[];
  hotkeyStatus: HotkeyStatus;
  hotkeyError: AppError | null;
  systemScheme: "dark" | "light";
  busyModules: ReadonlySet<ModuleId>;
  savingSettings: boolean;
  savingMonitorSettings: boolean;
  savingHotkey: boolean;
  savingSessionProfiles: boolean;
  onToggleModule: (module: ModuleId, enabled: boolean) => void;
  onUpdateShellSettings: (theme: ThemeMode, startMinimized: boolean) => void;
  onUpdateMonitorConfig: (next: MonitorConfig) => Promise<void>;
  onUpdatePaletteShortcut: (shortcut: string) => Promise<boolean>;
  onDismissHotkeyError: () => void;
  onUpdateSessionProfiles: (profiles: SessionProfilesConfig) => Promise<void>;
  onToggleWindow: (label: WindowLabel) => void;
  onOpenCalibration: () => void;
}

const MAX_SESSION_TAME_APPS = 16;
const MAX_SESSION_TAME_APP_LEN = 128;

const SESSION_MODE_OPTIONS: readonly SegmentedOption<SessionModeId>[] = [
  { value: "focus", label: "Focus" },
  { value: "game", label: "Game" },
  { value: "battery", label: "Battery" },
  { value: "present", label: "Presentation" },
];

const SESSION_MODE_DISPLAY: Record<SessionModeId, string> = {
  focus: "Focus",
  game: "Game",
  battery: "Battery",
  present: "Presentation",
};

function normalizeAppStem(raw: string): string {
  const lowered = raw.trim().toLowerCase();
  return lowered.endsWith(".exe") ? lowered.slice(0, -4) : lowered;
}

const HOTKEY_PRESETS = [
  "Alt+Space",
  "Ctrl+Alt+Space",
  "Alt+Shift+Space",
  "Ctrl+Shift+P",
] as const;

const PROMETHEUS_PORT_MIN = 1024;
const PROMETHEUS_PORT_MAX = 65535;
const DEFAULT_RUST_BUDGET_BYTES = 50 * 1024 * 1024;

const MODULE_META: Record<
  ModuleId,
  { description: string; icon: typeof Activity }
> = {
  monitor: {
    description:
      "Hardware telemetry, read-only HWiNFO64 & ACPI sensors, native FPS tracking, Mini Mode, and local Prometheus exporter",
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

const ROLE_LABELS: Record<DiagnosticProcessRole, string> = {
  caliber_host: "Caliber Host",
  web_view: "WebView2",
  present_mon: "PresentMon",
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

function parsePrometheusPort(raw: string): number | null {
  const trimmed = raw.trim();
  if (!/^\d+$/.test(trimmed)) {
    return null;
  }
  const value = Number(trimmed);
  if (
    !Number.isInteger(value) ||
    value < PROMETHEUS_PORT_MIN ||
    value > PROMETHEUS_PORT_MAX
  ) {
    return null;
  }
  return value;
}

function formatMegabytes(bytes: number | null | undefined): string {
  if (bytes == null || !Number.isFinite(bytes) || bytes < 0) {
    return "—";
  }
  const mb = bytes / (1024 * 1024);
  if (Math.abs(mb - Math.round(mb)) < 0.05) {
    return `${Math.round(mb)} MB`;
  }
  return `${mb.toFixed(1)} MB`;
}

function formatCpuPercent(value: number | null | undefined): string {
  if (value == null || !Number.isFinite(value)) {
    return "—";
  }
  return `${Math.max(0, value).toFixed(1)}%`;
}

export function SettingsView({
  appVersion,
  config,
  modules,
  hotkeyStatus,
  hotkeyError,
  systemScheme,
  busyModules,
  savingSettings,
  savingMonitorSettings,
  savingHotkey,
  savingSessionProfiles,
  onToggleModule,
  onUpdateShellSettings,
  onUpdateMonitorConfig,
  onUpdatePaletteShortcut,
  onDismissHotkeyError,
  onUpdateSessionProfiles,
  onToggleWindow,
  onOpenCalibration,
}: SettingsViewProps) {
  const [selectedSessionMode, setSelectedSessionMode] =
    useState<SessionModeId>("focus");
  const [sessionAppDraft, setSessionAppDraft] = useState("");
  const [sessionAppError, setSessionAppError] = useState<string | null>(null);
  const [shortcutOverride, setShortcutOverride] = useState<string | null>(null);
  const [recordingHotkey, setRecordingHotkey] = useState(false);
  const [recorderError, setRecorderError] = useState<string | null>(null);
  const displayConfiguredShortcut = formatShortcutDisplay(
    config.paletteShortcut,
  );
  const shortcutDraft = shortcutOverride ?? displayConfiguredShortcut;

  const [prevPromPort, setPrevPromPort] = useState(
    config.monitor.prometheusPort,
  );
  const [portOverride, setPortOverride] = useState<string | null>(null);
  const [portInteracted, setPortInteracted] = useState(false);

  if (config.monitor.prometheusPort !== prevPromPort) {
    setPrevPromPort(config.monitor.prometheusPort);
    setPortOverride(null);
    setPortInteracted(false);
  }

  const portDraft = portOverride ?? String(config.monitor.prometheusPort);
  const parsedPort = parsePrometheusPort(portDraft);
  const portInvalid = portInteracted && parsedPort === null;

  const [diagnosticsOpen, setDiagnosticsOpen] = useState(false);
  const [diagnostics, setDiagnostics] =
    useState<SelfDiagnosticsSnapshot | null>(null);
  const [loadingDiagnostics, setLoadingDiagnostics] = useState(false);
  const [diagnosticsError, setDiagnosticsError] = useState<AppError | null>(
    null,
  );
  const [updateResult, setUpdateResult] = useState<UpdateCheckResult | null>(
    null,
  );
  const [checkingUpdates, setCheckingUpdates] = useState(false);
  const [updateError, setUpdateError] = useState<AppError | null>(null);
  const [updateNotice, setUpdateNotice] = useState<string | null>(null);
  const [openingReleasePage, setOpeningReleasePage] = useState(false);
  const [installingUpdate, setInstallingUpdate] = useState(false);
  const [cancellingUpdate, setCancellingUpdate] = useState(false);
  const [updateProgress, setUpdateProgress] = useState<UpdateProgress | null>(
    null,
  );
  const mountedRef = useRef(true);
  const diagSeqRef = useRef(0);
  const updateCheckSeqRef = useRef(0);
  const updateInstallSeqRef = useRef(0);
  const updateProgressUnlistenRef = useRef<(() => void) | null>(null);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      diagSeqRef.current += 1;
      updateCheckSeqRef.current += 1;
      updateInstallSeqRef.current += 1;
      updateProgressUnlistenRef.current?.();
      updateProgressUnlistenRef.current = null;
    };
  }, []);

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
    setRecorderError(null);
    const saved = await onUpdatePaletteShortcut(nextShortcut);
    if (saved) {
      setShortcutOverride(null);
    }
  };

  const applyShortcutRef = useRef(applyShortcut);
  useEffect(() => {
    applyShortcutRef.current = applyShortcut;
  });

  useEffect(() => {
    if (!recordingHotkey) return;
    const handleCaptureKeyDown = (event: KeyboardEvent) => {
      event.preventDefault();
      event.stopPropagation();
      const result = captureShortcutFromKeyEvent(event);
      if (result.kind === "ignore") {
        return;
      }
      if (result.kind === "cancel") {
        setRecordingHotkey(false);
        setRecorderError(null);
        return;
      }
      if (result.kind === "error") {
        setRecorderError(result.message);
        return;
      }
      setRecordingHotkey(false);
      setRecorderError(null);
      setShortcutOverride(result.shortcut);
      void applyShortcutRef.current(result.shortcut);
    };
    window.addEventListener("keydown", handleCaptureKeyDown, { capture: true });
    return () => {
      window.removeEventListener("keydown", handleCaptureKeyDown, {
        capture: true,
      });
    };
  }, [recordingHotkey]);

  const handleShortcutSubmit = (event: React.FormEvent) => {
    event.preventDefault();
    void applyShortcut(shortcutDraft.trim());
  };

  const handlePortSubmit = (event: React.FormEvent) => {
    event.preventDefault();
    setPortInteracted(true);
    if (parsedPort === null || parsedPort === config.monitor.prometheusPort) {
      return;
    }
    void onUpdateMonitorConfig({
      ...config.monitor,
      prometheusPort: parsedPort,
    });
  };

  const selectedModeLabel = SESSION_MODE_DISPLAY[selectedSessionMode];
  const currentModeApps = config.sessions[selectedSessionMode].tameApps;
  const processesDisabled = !config.modules.processes;

  const handleAddSessionApp = (event: React.FormEvent) => {
    event.preventDefault();
    const trimmed = sessionAppDraft.trim();
    if (!trimmed) {
      setSessionAppError("Enter a process name such as discord or slack.");
      return;
    }
    if (trimmed.includes("\\") || trimmed.includes("/")) {
      setSessionAppError(
        "Enter a process name only (for example discord or discord.exe), without folder paths.",
      );
      return;
    }
    if (trimmed.length > MAX_SESSION_TAME_APP_LEN) {
      setSessionAppError(
        `Process names must be ${MAX_SESSION_TAME_APP_LEN} characters or fewer.`,
      );
      return;
    }
    const stem = normalizeAppStem(trimmed);
    if (!stem) {
      setSessionAppError("Enter a valid process name before .exe.");
      return;
    }
    if (currentModeApps.length >= MAX_SESSION_TAME_APPS) {
      setSessionAppError(
        `Each session mode supports up to ${MAX_SESSION_TAME_APPS} background apps.`,
      );
      return;
    }
    if (currentModeApps.some((existing) => normalizeAppStem(existing) === stem)) {
      setSessionAppError(`"${trimmed}" is already in ${selectedModeLabel} mode.`);
      return;
    }

    setSessionAppError(null);
    setSessionAppDraft("");
    const nextProfiles: SessionProfilesConfig = {
      ...config.sessions,
      [selectedSessionMode]: {
        tameApps: [...currentModeApps, trimmed],
      },
    };
    void onUpdateSessionProfiles(nextProfiles);
  };

  const handleRemoveSessionApp = (appToRemove: string) => {
    setSessionAppError(null);
    const nextProfiles: SessionProfilesConfig = {
      ...config.sessions,
      [selectedSessionMode]: {
        tameApps: currentModeApps.filter((app) => app !== appToRemove),
      },
    };
    void onUpdateSessionProfiles(nextProfiles);
  };

  const handleRefreshDiagnostics = async () => {
    setDiagnosticsOpen(true);
    const seq = ++diagSeqRef.current;
    setLoadingDiagnostics(true);
    setDiagnosticsError(null);
    try {
      const result = await commands.getSelfDiagnostics();
      if (!mountedRef.current || seq !== diagSeqRef.current) {
        return;
      }
      if (result.status === "ok") {
        setDiagnostics(result.data);
        setDiagnosticsError(null);
      } else {
        setDiagnosticsError(result.error);
      }
    } finally {
      if (mountedRef.current && seq === diagSeqRef.current) {
        setLoadingDiagnostics(false);
      }
    }
  };

  const handleCheckForUpdates = async () => {
    const seq = ++updateCheckSeqRef.current;
    setCheckingUpdates(true);
    setUpdateError(null);
    setUpdateNotice(null);
    try {
      const result = await commands.checkForUpdates();
      if (!mountedRef.current || seq !== updateCheckSeqRef.current) {
        return;
      }
      if (result.status === "ok") {
        setUpdateResult(result.data);
        setUpdateError(null);
      } else {
        setUpdateError(result.error);
      }
    } finally {
      if (mountedRef.current && seq === updateCheckSeqRef.current) {
        setCheckingUpdates(false);
      }
    }
  };

  const handleDownloadAndInstallUpdate = async (targetVersion: string) => {
    const seq = ++updateInstallSeqRef.current;
    setInstallingUpdate(true);
    setCancellingUpdate(false);
    setUpdateError(null);
    setUpdateNotice(null);
    setUpdateProgress({
      version: targetVersion,
      stage: "downloading",
      downloadedBytes: 0,
      totalBytes: updateResult?.installerSizeBytes ?? null,
    });

    let localUnlisten: (() => void) | null = null;
    let launched = false;
    try {
      localUnlisten = await events.updateDownloadProgressEvent.listen(
        (event) => {
          if (!mountedRef.current || seq !== updateInstallSeqRef.current) {
            return;
          }
          const next = event.payload.progress;
          if (next.stage === "cancelled") {
            setUpdateProgress(null);
            return;
          }
          setUpdateProgress(next);
        },
      );
      if (!mountedRef.current || seq !== updateInstallSeqRef.current) {
        localUnlisten();
        localUnlisten = null;
        return;
      }
      updateProgressUnlistenRef.current?.();
      updateProgressUnlistenRef.current = localUnlisten;

      const result = await commands.downloadAndInstallUpdate(targetVersion);
      if (!mountedRef.current || seq !== updateInstallSeqRef.current) {
        return;
      }
      if (result.status === "ok") {
        if (result.data === "launched") {
          launched = true;
          setUpdateProgress((prev) => ({
            version: targetVersion,
            stage: "installing",
            downloadedBytes: prev?.downloadedBytes ?? 0,
            totalBytes: prev?.totalBytes ?? null,
          }));
        } else {
          setUpdateProgress(null);
          setUpdateNotice("Update download cancelled.");
        }
      } else {
        setUpdateProgress(null);
        setUpdateError(result.error);
      }
    } catch (err) {
      if (mountedRef.current && seq === updateInstallSeqRef.current) {
        setUpdateProgress(null);
        setUpdateError({
          code: "unavailable",
          category: "unavailable",
          message:
            err instanceof Error
              ? err.message
              : "Failed to start the update download.",
          detail: null,
          recoverable: true,
        });
      }
    } finally {
      localUnlisten?.();
      if (updateProgressUnlistenRef.current === localUnlisten) {
        updateProgressUnlistenRef.current = null;
      }
      if (
        mountedRef.current &&
        seq === updateInstallSeqRef.current &&
        !launched
      ) {
        setInstallingUpdate(false);
        setCancellingUpdate(false);
      }
    }
  };

  const handleCancelUpdateDownload = async () => {
    setCancellingUpdate(true);
    const result = await commands.cancelUpdateDownload();
    if (!mountedRef.current) {
      return;
    }
    if (result.status === "error") {
      setCancellingUpdate(false);
      setUpdateError(result.error);
    }
  };

  const handleOpenReleasePage = async (url: string | null) => {
    setOpeningReleasePage(true);
    setUpdateError(null);
    try {
      const result = await commands.openReleasePage(url);
      if (!mountedRef.current) {
        return;
      }
      if (result.status === "error") {
        setUpdateError(result.error);
      }
    } finally {
      if (mountedRef.current) {
        setOpeningReleasePage(false);
      }
    }
  };

  const budgetBytes =
    diagnostics?.rustBudgetBytes != null && diagnostics.rustBudgetBytes > 0
      ? diagnostics.rustBudgetBytes
      : DEFAULT_RUST_BUDGET_BYTES;
  const hostBytes = diagnostics?.hostMemoryBytes ?? 0;
  const showPresentMonSummary =
    diagnostics != null &&
    ((diagnostics.childMemoryBytes != null && diagnostics.childMemoryBytes > 0) ||
      diagnostics.processes.some((entry) => entry.role === "present_mon"));

  const updateProgressPercent =
    updateProgress != null &&
    updateProgress.totalBytes != null &&
    updateProgress.totalBytes > 0
      ? Math.min(
          100,
          Math.round(
            (updateProgress.downloadedBytes / updateProgress.totalBytes) * 100,
          ),
        )
      : null;

  return (
    <div className="space-y-7">
      <header className="space-y-1.5 border-b border-[var(--border-subtle)] pb-4">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <h1
            tabIndex={-1}
            className="text-[1.25rem] font-semibold tracking-[-0.02em] text-[var(--ink-primary)] outline-none"
          >
            Settings
          </h1>
          <span className="rounded-md border border-[var(--border-subtle)] bg-[var(--well)] px-2 py-0.5 font-mono text-xs tabular-nums text-[var(--ink-muted)]">
            schema v{config.schemaVersion}
          </span>
        </div>
        <p className="max-w-[65ch] text-[0.875rem] text-[var(--ink-secondary)]">
          Local-first configuration persisted atomically in{" "}
          <code className="rounded bg-[var(--well)] px-1.5 py-0.5 font-mono text-[0.8125rem] text-[var(--ink-primary)]">
            %APPDATA%\Caliber\config.json
          </code>
          .
        </p>
      </header>

      {/* Appearance & Startup Group */}
      <section className="space-y-2.5">
        <h2 className="text-[0.9375rem] font-semibold text-[var(--ink-primary)]">
          Appearance &amp; Startup
        </h2>

        <div className="divide-y divide-[var(--border-subtle)] overflow-hidden rounded-xl border border-[var(--border-subtle)] bg-[var(--surface-raised)]">
          <div className="flex flex-wrap items-center justify-between gap-3 px-4 py-3.5">
            <div className="space-y-0.5">
              <p className="text-[0.875rem] font-medium text-[var(--ink-primary)]">
                Color Scheme
              </p>
              <p className="text-[0.8125rem] text-[var(--ink-muted)]">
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
                className="block cursor-pointer text-[0.875rem] font-medium text-[var(--ink-primary)]"
              >
                Start minimized to system tray
              </label>
              <p className="text-[0.8125rem] text-[var(--ink-muted)]">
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

          <div className="flex flex-wrap items-center justify-between gap-3 px-4 py-3.5">
            <div className="flex items-center gap-3">
              <div className="flex h-8 w-8 shrink-0 items-center justify-center rounded-lg border border-[var(--border-subtle)] bg-[var(--surface)] text-[var(--signal-ok)]">
                <ShieldCheck aria-hidden="true" className="h-4 w-4" />
              </div>
              <div className="space-y-0.5">
                <p className="text-[0.875rem] font-medium text-[var(--ink-primary)]">
                  System Calibration
                </p>
                <p className="text-[0.8125rem] text-[var(--ink-muted)]">
                  Verify standard-user posture, optional HWiNFO64 sensors, FPS
                  permissions, and reversible controls.
                </p>
              </div>
            </div>
            <button
              type="button"
              onClick={onOpenCalibration}
              className="caliber-pressable cursor-pointer rounded-lg border border-[var(--border-default)] bg-[var(--surface)] px-3 py-1.5 text-[0.8125rem] font-medium text-[var(--ink-primary)] hover:border-[var(--border-strong)] hover:bg-[var(--surface-hover)]"
            >
              Open Calibration
            </button>
          </div>
        </div>
      </section>

      {/* Auxiliary Windows & Global Hotkey Group */}
      <section className="space-y-2.5">
        <h2 className="text-[0.9375rem] font-semibold text-[var(--ink-primary)]">
          Auxiliary Windows &amp; Global Hotkey
        </h2>

        {hotkeyStatus.state === "conflict" ? (
          <div
            role="alert"
            className="flex flex-wrap items-start justify-between gap-3 rounded-xl border border-[color-mix(in_oklab,var(--signal-warn)_35%,transparent)] bg-[var(--signal-warn-soft)] px-3.5 py-2.5 text-[0.8125rem] text-[var(--ink-primary)]"
          >
            <div className="flex min-w-0 flex-1 items-start gap-2.5">
              <AlertTriangle
                aria-hidden="true"
                className="mt-0.5 h-4 w-4 shrink-0 text-[var(--signal-warn)]"
              />
              <div className="min-w-0 space-y-0.5">
                <p className="font-semibold">
                  Global shortcut conflict (
                  {formatShortcutDisplay(hotkeyStatus.shortcut)})
                </p>
                <p className="text-[var(--ink-secondary)]">
                  {hotkeyStatus.reason} Pick an alternative preset below; in-app{" "}
                  <Kbd>Ctrl+K</Kbd> still works.
                </p>
              </div>
            </div>
            <button
              type="button"
              disabled={savingHotkey}
              onClick={() => {
                void applyShortcut(hotkeyStatus.shortcut);
              }}
              className="caliber-pressable shrink-0 cursor-pointer rounded-lg border border-[var(--border-default)] bg-[var(--surface-raised)] px-2.5 py-1 text-xs font-medium text-[var(--ink-primary)] hover:border-[var(--border-strong)] hover:bg-[var(--surface-hover)] disabled:cursor-not-allowed disabled:opacity-50"
            >
              Retry Registration
            </button>
          </div>
        ) : null}

        <ErrorBanner
          error={hotkeyError}
          onDismiss={onDismissHotkeyError}
          dismissLabel="Dismiss shortcut error"
        />

        {recorderError ? (
          <p
            role="alert"
            className="text-[0.8125rem] font-medium text-[var(--signal-danger)]"
          >
            {recorderError}
          </p>
        ) : null}

        <div className="divide-y divide-[var(--border-subtle)] overflow-hidden rounded-xl border border-[var(--border-subtle)] bg-[var(--surface-raised)]">
          <div className="flex flex-wrap items-center justify-between gap-3 px-4 py-3">
            <div className="flex items-center gap-3">
              <div className="flex h-8 w-8 shrink-0 items-center justify-center rounded-lg border border-[var(--border-subtle)] bg-[var(--surface)] text-[var(--ink-secondary)]">
                <PictureInPicture2 aria-hidden="true" className="h-4 w-4" />
              </div>
              <div className="space-y-0.5">
                <p className="text-[0.875rem] font-medium text-[var(--ink-primary)]">
                  Mini Mode Overlay
                </p>
                <p className="text-[0.8125rem] text-[var(--ink-muted)]">
                  Always-on-top compact telemetry pill docked to your desktop.
                </p>
              </div>
            </div>
            <button
              type="button"
              onClick={() => onToggleWindow("mini")}
              className="caliber-pressable cursor-pointer rounded-lg border border-[var(--border-default)] bg-[var(--surface)] px-3 py-1.5 text-[0.8125rem] font-medium text-[var(--ink-primary)] hover:border-[var(--border-strong)] hover:bg-[var(--surface-hover)]"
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
                    <p className="text-[0.875rem] font-medium text-[var(--ink-primary)]">
                      Command Palette
                    </p>
                    {config.paletteShortcut ? (
                      <Kbd>{formatShortcutDisplay(config.paletteShortcut)}</Kbd>
                    ) : null}
                    <span className="inline-flex items-center gap-1.5 text-xs text-[var(--ink-muted)]">
                      <StatusDot tone={hotkeyBadge.tone} />
                      {hotkeyBadge.label}
                    </span>
                  </div>
                  <p className="text-[0.8125rem] text-[var(--ink-muted)]">
                    Keyboard-first launcher for Monitor, Keep Awake, Power Plans,
                    and navigation.
                  </p>
                </div>
              </div>
              <button
                type="button"
                onClick={() => onToggleWindow("palette")}
                className="caliber-pressable cursor-pointer rounded-lg border border-[var(--border-default)] bg-[var(--surface)] px-3 py-1.5 text-[0.8125rem] font-medium text-[var(--ink-primary)] hover:border-[var(--border-strong)] hover:bg-[var(--surface-hover)]"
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
                    displayConfiguredShortcut.toLowerCase() ===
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
                          ? "cursor-pointer rounded-md border border-[var(--accent)] bg-[var(--accent-soft)] px-2 py-1 font-mono text-xs font-medium text-[var(--accent)]"
                          : "cursor-pointer rounded-md border border-[var(--border-subtle)] bg-[var(--well)] px-2 py-1 font-mono text-xs text-[var(--ink-secondary)] hover:border-[var(--border-default)] hover:text-[var(--ink-primary)] disabled:opacity-50"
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
                  className="cursor-pointer rounded-md border border-[var(--border-subtle)] bg-[var(--surface)] px-2 py-1 text-xs text-[var(--ink-muted)] hover:border-[var(--border-default)] hover:text-[var(--ink-primary)] disabled:cursor-not-allowed disabled:opacity-45"
                >
                  Disable
                </button>
              </div>

              <div className="flex flex-wrap items-center gap-1.5">
                <button
                  type="button"
                  aria-pressed={recordingHotkey}
                  data-shortcut-recorder="true"
                  disabled={savingHotkey}
                  onClick={() => {
                    setRecorderError(null);
                    setRecordingHotkey((prev) => !prev);
                  }}
                  className={cn(
                    "caliber-pressable cursor-pointer rounded-lg border px-2.5 py-1 text-[0.8125rem] font-medium disabled:cursor-not-allowed disabled:opacity-45",
                    recordingHotkey
                      ? "border-[var(--accent)] bg-[var(--accent-soft)] text-[var(--accent)]"
                      : "border-[var(--border-default)] bg-[var(--surface)] text-[var(--ink-secondary)] hover:border-[var(--border-strong)] hover:bg-[var(--surface-hover)] hover:text-[var(--ink-primary)]",
                  )}
                >
                  {recordingHotkey ? "Listening... (Esc)" : "Record"}
                </button>
                <label htmlFor="palette-shortcut-input" className="sr-only">
                  Custom Command Palette global shortcut
                </label>
                <input
                  id="palette-shortcut-input"
                  type="text"
                  value={shortcutDraft}
                  disabled={savingHotkey || recordingHotkey}
                  onChange={(e) => {
                    setRecorderError(null);
                    setShortcutOverride(e.target.value);
                  }}
                  placeholder="e.g. Ctrl+Alt+Space"
                  className="w-36 rounded-lg border border-[var(--border-default)] bg-[var(--surface)] px-2.5 py-1 font-mono text-[0.8125rem] text-[var(--ink-primary)] focus:border-[var(--accent)]"
                />
                <button
                  type="submit"
                  disabled={
                    savingHotkey ||
                    recordingHotkey ||
                    (shortcutDraft.trim() === displayConfiguredShortcut &&
                      hotkeyStatus.state !== "conflict")
                  }
                  className="caliber-pressable cursor-pointer rounded-lg bg-[var(--accent-solid)] px-3 py-1 text-[0.8125rem] font-medium text-[var(--accent-on-solid)] hover:bg-[var(--accent-solid-hover)] disabled:cursor-not-allowed disabled:opacity-45"
                >
                  Apply
                </button>
              </div>
            </form>
          </div>
        </div>
      </section>

      {/* Modules Group */}
      <section className="space-y-2.5">
        <div className="flex flex-wrap items-baseline justify-between gap-2">
          <h2 className="text-[0.9375rem] font-semibold text-[var(--ink-primary)]">
            Modules
          </h2>
          <p className="text-[0.8125rem] text-[var(--ink-muted)]">
            Disabled modules hold zero threads, timers, or OS handles.
          </p>
        </div>

        <ul className="divide-y divide-[var(--border-subtle)] overflow-hidden rounded-xl border border-[var(--border-subtle)] bg-[var(--surface-raised)]">
          {modules.map((mod) => {
            const isBusy = busyModules.has(mod.id);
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
                      <p className="text-[0.875rem] font-medium text-[var(--ink-primary)]">
                        {mod.name}
                      </p>
                      <span className="inline-flex items-center gap-1.5 text-xs text-[var(--ink-muted)]">
                        <StatusDot tone={health.tone} />
                        {health.label}
                      </span>
                    </div>
                    <p className="text-[0.8125rem] text-[var(--ink-muted)]">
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

      {/* Session Modes Group */}
      <section className="space-y-2.5">
        <div className="space-y-0.5">
          <h2 className="text-[0.9375rem] font-semibold text-[var(--ink-primary)]">
            Session Modes
          </h2>
          <p className="max-w-[65ch] text-[0.8125rem] text-[var(--ink-muted)]">
            Optionally apply Windows Efficiency mode to background apps while a
            session is active. Lists are empty by default and restore
            automatically when the session ends.
          </p>
        </div>

        <div className="divide-y divide-[var(--border-subtle)] overflow-hidden rounded-xl border border-[var(--border-subtle)] bg-[var(--surface-raised)]">
          <div className="flex flex-wrap items-center justify-between gap-3 px-4 py-3.5">
            <div className="space-y-0.5">
              <p className="text-[0.875rem] font-medium text-[var(--ink-primary)]">
                Mode Profile
              </p>
              <p className="text-[0.8125rem] text-[var(--ink-muted)]">
                Choose a mode to view or edit its Efficiency mode app list (
                <span className="font-mono tabular-nums">
                  {currentModeApps.length}/{MAX_SESSION_TAME_APPS}
                </span>
                ).
              </p>
            </div>
            <SegmentedControl
              options={SESSION_MODE_OPTIONS}
              value={selectedSessionMode}
              disabled={savingSessionProfiles}
              ariaLabel="Session mode profile"
              onChange={(mode) => {
                setSelectedSessionMode(mode);
                setSessionAppError(null);
              }}
            />
          </div>

          <div className="space-y-3 px-4 py-3.5">
            {processesDisabled ? (
              <p className="text-[0.8125rem] text-[var(--signal-warn)]">
                Processes module is disabled — Efficiency mode rules will be
                skipped until enabled.
              </p>
            ) : null}

            {currentModeApps.length === 0 ? (
              <p className="text-[0.8125rem] text-[var(--ink-muted)]">
                No background apps configured for {selectedModeLabel} mode.
              </p>
            ) : (
              <ul className="flex flex-wrap gap-1.5">
                {currentModeApps.map((app) => (
                  <li
                    key={app}
                    className="inline-flex items-center gap-1.5 rounded-md border border-[var(--border-subtle)] bg-[var(--well)] py-1 pr-1.5 pl-2.5 font-mono text-xs text-[var(--ink-primary)]"
                  >
                    <span>{app}</span>
                    <button
                      type="button"
                      disabled={savingSessionProfiles}
                      aria-label={`Remove ${app} from ${selectedModeLabel} mode`}
                      onClick={() => handleRemoveSessionApp(app)}
                      className="flex h-4 w-4 cursor-pointer items-center justify-center rounded text-[var(--ink-muted)] hover:bg-[var(--surface-hover)] hover:text-[var(--ink-primary)] disabled:cursor-not-allowed disabled:opacity-45"
                    >
                      <X aria-hidden="true" className="h-3 w-3" />
                    </button>
                  </li>
                ))}
              </ul>
            )}

            <form
              onSubmit={handleAddSessionApp}
              noValidate
              className="flex flex-wrap items-center gap-2"
            >
              <label htmlFor="session-mode-app-input" className="sr-only">
                Add background app for {selectedModeLabel} mode
              </label>
              <input
                id="session-mode-app-input"
                type="text"
                value={sessionAppDraft}
                disabled={
                  savingSessionProfiles ||
                  currentModeApps.length >= MAX_SESSION_TAME_APPS
                }
                aria-invalid={sessionAppError ? "true" : undefined}
                aria-describedby={
                  sessionAppError ? "session-mode-app-error" : undefined
                }
                onChange={(event) => {
                  setSessionAppDraft(event.target.value);
                  if (sessionAppError) setSessionAppError(null);
                }}
                placeholder="e.g. discord, slack, teams"
                className={cn(
                  "min-w-[200px] flex-1 rounded-lg border bg-[var(--surface)] px-2.5 py-1.5 font-mono text-[0.8125rem] text-[var(--ink-primary)] placeholder:font-sans placeholder:text-[var(--ink-muted)] sm:max-w-xs",
                  sessionAppError
                    ? "border-[var(--signal-danger)] focus:border-[var(--signal-danger)]"
                    : "border-[var(--border-default)] focus:border-[var(--accent)]",
                )}
              />
              <button
                type="submit"
                disabled={
                  savingSessionProfiles ||
                  currentModeApps.length >= MAX_SESSION_TAME_APPS
                }
                className="caliber-pressable inline-flex cursor-pointer items-center gap-1 rounded-lg border border-[var(--border-default)] bg-[var(--surface)] px-3 py-1.5 text-[0.8125rem] font-medium text-[var(--ink-primary)] hover:border-[var(--border-strong)] hover:bg-[var(--surface-hover)] disabled:cursor-not-allowed disabled:opacity-45"
              >
                <Plus aria-hidden="true" className="h-3.5 w-3.5" />
                Add App
              </button>
            </form>

            {sessionAppError ? (
              <p
                id="session-mode-app-error"
                role="alert"
                className="text-[0.8125rem] font-medium text-[var(--signal-danger)]"
              >
                {sessionAppError}
              </p>
            ) : null}
          </div>
        </div>
      </section>

      {/* Monitor & Exporter Group */}
      <section className="space-y-2.5">
        <div className="flex flex-wrap items-baseline justify-between gap-2">
          <h2 className="text-[0.9375rem] font-semibold text-[var(--ink-primary)]">
            Monitor &amp; Exporter
          </h2>
          <p className="text-[0.8125rem] text-[var(--ink-muted)]">
            Saved directly to config and applied whenever Monitor is active.
          </p>
        </div>

        <div className="divide-y divide-[var(--border-subtle)] overflow-hidden rounded-xl border border-[var(--border-subtle)] bg-[var(--surface-raised)]">
          <div className="flex items-center justify-between gap-4 px-4 py-3.5">
            <div className="space-y-0.5">
              <label
                htmlFor="monitor-sensors-toggle"
                className="block cursor-pointer text-[0.875rem] font-medium text-[var(--ink-primary)]"
              >
                Hardware Sensors (HWiNFO64 &amp; ACPI)
              </label>
              <p className="text-[0.8125rem] text-[var(--ink-muted)]">
                Read-only CPU and GPU temperatures, power, and clocks without
                kernel drivers.
              </p>
            </div>
            <Switch
              id="monitor-sensors-toggle"
              checked={config.monitor.sensorsEnabled}
              disabled={savingMonitorSettings}
              ariaLabel="Hardware Sensors (HWiNFO64 and ACPI)"
              onChange={(checked) =>
                void onUpdateMonitorConfig({
                  ...config.monitor,
                  sensorsEnabled: checked,
                })
              }
            />
          </div>

          <div className="flex items-center justify-between gap-4 px-4 py-3.5">
            <div className="space-y-0.5">
              <label
                htmlFor="monitor-acpi-fallback-toggle"
                className="block cursor-pointer text-[0.875rem] font-medium text-[var(--ink-primary)]"
              >
                ACPI Thermal Zone Fallback
              </label>
              <p className="text-[0.8125rem] text-[var(--ink-muted)]">
                Fall back to Windows motherboard thermal zones when HWiNFO64 is
                not running.
              </p>
            </div>
            <Switch
              id="monitor-acpi-fallback-toggle"
              checked={config.monitor.acpiThermalFallback}
              disabled={
                savingMonitorSettings || !config.monitor.sensorsEnabled
              }
              ariaLabel="ACPI Thermal Zone Fallback"
              onChange={(checked) =>
                void onUpdateMonitorConfig({
                  ...config.monitor,
                  acpiThermalFallback: checked,
                })
              }
            />
          </div>

          <div className="flex items-center justify-between gap-4 px-4 py-3.5">
            <div className="space-y-0.5">
              <label
                htmlFor="monitor-fps-toggle"
                className="block cursor-pointer text-[0.875rem] font-medium text-[var(--ink-primary)]"
              >
                Native FPS Tracking
              </label>
              <p className="text-[0.8125rem] text-[var(--ink-muted)]">
                Capture live frame rate and 1% / 0.1% lows for foreground games
                using local providers.
              </p>
            </div>
            <Switch
              id="monitor-fps-toggle"
              checked={config.monitor.fpsEnabled}
              disabled={savingMonitorSettings}
              ariaLabel="Native FPS Tracking"
              onChange={(checked) =>
                void onUpdateMonitorConfig({
                  ...config.monitor,
                  fpsEnabled: checked,
                })
              }
            />
          </div>

          <div className="flex items-center justify-between gap-4 px-4 py-3.5">
            <div className="space-y-0.5">
              <label
                htmlFor="monitor-prometheus-toggle"
                className="block cursor-pointer text-[0.875rem] font-medium text-[var(--ink-primary)]"
              >
                Local Prometheus Exporter
              </label>
              <p className="text-[0.8125rem] text-[var(--ink-muted)]">
                Serve read-only telemetry at{" "}
                <code className="rounded bg-[var(--well)] px-1 py-0.5 font-mono text-xs tabular-nums text-[var(--ink-primary)]">
                  http://127.0.0.1:{config.monitor.prometheusPort}/metrics
                </code>{" "}
                on localhost only.
              </p>
            </div>
            <Switch
              id="monitor-prometheus-toggle"
              checked={config.monitor.prometheusEnabled}
              disabled={savingMonitorSettings}
              ariaLabel="Local Prometheus Exporter"
              onChange={(checked) =>
                void onUpdateMonitorConfig({
                  ...config.monitor,
                  prometheusEnabled: checked,
                })
              }
            />
          </div>

          {config.monitor.prometheusEnabled ? (
            <form
              onSubmit={handlePortSubmit}
              noValidate
              className="flex flex-wrap items-start justify-between gap-3 px-4 py-3.5"
            >
              <div className="space-y-0.5">
                <label
                  htmlFor="monitor-prometheus-port"
                  className="block text-[0.875rem] font-medium text-[var(--ink-primary)]"
                >
                  Prometheus Port
                </label>
                <p
                  id="monitor-prometheus-port-help"
                  className="text-[0.8125rem] text-[var(--ink-muted)]"
                >
                  Binds strictly to{" "}
                  <code className="rounded bg-[var(--well)] px-1 py-0.5 font-mono text-xs text-[var(--ink-primary)]">
                    127.0.0.1
                  </code>{" "}
                  (localhost only). Allowed range: 1024–65535.
                </p>
                {portInvalid ? (
                  <p
                    id="monitor-prometheus-port-error"
                    role="alert"
                    className="pt-0.5 text-[0.8125rem] font-medium text-[var(--signal-danger)]"
                  >
                    Enter a whole port number between 1024 and 65535.
                  </p>
                ) : null}
              </div>

              <div className="flex items-center gap-1.5">
                <input
                  id="monitor-prometheus-port"
                  type="number"
                  inputMode="numeric"
                  min={PROMETHEUS_PORT_MIN}
                  max={PROMETHEUS_PORT_MAX}
                  value={portDraft}
                  disabled={savingMonitorSettings}
                  aria-invalid={portInvalid ? "true" : undefined}
                  aria-describedby={
                    portInvalid
                      ? "monitor-prometheus-port-help monitor-prometheus-port-error"
                      : "monitor-prometheus-port-help"
                  }
                  onChange={(event) => {
                    setPortInteracted(true);
                    setPortOverride(event.target.value);
                  }}
                  onBlur={() => setPortInteracted(true)}
                  className={cn(
                    "w-24 rounded-lg border bg-[var(--surface)] px-2.5 py-1 font-mono text-[0.8125rem] tabular-nums text-[var(--ink-primary)]",
                    portInvalid
                      ? "border-[var(--signal-danger)] focus:border-[var(--signal-danger)]"
                      : "border-[var(--border-default)] focus:border-[var(--accent)]",
                  )}
                />
                <button
                  type="submit"
                  disabled={
                    savingMonitorSettings ||
                    parsedPort === null ||
                    parsedPort === config.monitor.prometheusPort
                  }
                  className="caliber-pressable cursor-pointer rounded-lg bg-[var(--accent-solid)] px-3 py-1 text-[0.8125rem] font-medium text-[var(--accent-on-solid)] hover:bg-[var(--accent-solid-hover)] disabled:cursor-not-allowed disabled:opacity-45"
                >
                  Save Port
                </button>
              </div>
            </form>
          ) : null}
        </div>
      </section>

      {/* Self-Footprint Diagnostics Group */}
      <section className="space-y-2.5">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="space-y-0.5">
            <h2 className="text-[0.9375rem] font-semibold text-[var(--ink-primary)]">
              <button
                type="button"
                aria-expanded={diagnosticsOpen}
                aria-controls="self-diagnostics-panel"
                onClick={() => setDiagnosticsOpen((prev) => !prev)}
                className="inline-flex cursor-pointer items-center gap-1.5 text-left hover:text-[var(--ink-secondary)]"
              >
                {diagnosticsOpen ? (
                  <ChevronDown
                    aria-hidden="true"
                    className="h-4 w-4 text-[var(--ink-muted)]"
                  />
                ) : (
                  <ChevronRight
                    aria-hidden="true"
                    className="h-4 w-4 text-[var(--ink-muted)]"
                  />
                )}
                <span>Self-Footprint Diagnostics</span>
              </button>
            </h2>
            <p className="text-[0.8125rem] text-[var(--ink-muted)]">
              On-demand memory and CPU snapshot for Caliber&apos;s own process
              tree. Zero background polling.
            </p>
          </div>

          <button
            type="button"
            onClick={() => void handleRefreshDiagnostics()}
            disabled={loadingDiagnostics}
            className="caliber-pressable inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-[var(--border-default)] bg-[var(--surface-raised)] px-3 py-1.5 text-[0.8125rem] font-medium text-[var(--ink-primary)] hover:border-[var(--border-strong)] hover:bg-[var(--surface-hover)] disabled:cursor-not-allowed disabled:opacity-50"
          >
            <RefreshCw
              aria-hidden="true"
              className={cn("h-3.5 w-3.5", loadingDiagnostics && "animate-spin")}
            />
            {loadingDiagnostics ? "Refreshing..." : "Refresh"}
          </button>
        </div>

        <ErrorBanner
          error={diagnosticsError}
          onDismiss={() => setDiagnosticsError(null)}
          dismissLabel="Dismiss diagnostics error"
        />

        {diagnosticsOpen ? (
          <div
            id="self-diagnostics-panel"
            className="divide-y divide-[var(--border-subtle)] overflow-hidden rounded-xl border border-[var(--border-subtle)] bg-[var(--surface-raised)]"
          >
            {!diagnostics ? (
              <div className="px-4 py-4 text-[0.8125rem] text-[var(--ink-muted)]">
                {loadingDiagnostics
                  ? "Sampling Caliber process footprint..."
                  : "Click Refresh to measure Caliber host working set against the 50 MB budget along with WebView2 and child processes."}
              </div>
            ) : (
              <>
                <div className="space-y-3 px-4 py-3.5">
                  <div className="flex flex-wrap items-baseline justify-between gap-2">
                    <div className="flex flex-wrap items-baseline gap-2">
                      <span className="text-[0.875rem] font-medium text-[var(--ink-primary)]">
                        Caliber Host Budget
                      </span>
                      <span className="font-mono text-[0.8125rem] tabular-nums text-[var(--ink-secondary)]">
                        {formatMegabytes(diagnostics.hostMemoryBytes)} /{" "}
                        {formatMegabytes(budgetBytes)} budget
                      </span>
                    </div>
                    <span className="font-mono text-xs tabular-nums text-[var(--ink-muted)]">
                      Captured{" "}
                      <time
                        dateTime={diagnostics.capturedAt}
                        title={diagnostics.capturedAt}
                      >
                        {formatLocalTimestamp(diagnostics.capturedAt)}
                      </time>
                    </span>
                  </div>

                  <meter
                    className="caliber-meter"
                    aria-label={`Caliber host working set versus ${formatMegabytes(budgetBytes)} budget`}
                    min={0}
                    max={budgetBytes}
                    optimum={0}
                    low={budgetBytes * 0.75}
                    high={budgetBytes * 0.9}
                    value={Math.min(hostBytes, budgetBytes)}
                  />

                  <dl
                    className={cn(
                      "grid grid-cols-2 gap-3 pt-1",
                      showPresentMonSummary ? "sm:grid-cols-4" : "sm:grid-cols-3",
                    )}
                  >
                    <div className="space-y-0.5">
                      <dt className="text-xs font-medium text-[var(--ink-muted)]">
                        Host
                      </dt>
                      <dd className="font-mono text-[0.8125rem] font-medium tabular-nums text-[var(--ink-primary)]">
                        {formatMegabytes(diagnostics.hostMemoryBytes)}
                      </dd>
                    </div>
                    <div className="space-y-0.5">
                      <dt className="text-xs font-medium text-[var(--ink-muted)]">
                        WebView2
                      </dt>
                      <dd className="font-mono text-[0.8125rem] font-medium tabular-nums text-[var(--ink-primary)]">
                        {formatMegabytes(diagnostics.webviewMemoryBytes)}
                      </dd>
                    </div>
                    {showPresentMonSummary ? (
                      <div className="space-y-0.5">
                        <dt className="text-xs font-medium text-[var(--ink-muted)]">
                          PresentMon
                        </dt>
                        <dd className="font-mono text-[0.8125rem] font-medium tabular-nums text-[var(--ink-primary)]">
                          {formatMegabytes(diagnostics.childMemoryBytes)}
                        </dd>
                      </div>
                    ) : null}
                    <div className="space-y-0.5">
                      <dt className="text-xs font-medium text-[var(--ink-muted)]">
                        Total Tree
                      </dt>
                      <dd className="font-mono text-[0.8125rem] font-medium tabular-nums text-[var(--ink-primary)]">
                        {formatMegabytes(diagnostics.totalMemoryBytes)}
                      </dd>
                    </div>
                  </dl>
                </div>

                {diagnostics.processes.length === 0 ? (
                  <div className="px-4 py-3 text-[0.8125rem] text-[var(--ink-muted)]">
                    No Caliber processes reported in this snapshot.
                  </div>
                ) : (
                  <div className="overflow-x-auto">
                    <table className="w-full border-collapse text-left text-[0.8125rem]">
                      <caption className="sr-only">
                        Caliber process tree memory and CPU breakdown
                      </caption>
                      <thead className="border-b border-[var(--border-subtle)] bg-[var(--well)]/75 text-xs tracking-[0.04em] text-[var(--ink-muted)] uppercase">
                        <tr>
                          <th scope="col" className="px-4 py-2 font-medium">
                            Process
                          </th>
                          <th scope="col" className="px-3 py-2 font-medium">
                            Role
                          </th>
                          <th scope="col" className="px-3 py-2 text-right font-medium">
                            PID
                          </th>
                          <th scope="col" className="px-3 py-2 text-right font-medium">
                            Memory
                          </th>
                          <th scope="col" className="px-4 py-2 text-right font-medium">
                            CPU
                          </th>
                        </tr>
                      </thead>
                      <tbody className="divide-y divide-[var(--border-subtle)]">
                        {diagnostics.processes.map((entry) => (
                          <tr
                            key={`${entry.role}-${entry.pid}`}
                            className="transition-colors duration-100 hover:bg-[var(--surface-hover)]/50"
                          >
                            <td className="px-4 py-2 font-mono text-[var(--ink-primary)]">
                              {entry.name}
                            </td>
                            <td className="px-3 py-2 text-[var(--ink-secondary)]">
                              {ROLE_LABELS[entry.role]}
                            </td>
                            <td className="px-3 py-2 text-right font-mono tabular-nums text-[var(--ink-muted)]">
                              {entry.pid}
                            </td>
                            <td className="px-3 py-2 text-right font-mono tabular-nums text-[var(--ink-primary)]">
                              {formatMegabytes(entry.memoryBytes)}
                            </td>
                            <td className="px-4 py-2 text-right font-mono tabular-nums text-[var(--ink-secondary)]">
                              {formatCpuPercent(entry.cpuUsagePercent)}
                            </td>
                          </tr>
                        ))}
                      </tbody>
                    </table>
                  </div>
                )}
              </>
            )}
          </div>
        ) : null}
      </section>

      {/* About & Updates Group */}
      <section className="space-y-2.5">
        <div className="space-y-0.5">
          <h2 className="text-[0.9375rem] font-semibold text-[var(--ink-primary)]">
            About &amp; Updates
          </h2>
          <p className="text-[0.8125rem] text-[var(--ink-muted)]">
            Checks GitHub Releases on demand. Zero background network requests.
          </p>
        </div>

        <ErrorBanner
          error={updateError}
          onDismiss={() => setUpdateError(null)}
          dismissLabel="Dismiss update check error"
        />

        <div className="divide-y divide-[var(--border-subtle)] overflow-hidden rounded-xl border border-[var(--border-subtle)] bg-[var(--surface-raised)]">
          <div className="flex flex-wrap items-center justify-between gap-3 px-4 py-3.5">
            <div className="space-y-0.5">
              <div className="flex flex-wrap items-center gap-2">
                <p className="text-[0.875rem] font-medium text-[var(--ink-primary)]">
                  Caliber
                </p>
                <span className="rounded-md border border-[var(--border-subtle)] bg-[var(--well)] px-2 py-0.5 font-mono text-xs tabular-nums text-[var(--ink-secondary)]">
                  v{appVersion}
                </span>
              </div>
              <p className="text-[0.8125rem] text-[var(--ink-muted)]">
                Manual release check via Windows WinHTTP against{" "}
                <code className="rounded bg-[var(--well)] px-1 py-0.5 font-mono text-xs text-[var(--ink-primary)]">
                  github.com/luminsdev/caliber
                </code>
                .
              </p>
            </div>

            <div className="flex flex-wrap items-center gap-2">
              <button
                type="button"
                disabled={openingReleasePage || installingUpdate}
                onClick={() => void handleOpenReleasePage(null)}
                className="caliber-pressable inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-[var(--border-default)] bg-[var(--surface)] px-3 py-1.5 text-[0.8125rem] font-medium text-[var(--ink-primary)] hover:border-[var(--border-strong)] hover:bg-[var(--surface-hover)] disabled:cursor-not-allowed disabled:opacity-50"
              >
                <ExternalLink aria-hidden="true" className="h-3.5 w-3.5" />
                Releases
              </button>
              <button
                type="button"
                disabled={checkingUpdates || installingUpdate}
                onClick={() => void handleCheckForUpdates()}
                className="caliber-pressable inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-[var(--border-default)] bg-[var(--surface)] px-3 py-1.5 text-[0.8125rem] font-medium text-[var(--ink-primary)] hover:border-[var(--border-strong)] hover:bg-[var(--surface-hover)] disabled:cursor-not-allowed disabled:opacity-50"
              >
                <RefreshCw
                  aria-hidden="true"
                  className={cn(
                    "h-3.5 w-3.5",
                    checkingUpdates && "animate-spin",
                  )}
                />
                {checkingUpdates ? "Checking..." : "Check for Updates"}
              </button>
            </div>
          </div>

          <div aria-live="polite">
            {updateResult ? (
              <div className="space-y-3 px-4 py-3.5">
                <div className="flex flex-wrap items-center justify-between gap-3">
                  <div className="min-w-0 space-y-1">
                    {updateResult.status === "update_available" ? (
                      <>
                        <div className="flex flex-wrap items-center gap-2">
                          <StatusDot tone="degraded" />
                          <p className="inline-flex items-center gap-1 text-[0.875rem] font-medium text-[var(--ink-primary)]">
                            <ArrowUpRight
                              aria-hidden="true"
                              className="h-3.5 w-3.5 text-[var(--signal-warn)]"
                            />
                            <span className="tabular-nums">
                              Caliber v{updateResult.latestVersion} is available
                            </span>
                          </p>
                          {updateResult.installerSizeBytes != null ? (
                            <span className="rounded-md border border-[var(--border-subtle)] bg-[var(--well)] px-1.5 py-0.5 font-mono text-xs tabular-nums text-[var(--ink-muted)]">
                              {formatMegabytes(updateResult.installerSizeBytes)}
                            </span>
                          ) : null}
                        </div>
                        <p className="text-[0.8125rem] text-[var(--ink-muted)]">
                          {updateResult.releaseName ? (
                            <>
                              <span className="text-[var(--ink-secondary)]">
                                {updateResult.releaseName}
                              </span>
                              {" · "}
                            </>
                          ) : null}
                          {updateResult.publishedAt ? (
                            <>
                              Published{" "}
                              <time
                                dateTime={updateResult.publishedAt}
                                title={updateResult.publishedAt}
                                className="font-mono text-xs tabular-nums"
                              >
                                {formatLocalTimestamp(updateResult.publishedAt)}
                              </time>
                              {" · "}
                            </>
                          ) : null}
                          {updateResult.canInstallInApp ? (
                            "Verified with Ed25519 signature before running the per-user NSIS updater."
                          ) : (
                            <>
                              No signed installer attached — verify{" "}
                              <code className="rounded bg-[var(--well)] px-1 py-0.5 font-mono text-xs text-[var(--ink-primary)]">
                                SHA256SUMS.txt
                              </code>{" "}
                              on GitHub before running the installer.
                            </>
                          )}
                        </p>
                        {updateNotice ? (
                          <p className="text-[0.8125rem] text-[var(--ink-secondary)]">
                            {updateNotice}
                          </p>
                        ) : null}
                      </>
                    ) : (
                      <>
                        <div className="flex flex-wrap items-center gap-2">
                          <StatusDot tone="running" />
                          <p className="text-[0.875rem] font-medium text-[var(--ink-primary)]">
                            {updateResult.status === "ahead"
                              ? "Ahead of latest release"
                              : "You're up to date"}
                          </p>
                          <span className="font-mono text-xs tabular-nums text-[var(--ink-muted)]">
                            latest v{updateResult.latestVersion}
                          </span>
                        </div>
                        <p className="text-[0.8125rem] text-[var(--ink-muted)]">
                          Checked{" "}
                          <time
                            dateTime={updateResult.checkedAt}
                            title={updateResult.checkedAt}
                            className="font-mono text-xs tabular-nums"
                          >
                            {formatLocalTimestamp(updateResult.checkedAt)}
                          </time>
                        </p>
                      </>
                    )}
                  </div>

                  {updateResult.status === "update_available" &&
                  !installingUpdate ? (
                    <div className="flex flex-wrap items-center gap-2">
                      {updateResult.canInstallInApp ? (
                        <>
                          <button
                            type="button"
                            disabled={openingReleasePage}
                            onClick={() =>
                              void handleOpenReleasePage(
                                updateResult.releaseUrl,
                              )
                            }
                            className="caliber-pressable inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-[var(--border-default)] bg-[var(--surface)] px-3 py-1.5 text-[0.8125rem] font-medium text-[var(--ink-primary)] hover:border-[var(--border-strong)] hover:bg-[var(--surface-hover)] disabled:cursor-not-allowed disabled:opacity-50"
                          >
                            <ExternalLink
                              aria-hidden="true"
                              className="h-3.5 w-3.5"
                            />
                            Release Page
                          </button>
                          <button
                            type="button"
                            disabled={checkingUpdates}
                            onClick={() =>
                              void handleDownloadAndInstallUpdate(
                                updateResult.latestVersion,
                              )
                            }
                            className="caliber-pressable inline-flex cursor-pointer items-center gap-1.5 rounded-lg bg-[var(--accent-solid)] px-3 py-1.5 text-[0.8125rem] font-medium text-[var(--accent-on-solid)] hover:bg-[var(--accent-solid-hover)] disabled:cursor-not-allowed disabled:opacity-50"
                          >
                            <Download
                              aria-hidden="true"
                              className="h-3.5 w-3.5"
                            />
                            Download &amp; Install
                          </button>
                        </>
                      ) : (
                        <button
                          type="button"
                          disabled={openingReleasePage}
                          onClick={() =>
                            void handleOpenReleasePage(updateResult.releaseUrl)
                          }
                          className="caliber-pressable inline-flex cursor-pointer items-center gap-1.5 rounded-lg bg-[var(--accent-solid)] px-3 py-1.5 text-[0.8125rem] font-medium text-[var(--accent-on-solid)] hover:bg-[var(--accent-solid-hover)] disabled:cursor-not-allowed disabled:opacity-50"
                        >
                          <ExternalLink
                            aria-hidden="true"
                            className="h-3.5 w-3.5"
                          />
                          Open Release Page
                        </button>
                      )}
                    </div>
                  ) : null}
                </div>
              </div>
            ) : null}
          </div>

          {installingUpdate && updateProgress ? (
            <div className="px-4 py-3.5">
              <div className="space-y-2 rounded-lg border border-[var(--border-subtle)] bg-[var(--well)] p-3">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <p
                    aria-live="polite"
                    className="text-[0.8125rem] font-medium text-[var(--ink-primary)]"
                  >
                    {updateProgress.stage === "downloading"
                      ? `Downloading Caliber v${updateProgress.version}...`
                      : updateProgress.stage === "verifying"
                        ? "Verifying Ed25519 signature..."
                        : updateProgress.stage === "installing"
                          ? "Launching installer — Caliber will restart shortly..."
                          : "Cancelling update download..."}
                  </p>
                  <div className="flex items-center gap-2.5">
                    {updateProgress.stage === "downloading" ? (
                      <>
                        <span className="font-mono text-xs tabular-nums text-[var(--ink-secondary)]">
                          {updateProgress.totalBytes != null
                            ? `${formatMegabytes(updateProgress.downloadedBytes)} / ${formatMegabytes(updateProgress.totalBytes)}${updateProgressPercent != null ? ` (${updateProgressPercent}%)` : ""}`
                            : formatMegabytes(updateProgress.downloadedBytes)}
                        </span>
                        <button
                          type="button"
                          disabled={cancellingUpdate}
                          onClick={() => void handleCancelUpdateDownload()}
                          className="caliber-pressable cursor-pointer rounded-md border border-[var(--border-default)] bg-[var(--surface)] px-2.5 py-1 text-xs font-medium text-[var(--ink-secondary)] hover:border-[var(--border-strong)] hover:text-[var(--ink-primary)] disabled:cursor-not-allowed disabled:opacity-50"
                        >
                          {cancellingUpdate ? "Cancelling..." : "Cancel"}
                        </button>
                      </>
                    ) : null}
                  </div>
                </div>

                <div
                  role="progressbar"
                  aria-label="Update download progress"
                  aria-valuemin={0}
                  aria-valuemax={100}
                  aria-valuenow={
                    updateProgress.stage === "downloading"
                      ? (updateProgressPercent ?? undefined)
                      : updateProgress.stage === "verifying" ||
                          updateProgress.stage === "installing"
                        ? 100
                        : undefined
                  }
                  className="h-1.5 w-full overflow-hidden rounded-full bg-[var(--surface)]"
                >
                  <div
                    className={cn(
                      "h-full rounded-full bg-[var(--accent-solid)]",
                      updateProgress.stage === "downloading" &&
                        updateProgressPercent == null &&
                        "w-1/3 animate-pulse",
                      (updateProgress.stage === "verifying" ||
                        updateProgress.stage === "installing") &&
                        "w-full animate-pulse",
                    )}
                    style={
                      updateProgress.stage === "downloading" &&
                      updateProgressPercent != null
                        ? { width: `${updateProgressPercent}%` }
                        : undefined
                    }
                  />
                </div>
              </div>
            </div>
          ) : null}
        </div>
      </section>
    </div>
  );
}
