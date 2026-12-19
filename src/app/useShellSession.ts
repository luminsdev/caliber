import { useEffect, useRef, useState } from "react";
import {
  commands,
  events,
  type AppConfig,
  type AppError,
  type SessionModeId,
  type SessionProfilesConfig,
  type SessionState,
} from "@/shared/ipc";
import { useTauriEvent } from "@/shared/hooks/useTauriEvent";

export interface ShellSessionNotice {
  message: string;
  key: number;
  tone: "ok" | "info" | "warn";
  details?: string[];
}

export interface UseShellSessionOptions {
  bootstrapSession: SessionState | null;
  onActionError: (error: AppError | null) => void;
  onConfigUpdated: (config: AppConfig) => void;
  onNoticePushed?: () => void;
}

export interface UseShellSessionResult {
  session: SessionState;
  busySession: boolean;
  savingSessionProfiles: boolean;
  sessionNotice: ShellSessionNotice | null;
  startSessionMode: (mode: SessionModeId) => Promise<boolean>;
  endSessionMode: () => Promise<boolean>;
  dismissRecoveredSession: () => Promise<boolean>;
  updateSessionProfiles: (profiles: SessionProfilesConfig) => Promise<void>;
  dismissSessionNotice: () => void;
}

const IDLE_SESSION: SessionState = {
  status: "idle",
  mode: null,
  startedAt: null,
  knobs: [],
  notice: null,
};

export function useShellSession({
  bootstrapSession,
  onActionError,
  onConfigUpdated,
  onNoticePushed,
}: UseShellSessionOptions): UseShellSessionResult {
  const [liveSession, setLiveSession] = useState<SessionState | null>(null);
  const [busySession, setBusySession] = useState(false);
  const [savingSessionProfiles, setSavingSessionProfiles] = useState(false);
  const [sessionNotice, setSessionNotice] = useState<ShellSessionNotice | null>(
    null,
  );

  const mountedRef = useRef(true);
  const busyRef = useRef(false);
  const savingProfilesRef = useRef(false);
  const noticeKeyRef = useRef(0);
  const onActionErrorRef = useRef(onActionError);
  const onConfigUpdatedRef = useRef(onConfigUpdated);
  const onNoticePushedRef = useRef(onNoticePushed);

  useEffect(() => {
    onActionErrorRef.current = onActionError;
  }, [onActionError]);

  useEffect(() => {
    onConfigUpdatedRef.current = onConfigUpdated;
  }, [onConfigUpdated]);

  useEffect(() => {
    onNoticePushedRef.current = onNoticePushed;
  }, [onNoticePushed]);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  useTauriEvent(events.sessionStateEvent, (payload) => {
    setLiveSession(payload.session);
  });

  const session = liveSession ?? bootstrapSession ?? IDLE_SESSION;

  const pushNotice = (
    message: string,
    tone: "ok" | "info" | "warn" = "ok",
    details?: string[],
  ) => {
    onNoticePushedRef.current?.();
    noticeKeyRef.current += 1;
    setSessionNotice({
      message,
      key: noticeKeyRef.current,
      tone,
      details,
    });
  };

  const startSessionMode = async (mode: SessionModeId): Promise<boolean> => {
    if (busyRef.current) return false;
    busyRef.current = true;
    setBusySession(true);
    onActionErrorRef.current(null);
    try {
      const result = await commands.startSessionMode(mode);
      if (!mountedRef.current) return false;
      if (result.status === "ok") {
        setLiveSession(result.data.session);
        const warningSuffix =
          result.data.warnings.length > 0
            ? ` (${result.data.warnings.length} ${result.data.warnings.length === 1 ? "warning" : "warnings"})`
            : "";
        pushNotice(
          `${result.data.summary}${warningSuffix}`,
          result.data.warnings.length > 0 ? "warn" : "ok",
          result.data.warnings.length > 0 ? result.data.warnings : undefined,
        );
        return true;
      } else {
        onActionErrorRef.current(result.error);
        return false;
      }
    } finally {
      busyRef.current = false;
      if (mountedRef.current) {
        setBusySession(false);
      }
    }
  };

  const endSessionMode = async (): Promise<boolean> => {
    if (busyRef.current) return false;
    busyRef.current = true;
    setBusySession(true);
    onActionErrorRef.current(null);
    try {
      const result = await commands.endSessionMode();
      if (!mountedRef.current) return false;
      if (result.status === "ok") {
        setLiveSession(result.data.session);
        const warningSuffix =
          result.data.warnings.length > 0
            ? ` (${result.data.warnings.length} ${result.data.warnings.length === 1 ? "warning" : "warnings"})`
            : "";
        pushNotice(
          `${result.data.summary}${warningSuffix}`,
          result.data.warnings.length > 0 ? "warn" : "ok",
          result.data.warnings.length > 0 ? result.data.warnings : undefined,
        );
        return true;
      } else {
        onActionErrorRef.current(result.error);
        return false;
      }
    } finally {
      busyRef.current = false;
      if (mountedRef.current) {
        setBusySession(false);
      }
    }
  };

  const dismissRecoveredSession = async (): Promise<boolean> => {
    if (busyRef.current) return false;
    busyRef.current = true;
    setBusySession(true);
    onActionErrorRef.current(null);
    try {
      const result = await commands.dismissRecoveredSession();
      if (!mountedRef.current) return false;
      if (result.status === "ok") {
        setLiveSession(result.data);
        pushNotice(
          "Kept current system settings and cleared recovered session.",
          "info",
        );
        return true;
      } else {
        onActionErrorRef.current(result.error);
        return false;
      }
    } finally {
      busyRef.current = false;
      if (mountedRef.current) {
        setBusySession(false);
      }
    }
  };

  const updateSessionProfiles = async (profiles: SessionProfilesConfig) => {
    if (savingProfilesRef.current) return;
    savingProfilesRef.current = true;
    setSavingSessionProfiles(true);
    onActionErrorRef.current(null);
    try {
      const result = await commands.updateSessionProfiles(profiles);
      if (!mountedRef.current) return;
      if (result.status === "ok") {
        onConfigUpdatedRef.current(result.data);
        pushNotice("Saved Session Mode app rules.", "ok");
      } else {
        onActionErrorRef.current(result.error);
      }
    } finally {
      savingProfilesRef.current = false;
      if (mountedRef.current) {
        setSavingSessionProfiles(false);
      }
    }
  };

  return {
    session,
    busySession,
    savingSessionProfiles,
    sessionNotice,
    startSessionMode,
    endSessionMode,
    dismissRecoveredSession,
    updateSessionProfiles,
    dismissSessionNotice: () => setSessionNotice(null),
  };
}
