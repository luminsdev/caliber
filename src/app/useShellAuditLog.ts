import { useEffect, useRef, useState } from "react";
import {
  commands,
  events,
  type AppError,
  type AuditEntry,
  type MainSection,
} from "@/shared/ipc";
import { useTauriEvent } from "@/shared/hooks/useTauriEvent";

const AUDIT_ENTRY_LIMIT = 100;

export interface ShellAuditNotice {
  message: string;
  key: number;
  undoEntry: AuditEntry | null;
}

export interface UseShellAuditLogOptions {
  activeSection: MainSection;
  onActionError: (error: AppError | null) => void;
}

export interface UseShellAuditLogResult {
  auditEntries: AuditEntry[];
  loadingAudit: boolean;
  auditError: AppError | null;
  undoingEntryId: string | null;
  auditUndoError: AppError | null;
  shellNotice: ShellAuditNotice | null;
  shellUndoing: boolean;
  loadAuditEntries: () => Promise<void>;
  undoAuditEntry: (
    entry: AuditEntry,
    source: "audit_view" | "shell_toast",
  ) => Promise<void>;
  dismissAuditUndoError: () => void;
  dismissShellNotice: () => void;
}

function formatModuleDisplayName(moduleId: string): string {
  switch (moduleId) {
    case "monitor":
      return "Monitor";
    case "power":
      return "Power";
    case "processes":
      return "Processes";
    case "hygiene":
      return "Hygiene";
    default:
      return moduleId;
  }
}

function formatShellAuditToast(entry: AuditEntry): string {
  switch (entry.action) {
    case "module.disable":
      return `Disabled ${formatModuleDisplayName(entry.target)} module.`;
    case "module.enable":
      return `Enabled ${formatModuleDisplayName(entry.target)} module.`;
    case "fps.enable":
      return "FPS tracking enabled.";
    case "fps.disable":
      return "FPS tracking disabled.";
    case "plan.switch": {
      const planName = entry.target.split(" (")[0]?.trim() || entry.target;
      return `Switched power plan to ${planName}.`;
    }
    case "keep_awake.start":
      return `Keep Awake enabled (${entry.target}).`;
    case "startup.disable":
      return `Disabled "${entry.target}" at sign-in.`;
    case "startup.restore":
      return `Enabled "${entry.target}" at sign-in.`;
    case "sign_in.enable":
      return "Caliber starts when you sign in.";
    case "sign_in.disable":
      return "Caliber no longer starts when you sign in.";
    case "process.tame":
      return `Enabled Efficiency mode for ${entry.target}.`;
    case "process.priority":
      return `Updated priority for ${entry.target}.`;
    case "session.start":
      return `Started ${entry.target}.`;
    case "session.switch":
      return `Switched session to ${entry.target}.`;
    case "session.end":
      return `Ended ${entry.target}.`;
    case "session.recover_restore":
      return `Restored baseline from ${entry.target}.`;
    case "session.recover_dismiss":
      return `Dismissed recovered session (${entry.target}).`;
    case "session.recover_resolved":
      return `Resolved recovered session (${entry.target}).`;
    case "session.profiles_update":
      return "Saved Session Mode app rules.";
    default:
      return `Applied ${entry.target}.`;
  }
}

function mergeAuditEntries(
  primary: readonly AuditEntry[],
  secondary: readonly AuditEntry[],
  limit = AUDIT_ENTRY_LIMIT,
): AuditEntry[] {
  const seen = new Set<string>();
  const merged: AuditEntry[] = [];

  for (const entry of primary) {
    if (seen.has(entry.id)) continue;
    seen.add(entry.id);
    merged.push(entry);
    if (merged.length >= limit) return merged;
  }

  for (const entry of secondary) {
    if (seen.has(entry.id)) continue;
    seen.add(entry.id);
    merged.push(entry);
    if (merged.length >= limit) return merged;
  }

  return merged;
}

