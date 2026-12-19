import {
  AlertTriangle,
  Battery,
  BatteryCharging,
  BatteryFull,
  BatteryLow,
  BatteryWarning,
} from "lucide-react";
import type { BatteryTelemetry } from "@/shared/ipc";
import {
  formatBatteryRuntime,
  formatCapacityWh,
  formatPowerWatts,
} from "@/shared/format";

export interface BatterySectionProps {
  battery: BatteryTelemetry;
}

function describeChargeState(battery: BatteryTelemetry): string {
  switch (battery.chargeState) {
    case "charging":
      return "Charging · Plugged in";
    case "discharging":
      return battery.powerSource === "battery"
        ? "Discharging · On battery"
        : "Discharging";
    case "full":
      return "Full · Plugged in";
    case "plugged_in_not_charging":
      return "Plugged in · Not charging";
    case "critical":
      return battery.powerSource === "battery"
        ? "Critical · On battery"
        : "Critical";
    default:
      if (battery.powerSource === "ac") return "Plugged in";
      if (battery.powerSource === "battery") return "On battery";
      return "Status unknown";
  }
}

function selectBatteryIcon(battery: BatteryTelemetry) {
  if (battery.chargeState === "critical") {
    return {
      Icon: BatteryWarning,
      toneClass: "text-[var(--signal-danger)]",
    };
  }
  if (battery.chargeState === "charging") {
    return {
      Icon: BatteryCharging,
      toneClass: "text-[var(--signal-ok)]",
    };
  }
  if (battery.chargeState === "full") {
    return {
      Icon: BatteryFull,
      toneClass: "text-[var(--ink-secondary)]",
    };
  }
  if (battery.chargePercent !== null && battery.chargePercent <= 20) {
    return {
      Icon: BatteryLow,
      toneClass: "text-[var(--signal-warn)]",
    };
  }
  return {
    Icon: Battery,
    toneClass: "text-[var(--ink-secondary)]",
  };
}

