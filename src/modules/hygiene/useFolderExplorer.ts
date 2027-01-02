import { useCallback, useEffect, useRef, useState } from "react";
import { useTauriEvent } from "@/shared/hooks/useTauriEvent";
import {
  commands,
  events,
  type AppError,
  type FolderListing,
  type HygieneScanProgress,
} from "@/shared/ipc";

/** The folder that the user asked to look into. */
export interface ExplorerTarget {
  name: string;
  path: string;
  /** Size on the Space Radar row that was opened, which can leave parts of the folder out. */
  radarBytes: number | null;
}

export interface FolderExplorer {
  /** `null` while the explorer is closed. */
  target: ExplorerTarget | null;
  /** `null` until the folder has been measured. */
  listing: FolderListing | null;
  /** Folder that was left by going up, so its row can take the keyboard focus. */
  leftFolder: number | null;
  picking: boolean;
  measuring: boolean;
  progress: HygieneScanProgress | null;
  cancelling: boolean;
  error: AppError | null;
  open: (target: ExplorerTarget) => Promise<void>;
  pickAndOpen: () => Promise<void>;
  goTo: (folder: number) => Promise<void>;
  cancel: () => void;
  close: () => void;
  dismissError: () => void;
}

interface Measurement {
  id: string;
  cancelling: boolean;
  progress: HygieneScanProgress | null;
}

/**
 * Measures one folder and walks through it. The backend keeps the folder totals only while this
 * hook is mounted and the explorer is open.
 */
export function useFolderExplorer(): FolderExplorer {
  const [target, setTarget] = useState<ExplorerTarget | null>(null);
  const [listing, setListing] = useState<FolderListing | null>(null);
  const [leftFolder, setLeftFolder] = useState<number | null>(null);
  const [picking, setPicking] = useState(false);
  const [measurement, setMeasurement] = useState<Measurement | null>(null);
  const [error, setError] = useState<AppError | null>(null);
  /** The analysis whose answers still matter. */
  const analysisIdRef = useRef<string | null>(null);
  const requestRef = useRef(0);
  const pickingRef = useRef(false);
  const mountedRef = useRef(true);

  const release = useCallback(() => {
    const id = analysisIdRef.current;
    analysisIdRef.current = null;
    requestRef.current += 1;
    // Also cancels the measurement if it is still running.
    if (id !== null) void commands.closeHygieneFolderAnalysis(id);
  }, []);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      release();
    };
  }, [release]);

  useTauriEvent(events?.hygieneScanProgressEvent, ({ progress }) =>
    setMeasurement((current) =>
      current?.id === progress.scanId ? { ...current, progress } : current,
    ),
  );

  const open = useCallback(
    async (next: ExplorerTarget) => {
      release();
      const id = crypto.randomUUID();
      analysisIdRef.current = id;
      setTarget(next);
      setListing(null);
      setLeftFolder(null);
      setError(null);
      setMeasurement({ id, cancelling: false, progress: null });

      const res = await commands.analyzeHygieneFolder(id, next.path);
      if (analysisIdRef.current !== id) return;
      setMeasurement(null);
      if (res.status === "ok" && res.data !== null) {
        setListing(res.data);
        return;
      }
      analysisIdRef.current = null;
      setTarget(null);
      if (res.status === "error") setError(res.error);
    },
    [release],
  );

  const pickAndOpen = useCallback(async () => {
    if (pickingRef.current) return;
    pickingRef.current = true;
    setPicking(true);
    setError(null);
    const request = ++requestRef.current;
    let res: Awaited<ReturnType<typeof commands.pickHygieneSpaceFolder>>;
    try {
      res = await commands.pickHygieneSpaceFolder();
    } finally {
      pickingRef.current = false;
      if (mountedRef.current) {
        setPicking(false);
      }
    }
    // The tab can close while the dialog is open. Nothing would free an analysis started then.
    if (requestRef.current !== request) return;
    if (res.status === "error") {
      setError(res.error);
    } else if (res.data !== null) {
      const path = res.data;
      await open({
        name: path.split("\\").filter(Boolean).at(-1) ?? path,
        path,
        radarBytes: null,
      });
    }
  }, [open]);

  const goTo = async (folder: number) => {
    const id = analysisIdRef.current;
    if (id === null) return;
    const request = ++requestRef.current;
    const res = await commands.listHygieneFolder(id, folder);
    if (analysisIdRef.current !== id || requestRef.current !== request) return;
    if (res.status === "error") {
      setError(res.error);
      return;
    }
    // Going up leaves the first folder that is on the old path but not on the new one.
    const depth = res.data.crumbs.length;
    setLeftFolder(listing?.crumbs.at(depth)?.folder ?? null);
    setError(null);
    setListing(res.data);
  };

  const cancel = useCallback(() => {
    const id = analysisIdRef.current;
    if (id === null) return;
    setMeasurement((current) => current && { ...current, cancelling: true });
    void commands.cancelHygieneScan(id);
  }, []);

  const close = useCallback(() => {
    release();
    setTarget(null);
    setListing(null);
    setMeasurement(null);
    setError(null);
  }, [release]);

  const dismissError = useCallback(() => setError(null), []);

  return {
    target,
    listing,
    leftFolder,
    picking,
    measuring: measurement !== null,
    progress: measurement?.progress ?? null,
    cancelling: measurement?.cancelling ?? false,
    error,
    open,
    pickAndOpen,
    goTo,
    cancel,
    close,
    dismissError,
  };
}
