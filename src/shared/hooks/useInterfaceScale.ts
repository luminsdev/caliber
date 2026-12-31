import { useEffect, useRef, useSyncExternalStore } from "react";
import { getCurrentWebview } from "@tauri-apps/api/webview";

/** 1.25 is the largest size that still fits the smallest window. */
export const INTERFACE_SCALES = [0.9, 1, 1.1, 1.25] as const;

export type InterfaceScale = (typeof INTERFACE_SCALES)[number];

export const DEFAULT_INTERFACE_SCALE: InterfaceScale = 1;

const STORAGE_KEY = "caliber:interface-scale";

const listeners = new Set<() => void>();

function readStoredScale(): InterfaceScale {
  try {
    const stored = Number(window.localStorage.getItem(STORAGE_KEY));
    return (
      INTERFACE_SCALES.find((scale) => scale === stored) ??
      DEFAULT_INTERFACE_SCALE
    );
  } catch {
    return DEFAULT_INTERFACE_SCALE;
  }
}

/** Kept here too, so the choice still works for this run if storage is not available. */
let current: InterfaceScale | null = null;

function getScale(): InterfaceScale {
  current ??= readStoredScale();
  return current;
}

function subscribe(listener: () => void): () => void {
  // Another window changed it.
  const onStorage = (event: StorageEvent) => {
    if (event.key !== STORAGE_KEY && event.key !== null) return;
    current = readStoredScale();
    listener();
  };
  listeners.add(listener);
  window.addEventListener("storage", onStorage);
  return () => {
    listeners.delete(listener);
    window.removeEventListener("storage", onStorage);
  };
}

export function setInterfaceScale(scale: InterfaceScale): void {
  current = scale;
  try {
    window.localStorage.setItem(STORAGE_KEY, String(scale));
  } catch {
    // Ignore storage access errors in restricted webview contexts.
  }
  for (const listener of listeners) listener();
}

/** Moves one size up (1) or down (-1), and stops at the ends. */
export function stepInterfaceScale(direction: 1 | -1): void {
  const next = INTERFACE_SCALES[INTERFACE_SCALES.indexOf(getScale()) + direction];
  if (next !== undefined) setInterfaceScale(next);
}

export function useInterfaceScale(): InterfaceScale {
  return useSyncExternalStore(subscribe, getScale);
}

/** Zooms this window to the chosen size. It comes on top of the Windows display scale. */
export function useApplyInterfaceScale(): void {
  const scale = useInterfaceScale();
  const appliedRef = useRef<InterfaceScale>(DEFAULT_INTERFACE_SCALE);

  useEffect(() => {
    if (appliedRef.current === scale) return;
    appliedRef.current = scale;
    void (async () => {
      try {
        await getCurrentWebview().setZoom(scale);
      } catch {
        // The window keeps its size. Every control still works.
      }
    })();
  }, [scale]);
}
