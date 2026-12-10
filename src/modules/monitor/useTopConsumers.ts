import { useEffect, useRef, useState } from "react";
import { commands, type MonitorTopConsumers } from "@/shared/ipc";
import type { MonitorChannel } from "./components/ChannelStrip";

export interface TopConsumersState {
  data: MonitorTopConsumers | null;
  loading: boolean;
  unavailable: boolean;
}

const COLD_PRIME_DELAY_MS = 400;
const STEADY_POLL_DELAY_MS = 2000;
const MAX_FAST_PRIMES_PER_COLD_STRETCH = 1;

function readDocumentHidden(): boolean {
  return (
    typeof document !== "undefined" && document.visibilityState === "hidden"
  );
}

/**
 * On-demand top-consumer attribution poller for `MonitorView`.
 *
 * Strictly zero-cost when disabled, paused, hidden in tray, or viewing `GPU`/`FPS`.
 * Fires at most one fast `400ms` prime follow-up per cold `cpuReady: false` stretch
 * before backing off to the steady `2000ms` cadence, and keeps transient errors
 * isolated from `MonitorView`'s main error banner.
 */
export function useTopConsumers(
  enabled: boolean,
  paused: boolean,
  channel: MonitorChannel,
): TopConsumersState {
  const [docHidden, setDocHidden] = useState<boolean>(readDocumentHidden);
  const [prevEnabled, setPrevEnabled] = useState(enabled);
  const [data, setData] = useState<MonitorTopConsumers | null>(null);
  const [settled, setSettled] = useState(false);
  const [unavailable, setUnavailable] = useState(false);

  const dataRef = useRef<MonitorTopConsumers | null>(null);
  const channelRef = useRef<MonitorChannel>(channel);
  const fastPrimesUsedRef = useRef(0);

  if (enabled !== prevEnabled) {
    setPrevEnabled(enabled);
    if (!enabled) {
      setData(null);
      setSettled(false);
      setUnavailable(false);
    }
  }

  useEffect(() => {
    channelRef.current = channel;
  }, [channel]);

  useEffect(() => {
    dataRef.current = data;
  }, [data]);

  useEffect(() => {
    if (!enabled) {
      fastPrimesUsedRef.current = 0;
      dataRef.current = null;
    }
  }, [enabled]);

  useEffect(() => {
    if (typeof document === "undefined") return;
    const onVisibility = () => {
      setDocHidden(document.visibilityState === "hidden");
    };
    document.addEventListener("visibilitychange", onVisibility);
    return () => {
      document.removeEventListener("visibilitychange", onVisibility);
    };
  }, []);

  const isAttributionChannel = channel === "cpu" || channel === "memory";
  const shouldPoll = enabled && !paused && !docHidden && isAttributionChannel;

  useEffect(() => {
    if (!shouldPoll) {
      return;
    }

    let cancelled = false;
    let timerId: number | null = null;

    const scheduleNext = (delayMs: number) => {
      if (cancelled) return;
      timerId = window.setTimeout(() => {
        void pollOnce();
      }, delayMs);
    };

    const pollOnce = async () => {
      if (cancelled) return;
      try {
        const result = await commands.getMonitorTopConsumers();
        if (cancelled) return;

        if (result.status === "ok") {
          const next = result.data;
          dataRef.current = next;
          setData(next);
          setUnavailable(false);
          setSettled(true);

          if (next.cpuReady) {
            fastPrimesUsedRef.current = 0;
            scheduleNext(STEADY_POLL_DELAY_MS);
          } else if (
            channelRef.current === "cpu" &&
            fastPrimesUsedRef.current < MAX_FAST_PRIMES_PER_COLD_STRETCH
          ) {
            fastPrimesUsedRef.current += 1;
            scheduleNext(COLD_PRIME_DELAY_MS);
          } else {
            scheduleNext(STEADY_POLL_DELAY_MS);
          }
        } else {
          if (dataRef.current === null) {
            setUnavailable(true);
          }
          setSettled(true);
          scheduleNext(STEADY_POLL_DELAY_MS);
        }
      } catch {
        if (cancelled) return;
        if (dataRef.current === null) {
          setUnavailable(true);
        }
        setSettled(true);
        scheduleNext(STEADY_POLL_DELAY_MS);
      }
    };

    void pollOnce();

    return () => {
      cancelled = true;
      if (timerId !== null) {
        window.clearTimeout(timerId);
      }
    };
  }, [shouldPoll]);

  if (!enabled) {
    return { data: null, loading: false, unavailable: false };
  }

  return {
    data,
    loading: !settled && data === null && !unavailable,
    unavailable,
  };
}
