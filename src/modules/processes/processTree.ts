import type { ProcessInfo } from "@/shared/ipc";

export { formatCpuTenths, formatIoRate, formatMemoryKb } from "@/shared/format";

export type ProcessSortKey = "memory" | "cpu" | "io" | "name" | "pid";
export type SortDirection = "asc" | "desc";

export interface DisplayProcessRow {
  proc: ProcessInfo;
  depth: number;
  hasChildren: boolean;
  descendantCount: number;
  isCollapsed: boolean;
  displayCpuTenths: number;
  displayMemoryKb: number;
  displayIoBytesPerSec: number;
  subtreeTamedCount: number;
  subtreeEligibleCount: number;
  isSearchContext: boolean;
}

const MAX_VISUAL_DEPTH = 8;

/**
 * Canonical Windows session, service, and DCOM host launchers whose direct
 * children with a different image name are detached into independent top-level
 * roots rather than being absorbed into the host launcher's rollup.
 *
 * Must stay identical to `OS_HOST_LAUNCHERS` in
 * `src-tauri/src/core/process_tree.rs`.
 */
export const OS_HOST_LAUNCHERS: ReadonlySet<string> = new Set([
  "explorer.exe",
  "wininit.exe",
  "services.exe",
  "svchost.exe",
  "winlogon.exe",
  "sihost.exe",
  "userinit.exe",
]);

const NAME_COLLATOR = new Intl.Collator(undefined, { sensitivity: "base" });

function isDetachedOsHostChild(proc: ProcessInfo, parent: ProcessInfo): boolean {
  const parentName = parent.name.trim().toLowerCase();
  if (!OS_HOST_LAUNCHERS.has(parentName)) {
    return false;
  }
  return proc.name.trim().toLowerCase() !== parentName;
}

function parseCreationTime(value: string | null): bigint | null {
  return value !== null && /^\d+$/.test(value) ? BigInt(value) : null;
}

/**
 * Windows reuses PIDs, so a recorded parent PID can belong to a newer, unrelated
 * process. A real parent never starts after its child. Unknown times pass.
 *
 * Must stay identical to `started_before` in `src-tauri/src/core/process_tree.rs`.
 */
export function startedBefore(parent: ProcessInfo, child: ProcessInfo): boolean {
  const parentTime = parseCreationTime(parent.creationTime);
  const childTime = parseCreationTime(child.creationTime);
  return parentTime === null || childTime === null || parentTime <= childTime;
}

/**
 * Walks the post-detachment, cycle-free `effectiveParent` map from `targetPid`
 * upward, returning `[parent, grandparent, ...]` without crossing detached OS
 * host launchers.
 */
export function collectAncestorPids(
  effectiveParent: ReadonlyMap<number, number | null>,
  targetPid: number,
): number[] {
  const ancestors: number[] = [];
  const visited = new Set<number>([targetPid]);
  let cur = effectiveParent.get(targetPid) ?? null;
  while (cur !== null && !visited.has(cur)) {
    visited.add(cur);
    ancestors.push(cur);
    cur = effectiveParent.get(cur) ?? null;
  }
  return ancestors;
}

function tokenizeQuery(normalizedQuery: string): string[] {
  const trimmed = normalizedQuery.trim().toLowerCase();
  if (!trimmed) return [];
  return trimmed.split(/\s+/).filter(Boolean);
}

function matchesProcessTokens(
  proc: ProcessInfo,
  tokens: readonly string[],
): boolean {
  if (tokens.length === 0) return true;
  const haystack =
    `${proc.pid} ${proc.name} ${proc.exePath ?? ""} ${proc.commandLine ?? ""} ${proc.listeningPorts.join(" ")}`.toLowerCase();
  return tokens.every((tok) => haystack.includes(tok));
}

export function matchesProcessQuery(
  proc: ProcessInfo,
  normalizedQuery: string,
): boolean {
  return matchesProcessTokens(proc, tokenizeQuery(normalizedQuery));
}

function safeIoRate(value: number | null | undefined): number {
  return value != null && Number.isFinite(value) && value > 0 ? value : 0;
}

function isTameEligible(proc: ProcessInfo): boolean {
  return !proc.protected && !proc.accessLimited;
}

