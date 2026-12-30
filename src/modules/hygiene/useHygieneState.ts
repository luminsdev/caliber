import { useCallback, useEffect, useRef, useState } from "react";
import { formatBytes } from "@/shared/format";
import { useUndoableNotice } from "@/shared/hooks/useUndoableNotice";
import {
  commands,
  type AppConfig,
  type AppError,
  type CacheScanOptions,
  type CacheScanReport,
  type CleanCachesResult,
  type DriveStorageOverview,
  type HygieneConfig,
  type StartupBootTaxSnapshot,
  type StartupSnapshot,
} from "@/shared/ipc";
import { markItemsCleaned, mergeScanReport } from "./scanReport";

const BOOT_TAX_CPU_PRIME_MS = 400;

/**
 * `replace` shows only what the new scan returned. `merge` updates what the scan covered and keeps
 * the rest of the current report.
 */
export type ScanMode = "replace" | "merge";

export interface HygieneCacheState {
  storageOverview: DriveStorageOverview | null;
  scanReport: CacheScanReport | null;
  lastCleanResult: CleanCachesResult | null;
  lastIncludeProjects: boolean;
  lastIncludeSpaceRadar: boolean;
}

export const EMPTY_HYGIENE_CACHE_STATE: HygieneCacheState = {
  storageOverview: null,
  scanReport: null,
  lastCleanResult: null,
  lastIncludeProjects: false,
  lastIncludeSpaceRadar: false,
};

export interface UseHygieneStateOptions {
  persistedCacheState?: HygieneCacheState;
  onCacheStateChange?: (next: HygieneCacheState) => void;
}

export interface UseHygieneStateResult {
  storageOverview: DriveStorageOverview | null;
  loadingOverview: boolean;
  overviewError: string | null;
  scanReport: CacheScanReport | null;
  lastIncludeProjects: boolean;
  lastIncludeSpaceRadar: boolean;
  scanning: boolean;
  cleaning: boolean;
  lastCleanResult: CleanCachesResult | null;
  startupSnapshot: StartupSnapshot | null;
  loadingStartup: boolean;
  refreshingStartup: boolean;
  startupLoadError: AppError | null;
  bootTax: StartupBootTaxSnapshot | null;
  loadingBootTax: boolean;
  bootTaxError: AppError | null;
  busyEntryId: string | null;
  savingConfig: boolean;
  actionError: AppError | null;
  actionNotice: string | null;
  noticeKey: number;
  canUndoNotice: boolean;
  undoingNotice: boolean;
  refreshStorageOverview: () => Promise<void>;
  runDryRunScan: (options: CacheScanOptions, mode?: ScanMode) => Promise<void>;
  cleanSelected: (
    targetIds: string[],
    artifactPaths: string[],
    permanent: boolean,
  ) => Promise<boolean>;
  revealPath: (path: string) => Promise<void>;
  openRecycleBin: () => Promise<void>;
  openWindowsStartupSettings: () => Promise<void>;
  updateHygieneConfig: (config: HygieneConfig) => Promise<AppConfig | null>;
  refreshStartup: () => Promise<void>;
  toggleStartupEntry: (entryId: string, enabled: boolean) => Promise<void>;
  clearActionError: () => void;
  clearActionNotice: () => void;
  triggerUndoNotice: () => Promise<void>;
}

