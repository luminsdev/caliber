import { act, renderHook } from "@testing-library/react";

const setZoom = vi.hoisted(() => vi.fn<(scale: number) => Promise<void>>());

vi.mock("@tauri-apps/api/webview", () => ({
  getCurrentWebview: () => ({ setZoom }),
}));

const KEY = "caliber:interface-scale";

/** A fresh module, as after a restart of the app. */
async function start() {
  vi.resetModules();
  return import("./useInterfaceScale");
}

describe("interface scale", () => {
  beforeEach(() => {
    window.localStorage.clear();
    setZoom.mockReset();
    setZoom.mockResolvedValue(undefined);
  });

  it("starts at 100% and leaves the window alone", async () => {
    const { useApplyInterfaceScale, useInterfaceScale } = await start();
    const { result } = renderHook(() => {
      useApplyInterfaceScale();
      return useInterfaceScale();
    });

    expect(result.current).toBe(1);
    expect(setZoom).not.toHaveBeenCalled();
  });

  it("zooms the window to the size of the last run", async () => {
    window.localStorage.setItem(KEY, "1.25");
    const { useApplyInterfaceScale } = await start();
    renderHook(() => useApplyInterfaceScale());

    expect(setZoom).toHaveBeenCalledExactlyOnceWith(1.25);
  });

  it.each(["7", "0", "-1", "large", ""])(
    "ignores the stored value %j",
    async (stored) => {
      window.localStorage.setItem(KEY, stored);
      const { useInterfaceScale } = await start();

      expect(renderHook(() => useInterfaceScale()).result.current).toBe(1);
    },
  );

  it("applies and stores a new size, and can go back to 100%", async () => {
    const { setInterfaceScale, useApplyInterfaceScale } = await start();
    renderHook(() => useApplyInterfaceScale());

    act(() => setInterfaceScale(1.1));
    expect(window.localStorage.getItem(KEY)).toBe("1.1");
    act(() => setInterfaceScale(1));

    expect(setZoom.mock.calls).toEqual([[1.1], [1]]);
  });

  it("steps through the sizes and stops at both ends", async () => {
    const { INTERFACE_SCALES, stepInterfaceScale, useInterfaceScale } =
      await start();
    const { result } = renderHook(() => useInterfaceScale());
    const step = (direction: 1 | -1) => {
      act(() => stepInterfaceScale(direction));
      return result.current;
    };

    expect([step(1), step(1), step(1)]).toEqual([1.1, 1.25, 1.25]);
    expect(INTERFACE_SCALES.map(() => step(-1))).toEqual([1.1, 1, 0.9, 0.9]);
  });

  it("follows a change made in another window", async () => {
    const { useApplyInterfaceScale } = await start();
    renderHook(() => useApplyInterfaceScale());

    window.localStorage.setItem(KEY, "0.9");
    act(() => {
      window.dispatchEvent(new StorageEvent("storage", { key: KEY }));
    });

    expect(setZoom).toHaveBeenCalledExactlyOnceWith(0.9);
  });

  it("keeps the choice for this run when it cannot be stored", async () => {
    const { setInterfaceScale, useInterfaceScale } = await start();
    const { result } = renderHook(() => useInterfaceScale());
    const setItem = vi
      .spyOn(Storage.prototype, "setItem")
      .mockImplementation(() => {
        throw new Error("denied");
      });

    act(() => setInterfaceScale(1.25));
    setItem.mockRestore();

    expect(result.current).toBe(1.25);
  });

  it("does not fail when the window refuses to zoom", async () => {
    setZoom.mockRejectedValue(new Error("not allowed"));
    const { setInterfaceScale, useApplyInterfaceScale, useInterfaceScale } =
      await start();
    const { result } = renderHook(() => {
      useApplyInterfaceScale();
      return useInterfaceScale();
    });

    await act(async () => setInterfaceScale(1.1));

    expect(result.current).toBe(1.1);
  });
});
