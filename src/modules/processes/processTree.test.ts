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

  it("two_node_cycle_never_double_counts_cpu_memory_or_descendants", () => {
    const forward = [
      makeProc(1, "a.exe", { parentPid: 2, cpuTenths: 10, memoryKb: 100 }),
      makeProc(2, "b.exe", { parentPid: 1, cpuTenths: 20, memoryKb: 200 }),
    ];
    const reversed = [...forward].reverse();

    for (const input of [forward, reversed]) {
      const collapsed = buildCollapsibleTreeRows(
        input,
        "",
        "memory",
        "desc",
        true,
        new Set(),
      );
      expect(collapsed.rows).toHaveLength(1);
      expect(collapsed.rows[0]?.proc.pid).toBe(1);
      expect(collapsed.rows[0]?.displayCpuTenths).toBe(30);
      expect(collapsed.rows[0]?.displayMemoryKb).toBe(300);
      expect(collapsed.rows[0]?.descendantCount).toBe(1);
      expect(collapsed.rows[0]?.hasChildren).toBe(true);

      const expanded = buildCollapsibleTreeRows(
        input,
        "",
        "memory",
        "desc",
        false,
        new Set(),
      );
      expect(expanded.rows.map((r) => r.proc.pid)).toEqual([1, 2]);
      expect(expanded.rows[0]?.depth).toBe(0);
      expect(expanded.rows[0]?.hasChildren).toBe(true);
      expect(expanded.rows[0]?.descendantCount).toBe(1);
      expect(expanded.rows[1]?.depth).toBe(1);
      expect(expanded.rows[1]?.hasChildren).toBe(false);
      expect(expanded.rows[1]?.descendantCount).toBe(0);
    }
  });

  it("deep_chain_beyond_depth_8_never_teleports_nodes_to_depth_0_or_vanishes_on_collapse", () => {
    const chain = Array.from({ length: 14 }, (_, idx) =>
      makeProc(idx + 1, `p${idx}.exe`, {
        parentPid: idx === 0 ? null : idx,
        cpuTenths: 5,
        memoryKb: 100,
      }),
    );

    const expanded = buildCollapsibleTreeRows(
      chain,
      "",
      "memory",
      "desc",
      false,
      new Set(),
    );
    expect(expanded.rows).toHaveLength(14);
    expect(expanded.rows.map((r) => r.proc.pid)).toEqual(
      chain.map((p) => p.pid),
    );
    expect(expanded.rows[0]?.depth).toBe(0);
    for (let i = 1; i < expanded.rows.length; i += 1) {
      expect(expanded.rows[i]?.depth).toBe(Math.min(i, 8));
      expect(expanded.rows[i]?.depth).toBeGreaterThan(0);
      expect(expanded.rows[i]?.depth).toBeLessThanOrEqual(8);
    }
    expect(expanded.rows[0]?.descendantCount).toBe(13);
    expect(expanded.rows[13]?.hasChildren).toBe(false);

    const collapsed = buildCollapsibleTreeRows(
      chain,
      "",
      "memory",
      "desc",
      true,
      new Set(),
    );
    expect(collapsed.rows).toHaveLength(1);
    expect(collapsed.rows[0]?.proc.pid).toBe(1);
    expect(collapsed.rows[0]?.descendantCount).toBe(13);
    expect(collapsed.rows[0]?.displayMemoryKb).toBe(1400);
    expect(collapsed.rows[0]?.displayCpuTenths).toBe(70);
  });

  it("search_reports_visible_descendant_count_matching_rendered_children", () => {
    const procs = [
      makeProc(10, "Code.exe"),
      makeProc(11, "node.exe", { parentPid: 10, commandLine: "vite --port 5173" }),
      makeProc(12, "helper.exe", { parentPid: 10 }),
      makeProc(13, "worker.exe", { parentPid: 10 }),
      makeProc(14, "rg.exe", { parentPid: 11 }),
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
    expect(result.rows[0]?.hasChildren).toBe(true);
    expect(result.rows[0]?.descendantCount).toBe(1);
    expect(result.rows[1]?.isSearchContext).toBe(false);
    expect(result.rows[1]?.hasChildren).toBe(false);
    expect(result.rows[1]?.descendantCount).toBe(0);
  });

  it("breaks 3-node cycle with attached branch deterministically across input shuffles and deduplicates PIDs", () => {
    const base = [
      makeProc(10, "c1.exe", { parentPid: 20, cpuTenths: 10, memoryKb: 100 }),
      makeProc(20, "c2.exe", { parentPid: 30, cpuTenths: 20, memoryKb: 200 }),
      makeProc(30, "c3.exe", { parentPid: 10, cpuTenths: 30, memoryKb: 300 }),
      makeProc(40, "leaf.exe", { parentPid: 20, cpuTenths: 40, memoryKb: 400 }),
    ];

    const expected = buildCollapsibleTreeRows(
      base,
      "",
      "memory",
      "desc",
      false,
      new Set(),
    );
    expect(expected.rows.map((r) => r.proc.pid)).toEqual([10, 30, 20, 40]);
    expect(expected.rows.map((r) => r.depth)).toEqual([0, 1, 2, 3]);
    expect(expected.rows[3]?.hasChildren).toBe(false);

    // Rotated order + duplicate PID entry must produce identical spanning forest.
    const shuffledWithDup = [
      base[3]!,
      base[1]!,
      base[0]!,
      base[2]!,
      makeProc(20, "c2.exe", { parentPid: 30, cpuTenths: 20, memoryKb: 200 }),
    ];
    const actual = buildCollapsibleTreeRows(
      shuffledWithDup,
      "",
      "memory",
      "desc",
      false,
      new Set(),
    );
    expect(actual.rows).toEqual(expected.rows);

    const collapsed = buildCollapsibleTreeRows(
      shuffledWithDup,
      "",
      "memory",
      "desc",
      true,
      new Set(),
    );
    expect(collapsed.rows).toHaveLength(1);
    expect(collapsed.rows[0]?.displayCpuTenths).toBe(100);
    expect(collapsed.rows[0]?.displayMemoryKb).toBe(1000);
    expect(collapsed.rows[0]?.descendantCount).toBe(3);
  });

  it("handles 200-node deep chains iteratively without stack overflow", () => {
    const chain = Array.from({ length: 200 }, (_, idx) =>
      makeProc(idx + 1, `deep-${idx}.exe`, {
        parentPid: idx === 0 ? null : idx,
        memoryKb: 10,
      }),
    );

    const expanded = buildCollapsibleTreeRows(
      chain,
      "",
      "pid",
      "asc",
      false,
      new Set(),
    );
    expect(expanded.rows).toHaveLength(200);
    expect(expanded.rows[0]?.descendantCount).toBe(199);
    expect(expanded.rows[199]?.depth).toBe(8);
    expect(expanded.rows[199]?.hasChildren).toBe(false);

    const collapsed = buildCollapsibleTreeRows(
      chain,
      "",
      "pid",
      "asc",
      true,
      new Set(),
    );
    expect(collapsed.rows).toHaveLength(1);
    expect(collapsed.rows[0]?.descendantCount).toBe(199);
    expect(collapsed.rows[0]?.displayMemoryKb).toBe(2000);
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
