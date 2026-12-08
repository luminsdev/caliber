import { render } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import type { events, PowerStateEvent } from "@/shared/ipc";
import { useTauriEvent, type TauriEventSource } from "./useTauriEvent";

// Compile-time check: generated Tauri Specta event singletons satisfy TauriEventSource<T>.
type _AssertSpectaCompatible =
  (typeof events)["powerStateEvent"] extends TauriEventSource<PowerStateEvent>
    ? true
    : never;
const _spectaCompatible: _AssertSpectaCompatible = true;
void _spectaCompatible;

function Harness<T>({
  source,
  handler,
  enabled = true,
}: {
  source: TauriEventSource<T>;
  handler: (payload: T) => void;
  enabled?: boolean;
}) {
  useTauriEvent(source, handler, enabled);
  return null;
}

describe("useTauriEvent", () => {
  it("delivers payloads to the latest handler without re-subscribing", async () => {
    let emit: ((event: { payload: string }) => void) | undefined;
    const unlisten = vi.fn();
    const source: TauriEventSource<string> = {
      listen: vi.fn((cb) => {
        emit = cb;
        return Promise.resolve(unlisten);
      }),
    };

    const first = vi.fn();
    const second = vi.fn();

    const { rerender, unmount } = render(
      <Harness source={source} handler={first} />,
    );
    await Promise.resolve();

    emit?.({ payload: "a" });
    expect(first).toHaveBeenCalledWith("a");

    rerender(<Harness source={source} handler={second} />);
    expect(source.listen).toHaveBeenCalledTimes(1);

    emit?.({ payload: "b" });
    expect(second).toHaveBeenCalledWith("b");
    expect(first).toHaveBeenCalledTimes(1);

    unmount();
    expect(unlisten).toHaveBeenCalledTimes(1);
  });

  it("cleans up a late-resolving listen() promise if unmounted early", async () => {
    let resolveListen!: (stop: () => void) => void;
    const unlisten = vi.fn();
    const source: TauriEventSource<number> = {
      listen: vi.fn(
        () =>
          new Promise<() => void>((resolve) => {
            resolveListen = resolve;
          }),
      ),
    };

    const { unmount } = render(<Harness source={source} handler={vi.fn()} />);
    unmount();

    resolveListen(unlisten);
    await Promise.resolve();

    expect(unlisten).toHaveBeenCalledTimes(1);
  });

  it("holds zero subscriptions when enabled is false", () => {
    const source: TauriEventSource<number> = {
      listen: vi.fn(() => Promise.resolve(vi.fn())),
    };

    render(<Harness source={source} handler={vi.fn()} enabled={false} />);
    expect(source.listen).not.toHaveBeenCalled();
  });
});
