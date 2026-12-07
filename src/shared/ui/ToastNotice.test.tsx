import { fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ToastNotice } from "./ToastNotice";

describe("ToastNotice", () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it("renders notification message in Top-Layer popover region and auto-dismisses", () => {
    const onDismiss = vi.fn();
    render(
      <ToastNotice
        message='Disabled startup entry "Docker Desktop".'
        autoDismissMs={3000}
        onDismiss={onDismiss}
      />,
    );

    const region = screen.getByRole("region", { name: "Notifications" });
    expect(region).toHaveTextContent('Disabled startup entry "Docker Desktop".');

    vi.advanceTimersByTime(2999);
    expect(onDismiss).not.toHaveBeenCalled();

    vi.advanceTimersByTime(1);
    expect(onDismiss).toHaveBeenCalledTimes(1);
  });

  it("pauses auto-dismiss while hovered and dismisses immediately on close click", () => {
    const onDismiss = vi.fn();
    render(
      <ToastNotice
        message="Updated priority for node.exe (PID 3120)."
        autoDismissMs={3000}
        onDismiss={onDismiss}
      />,
    );

    const closeButton = screen.getByRole("button", {
      name: "Dismiss notification",
    });
    const toastContainer = closeButton.closest(".caliber-toast") as HTMLElement;
    expect(toastContainer).toHaveAttribute("data-open", "true");

    fireEvent.mouseEnter(toastContainer);
    vi.advanceTimersByTime(10_000);
    expect(onDismiss).not.toHaveBeenCalled();

    fireEvent.click(closeButton);
    expect(onDismiss).toHaveBeenCalledTimes(1);
  });
});