export function useShellAuditLog({
  activeSection,
  onActionError,
}: UseShellAuditLogOptions): UseShellAuditLogResult {
  const [auditEntries, setAuditEntries] = useState<AuditEntry[]>([]);
  const [loadingAudit, setLoadingAudit] = useState(true);
  const [auditError, setAuditError] = useState<AppError | null>(null);
  const [undoingEntryId, setUndoingEntryId] = useState<string | null>(null);
  const [auditUndoError, setAuditUndoError] = useState<AppError | null>(null);
  const [shellNotice, setShellNotice] = useState<ShellAuditNotice | null>(null);
  const [shellUndoing, setShellUndoing] = useState(false);

  const mountedRef = useRef(true);
  const auditLoadSeqRef = useRef(0);
  const auditInFlightRef = useRef(false);
  const pendingAuditEventsRef = useRef<AuditEntry[]>([]);
  const activeSectionRef = useRef<MainSection>(activeSection);
  const shellNoticeRef = useRef<ShellAuditNotice | null>(shellNotice);
  const undoingEntryIdRef = useRef<string | null>(null);
  const shellNoticeKeyRef = useRef(0);
  const onActionErrorRef = useRef(onActionError);

  useEffect(() => {
    activeSectionRef.current = activeSection;
  }, [activeSection]);

  useEffect(() => {
    shellNoticeRef.current = shellNotice;
  }, [shellNotice]);

  useEffect(() => {
    onActionErrorRef.current = onActionError;
  }, [onActionError]);

  const loadAuditEntries = async () => {
    const seq = ++auditLoadSeqRef.current;
    if (!auditInFlightRef.current) {
      pendingAuditEventsRef.current = [];
    }
    auditInFlightRef.current = true;
    setLoadingAudit(true);
    setAuditError(null);
    try {
      const result = await commands.listAuditEntries(AUDIT_ENTRY_LIMIT);
      if (!mountedRef.current || seq !== auditLoadSeqRef.current) return;
      if (result.status === "ok") {
        const arrivals = pendingAuditEventsRef.current;
        setAuditEntries(mergeAuditEntries(arrivals, result.data));
        setAuditError(null);
      } else {
        setAuditError(result.error);
      }
    } finally {
      if (mountedRef.current && seq === auditLoadSeqRef.current) {
        pendingAuditEventsRef.current = [];
        auditInFlightRef.current = false;
        setLoadingAudit(false);
      }
    }
  };

  useEffect(() => {
    mountedRef.current = true;
    let cancelled = false;
    const auditSeq = ++auditLoadSeqRef.current;
    if (!auditInFlightRef.current) {
      pendingAuditEventsRef.current = [];
    }
    auditInFlightRef.current = true;

    const hydrate = async () => {
      try {
        const auditResult = await commands.listAuditEntries(AUDIT_ENTRY_LIMIT);
        if (cancelled || auditSeq !== auditLoadSeqRef.current) return;

        if (auditResult.status === "ok") {
          const arrivals = pendingAuditEventsRef.current;
          setAuditEntries(mergeAuditEntries(arrivals, auditResult.data));
          setAuditError(null);
        } else {
          setAuditError(auditResult.error);
        }
      } finally {
        if (!cancelled && auditSeq === auditLoadSeqRef.current) {
          pendingAuditEventsRef.current = [];
          auditInFlightRef.current = false;
          setLoadingAudit(false);
        }
      }
    };

    void hydrate();
    return () => {
      cancelled = true;
      mountedRef.current = false;
      if (auditSeq === auditLoadSeqRef.current) {
        auditLoadSeqRef.current += 1;
        pendingAuditEventsRef.current = [];
        auditInFlightRef.current = false;
      }
    };
  }, []);

  useTauriEvent(events.auditLogUpdatedEvent, (payload) => {
    const entry = payload.entry;
    if (auditInFlightRef.current) {
      pendingAuditEventsRef.current = mergeAuditEntries(
        [entry],
        pendingAuditEventsRef.current,
      );
    }
    setAuditEntries((prev) => mergeAuditEntries([entry], prev));

    if (
      entry.outcome === "success" &&
      entry.undoesEntryId &&
      shellNoticeRef.current?.undoEntry?.id === entry.undoesEntryId
    ) {
      setShellNotice((prev) => (prev ? { ...prev, undoEntry: null } : null));
    }

    if (entry.outcome === "success" && entry.undoAction !== null) {
      const currentTab = activeSectionRef.current;
      const handledByActiveModuleView =
        (currentTab === "power" && entry.module === "power") ||
        (currentTab === "processes" && entry.module === "processes") ||
        (currentTab === "hygiene" && entry.module === "hygiene") ||
        (currentTab === "calibration" && entry.action === "keep_awake.start");
      if (!handledByActiveModuleView) {
        shellNoticeKeyRef.current += 1;
        setShellUndoing(false);
        setShellNotice({
          message: formatShellAuditToast(entry),
          key: shellNoticeKeyRef.current,
          undoEntry: entry,
        });
      }
    }
  });

  useTauriEvent(events.auditLogSnapshotEvent, (payload) => {
    if (auditInFlightRef.current) {
      pendingAuditEventsRef.current = mergeAuditEntries(
        payload.entries,
        pendingAuditEventsRef.current,
      );
    }
    setAuditEntries((prev) => mergeAuditEntries(payload.entries, prev));
    setAuditError(null);
  });

  const undoAuditEntry = async (
    entry: AuditEntry,
    source: "audit_view" | "shell_toast",
  ) => {
    if (undoingEntryIdRef.current !== null) return;
    undoingEntryIdRef.current = entry.id;
    setUndoingEntryId(entry.id);
    if (source === "shell_toast") {
      setShellUndoing(true);
    }
    setAuditUndoError(null);
    onActionErrorRef.current(null);

    try {
      const result = await commands.undoAuditEntry(entry.id);
      if (!mountedRef.current) return;
      if (result.status === "ok") {
        setAuditEntries((prev) =>
          mergeAuditEntries([result.data.undoEntry], prev),
        );
        shellNoticeKeyRef.current += 1;
        setShellNotice({
          message: result.data.summary,
          key: shellNoticeKeyRef.current,
          undoEntry: null,
        });
      } else {
        if (source === "audit_view") {
          setAuditUndoError(result.error);
        } else {
          setShellNotice(null);
          onActionErrorRef.current(result.error);
        }
      }
    } catch (err: unknown) {
      if (!mountedRef.current) return;
      const fallbackError: AppError = {
        code: "internal",
        category: "internal",
        message: "Failed to undo the selected audit entry.",
        detail: err instanceof Error ? err.message : String(err),
        recoverable: true,
      };
      if (source === "audit_view") {
        setAuditUndoError(fallbackError);
      } else {
        setShellNotice(null);
        onActionErrorRef.current(fallbackError);
      }
    } finally {
      undoingEntryIdRef.current = null;
      if (mountedRef.current) {
        setUndoingEntryId(null);
        setShellUndoing(false);
      }
    }
  };

  return {
    auditEntries,
    loadingAudit,
    auditError,
    undoingEntryId,
    auditUndoError,
    shellNotice,
    shellUndoing,
    loadAuditEntries,
    undoAuditEntry,
    dismissAuditUndoError: () => setAuditUndoError(null),
    dismissShellNotice: () => setShellNotice(null),
  };
}
