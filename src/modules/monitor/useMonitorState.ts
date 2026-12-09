import { useCallback, useEffect, useRef, useState } from "react";
import {
  commands,
  events,
  type AppError,
  type FpsSnapshot,
  type MonitorConfig,
  type MonitorSnapshot,
  type MonitorTelemetryTick,
  type TelemetryHistoryPoint,
} from "@/shared/ipc";
import { useTauriEvent } from "@/shared/hooks/useTauriEvent";

const HISTORY_LIMIT = 120;

function sameMonitorConfig(a: MonitorConfig, b: MonitorConfig): boolean {
  return (
    a.sampleIntervalMs === b.sampleIntervalMs &&
    a.sensorsEnabled === b.sensorsEnabled &&
    a.acpiThermalFallback === b.acpiThermalFallback &&
    a.fpsEnabled === b.fpsEnabled &&
    a.prometheusEnabled === b.prometheusEnabled &&
    a.prometheusPort === b.prometheusPort
  );
}

function finiteOrNull(value: number | null | undefined): number | null {
  return value != null && Number.isFinite(value) ? value : null;
}

function clampPercentOrNull(value: number | null | undefined): number | null {
  if (value == null || !Number.isFinite(value)) return null;
  return Math.min(100, Math.max(0, value));
}

function buildHistoryPoint(
  tick: MonitorTelemetryTick,
  fps: FpsSnapshot | null,
): TelemetryHistoryPoint {
  const activeSample =
    fps && fps.enabled && fps.status.state === "running" ? fps.sample : null;

  return {
    timestampMs: finiteOrNull(tick.timestampMs),
    cpuUsagePercent: clampPercentOrNull(tick.cpu.usagePercent),
    cpuTemperatureC: finiteOrNull(tick.cpu.temperatureC),
    cpuPowerWatts: finiteOrNull(tick.cpu.powerWatts),
    ramUsagePercent: clampPercentOrNull(tick.ram.usagePercent),
    ramUsedBytes: finiteOrNull(tick.ram.usedBytes),
    gpuUsagePercent: clampPercentOrNull(tick.gpu?.usagePercent),
    gpuTemperatureC: finiteOrNull(tick.gpu?.temperatureC),
    gpuVramUsedBytes: finiteOrNull(tick.gpu?.memoryUsedBytes),
    fps: finiteOrNull(activeSample?.fps),
    frameTimeMs: finiteOrNull(activeSample?.frameTimeMs),
    fps1PercentLow: finiteOrNull(activeSample?.fps1PercentLow),
  };
}

function appendHistoryPoint(
  prev: readonly TelemetryHistoryPoint[],
  point: TelemetryHistoryPoint,
): TelemetryHistoryPoint[] {
  const last = prev.at(-1);
  if (
    last &&
    last.timestampMs != null &&
    point.timestampMs != null &&
    last.timestampMs === point.timestampMs
  ) {
    const replaced = prev.slice(0, -1);
    replaced.push(point);
    return replaced;
  }
  const next = prev.length >= HISTORY_LIMIT ? prev.slice(1) : prev.slice();
  next.push(point);
  return next;
}

function mergeBackendHistory(
  existing: readonly TelemetryHistoryPoint[],
  incoming: readonly TelemetryHistoryPoint[],
  effectivePoint: TelemetryHistoryPoint,
): TelemetryHistoryPoint[] {
  const base =
    incoming.length > 0
      ? incoming.slice(-HISTORY_LIMIT)
      : existing.slice(-HISTORY_LIMIT);

  const merged = appendHistoryPoint(base, effectivePoint);
  return merged.slice(-HISTORY_LIMIT);
}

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

export interface UseMonitorStateResult {
  snapshot: MonitorSnapshot | null;
  activeConfig: MonitorConfig;
  history: readonly TelemetryHistoryPoint[];
  paused: boolean;
  loading: boolean;
  loadError: AppError | null;
  actionError: AppError | null;
  busyAction: string | null;
  statusNotice: string | null;
  clearActionError: () => void;
  announceStatus: (message: string) => void;
  refresh: () => Promise<void>;
  togglePaused: () => void;
  resetSessionPeaks: () => void;
  setSampleIntervalMs: (sampleIntervalMs: number) => Promise<void>;
  toggleFpsTracking: (nextEnabled: boolean) => Promise<void>;
  resumeFpsTracking: () => Promise<void>;
}

