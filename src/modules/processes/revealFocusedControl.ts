const FOCUS_RING_PX = 4;

/**
 * Scrolls a table region sideways when keyboard focus lands on a control that is
 * covered by the pinned Actions cell or cut off at the left edge. Browsers count a
 * covered control as visible, and `scroll-padding` does not help when it is only
 * partly covered. Pointer focus is ignored so the table never moves under a click.
 */
export function revealFocusedControl(region: HTMLElement, target: Element): void {
  if (!target.matches(":focus-visible")) return;
  const cell = target.closest("td, th");
  const pinnedCell = cell?.parentElement?.lastElementChild;
  if (!cell || !pinnedCell || cell === pinnedCell) return;

  const control = target.getBoundingClientRect();
  const coveredRight =
    control.right + FOCUS_RING_PX - pinnedCell.getBoundingClientRect().left;
  const cutLeft =
    region.getBoundingClientRect().left + FOCUS_RING_PX - control.left;
  if (coveredRight > 0) {
    region.scrollLeft += Math.ceil(coveredRight);
  } else if (cutLeft > 0) {
    region.scrollLeft -= Math.ceil(cutLeft);
  }
}
