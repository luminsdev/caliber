import { useEffect, useState } from "react";
import { events } from "@/shared/ipc";
import { useTauriEvent } from "./useTauriEvent";

function readDocumentVisible(): boolean {
  return (
    typeof document === "undefined" || document.visibilityState !== "hidden"
  );
}

/**
 * Tracks whether the current Tauri window is actively visible by combining
 * browser `document.visibilityState` with Rust-emitted `windowVisibilityEvent`.
 *
 * WebView2 windows hidden via Win32 `ShowWindow(SW_HIDE)` (e.g., close-to-tray
 * or Mini Mode hide) do not consistently flip `document.visibilityState` to
 * `"hidden"`, so subscribing to the host transition guarantees background
 * polling stops reliably with zero overhead.
 */
export function useWindowVisibility(): boolean {
  const [docVisible, setDocVisible] = useState<boolean>(readDocumentVisible);
  const [hostVisible, setHostVisible] = useState<boolean>(true);

  useEffect(() => {
    if (typeof document === "undefined") return;
    const onVisibilityChange = () => {
      setDocVisible(document.visibilityState !== "hidden");
    };
    document.addEventListener("visibilitychange", onVisibilityChange);
    return () => {
      document.removeEventListener("visibilitychange", onVisibilityChange);
    };
  }, []);

  useTauriEvent(events?.windowVisibilityEvent, (payload) => {
    setHostVisible(payload.visible);
  });

  return docVisible && hostVisible;
}
