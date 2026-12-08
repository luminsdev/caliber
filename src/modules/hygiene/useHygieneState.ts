import { useCallback, useEffect, useRef, useState } from "react";
import {
  commands,
  type AppConfig,
  type AppError,
  type CacheScanReport,
  type CleanCachesResult,
  type HygieneConfig,
  type StartupSnapshot,
} from "@/shared/ipc";

export interface HygieneCacheState {
  scanReport: CacheScanReport | null;
  lastCleanResult: CleanCachesResult | null;
  lastIncludeProjects: boolean;
}

export const EMPTY_HYGIENE_CACHE_STATE: HygieneCacheState = {
  scanReport: null,
  lastCleanResult: null,
  lastIncludeProjects: false,
};

export interface UseHygieneStateOptions {
  persistedCacheState?: HygieneCacheState;
  onCacheStateChange?: (next: HygieneCacheState) => void;
}

export interface UseHygieneStateResult {
  scanReport: CacheScanReport | null;
  lastIncludeProjects: boolean;
  scanning: boolean;
  cleaning: boolean;
  lastCleanResult: CleanCachesResult | null;
  startupSnapshot: StartupSnapshot | null;
  loadingStartup: boolean;
  refreshingStartup: boolean;
  startupLoadError: AppError | null;
  busyEntryId: string | null;
  savingConfig: boolean;
  actionError: AppError | null;
  actionNotice: string | null;
  noticeKey: number;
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
  const [scanning, setScanning] = useState(false);
  const [cleaning, setCleaning] = useState(false);

  const [rawStartup, setRawStartup] = useState<StartupSnapshot | null>(null);
  const [startupSettled, setStartupSettled] = useState(false);
  const [refreshingStartup, setRefreshingStartup] = useState(false);
  const [rawStartupError, setRawStartupError] = useState<AppError | null>(null);
  const [busyEntryId, setBusyEntryId] = useState<string | null>(null);
  const [savingConfig, setSavingConfig] = useState(false);

  const [actionError, setActionError] = useState<AppError | null>(null);
  const [actionNotice, setActionNotice] = useState<string | null>(null);
  const [noticeKey, setNoticeKey] = useState(0);

  // Render-time reset when module flips inactive (react-hooks/set-state-in-effect compliant).
  if (active !== prevActive) {
    setPrevActive(active);
    if (!active) {
      setLocalCacheState(EMPTY_HYGIENE_CACHE_STATE);
      setScanning(false);
      setCleaning(false);
      setRawStartup(null);
      setStartupSettled(false);
      setRefreshingStartup(false);
      setRawStartupError(null);
      setBusyEntryId(null);
      setSavingConfig(false);
      setActionError(null);
      setActionNotice(null);
    }
  }

  const cacheState = persistedCacheState ?? localCacheState;

  const mountedRef = useRef(true);
  const activeRef = useRef(active);
  const sessionSeqRef = useRef(0);
  const cacheStateRef = useRef(cacheState);
  const onCacheStateChangeRef = useRef(onCacheStateChange);
  const rawStartupRef = useRef(rawStartup);
  const scanSeqRef = useRef(0);
  const startupSeqRef = useRef(0);
  const startupFetchedRef = useRef(false);
  const startupSettledRef = useRef(false);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  useEffect(() => {
    activeRef.current = active;
    if (!active) {
      sessionSeqRef.current += 1;
      scanSeqRef.current += 1;
      startupSeqRef.current += 1;
      startupFetchedRef.current = false;
      startupSettledRef.current = false;
      return;
    }

    return () => {
      sessionSeqRef.current += 1;
      scanSeqRef.current += 1;
      startupSeqRef.current += 1;
      startupFetchedRef.current = false;
      startupSettledRef.current = false;
    };
  }, [active]);

  useEffect(() => {
    cacheStateRef.current = cacheState;
  }, [cacheState]);

  useEffect(() => {
    onCacheStateChangeRef.current = onCacheStateChange;
  }, [onCacheStateChange]);

