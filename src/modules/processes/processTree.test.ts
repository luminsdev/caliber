import * as fc from "fast-check";
import { describe, expect, it } from "vitest";
import type { ProcessInfo } from "@/shared/ipc";
import {
  buildCollapsibleTreeRows,
  buildFlatRows,
  collectAncestorPids,
  countDescendants,
  formatCpuTenths,
  matchesProcessQuery,
  OS_HOST_LAUNCHERS,
  type DisplayProcessRow,
  type ProcessSortKey,
  type SortDirection,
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
    ioBytesPerSec: 0,
    priority: "normal",
    protected: false,
    protectedReason: null,
    accessLimited: false,
    hasWindow: false,
    tamed: false,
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

  it("does not nest a process under a newer one that reused its parent's PID", () => {
    // As strings "99" sorts after "1000", so this also proves a numeric comparison.
    const { rows } = buildCollapsibleTreeRows(
      [
        makeProc(10, "chrome.exe", { creationTime: "1000", memoryKb: 300 }),
        makeProc(11, "node.exe", {
          parentPid: 10,
          creationTime: "99",
          memoryKb: 200,
        }),
        makeProc(12, "chrome.exe", {
          parentPid: 10,
          creationTime: "1001",
          memoryKb: 100,
        }),
      ],
      "",
      "memory",
      "desc",
      true,
      new Set(),
    );

    expect(
      rows.map((row) => [row.proc.pid, row.descendantCount, row.displayMemoryKb]),
    ).toEqual([
      [10, 1, 400],
      [11, 0, 200],
    ]);
  });

  it("counts nested children but not apps that Explorer started or processes with a recycled parent", () => {
    const procs = [
      makeProc(1, "explorer.exe", { creationTime: "10" }),
      makeProc(10, "Code.exe", { parentPid: 1, creationTime: "100" }),
      makeProc(11, "node.exe", { parentPid: 10, creationTime: "110" }),
      makeProc(12, "rg.exe", { parentPid: 11, creationTime: "120" }),
      makeProc(13, "old.exe", { parentPid: 10, creationTime: "50" }),
    ];

    expect(countDescendants(procs, 10)).toBe(2);
    expect(countDescendants(procs, 12)).toBe(0);
    expect(countDescendants(procs, 1)).toBe(0);
    expect(countDescendants(procs, 999)).toBe(0);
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

  it("detaches desktop apps launched by explorer.exe into top-level roots while preserving each app's own subtree and same-name Explorer children", () => {
    const procs = [
      makeProc(500, "Explorer.EXE", { cpuTenths: 10, memoryKb: 80_000 }),
      makeProc(501, "explorer.exe", {
        parentPid: 500,
        cpuTenths: 5,
        memoryKb: 20_000,
      }),
      makeProc(600, "chrome.exe", {
        parentPid: 500,
        cpuTenths: 40,
        memoryKb: 300_000,
      }),
      makeProc(601, "chrome.exe", {
        parentPid: 600,
        cpuTenths: 60,
        memoryKb: 500_000,
      }),
      makeProc(700, "Code.exe", {
        parentPid: 500,
        cpuTenths: 30,
        memoryKb: 250_000,
      }),
      makeProc(701, "node.exe", {
        parentPid: 700,
        cpuTenths: 20,
        memoryKb: 150_000,
        commandLine: "vite --port 5173",
      }),
    ];

    // Collapsed view: chrome.exe, Code.exe, and Explorer.EXE are all top-level roots
    // with accurate per-app rollups (Explorer does not absorb Chrome or VS Code).
    const collapsed = buildCollapsibleTreeRows(
      procs,
      "",
      "memory",
      "desc",
      true,
      new Set(),
    );
    expect(collapsed.rows.map((r) => r.proc.pid)).toEqual([600, 700, 500]);
    expect(collapsed.rows.every((r) => r.depth === 0)).toBe(true);
    expect(collapsed.rows[0]?.displayMemoryKb).toBe(800_000);
    expect(collapsed.rows[0]?.descendantCount).toBe(1);
    expect(collapsed.rows[1]?.displayMemoryKb).toBe(400_000);
    expect(collapsed.rows[1]?.descendantCount).toBe(1);
    expect(collapsed.rows[2]?.displayMemoryKb).toBe(100_000);
    expect(collapsed.rows[2]?.descendantCount).toBe(1);

    // Search for a child of a detached app does not pull Explorer.EXE in as context.
    const search = buildCollapsibleTreeRows(
      procs,
      "5173",
      "memory",
      "desc",
      true,
      new Set(),
    );
    expect(search.rows.map((r) => r.proc.pid)).toEqual([700, 701]);
    expect(search.rows[0]?.depth).toBe(0);
    expect(search.rows[0]?.isSearchContext).toBe(true);
    expect(search.rows[1]?.depth).toBe(1);
    expect(search.rows[1]?.isSearchContext).toBe(false);
  });

  it("detaches all 7 Windows OS host launchers so services and DCOM-launched apps stay independent roots", () => {
    expect(OS_HOST_LAUNCHERS.size).toBe(7);

    const procs = [
      makeProc(500, "wininit.exe", { cpuTenths: 1, memoryKb: 100 }),
      makeProc(600, "services.exe", {
        parentPid: 500,
        cpuTenths: 2,
        memoryKb: 200,
      }),
      makeProc(700, "svchost.exe", {
        parentPid: 600,
        cpuTenths: 3,
        memoryKb: 300,
      }),
      makeProc(701, "svchost.exe", {
        parentPid: 700,
        cpuTenths: 4,
        memoryKb: 400,
      }),
      makeProc(800, "WindowsTerminal.exe", {
        parentPid: 700,
        cpuTenths: 50,
        memoryKb: 10_000,
      }),
      makeProc(801, "pwsh.exe", {
        parentPid: 800,
        cpuTenths: 100,
        memoryKb: 20_000,
      }),
      makeProc(802, "cargo.exe", {
        parentPid: 801,
        cpuTenths: 250,
        memoryKb: 30_000,
      }),
      makeProc(900, "MsMpEng.exe", {
        parentPid: 600,
        cpuTenths: 120,
        memoryKb: 40_000,
      }),
      makeProc(400, "winlogon.exe", { cpuTenths: 1, memoryKb: 100 }),
      makeProc(410, "userinit.exe", {
        parentPid: 400,
        cpuTenths: 1,
        memoryKb: 100,
      }),
      makeProc(420, "sihost.exe", {
        parentPid: 410,
        cpuTenths: 1,
        memoryKb: 100,
      }),
      makeProc(430, "ShellExperienceHost.exe", {
        parentPid: 420,
        cpuTenths: 10,
        memoryKb: 15_000,
      }),
    ];

    const collapsed = buildCollapsibleTreeRows(
      procs,
      "",
      "memory",
      "desc",
      true,
      new Set(),
    );

    const byPid = new Map(collapsed.rows.map((r) => [r.proc.pid, r]));
    // WindowsTerminal is an independent top-level root rolling up pwsh + cargo.
    expect(byPid.get(800)?.depth).toBe(0);
    expect(byPid.get(800)?.descendantCount).toBe(2);
    expect(byPid.get(800)?.displayCpuTenths).toBe(400);
    expect(byPid.get(800)?.displayMemoryKb).toBe(60_000);
    // MsMpEng and ShellExperienceHost stay independent roots.
    expect(byPid.get(900)?.depth).toBe(0);
    expect(byPid.get(900)?.descendantCount).toBe(0);
    expect(byPid.get(430)?.depth).toBe(0);
    expect(byPid.get(430)?.descendantCount).toBe(0);
    // Same-name svchost child stays grouped under svchost (700).
    expect(byPid.get(700)?.depth).toBe(0);
    expect(byPid.get(700)?.descendantCount).toBe(1);
    expect(byPid.get(700)?.displayMemoryKb).toBe(700);
    // wininit.exe did NOT swallow services/svchost/apps.
    expect(byPid.get(500)?.depth).toBe(0);
    expect(byPid.get(500)?.descendantCount).toBe(0);
  });

  it("collectAncestorPids walks post-detachment acyclic ancestors without crossing OS host launchers", () => {
    const procs = [
      makeProc(700, "svchost.exe"),
      makeProc(800, "WindowsTerminal.exe", { parentPid: 700 }),
      makeProc(801, "pwsh.exe", { parentPid: 800 }),
      makeProc(802, "cargo.exe", { parentPid: 801 }),
    ];

    const result = buildCollapsibleTreeRows(
      procs,
      "",
      "cpu",
      "desc",
      true,
      new Set(),
    );

    expect(collectAncestorPids(result.effectiveParent, 802)).toEqual([801, 800]);
    expect(collectAncestorPids(result.effectiveParent, 800)).toEqual([]);
    expect(collectAncestorPids(result.effectiveParent, 9999)).toEqual([]);
  });
});

const PROCESS_NAMES = [
  "explorer.exe",
  "wininit.exe",
  "services.exe",
  "svchost.exe",
  "winlogon.exe",
  "sihost.exe",
  "userinit.exe",
  "Code.exe",
  "node.exe",
  "chrome.exe",
  "rg.exe",
  "pwsh.exe",
  "cargo.exe",
  "worker.exe",
] as const;

const COMMAND_LINES = [
  null,
  "vite --port 5173",
  "--type=renderer",
  "cargo test --workspace",
  "serve :8080",
  "worker --shard=2",
] as const;

const PORTS_POOL = [80, 443, 3000, 5173, 8080];

const arbSortKey = fc.constantFrom<ProcessSortKey>(
  "memory",
  "cpu",
  "name",
  "pid",
);
const arbSortDir = fc.constantFrom<SortDirection>("asc", "desc");

const arbNodeAttrs = fc.record({
  name: fc.constantFrom(...PROCESS_NAMES),
  commandLine: fc.constantFrom(...COMMAND_LINES),
  listeningPorts: fc.subarray(PORTS_POOL, { maxLength: 2 }),
  cpuTenths: fc.integer({ min: 0, max: 1000 }),
  memoryKb: fc.integer({ min: 0, max: 500_000 }),
});

/**
 * Generates arbitrary directed PID graphs covering roots, trees, self-loops,
 * multi-node cycles, cycles with attached branches, orphan parentPids, and
 * optional exact-duplicate PID entries.
 */
const arbDirectedPidGraph: fc.Arbitrary<ProcessInfo[]> = fc
  .record({
    nodes: fc.uniqueArray(
      fc.record({
        pid: fc.integer({ min: 1, max: 5000 }),
        attrs: arbNodeAttrs,
        parentMode: fc.integer({ min: 0, max: 8 }),
        parentSelector: fc.nat({ max: 10_000 }),
      }),
      {
        minLength: 0,
        maxLength: 28,
        selector: (entry) => entry.pid,
      },
    ),
    dupSelectors: fc.array(fc.nat({ max: 10_000 }), {
      minLength: 0,
      maxLength: 2,
    }),
  })
  .map(({ nodes, dupSelectors }) => {
    if (nodes.length === 0) return [];
    const base = nodes.map((entry) => {
      let parentPid: number | null;
      if (entry.parentMode <= 1) {
        parentPid = null;
      } else if (entry.parentMode === 2) {
        parentPid = entry.pid; // self-loop
      } else if (entry.parentMode === 3) {
        parentPid = 5001 + (entry.parentSelector % 4000); // orphan parentPid
      } else {
        parentPid = nodes[entry.parentSelector % nodes.length]!.pid;
      }
      return makeProc(entry.pid, entry.attrs.name, {
        parentPid,
        commandLine: entry.attrs.commandLine,
        listeningPorts: entry.attrs.listeningPorts,
        cpuTenths: entry.attrs.cpuTenths,
        memoryKb: entry.attrs.memoryKb,
      });
    });

    const dups = dupSelectors.map((sel) => ({ ...base[sel % base.length]! }));
    return [...base, ...dups];
  });

/**
 * Generates guaranteed deep chains (spineLen >= 21, real depth >= 20, well past
 * MAX_VISUAL_DEPTH=8), optionally closing the chain into a cycle or attaching
 * side branches.
 */
const arbDeepChainGraph: fc.Arbitrary<ProcessInfo[]> = fc
  .record({
    nodes: fc.uniqueArray(
      fc.record({
        pid: fc.integer({ min: 1, max: 5000 }),
        attrs: arbNodeAttrs,
        branchSelector: fc.nat({ max: 10_000 }),
      }),
      {
        minLength: 24,
        maxLength: 28,
        selector: (entry) => entry.pid,
      },
    ),
    closeCycle: fc.boolean(),
    cycleBackSelector: fc.nat({ max: 10_000 }),
    dupSelectors: fc.array(fc.nat({ max: 10_000 }), {
      minLength: 0,
      maxLength: 2,
    }),
  })
  .map(({ nodes, closeCycle, cycleBackSelector, dupSelectors }) => {
    const spineLen = Math.min(nodes.length, Math.max(21, nodes.length - 3));
    const base = nodes.map((entry, idx) => {
      let parentPid: number | null;
      if (idx === 0) {
        parentPid = closeCycle
          ? nodes[1 + (cycleBackSelector % (spineLen - 1))]!.pid
          : null;
      } else if (idx < spineLen) {
        parentPid = nodes[idx - 1]!.pid;
      } else {
        const halfSpine = Math.floor(spineLen / 2);
        const targetIdx =
          halfSpine + (entry.branchSelector % (spineLen - halfSpine));
        parentPid = nodes[targetIdx]!.pid;
      }
      return makeProc(entry.pid, entry.attrs.name, {
        parentPid,
        commandLine: entry.attrs.commandLine,
        listeningPorts: entry.attrs.listeningPorts,
        cpuTenths: entry.attrs.cpuTenths,
        memoryKb: entry.attrs.memoryKb,
      });
    });

    const dups = dupSelectors.map((sel) => ({ ...base[sel % base.length]! }));
    return [...base, ...dups];
  });

const arbProcessGraph = fc.oneof(
  { weight: 3, arbitrary: arbDirectedPidGraph },
  { weight: 1, arbitrary: arbDeepChainGraph },
);

const STATIC_SEARCH_QUERIES = [
  "node",
  "5173",
  "chrome",
  "cargo",
  "8080",
  "worker",
  "vite 5173",
  "nonexistent-token-xyz",
] as const;

type QuerySpec =
  | { kind: "static"; value: string }
  | { kind: "pid"; selector: number }
  | { kind: "deepest-pid" }
  | { kind: "name-prefix"; selector: number };

const arbQuerySpec: fc.Arbitrary<QuerySpec> = fc.oneof(
  {
    weight: 2,
    arbitrary: fc
      .constantFrom(...STATIC_SEARCH_QUERIES)
      .map((value): QuerySpec => ({ kind: "static", value })),
  },
  {
    weight: 2,
    arbitrary: fc
      .nat({ max: 10_000 })
      .map((selector): QuerySpec => ({ kind: "pid", selector })),
  },
  {
    weight: 2,
    arbitrary: fc.constant<QuerySpec>({ kind: "deepest-pid" }),
  },
  {
    weight: 1,
    arbitrary: fc
      .nat({ max: 10_000 })
      .map((selector): QuerySpec => ({ kind: "name-prefix", selector })),
  },
);

function resolveQuerySpec(
  procs: readonly ProcessInfo[],
  spec: QuerySpec,
): string {
  if (procs.length === 0 || spec.kind === "static") {
    return spec.kind === "static" ? spec.value : "node";
  }
  if (spec.kind === "deepest-pid") {
    const uniqueValues = Array.from(deduplicateByPid(procs).values());
    return String(uniqueValues[uniqueValues.length - 1]!.pid);
  }
  const picked = procs[spec.selector % procs.length]!;
  return spec.kind === "pid" ? String(picked.pid) : picked.name.slice(0, 4);
}

function selectToggleSubset(
  uniquePids: readonly number[],
  maskSeed: number,
): Set<number> {
  const toggled = new Set<number>();
  for (let i = 0; i < uniquePids.length; i += 1) {
    if (((maskSeed >>> (i % 30)) & 1) === 1) {
      toggled.add(uniquePids[i]!);
    }
  }
  return toggled;
}

function shuffleWithKeys<T>(items: readonly T[], keys: readonly number[]): T[] {
  return items
    .map((item, idx) => ({ item, key: keys[idx] ?? idx, idx }))
    .sort((a, b) => a.key - b.key || a.idx - b.idx)
    .map((entry) => entry.item);
}

function deduplicateByPid(procs: readonly ProcessInfo[]): Map<number, ProcessInfo> {
  const byPid = new Map<number, ProcessInfo>();
  for (const proc of procs) {
    byPid.set(proc.pid, proc);
  }
  return byPid;
}

function assertInvariant(
  condition: boolean,
  message: string,
): asserts condition {
  if (!condition) {
    throw new Error(message);
  }
}

/**
 * Reconstructs the rendered tree structure purely from the emitted pre-order
 * sequence, depths, and original `proc.parentPid` links (never trusting
 * `row.descendantCount` to infer tree structure), then asserts child/descendant,
 * visual depth cap, and search-context ancestry invariants.
 */
function assertExpandedTreeInvariants(
  rows: DisplayProcessRow[],
  parentPids: number[],
  uniqueProcs: Map<number, ProcessInfo>,
  query: string,
) {
  const MAX_VISUAL_DEPTH = 8;
  const isSearching = query.trim().length > 0;
  const rowByPid = new Map<number, DisplayProcessRow>();
  const renderedChildren = new Map<number, number[]>();
  const ancestorStack: number[] = [];

  for (const row of rows) {
    assertInvariant(
      row.depth >= 0 && row.depth <= MAX_VISUAL_DEPTH,
      `PID ${row.proc.pid}: depth ${row.depth} outside [0, ${MAX_VISUAL_DEPTH}]`,
    );
    assertInvariant(
      row.isCollapsed === false,
      `PID ${row.proc.pid}: expected expanded row, got isCollapsed=true`,
    );
    assertInvariant(
      !rowByPid.has(row.proc.pid),
      `PID ${row.proc.pid}: emitted more than once`,
    );
    rowByPid.set(row.proc.pid, row);

    if (row.depth === 0) {
      ancestorStack.length = 0;
      ancestorStack.push(row.proc.pid);
    } else {
      assertInvariant(
        row.proc.parentPid !== null,
        `PID ${row.proc.pid}: non-root row at depth ${row.depth} has null parentPid`,
      );
      while (
        ancestorStack.length > 0 &&
        ancestorStack[ancestorStack.length - 1] !== row.proc.parentPid
      ) {
        ancestorStack.pop();
      }
      assertInvariant(
        ancestorStack.length > 0,
        `PID ${row.proc.pid}: parent ${row.proc.parentPid} missing from active ancestor stack`,
      );

      const expectedDepth = Math.min(ancestorStack.length, MAX_VISUAL_DEPTH);
      assertInvariant(
        row.depth === expectedDepth,
        `PID ${row.proc.pid}: depth ${row.depth} !== expected ${expectedDepth}`,
      );

      const parentPid = ancestorStack[ancestorStack.length - 1]!;
      const kids = renderedChildren.get(parentPid);
      if (kids) {
        kids.push(row.proc.pid);
      } else {
        renderedChildren.set(parentPid, [row.proc.pid]);
      }
      ancestorStack.push(row.proc.pid);
    }
  }

  const subtreeDescendantCount = new Map<number, number>();
  const subtreeHasDirectMatch = new Map<number, boolean>();

  for (let i = rows.length - 1; i >= 0; i -= 1) {
    const row = rows[i]!;
    const kids = renderedChildren.get(row.proc.pid) ?? [];

    let descendants = 0;
    let hasMatchingDescendant = false;
    for (const childPid of kids) {
      descendants += 1 + (subtreeDescendantCount.get(childPid) ?? 0);
      const childRow = rowByPid.get(childPid)!;
      if (!childRow.isSearchContext || subtreeHasDirectMatch.get(childPid)) {
        hasMatchingDescendant = true;
      }
    }

    subtreeDescendantCount.set(row.proc.pid, descendants);
    subtreeHasDirectMatch.set(row.proc.pid, hasMatchingDescendant);

    const expectedHasChildren = kids.length > 0;
    assertInvariant(
      row.hasChildren === expectedHasChildren,
      `PID ${row.proc.pid}: hasChildren=${row.hasChildren} !== expected ${expectedHasChildren}`,
    );
    assertInvariant(
      row.descendantCount === descendants,
      `PID ${row.proc.pid}: descendantCount=${row.descendantCount} !== actual ${descendants}`,
    );

    if (isSearching) {
      const direct = matchesProcessQuery(row.proc, query);
      assertInvariant(
        row.isSearchContext === !direct,
        `PID ${row.proc.pid}: isSearchContext=${row.isSearchContext} !== !direct(${!direct})`,
      );
      if (row.isSearchContext) {
        assertInvariant(
          hasMatchingDescendant,
          `PID ${row.proc.pid}: search context row has no matching descendant`,
        );
      }
    } else {
      assertInvariant(
        row.isSearchContext === false,
        `PID ${row.proc.pid}: unexpected isSearchContext=true for empty query`,
      );
    }
  }

  if (isSearching) {
    for (const proc of uniqueProcs.values()) {
      if (matchesProcessQuery(proc, query)) {
        const rendered = rowByPid.get(proc.pid);
        assertInvariant(
          rendered !== undefined && rendered.isSearchContext === false,
          `PID ${proc.pid}: directly matching process missing or marked as context`,
        );
      }
    }
  }

  expect(parentPids).toEqual(
    rows.filter((r) => r.hasChildren).map((r) => r.proc.pid),
  );
}

describe("processTree (fast-check properties)", () => {
  it("renders every unique PID exactly once when all groups are expanded with empty query", () => {
    fc.assert(
      fc.property(
        arbProcessGraph,
        arbSortKey,
        arbSortDir,
        (procs, sortKey, sortDir) => {
          const uniqueByPid = deduplicateByPid(procs);
          const { rows } = buildCollapsibleTreeRows(
            procs,
            "",
            sortKey,
            sortDir,
            false,
            new Set(),
          );

          const emittedPids = rows.map((r) => r.proc.pid);
          const emittedSet = new Set(emittedPids);
          expect(emittedPids).toHaveLength(uniqueByPid.size);
          expect(emittedSet.size).toBe(uniqueByPid.size);
          for (const pid of uniqueByPid.keys()) {
            expect(emittedSet.has(pid)).toBe(true);
          }
        },
      ),
      { numRuns: 120 },
    );
  });

  it("conserves total memory across collapsed roots and arbitrary collapse states without double-counting or drops", () => {
    fc.assert(
      fc.property(
        arbProcessGraph,
        fc.integer({ min: 0, max: 0x3fffffff }),
        fc.boolean(),
        arbSortKey,
        arbSortDir,
        (procs, toggleMask, defaultCollapsed, sortKey, sortDir) => {
          const uniqueByPid = deduplicateByPid(procs);
          let expectedTotalMemory = 0;
          for (const proc of uniqueByPid.values()) {
            expectedTotalMemory += proc.memoryKb;
          }

          // All roots collapsed: every visible row is a top-level root and sums to exact unique memory.
          const allCollapsed = buildCollapsibleTreeRows(
            procs,
            "",
            sortKey,
            sortDir,
            true,
            new Set(),
          );
          let collapsedTotal = 0;
          for (const row of allCollapsed.rows) {
            expect(row.depth).toBe(0);
            collapsedTotal += row.displayMemoryKb;
          }
          expect(collapsedTotal).toBe(expectedTotalMemory);

          // Arbitrary partial collapse state also conserves total memory across visible rows.
          const toggledPids = selectToggleSubset(
            Array.from(uniqueByPid.keys()),
            toggleMask,
          );
          const partial = buildCollapsibleTreeRows(
            procs,
            "",
            sortKey,
            sortDir,
            defaultCollapsed,
            toggledPids,
          );
          let partialTotal = 0;
          for (const row of partial.rows) {
            partialTotal += row.displayMemoryKb;
          }
          expect(partialTotal).toBe(expectedTotalMemory);
        },
      ),
      { numRuns: 120 },
    );
  });

  it("produces identical rows regardless of ProcessInfo[] input order", () => {
    fc.assert(
      fc.property(
        arbProcessGraph,
        fc.array(fc.integer({ min: 0, max: 100_000 }), {
          minLength: 32,
          maxLength: 32,
        }),
        fc.integer({ min: 0, max: 0x3fffffff }),
        fc.option(arbQuerySpec, { nil: null }),
        arbSortKey,
        arbSortDir,
        fc.boolean(),
        (
          procs,
          shuffleKeys,
          toggleMask,
          querySpec,
          sortKey,
          sortDir,
          defaultCollapsed,
        ) => {
          const uniquePids = Array.from(deduplicateByPid(procs).keys());
          const toggledPids = selectToggleSubset(uniquePids, toggleMask);
          const query = querySpec ? resolveQuerySpec(procs, querySpec) : "";
          const shuffled = shuffleWithKeys(procs, shuffleKeys);

          const original = buildCollapsibleTreeRows(
            procs,
            query,
            sortKey,
            sortDir,
            defaultCollapsed,
            toggledPids,
          );
          const permuted = buildCollapsibleTreeRows(
            shuffled,
            query,
            sortKey,
            sortDir,
            defaultCollapsed,
            toggledPids,
          );

          expect(permuted.rows).toEqual(original.rows);
          expect(permuted.parentPids).toEqual(original.parentPids);
        },
      ),
      { numRuns: 120 },
    );
  });

  it("maintains exact child and descendantCount consistency with empty and non-empty search queries", () => {
    fc.assert(
      fc.property(
        arbProcessGraph,
        arbQuerySpec,
        arbSortKey,
        arbSortDir,
        (procs, querySpec, sortKey, sortDir) => {
          const uniqueByPid = deduplicateByPid(procs);
          const query = resolveQuerySpec(procs, querySpec);

          const expanded = buildCollapsibleTreeRows(
            procs,
            "",
            sortKey,
            sortDir,
            false,
            new Set(),
          );
          assertExpandedTreeInvariants(
            expanded.rows,
            expanded.parentPids,
            uniqueByPid,
            "",
          );

          const searched = buildCollapsibleTreeRows(
            procs,
            query,
            sortKey,
            sortDir,
            true,
            new Set(),
          );
          assertExpandedTreeInvariants(
            searched.rows,
            searched.parentPids,
            uniqueByPid,
            query,
          );
        },
      ),
      { numRuns: 120 },
    );
  });

  it("preserves search context ancestry and MAX_VISUAL_DEPTH <= 8 across deep chains and arbitrary graphs", () => {
    fc.assert(
      fc.property(
        fc.oneof(
          { weight: 2, arbitrary: arbDeepChainGraph },
          { weight: 2, arbitrary: arbDirectedPidGraph },
        ),
        arbQuerySpec,
        arbSortKey,
        arbSortDir,
        (procs, querySpec, sortKey, sortDir) => {
          const uniqueByPid = deduplicateByPid(procs);
          const query = resolveQuerySpec(procs, querySpec);
          const searched = buildCollapsibleTreeRows(
            procs,
            query,
            sortKey,
            sortDir,
            true,
            new Set(),
          );
          assertExpandedTreeInvariants(
            searched.rows,
            searched.parentPids,
            uniqueByPid,
            query,
          );
        },
      ),
      { numRuns: 120 },
    );
  });

  it("sorts by I/O rate, rolls up subtree I/O and eligible tame counts when collapsed, and honors bounds", () => {
    const procs = [
      makeProc(10, "Code.exe", {
        ioBytesPerSec: 1_000,
        tamed: true,
      }),
      makeProc(11, "node.exe", {
        parentPid: 10,
        ioBytesPerSec: 5_000,
        tamed: false,
      }),
      makeProc(12, "protected.exe", {
        parentPid: 10,
        ioBytesPerSec: 2_000,
        protected: true,
        tamed: false,
      }),
      makeProc(20, "cargo.exe", {
        ioBytesPerSec: 20_000,
        tamed: false,
      }),
      makeProc(30, "null-io.exe", {
        ioBytesPerSec: null,
        tamed: false,
      }),
    ];

    const flat = buildFlatRows(procs, "", "io" as ProcessSortKey, "desc");
    expect(flat.map((r) => r.proc.pid)).toEqual([20, 11, 12, 10, 30]);
    expect(flat[4]?.displayIoBytesPerSec).toBe(0);
    expect(flat[0]?.subtreeEligibleCount).toBe(1);
    expect(flat[2]?.subtreeEligibleCount).toBe(0);

    const collapsed = buildCollapsibleTreeRows(
      procs,
      "",
      "io" as ProcessSortKey,
      "desc",
      true,
      new Set(),
    );
    expect(collapsed.rows.map((r) => r.proc.pid)).toEqual([20, 10, 30]);
    const codeRow = collapsed.rows[1]!;
    expect(codeRow.displayIoBytesPerSec).toBe(8_000);
    expect(codeRow.subtreeTamedCount).toBe(1);
    expect(codeRow.subtreeEligibleCount).toBe(2);

    const expanded = buildCollapsibleTreeRows(
      procs,
      "",
      "io" as ProcessSortKey,
      "desc",
      true,
      new Set([10]),
    );
    const expandedCode = expanded.rows.find((r) => r.proc.pid === 10)!;
    expect(expandedCode.displayIoBytesPerSec).toBe(1_000);
    expect(expandedCode.subtreeTamedCount).toBe(1);
    expect(expandedCode.subtreeEligibleCount).toBe(2);

    fc.assert(
      fc.property(
        fc.array(
          fc.record({
            pid: fc.integer({ min: 1, max: 30 }),
            parentPid: fc.option(fc.integer({ min: 1, max: 30 }), {
              nil: null,
            }),
            io: fc.option(fc.integer({ min: 0, max: 1_000_000 }), {
              nil: null,
            }),
            tamed: fc.boolean(),
            restricted: fc.boolean(),
          }),
          { minLength: 1, maxLength: 20 },
        ),
        (specs) => {
          const seen = new Set<number>();
          const list = specs
            .filter((s) => {
              if (seen.has(s.pid)) return false;
              seen.add(s.pid);
              return true;
            })
            .map((s) =>
              makeProc(s.pid, `p${s.pid}.exe`, {
                parentPid: s.parentPid,
                ioBytesPerSec: s.io,
                tamed: s.tamed,
                accessLimited: s.restricted,
              }),
            );
          const tree = buildCollapsibleTreeRows(
            list,
            "",
            "io" as ProcessSortKey,
            "desc",
            true,
            new Set(),
          );
          for (const row of tree.rows) {
            expect(row.displayIoBytesPerSec).toBeGreaterThanOrEqual(0);
            expect(row.subtreeTamedCount).toBeGreaterThanOrEqual(0);
            expect(row.subtreeTamedCount).toBeLessThanOrEqual(
              row.subtreeEligibleCount,
            );
            expect(row.subtreeEligibleCount).toBeLessThanOrEqual(
              row.descendantCount + 1,
            );
          }
        },
      ),
      { numRuns: 50 },
    );
  });
});