export function BatterySection({ battery }: BatterySectionProps) {
  if (battery.availability === "not_present") {
    return null;
  }

  const isDegraded = battery.availability === "degraded";
  const { Icon, toneClass } = selectBatteryIcon(battery);
  const chargeLabel =
    battery.chargePercent !== null ? `${battery.chargePercent}%` : "—";
  const wattsLabel =
    !isDegraded && !battery.capacityRelative
      ? formatPowerWatts(battery.powerMw)
      : null;
  const samplingWatts =
    !isDegraded && !battery.capacityRelative && battery.powerMw === null;
  const runtimeLabel = formatBatteryRuntime(battery.estimatedRuntimeSeconds);
  const fullWh = formatCapacityWh(battery.fullChargedCapacityMwh);
  const designWh = formatCapacityWh(battery.designedCapacityMwh);
  const capacityRatio =
    fullWh && designWh ? `${fullWh.replace(" Wh", "")} / ${designWh}` : null;

  const healthToneClass =
    battery.healthPercent === null
      ? "text-[var(--ink-primary)]"
      : battery.healthPercent < 80
        ? "text-[var(--signal-warn)]"
        : "text-[var(--signal-ok)]";

  return (
    <section className="space-y-2.5" aria-label="Battery and Energy">
      <div className="flex flex-wrap items-baseline justify-between gap-2">
        <h2 className="text-[0.9375rem] font-semibold text-[var(--ink-primary)]">
          Battery &amp; Energy
        </h2>
        <p className="text-[0.8125rem] text-[var(--ink-muted)]">
          {isDegraded ? "Basic Windows status" : "Live · updates every 2s"}
        </p>
      </div>

      {isDegraded && battery.degradedReason ? (
        <div
          role="status"
          className="flex items-start gap-2.5 rounded-xl border border-[color-mix(in_oklab,var(--signal-warn)_35%,transparent)] bg-[var(--signal-warn-soft)] px-3.5 py-2.5 text-[0.8125rem] text-[var(--ink-primary)]"
        >
          <AlertTriangle
            aria-hidden="true"
            className="mt-0.5 h-4 w-4 shrink-0 text-[var(--signal-warn)]"
          />
          <span>{battery.degradedReason}</span>
        </div>
      ) : null}

      <div className="divide-y divide-[var(--border-subtle)] overflow-hidden rounded-xl border border-[var(--border-subtle)] bg-[var(--surface-raised)]">
        {/* Live Energy Strip */}
        <div className="flex flex-wrap items-center justify-between gap-3 px-4 py-3.5">
          <div className="flex min-w-0 items-center gap-3">
            <div
              className={`flex h-8 w-8 shrink-0 items-center justify-center rounded-lg border border-[var(--border-subtle)] bg-[var(--surface)] ${toneClass}`}
            >
              <Icon aria-hidden="true" className="h-4 w-4" />
            </div>
            <div className="min-w-0 space-y-0.5">
              <div className="flex flex-wrap items-baseline gap-2.5">
                <span className="text-[1.25rem] font-semibold leading-[1.2] tracking-[-0.02em] tabular-nums text-[var(--ink-primary)]">
                  {chargeLabel}
                </span>
                {wattsLabel !== null ? (
                  <span className="font-mono text-[0.9375rem] font-medium tabular-nums text-[var(--ink-secondary)]">
                    {wattsLabel}
                  </span>
                ) : samplingWatts ? (
                  <span
                    className="font-mono text-[0.9375rem] font-medium tabular-nums text-[var(--ink-muted)]"
                    aria-label="Power draw sampling"
                  >
                    —
                  </span>
                ) : null}
              </div>
              <p className="text-[0.8125rem] text-[var(--ink-muted)]">
                {describeChargeState(battery)}
                {samplingWatts ? " · Sampling power draw..." : ""}
              </p>
            </div>
          </div>

          {runtimeLabel ? (
            <span className="font-mono text-[0.8125rem] font-medium tabular-nums text-[var(--ink-secondary)]">
              {runtimeLabel} remaining
            </span>
          ) : null}
        </div>

        {/* Health, Capacity & Charge Cycles (ready state only) */}
        {!isDegraded ? (
          <div className="grid grid-cols-1 gap-3 px-4 py-3 @md:grid-cols-3">
            <div className="space-y-0.5">
              <p className="text-xs font-medium text-[var(--ink-muted)]">
                Health
              </p>
              {battery.healthPercent !== null ? (
                <div className="flex flex-wrap items-baseline gap-1.5 text-[0.875rem] tabular-nums">
                  <span className={`font-medium ${healthToneClass}`}>
                    {battery.healthPercent}%
                  </span>
                  {battery.wearPercent !== null ? (
                    <span className="text-[0.8125rem] text-[var(--ink-muted)]">
                      ({battery.wearPercent}% wear)
                    </span>
                  ) : null}
                </div>
              ) : (
                <p className="text-[0.875rem] text-[var(--ink-muted)]">
                  Not reported
                </p>
              )}
            </div>

            <div className="space-y-0.5">
              <p className="text-xs font-medium text-[var(--ink-muted)]">
                Full / Design
              </p>
              {battery.capacityRelative ? (
                <p className="text-[0.8125rem] text-[var(--ink-muted)]">
                  Detailed wattage not reported by battery firmware
                </p>
              ) : capacityRatio ? (
                <p className="font-mono text-[0.875rem] font-medium tabular-nums text-[var(--ink-primary)]">
                  {capacityRatio}
                </p>
              ) : (
                <p className="text-[0.875rem] text-[var(--ink-muted)]">
                  Not reported
                </p>
              )}
            </div>

            <div className="space-y-0.5">
              <p className="text-xs font-medium text-[var(--ink-muted)]">
                Charge Cycles
              </p>
              <p className="text-[0.875rem] font-medium tabular-nums text-[var(--ink-primary)]">
                {battery.cycleCount !== null ? (
                  <>
                    {battery.cycleCount} cycles
                    {battery.batteryCount > 1 ? (
                      <span className="ml-1.5 text-[0.8125rem] font-normal text-[var(--ink-muted)]">
                        · {battery.batteryCount} packs
                      </span>
                    ) : null}
                  </>
                ) : (
                  <span className="font-normal text-[var(--ink-muted)]">
                    Not reported
                    {battery.batteryCount > 1
                      ? ` · ${battery.batteryCount} packs`
                      : ""}
                  </span>
                )}
              </p>
            </div>
          </div>
        ) : null}
      </div>
    </section>
  );
}
