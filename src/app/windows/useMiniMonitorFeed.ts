import { useCallback, useEffect, useRef, useState } from "react";
import {
  commands,
  events,
  type AppBootstrap,
  type FpsSnapshot,
  type ModuleHealth,
  type MonitorTelemetryTick,
} from "@/shared/ipc";
import { useTauriEvent } from "@/shared/hooks/useTauriEvent";

export interface UseMiniMonitorFeedResult {
  enabled: boolean;
  health: ModuleHealth;
  tick: MonitorTelemetryTick | null;
  fps: FpsSnapshot | null;
  applyBootstrap: (boot: AppBootstrap) => void;
  applyHealthEvent: (health: ModuleHealth) => void;
  applyConfigEnabled: (enabled: boolean) => void;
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

export function useMiniMonitorFeed(): UseMiniMonitorFeedResult {
  const [enabled, setEnabled] = useState(false);
  const [health, setHealth] = useState<ModuleHealth>({ state: "disabled" });
  const [tick, setTick] = useState<MonitorTelemetryTick | null>(null);
  const [fps, setFps] = useState<FpsSnapshot | null>(null);

  const mountedRef = useRef(true);
  const enabledRef = useRef(false);
  const sessionSeqRef = useRef(0);
  const hydrationSeqRef = useRef(0);
  const liveTickSeqRef = useRef(0);
  const liveFpsSeqRef = useRef(0);
  const latestLiveTickRef = useRef<MonitorTelemetryTick | null>(null);
  const latestLiveFpsRef = useRef<FpsSnapshot | null>(null);
  const liveLifecycleArrivedRef = useRef(false);
  const liveHealthArrivedRef = useRef(false);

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
      !enabledRef.current ||
      session !== sessionSeqRef.current ||
      hydrationSeq !== hydrationSeqRef.current
    ) {
      return;
    }

    if (result.status === "error") {
      if (result.error.code === "module_disabled") {
        enabledRef.current = false;
        setEnabled(false);
        setHealth({ state: "disabled" });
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
    if (!enabledRef.current) return;
    liveTickSeqRef.current += 1;
    latestLiveTickRef.current = payload.tick;
    setTick(payload.tick);
  });

  useTauriEvent(events.monitorFpsEvent, (payload) => {
    if (!enabledRef.current) return;
    liveFpsSeqRef.current += 1;
    latestLiveFpsRef.current = payload.fps;
    setFps(payload.fps);
  });

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      sessionSeqRef.current += 1;
      hydrationSeqRef.current += 1;
    };
  }, []);

  const applyBootstrap = useCallback(
    (boot: AppBootstrap) => {
      if (!mountedRef.current) return;
      const monitorMod = boot.modules.find((m) => m.id === "monitor");
      if (liveLifecycleArrivedRef.current) {
        if (
          !liveHealthArrivedRef.current &&
          monitorMod &&
          monitorMod.health.state !== "disabled"
        ) {
          setHealth(monitorMod.health);
        }
        return;
      }

      const nextEnabled = monitorMod
        ? monitorMod.enabled && monitorMod.health.state !== "disabled"
        : boot.config.modules.monitor;
      const nextHealth: ModuleHealth =
        monitorMod?.health ??
        (nextEnabled ? { state: "running" } : { state: "disabled" });

      enabledRef.current = nextEnabled;
      setEnabled(nextEnabled);
      setHealth(nextHealth);

      if (nextEnabled) {
        void hydrateSnapshot();
      } else {
        clearTelemetry();
      }
    },
    [clearTelemetry, hydrateSnapshot],
  );

  const applyHealthEvent = useCallback(
    (nextHealth: ModuleHealth) => {
      if (!mountedRef.current) return;
      liveLifecycleArrivedRef.current = true;
      liveHealthArrivedRef.current = true;
      setHealth(nextHealth);

      if (nextHealth.state === "disabled") {
        enabledRef.current = false;
        setEnabled(false);
        clearTelemetry();
        return;
      }

      const wasDisabled = !enabledRef.current;
      enabledRef.current = true;
      setEnabled(true);
      if (wasDisabled) {
        void hydrateSnapshot();
      }
    },
    [clearTelemetry, hydrateSnapshot],
  );

  const applyConfigEnabled = useCallback(
    (nextEnabled: boolean) => {
      if (!mountedRef.current) return;
      liveLifecycleArrivedRef.current = true;

      if (!nextEnabled) {
        liveHealthArrivedRef.current = true;
        enabledRef.current = false;
        setEnabled(false);
        setHealth({ state: "disabled" });
        clearTelemetry();
        return;
      }

      const wasDisabled = !enabledRef.current;
      enabledRef.current = true;
      setEnabled(true);
      setHealth((prev) =>
        prev.state === "disabled" ? { state: "running" } : prev,
      );
      if (wasDisabled) {
        void hydrateSnapshot();
      }
    },
    [clearTelemetry, hydrateSnapshot],
  );

  return {
    enabled,
    health,
    tick,
    fps,
    applyBootstrap,
    applyHealthEvent,
    applyConfigEnabled,
  };
}
