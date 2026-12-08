import { describe, expect, it } from "vitest";
import type { ProcessInfo } from "@/shared/ipc";
import {
  buildCollapsibleTreeRows,
  buildFlatRows,
  formatCpuTenths,
} from "./processTree";

function makeProc(
  pid: number,
  name: string,
  overrides: Partial<ProcessInfo> = {},
): ProcessInfo {
  return {
    pid,
    parentPid: null,
    name,
    exePath: null,
    commandLine: null,
    creationTime: null,
    cpuTenths: 0,
    memoryKb: 10_240,
    priority: "normal",
    protected: false,
    protectedReason: null,
    accessLimited: false,
    listeningPorts: [],
    ...overrides,
  };
}

describe("processTree", () => {
  it("rolls up CPU and memory for collapsed parent nodes and splits when expanded", () => {
    const procs = [
      makeProc(10, "Code.exe", { cpuTenths: 25, memoryKb: 100_000 }),
      makeProc(11, "node.exe", {
        parentPid: 10,
        cpuTenths: 140,
        memoryKb: 50_000,
      }),
      makeProc(12, "rg.exe", {
        parentPid: 11,
        cpuTenths: 35,
        memoryKb: 25_000,
      }),
    ];

    // Default collapsed: only root row visible with full subtree roll-up
    const collapsed = buildCollapsibleTreeRows(
      procs,
      "",
      "memory",
      "desc",
      true,
      new Set(),
    );
    expect(collapsed.rows).toHaveLength(1);
    expect(collapsed.rows[0]?.proc.pid).toBe(10);
    expect(collapsed.rows[0]?.descendantCount).toBe(2);
    expect(collapsed.rows[0]?.displayCpuTenths).toBe(200);
    expect(collapsed.rows[0]?.displayMemoryKb).toBe(175_000);

    // Expanding PID 10 reveals PID 11 (still collapsed with PID 12 rolled into it)
    const partial = buildCollapsibleTreeRows(
      procs,
      "",
      "memory",
      "desc",
      true,
      new Set([10]),
    );
    expect(partial.rows.map((r) => r.proc.pid)).toEqual([10, 11]);
    expect(partial.rows[0]?.displayCpuTenths).toBe(25);
    expect(partial.rows[1]?.displayCpuTenths).toBe(175);
    expect(partial.rows[1]?.displayMemoryKb).toBe(75_000);
  });

  it("auto-expands ancestor chain when searching and marks non-matching parents as context", () => {
    const procs = [
      makeProc(10, "Code.exe"),
      makeProc(11, "node.exe", { parentPid: 10, commandLine: "vite --port 5173" }),
      makeProc(20, "chrome.exe"),
    ];

    const result = buildCollapsibleTreeRows(
      procs,
      "5173",
      "memory",
      "desc",
      true,
      new Set(),
    );

    expect(result.rows.map((r) => r.proc.pid)).toEqual([10, 11]);
    expect(result.rows[0]?.isSearchContext).toBe(true);
    expect(result.rows[1]?.isSearchContext).toBe(false);
  });

  it("handles cyclic parentPid references safely without infinite recursion", () => {
    const procs = [
      makeProc(1, "a.exe", { parentPid: 2, cpuTenths: 10 }),
      makeProc(2, "b.exe", { parentPid: 1, cpuTenths: 20 }),
    ];

    const result = buildCollapsibleTreeRows(
      procs,
      "",
      "cpu",
      "desc",
      false,
      new Set(),
    );
    expect(result.rows).toHaveLength(2);
  });

  it("sorts flat rows by CPU descending and formats clamped percentages", () => {
    const procs = [
      makeProc(1, "idle.exe", { cpuTenths: 5 }),
      makeProc(2, "busy.exe", { cpuTenths: 482 }),
    ];

    const rows = buildFlatRows(procs, "", "cpu", "desc");
    expect(rows.map((r) => r.proc.name)).toEqual(["busy.exe", "idle.exe"]);
    expect(formatCpuTenths(482)).toBe("48.2%");
    expect(formatCpuTenths(1500)).toBe("100.0%");
  });
});
