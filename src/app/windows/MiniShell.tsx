import { useCallback, useEffect, useRef, useState } from "react";
import { X } from "lucide-react";
import {
  commands,
  events,
  type BatteryTelemetry,
  type FpsSnapshot,
  type ModuleHealth,
  type MonitorTelemetryTick,
  type ThemeMode,
} from "@/shared/ipc";
import { formatBatteryRuntime, formatPowerWatts } from "@/shared/format";
import { useTauriEvent } from "@/shared/hooks/useTauriEvent";
import { useThemeSync } from "@/shared/hooks/useThemeSync";
import { useWindowVisibility } from "@/shared/hooks/useWindowVisibility";
import { cn } from "@/shared/ui/cn";
import { StatusDot, type HealthTone } from "@/shared/ui/StatusDot";

function isLiveTickPreferred(
  snapshotTick: MonitorTelemetryTick,
  liveTick: MonitorTelemetryTick,
): boolean {
  if (
    liveTick.timestampMs != null &&
    snapshotTick.timestampMs != null &&
    Number.isFinite(liveTick.timestampMs) &&
    Number.isFinite(snapshotTick.timestampMs)
  ) {
    return liveTick.timestampMs >= snapshotTick.timestampMs;
  }
  return true;
}

function formatPercent(value: number | null | undefined): string {
  if (value == null || !Number.isFinite(value)) return "—";
  return `${Math.round(Math.max(0, value))}%`;
}

function formatTemperature(value: number | null | undefined): string | null {
  if (value == null || !Number.isFinite(value)) return null;
  return `${Math.round(value)}°C`;
}