function compareMetrics(
  aName: string,
  bName: string,
  aPid: number,
  bPid: number,
  aCpu: number,
  bCpu: number,
  aMem: number,
  bMem: number,
  aIo: number,
  bIo: number,
  sortKey: ProcessSortKey,
  sortDir: SortDirection,
): number {
  let cmp = 0;
  switch (sortKey) {
    case "cpu":
      cmp = aCpu - bCpu;
      break;
    case "memory":
      cmp = aMem - bMem;
      break;
    case "io":
      cmp = aIo - bIo;
      break;
    case "pid":
      cmp = aPid - bPid;
      break;
    case "name":
      cmp = NAME_COLLATOR.compare(aName, bName);
      break;
  }

  if (cmp === 0) {
    return NAME_COLLATOR.compare(aName, bName) || aPid - bPid;
  }
  return sortDir === "asc" ? cmp : -cmp;
}

export function buildFlatRows(
  processes: ProcessInfo[],
  normalizedQuery: string,
  sortKey: ProcessSortKey,
  sortDir: SortDirection,
): DisplayProcessRow[] {
  const tokens = tokenizeQuery(normalizedQuery);
  const filtered =
    tokens.length === 0
      ? [...processes]
      : processes.filter((proc) => matchesProcessTokens(proc, tokens));
  filtered.sort((a, b) =>
    compareMetrics(
      a.name,
      b.name,
      a.pid,
      b.pid,
      a.cpuTenths,
      b.cpuTenths,
      a.memoryKb,
      b.memoryKb,
      safeIoRate(a.ioBytesPerSec),
      safeIoRate(b.ioBytesPerSec),
      sortKey,
      sortDir,
    ),
  );

  return filtered.map((proc) => {
    const eligible = isTameEligible(proc) ? 1 : 0;
    const tamed = eligible === 1 && proc.tamed ? 1 : 0;
    return {
      proc,
      depth: 0,
      hasChildren: false,
      descendantCount: 0,
      isCollapsed: false,
      displayCpuTenths: proc.cpuTenths,
      displayMemoryKb: proc.memoryKb,
      displayIoBytesPerSec: safeIoRate(proc.ioBytesPerSec),
      subtreeTamedCount: tamed,
      subtreeEligibleCount: eligible,
      isSearchContext: false,
    };
  });
}

interface SubtreeStats {
  descendantCount: number;
  visibleDescendantCount: number;
  subtreeCpuTenths: number;
  subtreeMemoryKb: number;
  subtreeIoBytesPerSec: number;
  subtreeTamedCount: number;
  subtreeEligibleCount: number;
  hasMatchInSubtree: boolean;
}

/** Links each process to the parent it is shown under, or null for a root. */
function buildEffectiveParents(
  byPid: ReadonlyMap<number, ProcessInfo>,
): Map<number, number | null> {
  const effectiveParent = new Map<number, number | null>();
  for (const proc of byPid.values()) {
    const parent =
      proc.parentPid !== null && proc.parentPid !== proc.pid
        ? byPid.get(proc.parentPid)
        : undefined;
    const validParent =
      parent !== undefined &&
      startedBefore(parent, proc) &&
      !isDetachedOsHostChild(proc, parent)
        ? parent.pid
        : null;
    effectiveParent.set(proc.pid, validParent);
  }

  // O(N) iterative 3-color (0=unvisited, 1=visiting, 2=done) functional-graph pass.
  // Detaches the minimum PID in each cycle to produce a shuffle-invariant spanning forest.
  const color = new Map<number, 1 | 2>();
  for (const proc of byPid.values()) {
    if (color.get(proc.pid) === 2) continue;

    const path: number[] = [];
    let cur: number | null = proc.pid;
    while (cur !== null && !color.has(cur)) {
      color.set(cur, 1);
      path.push(cur);
      cur = effectiveParent.get(cur) ?? null;
    }

    if (cur !== null && color.get(cur) === 1) {
      const cycleStart = path.indexOf(cur);
      let minPid = cur;
      for (let i = cycleStart + 1; i < path.length; i += 1) {
        const candidate = path[i];
        if (candidate !== undefined && candidate < minPid) {
          minPid = candidate;
        }
      }
      effectiveParent.set(minPid, null);
    }

    for (let i = 0; i < path.length; i += 1) {
      const visitedPid = path[i];
      if (visitedPid !== undefined) {
        color.set(visitedPid, 2);
      }
    }
  }

  return effectiveParent;
}

/** Counts the processes shown below `pid` in the process tree. */
export function countDescendants(
  processes: readonly ProcessInfo[],
  pid: number,
): number {
  const effectiveParent = buildEffectiveParents(
    new Map(processes.map((proc) => [proc.pid, proc])),
  );
  let count = 0;
  for (const candidate of effectiveParent.keys()) {
    if (collectAncestorPids(effectiveParent, candidate).includes(pid)) {
      count += 1;
    }
  }
  return count;
}

