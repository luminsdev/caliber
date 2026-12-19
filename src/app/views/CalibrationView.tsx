import { useCallback, useEffect, useRef, useState } from "react";
import {
  Activity,
  AlertTriangle,
  ArrowLeft,
  Check,
  CheckCircle2,
  Command,
  Copy,
  FolderOpen,
  Gamepad2,
  Plus,
  RefreshCw,
  RotateCcw,
  ShieldCheck,
  Sparkles,
  X,
} from "lucide-react";
import {
  commands,
  type AppConfig,
  type AppError,
  type AuditEntry,
  type CalibrationSnapshot,
  type HotkeyStatus,
  type HygieneConfig,
  type MainSection,
  type ModuleId,
  type SessionState,
  type WindowLabel,
} from "@/shared/ipc";
import { cn } from "@/shared/ui/cn";
import { ErrorBanner } from "@/shared/ui/ErrorBanner";
import { Kbd } from "@/shared/ui/Kbd";
import { StatusDot, type HealthTone } from "@/shared/ui/StatusDot";
import { formatShortcutDisplay } from "./shortcutCapture";

export interface CalibrationViewProps {
  config: AppConfig;
  hotkeyStatus: HotkeyStatus;
  hotkeyError: AppError | null;
  session: SessionState;
  auditEntries: AuditEntry[];
  savingHotkey: boolean;
  busyModules: ReadonlySet<ModuleId>;
  onUpdatePaletteShortcut: (shortcut: string) => Promise<boolean>;
  onDismissHotkeyError: () => void;
  onUpdateHygieneConfig: (next: HygieneConfig) => Promise<AppConfig | null>;
  onToggleModule: (module: ModuleId, enabled: boolean) => Promise<void>;
  onToggleWindow: (label: WindowLabel) => void;
  onSetDismissed: (dismissed: boolean) => Promise<void>;
  onNavigate: (section: MainSection) => void;
}

const HOTKEY_PRESETS = [
  "Alt+Space",
  "Ctrl+Alt+Space",
  "Alt+Shift+Space",
  "Ctrl+Shift+P",
] as const;

const PERF_LOG_USERS_COMMAND =
  'net localgroup "Performance Log Users" "%USERNAME%" /add';
const MAX_PROJECT_SCAN_ROOTS = 20;