export function useMonitorState(
  enabled: boolean,
  config: MonitorConfig,
): UseMonitorStateResult {
  const [prevEnabled, setPrevEnabled] = useState(enabled);
  const [prevConfig, setPrevConfig] = useState(config);
  const [snapshot, setSnapshot] = useState<MonitorSnapshot | null>(null);
  const [history, setHistory] = useState<TelemetryHistoryPoint[]>([]);
  const [paused, setPaused] = useState(false);
  const [loading, setLoading] = useState(enabled);
  const [loadError, setLoadError] = useState<AppError | null>(null);
  const [actionError, setActionError] = useState<AppError | null>(null);
  const [busyAction, setBusyAction] = useState<string | null>(null);
  const [statusNotice, setStatusNotice] = useState<string | null>(null);

  // Reset cached telemetry, history, and paused state synchronously
  // when Monitor flips disabled <-> enabled so re-enable always starts clean.
  if (enabled !== prevEnabled) {
    setPrevEnabled(enabled);
    setPrevConfig(config);
    setSnapshot(null);
    setHistory([]);
    setPaused(false);
    setLoading(enabled);
    setLoadError(null);
    setActionError(null);
    setBusyAction(null);
    setStatusNotice(null);
  } else if (!sameMonitorConfig(config, prevConfig)) {
    setPrevConfig(config);
    setSnapshot((prev) =>
      prev
        ? {
            ...prev,
            config: {
              ...prev.config,
              sampleIntervalMs: config.sampleIntervalMs,
              sensorsEnabled: config.sensorsEnabled,
              acpiThermalFallback: config.acpiThermalFallback,
            },
          }
        : prev,
    );
  }

  const mountedRef = useRef(true);
  const enabledRef = useRef(enabled);
  const pausedRef = useRef(paused);
  const sessionSeqRef = useRef(0);
  const hydrationSeqRef = useRef(0);
  const liveTickSeqRef = useRef(0);
  const liveFpsSeqRef = useRef(0);
  const latestLiveTickRef = useRef<MonitorTelemetryTick | null>(null);
  const latestLiveFpsRef = useRef<FpsSnapshot | null>(null);
  const snapshotRef = useRef(snapshot);
  const configRef = useRef(config);
  const noticeTimerRef = useRef<number | null>(null);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      if (noticeTimerRef.current !== null) {
        window.clearTimeout(noticeTimerRef.current);
      }
    };
  }, []);

  useEffect(() => {
    enabledRef.current = enabled;
    if (!enabled) {
      pausedRef.current = false;
      sessionSeqRef.current += 1;
      hydrationSeqRef.current += 1;
      latestLiveTickRef.current = null;
      latestLiveFpsRef.current = null;
      return;
    }

    return () => {
      sessionSeqRef.current += 1;
      hydrationSeqRef.current += 1;
      latestLiveTickRef.current = null;
      latestLiveFpsRef.current = null;
    };
  }, [enabled]);

  useEffect(() => {
    pausedRef.current = paused;
  }, [paused]);

  useEffect(() => {
    snapshotRef.current = snapshot;
  }, [snapshot]);

  useEffect(() => {
    configRef.current = config;
  }, [config]);

  const applyHydratedSnapshot = useCallback(
    (
      data: MonitorSnapshot,
      tickSeqBefore: number,
      fpsSeqBefore: number,
    ) => {
      const midFlightTick =
        liveTickSeqRef.current > tickSeqBefore
          ? latestLiveTickRef.current
          : null;
      const preferLiveTick =
        midFlightTick !== null && isLiveTickPreferred(data.tick, midFlightTick);
      const effectiveTick = preferLiveTick ? midFlightTick : data.tick;

      const midFlightFps =
        liveFpsSeqRef.current > fpsSeqBefore ? latestLiveFpsRef.current : null;
      const effectiveFps = midFlightFps ?? data.fps;

      setSnapshot({
        ...data,
        tick: effectiveTick,
        fps: effectiveFps,
      });
      setLoadError(null);

      const effectivePoint = buildHistoryPoint(effectiveTick, effectiveFps);
      setHistory((prev) =>
        mergeBackendHistory(prev, data.history ?? [], effectivePoint),
      );
    },
    [],
  );

  const hydrateSnapshot = useCallback(
    async (isInitial: boolean) => {
      if (!enabledRef.current) return;
      const session = sessionSeqRef.current;
      const seq = ++hydrationSeqRef.current;
      const tickSeqBefore = liveTickSeqRef.current;
      const fpsSeqBefore = liveFpsSeqRef.current;

      if (isInitial) {
        setLoading(true);
        setLoadError(null);
      } else {
        setActionError(null);
      }

      try {
        const result = await commands.getMonitorSnapshot();
        if (
          !mountedRef.current ||
          !enabledRef.current ||
          session !== sessionSeqRef.current ||
          seq !== hydrationSeqRef.current ||
          (!isInitial && pausedRef.current)
        ) {
          return;
        }

        if (result.status === "ok") {
          applyHydratedSnapshot(result.data, tickSeqBefore, fpsSeqBefore);
        } else if (snapshotRef.current === null) {
          setLoadError(result.error);
        } else {
          setActionError(result.error);
        }
      } finally {
        if (
          mountedRef.current &&
          enabledRef.current &&
          session === sessionSeqRef.current &&
          seq === hydrationSeqRef.current
        ) {
          setLoading(false);
        }
      }
    },
    [applyHydratedSnapshot],
  );

  useEffect(() => {
    if (!enabled) {
      return;
    }

    let cancelled = false;
    const session = sessionSeqRef.current;
    const seq = ++hydrationSeqRef.current;
    const tickSeqBefore = liveTickSeqRef.current;
    const fpsSeqBefore = liveFpsSeqRef.current;

    const hydrate = async () => {
      const result = await commands.getMonitorSnapshot();
      if (
        cancelled ||
        !mountedRef.current ||
        !enabledRef.current ||
        session !== sessionSeqRef.current ||
        seq !== hydrationSeqRef.current
      ) {
        return;
      }

      if (result.status === "ok") {
        applyHydratedSnapshot(result.data, tickSeqBefore, fpsSeqBefore);
      } else {
        setLoadError(result.error);
      }
      setLoading(false);
    };

    void hydrate();

    return () => {
      cancelled = true;
    };
  }, [enabled, applyHydratedSnapshot]);

  useEffect(() => {
    if (!enabled || pausedRef.current) return;
    const current = snapshotRef.current;
    if (!current) return;
    if (
      config.prometheusEnabled !== current.config.prometheusEnabled ||
      config.prometheusPort !== current.config.prometheusPort ||
      config.fpsEnabled !== current.fps.enabled
    ) {
      void hydrateSnapshot(false);
    }
  }, [
    enabled,
    config.prometheusEnabled,
    config.prometheusPort,
    config.fpsEnabled,
    hydrateSnapshot,
  ]);

  useTauriEvent(
    events.monitorTelemetryEvent,
    (payload) => {
      if (!enabledRef.current || pausedRef.current) return;
      liveTickSeqRef.current += 1;
      latestLiveTickRef.current = payload.tick;
      const activeFps =
        latestLiveFpsRef.current ?? snapshotRef.current?.fps ?? null;
      const point = buildHistoryPoint(payload.tick, activeFps);
      setHistory((prev) => appendHistoryPoint(prev, point));
      setSnapshot((prev) => (prev ? { ...prev, tick: payload.tick } : prev));
    },
    enabled,
  );

  useTauriEvent(
    events.monitorFpsEvent,
    (payload) => {
      if (!enabledRef.current || pausedRef.current) return;
      liveFpsSeqRef.current += 1;
      latestLiveFpsRef.current = payload.fps;
      setSnapshot((prev) => (prev ? { ...prev, fps: payload.fps } : prev));
      if (
        payload.fps.enabled &&
        payload.fps.status.state === "running" &&
        payload.fps.sample
      ) {
        const sample = payload.fps.sample;
        setHistory((prev) => {
          const last = prev.at(-1);
          if (!last) return prev;
          const next = prev.slice(0, -1);
          next.push({
            ...last,
            fps: finiteOrNull(sample.fps),
            frameTimeMs: finiteOrNull(sample.frameTimeMs),
            fps1PercentLow: finiteOrNull(sample.fps1PercentLow),
          });
          return next;
        });
      }
    },
    enabled,
  );

  const announceStatus = useCallback((message: string) => {
    setStatusNotice(message);
    if (noticeTimerRef.current !== null) {
      window.clearTimeout(noticeTimerRef.current);
    }
    noticeTimerRef.current = window.setTimeout(() => {
      if (mountedRef.current) {
        setStatusNotice(null);
      }
    }, 3000);
  }, []);

  const refresh = useCallback(async () => {
    await hydrateSnapshot(snapshotRef.current === null);
  }, [hydrateSnapshot]);

  const togglePaused = useCallback(() => {
    if (!enabledRef.current) return;
    if (pausedRef.current) {
      pausedRef.current = false;
      latestLiveTickRef.current = null;
      latestLiveFpsRef.current = null;
      setPaused(false);
      void hydrateSnapshot(false);
    } else {
      pausedRef.current = true;
      if (snapshotRef.current !== null) {
        hydrationSeqRef.current += 1;
      }
      latestLiveTickRef.current = null;
      latestLiveFpsRef.current = null;
      setPaused(true);
    }
  }, [hydrateSnapshot]);

  const resetSessionPeaks = useCallback(() => {
    if (!enabledRef.current) return;
    const current = snapshotRef.current;
    if (current) {
      setHistory([buildHistoryPoint(current.tick, current.fps)]);
    } else {
      setHistory([]);
    }
    announceStatus("Session history and peaks reset");
  }, [announceStatus]);

  const setSampleIntervalMs = useCallback(async (sampleIntervalMs: number) => {
    if (!enabledRef.current) return;
    const session = sessionSeqRef.current;
    const baseConfig = snapshotRef.current?.config ?? configRef.current;
    setBusyAction("interval");
    setActionError(null);
    try {
      const result = await commands.updateMonitorConfig({
        ...baseConfig,
        sampleIntervalMs,
      });
      if (
        !mountedRef.current ||
        !enabledRef.current ||
        session !== sessionSeqRef.current
      ) {
        return;
      }
      if (result.status === "ok") {
        setSnapshot((prev) =>
          prev ? { ...prev, config: result.data.monitor } : prev,
        );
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

  const toggleFpsTracking = useCallback(async (nextEnabled: boolean) => {
    if (!enabledRef.current) return;
    const session = sessionSeqRef.current;
    setBusyAction("fps");
    setActionError(null);
    try {
      const result = await commands.setFpsTracking(nextEnabled);
      if (
        !mountedRef.current ||
        !enabledRef.current ||
        session !== sessionSeqRef.current
      ) {
        return;
      }
      if (result.status === "ok") {
        setSnapshot((prev) =>
          prev
            ? {
                ...prev,
                fps: result.data,
                config: { ...prev.config, fpsEnabled: result.data.enabled },
              }
            : prev,
        );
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

  const resumeFpsTracking = useCallback(async () => {
    if (!enabledRef.current) return;
    const session = sessionSeqRef.current;
    setBusyAction("fps");
    setActionError(null);
    try {
      const result = await commands.resumeFpsTracking();
      if (
        !mountedRef.current ||
        !enabledRef.current ||
        session !== sessionSeqRef.current
      ) {
        return;
      }
      if (result.status === "ok") {
        setSnapshot((prev) => (prev ? { ...prev, fps: result.data } : prev));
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
    snapshot: enabled ? snapshot : null,
    activeConfig: enabled ? (snapshot?.config ?? config) : config,
    history: enabled ? history : [],
    paused: enabled ? paused : false,
    loading: enabled ? loading : false,
    loadError: enabled ? loadError : null,
    actionError: enabled ? actionError : null,
    busyAction: enabled ? busyAction : null,
    statusNotice: enabled ? statusNotice : null,
    clearActionError,
    announceStatus,
    refresh,
    togglePaused,
    resetSessionPeaks,
    setSampleIntervalMs,
    toggleFpsTracking,
    resumeFpsTracking,
  };
}