function resolveMiniHealth(
  enabled: boolean,
  health: ModuleHealth,
): { tone: HealthTone; label: string } {
  if (health.state === "error") {
    return { tone: "error", label: "Error" };
  }
  if (!enabled || health.state === "disabled") {
    return { tone: "disabled", label: "Disabled" };
  }
  if (health.state === "running") {
    return { tone: "running", label: "Running" };
  }
  return { tone: "degraded", label: "Degraded" };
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
  const [monitorEnabled, setMonitorEnabled] = useState(false);
  const [monitorHealth, setMonitorHealth] = useState<ModuleHealth>({
    state: "disabled",
  });
  const [tick, setTick] = useState<MonitorTelemetryTick | null>(null);
  const [fps, setFps] = useState<FpsSnapshot | null>(null);
  const [powerEnabled, setPowerEnabled] = useState(false);
  const [battery, setBattery] = useState<BatteryTelemetry | null>(null);

  const mountedRef = useRef(true);
  const monitorEnabledRef = useRef(false);
  const powerEnabledRef = useRef(false);
  const sessionSeqRef = useRef(0);
  const hydrationSeqRef = useRef(0);
  const liveTickSeqRef = useRef(0);
  const liveFpsSeqRef = useRef(0);
  const latestLiveTickRef = useRef<MonitorTelemetryTick | null>(null);
  const latestLiveFpsRef = useRef<FpsSnapshot | null>(null);
  const liveThemeArrivedRef = useRef(false);
  const liveLifecycleArrivedRef = useRef(false);
  const liveHealthArrivedRef = useRef(false);
  const powerLifecycleArrivedRef = useRef(false);
  const powerSessionSeqRef = useRef(0);
  const powerTelemetrySeqRef = useRef(0);
  const powerPollInFlightRef = useRef(false);
  const powerPollTokenRef = useRef(0);
  const desktopNoBatteryRef = useRef(false);
  const powerPollTimerRef = useRef<number | null>(null);

  useThemeSync(theme);

  const stopPowerPolling = useCallback(() => {
    if (powerPollTimerRef.current !== null) {
      window.clearInterval(powerPollTimerRef.current);
      powerPollTimerRef.current = null;
    }
  }, []);

  const clearPowerTelemetry = useCallback(() => {
    stopPowerPolling();
    powerSessionSeqRef.current += 1;
    powerTelemetrySeqRef.current += 1;
    powerPollTokenRef.current += 1;
    powerPollInFlightRef.current = false;
    desktopNoBatteryRef.current = false;
    setBattery(null);
  }, [stopPowerPolling]);

  const windowVisible = useWindowVisibility();
  const windowVisibleRef = useRef(windowVisible);

  useEffect(() => {
    windowVisibleRef.current = windowVisible;
  }, [windowVisible]);

  const pollPowerTelemetry = useCallback(async () => {
    if (
      !mountedRef.current ||
      !powerEnabledRef.current ||
      document.visibilityState !== "visible" ||
      !windowVisibleRef.current ||
      powerPollInFlightRef.current ||
      desktopNoBatteryRef.current
    ) {
      return;
    }

    const session = powerSessionSeqRef.current;
    const seq = ++powerTelemetrySeqRef.current;
    const token = ++powerPollTokenRef.current;
    powerPollInFlightRef.current = true;

    try {
      const result = await commands.getPowerTelemetry();
      if (
        !mountedRef.current ||
        !powerEnabledRef.current ||
        session !== powerSessionSeqRef.current ||
        seq !== powerTelemetrySeqRef.current
      ) {
        return;
      }

      if (result.status === "error") {
        if (result.error.code === "module_disabled") {
          powerEnabledRef.current = false;
          setPowerEnabled(false);
          clearPowerTelemetry();
        }
        return;
      }

      const nextBattery = result.data.battery;
      setBattery(nextBattery);
      if (nextBattery.availability === "not_present") {
        desktopNoBatteryRef.current = true;
        stopPowerPolling();
      }
    } finally {
      if (powerPollTokenRef.current === token) {
        powerPollInFlightRef.current = false;
      }
    }
  }, [clearPowerTelemetry, stopPowerPolling]);

  const startPowerPolling = useCallback(() => {
    stopPowerPolling();
    if (
      !powerEnabledRef.current ||
      desktopNoBatteryRef.current ||
      document.visibilityState !== "visible" ||
      !windowVisibleRef.current
    ) {
      return;
    }
    powerPollTimerRef.current = window.setInterval(() => {
      void pollPowerTelemetry();
    }, 3000);
  }, [pollPowerTelemetry, stopPowerPolling]);

  const clearTelemetry = useCallback(() => {
    sessionSeqRef.current += 1;
    hydrationSeqRef.current += 1;
    latestLiveTickRef.current = null;
    latestLiveFpsRef.current = null;
    setTick(null);
    setFps(null);
  }, []);

  const hydrateSnapshot = useCallback(async () => {
    const session = sessionSeqRef.current;
    const hydrationSeq = ++hydrationSeqRef.current;
    const tickSeqBefore = liveTickSeqRef.current;
    const fpsSeqBefore = liveFpsSeqRef.current;

    const result = await commands.getMonitorSnapshot();
    if (
      !mountedRef.current ||
      !monitorEnabledRef.current ||
      session !== sessionSeqRef.current ||
      hydrationSeq !== hydrationSeqRef.current
    ) {
      return;
    }

    if (result.status === "error") {
      if (result.error.code === "module_disabled") {
        monitorEnabledRef.current = false;
        setMonitorEnabled(false);
        setMonitorHealth({ state: "disabled" });
        clearTelemetry();
      }
      return;
    }

    const midFlightTick =
      liveTickSeqRef.current > tickSeqBefore ? latestLiveTickRef.current : null;
    const preferLiveTick =
      midFlightTick !== null &&
      isLiveTickPreferred(result.data.tick, midFlightTick);
    setTick(preferLiveTick ? midFlightTick : result.data.tick);

    const midFlightFps =
      liveFpsSeqRef.current > fpsSeqBefore ? latestLiveFpsRef.current : null;
    setFps(midFlightFps ?? result.data.fps);
  }, [clearTelemetry]);

  useTauriEvent(events.monitorTelemetryEvent, (payload) => {
    if (!monitorEnabledRef.current) return;
    liveTickSeqRef.current += 1;
    latestLiveTickRef.current = payload.tick;
    setTick(payload.tick);
  });

  useTauriEvent(events.monitorFpsEvent, (payload) => {
    if (!monitorEnabledRef.current) return;
    liveFpsSeqRef.current += 1;
    latestLiveFpsRef.current = payload.fps;
    setFps(payload.fps);
  });

  useTauriEvent(events.powerStateEvent, (payload) => {
    if (!powerEnabledRef.current) return;
    powerTelemetrySeqRef.current += 1;
    const nextBattery = payload.snapshot.battery;
    setBattery(nextBattery);
    if (nextBattery.availability === "not_present") {
      desktopNoBatteryRef.current = true;
      stopPowerPolling();
    } else if (desktopNoBatteryRef.current) {
      desktopNoBatteryRef.current = false;
      startPowerPolling();
    }
  });

  useTauriEvent(events.moduleHealthEvent, (payload) => {
    if (payload.module === "power") {
      powerLifecycleArrivedRef.current = true;
      if (payload.health.state === "disabled") {
        powerEnabledRef.current = false;
        setPowerEnabled(false);
        clearPowerTelemetry();
      } else {
        powerEnabledRef.current = true;
        desktopNoBatteryRef.current = false;
        setPowerEnabled(true);
      }
      return;
    }

    if (payload.module !== "monitor") return;
    liveLifecycleArrivedRef.current = true;
    liveHealthArrivedRef.current = true;
    setMonitorHealth(payload.health);

    if (payload.health.state === "disabled") {
      monitorEnabledRef.current = false;
      setMonitorEnabled(false);
      clearTelemetry();
      return;
    }

    const wasDisabled = !monitorEnabledRef.current;
    monitorEnabledRef.current = true;
    setMonitorEnabled(true);
    if (wasDisabled) {
      void hydrateSnapshot();
    }
  });

  useTauriEvent(events.configUpdatedEvent, (payload) => {
    liveThemeArrivedRef.current = true;
    liveLifecycleArrivedRef.current = true;
    powerLifecycleArrivedRef.current = true;
    setTheme(payload.config.theme);

    if (!payload.config.modules.power) {
      powerEnabledRef.current = false;
      setPowerEnabled(false);
      clearPowerTelemetry();
    } else if (!powerEnabledRef.current) {
      powerEnabledRef.current = true;
      desktopNoBatteryRef.current = false;
      setPowerEnabled(true);
    }

    if (!payload.config.modules.monitor) {
      liveHealthArrivedRef.current = true;
      monitorEnabledRef.current = false;
      setMonitorEnabled(false);
      setMonitorHealth({ state: "disabled" });
      clearTelemetry();
      return;
    }

    const wasDisabled = !monitorEnabledRef.current;
    monitorEnabledRef.current = true;
    setMonitorEnabled(true);
    setMonitorHealth((prev) =>
      prev.state === "disabled" ? { state: "running" } : prev,
    );
    if (wasDisabled) {
      void hydrateSnapshot();
    }
  });

  useEffect(() => {
    if (!powerEnabled || !windowVisible) {
      stopPowerPolling();
      return;
    }

    desktopNoBatteryRef.current = false;
    void pollPowerTelemetry();
    startPowerPolling();

    return () => {
      stopPowerPolling();
    };
  }, [
    powerEnabled,
    windowVisible,
    pollPowerTelemetry,
    startPowerPolling,
    stopPowerPolling,
  ]);

  useEffect(() => {
    mountedRef.current = true;
    document.title = "Caliber Mini";
    document.documentElement.classList.add("window-transparent");
    document.body.classList.add("window-transparent");

    let active = true;
    const hydrate = async () => {
      const boot = await commands.getAppBootstrap();
      if (!active || !mountedRef.current || boot.status !== "ok") {
        return;
      }

      if (!liveThemeArrivedRef.current) {
        setTheme(boot.data.config.theme);
      }

      if (!powerLifecycleArrivedRef.current) {
        const powerMod = boot.data.modules.find((m) => m.id === "power");
        const nextPowerEnabled = powerMod
          ? powerMod.enabled && powerMod.health.state !== "disabled"
          : boot.data.config.modules.power;
        powerEnabledRef.current = nextPowerEnabled;
        setPowerEnabled(nextPowerEnabled);
        if (!nextPowerEnabled) {
          clearPowerTelemetry();
        }
      }

      const monitorMod = boot.data.modules.find((m) => m.id === "monitor");
      if (liveLifecycleArrivedRef.current) {
        if (
          !liveHealthArrivedRef.current &&
          monitorMod &&
          monitorMod.health.state !== "disabled"
        ) {
          setMonitorHealth(monitorMod.health);
        }
        return;
      }

      const enabled = monitorMod
        ? monitorMod.enabled && monitorMod.health.state !== "disabled"
        : boot.data.config.modules.monitor;
      const health: ModuleHealth =
        monitorMod?.health ??
        (enabled ? { state: "running" } : { state: "disabled" });

      monitorEnabledRef.current = enabled;
      setMonitorEnabled(enabled);
      setMonitorHealth(health);

      if (enabled) {
        void hydrateSnapshot();
      } else {
        clearTelemetry();
      }
    };
    void hydrate();

    return () => {
      active = false;
      mountedRef.current = false;
      sessionSeqRef.current += 1;
      hydrationSeqRef.current += 1;
      powerSessionSeqRef.current += 1;
      stopPowerPolling();
    };
  }, [clearPowerTelemetry, clearTelemetry, hydrateSnapshot, stopPowerPolling]);

  const handleHide = () => {
    stopPowerPolling();
    void commands.hideWindow("mini");
  };

  const healthDisplay = resolveMiniHealth(monitorEnabled, monitorHealth);
  const cpuUsage = monitorEnabled && tick ? formatPercent(tick.cpu.usagePercent) : "—";
  const cpuTemp = monitorEnabled && tick ? formatTemperature(tick.cpu.temperatureC) : null;
  const gpuAvailable =
    monitorEnabled &&
    tick?.gpu != null &&
    tick.gpu.usagePercent != null &&
    Number.isFinite(tick.gpu.usagePercent);
  const gpuUsage = gpuAvailable ? formatPercent(tick.gpu?.usagePercent) : "—";
  const gpuTemp = gpuAvailable ? formatTemperature(tick.gpu?.temperatureC) : null;
  const ramUsage = monitorEnabled && tick ? formatPercent(tick.ram.usagePercent) : "—";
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
        className="mini-drag-region caliber-squircle group flex h-full w-full items-center justify-between gap-2.5 rounded-2xl border border-[var(--border-default)] bg-[color-mix(in_oklab,var(--surface)_92%,transparent)] px-3.5 text-[var(--ink-primary)] shadow-[inset_0_1px_0_var(--specular-top)]"
      >
        <div className="flex min-w-0 flex-1 items-center gap-2.5">
          <div
            className="flex shrink-0 items-center gap-2"
            title={`Monitor: ${healthDisplay.label}`}
          >
            <StatusDot tone={healthDisplay.tone} />
            <span className="sr-only">
              Monitor status: {healthDisplay.label}
            </span>
            <span className="text-xs font-semibold tracking-[-0.01em] text-[var(--ink-primary)]">
              Mini
            </span>
          </div>

          <span
            aria-hidden="true"
            className="h-4 w-px shrink-0 bg-[var(--border-subtle)]"
          />

          <div
            data-testid="mini-metrics"
            aria-live="off"
            className="flex min-w-0 flex-1 items-center justify-between gap-2.5 overflow-hidden tabular-nums"
          >
            <div
              data-testid="mini-slot-cpu"
              className="flex min-w-0 items-baseline gap-1 whitespace-nowrap"
            >
              <span className="text-[0.6875rem] font-medium text-[var(--ink-muted)]">
                CPU
              </span>
              <span className="font-mono text-xs font-medium text-[var(--ink-primary)]">
                {cpuUsage}
              </span>
              {cpuTemp ? (
                <span className="truncate font-mono text-[0.6875rem] text-[var(--ink-muted)]">
                  {cpuTemp}
                </span>
              ) : null}
            </div>

            <div
              data-testid="mini-slot-gpu"
              className="flex min-w-0 items-baseline gap-1 whitespace-nowrap"
            >
              <span className="text-[0.6875rem] font-medium text-[var(--ink-muted)]">
                GPU
              </span>
              <span
                className={cn(
                  "font-mono text-xs font-medium",
                  gpuAvailable
                    ? "text-[var(--ink-primary)]"
                    : "text-[var(--ink-muted)]",
                )}
              >
                {gpuUsage}
              </span>
              {gpuTemp ? (
                <span className="truncate font-mono text-[0.6875rem] text-[var(--ink-muted)]">
                  {gpuTemp}
                </span>
              ) : null}
            </div>

            <div
              data-testid="mini-slot-ram"
              className="flex min-w-0 items-baseline gap-1 whitespace-nowrap"
            >
              <span className="text-[0.6875rem] font-medium text-[var(--ink-muted)]">
                RAM
              </span>
              <span className="font-mono text-xs font-medium text-[var(--ink-primary)]">
                {ramUsage}
              </span>
            </div>

            <div
              data-testid="mini-slot-fps"
              className="flex min-w-0 items-baseline gap-1 whitespace-nowrap"
            >
              <span className="text-[0.6875rem] font-medium text-[var(--ink-muted)]">
                FPS
              </span>
              <span
                className={cn(
                  "font-mono text-xs font-medium",
                  fpsDisplay.muted
                    ? "text-[var(--ink-muted)]"
                    : "text-[var(--ink-primary)]",
                )}
              >
                {fpsDisplay.value}
              </span>
            </div>

            {batteryDisplay ? (
              <div
                data-testid="mini-slot-battery"
                title={batteryDisplay.tooltip}
                className="flex min-w-0 items-baseline gap-1 whitespace-nowrap"
              >
                <span className="text-[0.6875rem] font-medium text-[var(--ink-muted)]">
                  BAT
                </span>
                <span
                  className={cn(
                    "font-mono text-xs font-medium",
                    batteryDisplay.toneClass,
                  )}
                >
                  {batteryDisplay.value}
                </span>
              </div>
            ) : null}
          </div>
        </div>

        <button
          type="button"
          aria-label="Hide Mini Mode"
          onClick={handleHide}
          className="caliber-no-drag caliber-pressable flex h-6 min-h-6 w-6 min-w-6 shrink-0 cursor-pointer items-center justify-center rounded-md text-[var(--ink-muted)] opacity-75 transition-opacity duration-150 group-hover:opacity-100 hover:bg-[var(--surface-hover)] hover:text-[var(--ink-primary)] focus-visible:opacity-100"
        >
          <X aria-hidden="true" className="h-3.5 w-3.5" />
        </button>
      </main>
    </div>
  );
}
