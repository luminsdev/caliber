import { useCallback, useEffect, useRef, useState } from "react";
import { useTauriEvent } from "@/shared/hooks/useTauriEvent";
import { commands, events, type AppError, type AuditEntry } from "@/shared/ipc";

const UNDO_MATCH_WINDOW_MS = 8_000;
const MAX_CONSUMED_IDS = 200;

function recordConsumedId(set: Set<string>, id: string) {
  if (set.has(id)) {
    set.delete(id);
  }
  set.add(id);
  while (set.size > MAX_CONSUMED_IDS) {
    const oldest = set.values().next().value;
    if (oldest === undefined) break;
    set.delete(oldest);
  }
}

export interface UndoableNoticeOptions {
  auditAction?: string;
}

export interface UseUndoableNoticeConfig {
  module: string;
  enabled: boolean;
  onUndoError: (error: AppError) => void;
  onAfterUndo?: () => Promise<void> | void;
}

export interface UseUndoableNoticeResult {
  actionNotice: string | null;
  noticeKey: number;
  undoEntry: AuditEntry | null;
  undoing: boolean;
  emitNotice: (message: string, options?: UndoableNoticeOptions) => void;
  triggerUndo: () => Promise<void>;
  clearActionNotice: () => void;
}

interface PendingMatch {
  action: string;
  createdAt: number;
}

interface RecentUndoCandidate {
  entry: AuditEntry;
  receivedAt: number;
}

export function useUndoableNotice({
  module,
  enabled,
  onUndoError,
  onAfterUndo,
}: UseUndoableNoticeConfig): UseUndoableNoticeResult {
  const [prevEnabled, setPrevEnabled] = useState(enabled);
  const [actionNotice, setActionNotice] = useState<string | null>(null);
  const [noticeKey, setNoticeKey] = useState(0);
  const [undoEntry, setUndoEntry] = useState<AuditEntry | null>(null);
  const [undoing, setUndoing] = useState(false);

  if (enabled !== prevEnabled) {
    setPrevEnabled(enabled);
    if (!enabled) {
      setActionNotice(null);
      setUndoEntry(null);
      setUndoing(false);
    }
  }

  const mountedRef = useRef(true);
  const enabledRef = useRef(enabled);
  const undoEntryRef = useRef<AuditEntry | null>(null);
  const undoingRef = useRef(false);
  const onUndoErrorRef = useRef(onUndoError);
  const onAfterUndoRef = useRef(onAfterUndo);
  const pendingMatchRef = useRef<PendingMatch | null>(null);
  const latestUndoByActionRef = useRef<Map<string, RecentUndoCandidate>>(
    new Map(),
  );
  const consumedIdsRef = useRef<Set<string>>(new Set());

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  useEffect(() => {
    enabledRef.current = enabled;
    if (!enabled) {
      pendingMatchRef.current = null;
      latestUndoByActionRef.current.clear();
      consumedIdsRef.current.clear();
      undoEntryRef.current = null;
      undoingRef.current = false;
    }
  }, [enabled]);

  useEffect(() => {
    undoEntryRef.current = undoEntry;
  }, [undoEntry]);

  useEffect(() => {
    undoingRef.current = undoing;
  }, [undoing]);

  useEffect(() => {
    onUndoErrorRef.current = onUndoError;
  }, [onUndoError]);

  useEffect(() => {
    onAfterUndoRef.current = onAfterUndo;
  }, [onAfterUndo]);

  useTauriEvent(
    events?.auditLogUpdatedEvent,
    (payload) => {
      if (!enabledRef.current) return;
      const entry = payload.entry;

      // If the currently offered undo toast was reverted elsewhere (e.g. Audit Log), clear its button.
      if (
        entry.outcome === "success" &&
        entry.undoesEntryId &&
        entry.undoesEntryId === undoEntryRef.current?.id
      ) {
        undoEntryRef.current = null;
        setUndoEntry(null);
      }

      if (
        entry.module !== module ||
        entry.outcome !== "success" ||
        entry.undoAction === null
      ) {
        return;
      }

      const now = Date.now();
      latestUndoByActionRef.current.set(entry.action, {
        entry,
        receivedAt: now,
      });

      const pending = pendingMatchRef.current;
      if (
        pending &&
        pending.action === entry.action &&
        now - pending.createdAt <= UNDO_MATCH_WINDOW_MS &&
        !consumedIdsRef.current.has(entry.id)
      ) {
        recordConsumedId(consumedIdsRef.current, entry.id);
        pendingMatchRef.current = null;
        undoEntryRef.current = entry;
        setUndoEntry(entry);
      }
    },
    enabled,
  );

  const emitNotice = useCallback(
    (message: string, options?: UndoableNoticeOptions) => {
      setActionNotice(message);
      setNoticeKey((prev) => prev + 1);
      setUndoing(false);
      undoingRef.current = false;

      const auditAction = options?.auditAction;
      if (!auditAction) {
        pendingMatchRef.current = null;
        undoEntryRef.current = null;
        setUndoEntry(null);
        return;
      }

      const now = Date.now();
      const candidate = latestUndoByActionRef.current.get(auditAction);
      if (
        candidate &&
        now - candidate.receivedAt <= UNDO_MATCH_WINDOW_MS &&
        !consumedIdsRef.current.has(candidate.entry.id)
      ) {
        recordConsumedId(consumedIdsRef.current, candidate.entry.id);
        pendingMatchRef.current = null;
        undoEntryRef.current = candidate.entry;
        setUndoEntry(candidate.entry);
      } else {
        undoEntryRef.current = null;
        setUndoEntry(null);
        pendingMatchRef.current = { action: auditAction, createdAt: now };
      }
    },
    [],
  );

  const clearActionNotice = useCallback(() => {
    pendingMatchRef.current = null;
    undoEntryRef.current = null;
    undoingRef.current = false;
    setActionNotice(null);
    setUndoEntry(null);
    setUndoing(false);
  }, []);

  const triggerUndo = useCallback(async () => {
    const target = undoEntryRef.current;
    if (!target || undoingRef.current || !enabledRef.current) return;

    undoingRef.current = true;
    setUndoing(true);

    try {
      const res = await commands.undoAuditEntry(target.id);
      if (!mountedRef.current || !enabledRef.current) return;

      undoingRef.current = false;
      setUndoing(false);
      pendingMatchRef.current = null;
      undoEntryRef.current = null;
      setUndoEntry(null);

      if (res.status === "ok") {
        setActionNotice(res.data.summary);
        setNoticeKey((prev) => prev + 1);
        await onAfterUndoRef.current?.();
      } else {
        setActionNotice(null);
        onUndoErrorRef.current(res.error);
      }
    } catch (err: unknown) {
      if (!mountedRef.current || !enabledRef.current) return;
      undoingRef.current = false;
      setUndoing(false);
      pendingMatchRef.current = null;
      undoEntryRef.current = null;
      setUndoEntry(null);
      setActionNotice(null);
      onUndoErrorRef.current({
        code: "internal",
        category: "internal",
        message: "Failed to undo the recent action.",
        detail: err instanceof Error ? err.message : String(err),
        recoverable: true,
      });
    }
  }, []);

  return {
    actionNotice: enabled ? actionNotice : null,
    noticeKey,
    undoEntry: enabled ? undoEntry : null,
    undoing: enabled ? undoing : false,
    emitNotice,
    triggerUndo,
    clearActionNotice,
  };
}
