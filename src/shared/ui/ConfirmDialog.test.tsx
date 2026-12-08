import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { ConfirmDialog } from "./ConfirmDialog";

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
    expect(confirmBtn).toHaveClass(
      "bg-[var(--signal-danger-solid)]",
      "hover:bg-[var(--signal-danger-solid-hover)]",
      "text-[var(--accent-on-solid)]",
    );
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
});
