import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { ModuleStateView } from "./ModuleStateView";

describe("ModuleStateView", () => {
  it("renders all five required UI states explicitly", () => {
    const { rerender } = render(
      <ModuleStateView state="loading" title="Monitor" loadingLabel="Fetching..." />,
    );
    expect(screen.getByText("Fetching...")).toBeInTheDocument();

    rerender(
      <ModuleStateView state="ready" title="Monitor">
        <p>Live Telemetry</p>
      </ModuleStateView>,
    );
    expect(screen.getByText("Live Telemetry")).toBeInTheDocument();

    rerender(
      <ModuleStateView
        state="empty"
        title="Monitor"
        emptyTitle="No metrics"
        emptyDescription="Start module"
      />,
    );
    expect(screen.getByText("No metrics")).toBeInTheDocument();

    rerender(
      <ModuleStateView
        state="degraded"
        title="Monitor"
        degradedReason="HWiNFO64 shared memory offline"
      />,
    );
    expect(
      screen.getByText("HWiNFO64 shared memory offline"),
    ).toBeInTheDocument();

    const onRetry = vi.fn();
    rerender(
      <ModuleStateView
        state="error"
        title="Monitor"
        error={{
          code: "permission_denied",
          category: "permission",
          message: "Access denied",
          detail: "PID 4 protected",
          recoverable: true,
        }}
        actionLabel="Retry"
        onAction={onRetry}
      />,
    );
    expect(screen.getByRole("alert")).toHaveTextContent("Access denied");
    expect(screen.getByText("PID 4 protected")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Retry" }));
    expect(onRetry).toHaveBeenCalledTimes(1);
  });
});
