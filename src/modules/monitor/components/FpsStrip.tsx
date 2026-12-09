import { AlertTriangle, Gamepad2, Play, RotateCw } from "lucide-react";
import type { FpsProviderKind, FpsSnapshot } from "@/shared/ipc";
import { StatusDot, type HealthTone } from "@/shared/ui/StatusDot";
import { Switch } from "@/shared/ui/Switch";
import {
  formatFps,
  formatFrameTimeMs,
  formatUptime,
} from "../monitorFormatting";

export interface FpsStripProps {
  fps: FpsSnapshot;
  busy: boolean;
  onToggle: (enabled: boolean) => void;
  onResume: () => void;
}

function resolveProviderLabel(provider: FpsProviderKind): string | null {
  if (provider === "rtss") return "RTSS";
  if (provider === "presentmon") return "PresentMon";
  return null;
}

function resolveFpsTone(fps: FpsSnapshot): HealthTone {
  if (!fps.enabled || fps.status.state === "disabled") return "disabled";
  if (
    fps.status.state === "running" ||
    fps.status.state === "waiting_for_game"
  ) {
    return "running";
  }
  if (
    fps.status.state === "idle_paused" ||
    fps.status.state === "permission_required" ||
    fps.status.state === "unavailable"
  ) {
    return "degraded";
  }
  return "error";
}

