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

  it("does not lock out auto-dismiss on subsequent toasts after hover and manual close", () => {
    const onDismiss = vi.fn();
    const { rerender } = render(
      <ToastNotice
        message="First notice"
        noticeKey={1}
        autoDismissMs={3000}
        onDismiss={onDismiss}
      />,
    );

    const closeButton = screen.getByRole("button", {
      name: "Dismiss notification",
    });
    const toastContainer = closeButton.closest(".caliber-toast") as HTMLElement;

    fireEvent.mouseEnter(toastContainer);
    fireEvent.click(closeButton);
    expect(onDismiss).toHaveBeenCalledTimes(1);

    rerender(
      <ToastNotice
        message={null}
        noticeKey={1}
        autoDismissMs={3000}
        onDismiss={onDismiss}
      />,
    );
    rerender(
      <ToastNotice
        message="Second notice"
        noticeKey={2}
        autoDismissMs={3000}
        onDismiss={onDismiss}
      />,
    );

    vi.advanceTimersByTime(2999);
    expect(onDismiss).toHaveBeenCalledTimes(1);

    vi.advanceTimersByTime(1);
    expect(onDismiss).toHaveBeenCalledTimes(2);
  });

  it("does not dismiss on mouseLeave while Dismiss button retains focus, and honors autoDismissMs on blur", () => {
    const onDismiss = vi.fn();
    render(
      <ToastNotice
        message="Focused toast"
        autoDismissMs={500}
        onDismiss={onDismiss}
      />,
    );

    const closeButton = screen.getByRole("button", {
      name: "Dismiss notification",
    });
    const toastContainer = closeButton.closest(".caliber-toast") as HTMLElement;

    fireEvent.mouseEnter(toastContainer);
    fireEvent.focus(closeButton);
    fireEvent.mouseLeave(toastContainer);

    vi.advanceTimersByTime(10_000);
    expect(onDismiss).not.toHaveBeenCalled();

    fireEvent.blur(closeButton, { relatedTarget: null });
    vi.advanceTimersByTime(499);
    expect(onDismiss).not.toHaveBeenCalled();

    vi.advanceTimersByTime(1);
    expect(onDismiss).toHaveBeenCalledTimes(1);
  });

  it("restarts auto-dismiss timer when repeated identical message has an incremented noticeKey", () => {
    const onDismiss = vi.fn();
    const { rerender } = render(
      <ToastNotice
        message="Settings saved."
        noticeKey={1}
        autoDismissMs={3000}
        onDismiss={onDismiss}
      />,
    );

    vi.advanceTimersByTime(2000);
    expect(onDismiss).not.toHaveBeenCalled();

    rerender(
      <ToastNotice
        message="Settings saved."
        noticeKey={2}
        autoDismissMs={3000}
        onDismiss={onDismiss}
      />,
    );

    vi.advanceTimersByTime(2000);
    expect(onDismiss).not.toHaveBeenCalled();

    vi.advanceTimersByTime(1000);
    expect(onDismiss).toHaveBeenCalledTimes(1);
  });
});
