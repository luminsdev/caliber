import { act, fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { ConfirmDialog } from "./ConfirmDialog";
import {
  resetTopLayerExitTransitionCache,
  supportsTopLayerExitTransition,
} from "./topLayerTransition";

describe("ConfirmDialog", () => {
  it("opens via jsdom attribute fallback, labels via useId, and invokes confirm/cancel", () => {
    const onConfirm = vi.fn();
    const onCancel = vi.fn();

    const { rerender } = render(
      <ConfirmDialog
        open={false}
        title="Terminate node.exe?"
        description="Immediate termination."
        confirmLabel="Terminate Process"
        busyLabel="Terminating..."
        busy={false}
        onConfirm={onConfirm}
        onCancel={onCancel}
      >
        <p>Extra details</p>
      </ConfirmDialog>,
    );

    expect(
      screen.queryByRole("heading", { name: "Terminate node.exe?" }),
    ).not.toBeInTheDocument();

    rerender(
      <ConfirmDialog
        open={true}
        title="Terminate node.exe?"
        description="Immediate termination."
        confirmLabel="Terminate Process"
        busyLabel="Terminating..."
        busy={false}
        onConfirm={onConfirm}
        onCancel={onCancel}
      >
        <p>Extra details</p>
      </ConfirmDialog>,
    );

    const dialog = document.querySelector("dialog.caliber-dialog");
    expect(dialog).not.toBeNull();
    expect(dialog).toHaveAttribute("open");
    expect(dialog).not.toHaveAttribute("role");
    expect(dialog).not.toHaveAttribute("aria-modal");

    const heading = screen.getByRole("heading", { name: "Terminate node.exe?" });
    expect(dialog?.getAttribute("aria-labelledby")).toBe(heading.id);
    expect(screen.getByText("Immediate termination.")).toBeInTheDocument();
    expect(screen.getByText("Extra details")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    expect(onCancel).toHaveBeenCalledTimes(1);

    const confirmBtn = screen.getByRole("button", {
      name: "Terminate Process",
    });
    expect(confirmBtn).toHaveClass("caliber-btn", "caliber-btn-danger");
    expect(confirmBtn).not.toHaveClass("caliber-btn-primary");
    fireEvent.click(confirmBtn);
    expect(onConfirm).toHaveBeenCalledTimes(1);
  });

  it("displays busyLabel and blocks cancel/confirm while busy", () => {
    const onConfirm = vi.fn();
    const onCancel = vi.fn();

    render(
      <ConfirmDialog
        open={true}
        title="Clean Caches?"
        confirmLabel="Move to Recycle Bin"
        busyLabel="Cleaning..."
        confirmTone="primary"
        busy={true}
        onConfirm={onConfirm}
        onCancel={onCancel}
      />,
    );

    const confirmBtn = screen.getByRole("button", { name: "Cleaning..." });
    const cancelBtn = screen.getByRole("button", { name: "Cancel" });
    expect(confirmBtn).toBeDisabled();
    expect(cancelBtn).toBeDisabled();

    const dialog = document.querySelector("dialog")!;
    fireEvent(dialog, new Event("cancel", { cancelable: true }));
    expect(onCancel).not.toHaveBeenCalled();
  });

  it("focuses Cancel button after showModal() even when children contain focusable controls", () => {
    const onConfirm = vi.fn();
    const onCancel = vi.fn();
    const callOrder: string[] = [];

    const { rerender } = render(
      <ConfirmDialog
        open={false}
        title="Delete Permanently?"
        confirmLabel="Delete"
        confirmTone="danger"
        onConfirm={onConfirm}
        onCancel={onCancel}
      >
        <label>
          <input type="checkbox" aria-label="Also remove backups" />
          Also remove backups
        </label>
      </ConfirmDialog>,
    );

    const dialog = document.querySelector("dialog.caliber-dialog") as HTMLDialogElement;
    const showModalSpy = vi.fn(function (this: HTMLDialogElement) {
      callOrder.push("showModal");
      this.setAttribute("open", "");
      // Simulate HTML <dialog>.showModal() focusing steps: [autofocus] or first focusable descendant.
      const target =
        this.querySelector<HTMLElement>("[autofocus]") ??
        this.querySelector<HTMLElement>("input, button");
      target?.focus();
    });
    const closeSpy = vi.fn(function (this: HTMLDialogElement) {
      this.removeAttribute("open");
    });
    dialog.showModal = showModalSpy;
    dialog.close = closeSpy;

    const focusSpy = vi
      .spyOn(HTMLButtonElement.prototype, "focus")
      .mockImplementation(function (this: HTMLButtonElement) {
        if (this.textContent === "Cancel") {
          callOrder.push("cancel.focus");
        }
        HTMLElement.prototype.focus.call(this);
      });

    try {
      rerender(
        <ConfirmDialog
          open={true}
          title="Delete Permanently?"
          confirmLabel="Delete"
          confirmTone="danger"
          onConfirm={onConfirm}
          onCancel={onCancel}
        >
          <label>
            <input type="checkbox" aria-label="Also remove backups" />
            Also remove backups
          </label>
        </ConfirmDialog>,
      );

      const cancelBtn = screen.getByRole("button", { name: "Cancel" });
      expect(showModalSpy).toHaveBeenCalledTimes(1);
      expect(cancelBtn).toHaveFocus();
      expect(callOrder).toEqual(["showModal", "cancel.focus"]);
    } finally {
      focusSpy.mockRestore();
    }
  });

  it("focuses Cancel on open in jsdom fallback and does not steal focus when tone changes while open", () => {
    const onConfirm = vi.fn();
    const onCancel = vi.fn();

    const { rerender } = render(
      <ConfirmDialog
        open={true}
        title="Clean Caches?"
        confirmLabel="Move to Recycle Bin"
        confirmTone="primary"
        onConfirm={onConfirm}
        onCancel={onCancel}
      >
        <input type="checkbox" aria-label="Bypass Recycle Bin" />
      </ConfirmDialog>,
    );

    const checkbox = screen.getByRole("checkbox", {
      name: "Bypass Recycle Bin",
    });
    checkbox.focus();
    expect(checkbox).toHaveFocus();

    // Toggling permanent mode switches confirmTone from primary -> danger while already open.
    rerender(
      <ConfirmDialog
        open={true}
        title="Clean Caches?"
        confirmLabel="Delete Permanently"
        confirmTone="danger"
        onConfirm={onConfirm}
        onCancel={onCancel}
      >
        <input type="checkbox" aria-label="Bypass Recycle Bin" />
      </ConfirmDialog>,
    );
    expect(checkbox).toHaveFocus();

    // Closing and reopening directly in danger mode focuses Cancel in jsdom fallback too.
    rerender(
      <ConfirmDialog
        open={false}
        title="Clean Caches?"
        confirmLabel="Delete Permanently"
        confirmTone="danger"
        onConfirm={onConfirm}
        onCancel={onCancel}
      >
        <input type="checkbox" aria-label="Bypass Recycle Bin" />
      </ConfirmDialog>,
    );
    rerender(
      <ConfirmDialog
        open={true}
        title="Clean Caches?"
        confirmLabel="Delete Permanently"
        confirmTone="danger"
        onConfirm={onConfirm}
        onCancel={onCancel}
      >
        <input type="checkbox" aria-label="Bypass Recycle Bin" />
      </ConfirmDialog>,
    );
    expect(screen.getByRole("button", { name: "Cancel" })).toHaveFocus();
  });

  it("focuses Cancel on open for primary tone even when children contain focusable controls", () => {
    render(
      <ConfirmDialog
        open={true}
        title="Clean Selected Caches?"
        confirmLabel="Move to Recycle Bin"
        confirmTone="primary"
        onConfirm={vi.fn()}
        onCancel={vi.fn()}
      >
        <input type="checkbox" aria-label="Bypass Recycle Bin" />
      </ConfirmDialog>,
    );

    expect(screen.getByRole("button", { name: "Cancel" })).toHaveFocus();
    expect(
      screen.getByRole("checkbox", { name: "Bypass Recycle Bin" }),
    ).not.toHaveFocus();
  });

  it("dismisses on backdrop click when idle, ignores backdrop click when busy, and renders inline error", () => {
    const onCancel = vi.fn();
    const onDismissError = vi.fn();

    const { rerender } = render(
      <ConfirmDialog
        open={true}
        title="Terminate node.exe?"
        confirmLabel="Terminate Process"
        confirmTone="danger"
        busy={false}
        error={{
          code: "permission_denied",
          category: "permission",
          message: "Access is denied.",
          detail: null,
          recoverable: false,
        }}
        onDismissError={onDismissError}
        onConfirm={vi.fn()}
        onCancel={onCancel}
      />,
    );

    expect(screen.getByRole("alert")).toHaveTextContent("Access is denied.");
    fireEvent.click(screen.getByRole("button", { name: "Dismiss error" }));
    expect(onDismissError).toHaveBeenCalledTimes(1);

    const dialog = document.querySelector("dialog.caliber-dialog")!;
    // Clicking inner content must NOT trigger backdrop dismiss.
    fireEvent.click(screen.getByRole("heading", { name: "Terminate node.exe?" }));
    expect(onCancel).not.toHaveBeenCalled();

    // Clicking the <dialog> backdrop itself dismisses when not busy.
    fireEvent.click(dialog);
    expect(onCancel).toHaveBeenCalledTimes(1);

    // Clicking backdrop while busy must be ignored.
    rerender(
      <ConfirmDialog
        open={true}
        title="Terminate node.exe?"
        confirmLabel="Terminate Process"
        confirmTone="danger"
        busy={true}
        onConfirm={vi.fn()}
        onCancel={onCancel}
      />,
    );
    fireEvent.click(dialog);
    expect(onCancel).toHaveBeenCalledTimes(1);
  });

  it("links aria-describedby to the description container when provided and omits it when absent", () => {
    const onConfirm = vi.fn();
    const onCancel = vi.fn();

    const { rerender, unmount } = render(
      <ConfirmDialog
        open={true}
        title="Clean Caches?"
        description="Moves selected cache directories to the Recycle Bin."
        confirmLabel="Move to Recycle Bin"
        onConfirm={onConfirm}
        onCancel={onCancel}
      />,
    );

    const dialog = document.querySelector("dialog.caliber-dialog");
    expect(dialog).not.toBeNull();
    const descriptionEl = screen.getByText(
      "Moves selected cache directories to the Recycle Bin.",
    );
    expect(descriptionEl.id).toBeTruthy();
    const describedById = dialog?.getAttribute("aria-describedby");
    expect(describedById).toBe(descriptionEl.id);
    expect(document.getElementById(describedById!)).toBe(descriptionEl);

    // Removing description drops aria-describedby so no dangling ARIA reference remains.
    rerender(
      <ConfirmDialog
        open={true}
        title="Clean Caches?"
        confirmLabel="Move to Recycle Bin"
        onConfirm={onConfirm}
        onCancel={onCancel}
      />,
    );
    expect(dialog).not.toHaveAttribute("aria-describedby");
    expect(
      screen.queryByText("Moves selected cache directories to the Recycle Bin."),
    ).not.toBeInTheDocument();

    unmount();

    // Fresh mount with open={true} and no description also omits aria-describedby.
    render(
      <ConfirmDialog
        open={true}
        title="Confirm Action?"
        confirmLabel="Proceed"
        onConfirm={onConfirm}
        onCancel={onCancel}
      />,
    );
    const freshDialog = document.querySelector("dialog.caliber-dialog");
    expect(freshDialog).not.toBeNull();
    expect(freshDialog).not.toHaveAttribute("aria-describedby");
  });

  it("disables only the confirm action when confirmDisabled is true independent of busy, keeping Cancel and Escape active", () => {
    const onConfirm = vi.fn();
    const onCancel = vi.fn();

    const { rerender } = render(
      <ConfirmDialog
        open={true}
        title="Clean Caches?"
        description="Select at least one target before continuing."
        confirmLabel="Move to Recycle Bin"
        busyLabel="Cleaning..."
        busy={false}
        confirmDisabled={true}
        onConfirm={onConfirm}
        onCancel={onCancel}
      />,
    );

    const confirmBtn = screen.getByRole("button", {
      name: "Move to Recycle Bin",
    });
    const cancelBtn = screen.getByRole("button", { name: "Cancel" });
    expect(confirmBtn).toBeDisabled();
    expect(cancelBtn).toBeEnabled();

    fireEvent.click(confirmBtn);
    expect(onConfirm).not.toHaveBeenCalled();

    fireEvent.click(cancelBtn);
    expect(onCancel).toHaveBeenCalledTimes(1);

    const dialog = document.querySelector("dialog.caliber-dialog");
    expect(dialog).not.toBeNull();
    const cancelEvent = new Event("cancel", { cancelable: true });
    fireEvent(dialog!, cancelEvent);
    expect(cancelEvent.defaultPrevented).toBe(true);
    expect(onCancel).toHaveBeenCalledTimes(2);

    // Clearing confirmDisabled re-enables confirm while busy remains false.
    rerender(
      <ConfirmDialog
        open={true}
        title="Clean Caches?"
        description="Select at least one target before continuing."
        confirmLabel="Move to Recycle Bin"
        busyLabel="Cleaning..."
        busy={false}
        confirmDisabled={false}
        onConfirm={onConfirm}
        onCancel={onCancel}
      />,
    );

    expect(confirmBtn).toBeEnabled();
    fireEvent.click(confirmBtn);
    expect(onConfirm).toHaveBeenCalledTimes(1);
  });

  it("keeps body mounted and inert while exiting when top-layer exit transitions are supported", () => {
    vi.useFakeTimers();
    const originalCss = globalThis.CSS;
    const originalGetComputedStyle = window.getComputedStyle;
    Object.defineProperty(globalThis, "CSS", {
      configurable: true,
      value: {
        supports: (prop: string, val: string) =>
          (prop === "overlay" && val === "auto") ||
          (prop === "transition-behavior" && val === "allow-discrete"),
      },
    });
    const styleSpy = vi
      .spyOn(window, "getComputedStyle")
      .mockImplementation((el: Element, pseudo?: string | null) => {
        if (
          el instanceof HTMLElement &&
          el.style.cssText.includes("allow-discrete")
        ) {
          return { display: "block" } as CSSStyleDeclaration;
        }
        return originalGetComputedStyle.call(window, el, pseudo);
      });

    try {
      const { rerender } = render(
        <ConfirmDialog
          open={true}
          title="Delete Permanently?"
          description="Cannot be undone."
          confirmLabel="Delete"
          onConfirm={vi.fn()}
          onCancel={vi.fn()}
        />,
      );

      rerender(
        <ConfirmDialog
          open={false}
          title="Delete Permanently?"
          description="Cannot be undone."
          confirmLabel="Delete"
          onConfirm={vi.fn()}
          onCancel={vi.fn()}
        />,
      );

      const dialog = document.querySelector("dialog.caliber-dialog")!;
      const bodyWrapper = dialog.firstElementChild as HTMLElement;
      expect(bodyWrapper).not.toBeNull();
      expect(bodyWrapper).toHaveAttribute("inert");
      expect(screen.getByText("Cannot be undone.")).toBeInTheDocument();

      // Reopening immediately cancels exit state and removes inert.
      rerender(
        <ConfirmDialog
          open={true}
          title="Delete Permanently?"
          description="Cannot be undone."
          confirmLabel="Delete"
          onConfirm={vi.fn()}
          onCancel={vi.fn()}
        />,
      );
      expect(dialog.firstElementChild).not.toHaveAttribute("inert");

      // Closing again clears cleanly after fallback timeout.
      rerender(
        <ConfirmDialog
          open={false}
          title="Delete Permanently?"
          description="Cannot be undone."
          confirmLabel="Delete"
          onConfirm={vi.fn()}
          onCancel={vi.fn()}
        />,
      );
      expect(dialog.firstElementChild).toHaveAttribute("inert");

      act(() => {
        vi.advanceTimersByTime(220);
      });
      expect(dialog.firstElementChild).toBeNull();
    } finally {
      resetTopLayerExitTransitionCache();
      styleSpy.mockRestore();
      Object.defineProperty(globalThis, "CSS", {
        configurable: true,
        value: originalCss,
      });
      vi.useRealTimers();
    }
  });

  it("memoizes top-layer display transition probe across calls while still honoring prefers-reduced-motion", () => {
    resetTopLayerExitTransitionCache();
    const originalCss = globalThis.CSS;
    const originalMatchMedia = window.matchMedia;
    let reducedMotion = false;
    window.matchMedia = vi.fn().mockImplementation((query: string) => ({
      matches: query === "(prefers-reduced-motion: reduce)" && reducedMotion,
      media: query,
      onchange: null,
      addListener: vi.fn(),
      removeListener: vi.fn(),
      addEventListener: vi.fn(),
      removeEventListener: vi.fn(),
      dispatchEvent: vi.fn(),
    }));
    Object.defineProperty(globalThis, "CSS", {
      configurable: true,
      value: {
        supports: (prop: string, val: string) =>
          (prop === "overlay" && val === "auto") ||
          (prop === "transition-behavior" && val === "allow-discrete"),
      },
    });
    const appendSpy = vi.spyOn(document.body, "appendChild");
    const styleSpy = vi
      .spyOn(window, "getComputedStyle")
      .mockReturnValue({ display: "block" } as CSSStyleDeclaration);

    try {
      expect(supportsTopLayerExitTransition()).toBe(true);
      expect(appendSpy).toHaveBeenCalledTimes(1);
      expect(styleSpy).toHaveBeenCalledTimes(2);

      // Subsequent calls reuse the cached capability without mutating DOM or forcing layout.
      expect(supportsTopLayerExitTransition()).toBe(true);
      expect(supportsTopLayerExitTransition()).toBe(true);
      expect(appendSpy).toHaveBeenCalledTimes(1);
      expect(styleSpy).toHaveBeenCalledTimes(2);

      // Live reduced-motion preference is still respected.
      reducedMotion = true;
      expect(supportsTopLayerExitTransition()).toBe(false);
    } finally {
      resetTopLayerExitTransitionCache();
      appendSpy.mockRestore();
      styleSpy.mockRestore();
      window.matchMedia = originalMatchMedia;
      Object.defineProperty(globalThis, "CSS", {
        configurable: true,
        value: originalCss,
      });
    }
  });

  it("moves focus back into the dialog when work ends and its button lost focus", () => {
    const dialog = (busy: boolean) => (
      <ConfirmDialog
        open={true}
        title="Close Code.exe?"
        cancelLabel={null}
        secondaryAction={{ label: "Terminate", onClick: vi.fn() }}
        confirmLabel="Close App"
        busy={busy}
        onConfirm={vi.fn()}
        onCancel={vi.fn()}
      />
    );
    const { rerender } = render(dialog(false));
    rerender(dialog(true));
    // Browsers drop focus from a button that becomes disabled; jsdom does not.
    (document.activeElement as HTMLElement | null)?.blur();
    rerender(dialog(false));

    expect(screen.getByRole("button", { name: "Close App" })).toHaveFocus();
    expect(
      screen.queryByRole("button", { name: "Cancel" }),
    ).not.toBeInTheDocument();
  });
});
