import type { ProcessInfo } from "@/shared/ipc";

export type ProcessSortKey = "memory" | "cpu" | "name" | "pid";
export type SortDirection = "asc" | "desc";

export interface DisplayProcessRow {
  proc: ProcessInfo;
  depth: number;
  hasChildren: boolean;
  descendantCount: number;
  isCollapsed: boolean;
  displayCpuTenths: number;
  displayMemoryKb: number;
  isSearchContext: boolean;
}

export function formatCpuTenths(cpuTenths: number): string {
  const clamped = Math.max(0, Math.min(1000, cpuTenths));
  return `${(clamped / 10).toFixed(1)}%`;
}

export function formatMemoryMb(memoryKb: number): string {
  const mb = memoryKb / 1024;
  return mb >= 100 ? `${Math.round(mb)} MB` : `${mb.toFixed(1)} MB`;
}

export function matchesProcessQuery(
  proc: ProcessInfo,
  normalizedQuery: string,
): boolean {
  if (!normalizedQuery) return true;
  const tokens = normalizedQuery.split(/\s+/).filter(Boolean);
  const haystack =
    `${proc.pid} ${proc.name} ${proc.exePath ?? ""} ${proc.commandLine ?? ""} ${proc.listeningPorts.join(" ")}`.toLowerCase();
  return tokens.every((tok) => haystack.includes(tok));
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
    case "pid":
      cmp = aPid - bPid;
      break;
    case "name":
      cmp = aName.toLowerCase().localeCompare(bName.toLowerCase());
      break;
  }

  if (cmp === 0) {
    cmp = aName.toLowerCase().localeCompare(bName.toLowerCase()) || aPid - bPid;
    return cmp;
  }
  return sortDir === "asc" ? cmp : -cmp;
}

export function buildFlatRows(
  processes: ProcessInfo[],
  normalizedQuery: string,
  sortKey: ProcessSortKey,
  sortDir: SortDirection,
): DisplayProcessRow[] {
  const filtered = processes.filter((proc) =>
    matchesProcessQuery(proc, normalizedQuery),
  );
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
      sortKey,
      sortDir,
    ),
  );

  return filtered.map((proc) => ({
    proc,
    depth: 0,
    hasChildren: false,
    descendantCount: 0,
    isCollapsed: false,
    displayCpuTenths: proc.cpuTenths,
    displayMemoryKb: proc.memoryKb,
    isSearchContext: false,
  }));
}

interface SubtreeStats {
  descendantCount: number;
  subtreeCpuTenths: number;
  subtreeMemoryKb: number;
  hasMatchInSubtree: boolean;
}

export function buildCollapsibleTreeRows(
  processes: ProcessInfo[],
  normalizedQuery: string,
  sortKey: ProcessSortKey,
  sortDir: SortDirection,
  defaultCollapsed: boolean,
  toggledPids: ReadonlySet<number>,
): { rows: DisplayProcessRow[]; parentPids: number[] } {
  const byPid = new Map<number, ProcessInfo>();
  const childrenMap = new Map<number, ProcessInfo[]>();

  for (const proc of processes) {
    byPid.set(proc.pid, proc);
  }

  const roots: ProcessInfo[] = [];
  for (const proc of processes) {
    if (
      proc.parentPid !== null &&
      proc.parentPid !== proc.pid &&
      byPid.has(proc.parentPid)
    ) {
      const list = childrenMap.get(proc.parentPid) ?? [];
      list.push(proc);
      childrenMap.set(proc.parentPid, list);
    } else {
      roots.push(proc);
    }
  }

  const isSearching = normalizedQuery.length > 0;
  const directMatch = new Map<number, boolean>();
  for (const proc of processes) {
    directMatch.set(proc.pid, matchesProcessQuery(proc, normalizedQuery));
  }

  // Compute subtree roll-ups with cycle protection.
  const statsMap = new Map<number, SubtreeStats>();
  const computing = new Set<number>();

  const computeStats = (proc: ProcessInfo, depth: number): SubtreeStats => {
    const cached = statsMap.get(proc.pid);
    if (cached) return cached;
    if (computing.has(proc.pid) || depth > 12) {
      return {
        descendantCount: 0,
        subtreeCpuTenths: proc.cpuTenths,
        subtreeMemoryKb: proc.memoryKb,
        hasMatchInSubtree: directMatch.get(proc.pid) ?? false,
      };
    }

    computing.add(proc.pid);
    let descendantCount = 0;
    let subtreeCpuTenths = proc.cpuTenths;
    let subtreeMemoryKb = proc.memoryKb;
    let hasMatchInSubtree = directMatch.get(proc.pid) ?? false;

    const children = childrenMap.get(proc.pid);
    if (children) {
      for (const child of children) {
        const childStats = computeStats(child, depth + 1);
        descendantCount += 1 + childStats.descendantCount;
        subtreeCpuTenths = Math.min(
          1000,
          subtreeCpuTenths + childStats.subtreeCpuTenths,
        );
        subtreeMemoryKb += childStats.subtreeMemoryKb;
        if (childStats.hasMatchInSubtree) {
          hasMatchInSubtree = true;
        }
      }
    }

    computing.delete(proc.pid);
    const stats: SubtreeStats = {
      descendantCount,
      subtreeCpuTenths,
      subtreeMemoryKb,
      hasMatchInSubtree,
    };
    statsMap.set(proc.pid, stats);
    return stats;
  };

  for (const proc of processes) {
    computeStats(proc, 0);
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
        sortKey,
        sortDir,
      );
    });

  const rows: DisplayProcessRow[] = [];
  const parentPids: number[] = [];
  const visited = new Set<number>();

  const markSubtreeVisited = (pid: number, depth = 0) => {
    if (depth > 12) return;
    const children = childrenMap.get(pid);
    if (!children) return;
    for (const child of children) {
      if (!visited.has(child.pid)) {
        visited.add(child.pid);
        markSubtreeVisited(child.pid, depth + 1);
      }
    }
  };

  const walk = (node: ProcessInfo, depth: number) => {
    if (visited.has(node.pid) || depth > 8) return;
    const stats = statsMap.get(node.pid) ?? {
      descendantCount: 0,
      subtreeCpuTenths: node.cpuTenths,
      subtreeMemoryKb: node.memoryKb,
      hasMatchInSubtree: true,
    };
    if (isSearching && !stats.hasMatchInSubtree) {
      return;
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
      depth,
      hasChildren,
      descendantCount: stats.descendantCount,
      isCollapsed,
      displayCpuTenths: isCollapsed
        ? stats.subtreeCpuTenths
        : node.cpuTenths,
      displayMemoryKb: isCollapsed ? stats.subtreeMemoryKb : node.memoryKb,
      isSearchContext: isSearching && !isDirect,
    });

    if (hasChildren) {
      if (isCollapsed) {
        markSubtreeVisited(node.pid);
      } else {
        for (const child of sortNodes(visibleChildren)) {
          walk(child, depth + 1);
        }
      }
    }
  };

  for (const root of sortNodes(roots)) {
    walk(root, 0);
  }
  for (const proc of sortNodes(processes)) {
    if (!visited.has(proc.pid)) {
      walk(proc, 0);
    }
  }

  return { rows, parentPids };
}
