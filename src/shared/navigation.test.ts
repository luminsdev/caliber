import * as fc from "fast-check";
import { describe, expect, it } from "vitest";
import {
  encodeProcessesFocusLink,
  encodeProcessesLockLink,
  encodeProcessesPortLink,
  encodeProcessesTopLink,
  MAX_LOCK_LINK_PATHS,
  parseProcessesDeepLink,
  type ProcessesFocusMetric,
} from "./navigation";

describe("Processes deep-link navigation grammar", () => {
  it("parses null, empty, port, top, focus, and raw_search queries", () => {
    expect(parseProcessesDeepLink(null)).toBeNull();
    expect(parseProcessesDeepLink(undefined)).toBeNull();
    expect(parseProcessesDeepLink("")).toBeNull();
    expect(parseProcessesDeepLink("   ")).toBeNull();

    expect(parseProcessesDeepLink("port:3000")).toEqual({
      kind: "port",
      portQuery: "3000",
    });
    expect(parseProcessesDeepLink("port:")).toEqual({
      kind: "port",
      portQuery: "",
    });
    expect(parseProcessesDeepLink("top:cpu")).toEqual({
      kind: "top",
      metric: "cpu",
    });
    expect(parseProcessesDeepLink("top:memory")).toEqual({
      kind: "top",
      metric: "memory",
    });
    expect(parseProcessesDeepLink("top:io")).toEqual({
      kind: "top",
      metric: "io",
    });
    expect(parseProcessesDeepLink("focus:io:4100:cargo.exe")).toEqual({
      kind: "focus",
      metric: "io",
      pid: 4100,
      processName: "cargo.exe",
    });
    expect(parseProcessesDeepLink("focus:cpu:8820:cargo.exe")).toEqual({
      kind: "focus",
      metric: "cpu",
      pid: 8820,
      processName: "cargo.exe",
    });
    expect(parseProcessesDeepLink("focus:memory:4100:Code.exe")).toEqual({
      kind: "focus",
      metric: "memory",
      pid: 4100,
      processName: "Code.exe",
    });
    expect(parseProcessesDeepLink("node")).toEqual({
      kind: "raw_search",
      query: "node",
    });
  });

  it("handles malformed percent-encoding, colons, empty names, and invalid PIDs safely", () => {
    // Malformed percent sequence must never throw URIError and preserves raw tail.
    expect(parseProcessesDeepLink("focus:cpu:8820:bad%E0%A4%A.exe")).toEqual({
      kind: "focus",
      metric: "cpu",
      pid: 8820,
      processName: "bad%E0%A4%A.exe",
    });

    // Colons inside decoded or raw process names are preserved intact.
    expect(parseProcessesDeepLink("focus:cpu:42:app:worker:1.exe")).toEqual({
      kind: "focus",
      metric: "cpu",
      pid: 42,
      processName: "app:worker:1.exe",
    });

    // Empty name tail falls back cleanly to "PID <pid>".
    expect(parseProcessesDeepLink("focus:cpu:8820:")).toEqual({
      kind: "focus",
      metric: "cpu",
      pid: 8820,
      processName: "PID 8820",
    });

    // Invalid PID (0, negative, non-numeric) or unsupported metric degrades to raw_search.
    for (const invalid of [
      "focus:cpu:0:System",
      "focus:cpu:-5:foo.exe",
      "focus:cpu:abc:foo.exe",
      "focus:gpu:100:foo.exe",
      "top:gpu",
    ]) {
      expect(parseProcessesDeepLink(invalid)).toEqual({
        kind: "raw_search",
        query: invalid,
      });
    }
  });

  it("round-trips arbitrary Unicode, colon, space, and percent process names cleanly", () => {
    const arbMetric = fc.constantFrom<ProcessesFocusMetric>(
      "cpu",
      "memory",
      "io",
    );
    const arbPid = fc.integer({ min: 1, max: 999_999 });
    const arbName = fc
      .string({ minLength: 1, maxLength: 64 })
      .filter((s) => s.trim().length > 0);

    fc.assert(
      fc.property(arbMetric, arbPid, arbName, (metric, pid, processName) => {
        const encoded = encodeProcessesFocusLink(metric, pid, processName);
        const parsed = parseProcessesDeepLink(encoded);
        expect(parsed).toEqual({
          kind: "focus",
          metric,
          pid,
          processName,
        });
      }),
      { numRuns: 200 },
    );

    fc.assert(
      fc.property(arbMetric, (metric) => {
        expect(parseProcessesDeepLink(encodeProcessesTopLink(metric))).toEqual({
          kind: "top",
          metric,
        });
      }),
      { numRuns: 20 },
    );

    fc.assert(
      fc.property(
        fc.string({ minLength: 0, maxLength: 20 }).map((s) => s.trim()),
        (portQuery) => {
          expect(
            parseProcessesDeepLink(encodeProcessesPortLink(portQuery)),
          ).toEqual({
            kind: "port",
            portQuery,
          });
        },
      ),
      { numRuns: 50 },
    );
  });

  it("encodes and parses single and batch file lock links with safe percent, pipe, and 64-path cap handling", () => {
    const single = "C:\\Dev\\my app\\100%_file.txt";
    const encodedSingle = encodeProcessesLockLink([single]);
    expect(encodedSingle.startsWith("lock:")).toBe(true);
    expect(parseProcessesDeepLink(encodedSingle)).toEqual({
      kind: "lock",
      paths: [single],
    });

    // Dedup case-insensitively and preserve pipes/percent inside paths
    const batch = [
      "  C:\\Temp\\a.log  ",
      "c:\\temp\\a.log",
      "C:\\Dev\\pipe|name\\100%.db",
      "",
    ];
    const encodedBatch = encodeProcessesLockLink(batch);
    expect(encodedBatch.startsWith("locks:")).toBe(true);
    expect(parseProcessesDeepLink(encodedBatch)).toEqual({
      kind: "lock",
      paths: ["C:\\Temp\\a.log", "C:\\Dev\\pipe|name\\100%.db"],
    });

    // Caps at MAX_LOCK_LINK_PATHS (64)
    const seventy = Array.from(
      { length: 70 },
      (_, idx) => `C:\\Dev\\locked_${idx}.dll`,
    );
    const parsedCap = parseProcessesDeepLink(encodeProcessesLockLink(seventy));
    expect(parsedCap?.kind).toBe("lock");
    if (parsedCap?.kind === "lock") {
      expect(parsedCap.paths).toHaveLength(MAX_LOCK_LINK_PATHS);
      expect(parsedCap.paths[0]).toBe("C:\\Dev\\locked_0.dll");
    }

    // Malformed percent sequences never throw URIError
    expect(parseProcessesDeepLink("lock:C:\\Users\\%TEMP%\\file.db")).toEqual({
      kind: "lock",
      paths: ["C:\\Users\\%TEMP%\\file.db"],
    });
    expect(parseProcessesDeepLink("locks:C:\\a%E0%A4%A|C:\\b")).toEqual({
      kind: "lock",
      paths: ["C:\\a%E0%A4%A", "C:\\b"],
    });

    // Empty lock payloads degrade safely to raw_search (never emit empty paths)
    expect(parseProcessesDeepLink("lock:")).toEqual({
      kind: "raw_search",
      query: "lock:",
    });
    expect(parseProcessesDeepLink("locks:|||")).toEqual({
      kind: "raw_search",
      query: "locks:|||",
    });

    // Property-based round trip for arbitrary path batches
    const arbPath = fc
      .string({ minLength: 1, maxLength: 48 })
      .map((s) => `C:\\Dev\\${s.trim()}`)
      .filter((s) => s.length > 7);
    fc.assert(
      fc.property(fc.array(arbPath, { minLength: 1, maxLength: 8 }), (raw) => {
        const expected: string[] = [];
        const seen = new Set<string>();
        for (const p of raw) {
          const trimmed = p.trim();
          const key = trimmed.toLowerCase();
          if (trimmed && !seen.has(key)) {
            seen.add(key);
            expected.push(trimmed);
          }
        }
        const parsed = parseProcessesDeepLink(encodeProcessesLockLink(raw));
        expect(parsed).toEqual({ kind: "lock", paths: expected });
      }),
      { numRuns: 100 },
    );
  });
});