export function FpsStrip({ fps, busy, onToggle, onResume }: FpsStripProps) {
  const providerLabel = resolveProviderLabel(fps.provider);
  const tone = resolveFpsTone(fps);
  const isDisabled = !fps.enabled || fps.status.state === "disabled";

  return (
    <section
      aria-labelledby="monitor-fps-heading"
      className="rounded-xl border border-[var(--border-subtle)] bg-[var(--surface-raised)] p-4"
    >
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className="flex min-w-0 flex-wrap items-center gap-2.5">
          <h2
            id="monitor-fps-heading"
            className="text-[0.875rem] font-semibold tracking-[-0.01em] text-[var(--ink-primary)]"
          >
            FPS Tracking
          </h2>

          {isDisabled ? (
            <span className="inline-flex items-center gap-1.5 rounded-full border border-[var(--border-subtle)] bg-[var(--well)] px-2 py-0.5 text-[0.6875rem] font-medium text-[var(--ink-muted)]">
              <StatusDot tone="disabled" />
              Off · Zero Cost
            </span>
          ) : (
            <>
              {providerLabel ? (
                <span className="inline-flex items-center gap-1.5 rounded-full border border-[var(--border-subtle)] bg-[var(--well)] px-2 py-0.5 font-mono text-[0.6875rem] text-[var(--ink-secondary)]">
                  <StatusDot tone={tone} />
                  {providerLabel}
                </span>
              ) : null}

              {fps.status.state === "running" && fps.sample ? (
                <span className="inline-flex items-center gap-1.5 rounded-md bg-[var(--well)] px-2 py-0.5 font-mono text-[0.75rem] text-[var(--ink-primary)]">
                  <Gamepad2
                    aria-hidden="true"
                    className="h-3.5 w-3.5 text-[var(--signal-ok)]"
                  />
                  <span className="max-w-[28ch] truncate">
                    {fps.sample.processName}
                  </span>
                </span>
              ) : null}
            </>
          )}
        </div>

        <div className="flex items-center gap-2.5">
          <span className="text-xs text-[var(--ink-muted)]">
            {fps.enabled ? "Active" : "Off"}
          </span>
          <Switch
            checked={fps.enabled}
            busy={busy}
            ariaLabel="Toggle FPS tracking"
            onChange={onToggle}
          />
        </div>
      </div>

      {isDisabled ? (
        <p className="mt-2.5 max-w-[65ch] text-[0.8125rem] text-[var(--ink-secondary)]">
          Frame-rate capture starts on demand only. No background capture
          process runs while switched off.
        </p>
      ) : fps.status.state === "running" && fps.sample ? (
        <dl className="mt-3.5 grid grid-cols-2 gap-x-6 gap-y-3 border-t border-[var(--border-subtle)] pt-3.5 sm:grid-cols-4">
          <div className="space-y-0.5">
            <dt className="text-[0.6875rem] font-medium tracking-[0.04em] text-[var(--ink-muted)] uppercase">
              FPS
            </dt>
            <dd
              aria-live="off"
              className="text-[1.125rem] font-semibold leading-[1.3] tracking-[-0.02em] tabular-nums text-[var(--ink-primary)]"
            >
              {formatFps(fps.sample.fps)}
            </dd>
          </div>
          <div className="space-y-0.5">
            <dt className="text-[0.6875rem] font-medium tracking-[0.04em] text-[var(--ink-muted)] uppercase">
              Frame Time
            </dt>
            <dd
              aria-live="off"
              className="text-[1.125rem] font-semibold leading-[1.3] tracking-[-0.02em] tabular-nums text-[var(--ink-primary)]"
            >
              {formatFrameTimeMs(fps.sample.frameTimeMs)}
            </dd>
          </div>
          <div className="space-y-0.5">
            <dt className="text-[0.6875rem] font-medium tracking-[0.04em] text-[var(--ink-muted)] uppercase">
              1% Low
            </dt>
            <dd
              aria-live="off"
              className="text-[1.125rem] font-semibold leading-[1.3] tracking-[-0.02em] tabular-nums text-[var(--ink-primary)]"
            >
              {formatFps(fps.sample.fps1PercentLow)}
            </dd>
          </div>
          <div className="space-y-0.5">
            <dt className="text-[0.6875rem] font-medium tracking-[0.04em] text-[var(--ink-muted)] uppercase">
              0.1% Low
            </dt>
            <dd
              aria-live="off"
              className="text-[1.125rem] font-semibold leading-[1.3] tracking-[-0.02em] tabular-nums text-[var(--ink-primary)]"
            >
              {formatFps(fps.sample.fps01PercentLow)}
            </dd>
          </div>
        </dl>
      ) : fps.status.state === "waiting_for_game" ? (
        <p className="mt-2.5 max-w-[65ch] text-[0.8125rem] text-[var(--ink-secondary)]">
          Waiting for a fullscreen or borderless game window to begin reporting
          live frame pacing.
        </p>
      ) : fps.status.state === "idle_paused" ? (
        <div className="mt-3 flex flex-wrap items-center justify-between gap-3 border-t border-[var(--border-subtle)] pt-3">
          <p className="max-w-[60ch] text-[0.8125rem] text-[var(--ink-secondary)]">
            Paused automatically after{" "}
            <span className="tabular-nums font-medium text-[var(--ink-primary)]">
              {formatUptime(fps.status.idleSeconds)}
            </span>{" "}
            without an active game to conserve CPU and memory.
          </p>
          <button
            type="button"
            disabled={busy}
            onClick={onResume}
            className="caliber-pressable inline-flex cursor-pointer items-center gap-1.5 rounded-lg bg-[var(--accent-solid)] px-3 py-1.5 text-[0.8125rem] font-medium text-[var(--accent-on-solid)] hover:bg-[var(--accent-solid-hover)] disabled:cursor-not-allowed disabled:opacity-50"
          >
            <Play aria-hidden="true" className="h-3.5 w-3.5" />
            Resume Tracking
          </button>
        </div>
      ) : fps.status.state === "permission_required" ? (
        <div className="mt-3 flex flex-wrap items-start justify-between gap-3 border-t border-[var(--border-subtle)] pt-3">
          <div className="flex min-w-0 items-start gap-2">
            <AlertTriangle
              aria-hidden="true"
              className="mt-0.5 h-4 w-4 shrink-0 text-[var(--signal-warn)]"
            />
            <p className="max-w-[65ch] text-[0.8125rem] text-[var(--ink-secondary)]">
              Frame-rate capture requires either RivaTuner Statistics Server
              (RTSS) running in the background or adding your Windows account to
              the{" "}
              <span className="font-mono text-xs text-[var(--ink-primary)]">
                Performance Log Users
              </span>{" "}
              group, then signing out and back in.
            </p>
          </div>
          <button
            type="button"
            disabled={busy}
            onClick={onResume}
            className="caliber-pressable inline-flex shrink-0 cursor-pointer items-center gap-1.5 rounded-lg border border-[var(--border-default)] bg-[var(--surface)] px-3 py-1.5 text-[0.8125rem] font-medium text-[var(--ink-primary)] hover:border-[var(--border-strong)] hover:bg-[var(--surface-hover)] disabled:cursor-not-allowed disabled:opacity-50"
          >
            <RotateCw aria-hidden="true" className="h-3.5 w-3.5" />
            Retry
          </button>
        </div>
      ) : (
        <div className="mt-3 flex flex-wrap items-center justify-between gap-3 border-t border-[var(--border-subtle)] pt-3">
          <p className="max-w-[65ch] text-[0.8125rem] text-[var(--ink-secondary)]">
            {fps.status.state === "unavailable"
              ? "No supported frame-rate capture provider is currently available on this system. Start RTSS or verify PresentMon is installed."
              : "Frame-rate capture stopped unexpectedly. Retry to restart tracking."}
          </p>
          <button
            type="button"
            disabled={busy}
            onClick={onResume}
            className="caliber-pressable inline-flex shrink-0 cursor-pointer items-center gap-1.5 rounded-lg border border-[var(--border-default)] bg-[var(--surface)] px-3 py-1.5 text-[0.8125rem] font-medium text-[var(--ink-primary)] hover:border-[var(--border-strong)] hover:bg-[var(--surface-hover)] disabled:cursor-not-allowed disabled:opacity-50"
          >
            <RotateCw aria-hidden="true" className="h-3.5 w-3.5" />
            Retry
          </button>
        </div>
      )}
    </section>
  );
}
