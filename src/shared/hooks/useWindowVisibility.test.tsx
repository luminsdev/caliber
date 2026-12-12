import { act, cleanup, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { WindowVisibilityEvent } from "@/shared/ipc";

const { mockListen, emitHostVisibility } = vi.hoisted(() => {
  let listener: ((event: { payload: WindowVisibilityEvent }) => void) | null =
    null;
  return {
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
});

vi.mock("@/shared/ipc", () => ({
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
    setDocumentVisibility("visible");
  });

  afterEach(() => {
    cleanup();
    setDocumentVisibility("visible");
  });

  it("pauses on host WindowVisibilityEvent even while document.visibilityState remains visible", async () => {
    const { result } = renderHook(() => useWindowVisibility());
    expect(result.current).toBe(true);

    await act(async () => {
      await Promise.resolve();
      emitHostVisibility(false);
    });
    expect(result.current).toBe(false);

    await act(async () => {
      emitHostVisibility(true);
    });
    expect(result.current).toBe(true);
  });

  it("combines document.visibilityState and host visibility via logical AND", async () => {
    const { result } = renderHook(() => useWindowVisibility());
    await act(async () => {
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
