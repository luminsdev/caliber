import { useCallback, useEffect, useRef, useState } from "react";
import {
  commands,
  events,
  type AppError,
  type MonitorConfig,
  type MonitorSnapshot,
  type MonitorTelemetryTick,
} from "@/shared/ipc";
import { useTauriEvent } from "@/shared/hooks/useTauriEvent";

const HISTORY_LIMIT = 60;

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

function appendMetricPoint(
  prev: readonly number[],
  value: number | null | undefined,
): number[] {
  if (value == null || !Number.isFinite(value)) {
    return prev.slice();
  }
  const clamped = Math.min(100, Math.max(0, value));
  const next = prev.length >= HISTORY_LIMIT ? prev.slice(1) : prev.slice();
  next.push(clamped);
  return next;
}

export interface UseMonitorStateResult {
  snapshot: MonitorSnapshot | null;
  activeConfig: MonitorConfig;
  cpuHistory: readonly number[];
  ramHistory: readonly number[];
  gpuHistory: readonly number[];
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
  const [cpuHistory, setCpuHistory] = useState<number[]>([]);
  const [ramHistory, setRamHistory] = useState<number[]>([]);
  const [gpuHistory, setGpuHistory] = useState<number[]>([]);
  const [paused, setPaused] = useState(false);
  const [loading, setLoading] = useState(enabled);
  const [loadError, setLoadError] = useState<AppError | null>(null);
  const [actionError, setActionError] = useState<AppError | null>(null);
  const [busyAction, setBusyAction] = useState<string | null>(null);
  const [statusNotice, setStatusNotice] = useState<string | null>(null);

  // Reset cached telemetry, sparkline history, and paused state synchronously
  // when Monitor flips disabled <-> enabled so re-enable always starts clean.
  if (enabled !== prevEnabled) {
    setPrevEnabled(enabled);
    setPrevConfig(config);
    setSnapshot(null);
    setCpuHistory([]);
    setRamHistory([]);
    setGpuHistory([]);
    setPaused(false);
    setLoading(enabled);
    setLoadError(null);
    setActionError(null);
    setBusyAction(null);
    setStatusNotice(null);
  } else if (!sameMonitorConfig(config, prevConfig)) {
    setPrevConfig(config);
    setSnapshot((prev) => (prev ? { ...prev, config } : prev));
  }

  const mountedRef = useRef(true);
  const enabledRef = useRef(enabled);
  const pausedRef = useRef(paused);
  const sessionSeqRef = useRef(0);
  const seqRef = useRef(0);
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
      seqRef.current += 1;
      return;
    }

    return () => {
      sessionSeqRef.current += 1;
      seqRef.current += 1;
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

  const recordTickHistory = useCallback((tick: MonitorTelemetryTick) => {
    setCpuHistory((prev) => appendMetricPoint(prev, tick.cpu.usagePercent));
    setRamHistory((prev) => appendMetricPoint(prev, tick.ram.usagePercent));
    setGpuHistory((prev) =>
      tick.gpu ? appendMetricPoint(prev, tick.gpu.usagePercent) : prev,
    );
  }, []);

  const hydrateSnapshot = useCallback(
    async (isInitial: boolean) => {
      if (!enabledRef.current) return;
      const session = sessionSeqRef.current;
      const seq = ++seqRef.current;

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
          seq !== seqRef.current
        ) {
          return;
        }

        if (result.status === "ok") {
          setSnapshot(result.data);
          setLoadError(null);
          recordTickHistory(result.data.tick);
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
          seq === seqRef.current
        ) {
          setLoading(false);
        }
      }
    },
    [recordTickHistory],
  );

  useEffect(() => {
    if (!enabled) {
      return;
    }

    let cancelled = false;
    const session = sessionSeqRef.current;
    const seq = ++seqRef.current;

    const hydrate = async () => {
      const result = await commands.getMonitorSnapshot();
      if (
        cancelled ||
        !mountedRef.current ||
        !enabledRef.current ||
        session !== sessionSeqRef.current ||
        seq !== seqRef.current
      ) {
        return;
      }

      if (result.status === "ok") {
        setSnapshot(result.data);
        setLoadError(null);
        recordTickHistory(result.data.tick);
      } else {
        setLoadError(result.error);
      }
      setLoading(false);
    };

    void hydrate();

    return () => {
      cancelled = true;
    };
  }, [enabled, recordTickHistory]);

  useTauriEvent(
    events.monitorTelemetryEvent,
    (payload) => {
      if (!enabledRef.current || pausedRef.current) return;
      seqRef.current += 1;
      setSnapshot((prev) => (prev ? { ...prev, tick: payload.tick } : prev));
      recordTickHistory(payload.tick);
      setLoadError(null);
      setLoading(false);
    },
    enabled,
  );

  useTauriEvent(
    events.monitorFpsEvent,
    (payload) => {
      if (!enabledRef.current || pausedRef.current) return;
      setSnapshot((prev) => (prev ? { ...prev, fps: payload.fps } : prev));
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
      setPaused(false);
      void hydrateSnapshot(false);
    } else {
      pausedRef.current = true;
      setPaused(true);
    }
  }, [hydrateSnapshot]);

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
    cpuHistory: enabled ? cpuHistory : [],
    ramHistory: enabled ? ramHistory : [],
    gpuHistory: enabled ? gpuHistory : [],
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
    setSampleIntervalMs,
    toggleFpsTracking,
    resumeFpsTracking,
  };
}
