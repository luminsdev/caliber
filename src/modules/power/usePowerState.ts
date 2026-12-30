import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import {
  commands,
  events,
  type AppError,
  type PowerSnapshot,
  type SmartIdleConfig,
  type SmartIdleDryRunResult,
} from "@/shared/ipc";
import { useTauriEvent } from "@/shared/hooks/useTauriEvent";
import { useUndoableNotice } from "@/shared/hooks/useUndoableNotice";
import { useWindowVisibility } from "@/shared/hooks/useWindowVisibility";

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

export function formatKeepAwakeDuration(minutes: number): string {
  if (minutes === 60) return "1h";
  if (minutes === 120) return "2h";
  if (minutes === 240) return "4h";
  return `${minutes}m`;
}

export interface UsePowerStateResult {
  snapshot: PowerSnapshot | null;
  loading: boolean;
  loadError: AppError | null;
  actionError: AppError | null;
  actionNotice: string | null;
  noticeKey: number;
  canUndoNotice: boolean;
  undoingNotice: boolean;
  busyAction: string | null;
  dryRunResult: SmartIdleDryRunResult | null;
  remainingClock: string | null;
  clearActionError: () => void;
  clearActionNotice: () => void;
  triggerUndoNotice: () => Promise<void>;
  refresh: () => Promise<void>;
  startKeepAwake: (
    durationMinutes: number | null,
    keepDisplayOn: boolean,
  ) => Promise<void>;
  setKeepAwakeDisplay: (keepDisplayOn: boolean) => Promise<void>;
  stopKeepAwake: () => Promise<void>;
  switchPowerPlan: (planGuid: string) => Promise<void>;
  updateSmartIdle: (config: SmartIdleConfig) => Promise<boolean>;
  cancelSmartIdleCountdown: () => Promise<void>;
  runSmartIdleDryRun: () => Promise<void>;
}

