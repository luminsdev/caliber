import { useEffect, useRef, useState } from "react";
import {
  AlertCircle,
  GripVertical,
  Loader2,
  MousePointer2Off,
  RotateCcw,
  X,
} from "lucide-react";
import {
  commands,
  events,
  type AppError,
  type BatteryTelemetry,
  type FpsSnapshot,
  type MainSection,
  type MiniOverlayState,
  type RamTelemetry,
  type SessionState,
  type ThemeMode,
} from "@/shared/ipc";
import { formatBatteryRuntime, formatPowerWatts } from "@/shared/format";
import { useTauriEvent } from "@/shared/hooks/useTauriEvent";
import { useThemeSync } from "@/shared/hooks/useThemeSync";
import { useWindowVisibility } from "@/shared/hooks/useWindowVisibility";
import { encodeProcessesTopLink } from "@/shared/navigation";
import { cn } from "@/shared/ui/cn";
import { resolveModuleHealthBadge } from "@/shared/ui/moduleState";
import { StatusDot } from "@/shared/ui/StatusDot";
import { ModeReticleMark } from "@/app/components/ModeReticleMark";
import { modeMeta } from "@/app/components/sessionModeMeta";
import { useMiniMonitorFeed } from "./useMiniMonitorFeed";
import { useMiniPowerFeed } from "./useMiniPowerFeed";

const IDLE_SESSION: SessionState = {
  status: "idle",
  mode: null,
  startedAt: null,
  knobs: [],
  notice: null,
};

const INTERACTIVE_OVERLAY: MiniOverlayState = {
  clickThrough: false,
  shortcut: null,
};

const BYTES_PER_GIB = 1024 ** 3;

const METRIC_SLOT_CLASS =
  "mini-slot caliber-no-drag caliber-pressable flex shrink-0 cursor-pointer items-baseline gap-1.5 whitespace-nowrap rounded-md px-1.5 py-1 text-[0.75rem] transition-colors duration-150 hover:bg-[var(--fill)]";
const WINDOW_BUTTON_CLASS =
  "caliber-no-drag caliber-pressable flex h-6 min-h-6 w-6 min-w-6 shrink-0 cursor-pointer items-center justify-center rounded-md text-[var(--ink-muted)] transition-colors duration-150 hover:bg-[var(--fill)] hover:text-[var(--ink-primary)]";
const SLOT_VALUE_CLASS = "text-[0.8125rem] font-semibold tracking-[-0.01em]";
const SLOT_DETAIL_CLASS = "text-[var(--ink-secondary)]";

function formatPercent(value: number | null | undefined): string {
  if (value == null || !Number.isFinite(value)) return "—";
  return `${Math.round(Math.max(0, value))}%`;
}

function formatTemperature(value: number | null | undefined): string | null {
  if (value == null || !Number.isFinite(value)) return null;
  return `${Math.round(value)}°C`;
}

function formatWatts(value: number | null | undefined): string | null {
  if (value == null || !Number.isFinite(value) || value < 0) return null;
  return `${Math.round(value)}W`;
}

function formatMemoryPair(ram: RamTelemetry): { used: string; total: string } | null {
  if (
    ram.usedBytes == null ||
    ram.totalBytes == null ||
    !Number.isFinite(ram.usedBytes) ||
    !Number.isFinite(ram.totalBytes) ||
    ram.totalBytes <= 0
  ) {
    return null;
  }
  return {
    used: (ram.usedBytes / BYTES_PER_GIB).toFixed(1),
    total: (ram.totalBytes / BYTES_PER_GIB).toFixed(1),
  };
}

