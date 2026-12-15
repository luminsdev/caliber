import { useCallback, useEffect, useRef, useState } from "react";
import {
  commands,
  events,
  type AppBootstrap,
  type BatteryTelemetry,
  type ModuleHealth,
} from "@/shared/ipc";
import { useTauriEvent } from "@/shared/hooks/useTauriEvent";

const POWER_POLL_INTERVAL_MS = 3000;

export interface UseMiniPowerFeedResult {
  enabled: boolean;
  battery: BatteryTelemetry | null;
  applyBootstrap: (boot: AppBootstrap) => void;
  applyHealthEvent: (health: ModuleHealth) => void;
  applyConfigEnabled: (enabled: boolean) => void;
  stopPolling: () => void;
}

export function useMiniPowerFeed(windowVisible: boolean): UseMiniPowerFeedResult {
  const [enabled, setEnabled] = useState(false);
  const [battery, setBattery] = useState<BatteryTelemetry | null>(null);

  const mountedRef = useRef(true);
  const enabledRef = useRef(false);
  const windowVisibleRef = useRef(windowVisible);
  const lifecycleArrivedRef = useRef(false);
  const sessionSeqRef = useRef(0);
  const telemetrySeqRef = useRef(0);
  const pollInFlightRef = useRef(false);
  const pollTokenRef = useRef(0);
  const desktopNoBatteryRef = useRef(false);
  const pollTimerRef = useRef<number | null>(null);

  useEffect(() => {
    windowVisibleRef.current = windowVisible;
  }, [windowVisible]);

  const stopPolling = useCallback(() => {
    if (pollTimerRef.current !== null) {
      window.clearInterval(pollTimerRef.current);
      pollTimerRef.current = null;
    }
  }, []);

  const clearTelemetry = useCallback(() => {
    stopPolling();
    sessionSeqRef.current += 1;
    telemetrySeqRef.current += 1;
    pollTokenRef.current += 1;
    pollInFlightRef.current = false;
    desktopNoBatteryRef.current = false;
    setBattery(null);
  }, [stopPolling]);

  const pollPowerTelemetry = useCallback(async () => {
    if (
      !mountedRef.current ||
      !enabledRef.current ||
      document.visibilityState !== "visible" ||
      !windowVisibleRef.current ||
      pollInFlightRef.current ||
      desktopNoBatteryRef.current
    ) {
      return;
    }

    const session = sessionSeqRef.current;
    const seq = ++telemetrySeqRef.current;
    const token = ++pollTokenRef.current;
    pollInFlightRef.current = true;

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

      if (result.status === "error") {
        if (result.error.code === "module_disabled") {
          enabledRef.current = false;
          setEnabled(false);
          clearTelemetry();
        }
        return;
      }

      const nextBattery = result.data.battery;
      setBattery(nextBattery);
      if (nextBattery.availability === "not_present") {
        desktopNoBatteryRef.current = true;
        stopPolling();
      }
    } finally {
      if (pollTokenRef.current === token) {
        pollInFlightRef.current = false;
      }
    }
  }, [clearTelemetry, stopPolling]);

  const startPolling = useCallback(() => {
    stopPolling();
    if (
      !enabledRef.current ||
      desktopNoBatteryRef.current ||
      document.visibilityState !== "visible" ||
      !windowVisibleRef.current
    ) {
      return;
    }
    pollTimerRef.current = window.setInterval(() => {
      void pollPowerTelemetry();
    }, POWER_POLL_INTERVAL_MS);
  }, [pollPowerTelemetry, stopPolling]);

  useTauriEvent(events.powerStateEvent, (payload) => {
    if (!enabledRef.current) return;
    telemetrySeqRef.current += 1;
    const nextBattery = payload.snapshot.battery;
    setBattery(nextBattery);
    if (nextBattery.availability === "not_present") {
      desktopNoBatteryRef.current = true;
      stopPolling();
    } else if (desktopNoBatteryRef.current) {
      desktopNoBatteryRef.current = false;
      startPolling();
    }
  });

  useEffect(() => {
    if (!enabled || !windowVisible) {
      stopPolling();
      return;
    }

    desktopNoBatteryRef.current = false;
    void pollPowerTelemetry();
    startPolling();

    return () => {
      stopPolling();
    };
  }, [enabled, windowVisible, pollPowerTelemetry, startPolling, stopPolling]);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      sessionSeqRef.current += 1;
      stopPolling();
    };
  }, [stopPolling]);

  const applyBootstrap = useCallback(
    (boot: AppBootstrap) => {
      if (!mountedRef.current || lifecycleArrivedRef.current) return;
      const powerMod = boot.modules.find((m) => m.id === "power");
      const nextEnabled = powerMod
        ? powerMod.enabled && powerMod.health.state !== "disabled"
        : boot.config.modules.power;
      enabledRef.current = nextEnabled;
      setEnabled(nextEnabled);
      if (!nextEnabled) {
        clearTelemetry();
      }
    },
    [clearTelemetry],
  );

  const applyHealthEvent = useCallback(
    (health: ModuleHealth) => {
      if (!mountedRef.current) return;
      lifecycleArrivedRef.current = true;
      if (health.state === "disabled") {
        enabledRef.current = false;
        setEnabled(false);
        clearTelemetry();
      } else {
        enabledRef.current = true;
        desktopNoBatteryRef.current = false;
        setEnabled(true);
      }
    },
    [clearTelemetry],
  );

  const applyConfigEnabled = useCallback(
    (nextEnabled: boolean) => {
      if (!mountedRef.current) return;
      lifecycleArrivedRef.current = true;
      if (!nextEnabled) {
        enabledRef.current = false;
        setEnabled(false);
        clearTelemetry();
      } else if (!enabledRef.current) {
        enabledRef.current = true;
        desktopNoBatteryRef.current = false;
        setEnabled(true);
      }
    },
    [clearTelemetry],
  );

  return {
    enabled,
    battery,
    applyBootstrap,
    applyHealthEvent,
    applyConfigEnabled,
    stopPolling,
  };
}
