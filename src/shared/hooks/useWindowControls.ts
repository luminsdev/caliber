import { useEffect, useState } from "react";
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
  startDragging: () => void;
}

export function useWindowControls(): WindowControls {
  const [isMaximized, setIsMaximized] = useState(false);

  useEffect(() => {
    if (!hasTauriRuntime()) return;

    let active = true;
    const win = getCurrentWindow();

    void win
      .isMaximized()
      .then((value) => {
        if (active) setIsMaximized(value);
      })
      .catch((error: unknown) => logWindowError("isMaximized", error));

    let unlisten: (() => void) | undefined;
    void win
      .onResized(() => {
        void win
          .isMaximized()
          .then((value) => {
            if (active) setIsMaximized(value);
          })
          .catch((error: unknown) => logWindowError("onResized", error));
      })
      .then((fn) => {
        if (active) {
          unlisten = fn;
        } else {
          fn();
        }
      })
      .catch((error: unknown) => logWindowError("subscribeResize", error));

    return () => {
      active = false;
      unlisten?.();
    };
  }, []);

  const minimize = () => {
    if (!hasTauriRuntime()) return;
    void getCurrentWindow()
      .minimize()
      .catch((error: unknown) => logWindowError("minimize", error));
  };

  const toggleMaximize = () => {
    if (!hasTauriRuntime()) return;
    void getCurrentWindow()
      .toggleMaximize()
      .then(() => getCurrentWindow().isMaximized())
      .then((value) => setIsMaximized(value))
      .catch((error: unknown) => logWindowError("toggleMaximize", error));
  };

  const close = () => {
    if (!hasTauriRuntime()) return;
    void getCurrentWindow()
      .close()
      .catch((error: unknown) => logWindowError("close", error));
  };

  const startDragging = () => {
    if (!hasTauriRuntime()) return;
    void getCurrentWindow()
      .startDragging()
      .catch((error: unknown) => logWindowError("startDragging", error));
  };

  return {
    isMaximized,
    minimize,
    toggleMaximize,
    close,
    startDragging,
  };
}
