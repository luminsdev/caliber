import { act, fireEvent, render, screen } from "@testing-library/react";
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

  it("renders action button, extends default auto-dismiss to 6000ms, pauses while busy, and announces Actions available", () => {
    const onDismiss = vi.fn();
    const onAction = vi.fn();
    const { rerender } = render(
      <ToastNotice
        message="Switched power plan to High Performance."
        noticeKey={1}
        actionLabel="Undo"
        onAction={onAction}
        onDismiss={onDismiss}
      />,
    );

    const undoButton = screen.getByRole("button", { name: "Undo" });
    expect(undoButton).toBeEnabled();
    expect(
      screen.getByText(
        "Switched power plan to High Performance. Actions available.",
      ),
    ).toBeInTheDocument();

    vi.advanceTimersByTime(5999);
    expect(onDismiss).not.toHaveBeenCalled();

    fireEvent.click(undoButton);
    expect(onAction).toHaveBeenCalledTimes(1);

    // Pausing auto-dismiss while actionBusy is true prevents mid-flight dismissal.
    rerender(
      <ToastNotice
        message="Switched power plan to High Performance."
        noticeKey={1}
        actionLabel="Undo"
        actionBusy={true}
        onAction={onAction}
        onDismiss={onDismiss}
      />,
    );
    expect(screen.getByRole("button", { name: "Undoing..." })).toBeDisabled();
    vi.advanceTimersByTime(20_000);
    expect(onDismiss).not.toHaveBeenCalled();
  });

  it("renders warn tone and detail items with extended 8000ms auto-dismiss", () => {
    const onDismiss = vi.fn();
    render(
      <ToastNotice
        message="Started Focus mode (1 warning)"
        tone="warn"
        details={["Power plan skipped: Modern Standby device."]}
        onDismiss={onDismiss}
      />,
    );

    expect(
      screen.getByText("Power plan skipped: Modern Standby device."),
    ).toBeInTheDocument();
    vi.advanceTimersByTime(7999);
    expect(onDismiss).not.toHaveBeenCalled();
    vi.advanceTimersByTime(1);
    expect(onDismiss).toHaveBeenCalledTimes(1);
  });

  it("keeps toast body mounted and inert during top-layer exit transition and clears live region immediately", () => {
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
        <ToastNotice
          message="Power plan updated."
          noticeKey={1}
          onDismiss={vi.fn()}
        />,
      );

      rerender(
        <ToastNotice message={null} noticeKey={1} onDismiss={vi.fn()} />,
      );

      const toast = document.querySelector(".caliber-toast") as HTMLElement;
      expect(toast).toHaveAttribute("data-open", "false");
      const body = toast.firstElementChild as HTMLElement;
      expect(body).not.toBeNull();
      expect(body).toHaveAttribute("inert");
      expect(toast).toHaveTextContent("Power plan updated.");

      const liveRegion = document.querySelector('[aria-live="polite"]')!;
      expect(liveRegion).toHaveTextContent("");

      act(() => {
        vi.advanceTimersByTime(220);
      });
      expect(toast.firstElementChild).toBeNull();
    } finally {
      styleSpy.mockRestore();
      Object.defineProperty(globalThis, "CSS", {
        configurable: true,
        value: originalCss,
      });
    }
  });
});
