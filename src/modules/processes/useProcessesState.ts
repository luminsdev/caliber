import { useCallback, useEffect, useRef, useState } from "react";
import {
  commands,
  type AppError,
  type ProcessPriority,
  type ProcessesSnapshot,
} from "@/shared/ipc";

export type RefreshSpeedMs = 0 | 1000 | 2000 | 5000;

export interface UseProcessesStateResult {
  snapshot: ProcessesSnapshot | null;
  loading: boolean;
  refreshing: boolean;
  loadError: AppError | null;
  actionError: AppError | null;
  actionNotice: string | null;
  busyAction: string | null;
  refreshSpeedMs: RefreshSpeedMs;
  setRefreshSpeedMs: (speedMs: RefreshSpeedMs) => void;
  livePaused: boolean;
  pauseReason: string | null;
  setInteractionPaused: (paused: boolean) => void;
  refresh: () => Promise<void>;
  terminateProcess: (
    pid: number,
    expectedName: string,
    expectedCreationTime: string | null,
  ) => Promise<boolean>;
  setProcessPriority: (
    pid: number,
    expectedName: string,
    expectedCreationTime: string | null,
    priority: ProcessPriority,
  ) => Promise<boolean>;
  revealProcessFolder: (pid: number) => Promise<void>;
  clearActionError: () => void;
  clearActionNotice: () => void;
}

