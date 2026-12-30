import type { PortBinding, ProcessInfo } from "@/shared/ipc";
import { startedBefore } from "./processTree";

export type PortOwnerParent =
  | { kind: "running"; pid: number; name: string }
  | { kind: "exited" }
  | { kind: "unavailable" };

export interface PortOwner {
  /** Full command line, or null when Windows does not let Caliber read it. */
  commandLine: string | null;
  /** Command line without the leading executable, or null when there is nothing after it. */
  commandArguments: string | null;
  parent: PortOwnerParent;
  hasWindow: boolean;
}

const UNKNOWN_OWNER: PortOwner = {
  commandLine: null,
  commandArguments: null,
  parent: { kind: "unavailable" },
  hasWindow: false,
};

function resolveParent(
  child: ProcessInfo,
  byPid: ReadonlyMap<number, ProcessInfo>,
): PortOwnerParent {
  // PID 0 is the idle process. Windows records it as the parent of System only.
  if (!child.parentPid || child.parentPid === child.pid) {
    return { kind: "unavailable" };
  }
  const parent = byPid.get(child.parentPid);
  return parent && startedBefore(parent, child)
    ? { kind: "running", pid: parent.pid, name: parent.name }
    : { kind: "exited" };
}

function executableStem(path: string): string {
  const separator = Math.max(path.lastIndexOf("\\"), path.lastIndexOf("/"));
  const fileName = path.slice(separator + 1);
  return fileName.toLowerCase().replace(/\.exe$/, "");
}

/**
 * Drops the leading executable, which the row already names, so the part that tells
 * two `node.exe` listeners apart comes first. Keeps the whole line when the first
 * word is not the process itself.
 */
export function commandArguments(
  commandLine: string,
  processName: string,
  exePath: string | null,
): string | null {
  const line = commandLine.trim();
  let executable: string;
  let rest: string;
  if (line.startsWith('"')) {
    const end = line.indexOf('"', 1);
    if (end < 0) return line;
    executable = line.slice(1, end);
    rest = line.slice(end + 1);
  } else if (exePath && line.toLowerCase().startsWith(exePath.toLowerCase())) {
    executable = exePath;
    rest = line.slice(exePath.length);
  } else {
    const end = line.search(/\s/);
    executable = end < 0 ? line : line.slice(0, end);
    rest = end < 0 ? "" : line.slice(end);
  }
  if (executableStem(executable) !== executableStem(processName)) {
    return line || null;
  }
  return rest.trim() || null;
}

/** Joins listeners to the processes captured in the same snapshot. */
export function createPortOwnerLookup(
  processes: readonly ProcessInfo[],
): (binding: PortBinding) => PortOwner {
  const byPid = new Map(processes.map((proc) => [proc.pid, proc]));
  return (binding) => {
    const proc = byPid.get(binding.pid);
    if (!proc) {
      return UNKNOWN_OWNER;
    }
    const commandLine = proc.commandLine?.trim() || null;
    return {
      commandLine,
      commandArguments: commandLine
        ? commandArguments(commandLine, proc.name, proc.exePath)
        : null,
      parent: resolveParent(proc, byPid),
      hasWindow: proc.hasWindow,
    };
  };
}

/** One line naming the parent, plus whatever Windows does not let Caliber read. */
export function describePortOwnerContext({
  commandLine,
  parent,
}: PortOwner): string {
  if (parent.kind === "unavailable") {
    return commandLine === null
      ? "Command and parent unavailable"
      : "Parent unavailable";
  }
  const startedBy =
    parent.kind === "running"
      ? `Started by ${parent.name} (PID ${parent.pid})`
      : "Started by a process that has exited";
  return commandLine === null
    ? `${startedBy} · Command unavailable`
    : startedBy;
}
