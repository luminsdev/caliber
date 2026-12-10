export type ProcessesFocusMetric = "cpu" | "memory" | "io";

export const MAX_LOCK_LINK_PATHS = 64;

export type ProcessesDeepLink =
  | { kind: "port"; portQuery: string }
  | { kind: "top"; metric: ProcessesFocusMetric }
  | {
      kind: "focus";
      metric: ProcessesFocusMetric;
      pid: number;
      processName: string;
    }
  | { kind: "lock"; paths: string[] }
  | { kind: "raw_search"; query: string };

const FOCUS_LINK_RE = /^focus:(cpu|memory|io):(\d+):(.*)$/;

function safeDecodeUriComponent(raw: string): string {
  try {
    return decodeURIComponent(raw);
  } catch {
    return raw;
  }
}

function normalizeUniquePaths(paths: readonly string[]): string[] {
  const unique: string[] = [];
  const seen = new Set<string>();
  for (const raw of paths) {
    const trimmed = raw.trim();
    if (trimmed.length === 0) continue;
    const key = trimmed.toLowerCase();
    if (seen.has(key)) continue;
    seen.add(key);
    unique.push(trimmed);
    if (unique.length >= MAX_LOCK_LINK_PATHS) break;
  }
  return unique;
}

export function encodeProcessesPortLink(portQuery: string): string {
  return `port:${portQuery.trim()}`;
}

export function encodeProcessesTopLink(metric: ProcessesFocusMetric): string {
  return `top:${metric}`;
}

export function encodeProcessesFocusLink(
  metric: ProcessesFocusMetric,
  pid: number,
  processName: string,
): string {
  return `focus:${metric}:${pid}:${encodeURIComponent(processName)}`;
}

export function encodeProcessesLockLink(paths: readonly string[]): string {
  const unique = normalizeUniquePaths(paths);
  if (unique.length === 0) {
    return "";
  }
  if (unique.length === 1) {
    return `lock:${encodeURIComponent(unique[0]!)}`;
  }
  return `locks:${unique.map(encodeURIComponent).join("|")}`;
}

export function parseProcessesDeepLink(
  rawQuery: string | null | undefined,
): ProcessesDeepLink | null {
  if (rawQuery == null) {
    return null;
  }
  const trimmed = rawQuery.trim();
  if (trimmed.length === 0) {
    return null;
  }

  if (trimmed.startsWith("port:")) {
    return {
      kind: "port",
      portQuery: trimmed.slice("port:".length).trim(),
    };
  }

  if (trimmed === "top:cpu") {
    return { kind: "top", metric: "cpu" };
  }

  if (trimmed === "top:memory") {
    return { kind: "top", metric: "memory" };
  }

  if (trimmed === "top:io") {
    return { kind: "top", metric: "io" };
  }

  if (trimmed.startsWith("lock:")) {
    const tail = trimmed.slice("lock:".length);
    const decoded = safeDecodeUriComponent(tail).trim();
    if (decoded.length > 0) {
      return { kind: "lock", paths: [decoded] };
    }
    return { kind: "raw_search", query: trimmed };
  }

  if (trimmed.startsWith("locks:")) {
    const tail = trimmed.slice("locks:".length);
    const rawItems = tail.split("|").map((part) => safeDecodeUriComponent(part));
    const paths = normalizeUniquePaths(rawItems);
    if (paths.length > 0) {
      return { kind: "lock", paths };
    }
    return { kind: "raw_search", query: trimmed };
  }

  const focusMatch = FOCUS_LINK_RE.exec(trimmed);
  if (focusMatch) {
    const metric = focusMatch[1] as ProcessesFocusMetric;
    const pid = Number(focusMatch[2]);
    if (Number.isSafeInteger(pid) && pid > 0) {
      const rawName = focusMatch[3] ?? "";
      const decodedName = safeDecodeUriComponent(rawName);
      return {
        kind: "focus",
        metric,
        pid,
        processName: decodedName.length > 0 ? decodedName : `PID ${pid}`,
      };
    }
  }

  return { kind: "raw_search", query: trimmed };
}
