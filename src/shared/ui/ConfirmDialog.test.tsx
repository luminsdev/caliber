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

    fireEvent.click(screen.getByRole("button", { name: "Terminate Process" }));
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
});
