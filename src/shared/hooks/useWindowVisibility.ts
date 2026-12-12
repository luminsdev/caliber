import { useEffect, useRef, useState } from "react";
import { commands, events } from "@/shared/ipc";
import { useTauriEvent } from "./useTauriEvent";

function readDocumentVisible(): boolean {
  return (
    typeof document === "undefined" || document.visibilityState !== "hidden"
  );
}

function hasHostVisibilityQuery(): boolean {
  return typeof commands?.getWindowVisibility === "function";
}

/**
 * Tracks whether the current Tauri window is actively visible by combining
 * browser `document.visibilityState`, initial host visibility hydration
 * (`get_window_visibility`), and Rust-emitted `windowVisibilityEvent`.
 *
 * WebView2 windows hidden via Win32 `ShowWindow(SW_HIDE)` (e.g., launch with
 * `start_minimized = true`, close-to-tray, or Mini Mode hide) do not
 * consistently flip `document.visibilityState` to `"hidden"`, so hydrating and
 * subscribing to the host state guarantees zero background polling while hidden.
 */
export function useWindowVisibility(): boolean {
  const [docVisible, setDocVisible] = useState<boolean>(readDocumentVisible);
  // Start `false` when the host query is available so `start_minimized = true`
  // never fires a background poll before initial host visibility hydrates.
  const [hostVisible, setHostVisible] = useState<boolean>(
    () => !hasHostVisibilityQuery(),
  );
  const hostEventArrivedRef = useRef(false);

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

  useEffect(() => {
    if (!hasHostVisibilityQuery()) {
      return;
    }
    let active = true;
    void commands
      .getWindowVisibility()
      .then((res) => {
        if (!active || hostEventArrivedRef.current) return;
        if (res.status === "ok") {
          setHostVisible(res.data);
        } else {
          setHostVisible(true);
        }
      })
      .catch(() => {
        if (!active || hostEventArrivedRef.current) return;
        setHostVisible(true);
      });

    return () => {
      active = false;
    };
  }, []);

  useTauriEvent(events?.windowVisibilityEvent, (payload) => {
    hostEventArrivedRef.current = true;
    setHostVisible(payload.visible);
  });

  return docVisible && hostVisible;
}
