import { useCallback, useEffect, useRef, useState } from "react";
import { formatTameSummary } from "@/shared/format";
import { useUndoableNotice } from "@/shared/hooks/useUndoableNotice";
import { useWindowVisibility } from "@/shared/hooks/useWindowVisibility";
import {
  commands,
  type AppError,
  type ProcessPriority,
  type ProcessesSnapshot,
  type TameResult,
} from "@/shared/ipc";

export type RefreshSpeedMs = 0 | 1000 | 2000 | 5000;
export type LivePauseMode = "live" | "manual" | "ctrl" | "editing";

export interface UseProcessesStateResult {
  snapshot: ProcessesSnapshot | null;
  snapshotVersion: number;
  loading: boolean;
  refreshing: boolean;
  loadError: AppError | null;
  pollError: AppError | null;
  actionError: AppError | null;
  actionNotice: string | null;
  noticeKey: number;
  canUndoNotice: boolean;
  undoingNotice: boolean;
  busyAction: string | null;
  refreshSpeedMs: RefreshSpeedMs;
  setRefreshSpeedMs: (speedMs: RefreshSpeedMs) => void;
  toggleLivePause: () => void;
  livePaused: boolean;
  pauseMode: LivePauseMode;
  pauseReason: string | null;
  setInteractionPaused: (paused: boolean) => void;
  refresh: () => Promise<void>;
  closeProcess: (
    pid: number,
    expectedName: string,
    expectedCreationTime: string | null,
  ) => Promise<boolean>;
  terminateProcess: (
    pid: number,
    expectedName: string,
    expectedCreationTime: string | null,
    refreshAfter?: boolean,
  ) => Promise<boolean>;
  setProcessPriority: (
    pid: number,
    expectedName: string,
    expectedCreationTime: string | null,
    priority: ProcessPriority,
  ) => Promise<boolean>;
  setProcessTamed: (
    pid: number,
    expectedName: string,
    expectedCreationTime: string | null,
    tamed: boolean,
    includeChildren: boolean,
    refreshAfter?: boolean,
  ) => Promise<TameResult | null>;
  revealProcessFolder: (pid: number) => Promise<void>;
  emitNotice: (message: string) => void;
  clearActionError: () => void;
  clearActionNotice: () => void;
  triggerUndoNotice: () => Promise<void>;
}

interface FetchSnapshotOptions {
  isInitial: boolean;
  force?: boolean;
  trackManualRefresh?: boolean;
}

