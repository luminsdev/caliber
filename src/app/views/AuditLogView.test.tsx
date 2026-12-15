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
    undoAction: {
      kind: "switch_power_plan",
      planGuid: "381b4222-f694-41f0-9685-ff5bb260df2e",
      planName: "Balanced",
    },
    undoesEntryId: null,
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
    undoAction: null,
    undoesEntryId: null,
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
    undoAction: null,
    undoesEntryId: null,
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

  it("renders executable Undo button, busy state, Reverted badge, and undo error banner", () => {
    const onUndoEntry = vi.fn();
    const onDismissUndoError = vi.fn();
    const { rerender } = render(
      <AuditLogView
        entries={sampleEntries}
        loading={false}
        error={null}
        onRefresh={vi.fn()}
        onUndoEntry={onUndoEntry}
      />,
    );

    const undoButton = screen.getByRole("button", {
      name: "Undo: Switch back to Balanced",
    });
    expect(undoButton).toBeEnabled();
    fireEvent.click(undoButton);
    expect(onUndoEntry).toHaveBeenCalledWith(sampleEntries[0]);

    // While undoing, the active row renders Undoing... and disables the button.
    rerender(
      <AuditLogView
        entries={sampleEntries}
        loading={false}
        error={null}
        undoingEntryId="audit-1"
        onRefresh={vi.fn()}
        onUndoEntry={onUndoEntry}
      />,
    );
    expect(screen.getByText("Undoing...")).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "Undo: Switch back to Balanced" }),
    ).toBeDisabled();

    // A failed undo entry must NOT mark the original row as Reverted; undoError shows in ErrorBanner.
    const failedUndoEntry: AuditEntry = {
      id: "audit-undo-fail",
      timestamp: "2026-12-12T08:03:00Z",
      module: "power",
      action: "power_plan.switch.undo",
      target: "Switch back to Balanced",
      dryRun: false,
      outcome: "failed",
      undoHint: null,
      undoAction: null,
      undoesEntryId: "audit-1",
      errorCode: "module_disabled",
    };
    const undoError: AppError = {
      code: "module_disabled",
      category: "user",
      message: "Power module is disabled. Enable it in Settings first.",
      detail: null,
      recoverable: true,
    };
    rerender(
      <AuditLogView
        entries={[failedUndoEntry, ...sampleEntries]}
        loading={false}
        error={null}
        undoError={undoError}
        onRefresh={vi.fn()}
        onUndoEntry={onUndoEntry}
        onDismissUndoError={onDismissUndoError}
      />,
    );
    expect(screen.getByRole("alert")).toHaveTextContent(
      "Power module is disabled. Enable it in Settings first.",
    );
    expect(
      screen.getByRole("button", { name: "Undo: Switch back to Balanced" }),
    ).toBeEnabled();
    fireEvent.click(
      screen.getByRole("button", { name: "Dismiss undo error" }),
    );
    expect(onDismissUndoError).toHaveBeenCalledTimes(1);

    // Once a successful undo entry links via undoesEntryId, the original row flips to Reverted.
    const successUndoEntry: AuditEntry = {
      ...failedUndoEntry,
      id: "audit-undo-ok",
      outcome: "success",
      errorCode: null,
    };
    rerender(
      <AuditLogView
        entries={[successUndoEntry, ...sampleEntries]}
        loading={false}
        error={null}
        onRefresh={vi.fn()}
        onUndoEntry={onUndoEntry}
      />,
    );
    expect(
      screen.queryByRole("button", { name: "Undo: Switch back to Balanced" }),
    ).not.toBeInTheDocument();
    expect(screen.getByText("Reverted")).toBeInTheDocument();
    expect(screen.getByText("Undo record")).toBeInTheDocument();
  });
});
