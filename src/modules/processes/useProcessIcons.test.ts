import { act, renderHook, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";

const mockGetProcessIcons = vi.hoisted(() => vi.fn());

vi.mock("@/shared/ipc", () => ({
  commands: {
    getProcessIcons: mockGetProcessIcons,
  },
}));

import { useProcessIcons } from "./useProcessIcons";

describe("useProcessIcons", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mockGetProcessIcons.mockImplementation(async (paths: string[]) => {
      const data: Record<string, string | null> = {};
      for (const path of paths) {
        data[path] = `data:image/png;base64,${path}`;
      }
      return { status: "ok", data };
    });
  });

  it("bounds cached icons to 256 entries by evicting oldest entries", async () => {
    const { result } = renderHook(() => useProcessIcons(true));

    // Request 7 batches of 40 unique executables (280 total > 256 cap).
    for (let batch = 0; batch < 7; batch += 1) {
      const paths = Array.from(
        { length: 40 },
        (_, i) => `C:\\Apps\\app-${batch * 40 + i}.exe`,
      );
      await act(async () => {
        result.current.requestIcons(paths);
      });
      await waitFor(() => {
        expect(mockGetProcessIcons).toHaveBeenCalledTimes(batch + 1);
      });
    }

    // Oldest entries (0..23) should be evicted while newest entries (24..279) remain cached.
    expect(result.current.getIcon("C:\\Apps\\app-0.exe")).toBeNull();
    expect(result.current.getIcon("C:\\Apps\\app-23.exe")).toBeNull();
    expect(result.current.getIcon("C:\\Apps\\app-24.exe")).toBe(
      "data:image/png;base64,C:\\Apps\\app-24.exe",
    );
    expect(result.current.getIcon("C:\\Apps\\app-279.exe")).toBe(
      "data:image/png;base64,C:\\Apps\\app-279.exe",
    );
  });
});