export function useProcessesState(
  active: boolean,
  externalPaused = false,
): UseProcessesStateResult {
  const [rawSnapshot, setRawSnapshot] = useState<ProcessesSnapshot | null>(
    null,
  );
  const [settled, setSettled] = useState(false);
  const [refreshing, setRefreshing] = useState(false);
  const [rawLoadError, setRawLoadError] = useState<AppError | null>(null);
  const [actionError, setActionError] = useState<AppError | null>(null);
  const [actionNotice, setActionNotice] = useState<string | null>(null);
  const [busyAction, setBusyAction] = useState<string | null>(null);
  const [refreshSpeedMs, setRefreshSpeedMs] = useState<RefreshSpeedMs>(2000);
  const [interactionPaused, setInteractionPaused] = useState(false);
  const [ctrlHeld, setCtrlHeld] = useState(false);
  const [docHidden, setDocHidden] = useState(
    typeof document !== "undefined" && document.visibilityState === "hidden",
  );
  const inFlightRef = useRef(false);

  const fetchSnapshot = useCallback(async (isInitial: boolean) => {
    if (inFlightRef.current) return;
    inFlightRef.current = true;
    if (!isInitial) {
      setRefreshing(true);
    }

    try {
      const result = await commands.getProcessesSnapshot();
      if (result.status === "ok") {
        setRawSnapshot(result.data);
        setRawLoadError(null);
      } else if (isInitial) {
        setRawLoadError(result.error);
      } else {
        setActionError(result.error);
      }
      setSettled(true);
    } finally {
      inFlightRef.current = false;
      setRefreshing(false);
    }
  }, []);

  // Track window/tab visibility so polling stops completely when minimized to tray.
  useEffect(() => {
    if (typeof document === "undefined") return;
    const onVisibility = () => {
      setDocHidden(document.visibilityState === "hidden");
    };
    document.addEventListener("visibilitychange", onVisibility);
    return () => document.removeEventListener("visibilitychange", onVisibility);
  }, []);

  // Task Manager convention: holding Ctrl freezes the live list for safe inspection.
  useEffect(() => {
    if (!active || typeof window === "undefined") return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Control") {
        setCtrlHeld(true);
      }
    };
    const onKeyUp = (event: KeyboardEvent) => {
      if (event.key === "Control") {
        setCtrlHeld(false);
      }
    };
    const onBlur = () => setCtrlHeld(false);

    window.addEventListener("keydown", onKeyDown);
    window.addEventListener("keyup", onKeyUp);
    window.addEventListener("blur", onBlur);
    return () => {
      window.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("keyup", onKeyUp);
      window.removeEventListener("blur", onBlur);
    };
  }, [active]);

  // Initial load when module becomes active.
  useEffect(() => {
    if (!active) return;

    let cancelled = false;
    void commands.getProcessesSnapshot().then((result) => {
      if (cancelled) return;
      if (result.status === "ok") {
        setRawSnapshot(result.data);
        setRawLoadError(null);
      } else {
        setRawLoadError(result.error);
      }
      setSettled(true);
    });

    return () => {
      cancelled = true;
    };
  }, [active]);

  const livePaused =
    refreshSpeedMs === 0 ||
    docHidden ||
    ctrlHeld ||
    interactionPaused ||
    externalPaused ||
    busyAction !== null;

  const pauseReason =
    refreshSpeedMs === 0
      ? null
      : ctrlHeld
        ? "Frozen (Ctrl)"
        : interactionPaused
          ? "Paused on hover"
          : externalPaused
            ? "Paused"
            : null;

  // Non-overlapping live polling loop (waits for each snapshot before scheduling the next).
  useEffect(() => {
    if (!active || !settled || livePaused) return;

    let cancelled = false;
    let timerId: number | null = null;

    const tick = async () => {
      if (cancelled) return;
      if (!inFlightRef.current) {
        inFlightRef.current = true;
        try {
          const result = await commands.getProcessesSnapshot();
          if (!cancelled && result.status === "ok") {
            setRawSnapshot(result.data);
          }
        } finally {
          inFlightRef.current = false;
        }
      }
      if (!cancelled) {
        timerId = window.setTimeout(() => {
          void tick();
        }, refreshSpeedMs);
      }
    };

    timerId = window.setTimeout(() => {
      void tick();
    }, refreshSpeedMs);

    return () => {
      cancelled = true;
      if (timerId !== null) {
        window.clearTimeout(timerId);
      }
    };
  }, [active, settled, livePaused, refreshSpeedMs]);

  const snapshot = active ? rawSnapshot : null;
  const loadError = active ? rawLoadError : null;
  const loading = active && !settled && snapshot === null && loadError === null;

  const refresh = async () => {
    if (!active) return;
    setActionError(null);
    await fetchSnapshot(snapshot === null);
  };

  const terminateProcess = async (
    pid: number,
    expectedName: string,
    expectedCreationTime: string | null,
  ): Promise<boolean> => {
    setBusyAction(`terminate:${pid}`);
    setActionError(null);

    const res = await commands.terminateProcess(
      pid,
      expectedName,
      expectedCreationTime,
    );
    setBusyAction(null);
    if (res.status === "error") {
      setActionError(res.error);
      return false;
    }

    setActionNotice(
      `Terminated ${res.data.processName} (PID ${res.data.pid}).`,
    );
    await fetchSnapshot(false);
    return true;
  };

  const setProcessPriority = async (
    pid: number,
    expectedName: string,
    expectedCreationTime: string | null,
    priority: ProcessPriority,
  ): Promise<boolean> => {
    setBusyAction(`priority:${pid}`);
    setActionError(null);

    const res = await commands.setProcessPriority(
      pid,
      expectedName,
      expectedCreationTime,
      priority,
    );
    setBusyAction(null);
    if (res.status === "error") {
      setActionError(res.error);
      return false;
    }

    setRawSnapshot((prev) => {
      if (!prev) return prev;
      return {
        ...prev,
        processes: prev.processes.map((proc) =>
          proc.pid === pid && proc.creationTime === expectedCreationTime
            ? { ...proc, priority }
            : proc,
        ),
      };
    });
    setActionNotice(`Updated priority for ${expectedName} (PID ${pid}).`);
    return true;
  };

  const revealProcessFolder = async (pid: number) => {
    setBusyAction(`reveal:${pid}`);
    setActionError(null);
    const res = await commands.revealProcessFolder(pid);
    setBusyAction(null);
    if (res.status === "error") {
      setActionError(res.error);
    }
  };

  return {
    snapshot,
    loading,
    refreshing,
    loadError,
    actionError: active ? actionError : null,
    actionNotice: active ? actionNotice : null,
    busyAction,
    refreshSpeedMs,
    setRefreshSpeedMs,
    livePaused,
    pauseReason: active ? pauseReason : null,
    setInteractionPaused,
    refresh,
    terminateProcess,
    setProcessPriority,
    revealProcessFolder,
    clearActionError: () => setActionError(null),
    clearActionNotice: () => setActionNotice(null),
  };
}
