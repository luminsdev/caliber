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

export interface LiveScan {
  id: string;
  options: CacheScanOptions;
  cancelRequested: boolean;
  /** The user already saw a notice for the Cancel that ended this scan. */
  cancelAnnounced: boolean;
}

export interface HygieneSessionState {
  storageOverview: DriveStorageOverview | null;
  scanReport: CacheScanReport | null;
  lastCleanResult: CleanCachesResult | null;
  lastIncludeProjects: boolean;
  lastIncludeSpaceRadar: boolean;
  actionError: AppError | null;
  /** Scans whose result may still be applied, oldest first. */
  liveScans: readonly LiveScan[];
  scanProgress: HygieneScanProgress | null;
  /** Rows finished so far, collected only while there is no report to show. */
  liveReport: CacheScanReport | null;
  /** Identifies the running cleanup. */
  cleaningId: string | null;
  /** Items that a cleanup deleted only in part. `scanReport` shows their old sizes until a rescan. */
  partlyCleaned: CleanedItems | null;
}

const EMPTY_STATE: HygieneSessionState = {
  storageOverview: null,
  scanReport: null,
  lastCleanResult: null,
  lastIncludeProjects: false,
  lastIncludeSpaceRadar: false,
  actionError: null,
  liveScans: [],
  scanProgress: null,
  liveReport: null,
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
  /** Forgets everything. Work that is still running can no longer change the session. */
  reset: () => void;
  /** Registers a scan and returns its id. */
  startScan: (options: CacheScanOptions) => string;
  isScanLive: (scanId: string) => boolean;
  endScan: (scanId: string) => void;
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
  const isScanLive = (scanId: string) =>
    state.liveScans.some((scan) => scan.id === scanId);

  return {
    getState: () => state,
    subscribe: (listener) => {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    update,
    reset: () => setState(EMPTY_STATE),
    startScan: (options) => {
      const id = crypto.randomUUID();
      update({
        liveScans: [
          ...state.liveScans,
          { id, options, cancelRequested: false, cancelAnnounced: false },
        ],
        actionError: null,
      });
      return id;
    },
    isScanLive,
    endScan: (scanId) => {
      if (!isScanLive(scanId)) return;
      const liveScans = state.liveScans.filter((scan) => scan.id !== scanId);
      update({
        liveScans,
        scanProgress:
          state.scanProgress?.scanId === scanId ? null : state.scanProgress,
        liveReport:
          liveScans.length === 0 || state.scanReport ? null : state.liveReport,
      });
    },
    applyProgress: (progress) => {
      if (!isScanLive(progress.scanId)) return;
      update({
        scanProgress: progress,
        liveReport: state.scanReport
          ? null
          : appendScanRows(state.liveReport, progress),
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
