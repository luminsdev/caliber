import { useEffect, useState } from "react";
import { useTauriEvent } from "@/shared/hooks/useTauriEvent";
import {
  events,
  type AppError,
  type CacheScanOptions,
  type CacheScanReport,
  type CleanCachesResult,
  type DriveStorageOverview,
  type HygieneScanProgress,
} from "@/shared/ipc";
import { appendScanRows, type CleanedItems } from "./scanReport";

/** One scan measures one section, so each tab keeps its own results, progress, and Cancel. */
export type ScanRequest =
  | {
      section: "cleanUp";
      /** `null` measures every cache. */
      targetIds: string[] | null;
      includeProjects: boolean;
    }
  | { section: "space" };

export type ScanSection = ScanRequest["section"];

export function toScanOptions(request: ScanRequest): CacheScanOptions {
  return request.section === "space"
    ? { targetIds: [], includeProjectArtifacts: false, includeSpaceRadar: true }
    : {
        targetIds: request.targetIds,
        includeProjectArtifacts: request.includeProjects,
        includeSpaceRadar: false,
      };
}

export interface LiveScan {
  id: string;
  request: ScanRequest;
  cancelRequested: boolean;
  /** The user already saw a notice for the Cancel that ended this scan. */
  cancelAnnounced: boolean;
}

export interface SectionResults {
  report: CacheScanReport | null;
  /** Rows finished so far, collected only while there is no report to show. */
  liveReport: CacheScanReport | null;
  progress: HygieneScanProgress | null;
}

export interface HygieneSessionState {
  storageOverview: DriveStorageOverview | null;
  results: Record<ScanSection, SectionResults>;
  lastCleanResult: CleanCachesResult | null;
  /** The Clean Up report covers project folders. */
  lastIncludeProjects: boolean;
  actionError: AppError | null;
  /** Scans whose result may still be applied, oldest first. */
  liveScans: readonly LiveScan[];
  /** Identifies the running cleanup. */
  cleaningId: string | null;
  /** Items that a cleanup deleted only in part. The report shows their old sizes until a rescan. */
  partlyCleaned: CleanedItems | null;
}

const NO_RESULTS: SectionResults = {
  report: null,
  liveReport: null,
  progress: null,
};

const EMPTY_STATE: HygieneSessionState = {
  storageOverview: null,
  results: { cleanUp: NO_RESULTS, space: NO_RESULTS },
  lastCleanResult: null,
  lastIncludeProjects: false,
  actionError: null,
  liveScans: [],
  cleaningId: null,
  partlyCleaned: null,
};

/**
 * Hygiene results and running work. It outlives the view, so a scan or cleanup that ends while
 * another section is open still updates what the user sees on return.
 */
export interface HygieneSession {
  getState: () => HygieneSessionState;
  subscribe: (listener: () => void) => () => void;
  update: (patch: Partial<HygieneSessionState>) => void;
  setReport: (section: ScanSection, report: CacheScanReport | null) => void;
  setLiveReport: (
    section: ScanSection,
    liveReport: CacheScanReport | null,
  ) => void;
  /** Forgets everything. Work that is still running can no longer change the session. */
  reset: () => void;
  /** Registers a scan and returns its id. */
  startScan: (request: ScanRequest) => string;
  isScanLive: (scanId: string) => boolean;
  endScan: (scanId: string) => void;
  /** Stops listening to the running scans of a section and returns them. */
  supersedeScans: (section: ScanSection) => LiveScan[];
  applyProgress: (progress: HygieneScanProgress) => void;
  /** Shows `message` in the open Hygiene view, if there is one. */
  notify: (message: string) => void;
  onNotice: (listener: (message: string) => void) => () => void;
}

export function createHygieneSession(): HygieneSession {
  let state = EMPTY_STATE;
  const listeners = new Set<() => void>();
  const noticeListeners = new Set<(message: string) => void>();

  const setState = (next: HygieneSessionState) => {
    if (next === state) return;
    state = next;
    for (const listener of listeners) listener();
  };
  const update = (patch: Partial<HygieneSessionState>) =>
    setState({ ...state, ...patch });
  const withResults = (
    section: ScanSection,
    patch: Partial<SectionResults>,
  ): HygieneSessionState["results"] => ({
    ...state.results,
    [section]: { ...state.results[section], ...patch },
  });
  const findScan = (scanId: string) =>
    state.liveScans.find((scan) => scan.id === scanId);

  return {
    getState: () => state,
    subscribe: (listener) => {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    update,
    setReport: (section, report) =>
      update({ results: withResults(section, { report }) }),
    setLiveReport: (section, liveReport) =>
      update({ results: withResults(section, { liveReport }) }),
    reset: () => setState(EMPTY_STATE),
    startScan: (request) => {
      const id = crypto.randomUUID();
      update({
        liveScans: [
          ...state.liveScans,
          { id, request, cancelRequested: false, cancelAnnounced: false },
        ],
        actionError: null,
      });
      return id;
    },
    isScanLive: (scanId) => findScan(scanId) !== undefined,
    endScan: (scanId) => {
      const ended = findScan(scanId);
      if (!ended) return;
      const { section } = ended.request;
      const liveScans = state.liveScans.filter((scan) => scan !== ended);
      const { report, liveReport, progress } = state.results[section];
      update({
        liveScans,
        results: withResults(section, {
          progress: progress?.scanId === scanId ? null : progress,
          liveReport:
            report || !liveScans.some((scan) => scan.request.section === section)
              ? null
              : liveReport,
        }),
      });
    },
    supersedeScans: (section) => {
      const superseded = state.liveScans.filter(
        (scan) => scan.request.section === section,
      );
      update({
        liveScans: state.liveScans.filter((scan) => !superseded.includes(scan)),
        results: withResults(section, { progress: null, liveReport: null }),
      });
      return superseded;
    },
    applyProgress: (progress) => {
      const scan = findScan(progress.scanId);
      if (!scan) return;
      const { section } = scan.request;
      const { report, liveReport } = state.results[section];
      update({
        results: withResults(section, {
          progress,
          liveReport: report ? null : appendScanRows(liveReport, progress),
        }),
      });
    },
    notify: (message) => {
      for (const listener of noticeListeners) listener(message);
    },
    onNotice: (listener) => {
      noticeListeners.add(listener);
      return () => noticeListeners.delete(listener);
    },
  };
}

/** Creates the session and keeps it up to date while Hygiene is enabled. */
export function useHygieneSession(enabled: boolean): HygieneSession {
  const [session] = useState(createHygieneSession);

  useEffect(() => {
    if (!enabled) session.reset();
  }, [enabled, session]);

  useTauriEvent(
    events?.hygieneScanProgressEvent,
    ({ progress }) => session.applyProgress(progress),
    enabled,
  );

  return session;
}