export function buildCollapsibleTreeRows(
  processes: ProcessInfo[],
  normalizedQuery: string,
  sortKey: ProcessSortKey,
  sortDir: SortDirection,
  defaultCollapsed: boolean,
  toggledPids: ReadonlySet<number>,
): {
  rows: DisplayProcessRow[];
  parentPids: number[];
  effectiveParent: ReadonlyMap<number, number | null>;
} {
  const byPid = new Map<number, ProcessInfo>();
  for (const proc of processes) {
    byPid.set(proc.pid, proc);
  }

  const uniqueProcs = Array.from(byPid.values());
  const effectiveParent = buildEffectiveParents(byPid);

  const roots: ProcessInfo[] = [];
  const childrenMap = new Map<number, ProcessInfo[]>();
  for (const proc of uniqueProcs) {
    const parentPid = effectiveParent.get(proc.pid) ?? null;
    if (parentPid !== null) {
      const list = childrenMap.get(parentPid);
      if (list) {
        list.push(proc);
      } else {
        childrenMap.set(parentPid, [proc]);
      }
    } else {
      roots.push(proc);
    }
  }

  const tokens = tokenizeQuery(normalizedQuery);
  const isSearching = tokens.length > 0;
  const directMatch = new Map<number, boolean>();
  for (const proc of uniqueProcs) {
    directMatch.set(
      proc.pid,
      isSearching ? matchesProcessTokens(proc, tokens) : true,
    );
  }

  // Iterative pre-order walk over the acyclic spanning forest so parents precede children.
  const traversalOrder: ProcessInfo[] = [];
  const orderStack: ProcessInfo[] = [...roots];
  while (orderStack.length > 0) {
    const node = orderStack.pop();
    if (!node) continue;
    traversalOrder.push(node);
    const children = childrenMap.get(node.pid);
    if (children) {
      for (let i = 0; i < children.length; i += 1) {
        const child = children[i];
        if (child) {
          orderStack.push(child);
        }
      }
    }
  }

  // Iterative bottom-up subtree roll-up (reverse topological order).
  const statsMap = new Map<number, SubtreeStats>();
  for (let i = traversalOrder.length - 1; i >= 0; i -= 1) {
    const proc = traversalOrder[i];
    if (!proc) continue;
    let descendantCount = 0;
    let visibleDescendantCount = 0;
    let rawCpuTenths = proc.cpuTenths;
    let subtreeMemoryKb = proc.memoryKb;
    let subtreeIoBytesPerSec = safeIoRate(proc.ioBytesPerSec);
    const selfEligible = isTameEligible(proc) ? 1 : 0;
    let subtreeEligibleCount = selfEligible;
    let subtreeTamedCount = selfEligible === 1 && proc.tamed ? 1 : 0;
    let hasMatchInSubtree = directMatch.get(proc.pid) ?? false;

    const children = childrenMap.get(proc.pid);
    if (children) {
      for (let j = 0; j < children.length; j += 1) {
        const child = children[j];
        if (!child) continue;
        const childStats = statsMap.get(child.pid);
        if (!childStats) continue;
        descendantCount += 1 + childStats.descendantCount;
        if (childStats.hasMatchInSubtree) {
          visibleDescendantCount += 1 + childStats.visibleDescendantCount;
          hasMatchInSubtree = true;
        }
        rawCpuTenths += childStats.subtreeCpuTenths;
        subtreeMemoryKb += childStats.subtreeMemoryKb;
        subtreeIoBytesPerSec += childStats.subtreeIoBytesPerSec;
        subtreeEligibleCount += childStats.subtreeEligibleCount;
        subtreeTamedCount += childStats.subtreeTamedCount;
      }
    }

    statsMap.set(proc.pid, {
      descendantCount,
      visibleDescendantCount,
      subtreeCpuTenths: Math.min(1000, rawCpuTenths),
      subtreeMemoryKb,
      subtreeIoBytesPerSec,
      subtreeTamedCount,
      subtreeEligibleCount,
      hasMatchInSubtree,
    });
  }

  const sortNodes = (nodes: ProcessInfo[]): ProcessInfo[] =>
    [...nodes].sort((a, b) => {
      const statsA = statsMap.get(a.pid);
      const statsB = statsMap.get(b.pid);
      return compareMetrics(
        a.name,
        b.name,
        a.pid,
        b.pid,
        statsA?.subtreeCpuTenths ?? a.cpuTenths,
        statsB?.subtreeCpuTenths ?? b.cpuTenths,
        statsA?.subtreeMemoryKb ?? a.memoryKb,
        statsB?.subtreeMemoryKb ?? b.memoryKb,
        statsA?.subtreeIoBytesPerSec ?? safeIoRate(a.ioBytesPerSec),
        statsB?.subtreeIoBytesPerSec ?? safeIoRate(b.ioBytesPerSec),
        sortKey,
        sortDir,
      );
    });

  const rows: DisplayProcessRow[] = [];
  const parentPids: number[] = [];
  const visited = new Set<number>();

  const markSubtreeVisited = (rootPid: number) => {
    const stack: number[] = [rootPid];
    while (stack.length > 0) {
      const pid = stack.pop();
      if (pid === undefined) continue;
      const children = childrenMap.get(pid);
      if (!children) continue;
      for (let i = 0; i < children.length; i += 1) {
        const child = children[i];
        if (child && !visited.has(child.pid)) {
          visited.add(child.pid);
          stack.push(child.pid);
        }
      }
    }
  };

  const emitBranch = (root: ProcessInfo) => {
    const walkStack: Array<{ node: ProcessInfo; realDepth: number }> = [
      { node: root, realDepth: 0 },
    ];

    while (walkStack.length > 0) {
      const frame = walkStack.pop();
      if (!frame) continue;
      const { node, realDepth } = frame;
      if (visited.has(node.pid)) continue;

      const fallbackEligible = isTameEligible(node) ? 1 : 0;
      const stats = statsMap.get(node.pid) ?? {
        descendantCount: 0,
        visibleDescendantCount: 0,
        subtreeCpuTenths: node.cpuTenths,
        subtreeMemoryKb: node.memoryKb,
        subtreeIoBytesPerSec: safeIoRate(node.ioBytesPerSec),
        subtreeTamedCount: fallbackEligible === 1 && node.tamed ? 1 : 0,
        subtreeEligibleCount: fallbackEligible,
        hasMatchInSubtree: true,
      };
      if (isSearching && !stats.hasMatchInSubtree) {
        continue;
      }

      visited.add(node.pid);
      const rawChildren = childrenMap.get(node.pid) ?? [];
      const visibleChildren = isSearching
        ? rawChildren.filter(
            (child) => statsMap.get(child.pid)?.hasMatchInSubtree ?? false,
          )
        : rawChildren;

      const hasChildren = visibleChildren.length > 0;
      if (hasChildren) {
        parentPids.push(node.pid);
      }

      // While searching, always auto-expand matching branches so hits are visible.
      const isCollapsed =
        hasChildren && !isSearching
          ? defaultCollapsed !== toggledPids.has(node.pid)
          : false;

      const isDirect = directMatch.get(node.pid) ?? true;
      rows.push({
        proc: node,
        depth: Math.min(realDepth, MAX_VISUAL_DEPTH),
        hasChildren,
        descendantCount: isSearching
          ? stats.visibleDescendantCount
          : stats.descendantCount,
        isCollapsed,
        displayCpuTenths: isCollapsed
          ? stats.subtreeCpuTenths
          : node.cpuTenths,
        displayMemoryKb: isCollapsed ? stats.subtreeMemoryKb : node.memoryKb,
        displayIoBytesPerSec: isCollapsed
          ? stats.subtreeIoBytesPerSec
          : safeIoRate(node.ioBytesPerSec),
        subtreeTamedCount: stats.subtreeTamedCount,
        subtreeEligibleCount: stats.subtreeEligibleCount,
        isSearchContext: isSearching && !isDirect,
      });

      if (hasChildren) {
        if (isCollapsed) {
          markSubtreeVisited(node.pid);
        } else {
          const sortedChildren = sortNodes(visibleChildren);
          for (let i = sortedChildren.length - 1; i >= 0; i -= 1) {
            const child = sortedChildren[i];
            if (child) {
              walkStack.push({ node: child, realDepth: realDepth + 1 });
            }
          }
        }
      }
    }
  };

  for (const root of sortNodes(roots)) {
    emitBranch(root);
  }

  if (!isSearching && visited.size < byPid.size) {
    for (const proc of sortNodes(uniqueProcs)) {
      if (!visited.has(proc.pid)) {
        emitBranch(proc);
      }
    }
  }

  return { rows, parentPids, effectiveParent };
}