export function usePowerState(enabled: boolean): UsePowerStateResult {
  const [prevEnabled, setPrevEnabled] = useState(enabled);
  const [snapshot, setSnapshot] = useState<PowerSnapshot | null>(null);
  const [loading, setLoading] = useState(enabled);
  const [loadError, setLoadError] = useState<AppError | null>(null);
  const [actionError, setActionError] = useState<AppError | null>(null);
  const [busyAction, setBusyAction] = useState<string | null>(null);
  const [dryRunResult, setDryRunResult] =
    useState<SmartIdleDryRunResult | null>(null);
  const [nowMs, setNowMs] = useState(() => Date.now());

  const {
    actionNotice,
    noticeKey,
    undoEntry,
    undoing: undoingNotice,
    emitNotice,
    triggerUndo: triggerUndoNotice,
    clearActionNotice,
  } = useUndoableNotice({
    module: "power",
    enabled,
    onUndoError: setActionError,
  });

  // Reset state synchronously during render when Power flips disabled <-> enabled
  // so re-enable immediately displays the loading skeleton instead of a blank view.
  if (enabled !== prevEnabled) {
    setPrevEnabled(enabled);
    setSnapshot(null);
    setLoading(enabled);
    setLoadError(null);
    setActionError(null);
    setBusyAction(null);
    setDryRunResult(null);
  }

  const mountedRef = useRef(true);
  const enabledRef = useRef(enabled);
  const sessionSeqRef = useRef(0);
  const snapshotRef = useRef(snapshot);
  const requestSeqRef = useRef(0);
  const refreshTokenRef = useRef(0);
  const telemetrySeqRef = useRef(0);
  const telemetryInFlightRef = useRef(false);
  const telemetryPollTokenRef = useRef(0);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  useEffect(() => {
    enabledRef.current = enabled;
    if (!enabled) {
      sessionSeqRef.current += 1;
      requestSeqRef.current += 1;
      refreshTokenRef.current += 1;
      telemetrySeqRef.current += 1;
      telemetryPollTokenRef.current += 1;
      telemetryInFlightRef.current = false;
      return;
    }

    return () => {
      sessionSeqRef.current += 1;
      requestSeqRef.current += 1;
      refreshTokenRef.current += 1;
      telemetrySeqRef.current += 1;
      telemetryPollTokenRef.current += 1;
      telemetryInFlightRef.current = false;
    };
  }, [enabled]);

  // Before paint, so a click on the first visible frame already counts as a refresh.
  useLayoutEffect(() => {
    snapshotRef.current = snapshot;
  }, [snapshot]);

  const refresh = useCallback(async () => {
    if (!enabledRef.current) return;
    const session = sessionSeqRef.current;
    const seq = ++requestSeqRef.current;
    const refreshToken = ++refreshTokenRef.current;
    const isInitialLoad = snapshotRef.current === null;
    if (isInitialLoad) {
      setLoading(true);
      setLoadError(null);
    } else {
      setBusyAction("plans_refresh");
      setActionError(null);
    }

    try {
      const result = await commands.getPowerState();
      if (
        !mountedRef.current ||
        !enabledRef.current ||
        session !== sessionSeqRef.current ||
        seq !== requestSeqRef.current
      ) {
        return;
      }
      if (result.status === "ok") {
        telemetrySeqRef.current += 1;
        setSnapshot(result.data);
        setLoadError(null);
        setNowMs(Date.now());
        if (!isInitialLoad) {
          emitNotice("Power plans refreshed.");
        }
      } else if (snapshotRef.current === null) {
        setLoadError(result.error);
      } else {
        setActionError(result.error);
      }
    } finally {
      if (mountedRef.current && enabledRef.current && session === sessionSeqRef.current) {
        if (seq === requestSeqRef.current) {
          setLoading(false);
        }
        if (!isInitialLoad && refreshToken === refreshTokenRef.current) {
          setBusyAction((prev) => (prev === "plans_refresh" ? null : prev));
        }
      }
    }
  }, [emitNotice]);

  useEffect(() => {
    if (!enabled) {
      return;
    }

    let cancelled = false;
    const session = sessionSeqRef.current;
    const seq = ++requestSeqRef.current;

    const hydrate = async () => {
      const result = await commands.getPowerState();
      if (
        cancelled ||
        !mountedRef.current ||
        !enabledRef.current ||
        session !== sessionSeqRef.current ||
        seq !== requestSeqRef.current
      ) {
        return;
      }
      if (result.status === "ok") {
        telemetrySeqRef.current += 1;
        setSnapshot(result.data);
        setLoadError(null);
        setNowMs(Date.now());
      } else {
        setLoadError(result.error);
      }
      setLoading(false);
    };

    void hydrate();

    return () => {
      cancelled = true;
    };
  }, [enabled]);

  useTauriEvent(
    events.powerStateEvent,
    (payload) => {
      if (!enabledRef.current) return;
      requestSeqRef.current += 1;
      telemetrySeqRef.current += 1;
      setSnapshot(payload.snapshot);
      setLoadError(null);
      setLoading(false);
      setBusyAction((prev) => (prev === "plans_refresh" ? null : prev));
      setNowMs(Date.now());
    },
    enabled,
  );

  const windowVisible = useWindowVisibility();
  const windowVisibleRef = useRef(windowVisible);

  useEffect(() => {
    windowVisibleRef.current = windowVisible;
  }, [windowVisible]);

  const pollTelemetry = useCallback(async () => {
    if (
      !mountedRef.current ||
      !enabledRef.current ||
      document.visibilityState !== "visible" ||
      !windowVisibleRef.current ||
      telemetryInFlightRef.current ||
      snapshotRef.current === null
    ) {
      return;
    }

    const session = sessionSeqRef.current;
    const seq = ++telemetrySeqRef.current;
    const token = ++telemetryPollTokenRef.current;
    telemetryInFlightRef.current = true;

    try {
      const result = await commands.getPowerTelemetry();
      if (
        !mountedRef.current ||
        !enabledRef.current ||
        session !== sessionSeqRef.current ||
        seq !== telemetrySeqRef.current
      ) {
        return;
      }
      if (result.status === "ok") {
        setSnapshot((prev) =>
          prev
            ? {
                ...prev,
                battery: result.data.battery,
                sleepLock: result.data.sleepLock,
              }
            : prev,
        );
      }
    } finally {
      if (telemetryPollTokenRef.current === token) {
        telemetryInFlightRef.current = false;
      }
    }
  }, []);

  useEffect(() => {
    if (!enabled || !windowVisible) {
      return;
    }

    void pollTelemetry();
    const timer = window.setInterval(() => {
      void pollTelemetry();
    }, 2000);

    return () => {
      window.clearInterval(timer);
    };
  }, [enabled, windowVisible, pollTelemetry]);

  const effectiveSnapshot = enabled ? snapshot : null;
  const expiresAt =
    effectiveSnapshot?.keepAwake.active &&
    effectiveSnapshot.keepAwake.mode === "timed"
      ? effectiveSnapshot.keepAwake.expiresAt
      : null;

  useEffect(() => {
    if (!expiresAt || !windowVisible) return;
    const syncTimer = window.setTimeout(() => {
      setNowMs(Date.now());
    }, 0);
    const timer = window.setInterval(() => {
      setNowMs(Date.now());
    }, 1000);
    return () => {
      window.clearTimeout(syncTimer);
      window.clearInterval(timer);
    };
  }, [expiresAt, windowVisible]);

  const runMutation = useCallback(
    async (
      key: string,
      op: () => Promise<
        | { status: "ok"; data: PowerSnapshot }
        | { status: "error"; error: AppError }
      >,
      buildNotice?: (data: PowerSnapshot) => string | null,
      auditAction?: string,
    ): Promise<boolean> => {
      if (!enabledRef.current) return false;
      const session = sessionSeqRef.current;
      setBusyAction(key);
      setActionError(null);

      try {
        const result = await op();
        if (
          !mountedRef.current ||
          !enabledRef.current ||
          session !== sessionSeqRef.current
        ) {
          return false;
        }
        if (result.status === "ok") {
          requestSeqRef.current += 1;
          telemetrySeqRef.current += 1;
          setSnapshot(result.data);
          setLoadError(null);
          setLoading(false);
          setNowMs(Date.now());
          const notice = buildNotice?.(result.data);
          if (notice) {
            emitNotice(notice, auditAction ? { auditAction } : undefined);
          }
          return true;
        }
        setActionError(result.error);
        return false;
      } finally {
        if (
          mountedRef.current &&
          enabledRef.current &&
          session === sessionSeqRef.current
        ) {
          setBusyAction(null);
        }
      }
    },
    [emitNotice],
  );

  const startKeepAwake = useCallback(
    async (durationMinutes: number | null, keepDisplayOn: boolean) => {
      await runMutation(
        "keep_awake",
        () => commands.startKeepAwake(durationMinutes, keepDisplayOn),
        () =>
          durationMinutes !== null
            ? `Keep Awake enabled for ${formatKeepAwakeDuration(durationMinutes)}.`
            : "Keep Awake enabled indefinitely.",
        "keep_awake.start",
      );
    },
    [runMutation],
  );

  const setKeepAwakeDisplay = useCallback(
    async (keepDisplayOn: boolean) => {
      await runMutation(
        "keep_awake",
        () => commands.setKeepAwakeDisplay(keepDisplayOn),
        () =>
          keepDisplayOn
            ? "Display will stay on while Keep Awake is active."
            : "Display allowed to sleep while Keep Awake is active.",
      );
    },
    [runMutation],
  );

  const stopKeepAwake = useCallback(async () => {
    await runMutation(
      "keep_awake",
      () => commands.stopKeepAwake(),
      () => "Keep Awake stopped.",
    );
  }, [runMutation]);

  const switchPowerPlan = useCallback(
    async (planGuid: string) => {
      await runMutation(
        `plan:${planGuid}`,
        () => commands.switchPowerPlan(planGuid),
        (data) => {
          const activePlan = data.plans.find((plan) => plan.isActive);
          return activePlan
            ? `Switched power plan to ${activePlan.name}.`
            : "Switched Windows Power Plan.";
        },
        "plan.switch",
      );
    },
    [runMutation],
  );

  const updateSmartIdle = useCallback(
    async (config: SmartIdleConfig): Promise<boolean> => {
      const ok = await runMutation(
        "smart_idle",
        () => commands.updateSmartIdle(config),
        () =>
          config.enabled
            ? "Smart Idle settings saved and active."
            : "Smart Idle settings saved.",
      );
      if (ok && mountedRef.current && enabledRef.current) {
        setDryRunResult(null);
      }
      return ok;
    },
    [runMutation],
  );

  const cancelSmartIdleCountdown = useCallback(async () => {
    await runMutation(
      "smart_idle_cancel",
      () => commands.cancelSmartIdleCountdown(),
      () => "Smart Idle countdown canceled.",
    );
  }, [runMutation]);

  const runSmartIdleDryRun = useCallback(async () => {
    if (!enabledRef.current) return;
    const session = sessionSeqRef.current;
    setBusyAction("smart_idle_dry_run");
    setActionError(null);
    try {
      const result = await commands.runSmartIdleDryRun();
      if (
        !mountedRef.current ||
        !enabledRef.current ||
        session !== sessionSeqRef.current
      ) {
        return;
      }
      if (result.status === "ok") {
        setDryRunResult(result.data);
      } else {
        setActionError(result.error);
      }
    } finally {
      if (
        mountedRef.current &&
        enabledRef.current &&
        session === sessionSeqRef.current
      ) {
        setBusyAction(null);
      }
    }
  }, []);

  const clearActionError = useCallback(() => setActionError(null), []);

  return {
    snapshot: effectiveSnapshot,
    loading: enabled ? loading : false,
    loadError: enabled ? loadError : null,
    actionError: enabled ? actionError : null,
    actionNotice,
    noticeKey,
    canUndoNotice: undoEntry !== null,
    undoingNotice,
    busyAction: enabled ? busyAction : null,
    dryRunResult: enabled ? dryRunResult : null,
    remainingClock: formatRemainingClock(expiresAt, nowMs),
    clearActionError,
    clearActionNotice,
    triggerUndoNotice,
    refresh,
    startKeepAwake,
    setKeepAwakeDisplay,
    stopKeepAwake,
    switchPowerPlan,
    updateSmartIdle,
    cancelSmartIdleCountdown,
    runSmartIdleDryRun,
  };
}
