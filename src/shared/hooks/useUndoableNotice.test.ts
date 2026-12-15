import { act, renderHook } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { AppError, AuditEntry, AuditLogUpdatedEvent } from "@/shared/ipc";

const mockCommands = vi.hoisted(() => ({
  undoAuditEntry: vi.fn(),
}));

const { mockEvents, emitAuditEvent } = vi.hoisted(() => {
  let auditCb: ((event: { payload: AuditLogUpdatedEvent }) => void) | null =
    null;
  return {
    mockEvents: {
      auditLogUpdatedEvent: {
        listen: vi.fn(
          async (cb: (event: { payload: AuditLogUpdatedEvent }) => void) => {
            auditCb = cb;
            return () => {
              auditCb = null;
            };
          },
        ),
      },
    },
    emitAuditEvent: (entry: AuditEntry) => {
      auditCb?.({ payload: { entry } });
    },
  };
});

vi.mock("@/shared/ipc", () => ({
  commands: mockCommands,
  events: mockEvents,
}));

import { useUndoableNotice } from "./useUndoableNotice";

function makeAuditEntry(overrides: Partial<AuditEntry> = {}): AuditEntry {
  return {
    id: "audit-10",
    timestamp: "2026-12-15T10:00:00Z",
    module: "power",
    action: "plan.switch",
    target: "High Performance",
    dryRun: false,
    outcome: "success",
    undoHint: "Switch back to Balanced",
    undoAction: {
      kind: "switch_power_plan",
      planGuid: "381b4222-f694-41f0-9685-ff5bb260df2e",
      planName: "Balanced",
    },
    undoesEntryId: null,
    errorCode: null,
    ...overrides,
  };
}

describe("useUndoableNotice", () => {
  beforeEach(() => {
    vi.clearAllMocks();
  });

  it("binds Undo whether auditLogUpdatedEvent arrives before or after emitNotice and runs onAfterUndo", async () => {
    const onUndoError = vi.fn();
    const onAfterUndo = vi.fn().mockResolvedValue(undefined);
    const { result } = renderHook(() =>
      useUndoableNotice({
        module: "power",
        enabled: true,
        onUndoError,
        onAfterUndo,
      }),
    );

    // Case 1: event arrives BEFORE emitNotice resolves.
    const firstEntry = makeAuditEntry({ id: "audit-pre" });
    act(() => {
      emitAuditEvent(firstEntry);
      result.current.emitNotice("Switched power plan to High Performance.", {
        auditAction: "plan.switch",
      });
    });
    expect(result.current.undoEntry?.id).toBe("audit-pre");

    mockCommands.undoAuditEntry.mockResolvedValueOnce({
      status: "ok",
      data: {
        originalEntryId: "audit-pre",
        undoEntry: makeAuditEntry({
          id: "audit-pre-undo",
          undoAction: null,
          undoesEntryId: "audit-pre",
        }),
        summary: "Switched power plan back to Balanced.",
      },
    });

    await act(async () => {
      await result.current.triggerUndo();
    });
    expect(mockCommands.undoAuditEntry).toHaveBeenCalledWith("audit-pre");
    expect(onAfterUndo).toHaveBeenCalledTimes(1);
    expect(result.current.undoEntry).toBeNull();
    expect(result.current.actionNotice).toBe(
      "Switched power plan back to Balanced.",
    );

    // Case 2: emitNotice fires BEFORE auditLogUpdatedEvent arrives.
    act(() => {
      result.current.emitNotice("Keep Awake enabled for 30m.", {
        auditAction: "keep_awake.start",
      });
    });
    expect(result.current.undoEntry).toBeNull();

    const lateEntry = makeAuditEntry({
      id: "audit-post",
      action: "keep_awake.start",
      undoAction: { kind: "stop_keep_awake" },
    });
    act(() => {
      emitAuditEvent(lateEntry);
    });
    expect(result.current.undoEntry?.id).toBe("audit-post");

    // External revert clears the offered Undo button cleanly.
    act(() => {
      emitAuditEvent(
        makeAuditEntry({
          id: "audit-post-external-undo",
          action: "keep_awake.start.undo",
          undoAction: null,
          undoesEntryId: "audit-post",
        }),
      );
    });
    expect(result.current.undoEntry).toBeNull();
  });

  it("surfaces structured error via onUndoError and clears toast when undo fails", async () => {
    const onUndoError = vi.fn();
    const { result } = renderHook(() =>
      useUndoableNotice({
        module: "processes",
        enabled: true,
        onUndoError,
      }),
    );

    act(() => {
      emitAuditEvent(
        makeAuditEntry({
          id: "audit-proc-1",
          module: "processes",
          action: "process.tame",
          undoAction: {
            kind: "untame_processes",
            targetName: "node.exe",
            targets: [
              { pid: 4100, processName: "node.exe", creationTime: "1000" },
            ],
          },
        }),
      );
      result.current.emitNotice("Enabled Efficiency mode for node.exe.", {
        auditAction: "process.tame",
      });
    });

    const err: AppError = {
      code: "process_not_found",
      category: "user",
      message: "Process exited before undo.",
      detail: null,
      recoverable: true,
    };
    mockCommands.undoAuditEntry.mockResolvedValueOnce({
      status: "error",
      error: err,
    });

    await act(async () => {
      await result.current.triggerUndo();
    });

    expect(onUndoError).toHaveBeenCalledWith(err);
    expect(result.current.actionNotice).toBeNull();
    expect(result.current.undoEntry).toBeNull();
  });
});
