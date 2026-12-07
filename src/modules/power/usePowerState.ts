import { useEffect, useState } from "react";
import {
  commands,
  events,
  type AppError,
  type PowerSnapshot,
  type SmartIdleConfig,
  type SmartIdleDryRunResult,
} from "@/shared/ipc";

export function formatRemainingClock(
  expiresAt: string | null | undefined,
  nowMs: number,
): string | null {
  if (!expiresAt) return null;
  const targetMs = Date.parse(expiresAt);
  if (Number.isNaN(targetMs)) return null;
  const totalSeconds = Math.max(0, Math.ceil((targetMs - nowMs) / 1000));
  const hours = Math.floor(totalSeconds / 3600);
  const minutes = Math.floor((totalSeconds % 3600) / 60);
  const seconds = totalSeconds % 60;
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${pad(hours)}:${pad(minutes)}:${pad(seconds)}`;
}

export interface UsePowerStateResult {
  snapshot: PowerSnapshot | null;
  loading: boolean;
  loadError: AppError | null;
  actionError: AppError | null;
  busyAction: string | null;
  dryRunResult: SmartIdleDryRunResult | null;
  remainingClock: string | null;
  clearActionError: () => void;
  refresh: () => Promise<void>;
  startKeepAwake: (
    durationMinutes: number | null,
    keepDisplayOn: boolean,
  ) => Promise<void>;
  stopKeepAwake: () => Promise<void>;
  switchPowerPlan: (planGuid: string) => Promise<void>;
  updateSmartIdle: (config: SmartIdleConfig) => Promise<void>;
  cancelSmartIdleCountdown: () => Promise<void>;
  runSmartIdleDryRun: () => Promise<void>;
}

export function usePowerState(enabled: boolean): UsePowerStateResult {
  const [snapshot, setSnapshot] = useState<PowerSnapshot | null>(null);
  const [loading, setLoading] = useState(enabled);
  const [loadError, setLoadError] = useState<AppError | null>(null);
  const [actionError, setActionError] = useState<AppError | null>(null);
  const [busyAction, setBusyAction] = useState<string | null>(null);
  const [dryRunResult, setDryRunResult] =
    useState<SmartIdleDryRunResult | null>(null);
  const [nowMs, setNowMs] = useState(() => Date.now());

  const refresh = async () => {
    if (!enabled) return;
    setLoading(true);
    setLoadError(null);
    const result = await commands.getPowerState();
    if (result.status === "ok") {
      setSnapshot(result.data);
    } else {
      setLoadError(result.error);
    }
    setLoading(false);
  };

  useEffect(() => {
    if (!enabled) {
      return;
    }

    let cancelled = false;
    const hydrate = async () => {
      const result = await commands.getPowerState();
      if (cancelled) return;
      if (result.status === "ok") {
        setSnapshot(result.data);
        setLoadError(null);
        setNowMs(Date.now());
      } else {
        setLoadError(result.error);
      }
      setLoading(false);
    };

    void hydrate();

    let unlisten: (() => void) | null = null;
    const subscribe = async () => {
      try {
        const stop = await events.powerStateEvent.listen((event) => {
          if (!cancelled) {
            setSnapshot(event.payload.snapshot);
            setNowMs(Date.now());
          }
        });
        if (cancelled) {
          stop();
        } else {
          unlisten = stop;
        }
      } catch (err) {
        console.warn("Failed to subscribe to PowerStateEvent:", err);
      }
    };
    void subscribe();

    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, [enabled]);

  const effectiveSnapshot = enabled ? snapshot : null;
  const expiresAt =
    effectiveSnapshot?.keepAwake.active &&
    effectiveSnapshot.keepAwake.mode === "timed"
      ? effectiveSnapshot.keepAwake.expiresAt
      : null;

  useEffect(() => {
    if (!expiresAt) return;
    const timer = window.setInterval(() => {
      setNowMs(Date.now());
    }, 1000);
    return () => window.clearInterval(timer);
  }, [expiresAt]);

  const runMutation = async (
    key: string,
    op: () => Promise<
      { status: "ok"; data: PowerSnapshot } | { status: "error"; error: AppError }
    >,
  ) => {
    setBusyAction(key);
    setActionError(null);
    const result = await op();
    if (result.status === "ok") {
      setSnapshot(result.data);
      setLoadError(null);
      setNowMs(Date.now());
    } else {
      setActionError(result.error);
    }
    setBusyAction(null);
  };

  const startKeepAwake = async (
    durationMinutes: number | null,
    keepDisplayOn: boolean,
  ) => {
    await runMutation("keep_awake", () =>
      commands.startKeepAwake(durationMinutes, keepDisplayOn),
    );
  };

  const stopKeepAwake = async () => {
    await runMutation("keep_awake", () => commands.stopKeepAwake());
  };

  const switchPowerPlan = async (planGuid: string) => {
    await runMutation(`plan:${planGuid}`, () =>
      commands.switchPowerPlan(planGuid),
    );
  };

  const updateSmartIdle = async (config: SmartIdleConfig) => {
    await runMutation("smart_idle", () => commands.updateSmartIdle(config));
  };

  const cancelSmartIdleCountdown = async () => {
    await runMutation("smart_idle_cancel", () =>
      commands.cancelSmartIdleCountdown(),
    );
  };

  const runSmartIdleDryRun = async () => {
    setBusyAction("smart_idle_dry_run");
    setActionError(null);
    const result = await commands.runSmartIdleDryRun();
    if (result.status === "ok") {
      setDryRunResult(result.data);
    } else {
      setActionError(result.error);
    }
    setBusyAction(null);
  };

  return {
    snapshot: effectiveSnapshot,
    loading: enabled ? loading : false,
    loadError: enabled ? loadError : null,
    actionError: enabled ? actionError : null,
    busyAction: enabled ? busyAction : null,
    dryRunResult: enabled ? dryRunResult : null,
    remainingClock: formatRemainingClock(expiresAt, nowMs),
    clearActionError: () => setActionError(null),
    refresh,
    startKeepAwake,
    stopKeepAwake,
    switchPowerPlan,
    updateSmartIdle,
    cancelSmartIdleCountdown,
    runSmartIdleDryRun,
  };
}
