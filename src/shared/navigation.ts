export type ProcessesFocusMetric = "cpu" | "memory";

export type ProcessesDeepLink =
  | { kind: "port"; portQuery: string }
  | { kind: "top"; metric: ProcessesFocusMetric }
  | {
      kind: "focus";
      metric: ProcessesFocusMetric;
      pid: number;
      processName: string;
    }
  | { kind: "raw_search"; query: string };

const FOCUS_LINK_RE = /^focus:(cpu|memory):(\d+):(.*)$/;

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

  const focusMatch = FOCUS_LINK_RE.exec(trimmed);
  if (focusMatch) {
    const metric = focusMatch[1] as ProcessesFocusMetric;
    const pid = Number(focusMatch[2]);
    if (Number.isSafeInteger(pid) && pid > 0) {
      const rawName = focusMatch[3] ?? "";
      let decodedName: string;
      try {
        decodedName = decodeURIComponent(rawName);
      } catch {
        decodedName = rawName;
      }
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