function normalizeRootKey(raw: string): string {
  return raw.trim().replace(/[\\/]+$/, "").replace(/\//g, "\\").toLowerCase();
}

function cleanRootInput(raw: string): string {
  return raw.trim().replace(/[\\/]+$/, "");
}

function resolveHotkeyBadge(status: HotkeyStatus): {
  tone: HealthTone;
  label: string;
} {
  if (status.state === "registered") {
    return { tone: "running", label: "Registered" };
  }
  if (status.state === "conflict") {
    return { tone: "degraded", label: "Conflict" };
  }
  return { tone: "disabled", label: "Disabled" };
}

function CalibrationSkeleton() {
  return (
    <div
      aria-label="Checking system calibration"
      aria-busy="true"
      className="divide-y divide-[var(--border-subtle)] overflow-hidden rounded-xl border border-[var(--border-subtle)] bg-[var(--surface-raised)]"
    >
      {Array.from({ length: 5 }, (_, index) => (
        <div
          key={index}
          className="flex items-start justify-between gap-4 px-4 py-4"
        >
          <div className="flex min-w-0 flex-1 items-start gap-3">
            <div className="caliber-skeleton h-8 w-8 shrink-0 rounded-lg" />
            <div className="min-w-0 flex-1 space-y-2 pt-0.5">
              <div className="caliber-skeleton h-4 w-48 rounded" />
              <div className="caliber-skeleton h-3.5 w-80 max-w-full rounded" />
            </div>
          </div>
          <div className="caliber-skeleton h-7 w-24 shrink-0 rounded-md" />
        </div>
      ))}
    </div>
  );
}

export function CalibrationView({
  config,
  hotkeyStatus,
  hotkeyError,
  session,
  auditEntries,
  savingHotkey,
  busyModules,
  onUpdatePaletteShortcut,
  onDismissHotkeyError,
  onUpdateHygieneConfig,
  onToggleModule,
  onToggleWindow,
  onSetDismissed,
  onNavigate,
}: CalibrationViewProps) {
  const [snapshot, setSnapshot] = useState<CalibrationSnapshot | null>(null);
  const [loading, setLoading] = useState(true);
  const [probeError, setProbeError] = useState<AppError | null>(null);
  const [actionError, setActionError] = useState<AppError | null>(null);

  const [copiedCommand, setCopiedCommand] = useState(false);
  const [copyError, setCopyError] = useState<string | null>(null);
  const [showShortcutPresets, setShowShortcutPresets] = useState(false);

  const [rootDraft, setRootDraft] = useState("");
  const [rootError, setRootError] = useState<string | null>(null);
  const [savingRoots, setSavingRoots] = useState(false);
  const [pickingFolder, setPickingFolder] = useState(false);

  const [keepAwakeActiveExternal, setKeepAwakeActiveExternal] = useState(false);
  const [tryoutPhase, setTryoutPhase] = useState<"idle" | "active" | "verified">(
    "idle",
  );
  const [tryoutEntry, setTryoutEntry] = useState<AuditEntry | null>(null);
  const [tryoutKnownIds, setTryoutKnownIds] = useState<ReadonlySet<string>>(
    () => new Set(),
  );
  const [tryoutBusy, setTryoutBusy] = useState(false);
  const [markingDone, setMarkingDone] = useState(false);

  const mountedRef = useRef(true);
  const probeSeqRef = useRef(0);
  const powerEnabledRef = useRef(config.modules.power);
  const copyTimerRef = useRef<number | null>(null);

  useEffect(() => {
    powerEnabledRef.current = config.modules.power;
  }, [config.modules.power]);

  const runProbe = useCallback(async (checkPower: boolean) => {
    const seq = ++probeSeqRef.current;
    setLoading(true);
    setProbeError(null);
    try {
      const [calResult, powerResult] = await Promise.all([
        commands.getCalibrationSnapshot(),
        checkPower ? commands.getPowerState() : Promise.resolve(null),
      ]);
      if (!mountedRef.current || seq !== probeSeqRef.current) {
        return;
      }
      if (calResult.status === "ok") {
        setSnapshot(calResult.data);
        setProbeError(null);
      } else {
        setProbeError(calResult.error);
      }
      if (powerResult && powerResult.status === "ok") {
        setKeepAwakeActiveExternal(powerResult.data.keepAwake.active);
      } else if (!checkPower) {
        setKeepAwakeActiveExternal(false);
      }
    } finally {
      if (mountedRef.current && seq === probeSeqRef.current) {
        setLoading(false);
      }
    }
  }, []);

  useEffect(() => {
    mountedRef.current = true;
    let cancelled = false;
    const seq = ++probeSeqRef.current;
    const shouldCheckPower = powerEnabledRef.current;

    const hydrate = async () => {
      try {
        const [calResult, powerResult] = await Promise.all([
          commands.getCalibrationSnapshot(),
          shouldCheckPower ? commands.getPowerState() : Promise.resolve(null),
        ]);
        if (cancelled || seq !== probeSeqRef.current) {
          return;
        }
        if (calResult.status === "ok") {
          setSnapshot(calResult.data);
          setProbeError(null);
        } else {
          setProbeError(calResult.error);
        }
        if (powerResult && powerResult.status === "ok") {
          setKeepAwakeActiveExternal(powerResult.data.keepAwake.active);
        }
      } finally {
        if (!cancelled && seq === probeSeqRef.current) {
          setLoading(false);
        }
      }
    };

    void hydrate();

    return () => {
      cancelled = true;
      mountedRef.current = false;
      probeSeqRef.current += 1;
      if (copyTimerRef.current !== null) {
        window.clearTimeout(copyTimerRef.current);
        copyTimerRef.current = null;
      }
    };
  }, []);

  useEffect(() => {
    if (!config.modules.power) {
      return;
    }
    let cancelled = false;
    const syncPower = async () => {
      const result = await commands.getPowerState();
      if (!cancelled && mountedRef.current && result.status === "ok") {
        setKeepAwakeActiveExternal(result.data.keepAwake.active);
      }
    };
    void syncPower();
    return () => {
      cancelled = true;
    };
  }, [config.modules.power]);

  const effectiveTryoutEntry =
    tryoutEntry ??
    (tryoutPhase === "active"
      ? (auditEntries.find(
          (entry) =>
            entry.action === "keep_awake.start" &&
            entry.undoAction !== null &&
            !tryoutKnownIds.has(entry.id),
        ) ?? null)
      : null);

  const tryoutRevertedExternally =
    tryoutPhase === "active" &&
    effectiveTryoutEntry !== null &&
    auditEntries.some(
      (entry) =>
        entry.outcome === "success" &&
        entry.undoesEntryId === effectiveTryoutEntry.id,
    );

  const effectiveTryoutPhase: "idle" | "active" | "verified" =
    tryoutRevertedExternally ? "verified" : tryoutPhase;

  const handleCopyCommand = async () => {
    setCopyError(null);
    try {
      await navigator.clipboard.writeText(PERF_LOG_USERS_COMMAND);
      if (!mountedRef.current) return;
      setCopiedCommand(true);
      if (copyTimerRef.current !== null) {
        window.clearTimeout(copyTimerRef.current);
      }
      copyTimerRef.current = window.setTimeout(() => {
        if (mountedRef.current) {
          setCopiedCommand(false);
        }
        copyTimerRef.current = null;
      }, 2000);
    } catch {
      if (mountedRef.current) {
        setCopyError(
          "Could not copy automatically. Select and copy the command manually.",
        );
      }
    }
  };

  const commitProjectRoot = async (rawPath: string): Promise<boolean> => {
    const cleaned = cleanRootInput(rawPath);
    if (!cleaned) {
      setRootError("Enter or browse a folder path first.");
      return false;
    }
    const existingRoots = config.hygiene.projectScanRoots;
    if (existingRoots.length >= MAX_PROJECT_SCAN_ROOTS) {
      setRootError(
        `Hygiene supports up to ${MAX_PROJECT_SCAN_ROOTS} project folders.`,
      );
      return false;
    }
    const key = normalizeRootKey(cleaned);
    if (existingRoots.some((root) => normalizeRootKey(root) === key)) {
      setRootError(`"${cleaned}" is already in your project scan roots.`);
      return false;
    }

    setRootError(null);
    setSavingRoots(true);
    try {
      const updated = await onUpdateHygieneConfig({
        ...config.hygiene,
        projectScanRoots: [...existingRoots, cleaned],
      });
      return updated !== null;
    } finally {
      if (mountedRef.current) {
        setSavingRoots(false);
      }
    }
  };

  const handleBrowseFolder = async () => {
    if (pickingFolder || savingRoots) return;
    setRootError(null);
    setActionError(null);
    setPickingFolder(true);
    try {
      const result = await commands.pickHygieneProjectRoot();
      if (!mountedRef.current) return;
      if (result.status === "error") {
        setActionError(result.error);
        return;
      }
      if (result.data === null) {
        return;
      }
      await commitProjectRoot(result.data);
    } finally {
      if (mountedRef.current) {
        setPickingFolder(false);
      }
    }
  };

  const handleAddRootSubmit = async (event: React.FormEvent) => {
    event.preventDefault();
    const saved = await commitProjectRoot(rootDraft);
    if (saved && mountedRef.current) {
      setRootDraft("");
    }
  };

  const handleRemoveRoot = async (rootToRemove: string) => {
    if (savingRoots) return;
    setRootError(null);
    setSavingRoots(true);
    try {
      await onUpdateHygieneConfig({
        ...config.hygiene,
        projectScanRoots: config.hygiene.projectScanRoots.filter(
          (root) => root !== rootToRemove,
        ),
      });
    } finally {
      if (mountedRef.current) {
        setSavingRoots(false);
      }
    }
  };

  const handleStartTryout = async () => {
    if (tryoutBusy) return;
    setActionError(null);
    setTryoutBusy(true);
    const knownIds = new Set(auditEntries.map((entry) => entry.id));
    setTryoutKnownIds(knownIds);
    try {
      const result = await commands.startKeepAwake(
        15,
        config.power.keepDisplayOn,
      );
      if (!mountedRef.current) return;
      if (result.status === "error") {
        setActionError(result.error);
        return;
      }
      setKeepAwakeActiveExternal(true);
      setTryoutPhase("active");

      const auditResult = await commands.listAuditEntries(10);
      if (!mountedRef.current) return;
      if (auditResult.status === "ok") {
        const matched = auditResult.data.find(
          (entry) =>
            entry.action === "keep_awake.start" &&
            entry.undoAction !== null &&
            !knownIds.has(entry.id),
        );
        if (matched) {
          setTryoutEntry(matched);
        }
      }
    } finally {
      if (mountedRef.current) {
        setTryoutBusy(false);
      }
    }
  };

  const handleUndoTryout = async () => {
    if (tryoutBusy || !effectiveTryoutEntry) return;
    setActionError(null);
    setTryoutBusy(true);
    try {
      const result = await commands.undoAuditEntry(effectiveTryoutEntry.id);
      if (!mountedRef.current) return;
      if (result.status === "error") {
        setActionError(result.error);
        return;
      }
      setKeepAwakeActiveExternal(false);
      setTryoutEntry(null);
      setTryoutPhase("verified");
    } finally {
      if (mountedRef.current) {
        setTryoutBusy(false);
      }
    }
  };

  const handleMarkDone = async () => {
    if (markingDone) return;
    setMarkingDone(true);
    try {
      await onSetDismissed(true);
      if (mountedRef.current) {
        onNavigate("monitor");
      }
    } finally {
      if (mountedRef.current) {
        setMarkingDone(false);
      }
    }
  };

  const hotkeyBadge = resolveHotkeyBadge(hotkeyStatus);
  const shortcutPresetsExpanded =
    showShortcutPresets ||
    hotkeyStatus.state !== "registered" ||
    hotkeyError !== null;
  const projectRoots = config.hygiene.projectScanRoots;
  const sessionActive =
    session.status === "active" || session.status === "recovered";

  const postureReady = snapshot?.isElevated === false;
  const hotkeyReady = hotkeyStatus.state === "registered";
  const sensorsReady =
    config.modules.monitor && snapshot?.hwinfoShm === "connected";
  const fpsReady =
    snapshot !== null &&
    (snapshot.rtssShm === "connected" ||
      (snapshot.presentmonAvailable &&
        (snapshot.inPerfLogUsers === true || snapshot.isElevated === true)));
  const workflowReady =
    projectRoots.length > 0 || effectiveTryoutPhase === "verified";

  const readyCount = snapshot
    ? [postureReady, hotkeyReady, sensorsReady, fpsReady, workflowReady].filter(
        Boolean,
      ).length
    : 0;

  return (
    <div className="space-y-6">
      <header className="space-y-2 border-b border-[var(--border-subtle)] pb-4">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="flex flex-wrap items-center gap-2.5">
            <h1
              tabIndex={-1}
              className="text-[1.25rem] font-semibold tracking-[-0.02em] text-[var(--ink-primary)] outline-none"
            >
              System Calibration
            </h1>
            {snapshot ? (
              <span className="inline-flex items-center gap-1.5 rounded-md border border-[var(--border-subtle)] bg-[var(--well)] px-2 py-0.5 font-mono text-xs tabular-nums text-[var(--ink-secondary)]">
                <StatusDot tone={readyCount === 5 ? "running" : "degraded"} />
                {readyCount}/5 ready
              </span>
            ) : null}
          </div>

          <div className="flex flex-wrap items-center gap-2">
            <button
              type="button"
              aria-busy={loading}
              onClick={() => void runProbe(config.modules.power)}
              className="caliber-pressable inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-[var(--border-default)] bg-[var(--surface)] px-3 py-1.5 text-[0.8125rem] font-medium text-[var(--ink-primary)] hover:border-[var(--border-strong)] hover:bg-[var(--surface-hover)]"
            >
              <RefreshCw
                aria-hidden="true"
                className={cn("h-3.5 w-3.5", loading && "animate-spin")}
              />
              Re-check
            </button>
            <button
              type="button"
              onClick={() => onNavigate("monitor")}
              className="caliber-pressable inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-[var(--border-default)] bg-[var(--surface)] px-3 py-1.5 text-[0.8125rem] font-medium text-[var(--ink-primary)] hover:border-[var(--border-strong)] hover:bg-[var(--surface-hover)]"
            >
              <ArrowLeft aria-hidden="true" className="h-3.5 w-3.5" />
              Back to Workbench
            </button>
            {!config.calibration.dismissed ? (
              <button
                type="button"
                disabled={markingDone}
                onClick={() => void handleMarkDone()}
                className="caliber-pressable cursor-pointer rounded-lg bg-[var(--accent-solid)] px-3 py-1.5 text-[0.8125rem] font-medium text-[var(--accent-on-solid)] hover:bg-[var(--accent-solid-hover)] disabled:cursor-not-allowed disabled:opacity-50"
              >
                Mark Done
              </button>
            ) : null}
          </div>
        </div>

        <p className="max-w-[68ch] text-[0.875rem] text-[var(--ink-secondary)]">
          Verify your standard-user security posture, optional read-only sensors
          and FPS integrations, and reversible action controls. Checks run only
          when this page is open.
        </p>
      </header>

      <ErrorBanner
        error={actionError}
        onDismiss={() => setActionError(null)}
      />

      {loading && !snapshot ? (
        <CalibrationSkeleton />
      ) : probeError && !snapshot ? (
        <div className="space-y-3">
          <ErrorBanner error={probeError} onDismiss={() => setProbeError(null)} />
          <button
            type="button"
            onClick={() => void runProbe(config.modules.power)}
            className="caliber-pressable cursor-pointer rounded-lg bg-[var(--accent-solid)] px-3.5 py-1.5 text-[0.8125rem] font-medium text-[var(--accent-on-solid)] hover:bg-[var(--accent-solid-hover)]"
          >
            Retry
          </button>
        </div>
      ) : snapshot ? (
        <>
          <ErrorBanner
            error={probeError}
            onDismiss={() => setProbeError(null)}
          />

          <ol className="divide-y divide-[var(--border-subtle)] overflow-hidden rounded-xl border border-[var(--border-subtle)] bg-[var(--surface-raised)]">
            {/* 1. Security Posture */}
            <li className="flex flex-wrap items-start justify-between gap-3 px-4 py-4">
              <div className="flex min-w-0 flex-1 items-start gap-3">
                <div className="mt-0.5 flex h-8 w-8 shrink-0 items-center justify-center rounded-lg border border-[var(--border-subtle)] bg-[var(--surface)] text-[var(--ink-secondary)]">
                  <ShieldCheck aria-hidden="true" className="h-4 w-4" />
                </div>
                <div className="min-w-0 space-y-1">
                  <div className="flex flex-wrap items-center gap-2">
                    <h2 className="text-[0.875rem] font-semibold text-[var(--ink-primary)]">
                      Security Posture
                    </h2>
                    <span className="inline-flex items-center gap-1.5 text-xs text-[var(--ink-muted)]">
                      <StatusDot
                        tone={postureReady ? "running" : "degraded"}
                      />
                      {snapshot.isElevated === false
                        ? "Standard User · Zero Drivers"
                        : snapshot.isElevated === true
                          ? "Elevated Session"
                          : "Unverified"}
                    </span>
                  </div>
                  <p className="max-w-[65ch] text-[0.8125rem] text-[var(--ink-secondary)]">
                    {snapshot.isElevated === false
                      ? "Running as a standard user with zero kernel drivers. Safe alongside anti-cheat and Windows Defender."
                      : snapshot.isElevated === true
                        ? "Running with Administrator privileges. Caliber is designed to run as a standard user; restart normally unless elevation is intentional."
                        : "Could not confirm your Windows privilege level right now. Caliber installs zero kernel drivers and never asks for elevation."}
                  </p>
                </div>
              </div>
            </li>

            {/* 2. Command Palette Shortcut */}
            <li className="space-y-3 px-4 py-4">
              <div className="flex flex-wrap items-start justify-between gap-3">
                <div className="flex min-w-0 flex-1 items-start gap-3">
                  <div className="mt-0.5 flex h-8 w-8 shrink-0 items-center justify-center rounded-lg border border-[var(--border-subtle)] bg-[var(--surface)] text-[var(--ink-secondary)]">
                    <Command aria-hidden="true" className="h-4 w-4" />
                  </div>
                  <div className="min-w-0 space-y-1">
                    <div className="flex flex-wrap items-center gap-2">
                      <h2 className="text-[0.875rem] font-semibold text-[var(--ink-primary)]">
                        Command Palette Shortcut
                      </h2>
                      {config.paletteShortcut ? (
                        <Kbd>{formatShortcutDisplay(config.paletteShortcut)}</Kbd>
                      ) : null}
                      <span className="inline-flex items-center gap-1.5 text-xs text-[var(--ink-muted)]">
                        <StatusDot tone={hotkeyBadge.tone} />
                        {hotkeyBadge.label}
                      </span>
                    </div>
                    <p className="max-w-[65ch] text-[0.8125rem] text-[var(--ink-secondary)]">
                      {hotkeyStatus.state === "conflict"
                        ? `${hotkeyStatus.reason} Pick an alternative global shortcut below; in-app Ctrl+K remains available.`
                        : hotkeyStatus.state === "disabled"
                          ? "Global shortcut is disabled. Choose a preset below or use in-app Ctrl+K."
                          : "Global launcher shortcut is registered and ready from any Windows app."}
                    </p>
                  </div>
                </div>

                <div className="flex flex-wrap items-center gap-2">
                  {hotkeyStatus.state === "registered" &&
                  hotkeyError === null ? (
                    <button
                      type="button"
                      aria-expanded={showShortcutPresets}
                      aria-controls="calibration-hotkey-presets"
                      onClick={() => setShowShortcutPresets((prev) => !prev)}
                      className="caliber-pressable cursor-pointer rounded-lg border border-[var(--border-default)] bg-[var(--surface)] px-3 py-1.5 text-[0.8125rem] font-medium text-[var(--ink-primary)] hover:border-[var(--border-strong)] hover:bg-[var(--surface-hover)]"
                    >
                      {showShortcutPresets ? "Hide presets" : "Change shortcut"}
                    </button>
                  ) : null}
                  {hotkeyStatus.state === "conflict" ? (
                    <button
                      type="button"
                      disabled={savingHotkey}
                      onClick={() =>
                        void onUpdatePaletteShortcut(hotkeyStatus.shortcut)
                      }
                      className="caliber-pressable cursor-pointer rounded-lg border border-[var(--border-default)] bg-[var(--surface)] px-3 py-1.5 text-[0.8125rem] font-medium text-[var(--ink-primary)] hover:border-[var(--border-strong)] hover:bg-[var(--surface-hover)] disabled:cursor-not-allowed disabled:opacity-50"
                    >
                      Retry Registration
                    </button>
                  ) : null}
                  <button
                    type="button"
                    onClick={() => onToggleWindow("palette")}
                    className="caliber-pressable cursor-pointer rounded-lg border border-[var(--border-default)] bg-[var(--surface)] px-3 py-1.5 text-[0.8125rem] font-medium text-[var(--ink-primary)] hover:border-[var(--border-strong)] hover:bg-[var(--surface-hover)]"
                  >
                    Test Palette
                  </button>
                </div>
              </div>

              {hotkeyError ? (
                <div className="pl-0 @xl:pl-11">
                  <ErrorBanner
                    error={hotkeyError}
                    onDismiss={onDismissHotkeyError}
                    dismissLabel="Dismiss shortcut error"
                  />
                </div>
              ) : null}

              {shortcutPresetsExpanded ? (
                <div
                  id="calibration-hotkey-presets"
                  className="flex flex-wrap items-center gap-1.5 pl-0 @xl:pl-11"
                >
                  {HOTKEY_PRESETS.map((preset) => {
                    const isCurrent =
                      config.paletteShortcut.toLowerCase() ===
                      preset.toLowerCase();
                    return (
                      <button
                        key={preset}
                        type="button"
                        disabled={savingHotkey}
                        onClick={() => void onUpdatePaletteShortcut(preset)}
                        className={cn(
                          "cursor-pointer rounded-md border px-2 py-1 font-mono text-xs transition-colors duration-100 disabled:cursor-not-allowed disabled:opacity-50",
                          isCurrent
                            ? "border-[var(--accent)] bg-[var(--accent-soft)] font-medium text-[var(--accent)]"
                            : "border-[var(--border-subtle)] bg-[var(--well)] text-[var(--ink-secondary)] hover:border-[var(--border-default)] hover:text-[var(--ink-primary)]",
                        )}
                      >
                        {preset}
                      </button>
                    );
                  })}
                </div>
              ) : null}
            </li>

            {/* 3. Hygiene Project Folders & Live Observe -> Act -> Undo Tryout */}
            <li className="space-y-4 px-4 py-4">
              <div className="flex flex-wrap items-start justify-between gap-3">
                <div className="flex min-w-0 flex-1 items-start gap-3">
                  <div className="mt-0.5 flex h-8 w-8 shrink-0 items-center justify-center rounded-lg border border-[var(--border-subtle)] bg-[var(--surface)] text-[var(--ink-secondary)]">
                    <Sparkles aria-hidden="true" className="h-4 w-4" />
                  </div>
                  <div className="min-w-0 space-y-1">
                    <div className="flex flex-wrap items-center gap-2">
                      <h2 className="text-[0.875rem] font-semibold text-[var(--ink-primary)]">
                        Hygiene Project Folders &amp; Reversible Control Check
                      </h2>
                      <span className="inline-flex items-center gap-1.5 text-xs text-[var(--ink-muted)]">
                        <StatusDot
                          tone={workflowReady ? "running" : "disabled"}
                        />
                        {workflowReady ? "Configured" : "Optional"}
                      </span>
                    </div>
                    <p className="max-w-[65ch] text-[0.8125rem] text-[var(--ink-secondary)]">
                      Add developer workspace folders for dry-run stale artifact
                      scans, and test Caliber&apos;s live Observe → Act → Undo
                      safety loop.
                    </p>
                  </div>
                </div>
              </div>

              {/* 3A. Hygiene Project Folders */}
              <div className="space-y-2.5 pl-0 @xl:pl-11">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <p className="text-[0.8125rem] font-medium text-[var(--ink-primary)]">
                    Project Scan Roots{" "}
                    <span className="font-mono text-xs font-normal tabular-nums text-[var(--ink-muted)]">
                      ({projectRoots.length}/{MAX_PROJECT_SCAN_ROOTS})
                    </span>
                  </p>
                  {config.modules.hygiene ? (
                    <button
                      type="button"
                      disabled={pickingFolder || savingRoots}
                      onClick={() => void handleBrowseFolder()}
                      className="caliber-pressable inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-[var(--border-default)] bg-[var(--surface)] px-2.5 py-1 text-xs font-medium text-[var(--ink-primary)] hover:border-[var(--border-strong)] hover:bg-[var(--surface-hover)] disabled:cursor-not-allowed disabled:opacity-50"
                    >
                      <FolderOpen aria-hidden="true" className="h-3.5 w-3.5" />
                      Browse Folder
                    </button>
                  ) : (
                    <button
                      type="button"
                      disabled={busyModules.has("hygiene")}
                      onClick={() => void onToggleModule("hygiene", true)}
                      className="caliber-pressable cursor-pointer rounded-lg border border-[var(--border-default)] bg-[var(--surface)] px-2.5 py-1 text-xs font-medium text-[var(--ink-primary)] hover:border-[var(--border-strong)] hover:bg-[var(--surface-hover)] disabled:cursor-not-allowed disabled:opacity-50"
                    >
                      Enable Hygiene
                    </button>
                  )}
                </div>

                {!config.modules.hygiene ? (
                  <p className="text-xs text-[var(--ink-muted)]">
                    Hygiene module is disabled (Zero Cost). Enable Hygiene to
                    scan project build caches cleanly.
                  </p>
                ) : (
                  <>
                    <form
                      onSubmit={(event) => void handleAddRootSubmit(event)}
                      className="flex flex-wrap items-center gap-2"
                    >
                      <label htmlFor="calibration-root-input" className="sr-only">
                        Add project folder path
                      </label>
                      <input
                        id="calibration-root-input"
                        type="text"
                        value={rootDraft}
                        disabled={savingRoots}
                        onChange={(event) => {
                          setRootDraft(event.target.value);
                          if (rootError) setRootError(null);
                        }}
                        placeholder="e.g. D:\Dev or C:\Repos"
                        className="min-w-[220px] flex-1 rounded-lg border border-[var(--border-default)] bg-[var(--surface)] px-2.5 py-1.5 font-mono text-xs text-[var(--ink-primary)] outline-none focus:border-[var(--accent)]"
                      />
                      <button
                        type="submit"
                        disabled={savingRoots}
                        className="caliber-pressable inline-flex cursor-pointer items-center gap-1 rounded-lg border border-[var(--border-default)] bg-[var(--surface)] px-2.5 py-1.5 text-xs font-medium text-[var(--ink-primary)] hover:border-[var(--border-strong)] hover:bg-[var(--surface-hover)] disabled:cursor-not-allowed disabled:opacity-50"
                      >
                        <Plus aria-hidden="true" className="h-3.5 w-3.5" />
                        Add
                      </button>
                    </form>

                    {rootError ? (
                      <p
                        role="alert"
                        className="text-xs text-[var(--signal-warn)]"
                      >
                        {rootError}
                      </p>
                    ) : null}

                    {projectRoots.length === 0 ? (
                      <p className="text-xs text-[var(--ink-muted)]">
                        No project folders added yet. Hygiene only inspects
                        folders you explicitly list here (always dry-run preview
                        first, Recycle Bin default).
                      </p>
                    ) : (
                      <ul className="flex flex-wrap gap-1.5">
                        {projectRoots.map((root) => (
                          <li
                            key={root}
                            className="inline-flex items-center gap-1.5 rounded-md bg-[var(--well)] px-2 py-1 font-mono text-xs text-[var(--ink-primary)]"
                          >
                            <span className="max-w-[320px] truncate">{root}</span>
                            <button
                              type="button"
                              disabled={savingRoots}
                              aria-label={`Remove ${root}`}
                              onClick={() => void handleRemoveRoot(root)}
                              className="cursor-pointer rounded p-0.5 text-[var(--ink-muted)] hover:bg-[var(--surface-hover)] hover:text-[var(--ink-primary)] disabled:opacity-50"
                            >
                              <X aria-hidden="true" className="h-3 w-3" />
                            </button>
                          </li>
                        ))}
                      </ul>
                    )}
                  </>
                )}
              </div>

              {/* 3B. Live Observe -> Act -> Undo Tryout */}
              <div className="space-y-2 border-t border-[var(--border-subtle)] pt-3 pl-0 @xl:pl-11">
                <p className="text-[0.8125rem] font-medium text-[var(--ink-primary)]">
                  Live Observe → Act → Undo Tryout
                </p>

                {!config.modules.power ? (
                  <div className="flex flex-wrap items-center justify-between gap-2 rounded-lg bg-[var(--well)]/60 px-3 py-2.5 text-xs text-[var(--ink-secondary)]">
                    <span>
                      Power module is disabled (Zero Cost). Enable Power to test
                      a safe 15-minute Keep Awake toggle and 1-click Undo.
                    </span>
                    <button
                      type="button"
                      disabled={busyModules.has("power")}
                      onClick={() => void onToggleModule("power", true)}
                      className="caliber-pressable cursor-pointer rounded-lg border border-[var(--border-default)] bg-[var(--surface)] px-2.5 py-1 text-xs font-medium text-[var(--ink-primary)] hover:border-[var(--border-strong)] hover:bg-[var(--surface-hover)] disabled:opacity-50"
                    >
                      Enable Power
                    </button>
                  </div>
                ) : sessionActive ? (
                  <div className="flex items-start gap-2 rounded-lg bg-[var(--well)]/60 px-3 py-2.5 text-xs text-[var(--ink-secondary)]">
                    <AlertTriangle
                      aria-hidden="true"
                      className="mt-0.5 h-3.5 w-3.5 shrink-0 text-[var(--signal-warn)]"
                    />
                    <span>
                      A Session Mode is currently active. End or resolve your
                      active session first so Calibration does not overwrite its
                      baseline.
                    </span>
                  </div>
                ) : keepAwakeActiveExternal &&
                  effectiveTryoutPhase === "idle" ? (
                  <div className="flex items-start gap-2 rounded-lg bg-[var(--well)]/60 px-3 py-2.5 text-xs text-[var(--ink-secondary)]">
                    <AlertTriangle
                      aria-hidden="true"
                      className="mt-0.5 h-3.5 w-3.5 shrink-0 text-[var(--signal-warn)]"
                    />
                    <span>
                      Keep Awake is already running. Calibration will not
                      overwrite your active timer.
                    </span>
                  </div>
                ) : effectiveTryoutPhase === "verified" ? (
                  <div className="flex flex-wrap items-center justify-between gap-2 rounded-lg bg-[var(--well)]/60 px-3 py-2.5 text-xs text-[var(--ink-primary)]">
                    <span className="inline-flex items-center gap-1.5">
                      <CheckCircle2
                        aria-hidden="true"
                        className="h-4 w-4 shrink-0 text-[var(--signal-ok)]"
                      />
                      Reverted cleanly. Every reversible action in Caliber
                      writes an Audit Log entry you can undo in one click.
                    </span>
                    <button
                      type="button"
                      onClick={() => onNavigate("audit")}
                      className="caliber-pressable cursor-pointer rounded-lg border border-[var(--border-default)] bg-[var(--surface)] px-2.5 py-1 text-xs font-medium text-[var(--ink-primary)] hover:border-[var(--border-strong)] hover:bg-[var(--surface-hover)]"
                    >
                      View Audit Log
                    </button>
                  </div>
                ) : effectiveTryoutPhase === "active" ? (
                  <div className="flex flex-wrap items-center justify-between gap-2 rounded-lg bg-[var(--well)]/60 px-3 py-2.5 text-xs text-[var(--ink-primary)]">
                    <span className="flex min-w-0 items-center gap-2">
                      <StatusDot tone="running" />
                      <span>
                        Keep Awake active (15m) — recorded in Audit Log. Click{" "}
                        <span className="font-medium">Undo Action</span> to
                        revert atomically.
                      </span>
                    </span>
                    <button
                      type="button"
                      disabled={tryoutBusy || !effectiveTryoutEntry}
                      onClick={() => void handleUndoTryout()}
                      className="caliber-pressable inline-flex cursor-pointer items-center gap-1.5 rounded-lg bg-[var(--accent-solid)] px-3 py-1.5 text-xs font-medium text-[var(--accent-on-solid)] hover:bg-[var(--accent-solid-hover)] disabled:cursor-not-allowed disabled:opacity-50"
                    >
                      <RotateCcw aria-hidden="true" className="h-3.5 w-3.5" />
                      Undo Action
                    </button>
                  </div>
                ) : (
                  <div className="flex flex-wrap items-center justify-between gap-2 rounded-lg bg-[var(--well)]/60 px-3 py-2.5 text-xs text-[var(--ink-secondary)]">
                    <span>
                      Run a harmless 15-minute Keep Awake lock, inspect the
                      recorded Audit Log entry, and revert it in one click.
                    </span>
                    <button
                      type="button"
                      disabled={tryoutBusy}
                      onClick={() => void handleStartTryout()}
                      className="caliber-pressable cursor-pointer rounded-lg border border-[var(--border-default)] bg-[var(--surface)] px-3 py-1.5 text-xs font-medium text-[var(--ink-primary)] hover:border-[var(--border-strong)] hover:bg-[var(--surface-hover)] disabled:cursor-not-allowed disabled:opacity-50"
                    >
                      Try Keep Awake (15m)
                    </button>
                  </div>
                )}
              </div>
            </li>

            {/* 4. Optional Hardware Sensors (HWiNFO64) */}
            <li className="flex flex-wrap items-start justify-between gap-3 px-4 py-4">
              <div className="flex min-w-0 flex-1 items-start gap-3">
                <div className="mt-0.5 flex h-8 w-8 shrink-0 items-center justify-center rounded-lg border border-[var(--border-subtle)] bg-[var(--surface)] text-[var(--ink-secondary)]">
                  <Activity aria-hidden="true" className="h-4 w-4" />
                </div>
                <div className="min-w-0 space-y-1">
                  <div className="flex flex-wrap items-center gap-2">
                    <h2 className="text-[0.875rem] font-semibold text-[var(--ink-primary)]">
                      Optional Hardware Sensors (HWiNFO64)
                    </h2>
                    <span className="inline-flex items-center gap-1.5 text-xs text-[var(--ink-muted)]">
                      <StatusDot
                        tone={
                          !config.modules.monitor
                            ? "disabled"
                            : snapshot.hwinfoShm === "connected"
                              ? "running"
                              : snapshot.hwinfoShm === "access_denied" ||
                                  snapshot.hwinfoShm === "unavailable"
                                ? "degraded"
                                : "disabled"
                        }
                      />
                      {!config.modules.monitor
                        ? "Monitor Disabled · Zero Cost"
                        : snapshot.hwinfoShm === "connected"
                          ? "Connected"
                          : snapshot.hwinfoShm === "access_denied"
                            ? "Restricted"
                            : "Optional"}
                    </span>
                  </div>

                  {!config.modules.monitor ? (
                    <p className="max-w-[65ch] text-[0.8125rem] text-[var(--ink-secondary)]">
                      Monitor module is disabled and holds zero background
                      workers. Enable Monitor to view live CPU, memory, GPU, and
                      sensor readings.
                    </p>
                  ) : snapshot.hwinfoShm === "connected" ? (
                    <p className="max-w-[65ch] text-[0.8125rem] text-[var(--ink-secondary)]">
                      Connected to HWiNFO64 read-only shared memory for detailed
                      CPU temperatures, package power draw, and extended GPU
                      sensors.
                    </p>
                  ) : snapshot.hwinfoShm === "access_denied" ? (
                    <p className="max-w-[65ch] text-[0.8125rem] text-[var(--ink-secondary)]">
                      HWiNFO64 shared memory was detected but cannot be read by
                      this user session. Run HWiNFO64 under the same Windows
                      account with Shared Memory Support enabled, then click
                      Re-check.
                    </p>
                  ) : snapshot.nvmlDetected ? (
                    <div className="space-y-1">
                      <p className="max-w-[65ch] text-[0.8125rem] text-[var(--ink-secondary)]">
                        NVIDIA GPU metrics already work out of the box. Running
                        HWiNFO64 (read-only) optionally adds per-core CPU
                        temperatures, CPU package power, and GPU hotspot.
                      </p>
                      <p className="text-xs text-[var(--ink-muted)]">
                        In HWiNFO64: open Settings → enable Shared Memory
                        Support, then click Re-check.
                      </p>
                    </div>
                  ) : (
                    <div className="space-y-1">
                      <p className="max-w-[65ch] text-[0.8125rem] text-[var(--ink-secondary)]">
                        Basic CPU and memory metrics work out of the box. Enable
                        read-only HWiNFO64 Shared Memory to unlock detailed CPU
                        temperatures and AMD Radeon / Intel GPU metrics without
                        installing any kernel driver.
                      </p>
                      <p className="text-xs text-[var(--ink-muted)]">
                        In HWiNFO64: open Settings → enable Shared Memory
                        Support, then click Re-check.
                      </p>
                    </div>
                  )}
                </div>
              </div>

              {!config.modules.monitor ? (
                <button
                  type="button"
                  disabled={busyModules.has("monitor")}
                  onClick={() => void onToggleModule("monitor", true)}
                  className="caliber-pressable cursor-pointer rounded-lg border border-[var(--border-default)] bg-[var(--surface)] px-3 py-1.5 text-[0.8125rem] font-medium text-[var(--ink-primary)] hover:border-[var(--border-strong)] hover:bg-[var(--surface-hover)] disabled:cursor-not-allowed disabled:opacity-50"
                >
                  Enable Monitor
                </button>
              ) : null}
            </li>

            {/* 5. Optional Game FPS Tracking */}
            <li className="space-y-2.5 px-4 py-4">
              <div className="flex flex-wrap items-start justify-between gap-3">
                <div className="flex min-w-0 flex-1 items-start gap-3">
                  <div className="mt-0.5 flex h-8 w-8 shrink-0 items-center justify-center rounded-lg border border-[var(--border-subtle)] bg-[var(--surface)] text-[var(--ink-secondary)]">
                    <Gamepad2 aria-hidden="true" className="h-4 w-4" />
                  </div>
                  <div className="min-w-0 space-y-1">
                    <div className="flex flex-wrap items-center gap-2">
                      <h2 className="text-[0.875rem] font-semibold text-[var(--ink-primary)]">
                        Optional Game FPS Tracking
                      </h2>
                      <span className="inline-flex items-center gap-1.5 text-xs text-[var(--ink-muted)]">
                        <StatusDot
                          tone={
                            fpsReady
                              ? "running"
                              : snapshot.rtssShm === "access_denied"
                                ? "degraded"
                                : "disabled"
                          }
                        />
                        {snapshot.rtssShm === "connected"
                          ? "Ready · RTSS"
                          : fpsReady
                            ? "Ready · PresentMon"
                            : "Optional"}
                      </span>
                    </div>

                    {snapshot.rtssShm === "connected" ? (
                      <p className="max-w-[65ch] text-[0.8125rem] text-[var(--ink-secondary)]">
                        Connected to RivaTuner Statistics Server (RTSS)
                        read-only shared memory for zero-overhead FPS and frame
                        pacing.
                      </p>
                    ) : fpsReady ? (
                      <p className="max-w-[65ch] text-[0.8125rem] text-[var(--ink-secondary)]">
                        Bundled PresentMon can track game FPS as a standard user
                        with zero kernel drivers. Toggle FPS tracking in Monitor
                        or start Game Session Mode whenever you play.
                      </p>
                    ) : (
                      <div className="space-y-1.5">
                        <p className="max-w-[65ch] text-[0.8125rem] text-[var(--ink-secondary)]">
                          Choose either standard-user path for game FPS: run
                          RivaTuner Statistics Server (RTSS) alongside games
                          (detected automatically), or add your Windows account
                          once to the{" "}
                          <span className="font-medium text-[var(--ink-primary)]">
                            Performance Log Users
                          </span>{" "}
                          group so bundled PresentMon runs without Administrator
                          elevation.
                        </p>
                        {!snapshot.presentmonAvailable ? (
                          <p className="text-xs text-[var(--ink-muted)]">
                            Bundled PresentMon was not found in this build; RTSS
                            read-only tracking remains available.
                          </p>
                        ) : null}
                      </div>
                    )}
                  </div>
                </div>
              </div>

              {!fpsReady && snapshot.presentmonAvailable ? (
                <div className="space-y-1.5 pl-0 @xl:pl-11">
                  <div className="flex flex-wrap items-center gap-2">
                    <code className="rounded-md bg-[var(--well)] px-2.5 py-1.5 font-mono text-xs text-[var(--ink-primary)]">
                      {PERF_LOG_USERS_COMMAND}
                    </code>
                    <button
                      type="button"
                      onClick={() => void handleCopyCommand()}
                      className="caliber-pressable inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-[var(--border-default)] bg-[var(--surface)] px-2.5 py-1.5 text-xs font-medium text-[var(--ink-primary)] hover:border-[var(--border-strong)] hover:bg-[var(--surface-hover)]"
                    >
                      {copiedCommand ? (
                        <>
                          <Check
                            aria-hidden="true"
                            className="h-3.5 w-3.5 text-[var(--signal-ok)]"
                          />
                          Copied
                        </>
                      ) : (
                        <>
                          <Copy aria-hidden="true" className="h-3.5 w-3.5" />
                          Copy Command
                        </>
                      )}
                    </button>
                  </div>
                  <p className="text-xs text-[var(--ink-muted)]">
                    Run once in an elevated terminal, then sign out of Windows
                    and sign back in for the group change to take effect.
                  </p>
                  {copyError ? (
                    <p role="alert" className="text-xs text-[var(--signal-warn)]">
                      {copyError}
                    </p>
                  ) : null}
                </div>
              ) : null}
            </li>
          </ol>
        </>
      ) : null}
    </div>
  );
}