  useEffect(() => {
    rawStartupRef.current = rawStartup;
  }, [rawStartup]);

  const emitNotice = useCallback((message: string) => {
    setActionNotice(message);
    setNoticeKey((prev) => prev + 1);
  }, []);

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

  // Defer startup enumeration until the user actually opens the Startup tab.
  useEffect(() => {
    if (!active || !startupTabActive) return;
    if (startupFetchedRef.current) return;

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
  }, [active, startupTabActive]);

  const startupSnapshot = active ? rawStartup : null;
  const startupLoadError = active ? rawStartupError : null;
  const loadingStartup =
    active &&
    startupTabActive &&
    !startupSettled &&
    startupSnapshot === null &&
    startupLoadError === null;

  const runDryRunScan = useCallback(
    async (
      targetIds: string[] | null,
      includeProjectArtifacts: boolean,
    ) => {
      if (!activeRef.current) return;
      const session = sessionSeqRef.current;
      const seq = ++scanSeqRef.current;
      setScanning(true);
      setActionError(null);

      try {
        const res = await commands.scanHygieneCaches(
          targetIds,
          includeProjectArtifacts,
        );
        if (
          !mountedRef.current ||
          !activeRef.current ||
          session !== sessionSeqRef.current ||
          seq !== scanSeqRef.current
        ) {
          return;
        }
        if (res.status === "ok") {
          updateCacheState({
            scanReport: res.data,
            lastIncludeProjects: includeProjectArtifacts,
          });
        } else {
          setActionError(res.error);
        }
      } finally {
        if (
          mountedRef.current &&
          activeRef.current &&
          session === sessionSeqRef.current &&
          seq === scanSeqRef.current
        ) {
          setScanning(false);
        }
      }
    },
    [updateCacheState],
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
      setActionNotice(null);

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

        const dest = res.data.permanent
          ? "permanently removed"
          : "moved to Recycle Bin";
        updateCacheState({ lastCleanResult: res.data });
        emitNotice(
          `Cleanup complete: ${res.data.deletedCount} item(s) ${dest}.`,
        );

        // Refresh dry-run totals after cleanup while keeping cleaning busy and
        // preserving lastIncludeProjects.
        const includeProjects =
          cacheStateRef.current.lastIncludeProjects ||
          artifactPaths.length > 0;
        const seq = ++scanSeqRef.current;
        const refreshed = await commands.scanHygieneCaches(
          null,
          includeProjects,
        );
        if (
          !mountedRef.current ||
          !activeRef.current ||
          session !== sessionSeqRef.current
        ) {
          return false;
        }

        if (seq === scanSeqRef.current) {
          if (refreshed.status === "ok") {
            updateCacheState({
              scanReport: refreshed.data,
              lastCleanResult: res.data,
              lastIncludeProjects: includeProjects,
            });
          } else {
            setActionError(refreshed.error);
          }
        }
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
    [emitNotice, updateCacheState],
  );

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
        emitNotice("Saved project scan settings.");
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
  }, []);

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
        emitNotice(
          enabled
            ? `Restored startup entry "${res.data.name}".`
            : `Disabled startup entry "${res.data.name}" (backup saved for instant restore).`,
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
  const clearActionNotice = useCallback(() => setActionNotice(null), []);

  return {
    scanReport: active ? cacheState.scanReport : null,
    lastIncludeProjects: active ? cacheState.lastIncludeProjects : false,
    scanning: active ? scanning : false,
    cleaning: active ? cleaning : false,
    lastCleanResult: active ? cacheState.lastCleanResult : null,
    startupSnapshot,
    loadingStartup,
    refreshingStartup: active ? refreshingStartup : false,
    startupLoadError,
    busyEntryId: active ? busyEntryId : null,
    savingConfig: active ? savingConfig : false,
    actionError: active ? actionError : null,
    actionNotice: active ? actionNotice : null,
    noticeKey,
    runDryRunScan,
    cleanSelected,
    updateHygieneConfig,
    refreshStartup,
    toggleStartupEntry,
    clearActionError,
    clearActionNotice,
  };
}