function resolveFpsDisplay(
  monitorEnabled: boolean,
  fps: FpsSnapshot | null,
): { value: string; muted: boolean } {
  if (!monitorEnabled || !fps) {
    return { value: "—", muted: true };
  }
  if (!fps.enabled || fps.status.state === "disabled") {
    return { value: "Off", muted: true };
  }
  if (
    fps.status.state === "running" &&
    fps.sample?.fps != null &&
    Number.isFinite(fps.sample.fps)
  ) {
    return { value: String(Math.round(fps.sample.fps)), muted: false };
  }
  if (
    fps.status.state === "waiting_for_game" ||
    fps.status.state === "idle_paused" ||
    fps.status.state === "running"
  ) {
    return { value: "Idle", muted: true };
  }
  return { value: "—", muted: true };
}

function resolveMiniBatteryDisplay(battery: BatteryTelemetry): {
  value: string;
  toneClass: string;
  tooltip: string;
} {
  const compactWatts = formatPowerWatts(battery.powerMw, { compact: true });
  const value =
    compactWatts ??
    (battery.chargePercent !== null ? `${battery.chargePercent}%` : "—");

  const toneClass =
    battery.chargeState === "critical" ||
    (battery.chargePercent !== null && battery.chargePercent <= 10)
      ? "text-[var(--signal-danger)]"
      : battery.chargePercent !== null && battery.chargePercent <= 20
        ? "text-[var(--signal-warn)]"
        : "text-[var(--ink-primary)]";

  const tooltipParts: string[] = [];
  if (battery.chargePercent !== null) {
    tooltipParts.push(`${battery.chargePercent}%`);
  }
  const spacedWatts = formatPowerWatts(battery.powerMw);
  if (spacedWatts !== null) {
    tooltipParts.push(spacedWatts);
  }
  const runtime = formatBatteryRuntime(battery.estimatedRuntimeSeconds);
  if (runtime !== null) {
    tooltipParts.push(`${runtime} remaining`);
  }

  return {
    value,
    toneClass,
    tooltip:
      tooltipParts.length > 0
        ? `Battery: ${tooltipParts.join(" · ")}`
        : "Battery",
  };
}