export function useHygieneState(
  active: boolean,
  startupTabActive: boolean,
  options?: UseHygieneStateOptions,
): UseHygieneStateResult {
  const persistedCacheState = options?.persistedCacheState;
  const onCacheStateChange = options?.onCacheStateChange;

  const [prevActive, setPrevActive] = useState(active);
  const [localCacheState, setLocalCacheState] = useState<HygieneCacheState>(
    () => persistedCacheState ?? EMPTY_HYGIENE_CACHE_STATE,
  );
  const [overviewSettled, setOverviewSettled] = useState(false);
  const [loadingOverviewManual, setLoadingOverviewManual] = useState(false);
  const [rawOverviewError, setRawOverviewError] = useState<string | null>(null);
  const [scanning, setScanning] = useState(false);
  const [cleaning, setCleaning] = useState(false);

  const [rawStartup, setRawStartup] = useState<StartupSnapshot | null>(null);
  const [startupSettled, setStartupSettled] = useState(false);
  const [refreshingStartup, setRefreshingStartup] = useState(false);
  const [rawStartupError, setRawStartupError] = useState<AppError | null>(null);
  const [rawBootTax, setRawBootTax] = useState<StartupBootTaxSnapshot | null>(
    null,
  );
  const [bootTaxSettled, setBootTaxSettled] = useState(false);
  const [rawBootTaxError, setRawBootTaxError] = useState<AppError | null>(null);
  const [busyEntryId, setBusyEntryId] = useState<string | null>(null);
  const [savingConfig, setSavingConfig] = useState(false);

  const [actionError, setActionError] = useState<AppError | null>(null);

  // Render-time reset when module flips inactive (react-hooks/set-state-in-effect compliant).
  if (active !== prevActive) {
    setPrevActive(active);
    if (!active) {
      setLocalCacheState(EMPTY_HYGIENE_CACHE_STATE);
      setOverviewSettled(false);
      setLoadingOverviewManual(false);
      setRawOverviewError(null);
      setScanning(false);
      setCleaning(false);
      setRawStartup(null);
      setStartupSettled(false);
      setRefreshingStartup(false);
      setRawStartupError(null);
      setRawBootTax(null);
      setBootTaxSettled(false);
      setRawBootTaxError(null);
      setBusyEntryId(null);
      setSavingConfig(false);
      setActionError(null);
    }
  }

  const cacheState = persistedCacheState ?? localCacheState;

  const mountedRef = useRef(true);
  const activeRef = useRef(active);
  const startupTabActiveRef = useRef(startupTabActive);
  const sessionSeqRef = useRef(0);
  const cacheStateRef = useRef(cacheState);
  const onCacheStateChangeRef = useRef(onCacheStateChange);
  const rawStartupRef = useRef(rawStartup);
  const rawBootTaxRef = useRef(rawBootTax);
  const refreshStartupRef = useRef<(() => Promise<void>) | null>(null);
  const overviewSeqRef = useRef(0);
  const overviewFetchedRef = useRef(false);
  const overviewSettledRef = useRef(false);
  const scanSeqRef = useRef(0);
  // Scans whose result may still be applied. A `replace` scan supersedes every older one.
  const liveScansRef = useRef(new Map<number, CacheScanOptions>());
  const startupSeqRef = useRef(0);
  const startupFetchedRef = useRef(false);
  const startupSettledRef = useRef(false);
  const bootTaxSeqRef = useRef(0);
  const bootTaxPrimeTimerRef = useRef<ReturnType<typeof setTimeout> | null>(
    null,
  );

  const clearBootTaxTimer = useCallback(() => {
    if (bootTaxPrimeTimerRef.current !== null) {
      clearTimeout(bootTaxPrimeTimerRef.current);
      bootTaxPrimeTimerRef.current = null;
    }
  }, []);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      clearBootTaxTimer();
    };
  }, [clearBootTaxTimer]);

  useEffect(() => {
    activeRef.current = active;
    if (!active) {
      clearBootTaxTimer();
      sessionSeqRef.current += 1;
      overviewSeqRef.current += 1;
      overviewFetchedRef.current = false;
      overviewSettledRef.current = false;
      liveScansRef.current.clear();
      startupSeqRef.current += 1;
      startupFetchedRef.current = false;
      startupSettledRef.current = false;
      bootTaxSeqRef.current += 1;
      return;
    }

    // Live scans are not cleared here: StrictMode runs this cleanup right after mounting, which
    // would drop a deep-link scan that has just started. `mountedRef` covers a real unmount.

    return () => {
      clearBootTaxTimer();
      sessionSeqRef.current += 1;
      overviewSeqRef.current += 1;
      overviewFetchedRef.current = false;
      overviewSettledRef.current = false;
      startupSeqRef.current += 1;
      startupFetchedRef.current = false;
      startupSettledRef.current = false;
      bootTaxSeqRef.current += 1;
    };
  }, [active, clearBootTaxTimer]);

  useEffect(() => {
    startupTabActiveRef.current = startupTabActive;
    if (!startupTabActive) {
      clearBootTaxTimer();
      bootTaxSeqRef.current += 1;
    }
  }, [startupTabActive, clearBootTaxTimer]);

  useEffect(() => {
    cacheStateRef.current = cacheState;
  }, [cacheState]);

  useEffect(() => {
    onCacheStateChangeRef.current = onCacheStateChange;
  }, [onCacheStateChange]);

  useEffect(() => {
    rawStartupRef.current = rawStartup;
  }, [rawStartup]);

  useEffect(() => {
    rawBootTaxRef.current = rawBootTax;
  }, [rawBootTax]);

  const {
    actionNotice,
    noticeKey,
    undoEntry,
    undoing: undoingNotice,
    emitNotice,
    triggerUndo: triggerUndoNotice,
    clearActionNotice,
  } = useUndoableNotice({
    module: "hygiene",
    enabled: active,
    onUndoError: setActionError,
    onAfterUndo: async () => {
      await refreshStartupRef.current?.();
    },
  });

  const triggerBootTaxMeasurement = useCallback(() => {
    if (!activeRef.current || !startupTabActiveRef.current) return;
    clearBootTaxTimer();
    const session = sessionSeqRef.current;
    const seq = ++bootTaxSeqRef.current;
    setRawBootTaxError(null);
    if (rawBootTaxRef.current === null) {
      setBootTaxSettled(false);
    }

    const runSample = (allowPrimeFollowup: boolean) => {
      void commands.getStartupBootTax().then((res) => {
        if (
          !mountedRef.current ||
          !activeRef.current ||
          !startupTabActiveRef.current ||
          session !== sessionSeqRef.current ||
          seq !== bootTaxSeqRef.current
        ) {
          return;
        }
        if (res.status === "ok") {
          setRawBootTax(res.data);
          setRawBootTaxError(null);
          setBootTaxSettled(true);
          if (allowPrimeFollowup && !res.data.cpuReady) {
            clearBootTaxTimer();
            bootTaxPrimeTimerRef.current = setTimeout(() => {
              bootTaxPrimeTimerRef.current = null;
              if (
                !mountedRef.current ||
                !activeRef.current ||
                !startupTabActiveRef.current ||
                session !== sessionSeqRef.current ||
                seq !== bootTaxSeqRef.current
              ) {
                return;
              }
              runSample(false);
            }, BOOT_TAX_CPU_PRIME_MS);
          }
        } else {
          setRawBootTaxError(res.error);
          setBootTaxSettled(true);
        }
      });
    };

    runSample(true);
  }, [clearBootTaxTimer]);

  const updateCacheState = useCallback((patch: Partial<HygieneCacheState>) => {
    const next: HygieneCacheState = {
      ...cacheStateRef.current,
      ...patch,
    };
    cacheStateRef.current = next;
    if (onCacheStateChangeRef.current) {
      onCacheStateChangeRef.current(next);
    } else {
      setLocalCacheState(next);
    }
  }, []);

  // Fetch lightweight C: drive & Recycle Bin overview when the Cache Cleaner tab is active.
  useEffect(() => {
    if (!active || startupTabActive) return;
    if (overviewFetchedRef.current) return;

    overviewFetchedRef.current = true;
    let cancelled = false;
    const session = sessionSeqRef.current;
    const seq = ++overviewSeqRef.current;

    void commands.getHygieneStorageOverview().then((res) => {
      if (
        cancelled ||
        !mountedRef.current ||
        !activeRef.current ||
        session !== sessionSeqRef.current ||
        seq !== overviewSeqRef.current
      ) {
        return;
      }
      if (res.status === "ok") {
        updateCacheState({ storageOverview: res.data });
        setRawOverviewError(null);
      } else {
        setRawOverviewError(res.error.message);
      }
      overviewSettledRef.current = true;
      setOverviewSettled(true);
    });

    return () => {
      cancelled = true;
      if (!overviewSettledRef.current) {
        overviewFetchedRef.current = false;
      }
    };
  }, [active, startupTabActive, updateCacheState]);

  // Defer startup enumeration until the user actually opens the Startup tab,
  // then chain the on-demand 2-sample Boot-Tax measurement (zero background polling).
  useEffect(() => {
    if (!active || !startupTabActive) return;
    if (startupFetchedRef.current) {
      if (rawStartupRef.current !== null) {
        triggerBootTaxMeasurement();
      }
      return;
    }

    startupFetchedRef.current = true;
    let cancelled = false;
    const session = sessionSeqRef.current;
    const seq = ++startupSeqRef.current;

    void commands.listStartupEntries().then((res) => {
      if (
        cancelled ||
        !mountedRef.current ||
        !activeRef.current ||
        session !== sessionSeqRef.current ||
        seq !== startupSeqRef.current
      ) {
        return;
      }
      if (res.status === "ok") {
        setRawStartup(res.data);
        setRawStartupError(null);
        if (res.data.migratedLegacyCount > 0) {
          const count = res.data.migratedLegacyCount;
          emitNotice(
            `Migrated ${count} disabled startup ${count === 1 ? "entry" : "entries"} to Windows Task Manager sync.`,
          );
        }
        triggerBootTaxMeasurement();
      } else {
        setRawStartupError(res.error);
      }
      startupSettledRef.current = true;
      setStartupSettled(true);
    });

    return () => {
      cancelled = true;
      if (!startupSettledRef.current) {
        startupFetchedRef.current = false;
      }
    };
  }, [active, startupTabActive, emitNotice, triggerBootTaxMeasurement]);

  const storageOverview = active ? cacheState.storageOverview : null;
  const overviewError = active ? rawOverviewError : null;
  const loadingOverview =
    active &&
    (loadingOverviewManual ||
      (!startupTabActive &&
        !overviewSettled &&
        storageOverview === null &&
        overviewError === null));

  const startupSnapshot = active ? rawStartup : null;
  const startupLoadError = active ? rawStartupError : null;
  const loadingStartup =
    active &&
    startupTabActive &&
    !startupSettled &&
    startupSnapshot === null &&
    startupLoadError === null;
  const bootTax = active ? rawBootTax : null;
  const bootTaxError = active ? rawBootTaxError : null;
  const loadingBootTax =
    active &&
    startupTabActive &&
    !bootTaxSettled &&
    bootTax === null &&
    bootTaxError === null;

  const refreshStorageOverview = useCallback(async () => {
    if (!activeRef.current) return;
    overviewFetchedRef.current = true;
    const session = sessionSeqRef.current;
    const seq = ++overviewSeqRef.current;
    setLoadingOverviewManual(true);
    setRawOverviewError(null);

    try {
      const res = await commands.getHygieneStorageOverview();
      if (
        !mountedRef.current ||
        !activeRef.current ||
        session !== sessionSeqRef.current ||
        seq !== overviewSeqRef.current
      ) {
        return;
      }
      if (res.status === "ok") {
        updateCacheState({ storageOverview: res.data });
        setRawOverviewError(null);
      } else {
        setRawOverviewError(res.error.message);
      }
      overviewSettledRef.current = true;
      setOverviewSettled(true);
    } finally {
      if (
        mountedRef.current &&
        activeRef.current &&
        session === sessionSeqRef.current &&
        seq === overviewSeqRef.current
      ) {
        setLoadingOverviewManual(false);
      }
    }
  }, [updateCacheState]);

  const undoOfferedRef = useRef(false);
  useEffect(() => {
    undoOfferedRef.current = undoEntry !== null;
  }, [undoEntry]);

  const performScan = useCallback(
    async (
      scanOptions: CacheScanOptions,
      mode: ScanMode,
    ): Promise<CacheScanReport | null> => {
      const liveScans = liveScansRef.current;
      const seq = ++scanSeqRef.current;
      if (mode === "replace") {
        liveScans.clear();
      }
      liveScans.set(seq, scanOptions);
      setScanning(true);
      setActionError(null);

      try {
        const res = await commands.scanHygieneCaches(scanOptions);
        if (
          !mountedRef.current ||
          !activeRef.current ||
          !liveScans.has(seq)
        ) {
          return null;
        }
        if (res.status === "error") {
          setActionError(res.error);
          return null;
        }

        const current = cacheStateRef.current;
        const previous = mode === "merge" ? current.scanReport : null;
        const patch: Partial<HygieneCacheState> = {
          scanReport: previous
            ? mergeScanReport(previous, res.data, scanOptions)
            : res.data,
          lastIncludeProjects:
            scanOptions.includeProjectArtifacts ||
            (previous !== null && current.lastIncludeProjects),
          lastIncludeSpaceRadar:
            scanOptions.includeSpaceRadar ||
            (previous !== null && current.lastIncludeSpaceRadar),
        };
        if (res.data.storageOverview !== null) {
          overviewSeqRef.current += 1;
          overviewSettledRef.current = true;
          setOverviewSettled(true);
          setLoadingOverviewManual(false);
          setRawOverviewError(null);
          patch.storageOverview = res.data.storageOverview;
        }
        updateCacheState(patch);

        // The rest of the report looks unchanged, so say which row was updated, unless that would
        // replace an Undo offer or appear on the Startup tab.
        const updated = res.data.targets[0];
        if (
          previous &&
          scanOptions.targetIds !== null &&
          updated &&
          !startupTabActiveRef.current &&
          !undoOfferedRef.current
        ) {
          emitNotice(
            `Updated ${updated.name}: ${formatBytes(updated.totalBytes)}.`,
          );
        }
        return res.data;
      } finally {
        if (
          liveScans.delete(seq) &&
          liveScans.size === 0 &&
          mountedRef.current &&
          activeRef.current
        ) {
          setScanning(false);
        }
      }
    },
    [emitNotice, updateCacheState],
  );

  const runDryRunScan = useCallback(
    async (scanOptions: CacheScanOptions, mode: ScanMode = "replace") => {
      if (!activeRef.current) return;
      await performScan(scanOptions, mode);
    },
    [performScan],
  );

  const cleanSelected = useCallback(
    async (
      targetIds: string[],
      artifactPaths: string[],
      permanent: boolean,
    ): Promise<boolean> => {
      if (!activeRef.current) return false;
      const session = sessionSeqRef.current;
      setCleaning(true);
      setActionError(null);
      clearActionNotice();

      try {
        const res = await commands.cleanHygieneCaches(
          targetIds,
          artifactPaths,
          permanent,
        );
        if (
          !mountedRef.current ||
          !activeRef.current ||
          session !== sessionSeqRef.current
        ) {
          return false;
        }

        if (res.status === "error") {
          setActionError(res.error);
          return false;
        }

        const { scanReport, lastIncludeProjects, lastIncludeSpaceRadar } =
          cacheStateRef.current;
        const cleanedFully =
          res.data.deletedCount > 0 &&
          res.data.failedCount === 0 &&
          res.data.skippedLockedCount === 0;
        updateCacheState({
          lastCleanResult: res.data,
          scanReport:
            scanReport && cleanedFully
              ? markItemsCleaned(scanReport, targetIds, artifactPaths)
              : scanReport,
        });
        const dest = res.data.permanent
          ? "permanently removed"
          : "moved to Recycle Bin";
        emitNotice(
          `Cleanup complete: ${res.data.deletedCount} item(s) ${dest}.`,
        );

        // Deletion is done, so refresh the report in the background with the same scope, widened
        // to cover any scan that this one supersedes.
        const superseded = [...liveScansRef.current.values()];
        void performScan(
          {
            targetIds: null,
            includeProjectArtifacts:
              lastIncludeProjects ||
              artifactPaths.length > 0 ||
              superseded.some((scan) => scan.includeProjectArtifacts),
            includeSpaceRadar:
              lastIncludeSpaceRadar ||
              superseded.some((scan) => scan.includeSpaceRadar),
          },
          "replace",
        ).then((refreshed) =>
          refreshed?.storageOverview === null
            ? refreshStorageOverview()
            : undefined,
        );
        return true;
      } finally {
        if (
          mountedRef.current &&
          activeRef.current &&
          session === sessionSeqRef.current
        ) {
          setCleaning(false);
        }
      }
    },
    [
      clearActionNotice,
      emitNotice,
      performScan,
      refreshStorageOverview,
      updateCacheState,
    ],
  );

  const revealPath = useCallback(async (path: string) => {
    if (!activeRef.current) return;
    const session = sessionSeqRef.current;
    setActionError(null);
    const res = await commands.revealHygienePath(path);
    if (
      !mountedRef.current ||
      !activeRef.current ||
      session !== sessionSeqRef.current
    ) {
      return;
    }
    if (res.status === "error") {
      setActionError(res.error);
    }
  }, []);

  const openRecycleBin = useCallback(async () => {
    if (!activeRef.current) return;
    const session = sessionSeqRef.current;
    setActionError(null);
    const res = await commands.openRecycleBin();
    if (
      !mountedRef.current ||
      !activeRef.current ||
      session !== sessionSeqRef.current
    ) {
      return;
    }
    if (res.status === "error") {
      setActionError(res.error);
    }
  }, []);

  const openWindowsStartupSettings = useCallback(async () => {
    if (!activeRef.current) return;
    const session = sessionSeqRef.current;
    setActionError(null);
    const res = await commands.openWindowsStartupSettings();
    if (
      !mountedRef.current ||
      !activeRef.current ||
      session !== sessionSeqRef.current
    ) {
      return;
    }
    if (res.status === "error") {
      setActionError(res.error);
    }
  }, []);

  const updateHygieneConfig = useCallback(
    async (config: HygieneConfig): Promise<AppConfig | null> => {
      if (!activeRef.current) return null;
      const session = sessionSeqRef.current;
      setSavingConfig(true);
      setActionError(null);

      try {
        const res = await commands.updateHygieneConfig(config);
        if (
          !mountedRef.current ||
          !activeRef.current ||
          session !== sessionSeqRef.current
        ) {
          return null;
        }

        if (res.status === "error") {
          setActionError(res.error);
          return null;
        }
        emitNotice("Saved scanner settings.");
        return res.data;
      } finally {
        if (
          mountedRef.current &&
          activeRef.current &&
          session === sessionSeqRef.current
        ) {
          setSavingConfig(false);
        }
      }
    },
    [emitNotice],
  );

  const refreshStartup = useCallback(async () => {
    if (!activeRef.current) return;
    startupFetchedRef.current = true;
    clearBootTaxTimer();
    bootTaxSeqRef.current += 1;
    const session = sessionSeqRef.current;
    const seq = ++startupSeqRef.current;
    setActionError(null);

    const isInitialRetry = rawStartupRef.current === null;
    if (isInitialRetry) {
      setRawStartupError(null);
      setStartupSettled(false);
      startupSettledRef.current = false;
    } else {
      setRefreshingStartup(true);
    }

    try {
      const res = await commands.listStartupEntries();
      if (
        !mountedRef.current ||
        !activeRef.current ||
        session !== sessionSeqRef.current ||
        seq !== startupSeqRef.current
      ) {
        return;
      }
      if (res.status === "ok") {
        setRawStartup(res.data);
        setRawStartupError(null);
        if (res.data.migratedLegacyCount > 0) {
          const count = res.data.migratedLegacyCount;
          emitNotice(
            `Migrated ${count} disabled startup ${count === 1 ? "entry" : "entries"} to Windows Task Manager sync.`,
          );
        }
        triggerBootTaxMeasurement();
      } else if (rawStartupRef.current === null) {
        setRawStartupError(res.error);
      } else {
        setActionError(res.error);
      }
      startupSettledRef.current = true;
      setStartupSettled(true);
    } finally {
      if (
        mountedRef.current &&
        activeRef.current &&
        session === sessionSeqRef.current &&
        seq === startupSeqRef.current
      ) {
        setRefreshingStartup(false);
      }
    }
  }, [clearBootTaxTimer, emitNotice, triggerBootTaxMeasurement]);

  useEffect(() => {
    refreshStartupRef.current = refreshStartup;
  }, [refreshStartup]);

  const toggleStartupEntry = useCallback(
    async (entryId: string, enabled: boolean) => {
      if (!activeRef.current) return;
      const session = sessionSeqRef.current;
      setBusyEntryId(entryId);
      setActionError(null);

      try {
        const res = await commands.setStartupEntryEnabled(entryId, enabled);
        if (
          !mountedRef.current ||
          !activeRef.current ||
          session !== sessionSeqRef.current
        ) {
          return;
        }

        if (res.status === "error") {
          setActionError(res.error);
          return;
        }

        // Invalidate any older in-flight startup refresh so it cannot overwrite this toggle.
        startupSeqRef.current += 1;
        setRawStartup((prev) => {
          if (!prev) return prev;
          return {
            ...prev,
            entries: prev.entries.map((entry) =>
              entry.id === entryId ? res.data : entry,
            ),
          };
        });
        const isRunningNow =
          rawBootTaxRef.current?.footprints.some(
            (fp) => fp.entryId === entryId,
          ) ?? false;
        emitNotice(
          enabled
            ? `Enabled "${res.data.name}" at sign-in.`
            : isRunningNow
              ? `Disabled "${res.data.name}" for next sign-in (still running now).`
              : `Disabled "${res.data.name}" at sign-in (synced with Windows Task Manager).`,
          { auditAction: enabled ? "startup.restore" : "startup.disable" },
        );
      } finally {
        if (
          mountedRef.current &&
          activeRef.current &&
          session === sessionSeqRef.current
        ) {
          setBusyEntryId(null);
        }
      }
    },
    [emitNotice],
  );

  const clearActionError = useCallback(() => setActionError(null), []);

  return {
    storageOverview,
    loadingOverview,
    overviewError,
    scanReport: active ? cacheState.scanReport : null,
    lastIncludeProjects: active ? cacheState.lastIncludeProjects : false,
    lastIncludeSpaceRadar: active ? cacheState.lastIncludeSpaceRadar : false,
    scanning: active ? scanning : false,
    cleaning: active ? cleaning : false,
    lastCleanResult: active ? cacheState.lastCleanResult : null,
    startupSnapshot,
    loadingStartup,
    refreshingStartup: active ? refreshingStartup : false,
    startupLoadError,
    bootTax,
    loadingBootTax,
    bootTaxError,
    busyEntryId: active ? busyEntryId : null,
    savingConfig: active ? savingConfig : false,
    actionError: active ? actionError : null,
    actionNotice,
    noticeKey,
    canUndoNotice: undoEntry !== null,
    undoingNotice,
    refreshStorageOverview,
    runDryRunScan,
    cleanSelected,
    revealPath,
    openRecycleBin,
    openWindowsStartupSettings,
    updateHygieneConfig,
    refreshStartup,
    toggleStartupEntry,
    clearActionError,
    clearActionNotice,
    triggerUndoNotice,
  };
}
