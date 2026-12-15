import { useEffect, useRef, useState } from "react";
import { X } from "lucide-react";
import {
  commands,
  events,
  type BatteryTelemetry,
  type FpsSnapshot,
  type ThemeMode,
} from "@/shared/ipc";
import { formatBatteryRuntime, formatPowerWatts } from "@/shared/format";
import { useTauriEvent } from "@/shared/hooks/useTauriEvent";
import { useThemeSync } from "@/shared/hooks/useThemeSync";
import { useWindowVisibility } from "@/shared/hooks/useWindowVisibility";
import { cn } from "@/shared/ui/cn";
import { resolveModuleHealthBadge } from "@/shared/ui/moduleState";
import { StatusDot } from "@/shared/ui/StatusDot";
import { useMiniMonitorFeed } from "./useMiniMonitorFeed";
import { useMiniPowerFeed } from "./useMiniPowerFeed";

function formatPercent(value: number | null | undefined): string {
  if (value == null || !Number.isFinite(value)) return "—";
  return `${Math.round(Math.max(0, value))}%`;
}

function formatTemperature(value: number | null | undefined): string | null {
  if (value == null || !Number.isFinite(value)) return null;
  return `${Math.round(value)}°C`;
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
  const liveThemeArrivedRef = useRef(false);
  const windowVisible = useWindowVisibility();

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

  useEffect(() => {
    document.title = "Caliber Mini";
    document.documentElement.classList.add("window-transparent");
    document.body.classList.add("window-transparent");

    let active = true;
    const hydrate = async () => {
      const boot = await commands.getAppBootstrap();
      if (!active || boot.status !== "ok") {
        return;
      }

      if (!liveThemeArrivedRef.current) {
        setTheme(boot.data.config.theme);
      }

      applyPowerBootstrap(boot.data);
      applyMonitorBootstrap(boot.data);
    };
    void hydrate();

    return () => {
      active = false;
    };
  }, [applyMonitorBootstrap, applyPowerBootstrap]);

  const handleHide = () => {
    stopPowerPolling();
    void commands.hideWindow("mini");
  };

  const healthDisplay = resolveModuleHealthBadge({
    id: "monitor",
    name: "Monitor",
    enabled: monitorEnabled,
    health: monitorHealth,
  });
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
