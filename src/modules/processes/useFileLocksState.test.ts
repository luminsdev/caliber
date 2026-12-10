import { act, renderHook } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { FileLockReport } from "@/shared/ipc";

const mockCommands = vi.hoisted(() => ({
  inspectFileLocks: vi.fn(),
  pickLockTargetPath: vi.fn(),
}));

vi.mock("@/shared/ipc", () => ({
  commands: mockCommands,
}));

import { useFileLocksState } from "./useFileLocksState";

const sampleReport: FileLockReport = {
  queriedPaths: ["C:\\Dev\\target"],
  registeredFileCount: 1,
  discoveredFileCount: 1,
  truncated: false,
  reparseSkippedCount: 0,
  missingPaths: [],
  hasDirectoryInput: true,
  holders: [
    {
      pid: 3120,
      processName: "node.exe",
      displayName: "Node.js",
      exePath: "C:\\Program Files\\nodejs\\node.exe",
      commandLine: "node dev-server.js",
      creationTime: "100200",
      appType: "console",
      serviceName: null,
      protected: false,
      protectedReason: null,
      accessLimited: false,
      tamed: false,
    },
  ],
  capturedAt: "2026-12-10T12:00:00Z",
};

describe("useFileLocksState", () => {
  beforeEach(() => {
    vi.resetAllMocks();
    mockCommands.inspectFileLocks.mockResolvedValue({
      status: "ok",
      data: sampleReport,
    });
    mockCommands.pickLockTargetPath.mockResolvedValue({
      status: "ok",
      data: null,
    });
  });

  it("makes zero IPC calls on mount and inspects on demand while dropping stale responses", async () => {
    let resolveFirst!: (val: { status: "ok"; data: FileLockReport }) => void;
    const firstPromise = new Promise<{ status: "ok"; data: FileLockReport }>(
      (resolve) => {
        resolveFirst = resolve;
      },
    );
    const secondReport: FileLockReport = {
      ...sampleReport,
      queriedPaths: ["C:\\Dev\\second"],
      holders: [],
    };
    mockCommands.inspectFileLocks
      .mockReturnValueOnce(firstPromise)
      .mockResolvedValueOnce({ status: "ok", data: secondReport });

    const { result } = renderHook(() => useFileLocksState(true));
    expect(mockCommands.inspectFileLocks).not.toHaveBeenCalled();

    let p1!: Promise<void>;
    let p2!: Promise<void>;
    await act(async () => {
      p1 = result.current.inspectPaths(["C:\\Dev\\first"]);
      p2 = result.current.inspectPaths(["C:\\Dev\\second"]);
      await p2;
    });
    expect(result.current.report?.queriedPaths).toEqual(["C:\\Dev\\second"]);

    // Resolving the older in-flight response must NOT overwrite the newer report.
    await act(async () => {
      resolveFirst({ status: "ok", data: sampleReport });
      await p1;
    });
    expect(result.current.report?.queriedPaths).toEqual(["C:\\Dev\\second"]);
  });

  it("handles picker cancel cleanly without error or inspection, and auto-inspects when picked", async () => {
    const { result } = renderHook(() => useFileLocksState(true));

    await act(async () => {
      await result.current.pickPath(true);
    });
    expect(mockCommands.pickLockTargetPath).toHaveBeenCalledWith(true);
    expect(mockCommands.inspectFileLocks).not.toHaveBeenCalled();
    expect(result.current.error).toBeNull();

    mockCommands.pickLockTargetPath.mockResolvedValueOnce({
      status: "ok",
      data: "C:\\Dev\\target",
    });
    await act(async () => {
      await result.current.pickPath(true);
    });
    expect(result.current.inputText).toBe("C:\\Dev\\target");
    expect(mockCommands.inspectFileLocks).toHaveBeenCalledWith([
      "C:\\Dev\\target",
    ]);
    expect(result.current.report).toEqual(sampleReport);
  });

  it("updates matching holder tamed state in place and resets all state when deactivated", async () => {
    const { result, rerender } = renderHook(
      ({ active }) => useFileLocksState(active),
      { initialProps: { active: true } },
    );

    await act(async () => {
      await result.current.inspectPaths(["C:\\Dev\\a", "C:\\Dev\\b"]);
    });
    expect(result.current.batchPaths).toEqual(["C:\\Dev\\a", "C:\\Dev\\b"]);
    expect(result.current.report?.holders[0]?.tamed).toBe(false);

    act(() => {
      result.current.updateHolderTamed(3120, "100200", true);
    });
    expect(result.current.report?.holders[0]?.tamed).toBe(true);

    rerender({ active: false });
    expect(result.current.report).toBeNull();
    expect(result.current.batchPaths).toEqual([]);
    expect(result.current.inputText).toBe("");
    expect(result.current.error).toBeNull();
  });

  it("keeps recheck functional for the displayed batch report after clearBatch", async () => {
    const { result } = renderHook(() => useFileLocksState(true));

    await act(async () => {
      await result.current.inspectPaths(["C:\\Dev\\a", "C:\\Dev\\b"]);
    });
    expect(mockCommands.inspectFileLocks).toHaveBeenCalledTimes(1);

    act(() => {
      result.current.clearBatch();
    });
    expect(result.current.batchPaths).toEqual([]);

    await act(async () => {
      await result.current.recheck();
    });
    expect(mockCommands.inspectFileLocks).toHaveBeenCalledTimes(2);
    expect(mockCommands.inspectFileLocks).toHaveBeenLastCalledWith([
      "C:\\Dev\\a",
      "C:\\Dev\\b",
    ]);
  });
});
