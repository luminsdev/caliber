import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import type { ModuleStatus } from "@/shared/ipc";
import { ErrorBanner } from "./ErrorBanner";
import { ModuleHeader } from "./ModuleHeader";
import { SegmentedControl, type SegmentedOption } from "./SegmentedControl";

describe("ModuleHeader", () => {
  it("renders focusable h1, description, actions, and error badge precedence over !enabled", () => {
    const failedStop: ModuleStatus = {
      id: "power",
      name: "Power",
      enabled: false,
      health: {
        state: "error",
        code: "module_stop_failed",
        message: "Stop failed",
      },
    };

    render(
      <ModuleHeader
        title="Power & Keep Awake"
        description="Manage sleep locks."
        status={failedStop}
        statusExtra={<span data-testid="posture-extra">Active Load</span>}
        actions={<button type="button">Refresh</button>}
      />,
    );

    const heading = screen.getByRole("heading", {
      level: 1,
      name: "Power & Keep Awake",
    });
    expect(heading).toHaveAttribute("tabindex", "-1");
    expect(screen.getByTestId("posture-extra")).toHaveTextContent(
      "Active Load",
    );
    expect(screen.getByText("Manage sleep locks.")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Refresh" })).toBeInTheDocument();
    expect(screen.getByText("Error")).toBeInTheDocument();
  });
});

describe("ErrorBanner", () => {
  it("renders nothing when error is null and renders dismissible alert when set", () => {
    const onDismiss = vi.fn();
    const { container, rerender } = render(
      <ErrorBanner error={null} onDismiss={onDismiss} />,
    );
    expect(container.firstChild).toBeNull();

    rerender(
      <ErrorBanner
        error={{
          code: "permission_denied",
          category: "permission",
          message: "Access denied",
          detail: null,
          recoverable: true,
        }}
        onDismiss={onDismiss}
        dismissLabel="Dismiss power error"
      />,
    );

    expect(screen.getByRole("alert")).toHaveTextContent("Access denied");
    const badge = screen.getByText("Permission denied");
    expect(badge).toHaveAttribute("title", "permission_denied");
    fireEvent.click(
      screen.getByRole("button", { name: "Dismiss power error" }),
    );
    expect(onDismiss).toHaveBeenCalledTimes(1);
  });
});

describe("SegmentedControl nullable value", () => {
  const options: readonly SegmentedOption<"a" | "b">[] = [
    { value: "a", label: "Alpha" },
    { value: "b", label: "Beta" },
  ];

  it("omits the sliding thumb and marks all buttons unpressed when value is null", () => {
    const onChange = vi.fn();
    const { container, rerender } = render(
      <SegmentedControl
        options={options}
        value={null}
        ariaLabel="Mode"
        onChange={onChange}
      />,
    );

    expect(container.querySelector('[aria-hidden="true"]')).toBeNull();
    expect(screen.getByRole("button", { name: "Alpha" })).toHaveAttribute(
      "aria-pressed",
      "false",
    );
    expect(screen.getByRole("button", { name: "Beta" })).toHaveAttribute(
      "aria-pressed",
      "false",
    );

    rerender(
      <SegmentedControl
        options={options}
        value="b"
        ariaLabel="Mode"
        onChange={onChange}
      />,
    );
    expect(container.querySelector('[aria-hidden="true"]')).not.toBeNull();
    expect(screen.getByRole("button", { name: "Beta" })).toHaveAttribute(
      "aria-pressed",
      "true",
    );
  });

  it("supports compact size variant with horizontal nowrap alignment", () => {
    render(
      <SegmentedControl
        options={[
          { value: "500", label: "0.5s" },
          { value: "1000", label: "1s" },
        ]}
        value="1000"
        size="compact"
        ariaLabel="Sample interval"
        onChange={vi.fn()}
      />,
    );

    const btn = screen.getByRole("button", { name: "0.5s" });
    expect(btn.className).toContain("whitespace-nowrap");
    expect(btn.className).toContain("py-1");
  });
});