export function MiniShell() {
  const [theme, setTheme] = useState<ThemeMode | null>(null);
  const [session, setSession] = useState<SessionState>(IDLE_SESSION);
  const [busySession, setBusySession] = useState(false);
  const [overlay, setOverlay] =
    useState<MiniOverlayState>(INTERACTIVE_OVERLAY);
  const [actionError, setActionError] = useState<string | null>(null);
  const liveThemeArrivedRef = useRef(false);
  const liveSessionArrivedRef = useRef(false);
  const liveOverlayArrivedRef = useRef(false);
  const busySessionRef = useRef(false);
  const errorTimerRef = useRef<number | null>(null);
  const mountedRef = useRef(true);
  const windowVisible = useWindowVisibility();

  const reportError = (error: AppError) => {
    if (!mountedRef.current) return;
    setActionError(`${error.message} (${error.code})`);
    if (errorTimerRef.current !== null) {
      window.clearTimeout(errorTimerRef.current);
    }
    errorTimerRef.current = window.setTimeout(() => {
      errorTimerRef.current = null;
      if (mountedRef.current) {
        setActionError(null);
      }
    }, 5000);
  };

  const reportUnexpectedError = (fallbackMessage: string, err: unknown) => {
    const message =
      err instanceof Error && err.message.trim().length > 0
        ? err.message
        : fallbackMessage;
    reportError({
      code: "internal",
      category: "internal",
      message,
      detail: null,
      recoverable: true,
    });
  };

  const dismissError = () => {
    if (errorTimerRef.current !== null) {
      window.clearTimeout(errorTimerRef.current);
      errorTimerRef.current = null;
    }
    setActionError(null);
  };

  const {
    enabled: monitorEnabled,
    health: monitorHealth,
    tick,
    fps,
    applyBootstrap: applyMonitorBootstrap,
    applyHealthEvent: applyMonitorHealth,
    applyConfigEnabled: applyMonitorConfigEnabled,
  } = useMiniMonitorFeed();

  const {
    enabled: powerEnabled,
    battery,
    applyBootstrap: applyPowerBootstrap,
    applyHealthEvent: applyPowerHealth,
    applyConfigEnabled: applyPowerConfigEnabled,
    stopPolling: stopPowerPolling,
  } = useMiniPowerFeed(windowVisible);

  useThemeSync(theme);

  useTauriEvent(events.moduleHealthEvent, (payload) => {
    if (payload.module === "power") {
      applyPowerHealth(payload.health);
      return;
    }
    if (payload.module === "monitor") {
      applyMonitorHealth(payload.health);
    }
  });

  useTauriEvent(events.configUpdatedEvent, (payload) => {
    liveThemeArrivedRef.current = true;
    setTheme(payload.config.theme);
    applyPowerConfigEnabled(payload.config.modules.power);
    applyMonitorConfigEnabled(payload.config.modules.monitor);
  });

  useTauriEvent(events.sessionStateEvent, (payload) => {
    liveSessionArrivedRef.current = true;
    setSession(payload.session);
  });

  useTauriEvent(events.miniOverlayStateEvent, (payload) => {
    liveOverlayArrivedRef.current = true;
    setOverlay(payload.state);
  });

  useEffect(() => {
    mountedRef.current = true;
    document.title = "Caliber Mini";
    document.documentElement.classList.add("window-transparent");
    document.body.classList.add("window-transparent");

    let active = true;
    const hydrate = async () => {
      const boot = await commands.getAppBootstrap();
      if (!active) return;
      if (boot.status === "error") {
        reportError(boot.error);
        return;
      }

      if (!liveThemeArrivedRef.current) {
        setTheme(boot.data.config.theme);
      }
      if (!liveSessionArrivedRef.current) {
        setSession(boot.data.session);
      }

      applyPowerBootstrap(boot.data);
      applyMonitorBootstrap(boot.data);
    };
    const hydrateOverlay = async () => {
      const res = await commands.getMiniOverlayState();
      if (active && res.status === "ok" && !liveOverlayArrivedRef.current) {
        setOverlay(res.data);
      }
    };
    void hydrate();
    void hydrateOverlay();

    return () => {
      active = false;
      mountedRef.current = false;
      if (errorTimerRef.current !== null) {
        window.clearTimeout(errorTimerRef.current);
        errorTimerRef.current = null;
      }
    };
  }, [applyMonitorBootstrap, applyPowerBootstrap]);

  const handleHide = () => {
    stopPowerPolling();
    void Promise.resolve(commands.hideWindow("mini"))
      .then((res) => {
        if (res?.status === "error") {
          reportError(res.error);
        }
      })
      .catch((err: unknown) => {
        reportUnexpectedError("Failed to hide Mini Mode", err);
      });
  };

  const handleClickThrough = () => {
    void Promise.resolve(commands.setMiniClickThrough(true))
      .then((res) => {
        if (res?.status === "error") {
          reportError(res.error);
        }
      })
      .catch((err: unknown) => {
        reportUnexpectedError("Failed to let clicks pass through", err);
      });
  };

  const navigateMain = (section: MainSection, query: string | null) => {
    void Promise.resolve(commands.navigateMainView(section, query))
      .then((res) => {
        if (res?.status === "error") {
          reportError(res.error);
        }
      })
      .catch((err: unknown) => {
        reportUnexpectedError("Failed to open Caliber window", err);
      });
  };

  const handleEndSession = async () => {
    if (busySessionRef.current) return;
    busySessionRef.current = true;
    setBusySession(true);
    try {
      const res = await commands.endSessionMode();
      if (!mountedRef.current) return;
      if (res.status === "ok") {
        liveSessionArrivedRef.current = true;
        setSession(res.data.session);
      } else {
        reportError(res.error);
      }
    } catch (err: unknown) {
      reportUnexpectedError("Failed to end session mode", err);
    } finally {
      busySessionRef.current = false;
      if (mountedRef.current) {
        setBusySession(false);
      }
    }
  };

  const healthDisplay = resolveModuleHealthBadge({
    id: "monitor",
    name: "Monitor",
    enabled: monitorEnabled,
    health: monitorHealth,
  });
  const activeModeMeta =
    session.status === "active" ? modeMeta(session.mode) : null;
  const activeSessionModeAttr =
    session.status === "active" && session.mode
      ? session.mode
      : session.status === "recovered"
        ? "recovered"
        : undefined;
  const showSessionAction =
    session.status === "active" || session.status === "recovered";
  const sessionActionLabel =
    session.status === "recovered"
      ? "Restore pre-session baseline"
      : `End ${activeModeMeta?.label ?? "Session"} Mode`;

  const cpuUsage = monitorEnabled && tick ? formatPercent(tick.cpu.usagePercent) : "—";
  const cpuTemp = monitorEnabled && tick ? formatTemperature(tick.cpu.temperatureC) : null;
  const cpuPower = monitorEnabled && tick ? formatWatts(tick.cpu.powerWatts) : null;
  // Windows powers down an idle laptop GPU. Awake but idle, it can report no load.
  const gpu = monitorEnabled ? (tick?.gpu ?? null) : null;
  const gpuLoadKnown =
    gpu?.usagePercent != null && Number.isFinite(gpu.usagePercent);
  const gpuUsage = gpu?.asleep ? "Asleep" : formatPercent(gpu?.usagePercent);
  const gpuTemp = formatTemperature(gpu?.temperatureC);
  const gpuPower = formatWatts(gpu?.powerWatts);
  const ramUsage = monitorEnabled && tick ? formatPercent(tick.ram.usagePercent) : "—";
  const ramAmount = monitorEnabled && tick ? formatMemoryPair(tick.ram) : null;
  const fpsDisplay = resolveFpsDisplay(monitorEnabled, fps);
  const showBatterySlot =
    powerEnabled &&
    battery !== null &&
    battery.availability !== "not_present" &&
    battery.powerSource === "battery";
  const batteryDisplay = showBatterySlot
    ? resolveMiniBatteryDisplay(battery)
    : null;

  return (
    <div className="h-full w-full p-1">
      <main
        data-tauri-drag-region
        data-session-mode={activeSessionModeAttr}
        data-click-through={overlay.clickThrough || undefined}
        className="mini-drag-region caliber-mini-pill caliber-squircle group flex h-full w-full items-center justify-between gap-2 rounded-2xl border border-[var(--border-default)] bg-[color-mix(in_oklab,var(--surface)_94%,transparent)] px-3 text-[var(--ink-primary)] data-[click-through]:bg-[color-mix(in_oklab,var(--surface)_88%,transparent)]"
      >
        <div
          data-mini-extras={
            batteryDisplay && showSessionAction
              ? "both"
              : batteryDisplay
                ? "battery"
                : showSessionAction
                  ? "session"
                  : undefined
          }
          className="flex min-w-0 flex-1 items-center gap-2"
        >
          <div className="flex shrink-0 items-center gap-1.5">
            <div
              data-tauri-drag-region
              className="flex shrink-0 cursor-grab items-center gap-1.5 active:cursor-grabbing"
              title={`Drag to move · Monitor: ${healthDisplay.label}`}
            >
              {overlay.clickThrough ? null : (
                <GripVertical
                  aria-hidden="true"
                  className="h-3.5 w-3.5 shrink-0 text-[var(--ink-muted)]/60"
                />
              )}
              <span className="sr-only">
                Monitor status: {healthDisplay.label}
              </span>
              {session.status === "active" && activeModeMeta ? (
                <>
                  <ModeReticleMark
                    mode={activeModeMeta.id}
                    className={activeModeMeta.activeToneClass}
                  />
                  <span className="mini-mode-label text-[0.75rem] font-semibold tracking-[-0.01em] text-[var(--ink-primary)]">
                    {activeModeMeta.shortLabel}
                  </span>
                </>
              ) : session.status === "recovered" ? (
                <>
                  <StatusDot tone="degraded" />
                  <span className="mini-mode-label text-[0.75rem] font-semibold tracking-[-0.01em] text-[var(--ink-primary)]">
                    Recovered
                  </span>
                </>
              ) : (
                <>
                  <StatusDot tone={healthDisplay.tone} />
                  <span className="mini-optional-label text-[0.75rem] font-semibold tracking-[-0.01em] text-[var(--ink-primary)]">
                    Mini
                  </span>
                </>
              )}
            </div>

            {showSessionAction && !overlay.clickThrough ? (
              <button
                type="button"
                aria-label={sessionActionLabel}
                title={sessionActionLabel}
                disabled={busySession}
                onClick={() => void handleEndSession()}
                className="caliber-no-drag caliber-pressable flex h-6 min-h-6 w-6 min-w-6 shrink-0 cursor-pointer items-center justify-center rounded-md text-[var(--ink-muted)] transition-colors duration-150 hover:bg-[var(--surface-hover)] hover:text-[var(--ink-primary)] disabled:cursor-wait disabled:opacity-60"
              >
                {busySession ? (
                  <Loader2
                    aria-hidden="true"
                    className="h-3.5 w-3.5 animate-spin"
                  />
                ) : (
                  <RotateCcw aria-hidden="true" className="h-3.5 w-3.5" />
                )}
              </button>
            ) : null}
          </div>

          <span
            aria-hidden="true"
            className="h-4 w-px shrink-0 bg-[var(--border-subtle)]"
          />

          {actionError ? (
            <div
              role="alert"
              data-testid="mini-error-banner"
              className="caliber-no-drag flex min-w-0 flex-1 items-center justify-between gap-2 rounded-md bg-[var(--signal-danger-soft)] forced-colors:border px-2 py-1 text-[0.75rem] text-[var(--signal-danger)]"
            >
              <span className="flex min-w-0 items-center gap-1.5">
                <AlertCircle
                  aria-hidden="true"
                  className="h-3.5 w-3.5 shrink-0"
                />
                <span className="truncate" title={actionError}>
                  {actionError}
                </span>
              </span>
              <button
                type="button"
                aria-label="Dismiss Mini Mode error"
                onClick={dismissError}
                className="flex h-5 w-5 shrink-0 cursor-pointer items-center justify-center rounded hover:bg-[var(--surface)]/40"
              >
                <X aria-hidden="true" className="h-3 w-3" />
              </button>
            </div>
          ) : (
            <div
              data-testid="mini-metrics"
              aria-live="off"
              className="flex min-w-0 flex-1 items-center justify-between overflow-hidden tabular-nums"
            >
              <button
                type="button"
                data-testid="mini-slot-cpu"
                title="Click to inspect top CPU processes"
                onClick={() =>
                  navigateMain("processes", encodeProcessesTopLink("cpu"))
                }
                className={METRIC_SLOT_CLASS}
              >
                <span className="font-medium text-[var(--label-cpu)]">
                  CPU
                </span>
                <span className={SLOT_VALUE_CLASS}>{cpuUsage}</span>
                {cpuTemp ? (
                  <span className={cn("mini-temp-readout", SLOT_DETAIL_CLASS)}>
                    {cpuTemp}
                  </span>
                ) : null}
                {cpuPower ? (
                  <span className={cn("mini-power-readout", SLOT_DETAIL_CLASS)}>
                    {cpuPower}
                  </span>
                ) : null}
              </button>

              <button
                type="button"
                data-testid="mini-slot-gpu"
                title={
                  gpu?.asleep
                    ? "Windows powered the GPU down because no app uses it. Click to open Monitor"
                    : gpu && !gpuLoadKnown
                      ? "The driver is not reporting the GPU load. Click to open Monitor"
                      : "Click to open Monitor"
                }
                onClick={() => navigateMain("monitor", null)}
                className={METRIC_SLOT_CLASS}
              >
                <span className="font-medium text-[var(--label-gpu)]">
                  GPU
                </span>
                <span
                  className={cn(
                    SLOT_VALUE_CLASS,
                    (!gpuLoadKnown || gpu.asleep) &&
                      "text-[var(--ink-muted)]",
                  )}
                >
                  {gpuUsage}
                </span>
                {gpuTemp ? (
                  <span className={cn("mini-temp-readout", SLOT_DETAIL_CLASS)}>
                    {gpuTemp}
                  </span>
                ) : null}
                {gpuPower ? (
                  <span className={cn("mini-power-readout", SLOT_DETAIL_CLASS)}>
                    {gpuPower}
                  </span>
                ) : null}
              </button>

              <button
                type="button"
                data-testid="mini-slot-ram"
                title="Click to inspect top Memory processes"
                onClick={() =>
                  navigateMain("processes", encodeProcessesTopLink("memory"))
                }
                className={METRIC_SLOT_CLASS}
              >
                <span className="font-medium text-[var(--label-memory)]">
                  RAM
                </span>
                <span className={SLOT_VALUE_CLASS}>{ramUsage}</span>
                {ramAmount ? (
                  <span className={cn("mini-ram-amount", SLOT_DETAIL_CLASS)}>
                    {ramAmount.used}
                    <span className="mini-ram-total">/{ramAmount.total}</span> GB
                  </span>
                ) : null}
              </button>

              <button
                type="button"
                data-testid="mini-slot-fps"
                title="Click to open Monitor"
                onClick={() => navigateMain("monitor", null)}
                className={METRIC_SLOT_CLASS}
              >
                <span className="font-medium text-[var(--label-fps)]">
                  FPS
                </span>
                <span
                  className={cn(
                    SLOT_VALUE_CLASS,
                    fpsDisplay.muted && "text-[var(--ink-muted)]",
                  )}
                >
                  {fpsDisplay.value}
                </span>
              </button>

              {batteryDisplay ? (
                <button
                  type="button"
                  data-testid="mini-slot-battery"
                  title={`${batteryDisplay.tooltip} · Click to open Power`}
                  onClick={() => navigateMain("power", null)}
                  className={`${METRIC_SLOT_CLASS} mini-battery-slot`}
                >
                  <span className="font-medium text-[var(--ink-muted)]">
                    BAT
                  </span>
                  <span
                    className={cn(
                      SLOT_VALUE_CLASS,
                      batteryDisplay.toneClass,
                    )}
                  >
                    {batteryDisplay.value}
                  </span>
                </button>
              ) : null}
            </div>
          )}
        </div>

        {overlay.clickThrough ? (
          // Nothing on the pill can be clicked now, so it says how to get it back.
          <span
            data-testid="mini-click-through-hint"
            title="Clicks pass through Mini Mode"
            className="flex shrink-0 items-center gap-1 text-[0.75rem] whitespace-nowrap text-[var(--ink-secondary)]"
          >
            <MousePointer2Off aria-hidden="true" className="h-3 w-3" />
            <span className="sr-only">
              Clicks pass through Mini Mode. To stop, use
            </span>
            {overlay.shortcut ?? "Tray menu"}
          </span>
        ) : (
          <div className="flex shrink-0 items-center">
            <button
              type="button"
              aria-label="Let clicks pass through Mini Mode"
              title={
                overlay.shortcut
                  ? `Let clicks pass through. ${overlay.shortcut} turns this on and off.`
                  : "Let clicks pass through. Other apps use the shortcuts, so turn this off from the tray menu."
              }
              onClick={handleClickThrough}
              className={WINDOW_BUTTON_CLASS}
            >
              <MousePointer2Off aria-hidden="true" className="h-3.5 w-3.5" />
            </button>
            <button
              type="button"
              aria-label="Hide Mini Mode"
              onClick={handleHide}
              className={WINDOW_BUTTON_CLASS}
            >
              <X aria-hidden="true" className="h-3.5 w-3.5" />
            </button>
          </div>
        )}
      </main>
    </div>
  );
}
