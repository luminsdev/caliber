import { useEffect, useState } from "react";
import {
  commands,
  type AppError,
  type ProcessPriority,
  type ProcessesSnapshot,
} from "@/shared/ipc";

export interface UseProcessesStateResult {
  snapshot: ProcessesSnapshot | null;
  loading: boolean;
  refreshing: boolean;
  loadError: AppError | null;
  actionError: AppError | null;
  actionNotice: string | null;
  busyAction: string | null;
  autoRefresh: boolean;
  setAutoRefresh: (enabled: boolean) => void;
  refresh: () => Promise<void>;
  terminateProcess: (pid: number, expectedName: string) => Promise<boolean>;
  setProcessPriority: (
    pid: number,
    expectedName: string,
    priority: ProcessPriority,
  ) => Promise<boolean>;
  revealProcessFolder: (pid: number) => Promise<void>;
  clearActionError: () => void;
  clearActionNotice: () => void;
}

export function useProcessesState(active: boolean): UseProcessesStateResult {
  const [rawSnapshot, setRawSnapshot] = useState<ProcessesSnapshot | null>(
    null,
  );
  const [settled, setSettled] = useState(false);
  const [refreshing, setRefreshing] = useState(false);
  const [rawLoadError, setRawLoadError] = useState<AppError | null>(null);
  const [actionError, setActionError] = useState<AppError | null>(null);
  const [actionNotice, setActionNotice] = useState<string | null>(null);
  const [busyAction, setBusyAction] = useState<string | null>(null);
  const [rawAutoRefresh, setRawAutoRefresh] = useState(false);

  const fetchSnapshot = async (isInitial: boolean) => {
    if (!isInitial) {
      setRefreshing(true);
    }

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
    setRefreshing(false);
  };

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

  useEffect(() => {
    if (!active || !rawAutoRefresh) return;
    const timer = window.setInterval(() => {
      void commands.getProcessesSnapshot().then((result) => {
        if (result.status === "ok") {
          setRawSnapshot(result.data);
        }
      });
    }, 3000);
    return () => window.clearInterval(timer);
  }, [active, rawAutoRefresh]);

  const snapshot = active ? rawSnapshot : null;
  const loadError = active ? rawLoadError : null;
  const loading = active && !settled && snapshot === null && loadError === null;
  const autoRefresh = active && rawAutoRefresh;

  const refresh = async () => {
    if (!active) return;
    setActionError(null);
    await fetchSnapshot(snapshot === null);
  };

  const terminateProcess = async (
    pid: number,
    expectedName: string,
  ): Promise<boolean> => {
    setBusyAction(`terminate:${pid}`);
    setActionError(null);
    setActionNotice(null);

    const res = await commands.terminateProcess(pid, expectedName);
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
    priority: ProcessPriority,
  ): Promise<boolean> => {
    setBusyAction(`priority:${pid}`);
    setActionError(null);
    setActionNotice(null);

    const res = await commands.setProcessPriority(pid, expectedName, priority);
    setBusyAction(null);
    if (res.status === "error") {
      setActionError(res.error);
      return false;
    }

    setActionNotice(`Updated priority for ${expectedName} (PID ${pid}).`);
    await fetchSnapshot(false);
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
    autoRefresh,
    setAutoRefresh: setRawAutoRefresh,
    refresh,
    terminateProcess,
    setProcessPriority,
    revealProcessFolder,
    clearActionError: () => setActionError(null),
    clearActionNotice: () => setActionNotice(null),
  };
}
