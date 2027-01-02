import { useEffect, useRef, useState } from "react";
import {
  commands,
  events,
  type AppError,
  type LaunchAtSignIn,
} from "@/shared/ipc";
import { useTauriEvent } from "@/shared/hooks/useTauriEvent";

export interface UseLaunchAtSignInResult {
  /** Null until Windows has answered, and after it could not be read. */
  state: LaunchAtSignIn | null;
  saving: boolean;
  error: AppError | null;
  change: (enabled: boolean) => Promise<void>;
  dismissError: () => void;
}

/**
 * Reads the sign-in registration from Windows. Task Manager and Startup Manager can change it
 * too, so it is read again when the window gets focus and when an entry is changed or undone.
 */
export function useLaunchAtSignIn(): UseLaunchAtSignInResult {
  const [state, setState] = useState<LaunchAtSignIn | null>(null);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<AppError | null>(null);
  const seqRef = useRef(0);
  const mountedRef = useRef(true);

  const refresh = async (preserveError = false) => {
    const seq = ++seqRef.current;
    const result = await commands.getLaunchAtSignIn();
    if (!mountedRef.current || seq !== seqRef.current) return;
    if (result.status === "ok") {
      setState(result.data);
      if (!preserveError) {
        setError(null);
      }
    } else {
      setState(null);
      setError(result.error);
    }
  };
  const refreshRef = useRef(refresh);
  useEffect(() => {
    refreshRef.current = refresh;
  });

  useEffect(() => {
    mountedRef.current = true;
    const handleFocus = () => void refreshRef.current();
    handleFocus();
    window.addEventListener("focus", handleFocus);
    return () => {
      mountedRef.current = false;
      window.removeEventListener("focus", handleFocus);
    };
  }, []);

  useTauriEvent(events.auditLogUpdatedEvent, ({ entry }) => {
    if (/^(sign_in|startup)\./.test(entry.action)) void refreshRef.current();
  });

  const change = async (enabled: boolean) => {
    const seq = ++seqRef.current;
    setSaving(true);
    setError(null);
    try {
      const result = await commands.setLaunchAtSignIn(enabled);
      if (!mountedRef.current) return;
      if (result.status === "error") {
        setError(result.error);
        void refresh(true);
      } else if (seq === seqRef.current) {
        setState(result.data);
      }
    } finally {
      if (mountedRef.current) setSaving(false);
    }
  };

  return { state, saving, error, change, dismissError: () => setError(null) };
}
