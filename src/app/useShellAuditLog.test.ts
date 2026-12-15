import { act, renderHook, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type {
  AppError,
  AuditEntry,
  AuditLogSnapshotEvent,
  AuditLogUpdatedEvent,
  MainSection,
} from "@/shared/ipc";

const mockCommands = vi.hoisted(() => ({
  listAuditEntries: vi.fn(),
  undoAuditEntry: vi.fn(),
}));

const mockEvents = vi.hoisted(() => ({
  auditLogUpdatedEvent: { listen: vi.fn() },
  auditLogSnapshotEvent: { listen: vi.fn() },
}));

vi.mock("@/shared/ipc", () => ({
  commands: mockCommands,
  events: mockEvents,
}));

import { useShellAuditLog } from "./useShellAuditLog";

function makeEntry(overrides: Partial<AuditEntry> & { id: string }): AuditEntry {
  return {
    timestamp: "2026-12-15T10:00:00Z",
    module: "power",
    action: "keep_awake.start",
    target: "30m",
    dryRun: false,
    outcome: "success",
    undoHint: "Stop Keep Awake",
    undoAction: { kind: "stop_keep_awake" },
    undoesEntryId: null,
    errorCode: null,
    ...overrides,
  };
}

describe("useShellAuditLog", () => {
  let emitAudit:
    | ((event: { payload: AuditLogUpdatedEvent }) => void)
    | undefined;
  let emitSnapshot:
    | ((event: { payload: AuditLogSnapshotEvent }) => void)
    | undefined;

  beforeEach(() => {
    vi.clearAllMocks();
    emitAudit = undefined;
    emitSnapshot = undefined;

    mockEvents.auditLogUpdatedEvent.listen.mockImplementation((cb) => {
      emitAudit = cb;
      return Promise.resolve(() => {});
    });
    mockEvents.auditLogSnapshotEvent.listen.mockImplementation((cb) => {
      emitSnapshot = cb;
      return Promise.resolve(() => {});
    });
    mockCommands.listAuditEntries.mockResolvedValue({
      status: "ok",
      data: [] satisfies AuditEntry[],
    });
  });

  it("shows cross-tab undo notice only when the active section is not the entry's module and clears undo button when reverted elsewhere", async () => {
    const onActionError = vi.fn();
    const { result, rerender } = renderHook(
      ({ activeSection }: { activeSection: MainSection }) =>
        useShellAuditLog({ activeSection, onActionError }),
      { initialProps: { activeSection: "power" as MainSection } },
    );

    await waitFor(() => {
      expect(emitAudit).toBeDefined();
    });

    // While viewing Power, a Power undoable entry is handled by PowerView itself.
    act(() => {
      emitAudit?.({
        payload: { entry: makeEntry({ id: "power-1", module: "power" }) },
      });
    });
    expect(result.current.shellNotice).toBeNull();

    // While viewing Calibration, keep_awake.start is handled inline by CalibrationView itself.
    rerender({ activeSection: "calibration" });
    act(() => {
      emitAudit?.({
        payload: {
          entry: makeEntry({
            id: "cal-ka-1",
            module: "power",
            action: "keep_awake.start",
          }),
        },
      });
    });
    expect(result.current.shellNotice).toBeNull();

    // Switch to Monitor -> Power undoable entry now surfaces a shell toast.
    rerender({ activeSection: "monitor" });
    act(() => {
      emitAudit?.({
        payload: { entry: makeEntry({ id: "power-2", module: "power" }) },
      });
    });
    expect(result.current.shellNotice?.message).toBe(
      "Keep Awake enabled (30m).",
    );
    expect(result.current.shellNotice?.undoEntry?.id).toBe("power-2");

    // Reverted elsewhere (e.g. via CLI or another view) -> strips undo action button from active toast.
    act(() => {
      emitAudit?.({
        payload: {
          entry: makeEntry({
            id: "power-2-undo",
            action: "keep_awake.start.undo",
            undoAction: null,
            undoesEntryId: "power-2",
          }),
        },
      });
    });
    expect(result.current.shellNotice?.undoEntry).toBeNull();
  });

  it("routes shell_toast undo failures to onActionError and audit_view failures to auditUndoError without firing after unmount", async () => {
    const undoError: AppError = {
      code: "unavailable",
      category: "user",
      message: "Entry already reverted",
      detail: null,
      recoverable: true,
    };

    const onActionError = vi.fn();
    const { result, unmount } = renderHook(() =>
      useShellAuditLog({ activeSection: "audit", onActionError }),
    );

    await waitFor(() => {
      expect(emitSnapshot).toBeDefined();
    });

    const target = makeEntry({ id: "entry-1" });
    mockCommands.undoAuditEntry.mockResolvedValueOnce({
      status: "error",
      error: undoError,
    });
    await act(async () => {
      await result.current.undoAuditEntry(target, "audit_view");
    });
    expect(result.current.auditUndoError).toEqual(undoError);

    mockCommands.undoAuditEntry.mockResolvedValueOnce({
      status: "error",
      error: undoError,
    });
    await act(async () => {
      await result.current.undoAuditEntry(target, "shell_toast");
    });
    expect(onActionError).toHaveBeenLastCalledWith(undoError);

    // Late rejection after unmount must be silently ignored.
    let resolveLateUndo!: (value: { status: "error"; error: AppError }) => void;
    mockCommands.undoAuditEntry.mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          resolveLateUndo = resolve;
        }),
    );
    let undoPromise!: Promise<void>;
    act(() => {
      undoPromise = result.current.undoAuditEntry(target, "shell_toast");
    });
    onActionError.mockClear();
    unmount();

    await act(async () => {
      resolveLateUndo({ status: "error", error: undoError });
      await undoPromise;
    });
    expect(onActionError).not.toHaveBeenCalled();
  });
});