export function useProcessesState(
  active: boolean,
  externalPaused = false,
  snapshotEnabled = true,
): UseProcessesStateResult {
  const [prevActive, setPrevActive] = useState(active);
  const [rawSnapshot, setRawSnapshot] = useState<ProcessesSnapshot | null>(
    null,
  );
  const [snapshotVersion, setSnapshotVersion] = useState(0);
  const [settled, setSettled] = useState(false);
  const [refreshing, setRefreshing] = useState(false);
  const [rawLoadError, setRawLoadError] = useState<AppError | null>(null);
  const [pollError, setPollError] = useState<AppError | null>(null);
  const [actionError, setActionError] = useState<AppError | null>(null);
  const [busyAction, setBusyAction] = useState<string | null>(null);
  const [refreshSpeedMs, setRefreshSpeedMsState] =
    useState<RefreshSpeedMs>(2000);
  const lastLiveSpeedRef = useRef<Exclude<RefreshSpeedMs, 0>>(2000);
  const [interactionPaused, setInteractionPaused] = useState(false);

  const setRefreshSpeedMs = useCallback((speedMs: RefreshSpeedMs) => {
    if (speedMs !== 0) {
      lastLiveSpeedRef.current = speedMs;
    }
    setRefreshSpeedMsState(speedMs);
  }, []);

  const toggleLivePause = useCallback(() => {
    setRefreshSpeedMsState((prev) =>
      prev === 0 ? lastLiveSpeedRef.current : 0,
    );
  }, []);
  const [ctrlHeld, setCtrlHeld] = useState(false);
  const windowVisible = useWindowVisibility();

  const activeRef = useRef(active);
  const sessionSeqRef = useRef(0);
  const requestSeqRef = useRef(0);
  const inFlightCountRef = useRef(0);
  const manualRefreshCountRef = useRef(0);

  // Render-time reset when module flips inactive (react-hooks/set-state-in-effect compliant).
  if (active !== prevActive) {
    setPrevActive(active);
    if (!active) {
      setRawSnapshot(null);
      setSnapshotVersion(0);
      setSettled(false);
      setRefreshing(false);
      setRawLoadError(null);
      setPollError(null);
      setActionError(null);
      setBusyAction(null);
      setInteractionPaused(false);
      setCtrlHeld(false);
    }
  }

  useEffect(() => {
    activeRef.current = active;
    if (!active) {
      sessionSeqRef.current += 1;
      requestSeqRef.current += 1;
      inFlightCountRef.current = 0;
      manualRefreshCountRef.current = 0;
      return;
    }

    return () => {
      sessionSeqRef.current += 1;
      requestSeqRef.current += 1;
      inFlightCountRef.current = 0;
      manualRefreshCountRef.current = 0;
    };
  }, [active]);

  const fetchSnapshot = useCallback(
    async ({
      isInitial,
      force = false,
      trackManualRefresh = false,
    }: FetchSnapshotOptions) => {
      if (!activeRef.current) return;
      if (!force && inFlightCountRef.current > 0) return;

      const session = sessionSeqRef.current;
      const seq = ++requestSeqRef.current;
      inFlightCountRef.current += 1;
      if (trackManualRefresh) {
        manualRefreshCountRef.current += 1;
        setRefreshing(true);
      }

      try {
        const result = await commands.getProcessesSnapshot();
        if (
          !activeRef.current ||
          session !== sessionSeqRef.current ||
          seq !== requestSeqRef.current
        ) {
          return;
        }

        if (result.status === "ok") {
          setRawSnapshot(result.data);
          setSnapshotVersion((prev) => prev + 1);
          setRawLoadError(null);
          setPollError(null);
        } else if (isInitial) {
          setRawLoadError(result.error);
        } else {
          setActionError(result.error);
        }
        setSettled(true);
      } finally {
        if (session === sessionSeqRef.current) {
          inFlightCountRef.current = Math.max(0, inFlightCountRef.current - 1);
          if (trackManualRefresh) {
            manualRefreshCountRef.current = Math.max(
              0,
              manualRefreshCountRef.current - 1,
            );
            if (activeRef.current) {
              setRefreshing(manualRefreshCountRef.current > 0);
            }
          }
        }
      }
    },
    [],
  );

  const {
    actionNotice,
    noticeKey,
    undoEntry,
    undoing: undoingNotice,
    emitNotice: emitUndoableNotice,
    triggerUndo: triggerUndoNotice,
    clearActionNotice,
  } = useUndoableNotice({
    module: "processes",
    enabled: active,
    onUndoError: setActionError,
    onAfterUndo: () => fetchSnapshot({ isInitial: false, force: true }),
  });

  const emitNotice = useCallback(
    (message: string) => {
      emitUndoableNotice(message);
    },
    [emitUndoableNotice],
  );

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

  // Initial load when module is active and snapshot polling is enabled (deferred while on File Locks tab).
  useEffect(() => {
    if (!active || !snapshotEnabled || settled) return;

    let cancelled = false;
    let completed = false;
    const session = sessionSeqRef.current;
    const seq = ++requestSeqRef.current;
    inFlightCountRef.current += 1;

    void commands
      .getProcessesSnapshot()
      .then((result) => {
        completed = true;
        if (
          cancelled ||
          session !== sessionSeqRef.current ||
          seq !== requestSeqRef.current
        ) {
          return;
        }
        if (result.status === "ok") {
          setRawSnapshot(result.data);
          setSnapshotVersion((prev) => prev + 1);
          setRawLoadError(null);
          setPollError(null);
        } else {
          setRawLoadError(result.error);
        }
        setSettled(true);
      })
      .finally(() => {
        completed = true;
        if (session === sessionSeqRef.current) {
          inFlightCountRef.current = Math.max(0, inFlightCountRef.current - 1);
        }
      });

    return () => {
      cancelled = true;
      if (!completed) {
        requestSeqRef.current += 1;
      }
    };
  }, [active, snapshotEnabled, settled]);

  const livePaused =
    refreshSpeedMs === 0 ||
    !windowVisible ||
    ctrlHeld ||
    interactionPaused ||
    externalPaused ||
    busyAction !== null;

  const pauseMode: LivePauseMode =
    refreshSpeedMs === 0
      ? "manual"
      : ctrlHeld
        ? "ctrl"
        : interactionPaused || externalPaused
          ? "editing"
          : "live";

  const pauseReason =
    pauseMode === "manual"
      ? "Paused"
      : pauseMode === "ctrl"
        ? "Frozen (Ctrl)"
        : pauseMode === "editing"
          ? "Held while editing"
          : null;

  // Non-overlapping live polling loop (waits for each snapshot before scheduling the next).
  useEffect(() => {
    if (!active || !snapshotEnabled || !settled || livePaused) return;

    let cancelled = false;
    let timerId: number | null = null;
    const session = sessionSeqRef.current;

    const tick = async () => {
      if (cancelled || session !== sessionSeqRef.current) return;
      if (inFlightCountRef.current === 0) {
        const seq = ++requestSeqRef.current;
        inFlightCountRef.current += 1;
        try {
          const result = await commands.getProcessesSnapshot();
          if (
            !cancelled &&
            session === sessionSeqRef.current &&
            seq === requestSeqRef.current
          ) {
            if (result.status === "ok") {
              setRawSnapshot(result.data);
              setRawLoadError(null);
              setPollError(null);
            } else {
              setPollError(result.error);
            }
          }
        } finally {
          if (session === sessionSeqRef.current) {
            inFlightCountRef.current = Math.max(
              0,
              inFlightCountRef.current - 1,
            );
          }
        }
      }
      if (!cancelled && session === sessionSeqRef.current) {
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
  }, [active, snapshotEnabled, settled, livePaused, refreshSpeedMs]);

  const snapshot = active ? rawSnapshot : null;
  const loadError = active ? rawLoadError : null;
  const loading =
    active &&
    snapshotEnabled &&
    snapshot === null &&
    loadError === null &&
    (!settled || refreshing);

  const refresh = useCallback(async () => {
    if (!activeRef.current || manualRefreshCountRef.current > 0) return;
    setActionError(null);
    const isInitial = rawSnapshot === null;
    if (isInitial) {
      setRawLoadError(null);
    }
    await fetchSnapshot({
      isInitial,
      force: true,
      trackManualRefresh: true,
    });
  }, [fetchSnapshot, rawSnapshot]);

  const terminateProcess = useCallback(
    async (
      pid: number,
      expectedName: string,
      expectedCreationTime: string | null,
      refreshAfter = true,
    ): Promise<boolean> => {
      if (!activeRef.current) return false;
      const session = sessionSeqRef.current;
      setBusyAction(`terminate:${pid}`);
      setActionError(null);

      try {
        const res = await commands.terminateProcess(
          pid,
          expectedName,
          expectedCreationTime,
        );
        if (!activeRef.current || session !== sessionSeqRef.current) {
          return false;
        }

        if (res.status === "error") {
          setActionError(res.error);
          return false;
        }

        emitNotice(
          `Terminated ${res.data.processName} (PID ${res.data.pid}).`,
        );
        if (refreshAfter) {
          await fetchSnapshot({ isInitial: false, force: true });
          if (!activeRef.current || session !== sessionSeqRef.current) {
            return false;
          }
        }
        return true;
      } finally {
        if (activeRef.current && session === sessionSeqRef.current) {
          setBusyAction(null);
        }
      }
    },
    [emitNotice, fetchSnapshot],
  );

  const closeProcess = useCallback(
    async (
      pid: number,
      expectedName: string,
      expectedCreationTime: string | null,
    ): Promise<boolean> => {
      if (!activeRef.current) return false;
      const session = sessionSeqRef.current;
      setBusyAction(`close:${pid}`);
      setActionError(null);

      try {
        const res = await commands.closeProcess(
          pid,
          expectedName,
          expectedCreationTime,
        );
        if (!activeRef.current || session !== sessionSeqRef.current) {
          return false;
        }
        if (res.status === "error") {
          setActionError(res.error);
          return false;
        }
        return true;
      } finally {
        if (activeRef.current && session === sessionSeqRef.current) {
          setBusyAction(null);
        }
      }
    },
    [],
  );

  const setProcessPriority = useCallback(
    async (
      pid: number,
      expectedName: string,
      expectedCreationTime: string | null,
      priority: ProcessPriority,
    ): Promise<boolean> => {
      if (!activeRef.current) return false;
      const session = sessionSeqRef.current;
      setBusyAction(`priority:${pid}`);
      setActionError(null);

      try {
        const res = await commands.setProcessPriority(
          pid,
          expectedName,
          expectedCreationTime,
          priority,
        );
        if (!activeRef.current || session !== sessionSeqRef.current) {
          return false;
        }

        if (res.status === "error") {
          setActionError(res.error);
          return false;
        }

        // Invalidate any older in-flight poll so it cannot revert the optimistic dropdown update.
        requestSeqRef.current += 1;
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
        emitUndoableNotice(
          `Updated priority for ${expectedName} (PID ${pid}).`,
          { auditAction: "process.priority" },
        );
        return true;
      } finally {
        if (activeRef.current && session === sessionSeqRef.current) {
          setBusyAction(null);
        }
      }
    },
    [emitUndoableNotice],
  );

  const setProcessTamed = useCallback(
    async (
      pid: number,
      expectedName: string,
      expectedCreationTime: string | null,
      tamed: boolean,
      includeChildren: boolean,
      refreshAfter = true,
    ): Promise<TameResult | null> => {
      if (!activeRef.current) return null;
      const session = sessionSeqRef.current;
      setBusyAction(`tame:${pid}`);
      setActionError(null);

      try {
        const res = await commands.setProcessTamed(
          pid,
          expectedName,
          expectedCreationTime,
          tamed,
          includeChildren,
        );
        if (!activeRef.current || session !== sessionSeqRef.current) {
          return null;
        }
        if (res.status === "error") {
          setActionError(res.error);
          return null;
        }

        emitUndoableNotice(
          formatTameSummary(res.data, includeChildren ? undefined : pid),
          tamed && res.data.appliedCount > 0
            ? { auditAction: "process.tame" }
            : undefined,
        );
        if (refreshAfter) {
          await fetchSnapshot({ isInitial: false, force: true });
          if (!activeRef.current || session !== sessionSeqRef.current) {
            return null;
          }
        }
        return res.data;
      } finally {
        if (activeRef.current && session === sessionSeqRef.current) {
          setBusyAction(null);
        }
      }
    },
    [emitUndoableNotice, fetchSnapshot],
  );

  const revealProcessFolder = useCallback(async (pid: number) => {
    if (!activeRef.current) return;
    const session = sessionSeqRef.current;
    setBusyAction(`reveal:${pid}`);
    setActionError(null);

    try {
      const res = await commands.revealProcessFolder(pid);
      if (!activeRef.current || session !== sessionSeqRef.current) return;
      if (res.status === "error") {
        setActionError(res.error);
      }
    } finally {
      if (activeRef.current && session === sessionSeqRef.current) {
        setBusyAction(null);
      }
    }
  }, []);

  const clearActionError = useCallback(() => setActionError(null), []);

  return {
    snapshot,
    snapshotVersion: active ? snapshotVersion : 0,
    loading,
    refreshing,
    loadError,
    pollError: active ? pollError : null,
    actionError: active ? actionError : null,
    actionNotice,
    noticeKey,
    canUndoNotice: undoEntry !== null,
    undoingNotice,
    busyAction,
    refreshSpeedMs,
    setRefreshSpeedMs,
    toggleLivePause,
    livePaused,
    pauseMode: active ? pauseMode : "live",
    pauseReason: active ? pauseReason : null,
    setInteractionPaused,
    refresh,
    terminateProcess,
    closeProcess,
    setProcessPriority,
    setProcessTamed,
    revealProcessFolder,
    emitNotice,
    clearActionError,
    clearActionNotice,
    triggerUndoNotice,
  };
}
