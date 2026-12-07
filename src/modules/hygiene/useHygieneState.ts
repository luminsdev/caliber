import { useCallback, useEffect, useState } from "react";
import {
  commands,
  type AppConfig,
  type AppError,
  type CacheScanReport,
  type CleanCachesResult,
  type HygieneConfig,
  type StartupSnapshot,
} from "@/shared/ipc";

export interface UseHygieneStateResult {
  scanReport: CacheScanReport | null;
  scanning: boolean;
  cleaning: boolean;
  lastCleanResult: CleanCachesResult | null;
  startupSnapshot: StartupSnapshot | null;
  loadingStartup: boolean;
  startupLoadError: AppError | null;
  busyEntryId: string | null;
  savingConfig: boolean;
  actionError: AppError | null;
  actionNotice: string | null;
  runDryRunScan: (
    targetIds: string[] | null,
    includeProjectArtifacts: boolean,
  ) => Promise<void>;
  cleanSelected: (
    targetIds: string[],
    artifactPaths: string[],
    permanent: boolean,
  ) => Promise<boolean>;
  updateHygieneConfig: (config: HygieneConfig) => Promise<AppConfig | null>;
  refreshStartup: () => Promise<void>;
  toggleStartupEntry: (entryId: string, enabled: boolean) => Promise<void>;
  clearActionError: () => void;
  clearActionNotice: () => void;
}

export function useHygieneState(active: boolean): UseHygieneStateResult {
  const [scanReport, setScanReport] = useState<CacheScanReport | null>(null);
  const [scanning, setScanning] = useState(false);
  const [cleaning, setCleaning] = useState(false);
  const [lastCleanResult, setLastCleanResult] =
    useState<CleanCachesResult | null>(null);

  const [rawStartup, setRawStartup] = useState<StartupSnapshot | null>(null);
  const [startupSettled, setStartupSettled] = useState(false);
  const [rawStartupError, setRawStartupError] = useState<AppError | null>(null);
  const [busyEntryId, setBusyEntryId] = useState<string | null>(null);
  const [savingConfig, setSavingConfig] = useState(false);

  const [actionError, setActionError] = useState<AppError | null>(null);
  const [actionNotice, setActionNotice] = useState<string | null>(null);

  useEffect(() => {
    if (!active) return;

    let cancelled = false;
    void commands.listStartupEntries().then((res) => {
      if (cancelled) return;
      if (res.status === "ok") {
        setRawStartup(res.data);
        setRawStartupError(null);
      } else {
        setRawStartupError(res.error);
      }
      setStartupSettled(true);
    });

    return () => {
      cancelled = true;
    };
  }, [active]);

  const startupSnapshot = active ? rawStartup : null;
  const startupLoadError = active ? rawStartupError : null;
  const loadingStartup =
    active &&
    !startupSettled &&
    startupSnapshot === null &&
    startupLoadError === null;

  const runDryRunScan = useCallback(
    async (
      targetIds: string[] | null,
      includeProjectArtifacts: boolean,
    ) => {
      if (!active) return;
      setScanning(true);
      setActionError(null);
      const res = await commands.scanHygieneCaches(
        targetIds,
        includeProjectArtifacts,
      );
      setScanning(false);
      if (res.status === "ok") {
        setScanReport(res.data);
      } else {
        setActionError(res.error);
      }
    },
    [active],
  );

  const cleanSelected = async (
    targetIds: string[],
    artifactPaths: string[],
    permanent: boolean,
  ): Promise<boolean> => {
    if (!active) return false;
    setCleaning(true);
    setActionError(null);
    setActionNotice(null);

    const res = await commands.cleanHygieneCaches(
      targetIds,
      artifactPaths,
      permanent,
    );
    setCleaning(false);
    if (res.status === "error") {
      setActionError(res.error);
      return false;
    }

    setLastCleanResult(res.data);
    const dest = res.data.permanent ? "permanently removed" : "moved to Recycle Bin";
    setActionNotice(
      `Cleanup complete: ${res.data.deletedCount} item(s) ${dest}.`,
    );

    // Refresh dry-run totals after cleanup
    const refreshed = await commands.scanHygieneCaches(
      null,
      artifactPaths.length > 0,
    );
    if (refreshed.status === "ok") {
      setScanReport(refreshed.data);
    }
    return true;
  };

  const updateHygieneConfig = async (
    config: HygieneConfig,
  ): Promise<AppConfig | null> => {
    setSavingConfig(true);
    setActionError(null);
    const res = await commands.updateHygieneConfig(config);
    setSavingConfig(false);
    if (res.status === "error") {
      setActionError(res.error);
      return null;
    }
    setActionNotice("Saved project scan settings.");
    return res.data;
  };

  const refreshStartup = async () => {
    if (!active) return;
    setActionError(null);
    const res = await commands.listStartupEntries();
    if (res.status === "ok") {
      setRawStartup(res.data);
      setRawStartupError(null);
    } else {
      setActionError(res.error);
    }
    setStartupSettled(true);
  };

  const toggleStartupEntry = async (entryId: string, enabled: boolean) => {
    setBusyEntryId(entryId);
    setActionError(null);

    const res = await commands.setStartupEntryEnabled(entryId, enabled);
    if (res.status === "error") {
      setBusyEntryId(null);
      setActionError(res.error);
      return;
    }

    setRawStartup((prev) => {
      if (!prev) return prev;
      return {
        ...prev,
        entries: prev.entries.map((entry) =>
          entry.id === entryId ? res.data : entry,
        ),
      };
    });
    setBusyEntryId(null);
    setActionNotice(
      enabled
        ? `Restored startup entry "${res.data.name}".`
        : `Disabled startup entry "${res.data.name}" (backup saved for instant restore).`,
    );
  };

  return {
    scanReport: active ? scanReport : null,
    scanning,
    cleaning,
    lastCleanResult: active ? lastCleanResult : null,
    startupSnapshot,
    loadingStartup,
    startupLoadError,
    busyEntryId,
    savingConfig,
    actionError: active ? actionError : null,
    actionNotice: active ? actionNotice : null,
    runDryRunScan,
    cleanSelected,
    updateHygieneConfig,
    refreshStartup,
    toggleStartupEntry,
    clearActionError: () => setActionError(null),
    clearActionNotice: () => setActionNotice(null),
  };
}
