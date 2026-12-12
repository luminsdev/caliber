import { useEffect, useRef } from "react";

export interface TauriEventSource<T> {
  listen: (cb: (event: { payload: T }) => void) => Promise<() => void>;
}

export function useTauriEvent<T>(
  eventSource: TauriEventSource<T> | undefined,
  handler: (payload: T) => void,
  enabled = true,
): void {
  const handlerRef = useRef(handler);

  useEffect(() => {
    handlerRef.current = handler;
  }, [handler]);

  useEffect(() => {
    if (!enabled || !eventSource) return;

    let active = true;
    let unlisten: (() => void) | undefined;

    void eventSource
      .listen((event) => {
        if (active) {
          handlerRef.current(event.payload);
        }
      })
      .then((stop) => {
        if (active) {
          unlisten = stop;
        } else {
          stop();
        }
      })
      .catch((error: unknown) => {
        console.warn("Failed to subscribe to Tauri event:", error);
      });

    return () => {
      active = false;
      unlisten?.();
    };
  }, [eventSource, enabled]);
}
