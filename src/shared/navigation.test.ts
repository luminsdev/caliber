import fc from "fast-check";
import { describe, expect, it } from "vitest";
import {
  encodeProcessesFocusLink,
  encodeProcessesPortLink,
  encodeProcessesTopLink,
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
    const arbMetric = fc.constantFrom<ProcessesFocusMetric>("cpu", "memory");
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
});
