import { useEffect, useRef } from "react";
import { commands } from "@/shared/ipc";

const CHECK_INTERVAL_MS = 500;

/** Calls `onExit` once when the process ends. Checks only while a process is given. */
export function useProcessExit(
  process: { pid: number; creationTime: string | null } | null,
  onExit: () => void,
): void {
  const onExitRef = useRef(onExit);
  useEffect(() => {
    onExitRef.current = onExit;
  }, [onExit]);

  useEffect(() => {
    if (process === null) return;
    let stopped = false;
    let timerId = 0;

    const check = async () => {
      const result = await commands.isProcessRunning(
        process.pid,
        process.creationTime,
      );
      if (stopped) return;
      if (result.status === "ok" && !result.data) {
        onExitRef.current();
        return;
      }
      timerId = window.setTimeout(() => void check(), CHECK_INTERVAL_MS);
    };
    timerId = window.setTimeout(() => void check(), CHECK_INTERVAL_MS);

    return () => {
      stopped = true;
      window.clearTimeout(timerId);
    };
  }, [process]);
}
