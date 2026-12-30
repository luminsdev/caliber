import { describe, expect, it } from "vitest";
import type { PortBinding, ProcessInfo } from "@/shared/ipc";
import {
  commandArguments,
  createPortOwnerLookup,
  describePortOwnerContext,
} from "./portOwner";

const NODE = "C:\\Program Files\\nodejs\\node.exe";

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
    memoryKb: 0,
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

function makeBinding(pid: number): PortBinding {
  return {
    protocol: "tcp",
    localAddr: "127.0.0.1",
    localPort: 3000,
    state: "LISTEN",
    pid,
    processName: "node.exe",
    exePath: NODE,
    creationTime: null,
    protected: false,
    protectedReason: null,
    accessLimited: false,
  };
}

describe("commandArguments", () => {
  it.each([
    ["quoted executable", `"${NODE}" "C:\\app\\vite.js" --port 5173`, '"C:\\app\\vite.js" --port 5173'],
    ["unquoted path with spaces", `${NODE} server.js`, "server.js"],
    ["name without extension", "node server.js", "server.js"],
    ["different letter case", `"${NODE.toUpperCase()}" server.js`, "server.js"],
  ])("drops the executable from a %s", (_label, commandLine, expected) => {
    expect(commandArguments(commandLine, "node.exe", NODE)).toBe(expected);
  });

  it.each([
    ["nothing follows the executable", `"${NODE}"`],
    ["the command line is blank", "   "],
  ])("returns null when %s", (_label, commandLine) => {
    expect(commandArguments(commandLine, "node.exe", NODE)).toBeNull();
  });

  it.each([
    ["the first word is another program", "launcher.exe node server.js"],
    ["the opening quote never closes", '"C:\\broken path\\node.exe server.js'],
  ])("keeps the whole line when %s", (_label, commandLine) => {
    expect(commandArguments(commandLine, "node.exe", NODE)).toBe(commandLine);
  });
});

describe("createPortOwnerLookup", () => {
  it("returns the command line and the running parent of a listener", () => {
    const owner = createPortOwnerLookup([
      makeProc(1000, "Code.exe", { creationTime: "100" }),
      makeProc(3120, "node.exe", {
        parentPid: 1000,
        creationTime: "200",
        exePath: NODE,
        commandLine: `"${NODE}" server.js`,
        hasWindow: true,
      }),
    ])(makeBinding(3120));

    expect(owner).toEqual({
      commandLine: `"${NODE}" server.js`,
      commandArguments: "server.js",
      parent: { kind: "running", pid: 1000, name: "Code.exe" },
      hasWindow: true,
    });
    expect(describePortOwnerContext(owner)).toBe(
      "Started by Code.exe (PID 1000)",
    );
  });

  it("does not name a newer process that reused the parent PID", () => {
    // As strings "99" sorts after "1000", so this also proves a numeric comparison.
    const reused = createPortOwnerLookup([
      makeProc(1000, "chrome.exe", { creationTime: "1000" }),
      makeProc(3120, "node.exe", { parentPid: 1000, creationTime: "99" }),
    ])(makeBinding(3120));

    expect(reused.parent).toEqual({ kind: "exited" });
    expect(describePortOwnerContext(reused)).toBe(
      "Started by a process that has exited · Command unavailable",
    );
  });

  it("keeps a parent whose start time Windows does not reveal", () => {
    const owner = createPortOwnerLookup([
      makeProc(900, "services.exe", { accessLimited: true }),
      makeProc(3120, "node.exe", { parentPid: 900, creationTime: "99" }),
    ])(makeBinding(3120));

    expect(owner.parent).toEqual({
      kind: "running",
      pid: 900,
      name: "services.exe",
    });
  });

  it("reports an exited parent when its PID is no longer in the snapshot", () => {
    const owner = createPortOwnerLookup([
      makeProc(3120, "node.exe", { parentPid: 1000 }),
    ])(makeBinding(3120));

    expect(owner.parent).toEqual({ kind: "exited" });
  });

  it.each([
    ["has no recorded parent", null],
    ["was started by the idle process", 0],
    ["is recorded as its own parent", 3120],
  ])("reports the parent as unavailable when the listener %s", (_label, parentPid) => {
    const owner = createPortOwnerLookup([
      makeProc(3120, "node.exe", { parentPid, commandLine: "node app.js" }),
    ])(makeBinding(3120));

    expect(describePortOwnerContext(owner)).toBe("Parent unavailable");
  });

  it("reports everything as unavailable when the listener is missing from the snapshot", () => {
    const owner = createPortOwnerLookup([])(makeBinding(3120));

    expect(owner).toEqual({
      commandLine: null,
      commandArguments: null,
      parent: { kind: "unavailable" },
      hasWindow: false,
    });
    expect(describePortOwnerContext(owner)).toBe(
      "Command and parent unavailable",
    );
  });
});
