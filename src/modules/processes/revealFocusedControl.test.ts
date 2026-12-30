import { afterEach, describe, expect, it, vi } from "vitest";
import { revealFocusedControl } from "./revealFocusedControl";

const PINNED_LEFT = 400;

function setup(control: { left: number; right: number }, focusVisible = true) {
  document.body.innerHTML = `
    <div id="region"><table><tbody><tr>
      <td><button id="control"></button></td>
      <td><button id="pinned"></button></td>
    </tr></tbody></table></div>`;
  const region = document.querySelector<HTMLElement>("#region")!;
  const target = document.querySelector<HTMLElement>("#control")!;
  const pinned = document.querySelector<HTMLElement>("#pinned")!;
  const place = (el: Element, left: number, right: number) => {
    vi.spyOn(el, "getBoundingClientRect").mockReturnValue(
      new DOMRect(left, 0, right - left, 20),
    );
  };
  place(region, 0, 500);
  place(target, control.left, control.right);
  place(pinned.closest("td")!, PINNED_LEFT, 500);
  for (const el of [target, pinned]) {
    vi.spyOn(el, "matches").mockReturnValue(focusVisible);
  }
  region.scrollLeft = 50;
  return { region, target, pinned };
}

afterEach(() => {
  document.body.innerHTML = "";
});

describe("revealFocusedControl", () => {
  it.each([
    ["partly covered by the pinned cell", { left: 340, right: 460 }, 114],
    ["fully covered by the pinned cell", { left: 410, right: 490 }, 144],
    ["cut off at the left edge", { left: -9, right: 11 }, 37],
    ["already visible", { left: 100, right: 220 }, 50],
  ])("handles a control %s", (_name, box, expectedScrollLeft) => {
    const { region, target } = setup(box);
    revealFocusedControl(region, target);
    expect(region.scrollLeft).toBe(expectedScrollLeft);
  });

  it("does not move the table for pointer focus or for the pinned actions", () => {
    const pointer = setup({ left: 340, right: 460 }, false);
    revealFocusedControl(pointer.region, pointer.target);
    expect(pointer.region.scrollLeft).toBe(50);

    const actions = setup({ left: 340, right: 460 });
    revealFocusedControl(actions.region, actions.pinned);
    expect(actions.region.scrollLeft).toBe(50);
  });
});
