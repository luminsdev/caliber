import { act, cleanup, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { WindowVisibilityEvent } from "@/shared/ipc";

const { mockGetWindowVisibility, mockListen, emitHostVisibility } = vi.hoisted(
  () => {
    let listener: ((event: { payload: WindowVisibilityEvent }) => void) | null =
      null;
    return {
      mockGetWindowVisibility: vi.fn(),
      mockListen: vi.fn(
        async (cb: (event: { payload: WindowVisibilityEvent }) => void) => {
          listener = cb;
          return () => {
            listener = null;
          };
        },
      ),
      emitHostVisibility: (visible: boolean) => {
        listener?.({ payload: { visible } });
      },
    };
  },
);

vi.mock("@/shared/ipc", () => ({
  commands: {
    getWindowVisibility: mockGetWindowVisibility,
  },
  events: {
    windowVisibilityEvent: {
      listen: mockListen,
    },
  },
}));

import { useWindowVisibility } from "./useWindowVisibility";

function setDocumentVisibility(state: DocumentVisibilityState) {
  Object.defineProperty(document, "visibilityState", {
    configurable: true,
    value: state,
  });
  document.dispatchEvent(new Event("visibilitychange"));
}

describe("useWindowVisibility", () => {
  beforeEach(() => {
    mockListen.mockClear();
    mockGetWindowVisibility.mockReset();
    mockGetWindowVisibility.mockResolvedValue({ status: "ok", data: true });
    setDocumentVisibility("visible");
  });

  afterEach(() => {
    cleanup();
    setDocumentVisibility("visible");
  });

  it("starts hidden until initial host visibility hydrates and stays false on start_minimized boot", async () => {
    mockGetWindowVisibility.mockResolvedValueOnce({
      status: "ok",
      data: false,
    });

    const { result } = renderHook(() => useWindowVisibility());
    // Must stay false before hydration resolves so start_minimized never fires an initial poll.
    expect(result.current).toBe(false);

    await act(async () => {
      await Promise.resolve();
      await Promise.resolve();
    });
    expect(result.current).toBe(false);

    await act(async () => {
      emitHostVisibility(true);
    });
    expect(result.current).toBe(true);
  });

  it("pauses on host WindowVisibilityEvent even while document.visibilityState remains visible", async () => {
    const { result } = renderHook(() => useWindowVisibility());
    await act(async () => {
      await Promise.resolve();
      await Promise.resolve();
    });
    expect(result.current).toBe(true);

    await act(async () => {
      emitHostVisibility(false);
    });
    expect(result.current).toBe(false);

    await act(async () => {
      emitHostVisibility(true);
    });
    expect(result.current).toBe(true);
  });

  it("ignores stale initial query resolution if a live WindowVisibilityEvent already arrived", async () => {
    let resolveInitial!: (res: { status: "ok"; data: boolean }) => void;
    mockGetWindowVisibility.mockReturnValueOnce(
      new Promise((resolve) => {
        resolveInitial = resolve;
      }),
    );

    const { result } = renderHook(() => useWindowVisibility());
    await act(async () => {
      await Promise.resolve();
      emitHostVisibility(false);
    });
    expect(result.current).toBe(false);

    await act(async () => {
      resolveInitial({ status: "ok", data: true });
      await Promise.resolve();
    });
    expect(result.current).toBe(false);
  });

  it("combines document.visibilityState and host visibility via logical AND", async () => {
    const { result } = renderHook(() => useWindowVisibility());
    await act(async () => {
      await Promise.resolve();
      await Promise.resolve();
    });
    expect(result.current).toBe(true);

    act(() => {
      setDocumentVisibility("hidden");
    });
    expect(result.current).toBe(false);

    await act(async () => {
      emitHostVisibility(false);
    });
    expect(result.current).toBe(false);

    act(() => {
      setDocumentVisibility("visible");
    });
    // Still hidden by host WebView2 ShowWindow(SW_HIDE)
    expect(result.current).toBe(false);

    await act(async () => {
      emitHostVisibility(true);
    });
    expect(result.current).toBe(true);
  });
});
