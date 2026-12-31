import { useEffect } from "react";

type PopoverElement = HTMLElement & { hidePopover?: () => void };

function isOpen(el: PopoverElement): boolean {
  try {
    return el.matches(":popover-open");
  } catch {
    // The selector is unknown where the Popover API is missing.
    return false;
  }
}

/**
 * Closes an open `popover="auto"` once focus moves past it. The browser closes it on a click
 * elsewhere or Escape, but not on Tab, so it would stay in front of the control that has focus.
 */
export function useClosePopoversOnFocusLeave(): void {
  useEffect(() => {
    const onFocusIn = (event: FocusEvent) => {
      const target = event.target;
      if (!(target instanceof Element)) return;
      const ownerOf = target
        .closest("[popovertarget]")
        ?.getAttribute("popovertarget");
      for (const el of document.querySelectorAll<PopoverElement>(
        '[popover="auto"]',
      )) {
        if (el.contains(target) || el.id === ownerOf || !isOpen(el)) continue;
        el.hidePopover?.();
      }
    };

    document.addEventListener("focusin", onFocusIn);
    return () => document.removeEventListener("focusin", onFocusIn);
  }, []);
}
