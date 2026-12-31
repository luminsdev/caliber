import { act, cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { useClosePopoversOnFocusLeave } from "./useClosePopoversOnFocusLeave";

function Harness({ kind = "auto" }: { kind?: "auto" | "manual" }) {
  useClosePopoversOnFocusLeave();
  return (
    <>
      <button type="button" popoverTarget="panel">
        Open
      </button>
      <div id="panel" popover={kind} data-testid="panel">
        <button type="button">Inside</button>
      </div>
      <button type="button">Outside</button>
    </>
  );
}

/** jsdom has no Popover API, so the open state is simulated. */
function openPanel(): { hide: ReturnType<typeof vi.fn> } {
  const panel = screen.getByTestId("panel");
  const matches = panel.matches.bind(panel);
  let open = true;
  const hide = vi.fn(() => {
    open = false;
  });
  panel.matches = (selector: string) =>
    selector === ":popover-open" ? open : matches(selector);
  Object.defineProperty(panel, "hidePopover", {
    configurable: true,
    value: hide,
  });
  return { hide };
}

const focus = (name: string) =>
  act(() => {
    screen.getByRole("button", { name, hidden: true }).focus();
  });

describe("useClosePopoversOnFocusLeave", () => {
  afterEach(cleanup);

  it("closes an open popover when focus moves past it", () => {
    render(<Harness />);
    const { hide } = openPanel();

    focus("Inside");
    expect(hide).not.toHaveBeenCalled();

    focus("Outside");
    expect(hide).toHaveBeenCalledTimes(1);

    focus("Open");
    focus("Outside");
    expect(hide).toHaveBeenCalledTimes(1);
  });

  it("keeps the popover open while focus is on its own button", () => {
    render(<Harness />);
    const { hide } = openPanel();

    focus("Inside");
    focus("Open");
    expect(hide).not.toHaveBeenCalled();
  });

  it("leaves notices alone, which close by themselves", () => {
    render(<Harness kind="manual" />);
    const { hide } = openPanel();

    focus("Outside");
    expect(hide).not.toHaveBeenCalled();
  });

  it("stops listening after unmount", () => {
    const outside = document.createElement("button");
    document.body.append(outside);
    const { unmount } = render(<Harness />);
    const remove = vi.spyOn(document, "removeEventListener");
    unmount();
    expect(remove).toHaveBeenCalledWith("focusin", expect.any(Function));
    remove.mockRestore();
    outside.remove();
  });
});
