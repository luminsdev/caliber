import { useCallback, useEffect, useRef, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";

function hasTauriRuntime(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

function logWindowError(action: string, error: unknown): void {
  console.warn(`Window action "${action}" failed:`, error);
}

export interface WindowControls {
  isMaximized: boolean;
  minimize: () => void;
  toggleMaximize: () => void;
  close: () => void;
}

export function useWindowControls(): WindowControls {
  const [isMaximized, setIsMaximized] = useState(false);
  const seqRef = useRef(0);
  const activeRef = useRef(true);

  useEffect(() => {
    activeRef.current = true;
    if (!hasTauriRuntime()) {
      return () => {
        activeRef.current = false;
      };
    }

    let effectActive = true;
    const win = getCurrentWindow();

    const syncMaximized = (action: string) => {
      const seq = ++seqRef.current;
      void win
        .isMaximized()
        .then((value) => {
          if (effectActive && activeRef.current && seq === seqRef.current) {
            setIsMaximized(value);
          }
        })
        .catch((error: unknown) => logWindowError(action, error));
    };

    syncMaximized("isMaximized");

    let unlisten: (() => void) | undefined;
    void win
      .onResized(() => {
        syncMaximized("onResized");
      })
      .then((fn) => {
        if (effectActive) {
          unlisten = fn;
        } else {
          fn();
        }
      })
      .catch((error: unknown) => logWindowError("subscribeResize", error));

    return () => {
      effectActive = false;
      activeRef.current = false;
      unlisten?.();
    };
  }, []);

  const minimize = useCallback(() => {
    if (!hasTauriRuntime()) return;
    void getCurrentWindow()
      .minimize()
      .catch((error: unknown) => logWindowError("minimize", error));
  }, []);

  const toggleMaximize = useCallback(() => {
    if (!hasTauriRuntime()) return;
    const seq = ++seqRef.current;
    const win = getCurrentWindow();
    void win
      .toggleMaximize()
      .then(() => win.isMaximized())
      .then((value) => {
        if (activeRef.current && seq === seqRef.current) {
          setIsMaximized(value);
        }
      })
      .catch((error: unknown) => logWindowError("toggleMaximize", error));
  }, []);

  const close = useCallback(() => {
    if (!hasTauriRuntime()) return;
    void getCurrentWindow()
      .close()
      .catch((error: unknown) => logWindowError("close", error));
  }, []);

  return {
    isMaximized,
    minimize,
    toggleMaximize,
    close,
  };
}
