import {
  useCallback,
  useEffect,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";
import { formatBytes } from "@/shared/format";
import { useUndoableNotice } from "@/shared/hooks/useUndoableNotice";
import {
  commands,
  type AppConfig,
  type AppError,
  type CacheScanReport,
  type CleanCachesResult,
  type DriveStorageOverview,
  type HygieneConfig,
  type HygieneScanProgress,
  type StartupBootTaxSnapshot,
  type StartupSnapshot,
} from "@/shared/ipc";
import {
  toScanOptions,
  type HygieneSession,
  type HygieneSessionState,
  type ScanRequest,
  type ScanSection,
} from "./hygieneSession";
import {
  dropOutdatedRows,
  hasScanRows,
  markItemsCleaned,
  mergeScanReport,
} from "./scanReport";

const BOOT_TAX_CPU_PRIME_MS = 400;

/**
 * `replace` shows only what the new scan returned. `merge` updates what the scan covered and keeps
 * the rest of the current report.
 */
export type ScanMode = "replace" | "merge";

/** What one tab shows about its scans. */
export interface SectionScan {
  report: CacheScanReport | null;
  /** `report` holds only the rows that the running scan has finished so far. */
  live: boolean;
  scanning: boolean;
  progress: HygieneScanProgress | null;
  cancelling: boolean;
}

const NO_SCAN: SectionScan = {
  report: null,
  live: false,
  scanning: false,
  progress: null,
  cancelling: false,
};

function selectSectionScan(
  state: HygieneSessionState,
  section: ScanSection,
): SectionScan {
  const { report, liveReport, progress } = state.results[section];
  const scans = state.liveScans.filter(
    (scan) => scan.request.section === section,
  );
  return {
    report: report ?? liveReport,
    live: report === null && liveReport !== null,
    scanning: scans.length > 0,
    progress,
    cancelling:
      scans.length > 0 && scans.every((scan) => scan.cancelRequested),
  };
}

function coversProjects(request: ScanRequest): boolean {
  return request.section === "cleanUp" && request.includeProjects;
}

export interface UseHygieneStateResult {
  storageOverview: DriveStorageOverview | null;
  loadingOverview: boolean;
  overviewError: string | null;
  cleanUp: SectionScan;
  space: SectionScan;
  /** The shown Clean Up rows cover project folders, or will once the running scan ends. */
  projectsCovered: boolean;
  lastIncludeProjects: boolean;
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
  runScan: (request: ScanRequest, mode?: ScanMode) => Promise<void>;
  cancelScan: (section: ScanSection) => Promise<void>;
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
  session: HygieneSession,
): UseHygieneStateResult {
  const sessionState = useSyncExternalStore(
    session.subscribe,
    session.getState,
  );

  const [prevActive, setPrevActive] = useState(active);
  const [overviewSettled, setOverviewSettled] = useState(false);
  const [loadingOverviewManual, setLoadingOverviewManual] = useState(false);
  const [rawOverviewError, setRawOverviewError] = useState<string | null>(null);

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

  const setActionError = useCallback(
    (actionError: AppError | null) => session.update({ actionError }),
    [session],
  );

  // Render-time reset when module flips inactive (react-hooks/set-state-in-effect compliant).
  if (active !== prevActive) {
    setPrevActive(active);
    if (!active) {
      setOverviewSettled(false);
      setLoadingOverviewManual(false);
      setRawOverviewError(null);
      setRawStartup(null);
      setStartupSettled(false);
      setRefreshingStartup(false);
      setRawStartupError(null);
      setRawBootTax(null);
      setBootTaxSettled(false);
      setRawBootTaxError(null);
      setBusyEntryId(null);
      setSavingConfig(false);
    }
  }

  const mountedRef = useRef(true);
  const activeRef = useRef(active);
  const startupTabActiveRef = useRef(startupTabActive);
  const activationSeqRef = useRef(0);
  const rawStartupRef = useRef(rawStartup);
  const rawBootTaxRef = useRef(rawBootTax);
  const refreshStartupRef = useRef<(() => Promise<void>) | null>(null);
  const overviewSeqRef = useRef(0);
  const overviewFetchedRef = useRef(false);
  const overviewSettledRef = useRef(false);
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

  // An error that was already shown does not come back with the view. One that arrives while
  // another section is open stays until the user returns.
  useEffect(() => () => session.update({ actionError: null }), [session]);

  useEffect(() => {
    activeRef.current = active;
    if (!active) {
      clearBootTaxTimer();
      activationSeqRef.current += 1;
      overviewSeqRef.current += 1;
      overviewFetchedRef.current = false;
      overviewSettledRef.current = false;
      startupSeqRef.current += 1;
      startupFetchedRef.current = false;
      startupSettledRef.current = false;
      bootTaxSeqRef.current += 1;
      return;
    }

    return () => {
      clearBootTaxTimer();
      activationSeqRef.current += 1;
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
    const activation = activationSeqRef.current;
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
          activation !== activationSeqRef.current ||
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
                activation !== activationSeqRef.current ||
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

  // Fetch lightweight C: drive & Recycle Bin overview when Clean Up or Space is open.
  useEffect(() => {
    if (!active || startupTabActive) return;
    if (overviewFetchedRef.current) return;

    overviewFetchedRef.current = true;
    let cancelled = false;
    const activation = activationSeqRef.current;
    const seq = ++overviewSeqRef.current;

    void commands.getHygieneStorageOverview().then((res) => {
      if (
        cancelled ||
        !mountedRef.current ||
        !activeRef.current ||
        activation !== activationSeqRef.current ||
        seq !== overviewSeqRef.current
      ) {
        return;
      }
      if (res.status === "ok") {
        session.update({ storageOverview: res.data });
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
  }, [active, startupTabActive, session]);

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
    const activation = activationSeqRef.current;
    const seq = ++startupSeqRef.current;

    void commands.listStartupEntries().then((res) => {
      if (
        cancelled ||
        !mountedRef.current ||
        !activeRef.current ||
        activation !== activationSeqRef.current ||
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

  const storageOverview = active ? sessionState.storageOverview : null;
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
    const activation = activationSeqRef.current;
    const seq = ++overviewSeqRef.current;
    setLoadingOverviewManual(true);
    setRawOverviewError(null);

    try {
      const res = await commands.getHygieneStorageOverview();
      if (
        !mountedRef.current ||
        !activeRef.current ||
        activation !== activationSeqRef.current ||
        seq !== overviewSeqRef.current
      ) {
        return;
      }
      if (res.status === "ok") {
        session.update({ storageOverview: res.data });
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
        activation === activationSeqRef.current &&
        seq === overviewSeqRef.current
      ) {
        setLoadingOverviewManual(false);
      }
    }
  }, [session]);

  const undoOfferedRef = useRef(false);
  useEffect(() => {
    undoOfferedRef.current = undoEntry !== null;
  }, [undoEntry]);

  // Scan and cleanup notices must not replace an Undo offer or appear on the Startup tab.
  useEffect(
    () =>
      session.onNotice((message) => {
        if (!startupTabActiveRef.current && !undoOfferedRef.current) {
          emitNotice(message);
        }
      }),
    [emitNotice, session],
  );

  // Scan and cleanup results go to `session`, which decides by id whether they still apply. They
  // are therefore kept when the user leaves Hygiene before the work ends.
  const performScan = useCallback(
    async (
      request: ScanRequest,
      mode: ScanMode,
    ): Promise<CacheScanReport | null> => {
      const { section } = request;
      if (mode === "replace") {
        for (const scan of session.supersedeScans(section)) {
          void commands.cancelHygieneScan(scan.id);
        }
      }
      const scanOptions = toScanOptions(request);
      const scanId = session.startScan(request);

      try {
        const res = await commands.scanHygieneCaches(scanId, scanOptions);
        if (!session.isScanLive(scanId)) return null;
        if (res.status === "error") {
          const current = session.getState();
          const sectionResults = current.results[section];
          const hasOtherLiveScan = current.liveScans.some(
            (scan) => scan.id !== scanId && scan.request.section === section,
          );
          if (
            sectionResults.report === null &&
            sectionResults.liveReport !== null &&
            !hasOtherLiveScan
          ) {
            session.setReport(section, sectionResults.liveReport);
          }
          session.update({ actionError: res.error });
          return null;
        }

        const report = res.data;
        const current = session.getState();
        const isCleanUp = section === "cleanUp";
        const hasRows = hasScanRows(report);
        const partlyCleaned = isCleanUp ? current.partlyCleaned : null;
        const sectionResults = current.results[section];
        const hadEarlierReport = sectionResults.report !== null;
        const hasOtherLiveScan = current.liveScans.some(
          (scan) => scan.id !== scanId && scan.request.section === section,
        );
        const mergeIntoLive =
          mode === "merge" && !hadEarlierReport && hasOtherLiveScan;
        const kept = mergeIntoLive
          ? sectionResults.liveReport
          : mode === "merge" || report.incomplete
            ? (sectionResults.report ?? sectionResults.liveReport)
            : null;
        const previous =
          kept && partlyCleaned && report.incomplete
            ? dropOutdatedRows(kept, report, partlyCleaned)
            : kept;
        const patch: Partial<HygieneSessionState> = {};
        if (isCleanUp && (mode === "replace" || report.incomplete)) {
          patch.partlyCleaned = null;
        }
        if (mergeIntoLive) {
          if (hasRows || !report.incomplete) {
            const mergedLive = previous
              ? mergeScanReport(previous, report, scanOptions, {
                  projectArtifacts: isCleanUp && current.lastIncludeProjects,
                  spaceRadar: !isCleanUp,
                })
              : report;
            session.setLiveReport(section, {
              ...mergedLive,
              incomplete: true,
            });
          }
        } else if (hasRows || !report.incomplete) {
          session.setReport(
            section,
            previous
              ? mergeScanReport(previous, report, scanOptions, {
                  projectArtifacts: isCleanUp && current.lastIncludeProjects,
                  spaceRadar: !isCleanUp,
                })
              : report,
          );
          if (isCleanUp) {
            patch.lastIncludeProjects =
              scanOptions.includeProjectArtifacts ||
              (hadEarlierReport && current.lastIncludeProjects);
          }
        } else if (previous !== kept) {
          session.setReport(section, previous);
        } else if (
          report.incomplete &&
          !hadEarlierReport &&
          sectionResults.liveReport !== null &&
          !hasOtherLiveScan
        ) {
          session.setReport(section, sectionResults.liveReport);
        }
        if (report.storageOverview !== null) {
          overviewSeqRef.current += 1;
          overviewSettledRef.current = true;
          setOverviewSettled(true);
          setLoadingOverviewManual(false);
          setRawOverviewError(null);
          patch.storageOverview = report.storageOverview;
        }
        session.update(patch);

        // The list alone does not show what a cancelled or targeted scan changed.
        const updated = report.targets[0];
        if (report.incomplete) {
          const announced = current.liveScans.some(
            (scan) => scan.id === scanId && scan.cancelAnnounced,
          );
          if (hasRows) {
            session.notify(
              `Scan cancelled after ${report.finishedLocations} of ${report.totalLocations} locations.${hadEarlierReport ? " Other sizes are from earlier scans." : ""}`,
            );
          } else if (previous !== kept) {
            session.notify(
              "Scan cancelled. Scan again to see what the cleanup left behind.",
            );
          } else if (!announced) {
            session.notify(
              `Scan cancelled. No ${hadEarlierReport ? "sizes were updated" : "locations were measured"}.`,
            );
          }
          // One Cancel can end several scans. Those that never started have nothing to add.
          session.update({
            liveScans: current.liveScans.map((scan) =>
              scan.cancelRequested && scan.request.section === section
                ? { ...scan, cancelAnnounced: true }
                : scan,
            ),
          });
        } else if (
          (hadEarlierReport || mergeIntoLive) &&
          updated &&
          scanOptions.targetIds !== null
        ) {
          session.notify(
            `Updated ${updated.name}: ${formatBytes(updated.totalBytes)}.`,
          );
        }
        return report;
      } finally {
        session.endScan(scanId);
      }
    },
    [session],
  );

  const cancelScan = useCallback(
    async (section: ScanSection) => {
      const isAffected = (scan: { request: ScanRequest }) =>
        scan.request.section === section;
      const { liveScans } = session.getState();
      session.update({
        liveScans: liveScans.map((scan) =>
          isAffected(scan) ? { ...scan, cancelRequested: true } : scan,
        ),
      });
      await Promise.all(
        liveScans
          .filter(isAffected)
          .map((scan) => commands.cancelHygieneScan(scan.id)),
      );
    },
    [session],
  );

  const runScan = useCallback(
    async (request: ScanRequest, mode: ScanMode = "replace") => {
      if (!activeRef.current) return;
      await performScan(request, mode);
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
      const cleaningId = crypto.randomUUID();
      session.update({ cleaningId, actionError: null });
      clearActionNotice();
      undoOfferedRef.current = false;

      try {
        const res = await commands.cleanHygieneCaches(
          targetIds,
          artifactPaths,
          permanent,
        );
        const {
          cleaningId: currentCleaningId,
          results,
          lastIncludeProjects,
          liveScans,
          partlyCleaned,
        } = session.getState();
        if (currentCleaningId !== cleaningId) return false;

        if (res.status === "error") {
          session.update({ actionError: res.error });
          return false;
        }

        const cleanedFully =
          res.data.deletedCount > 0 &&
          res.data.failedCount === 0 &&
          res.data.skippedLockedCount === 0;
        const { report } = results.cleanUp;
        if (report && cleanedFully) {
          session.setReport(
            "cleanUp",
            markItemsCleaned(report, targetIds, artifactPaths),
          );
        }
        session.update({
          lastCleanResult: res.data,
          partlyCleaned:
            res.data.deletedCount > 0 && !cleanedFully
              ? {
                  targetIds: [...(partlyCleaned?.targetIds ?? []), ...targetIds],
                  artifactPaths: [
                    ...(partlyCleaned?.artifactPaths ?? []),
                    ...artifactPaths,
                  ],
                }
              : partlyCleaned,
        });
        const dest = res.data.permanent
          ? "permanently removed"
          : "moved to Recycle Bin";
        session.notify(
          `Cleanup complete: ${res.data.deletedCount} item(s) ${dest}.`,
        );

        // Deletion is done, so refresh the report in the background with the same scope, widened
        // to cover any scan that this one supersedes.
        void performScan(
          {
            section: "cleanUp",
            targetIds: null,
            includeProjects:
              lastIncludeProjects ||
              artifactPaths.length > 0 ||
              liveScans.some(({ request }) => coversProjects(request)),
          },
          "replace",
        ).then((refreshed) =>
          refreshed?.storageOverview === null
            ? refreshStorageOverview()
            : undefined,
        );
        return true;
      } finally {
        if (session.getState().cleaningId === cleaningId) {
          session.update({ cleaningId: null });
        }
      }
    },
    [clearActionNotice, performScan, refreshStorageOverview, session],
  );

  const revealPath = useCallback(async (path: string) => {
    if (!activeRef.current) return;
    const activation = activationSeqRef.current;
    setActionError(null);
    const res = await commands.revealHygienePath(path);
    if (
      !mountedRef.current ||
      !activeRef.current ||
      activation !== activationSeqRef.current
    ) {
      return;
    }
    if (res.status === "error") {
      setActionError(res.error);
    }
  }, [setActionError]);

  const openRecycleBin = useCallback(async () => {
    if (!activeRef.current) return;
    const activation = activationSeqRef.current;
    setActionError(null);
    const res = await commands.openRecycleBin();
    if (
      !mountedRef.current ||
      !activeRef.current ||
      activation !== activationSeqRef.current
    ) {
      return;
    }
    if (res.status === "error") {
      setActionError(res.error);
    }
  }, [setActionError]);

  const openWindowsStartupSettings = useCallback(async () => {
    if (!activeRef.current) return;
    const activation = activationSeqRef.current;
    setActionError(null);
    const res = await commands.openWindowsStartupSettings();
    if (
      !mountedRef.current ||
      !activeRef.current ||
      activation !== activationSeqRef.current
    ) {
      return;
    }
    if (res.status === "error") {
      setActionError(res.error);
    }
  }, [setActionError]);

  const updateHygieneConfig = useCallback(
    async (config: HygieneConfig): Promise<AppConfig | null> => {
      if (!activeRef.current) return null;
      const activation = activationSeqRef.current;
      setSavingConfig(true);
      setActionError(null);

      try {
        const res = await commands.updateHygieneConfig(config);
        if (
          !mountedRef.current ||
          !activeRef.current ||
          activation !== activationSeqRef.current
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
          activation === activationSeqRef.current
        ) {
          setSavingConfig(false);
        }
      }
    },
    [emitNotice, setActionError],
  );

  const refreshStartup = useCallback(async () => {
    if (!activeRef.current) return;
    startupFetchedRef.current = true;
    clearBootTaxTimer();
    bootTaxSeqRef.current += 1;
    const activation = activationSeqRef.current;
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
        activation !== activationSeqRef.current ||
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
        activation === activationSeqRef.current &&
        seq === startupSeqRef.current
      ) {
        setRefreshingStartup(false);
      }
    }
  }, [
    clearBootTaxTimer,
    emitNotice,
    setActionError,
    triggerBootTaxMeasurement,
  ]);

  useEffect(() => {
    refreshStartupRef.current = refreshStartup;
  }, [refreshStartup]);

  const toggleStartupEntry = useCallback(
    async (entryId: string, enabled: boolean) => {
      if (!activeRef.current) return;
      const activation = activationSeqRef.current;
      setBusyEntryId(entryId);
      setActionError(null);

      try {
        const res = await commands.setStartupEntryEnabled(entryId, enabled);
        if (
          !mountedRef.current ||
          !activeRef.current ||
          activation !== activationSeqRef.current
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
          activation === activationSeqRef.current
        ) {
          setBusyEntryId(null);
        }
      }
    },
    [emitNotice, setActionError],
  );

  const clearActionError = useCallback(
    () => setActionError(null),
    [setActionError],
  );
  return {
    storageOverview,
    loadingOverview,
    overviewError,
    cleanUp: active ? selectSectionScan(sessionState, "cleanUp") : NO_SCAN,
    space: active ? selectSectionScan(sessionState, "space") : NO_SCAN,
    projectsCovered: sessionState.results.cleanUp.report
      ? sessionState.lastIncludeProjects
      : sessionState.liveScans.some(({ request }) => coversProjects(request)),
    lastIncludeProjects: active && sessionState.lastIncludeProjects,
    cleaning: active && sessionState.cleaningId !== null,
    lastCleanResult: active ? sessionState.lastCleanResult : null,
    startupSnapshot,
    loadingStartup,
    refreshingStartup: active ? refreshingStartup : false,
    startupLoadError,
    bootTax,
    loadingBootTax,
    bootTaxError,
    busyEntryId: active ? busyEntryId : null,
    savingConfig: active ? savingConfig : false,
    actionError: active ? sessionState.actionError : null,
    actionNotice,
    noticeKey,
    canUndoNotice: undoEntry !== null,
    undoingNotice,
    refreshStorageOverview,
    runScan,
    cancelScan,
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
