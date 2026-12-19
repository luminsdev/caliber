import { useCallback, useEffect, useRef, useState } from "react";
import { commands } from "@/shared/ipc";

const MAX_BATCH_REQUEST = 48;
const MAX_CACHED_ICONS = 256;

function recordBoundedKey(set: Set<string>, key: string, maxSize: number) {
  if (set.has(key)) {
    set.delete(key);
  }
  set.add(key);
  while (set.size > maxSize) {
    const oldest = set.values().next().value;
    if (oldest === undefined) break;
    set.delete(oldest);
  }
}

function setBoundedEntry(
  map: Map<string, string | null>,
  key: string,
  value: string | null,
  maxSize: number,
) {
  if (map.has(key)) {
    map.delete(key);
  }
  map.set(key, value);
  while (map.size > maxSize) {
    const oldest = map.keys().next().value;
    if (oldest === undefined) break;
    map.delete(oldest);
  }
}

function normalizeExeIconKey(
  exePath: string | null | undefined,
): string | null {
  if (!exePath) return null;
  const trimmed = exePath.trim();
  if (!trimmed) return null;
  return trimmed.replace(/\//g, "\\").toLowerCase();
}

export interface UseProcessIconsResult {
  getIcon: (exePath: string | null | undefined) => string | null;
  requestIcons: (exePaths: readonly (string | null | undefined)[]) => void;
}

export function useProcessIcons(active: boolean): UseProcessIconsResult {
  const [prevActive, setPrevActive] = useState(active);
  const [cache, setCache] = useState<ReadonlyMap<string, string | null>>(
    () => new Map(),
  );

  const activeRef = useRef(active);
  const sessionRef = useRef(0);
  const knownKeysRef = useRef<Set<string>>(new Set());
  const inFlightKeysRef = useRef<Set<string>>(new Set());

  // Render-time reset when module flips inactive (Zero-Cost When Disabled).
  if (active !== prevActive) {
    setPrevActive(active);
    if (!active) {
      setCache(new Map());
    }
  }

  useEffect(() => {
    activeRef.current = active;
    const knownKeys = knownKeysRef.current;
    const inFlightKeys = inFlightKeysRef.current;
    if (!active) {
      sessionRef.current += 1;
      knownKeys.clear();
      inFlightKeys.clear();
      return;
    }

    return () => {
      sessionRef.current += 1;
      knownKeys.clear();
      inFlightKeys.clear();
    };
  }, [active]);

  const requestIcons = useCallback(
    (exePaths: readonly (string | null | undefined)[]) => {
      if (!activeRef.current) return;

      const missingByKey = new Map<string, string>();
      for (const raw of exePaths) {
        const key = normalizeExeIconKey(raw);
        if (!key || !raw) continue;
        if (
          knownKeysRef.current.has(key) ||
          inFlightKeysRef.current.has(key) ||
          missingByKey.has(key)
        ) {
          continue;
        }
        missingByKey.set(key, raw.trim());
        if (missingByKey.size >= MAX_BATCH_REQUEST) {
          break;
        }
      }

      if (missingByKey.size === 0) return;

      const session = sessionRef.current;
      const requestedKeys = Array.from(missingByKey.keys());
      const requestedPaths = Array.from(missingByKey.values());
      for (const key of requestedKeys) {
        inFlightKeysRef.current.add(key);
      }

      void commands
        .getProcessIcons(requestedPaths)
        .then((result) => {
          if (!activeRef.current || session !== sessionRef.current) return;
          if (result.status !== "ok") return;

          for (const key of requestedKeys) {
            recordBoundedKey(knownKeysRef.current, key, MAX_CACHED_ICONS);
          }

          const nonNullEntries: Array<[string, string]> = [];
          for (const [path, uri] of Object.entries(result.data)) {
            const key = normalizeExeIconKey(path);
            if (key && uri) {
              nonNullEntries.push([key, uri]);
            }
          }
          if (nonNullEntries.length === 0) return;

          setCache((prev) => {
            const next = new Map(prev);
            for (const [key, uri] of nonNullEntries) {
              setBoundedEntry(next, key, uri, MAX_CACHED_ICONS);
            }
            return next;
          });
        })
        .finally(() => {
          if (session === sessionRef.current) {
            for (const key of requestedKeys) {
              inFlightKeysRef.current.delete(key);
            }
          }
        });
    },
    [],
  );

  const getIcon = useCallback(
    (exePath: string | null | undefined): string | null => {
      if (!active) return null;
      const key = normalizeExeIconKey(exePath);
      if (!key) return null;
      return cache.get(key) ?? null;
    },
    [active, cache],
  );

  return { getIcon, requestIcons };
}
