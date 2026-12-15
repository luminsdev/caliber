import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { AppError, AuditEntry } from "@/shared/ipc";
import { AuditLogView } from "./AuditLogView";

afterEach(() => {
  cleanup();
});

const sampleEntries: AuditEntry[] = [
  {
    id: "audit-1",
    timestamp: "2026-12-12T08:00:00Z",
    module: "power",
    action: "power_plan.switch",
    target: "High Performance",
    dryRun: false,
    outcome: "success",
    undoHint: "Switch back to Balanced",
    errorCode: null,
  },
  {
    id: "audit-2",
    timestamp: "2026-12-12T08:01:00Z",
    module: "power",
    action: "smart_idle.dry_run",
    target: "Display Off",
    dryRun: true,
    outcome: "dry_run",
    undoHint: null,
    errorCode: null,
  },
  {
    id: "audit-3",
    timestamp: "2026-12-12T08:02:00Z",
    module: "processes",
    action: "process.untame",
    target: "node.exe (PID 3120)",
    dryRun: false,
    outcome: "failed",
    undoHint: null,
    errorCode: "permission_denied",
  },
];

const sampleError: AppError = {
  code: "audit_io",
  category: "internal",
  message: "Could not read local audit log file",
  detail: null,
  recoverable: true,
};

describe("AuditLogView", () => {
  it("renders loading, empty, and error states with Retry recovery", () => {
    const onRefresh = vi.fn();
    const { rerender } = render(
      <AuditLogView
        entries={[]}
        loading={true}
        error={null}
        onRefresh={onRefresh}
      />,
    );

    expect(screen.getByText("Reading local audit log...")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Refresh" })).toBeDisabled();

    rerender(
      <AuditLogView
        entries={[]}
        loading={false}
        error={null}
        onRefresh={onRefresh}
      />,
    );
    expect(screen.getByText("No recorded actions yet")).toBeInTheDocument();

    rerender(
      <AuditLogView
        entries={[]}
        loading={false}
        error={sampleError}
        onRefresh={onRefresh}
      />,
    );
    const alert = screen.getByRole("alert");
    expect(alert).toHaveTextContent("Could not read local audit log file");

    fireEvent.click(screen.getByRole("button", { name: "Retry" }));
    expect(onRefresh).toHaveBeenCalledTimes(1);
  });

  it("renders human-readable outcome pills and filters by outcome and search query", () => {
    render(
      <AuditLogView
        entries={sampleEntries}
        loading={false}
        error={null}
        onRefresh={vi.fn()}
      />,
    );

    const table = screen.getByRole("table");
    expect(within(table).getByText("Applied")).toBeInTheDocument();
    expect(within(table).getByText("Dry Run")).toBeInTheDocument();
    expect(within(table).getByText("Failed")).toBeInTheDocument();
    expect(within(table).queryByText("dry_run")).not.toBeInTheDocument();
    expect(within(table).queryByText("success")).not.toBeInTheDocument();

    const filterGroup = screen.getByRole("group", {
      name: "Filter by outcome",
    });
    fireEvent.click(within(filterGroup).getByRole("button", { name: /Dry Run/i }));
    expect(within(table).getByText("smart_idle.dry_run")).toBeInTheDocument();
    expect(
      within(table).queryByText("power_plan.switch"),
    ).not.toBeInTheDocument();

    fireEvent.click(within(filterGroup).getByRole("button", { name: /All/i }));
    fireEvent.change(screen.getByLabelText("Filter audit entries"), {
      target: { value: "no-match-anywhere" },
    });
    expect(screen.getByText("No matching audit entries")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Clear filters" }));
    expect(screen.getByText("power_plan.switch")).toBeInTheDocument();
    expect(screen.getByText("process.untame")).toBeInTheDocument();
  });
});
