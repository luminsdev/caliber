import { act, fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import type { ModuleStatus } from "@/shared/ipc";
import { ErrorBanner } from "./ErrorBanner";
import { ModuleHeader } from "./ModuleHeader";
import { SegmentedControl, type SegmentedOption } from "./SegmentedControl";
import { StatusDot } from "./StatusDot";
import { Switch } from "./Switch";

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

  it("supports roving tabIndex and Arrow/Home/End focus movement without triggering onChange", () => {
    const onChange = vi.fn();
    render(
      <SegmentedControl
        options={[
          { value: "a", label: "Alpha" },
          { value: "b", label: "Beta" },
          { value: "c", label: "Gamma" },
        ]}
        value="b"
        ariaLabel="Mode"
        onChange={onChange}
      />,
    );

    const alpha = screen.getByRole("button", { name: "Alpha" });
    const beta = screen.getByRole("button", { name: "Beta" });
    const gamma = screen.getByRole("button", { name: "Gamma" });

    expect(alpha).toHaveAttribute("tabindex", "-1");
    expect(beta).toHaveAttribute("tabindex", "0");
    expect(gamma).toHaveAttribute("tabindex", "-1");
    expect(beta.className).toContain("forced-colors:bg-[Highlight]");
    expect(beta.className).toContain("forced-colors:text-[HighlightText]");

    act(() => {
      beta.focus();
    });
    fireEvent.keyDown(beta, { key: "ArrowRight" });
    expect(gamma).toHaveFocus();
    expect(gamma).toHaveAttribute("tabindex", "0");
    expect(beta).toHaveAttribute("tabindex", "-1");

    fireEvent.keyDown(gamma, { key: "Home" });
    expect(alpha).toHaveFocus();

    fireEvent.keyDown(alpha, { key: "ArrowLeft" });
    expect(gamma).toHaveFocus();

    fireEvent.keyDown(gamma, { key: "End" });
    expect(gamma).toHaveFocus();
    expect(onChange).not.toHaveBeenCalled();
  });
});

describe("Forced Colors primitives", () => {
  it("applies forced-colors system borders/colors on Switch track and thumb", () => {
    const { rerender } = render(
      <Switch checked={false} ariaLabel="Test toggle" onChange={vi.fn()} />,
    );
    const sw = screen.getByRole("switch", { name: "Test toggle" });
    expect(sw.className).toContain("forced-colors:border-[ButtonBorder]");
    expect(sw.firstElementChild?.className).toContain(
      "forced-colors:bg-[ButtonText]",
    );

    rerender(
      <Switch checked={true} ariaLabel="Test toggle" onChange={vi.fn()} />,
    );
    expect(sw.className).toContain("forced-colors:bg-[Highlight]");
    expect(sw.firstElementChild?.className).toContain(
      "forced-colors:bg-[HighlightText]",
    );

    rerender(
      <Switch
        checked={true}
        disabled={true}
        ariaLabel="Test toggle"
        onChange={vi.fn()}
      />,
    );
    expect(sw.className).toContain("forced-colors:disabled:bg-[ButtonFace]");
    expect(sw.firstElementChild?.className).toContain(
      "forced-colors:bg-[GrayText]",
    );
  });

  it("applies forced-colors borders on StatusDot tones", () => {
    const { container, rerender } = render(<StatusDot tone="disabled" />);
    expect(container.firstElementChild?.className).toContain(
      "forced-colors:border-[GrayText]",
    );

    rerender(<StatusDot tone="running" />);
    expect(container.firstElementChild?.className).toContain(
      "forced-colors:border-[Highlight]",
    );

    rerender(<StatusDot tone="error" />);
    expect(container.firstElementChild?.className).toContain(
      "forced-colors:border-[CanvasText]",
    );
  });
});
