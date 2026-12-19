import { useCallback, useEffect, useRef, useState } from "react";
import { commands, type AppError, type FileLockReport } from "@/shared/ipc";
import { MAX_LOCK_LINK_PATHS } from "@/shared/navigation";

export interface UseFileLocksStateResult {
  inputText: string;
  setInputText: (value: string) => void;
  batchPaths: string[];
  inspectedPaths: string[];
  report: FileLockReport | null;
  checking: boolean;
  picking: boolean;
  error: AppError | null;
  inspectPaths: (paths: readonly string[]) => Promise<void>;
  pickPath: (pickFolder: boolean) => Promise<void>;
  recheck: () => Promise<void>;
  clearBatch: () => void;
  clear: () => void;
  clearError: () => void;
  updateHolderTamed: (
    pid: number,
    creationTime: string | null,
    tamed: boolean,
  ) => void;
}

function normalizeCandidatePaths(paths: readonly string[]): string[] {
  const unique: string[] = [];
  const seen = new Set<string>();
  for (const raw of paths) {
    const trimmed = raw.trim();
    if (!trimmed) continue;
    const key = trimmed.toLowerCase();
    if (seen.has(key)) continue;
    seen.add(key);
    unique.push(trimmed);
    if (unique.length >= MAX_LOCK_LINK_PATHS) break;
  }
  return unique;
}

export function useFileLocksState(active: boolean): UseFileLocksStateResult {
  const [prevActive, setPrevActive] = useState(active);
  const [inputText, setInputText] = useState("");
  const [batchPaths, setBatchPaths] = useState<string[]>([]);
  const [inspectedPaths, setInspectedPaths] = useState<string[]>([]);
  const [report, setReport] = useState<FileLockReport | null>(null);
  const [checking, setChecking] = useState(false);
  const [picking, setPicking] = useState(false);
  const [error, setError] = useState<AppError | null>(null);

  const activeRef = useRef(active);
  const sessionSeqRef = useRef(0);
  const requestSeqRef = useRef(0);
  const lastQueriedPathsRef = useRef<string[]>([]);

  // Render-time reset when module flips inactive (react-hooks/set-state-in-effect compliant).
  if (active !== prevActive) {
    setPrevActive(active);
    if (!active) {
      setInputText("");
      setBatchPaths([]);
      setInspectedPaths([]);
      setReport(null);
      setChecking(false);
      setPicking(false);
      setError(null);
    }
  }

  useEffect(() => {
    activeRef.current = active;
    if (!active) {
      sessionSeqRef.current += 1;
      requestSeqRef.current += 1;
      lastQueriedPathsRef.current = [];
      return;
    }
    return () => {
      sessionSeqRef.current += 1;
      requestSeqRef.current += 1;
      lastQueriedPathsRef.current = [];
    };
  }, [active]);

  const inspectPaths = useCallback(async (paths: readonly string[]) => {
    if (!activeRef.current) return;
    const cleaned = normalizeCandidatePaths(paths);
    if (cleaned.length === 0) return;

    if (cleaned.length === 1) {
      setInputText(cleaned[0]!);
      setBatchPaths([]);
    } else {
      setBatchPaths(cleaned);
    }
    lastQueriedPathsRef.current = cleaned;

    const session = sessionSeqRef.current;
    const seq = ++requestSeqRef.current;
    setChecking(true);
    setError(null);

    try {
      const res = await commands.inspectFileLocks(cleaned);
      if (
        !activeRef.current ||
        session !== sessionSeqRef.current ||
        seq !== requestSeqRef.current
      ) {
        return;
      }

      if (res.status === "ok") {
        setReport(res.data);
        setInspectedPaths(cleaned);
        setError(null);
      } else {
        setReport(null);
        setInspectedPaths([]);
        setError(res.error);
      }
    } finally {
      if (
        activeRef.current &&
        session === sessionSeqRef.current &&
        seq === requestSeqRef.current
      ) {
        setChecking(false);
      }
    }
  }, []);

  const pickPath = useCallback(
    async (pickFolder: boolean) => {
      if (!activeRef.current) return;
      const session = sessionSeqRef.current;
      setPicking(true);
      setError(null);

      let pickedPath: string | null;
      try {
        const res = await commands.pickLockTargetPath(pickFolder);
        if (!activeRef.current || session !== sessionSeqRef.current) {
          return;
        }
        if (res.status === "error") {
          setError(res.error);
          return;
        }
        pickedPath = res.data;
      } finally {
        if (activeRef.current && session === sessionSeqRef.current) {
          setPicking(false);
        }
      }

      if (pickedPath && pickedPath.trim().length > 0) {
        setBatchPaths([]);
        setInputText(pickedPath);
        await inspectPaths([pickedPath]);
      }
    },
    [inspectPaths],
  );

  const recheck = useCallback(async () => {
    if (lastQueriedPathsRef.current.length > 0) {
      await inspectPaths(lastQueriedPathsRef.current);
      return;
    }
    if (batchPaths.length > 0) {
      await inspectPaths(batchPaths);
      return;
    }
    const trimmed = inputText.trim();
    if (trimmed.length > 0) {
      await inspectPaths([trimmed]);
    }
  }, [batchPaths, inputText, inspectPaths]);

  const clearBatch = useCallback(() => {
    requestSeqRef.current += 1;
    lastQueriedPathsRef.current = [];
    setBatchPaths([]);
    setReport(null);
    setInspectedPaths([]);
    setChecking(false);
    setError(null);
  }, []);

  const clear = useCallback(() => {
    requestSeqRef.current += 1;
    lastQueriedPathsRef.current = [];
    setInputText("");
    setBatchPaths([]);
    setInspectedPaths([]);
    setReport(null);
    setChecking(false);
    setError(null);
  }, []);

  const clearError = useCallback(() => setError(null), []);

  const updateHolderTamed = useCallback(
    (pid: number, creationTime: string | null, tamed: boolean) => {
      setReport((prev) => {
        if (!prev) return prev;
        return {
          ...prev,
          holders: prev.holders.map((holder) =>
            holder.pid === pid && holder.creationTime === creationTime
              ? { ...holder, tamed }
              : holder,
          ),
        };
      });
    },
    [],
  );

  return {
    inputText: active ? inputText : "",
    setInputText,
    batchPaths: active ? batchPaths : [],
    inspectedPaths: active ? inspectedPaths : [],
    report: active ? report : null,
    checking: active && checking,
    picking: active && picking,
    error: active ? error : null,
    inspectPaths,
    pickPath,
    recheck,
    clearBatch,
    clear,
    clearError,
    updateHolderTamed,
  };
}
