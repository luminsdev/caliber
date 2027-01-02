import {
  act,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type {
  AuditLogUpdatedEvent,
  ModuleStatus,
  ProcessesSnapshot,
  WindowVisibilityEvent,
} from "@/shared/ipc";

const mockCommands = vi.hoisted(() => ({
  getProcessesSnapshot: vi.fn(),
  getProcessIcons: vi.fn(),
  terminateProcess: vi.fn(),
  closeProcess: vi.fn(),
  isProcessRunning: vi.fn(),
  setProcessPriority: vi.fn(),
  setProcessTamed: vi.fn(),
  tameProcessesByName: vi.fn(),
  inspectFileLocks: vi.fn(),
  pickLockTargetPath: vi.fn(),
  revealProcessFolder: vi.fn(),
  undoAuditEntry: vi.fn(),
}));

const { mockEvents, emitWindowVisibility, emitAuditLogUpdated } = vi.hoisted(
  () => {
    let visibilityCb:
      | ((event: { payload: WindowVisibilityEvent }) => void)
      | null = null;
    let auditCb: ((event: { payload: AuditLogUpdatedEvent }) => void) | null =
      null;
    return {
      mockEvents: {
        windowVisibilityEvent: {
          listen: vi.fn(
            async (
              cb: (event: { payload: WindowVisibilityEvent }) => void,
            ) => {
              visibilityCb = cb;
              return () => {
                visibilityCb = null;
              };
            },
          ),
        },
        auditLogUpdatedEvent: {
          listen: vi.fn(
            async (cb: (event: { payload: AuditLogUpdatedEvent }) => void) => {
              auditCb = cb;
              return () => {
                auditCb = null;
              };
            },
          ),
        },
      },
      emitWindowVisibility: (visible: boolean) => {
        visibilityCb?.({ payload: { visible } });
      },
      emitAuditLogUpdated: (payload: AuditLogUpdatedEvent) => {
        auditCb?.({ payload });
      },
    };
  },
);

vi.mock("@/shared/ipc", () => ({
  commands: mockCommands,
  events: mockEvents,
}));

import { ProcessesView } from "./ProcessesView";

const runningStatus: ModuleStatus = {
  id: "processes",
  name: "Processes",
  enabled: true,
  health: { state: "running" },
};

const disabledStatus: ModuleStatus = {
  id: "processes",
  name: "Processes",
  enabled: false,
  health: { state: "disabled" },
};

const sampleSnapshot: ProcessesSnapshot = {
  processes: [
    {
      pid: 4,
      parentPid: null,
      name: "System",
      exePath: null,
      commandLine: null,
      creationTime: null,
      cpuTenths: 5,
      memoryKb: 4096,
      ioBytesPerSec: 0,
      priority: null,
      protected: true,
      protectedReason: "Core Windows kernel process",
      accessLimited: true,
      hasWindow: false,
      tamed: false,
      listeningPorts: [445],
    },
    {
      pid: 1000,
      parentPid: null,
      name: "Code.exe",
      exePath: "C:\\Program Files\\Microsoft VS Code\\Code.exe",
      commandLine: "\"C:\\Program Files\\Microsoft VS Code\\Code.exe\" --new-window",
      creationTime: "133800000000000001",
      cpuTenths: 12,
      memoryKb: 204800,
      ioBytesPerSec: 0,
      priority: "normal",
      protected: false,
      protectedReason: null,
      accessLimited: false,
      hasWindow: false,
      tamed: false,
      listeningPorts: [],
    },
    {
      pid: 3120,
      parentPid: 1000,
      name: "node.exe",
      exePath: "C:\\Program Files\\nodejs\\node.exe",
      commandLine: "node dev-server.js",
      creationTime: "133800000000000002",
      cpuTenths: 145,
      memoryKb: 102400,
      ioBytesPerSec: 0,
      priority: "normal",
      protected: false,
      protectedReason: null,
      accessLimited: false,
      hasWindow: false,
      tamed: false,
      listeningPorts: [3000],
    },
  ],
  ports: [
    {
      protocol: "tcp",
      localAddr: "127.0.0.1",
      localPort: 3000,
      state: "LISTEN",
      pid: 3120,
      processName: "node.exe",
      exePath: "C:\\Program Files\\nodejs\\node.exe",
      creationTime: "133800000000000002",
      protected: false,
      protectedReason: null,
      accessLimited: false,
    },
    {
      protocol: "tcp",
      localAddr: "0.0.0.0",
      localPort: 445,
      state: "LISTEN",
      pid: 4,
      processName: "System",
      exePath: null,
      creationTime: null,
      protected: true,
      protectedReason: "Core Windows kernel process",
      accessLimited: true,
    },
  ],
  accessLimitedCount: 1,
  ioReady: true,
  capturedAt: "2026-12-07T14:00:00Z",
};

describe("ProcessesView", () => {
  beforeEach(() => {
    vi.resetAllMocks();
    mockCommands.getProcessesSnapshot.mockResolvedValue({
      status: "ok",
      data: sampleSnapshot,
    });
    mockCommands.getProcessIcons.mockResolvedValue({
      status: "ok",
      data: {},
    });
    mockCommands.terminateProcess.mockResolvedValue({
      status: "ok",
      data: { pid: 3120, processName: "node.exe" },
    });
    mockCommands.setProcessPriority.mockResolvedValue({
      status: "ok",
      data: null,
    });
    mockCommands.revealProcessFolder.mockResolvedValue({
      status: "ok",
      data: "C:\\Program Files\\nodejs\\node.exe",
    });
    mockCommands.setProcessTamed.mockResolvedValue({
      status: "ok",
      data: {
        targetName: "node.exe",
        tamed: true,
        appliedCount: 1,
        skippedProtectedCount: 0,
        skippedAccessDeniedCount: 0,
        skippedAlreadyInStateCount: 0,
        failedCount: 0,
      },
    });
    mockCommands.tameProcessesByName.mockResolvedValue({
      status: "ok",
      data: {
        targetName: "node.exe",
        tamed: true,
        appliedCount: 1,
        skippedProtectedCount: 0,
        skippedAccessDeniedCount: 0,
        skippedAlreadyInStateCount: 0,
        failedCount: 0,
      },
    });
    mockCommands.inspectFileLocks.mockResolvedValue({
      status: "ok",
      data: {
        queriedPaths: [],
        registeredFileCount: 0,
        discoveredFileCount: 0,
        truncated: false,
        reparseSkippedCount: 0,
        missingPaths: [],
        hasDirectoryInput: false,
        holders: [],
        capturedAt: "2026-12-07T14:00:00Z",
      },
    });
    mockCommands.pickLockTargetPath.mockResolvedValue({
      status: "ok",
      data: null,
    });
  });

  it("renders disabled zero-cost state and never queries IPC", () => {
    const onEnable = vi.fn();
    render(<ProcessesView status={disabledStatus} onEnable={onEnable} />);

    expect(
      screen.getByText("Processes module is disabled"),
    ).toBeInTheDocument();
    expect(mockCommands.getProcessesSnapshot).not.toHaveBeenCalled();

    fireEvent.click(screen.getByRole("button", { name: "Enable Processes" }));
    expect(onEnable).toHaveBeenCalledTimes(1);
  });

  it("filters ports via deep-link query, blocks protected processes, and confirms termination via dialog", async () => {
    const onConsume = vi.fn();
    render(
      <ProcessesView
        status={runningStatus}
        onEnable={vi.fn()}
        initialQuery="port:3000"
        onConsumeInitialQuery={onConsume}
      />,
    );

    await waitFor(() => {
      expect(screen.getByText(":3000")).toBeInTheDocument();
    });
    expect(onConsume).toHaveBeenCalled();
    expect(screen.queryByText(":445")).not.toBeInTheDocument();

    // Clearing filter reveals protected PID 4 whose Kill button is disabled.
    fireEvent.change(screen.getByLabelText("Filter processes and ports"), {
      target: { value: "" },
    });
    const killSystemBtn = screen.getByRole("button", {
      name: "Terminate System PID 4",
    });
    expect(killSystemBtn).toBeDisabled();

    // Clicking Kill on node.exe opens confirmation dialog before invoking IPC.
    fireEvent.click(
      screen.getByRole("button", { name: "Terminate node.exe PID 3120" }),
    );
    expect(mockCommands.terminateProcess).not.toHaveBeenCalled();
    expect(
      screen.getByRole("heading", { name: "Terminate node.exe?" }),
    ).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Terminate Process" }));
    await waitFor(() => {
      expect(mockCommands.terminateProcess).toHaveBeenCalledWith(
        3120,
        "node.exe",
        "133800000000000002",
      );
    });
  });

  it("defaults to collapsible Process Tree, expands children, rolls up subtree stats, and updates CPU priority", async () => {
    render(<ProcessesView status={runningStatus} onEnable={vi.fn()} />);

    await waitFor(() => {
      expect(screen.getByText(":3000")).toBeInTheDocument();
    });

    fireEvent.click(screen.getByRole("button", { name: "Processes" }));

    // Tree mode is default and parent groups start collapsed with rolled-up CPU (1.2% + 14.5% = 15.7%) & RAM (300 MB).
    expect(screen.getByText("Code.exe")).toBeInTheDocument();
    expect(screen.getByText("15.7%")).toBeInTheDocument();
    expect(screen.getByText("300 MB")).toBeInTheDocument();
    expect(
      screen.queryByLabelText("CPU priority for node.exe PID 3120"),
    ).not.toBeInTheDocument();

    // Expanding Code.exe reveals child node.exe and splits metrics per process.
    fireEvent.click(
      screen.getByRole("button", {
        name: "Expand Code.exe (1 child process)",
      }),
    );

    const select = screen.getByLabelText("CPU priority for node.exe PID 3120");
    expect(screen.getByText("14.5%")).toBeInTheDocument();
    fireEvent.change(select, { target: { value: "below_normal" } });

    await waitFor(() => {
      expect(mockCommands.setProcessPriority).toHaveBeenCalledWith(
        3120,
        "node.exe",
        "133800000000000002",
        "below_normal",
      );
    });

    // Collapsing again hides node.exe cleanly.
    fireEvent.click(screen.getByRole("button", { name: "Collapse Code.exe" }));
    expect(
      screen.queryByLabelText("CPU priority for node.exe PID 3120"),
    ).not.toBeInTheDocument();

    // Searching auto-expands matching child branches even while collapsed.
    fireEvent.change(screen.getByLabelText("Filter processes and ports"), {
      target: { value: "dev-server" },
    });
    expect(
      screen.getByLabelText("CPU priority for node.exe PID 3120"),
    ).toBeInTheDocument();
  });

  it("re-applies repeated identical deep-link port queries after reset", async () => {
    const onConsume = vi.fn();
    const { rerender } = render(
      <ProcessesView
        status={runningStatus}
        onEnable={vi.fn()}
        initialQuery="port:3000"
        onConsumeInitialQuery={onConsume}
      />,
    );

    await waitFor(() => {
      expect(screen.getByText(":3000")).toBeInTheDocument();
    });

    // Parent clears initialQuery and user clears filter
    rerender(
      <ProcessesView
        status={runningStatus}
        onEnable={vi.fn()}
        initialQuery={null}
        onConsumeInitialQuery={onConsume}
      />,
    );
    fireEvent.change(screen.getByLabelText("Filter processes and ports"), {
      target: { value: "" },
    });
    expect(screen.getByText(":445")).toBeInTheDocument();

    // User triggers `port 3000` from Command Palette a second time
    rerender(
      <ProcessesView
        status={runningStatus}
        onEnable={vi.fn()}
        initialQuery="port:3000"
        onConsumeInitialQuery={onConsume}
      />,
    );
    expect(screen.queryByText(":445")).not.toBeInTheDocument();
    expect(screen.getByText(":3000")).toBeInTheDocument();
  });

  it("surfaces structured IPC load error with retry action and enters loading state immediately", async () => {
    mockCommands.getProcessesSnapshot.mockResolvedValueOnce({
      status: "error",
      error: {
        code: "unavailable",
        category: "unavailable",
        message: "IP Helper table unavailable",
        detail: null,
        recoverable: true,
      },
    });

    let resolveRetry!: (value: {
      status: "ok";
      data: ProcessesSnapshot;
    }) => void;
    mockCommands.getProcessesSnapshot.mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          resolveRetry = resolve;
        }),
    );

    render(<ProcessesView status={runningStatus} onEnable={vi.fn()} />);

    await waitFor(() => {
      const alert = screen.getByRole("alert");
      expect(alert).toHaveTextContent("IP Helper table unavailable");
    });

    const retryButton = screen.getByRole("button", { name: "Retry" });
    fireEvent.click(retryButton);

    // Retry must clear the error and transition into loading immediately without firing duplicate IPC calls.
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
    expect(
      screen.getByText("Scanning active processes and TCP/UDP ports..."),
    ).toBeInTheDocument();
    expect(mockCommands.getProcessesSnapshot).toHaveBeenCalledTimes(2);

    resolveRetry({ status: "ok", data: sampleSnapshot });

    await waitFor(() => {
      expect(screen.getByText(":3000")).toBeInTheDocument();
    });
    expect(mockCommands.getProcessesSnapshot).toHaveBeenCalledTimes(2);
  });

  it("hover_does_not_pause_while_live_pill_ctrl_and_focus_pause_reset_cleanly", async () => {
    render(<ProcessesView status={runningStatus} onEnable={vi.fn()} />);

    await waitFor(() => {
      expect(screen.getByText(":3000")).toBeInTheDocument();
    });

    const filterInput = screen.getByLabelText("Filter processes and ports");
    const portsTable = screen.getByRole("table");

    // Casual mouse hover must NOT pause updates or swap the summary strip layout.
    fireEvent.mouseEnter(portsTable);
    expect(screen.queryByText("Paused on hover")).not.toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "Pause live updates" }),
    ).toBeInTheDocument();

    // Clicking the Live/Pause pill toggles manual pause and back to Live.
    fireEvent.click(screen.getByRole("button", { name: "Pause live updates" }));
    expect(
      screen.getByRole("button", { name: "Resume live updates" }),
    ).toBeInTheDocument();
    fireEvent.click(
      screen.getByRole("button", { name: "Resume live updates" }),
    );
    expect(
      screen.getByRole("button", { name: "Pause live updates" }),
    ).toBeInTheDocument();

    // Holding Ctrl freezes temporarily and releases on keyup.
    fireEvent.keyDown(window, { key: "Control" });
    expect(screen.getByText("Frozen (Ctrl)")).toBeInTheDocument();
    fireEvent.keyUp(window, { key: "Control" });
    expect(screen.queryByText("Frozen (Ctrl)")).not.toBeInTheDocument();

    // Focusing a row action holds updates while editing, and filtering to 0 rows clears it.
    const killBtn = screen.getByRole("button", {
      name: "Terminate node.exe PID 3120",
    });
    fireEvent.focus(killBtn);
    expect(screen.getByText("Held while editing")).toBeInTheDocument();

    fireEvent.change(filterInput, { target: { value: "no-matching-port-99999" } });
    expect(
      screen.getByText('No listening ports match "no-matching-port-99999"'),
    ).toBeInTheDocument();
    expect(screen.queryByText("Held while editing")).not.toBeInTheDocument();

    // Clear filter, focus row button again, then switch to Processes tab -> clears hold.
    fireEvent.change(filterInput, { target: { value: "" } });
    fireEvent.focus(
      screen.getByRole("button", { name: "Terminate node.exe PID 3120" }),
    );
    expect(screen.getByText("Held while editing")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Processes" }));
    expect(screen.queryByText("Held while editing")).not.toBeInTheDocument();

    // Focus Priority control in Process Explorer, then filter to 0 rows -> clears hold.
    fireEvent.focus(
      screen.getByLabelText("CPU priority for Code.exe PID 1000"),
    );
    expect(screen.getByText("Held while editing")).toBeInTheDocument();

    fireEvent.change(filterInput, { target: { value: "no-matching-process-xyz" } });
    expect(screen.getByText("No matching processes")).toBeInTheDocument();
    expect(screen.queryByText("Held while editing")).not.toBeInTheDocument();
  });

  it("tells listeners with the same name apart by command line and parent, and jumps to the process row", async () => {
    const node = sampleSnapshot.processes[2]!;
    const nodePort = sampleSnapshot.ports[0]!;
    mockCommands.getProcessesSnapshot.mockResolvedValue({
      status: "ok",
      data: {
        ...sampleSnapshot,
        processes: [
          ...sampleSnapshot.processes,
          {
            ...node,
            pid: 5380,
            parentPid: 7777,
            commandLine: `"${node.exePath}" storybook.js --proxy 3000`,
            listeningPorts: [6006],
          },
        ],
        ports: [
          ...sampleSnapshot.ports,
          { ...nodePort, localPort: 6006, pid: 5380 },
        ],
      },
    });
    render(<ProcessesView status={runningStatus} onEnable={vi.fn()} />);

    const rowFor = (text: string) => screen.getByText(text).closest("tr")!;
    await screen.findByText(":3000");
    expect(rowFor(":3000")).toHaveTextContent("dev-server.js");
    expect(rowFor(":3000")).toHaveTextContent("Started by Code.exe (PID 1000)");
    expect(rowFor(":6006")).toHaveTextContent("storybook.js --proxy 3000");
    expect(rowFor(":6006")).toHaveTextContent(
      "Started by a process that has exited",
    );
    expect(rowFor(":445")).toHaveTextContent(
      "Command and parent unavailable",
    );

    const filter = screen.getByLabelText("Filter processes and ports");
    // Words search the command line and parent; a number still means a port or PID.
    fireEvent.change(filter, { target: { value: "storybook" } });
    expect(screen.queryByText(":3000")).not.toBeInTheDocument();
    expect(screen.getByText(":6006")).toBeInTheDocument();
    fireEvent.change(filter, { target: { value: "code.exe" } });
    expect(screen.getByText(":3000")).toBeInTheDocument();
    expect(screen.queryByText(":6006")).not.toBeInTheDocument();
    fireEvent.change(filter, { target: { value: "3000" } });
    expect(screen.getByText(":3000")).toBeInTheDocument();
    expect(screen.queryByText(":6006")).not.toBeInTheDocument();

    const jump = screen.getByRole("button", {
      name: "Focus node.exe PID 3120 in Processes",
    });
    jump.focus();
    fireEvent.click(jump);

    await waitFor(() => {
      expect(
        document.querySelector('tr[data-spotlight="true"]'),
      ).toHaveTextContent("node dev-server.js");
    });
    expect(filter).toHaveValue("");
    expect(screen.getByRole("button", { name: "Processes" })).toHaveFocus();
  });

  describe("closing an app with a window", () => {
    const openCloseDialog = async () => {
      mockCommands.getProcessesSnapshot.mockResolvedValue({
        status: "ok",
        data: {
          ...sampleSnapshot,
          processes: sampleSnapshot.processes.map((proc) => ({
            ...proc,
            hasWindow: proc.name === "Code.exe",
          })),
        },
      });
      mockCommands.closeProcess.mockResolvedValue({ status: "ok", data: null });
      mockCommands.isProcessRunning.mockResolvedValue({
        status: "ok",
        data: true,
      });
      render(
        <ProcessesView
          status={runningStatus}
          onEnable={vi.fn()}
          activeTab="processes"
          onTabChange={vi.fn()}
        />,
      );
      await act(async () => {
        await vi.advanceTimersByTimeAsync(0);
      });
      fireEvent.click(
        screen.getByRole("button", { name: "Close Code.exe PID 1000" }),
      );
    };
    const press = async (name: string) => {
      await act(async () => {
        fireEvent.click(screen.getByRole("button", { name }));
        await vi.advanceTimersByTimeAsync(0);
      });
    };

    beforeEach(() => {
      vi.useFakeTimers();
    });
    afterEach(() => {
      vi.useRealTimers();
    });

    it("asks first, waits for the app, and reports when it has closed", async () => {
      await openCloseDialog();
      expect(
        screen.getByRole("heading", { name: "Close Code.exe?" }),
      ).toBeInTheDocument();
      expect(screen.getByText(/Child processes:/)).toHaveTextContent(
        "Child processes: 1. Terminate does not end them.",
      );

      await press("Close App");
      expect(mockCommands.closeProcess).toHaveBeenCalledWith(
        1000,
        "Code.exe",
        "133800000000000001",
      );
      expect(
        screen.getByRole("heading", { name: "Waiting for Code.exe to close" }),
      ).toBeInTheDocument();

      // The app shows its own save prompt for a long time: nothing else happens.
      await act(async () => {
        await vi.advanceTimersByTimeAsync(60_000);
      });
      expect(mockCommands.isProcessRunning).toHaveBeenLastCalledWith(
        1000,
        "133800000000000001",
      );
      expect(mockCommands.terminateProcess).not.toHaveBeenCalled();
      expect(mockCommands.closeProcess).toHaveBeenCalledTimes(1);

      mockCommands.isProcessRunning.mockResolvedValue({
        status: "ok",
        data: false,
      });
      const refreshes = mockCommands.getProcessesSnapshot.mock.calls.length;
      await act(async () => {
        await vi.advanceTimersByTimeAsync(500);
      });
      expect(
        screen.queryByRole("heading", { name: /Code\.exe/ }),
      ).not.toBeInTheDocument();
      // Shown in the toast and repeated in its live region.
      expect(
        screen.getAllByText("Closed Code.exe (PID 1000).").length,
      ).toBeGreaterThan(0);
      expect(mockCommands.getProcessesSnapshot.mock.calls.length).toBe(
        refreshes + 1,
      );

      const checks = mockCommands.isProcessRunning.mock.calls.length;
      await act(async () => {
        await vi.advanceTimersByTimeAsync(5_000);
      });
      expect(mockCommands.isProcessRunning).toHaveBeenCalledTimes(checks);
    });

    it("terminates only when the user asks for it", async () => {
      await openCloseDialog();
      await press("Close App");
      await press("Terminate");
      expect(mockCommands.terminateProcess).toHaveBeenCalledWith(
        1000,
        "Code.exe",
        "133800000000000001",
      );
    });

    it("stops checking when the user stops waiting", async () => {
      await openCloseDialog();
      await press("Close App");
      await press("Stop Waiting");
      const checks = mockCommands.isProcessRunning.mock.calls.length;
      await act(async () => {
        await vi.advanceTimersByTimeAsync(5_000);
      });
      expect(mockCommands.isProcessRunning).toHaveBeenCalledTimes(checks);
      expect(mockCommands.terminateProcess).not.toHaveBeenCalled();
    });

    it("keeps the choice open when the app has a dialog in the way", async () => {
      await openCloseDialog();
      mockCommands.closeProcess.mockResolvedValue({
        status: "error",
        error: {
          code: "unavailable",
          category: "user",
          message: "Code.exe has a dialog open. Answer it first, then try again.",
          detail: null,
          recoverable: true,
        },
      });
      await press("Close App");
      expect(screen.getByText(/has a dialog open/)).toBeInTheDocument();
      expect(
        screen.getByRole("button", { name: "Close App" }),
      ).toBeEnabled();
      expect(mockCommands.isProcessRunning).not.toHaveBeenCalled();
    });

    it("offers only Terminate to a process without a window", async () => {
      await openCloseDialog();
      await press("Cancel");
      await press("Expand all");
      await press("Terminate node.exe PID 3120");
      expect(
        screen.getByRole("heading", { name: "Terminate node.exe?" }),
      ).toBeInTheDocument();
      expect(
        screen.queryByRole("button", { name: "Close App" }),
      ).not.toBeInTheDocument();
      expect(screen.queryByText(/Child processes:/)).not.toBeInTheDocument();
    });
  });

  it("lazily_fetches_and_renders_native_app_icons_in_ports_processes_and_terminate_dialog", async () => {
    const codeUri = "data:image/png;base64,Q09ERUlDT04=";
    const nodeUri = "data:image/png;base64,Tk9ERUlDT04=";
    mockCommands.getProcessIcons.mockImplementation(
      async (paths: string[]) => ({
        status: "ok",
        data: Object.fromEntries(
          paths.map((p) => [
            p,
            p.endsWith("Code.exe")
              ? codeUri
              : p.endsWith("node.exe")
                ? nodeUri
                : null,
          ]),
        ),
      }),
    );

    const { container } = render(
      <ProcessesView status={runningStatus} onEnable={vi.fn()} />,
    );

    await waitFor(() => {
      expect(mockCommands.getProcessIcons).toHaveBeenCalledWith([
        "C:\\Program Files\\nodejs\\node.exe",
      ]);
    });

    await waitFor(() => {
      const imgs = container.querySelectorAll("img");
      expect(imgs.length).toBeGreaterThanOrEqual(1);
      expect(imgs[0]?.getAttribute("src")).toBe(nodeUri);
    });

    // Switch to Processes tab: Code.exe icon is fetched while already-cached node.exe is not re-requested.
    fireEvent.click(screen.getByRole("button", { name: "Processes" }));
    await waitFor(() => {
      expect(mockCommands.getProcessIcons).toHaveBeenCalledWith([
        "C:\\Program Files\\Microsoft VS Code\\Code.exe",
      ]);
    });

    await waitFor(() => {
      const srcs = Array.from(container.querySelectorAll("img")).map((img) =>
        img.getAttribute("src"),
      );
      expect(srcs).toContain(codeUri);
    });

    // Open Terminate dialog for Code.exe -> renders the app icon inside confirmation identity card.
    fireEvent.click(
      screen.getByRole("button", { name: "Terminate Code.exe PID 1000" }),
    );
    const dialog = screen.getByRole("dialog");
    expect(dialog.querySelector("img")?.getAttribute("src")).toBe(codeUri);
  });

  it("out_of_order_snapshot_response_never_overwrites_newer_snapshot", async () => {
    vi.useFakeTimers();
    try {
      type SnapshotResult = { status: "ok"; data: ProcessesSnapshot };
      let resolveStalePoll!: (value: SnapshotResult) => void;
      let resolveFreshRefresh!: (value: SnapshotResult) => void;

      const staleSnapshot: ProcessesSnapshot = {
        ...sampleSnapshot,
        ports: [
          {
            ...sampleSnapshot.ports[0]!,
            localPort: 9999,
            processName: "stale.exe",
          },
        ],
      };
      const freshSnapshot: ProcessesSnapshot = {
        ...sampleSnapshot,
        ports: [
          {
            ...sampleSnapshot.ports[0]!,
            localPort: 8888,
            processName: "fresh.exe",
          },
        ],
      };

      mockCommands.getProcessesSnapshot
        .mockResolvedValueOnce({ status: "ok", data: sampleSnapshot })
        .mockImplementationOnce(
          () =>
            new Promise<SnapshotResult>((resolve) => {
              resolveStalePoll = resolve;
            }),
        )
        .mockImplementationOnce(
          () =>
            new Promise<SnapshotResult>((resolve) => {
              resolveFreshRefresh = resolve;
            }),
        );

      render(<ProcessesView status={runningStatus} onEnable={vi.fn()} />);

      await act(async () => {
        await Promise.resolve();
      });
      expect(screen.getByText(":3000")).toBeInTheDocument();

      // Trigger background poll #2 (remains pending)
      await act(async () => {
        await vi.advanceTimersByTimeAsync(2000);
      });
      expect(mockCommands.getProcessesSnapshot).toHaveBeenCalledTimes(2);

      // Click manual Refresh while poll #2 is still in flight -> starts request #3
      fireEvent.click(screen.getByRole("button", { name: "Refresh" }));
      expect(mockCommands.getProcessesSnapshot).toHaveBeenCalledTimes(3);

      // Request #3 resolves FIRST with freshSnapshot (:8888)
      await act(async () => {
        resolveFreshRefresh({ status: "ok", data: freshSnapshot });
        await Promise.resolve();
      });
      expect(screen.getByText(":8888")).toBeInTheDocument();

      // Older poll #2 resolves SECOND with staleSnapshot (:9999) -> must be ignored!
      await act(async () => {
        resolveStalePoll({ status: "ok", data: staleSnapshot });
        await Promise.resolve();
      });
      expect(screen.getByText(":8888")).toBeInTheDocument();
      expect(screen.queryByText(":9999")).not.toBeInTheDocument();
    } finally {
      vi.useRealTimers();
    }
  });

  it("terminate_keeps_busy_until_post_terminate_refresh_completes_even_during_poll", async () => {
    vi.useFakeTimers();
    try {
      type SnapshotResult = { status: "ok"; data: ProcessesSnapshot };
      let resolveBackgroundPoll!: (value: SnapshotResult) => void;
      let resolvePostTerminate!: (value: SnapshotResult) => void;

      const postTerminateSnapshot: ProcessesSnapshot = {
        ...sampleSnapshot,
        processes: sampleSnapshot.processes.filter((p) => p.pid !== 3120),
        ports: sampleSnapshot.ports.filter((p) => p.pid !== 3120),
      };

      mockCommands.getProcessesSnapshot
        .mockResolvedValueOnce({ status: "ok", data: sampleSnapshot })
        .mockImplementationOnce(
          () =>
            new Promise<SnapshotResult>((resolve) => {
              resolveBackgroundPoll = resolve;
            }),
        )
        .mockImplementationOnce(
          () =>
            new Promise<SnapshotResult>((resolve) => {
              resolvePostTerminate = resolve;
            }),
        );

      render(<ProcessesView status={runningStatus} onEnable={vi.fn()} />);

      await act(async () => {
        await Promise.resolve();
      });
      expect(screen.getByText(":3000")).toBeInTheDocument();

      // Start an in-flight background poll (call #2)
      await act(async () => {
        await vi.advanceTimersByTimeAsync(2000);
      });
      expect(mockCommands.getProcessesSnapshot).toHaveBeenCalledTimes(2);

      // Open terminate dialog and confirm while background poll #2 is still in flight
      fireEvent.click(
        screen.getByRole("button", { name: "Terminate node.exe PID 3120" }),
      );
      fireEvent.click(
        screen.getByRole("button", { name: "Terminate Process" }),
      );

      // terminateProcess resolves immediately, triggering forced post-terminate refresh (call #3)
      await act(async () => {
        await Promise.resolve();
        await Promise.resolve();
      });
      expect(mockCommands.terminateProcess).toHaveBeenCalledWith(
        3120,
        "node.exe",
        "133800000000000002",
      );
      expect(mockCommands.getProcessesSnapshot).toHaveBeenCalledTimes(3);

      // Busy state must remain active until post-terminate refresh completes
      expect(
        screen.getByRole("button", { name: "Terminating..." }),
      ).toBeDisabled();

      // Even if the older background poll resolves now with stale :3000, busy stays active
      await act(async () => {
        resolveBackgroundPoll({ status: "ok", data: sampleSnapshot });
        await Promise.resolve();
      });
      expect(
        screen.getByRole("button", { name: "Terminating..." }),
      ).toBeDisabled();

      // Resolving the post-terminate refresh updates snapshot, closes dialog, clears busy
      await act(async () => {
        resolvePostTerminate({ status: "ok", data: postTerminateSnapshot });
        await Promise.resolve();
      });
      expect(screen.queryByText(":3000")).not.toBeInTheDocument();
      expect(
        screen.queryByRole("heading", { name: "Terminate node.exe?" }),
      ).not.toBeInTheDocument();
    } finally {
      vi.useRealTimers();
    }
  });

  it("windows large process tables and clamps cleanly when filtering from 400 rows to 1", async () => {
    const largeSnapshot: ProcessesSnapshot = {
      processes: Array.from({ length: 400 }, (_, idx) => ({
        pid: 1000 + idx,
        parentPid: null,
        name: `worker-${String(idx).padStart(3, "0")}.exe`,
        exePath: `C:\\Apps\\worker-${idx}.exe`,
        commandLine: `worker-${idx} --run`,
        creationTime: `13380000000000${String(idx).padStart(4, "0")}`,
        cpuTenths: 1,
        memoryKb: 10_240 + (400 - idx) * 10,
        ioBytesPerSec: 0,
        priority: "normal",
        protected: false,
        protectedReason: null,
        accessLimited: false,
        hasWindow: false,
        tamed: false,
        listeningPorts: [],
      })),
      ports: [],
      accessLimitedCount: 0,
      ioReady: true,
      capturedAt: "2026-12-07T14:00:00Z",
    };

    mockCommands.getProcessesSnapshot.mockResolvedValue({
      status: "ok",
      data: largeSnapshot,
    });

    render(<ProcessesView status={runningStatus} onEnable={vi.fn()} />);

    await waitFor(() => {
      expect(screen.getByText("400")).toBeInTheDocument();
    });

    fireEvent.click(screen.getByRole("button", { name: "Processes" }));

    expect(screen.getByText("400 rows")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /Show all/i })).not.toBeInTheDocument();

    // Only a bounded viewport slice + overscan should be mounted (far fewer than 400 rows).
    const initialBodyRows = screen.getAllByRole("row");
    expect(initialBodyRows.length).toBeLessThan(30);
    expect(screen.getByText("worker-000.exe")).toBeInTheDocument();

    // Simulate scrolling deep into the table, then filtering to a single distant row.
    const table = screen.getByRole("table");
    const scrollContainer = table.parentElement as HTMLDivElement;
    Object.defineProperty(scrollContainer, "scrollTop", {
      value: 10_400,
      writable: true,
      configurable: true,
    });
    fireEvent.scroll(scrollContainer);

    await waitFor(() => {
      expect(screen.getByText("worker-200.exe")).toBeInTheDocument();
    });

    fireEvent.change(screen.getByLabelText("Filter processes and ports"), {
      target: { value: "worker-399" },
    });

    expect(screen.getByText("1 row")).toBeInTheDocument();
    expect(screen.getByText("worker-399.exe")).toBeInTheDocument();
  });

  it("surfaces background polling errors in degraded state and recovers on next ok poll", async () => {
    vi.useFakeTimers();
    try {
      const cleanSnapshot: ProcessesSnapshot = {
        ...sampleSnapshot,
        accessLimitedCount: 0,
      };
      mockCommands.getProcessesSnapshot
        .mockResolvedValueOnce({ status: "ok", data: cleanSnapshot })
        .mockResolvedValueOnce({
          status: "error",
          error: {
            code: "unavailable",
            category: "unavailable",
            message: "Snapshot collector timed out",
            detail: null,
            recoverable: true,
          },
        })
        .mockResolvedValueOnce({ status: "ok", data: cleanSnapshot });

      render(<ProcessesView status={runningStatus} onEnable={vi.fn()} />);

      await act(async () => {
        await Promise.resolve();
      });
      expect(screen.getByText(":3000")).toBeInTheDocument();
      expect(
        screen.queryByText(/Live refresh failed:/),
      ).not.toBeInTheDocument();

      await act(async () => {
        await vi.advanceTimersByTimeAsync(2000);
      });
      expect(
        screen.getByText(/Live refresh failed: Snapshot collector timed out/),
      ).toBeInTheDocument();

      await act(async () => {
        await vi.advanceTimersByTimeAsync(2000);
      });
      expect(
        screen.queryByText(/Live refresh failed:/),
      ).not.toBeInTheDocument();
    } finally {
      vi.useRealTimers();
    }
  });

  it("prevents older in-flight snapshot from reverting optimistic priority change", async () => {
    type SnapshotResult = { status: "ok"; data: ProcessesSnapshot };
    let resolveInFlightRefresh!: (value: SnapshotResult) => void;

    mockCommands.getProcessesSnapshot
      .mockResolvedValueOnce({ status: "ok", data: sampleSnapshot })
      .mockImplementationOnce(
        () =>
          new Promise<SnapshotResult>((resolve) => {
            resolveInFlightRefresh = resolve;
          }),
      );

    render(<ProcessesView status={runningStatus} onEnable={vi.fn()} />);

    await waitFor(() => {
      expect(screen.getByText(":3000")).toBeInTheDocument();
    });

    fireEvent.click(screen.getByRole("button", { name: "Processes" }));
    fireEvent.click(
      screen.getByRole("button", {
        name: "Expand Code.exe (1 child process)",
      }),
    );

    // Start an in-flight manual Refresh that will later return stale priority="normal".
    fireEvent.click(screen.getByRole("button", { name: "Refresh" }));

    const select = screen.getByLabelText(
      "CPU priority for node.exe PID 3120",
    ) as HTMLSelectElement;
    fireEvent.change(select, { target: { value: "below_normal" } });

    await waitFor(() => {
      expect(select.value).toBe("below_normal");
    });

    // Older refresh resolves with stale priority="normal" -> must NOT revert dropdown.
    await act(async () => {
      resolveInFlightRefresh({ status: "ok", data: sampleSnapshot });
      await Promise.resolve();
    });

    expect(select.value).toBe("below_normal");
  });

  it("resets snapshot and settled state when disabled and re-enabled", async () => {
    type SnapshotResult = { status: "ok"; data: ProcessesSnapshot };
    let resolveReEnable!: (value: SnapshotResult) => void;

    mockCommands.getProcessesSnapshot
      .mockResolvedValueOnce({ status: "ok", data: sampleSnapshot })
      .mockImplementationOnce(
        () =>
          new Promise<SnapshotResult>((resolve) => {
            resolveReEnable = resolve;
          }),
      );

    const { rerender } = render(
      <ProcessesView status={runningStatus} onEnable={vi.fn()} />,
    );

    await waitFor(() => {
      expect(screen.getByText(":3000")).toBeInTheDocument();
    });

    // Disable module -> clears snapshot and shows zero-cost empty state.
    rerender(<ProcessesView status={disabledStatus} onEnable={vi.fn()} />);
    expect(
      screen.getByText("Processes module is disabled"),
    ).toBeInTheDocument();

    // Re-enable module -> must enter loading state instead of flashing stale snapshot.
    rerender(<ProcessesView status={runningStatus} onEnable={vi.fn()} />);
    expect(
      screen.getByText("Scanning active processes and TCP/UDP ports..."),
    ).toBeInTheDocument();
    expect(screen.queryByText(":3000")).not.toBeInTheDocument();

    await act(async () => {
      resolveReEnable({ status: "ok", data: sampleSnapshot });
      await Promise.resolve();
    });
    expect(screen.getByText(":3000")).toBeInTheDocument();
  });

  it("re-applies identical initialQuery when initialQueryNonce increments", async () => {
    const onConsume = vi.fn();
    const { rerender } = render(
      <ProcessesView
        status={runningStatus}
        onEnable={vi.fn()}
        initialQuery="port:3000"
        initialQueryNonce={1}
        onConsumeInitialQuery={onConsume}
      />,
    );

    await waitFor(() => {
      expect(screen.getByText(":3000")).toBeInTheDocument();
    });

    fireEvent.change(screen.getByLabelText("Filter processes and ports"), {
      target: { value: "" },
    });
    expect(screen.getByText(":445")).toBeInTheDocument();

    rerender(
      <ProcessesView
        status={runningStatus}
        onEnable={vi.fn()}
        initialQuery="port:3000"
        initialQueryNonce={2}
        onConsumeInitialQuery={onConsume}
      />,
    );

    expect(screen.queryByText(":445")).not.toBeInTheDocument();
    expect(screen.getByText(":3000")).toBeInTheDocument();
  });

  it("handles duplicate port tuples with stable keys and pauses PortsTab on focus capture", async () => {
    const dupPortsSnapshot: ProcessesSnapshot = {
      ...sampleSnapshot,
      ports: [
        {
          protocol: "udp",
          localAddr: "0.0.0.0",
          localPort: 5353,
          state: "BOUND",
          pid: 3120,
          processName: "node.exe",
          exePath: "C:\\Program Files\\nodejs\\node.exe",
          creationTime: "133800000000000002",
          protected: false,
          protectedReason: null,
          accessLimited: false,
        },
        {
          protocol: "udp",
          localAddr: "0.0.0.0",
          localPort: 5353,
          state: "BOUND",
          pid: 3120,
          processName: "node.exe",
          exePath: "C:\\Program Files\\nodejs\\node.exe",
          creationTime: "133800000000000002",
          protected: false,
          protectedReason: null,
          accessLimited: false,
        },
      ],
    };
    mockCommands.getProcessesSnapshot.mockResolvedValueOnce({
      status: "ok",
      data: dupPortsSnapshot,
    });

    const errorSpy = vi.spyOn(console, "error").mockImplementation(() => {});
    try {
      render(<ProcessesView status={runningStatus} onEnable={vi.fn()} />);

      await waitFor(() => {
        expect(screen.getAllByText(":5353")).toHaveLength(2);
      });
      expect(errorSpy).not.toHaveBeenCalled();

      // Focusing a control inside PortsTab triggers focus-capture hold, blurring releases it.
      const killButtons = screen.getAllByRole("button", {
        name: "Terminate node.exe PID 3120",
      });
      fireEvent.focus(killButtons[0]!);
      expect(screen.getByText("Held while editing")).toBeInTheDocument();

      fireEvent.blur(killButtons[0]!, { relatedTarget: null });
      expect(screen.queryByText("Held while editing")).not.toBeInTheDocument();
    } finally {
      errorSpy.mockRestore();
    }
  });

  it("clears editing hold when virtualized scroll or narrowing filter unmounts a focused ProcessRow", async () => {
    const largeSnapshot: ProcessesSnapshot = {
      processes: Array.from({ length: 400 }, (_, idx) => ({
        pid: 1000 + idx,
        parentPid: null,
        name: `worker-${String(idx).padStart(3, "0")}.exe`,
        exePath: `C:\\Apps\\worker-${idx}.exe`,
        commandLine: `worker-${idx} --run`,
        creationTime: `13380000000000${String(idx).padStart(4, "0")}`,
        cpuTenths: 1,
        memoryKb: 10_240 + (400 - idx) * 10,
        ioBytesPerSec: 0,
        priority: "normal",
        protected: false,
        protectedReason: null,
        accessLimited: false,
        hasWindow: false,
        tamed: false,
        listeningPorts: [],
      })),
      ports: [],
      accessLimitedCount: 0,
      ioReady: true,
      capturedAt: "2026-12-07T14:00:00Z",
    };

    mockCommands.getProcessesSnapshot.mockResolvedValue({
      status: "ok",
      data: largeSnapshot,
    });

    render(<ProcessesView status={runningStatus} onEnable={vi.fn()} />);

    await waitFor(() => {
      expect(screen.getByText("400")).toBeInTheDocument();
    });

    fireEvent.click(screen.getByRole("button", { name: "Processes" }));

    const table = screen.getByRole("table");
    const scrollContainer = table.parentElement as HTMLDivElement;

    // Focus a control inside row 0 -> enters "Held while editing".
    const firstPrioritySelect = screen.getByLabelText(
      "CPU priority for worker-000.exe PID 1000",
    );
    act(() => {
      firstPrioritySelect.focus();
    });
    expect(document.activeElement).toBe(firstPrioritySelect);
    expect(screen.getByText("Held while editing")).toBeInTheDocument();

    // Scroll far enough (>= 7 rows) that row 0 unmounts from the virtualized window -> clears hold even without blur.
    Object.defineProperty(scrollContainer, "scrollTop", {
      value: 10_400,
      writable: true,
      configurable: true,
    });
    fireEvent.scroll(scrollContainer);

    await waitFor(() => {
      expect(screen.getByText("worker-200.exe")).toBeInTheDocument();
    });
    expect(
      screen.queryByLabelText("CPU priority for worker-000.exe PID 1000"),
    ).not.toBeInTheDocument();
    expect(screen.queryByText("Held while editing")).not.toBeInTheDocument();

    // Focus a control, then narrow filter to another row (non-empty table) -> hold must still clear.
    const row200Select = screen.getByLabelText(
      "CPU priority for worker-200.exe PID 1200",
    );
    act(() => {
      row200Select.focus();
    });
    expect(screen.getByText("Held while editing")).toBeInTheDocument();

    fireEvent.change(screen.getByLabelText("Filter processes and ports"), {
      target: { value: "worker-399" },
    });
    expect(screen.getByText("worker-399.exe")).toBeInTheDocument();
    expect(screen.queryByText("Held while editing")).not.toBeInTheDocument();
  });

  it("clears editing hold in Ports and Processes tabs when a focused row button disables without firing blur", async () => {
    let resolvePortsReveal!: (value: { status: "ok"; data: null }) => void;
    let resolveProcessReveal!: (value: { status: "ok"; data: null }) => void;
    mockCommands.revealProcessFolder
      .mockImplementationOnce(
        () =>
          new Promise((resolve) => {
            resolvePortsReveal = resolve;
          }),
      )
      .mockImplementationOnce(
        () =>
          new Promise((resolve) => {
            resolveProcessReveal = resolve;
          }),
      );

    render(<ProcessesView status={runningStatus} onEnable={vi.fn()} />);

    await waitFor(() => {
      expect(screen.getByText(":3000")).toBeInTheDocument();
    });

    // 1. Ports tab: focus Reveal Folder button -> click -> simulate Chromium dropping activeElement to body without blur.
    const portsRevealBtn = screen.getByRole("button", {
      name: "Open folder for node.exe PID 3120",
    });
    act(() => {
      portsRevealBtn.focus();
    });
    expect(screen.getByText("Held while editing")).toBeInTheDocument();

    let dropFocusToBody = false;
    const activeElementSpy = vi
      .spyOn(document, "activeElement", "get")
      .mockImplementation(() =>
        dropFocusToBody ? document.body : portsRevealBtn,
      );

    try {
      dropFocusToBody = true;
      fireEvent.click(portsRevealBtn);
      await act(async () => {
        resolvePortsReveal({ status: "ok", data: null });
      });

      await waitFor(() => {
        expect(
          screen.queryByText("Held while editing"),
        ).not.toBeInTheDocument();
      });
    } finally {
      activeElementSpy.mockRestore();
    }

    // 2. Processes tab: same disabled-button focus-drop scenario.
    fireEvent.click(screen.getByRole("button", { name: "Processes" }));
    const procRevealBtn = screen.getByRole("button", {
      name: "Open folder for Code.exe PID 1000",
    });
    act(() => {
      procRevealBtn.focus();
    });
    expect(screen.getByText("Held while editing")).toBeInTheDocument();

    dropFocusToBody = false;
    const procActiveSpy = vi
      .spyOn(document, "activeElement", "get")
      .mockImplementation(() =>
        dropFocusToBody ? document.body : procRevealBtn,
      );

    try {
      dropFocusToBody = true;
      fireEvent.click(procRevealBtn);
      await act(async () => {
        resolveProcessReveal({ status: "ok", data: null });
      });

      await waitFor(() => {
        expect(
          screen.queryByText("Held while editing"),
        ).not.toBeInTheDocument();
      });
    } finally {
      procActiveSpy.mockRestore();
    }
  });

  it("wires Retry Enable to onEnable on lifecycle error and resets refresh counters across rapid disable and re-enable", async () => {
    const onEnable = vi.fn();
    const { unmount } = render(
      <ProcessesView
        status={{
          id: "processes",
          name: "Processes",
          enabled: false,
          health: {
            state: "error",
            code: "module_stop_failed",
            message: "Process monitor failed to stop cleanly",
          },
        }}
        onEnable={onEnable}
      />,
    );

    expect(
      screen.queryByRole("button", { name: "Retry" }),
    ).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Retry Enable" }));
    expect(onEnable).toHaveBeenCalledTimes(1);
    expect(mockCommands.getProcessesSnapshot).not.toHaveBeenCalled();
    unmount();

    // Now test rapid disable -> re-enable while manual Refresh is in flight.
    type SnapshotResult = { status: "ok"; data: ProcessesSnapshot };
    let resolveSession1Refresh!: (value: SnapshotResult) => void;
    let resolveSession2Refresh!: (value: SnapshotResult) => void;

    const session1Stale: ProcessesSnapshot = {
      ...sampleSnapshot,
      ports: [
        {
          ...sampleSnapshot.ports[0]!,
          localPort: 7777,
          processName: "stale-session1.exe",
        },
      ],
    };
    const session2Fresh: ProcessesSnapshot = {
      ...sampleSnapshot,
      ports: [
        {
          ...sampleSnapshot.ports[0]!,
          localPort: 4444,
          processName: "fresh-session2.exe",
        },
      ],
    };

    mockCommands.getProcessesSnapshot
      .mockResolvedValueOnce({ status: "ok", data: sampleSnapshot })
      .mockImplementationOnce(
        () =>
          new Promise<SnapshotResult>((resolve) => {
            resolveSession1Refresh = resolve;
          }),
      )
      .mockResolvedValueOnce({ status: "ok", data: sampleSnapshot })
      .mockImplementationOnce(
        () =>
          new Promise<SnapshotResult>((resolve) => {
            resolveSession2Refresh = resolve;
          }),
      );

    const { rerender } = render(
      <ProcessesView status={runningStatus} onEnable={vi.fn()} />,
    );
    await waitFor(() => {
      expect(screen.getByText(":3000")).toBeInTheDocument();
    });

    // Session 1: click manual Refresh (remains pending).
    fireEvent.click(screen.getByRole("button", { name: "Refresh" }));
    expect(mockCommands.getProcessesSnapshot).toHaveBeenCalledTimes(2);
    expect(screen.getByRole("button", { name: "Refresh" })).toBeDisabled();

    // Rapid disable -> re-enable resets manualRefreshCountRef & inFlightCountRef.
    rerender(<ProcessesView status={disabledStatus} onEnable={vi.fn()} />);
    rerender(<ProcessesView status={runningStatus} onEnable={vi.fn()} />);

    await waitFor(() => {
      expect(screen.getByText(":3000")).toBeInTheDocument();
    });

    // Session 2: manual Refresh must NOT be blocked by session 1's leaked counter.
    const refreshBtn = screen.getByRole("button", { name: "Refresh" });
    expect(refreshBtn).not.toBeDisabled();
    fireEvent.click(refreshBtn);
    expect(mockCommands.getProcessesSnapshot).toHaveBeenCalledTimes(4);
    expect(refreshBtn).toBeDisabled();

    // Session 1's stale manual Refresh resolves late -> must NOT clobber snapshot or clear session 2's refreshing state.
    await act(async () => {
      resolveSession1Refresh({ status: "ok", data: session1Stale });
      await Promise.resolve();
    });
    expect(screen.queryByText(":7777")).not.toBeInTheDocument();
    expect(refreshBtn).toBeDisabled();

    // Session 2's manual Refresh resolves cleanly.
    await act(async () => {
      resolveSession2Refresh({ status: "ok", data: session2Fresh });
      await Promise.resolve();
    });
    expect(screen.getByText(":4444")).toBeInTheDocument();
    expect(refreshBtn).not.toBeDisabled();
  });

  it("applies top:cpu and top:memory deep-links to Processes tab with unfiltered contextual sort", async () => {
    const onConsume = vi.fn();
    const { rerender } = render(
      <ProcessesView
        status={runningStatus}
        onEnable={vi.fn()}
        initialQuery="top:cpu"
        initialQueryNonce={1}
        onConsumeInitialQuery={onConsume}
      />,
    );

    await waitFor(() => {
      expect(
        screen.getByRole("columnheader", { name: "CPU" }),
      ).toHaveAttribute("aria-sort", "descending");
    });
    expect(onConsume).toHaveBeenCalledTimes(1);
    expect(screen.getByLabelText("Filter processes and ports")).toHaveValue("");
    expect(screen.getByText("Code.exe")).toBeInTheDocument();

    rerender(
      <ProcessesView
        status={runningStatus}
        onEnable={vi.fn()}
        initialQuery="top:memory"
        initialQueryNonce={2}
        onConsumeInitialQuery={onConsume}
      />,
    );

    await waitFor(() => {
      expect(
        screen.getByRole("columnheader", { name: "Memory" }),
      ).toHaveAttribute("aria-sort", "descending");
    });
    expect(screen.getByLabelText("Filter processes and ports")).toHaveValue("");
  });

  it("focus deep-link expands collapsed ancestor branch, spotlights nested target row without filtering, and auto-clears after 6s", async () => {
    vi.useFakeTimers();
    try {
      render(
        <ProcessesView
          status={runningStatus}
          onEnable={vi.fn()}
          initialQuery="focus:cpu:3120:node.exe"
          initialQueryNonce={1}
        />,
      );

      await act(async () => {
        await Promise.resolve();
      });

      // Code.exe (1000) expanded automatically so child node.exe (3120) is visible and spotlighted.
      const nodePriority = screen.getByLabelText(
        "CPU priority for node.exe PID 3120",
      );
      const nodeRow = nodePriority.closest("tr");
      expect(nodeRow).not.toBeNull();
      expect(nodeRow).toHaveAttribute("data-spotlight", "true");

      // Search box stays unfiltered so sibling rows (System, Code.exe) remain visible.
      expect(screen.getByLabelText("Filter processes and ports")).toHaveValue(
        "",
      );
      expect(screen.getByText("System")).toBeInTheDocument();
      expect(screen.getByText("Code.exe")).toBeInTheDocument();

      // Spotlight clears automatically after 6000ms.
      await act(async () => {
        vi.advanceTimersByTime(6000);
      });
      expect(nodeRow).not.toHaveAttribute("data-spotlight", "true");
    } finally {
      vi.useRealTimers();
    }
  });

  it("shows calm toast notice when spotlight target PID already exited while keeping ranked table visible", async () => {
    render(
      <ProcessesView
        status={runningStatus}
        onEnable={vi.fn()}
        initialQuery="focus:cpu:9999:rustc.exe"
        initialQueryNonce={1}
      />,
    );

    await waitFor(() => {
      expect(
        screen.getAllByText("rustc.exe (PID 9999) has already exited.").length,
      ).toBeGreaterThanOrEqual(1);
    });
    expect(screen.getByRole("columnheader", { name: "CPU" })).toHaveAttribute(
      "aria-sort",
      "descending",
    );
    expect(document.querySelector('tr[data-spotlight="true"]')).toBeNull();
    expect(screen.getByText("Code.exe")).toBeInTheDocument();
  });

  it("schedules one-shot 400ms cold-CPU prime and re-centers scroll on primed snapshot unless user interacted", async () => {
    vi.useFakeTimers();
    try {
      const makeFillerProcesses = (
        targetCpuTenths: number,
      ): ProcessesSnapshot["processes"] => {
        const list: ProcessesSnapshot["processes"] = [];
        for (let i = 1; i <= 35; i += 1) {
          list.push({
            pid: 5000 + i,
            parentPid: null,
            name: `app-${String(i).padStart(2, "0")}.exe`,
            exePath: null,
            commandLine: null,
            creationTime: null,
            cpuTenths: targetCpuTenths > 0 ? 1 : 0,
            memoryKb: 10_000,
            ioBytesPerSec: 0,
            priority: "normal",
            protected: false,
            protectedReason: null,
            accessLimited: false,
            hasWindow: false,
            tamed: false,
            listeningPorts: [],
          });
        }
        // Alphabetically last so when all CPU == 0 it sorts to the bottom; when primed to 450 tenths it jumps to row 0.
        list.push({
          pid: 3120,
          parentPid: null,
          name: "zzz-culprit.exe",
          exePath: null,
          commandLine: null,
          creationTime: null,
          cpuTenths: targetCpuTenths,
          memoryKb: 10_000,
          ioBytesPerSec: 0,
          priority: "normal",
          protected: false,
          protectedReason: null,
          accessLimited: false,
          hasWindow: false,
          tamed: false,
          listeningPorts: [],
        });
        return list;
      };

      const coldSnapshot: ProcessesSnapshot = {
        ...sampleSnapshot,
        processes: makeFillerProcesses(0),
      };
      const warmSnapshot: ProcessesSnapshot = {
        ...sampleSnapshot,
        processes: makeFillerProcesses(450),
      };

      // Case A: no user interaction -> 400ms prime runs and re-centers scroll back to top where culprit moved.
      mockCommands.getProcessesSnapshot
        .mockResolvedValueOnce({ status: "ok", data: coldSnapshot })
        .mockResolvedValueOnce({ status: "ok", data: warmSnapshot });

      const { unmount } = render(
        <ProcessesView
          status={runningStatus}
          onEnable={vi.fn()}
          initialQuery="focus:cpu:3120:zzz-culprit.exe"
          initialQueryNonce={1}
        />,
      );

      await act(async () => {
        await Promise.resolve();
      });
      expect(mockCommands.getProcessesSnapshot).toHaveBeenCalledTimes(1);

      const scrollContainerA = document.querySelector(
        ".caliber-scroll",
      ) as HTMLDivElement;
      expect(scrollContainerA).not.toBeNull();
      // Initially scrolled down toward bottom where zzz-culprit.exe sits in the all-zero snapshot.
      expect(scrollContainerA.scrollTop).toBeGreaterThan(500);

      await act(async () => {
        vi.advanceTimersByTime(400);
        await Promise.resolve();
      });
      expect(mockCommands.getProcessesSnapshot).toHaveBeenCalledTimes(2);
      // After warm snapshot re-ranks zzz-culprit.exe to row 0, scroll re-centered to top.
      expect(scrollContainerA.scrollTop).toBe(0);

      unmount();

      // Case B: user manually scrolls before 400ms -> primed snapshot must NOT yank scroll position.
      mockCommands.getProcessesSnapshot.mockReset();
      mockCommands.getProcessesSnapshot
        .mockResolvedValueOnce({ status: "ok", data: coldSnapshot })
        .mockResolvedValueOnce({ status: "ok", data: warmSnapshot });

      render(
        <ProcessesView
          status={runningStatus}
          onEnable={vi.fn()}
          initialQuery="focus:cpu:3120:zzz-culprit.exe"
          initialQueryNonce={2}
        />,
      );

      await act(async () => {
        await Promise.resolve();
      });
      const scrollContainerB = document.querySelector(
        ".caliber-scroll",
      ) as HTMLDivElement;
      expect(scrollContainerB.scrollTop).toBeGreaterThan(500);

      // Simulate genuine user scroll before 400ms prime resolves.
      scrollContainerB.scrollTop = 270;
      fireEvent.scroll(scrollContainerB);

      await act(async () => {
        vi.advanceTimersByTime(400);
        await Promise.resolve();
      });
      expect(mockCommands.getProcessesSnapshot).toHaveBeenCalledTimes(2);
      expect(scrollContainerB.scrollTop).toBe(270);

      // Clicking another row or changing sort clears spotlight immediately.
      fireEvent.click(screen.getByRole("button", { name: "Memory" }));
      expect(document.querySelector('tr[data-spotlight="true"]')).toBeNull();
    } finally {
      vi.useRealTimers();
    }
  });

  it("preserves pending deep-link while disabled and executes immediately upon enabling", async () => {
    const onConsume = vi.fn();
    const { rerender } = render(
      <ProcessesView
        status={disabledStatus}
        onEnable={vi.fn()}
        initialQuery="focus:cpu:3120:node.exe"
        initialQueryNonce={7}
        onConsumeInitialQuery={onConsume}
      />,
    );

    expect(
      screen.getByText("Processes module is disabled"),
    ).toBeInTheDocument();
    expect(onConsume).not.toHaveBeenCalled();

    // User clicks Enable Processes -> module flips active with preserved deep-link.
    rerender(
      <ProcessesView
        status={runningStatus}
        onEnable={vi.fn()}
        initialQuery="focus:cpu:3120:node.exe"
        initialQueryNonce={7}
        onConsumeInitialQuery={onConsume}
      />,
    );

    await waitFor(() => {
      expect(onConsume).toHaveBeenCalledTimes(1);
    });
    await waitFor(() => {
      const nodeRow = screen
        .getByLabelText("CPU priority for node.exe PID 3120")
        .closest("tr");
      expect(nodeRow).toHaveAttribute("data-spotlight", "true");
    });
    expect(screen.getByRole("columnheader", { name: "CPU" })).toHaveAttribute(
      "aria-sort",
      "descending",
    );
  });

  it("does not replay stale spotlight, sort, or exited-PID toast after tab round-trip or in-place disable/re-enable", async () => {
    const onConsume = vi.fn();
    const { rerender } = render(
      <ProcessesView
        status={runningStatus}
        onEnable={vi.fn()}
        initialQuery="focus:cpu:9999:rustc.exe"
        initialQueryNonce={1}
        onConsumeInitialQuery={onConsume}
      />,
    );

    await waitFor(() => {
      expect(
        screen.getAllByText("rustc.exe (PID 9999) has already exited.").length,
      ).toBeGreaterThanOrEqual(1);
    });

    // Parent clears initialQuery after consumption.
    rerender(
      <ProcessesView
        status={runningStatus}
        onEnable={vi.fn()}
        initialQuery={null}
        initialQueryNonce={1}
        onConsumeInitialQuery={onConsume}
      />,
    );

    // Dismiss the toast so we can detect any stale replay.
    fireEvent.click(screen.getByRole("button", { name: "Dismiss notification" }));
    expect(
      screen.queryByText("rustc.exe (PID 9999) has already exited."),
    ).not.toBeInTheDocument();

    // Round-trip to Port Finder and back to Processes -> must NOT replay stale exited-PID toast or CPU sort.
    fireEvent.click(screen.getByRole("button", { name: "Port Finder" }));
    fireEvent.click(screen.getByRole("button", { name: "Processes" }));
    expect(
      screen.queryByText("rustc.exe (PID 9999) has already exited."),
    ).not.toBeInTheDocument();
    expect(screen.getByRole("columnheader", { name: "Memory" })).toHaveAttribute(
      "aria-sort",
      "descending",
    );

    // Now test active spotlight followed by in-place disable -> re-enable: must NOT replay spotlight.
    rerender(
      <ProcessesView
        status={runningStatus}
        onEnable={vi.fn()}
        initialQuery="focus:cpu:3120:node.exe"
        initialQueryNonce={2}
        onConsumeInitialQuery={onConsume}
      />,
    );
    await waitFor(() => {
      const nodeRow = screen
        .getByLabelText("CPU priority for node.exe PID 3120")
        .closest("tr");
      expect(nodeRow).toHaveAttribute("data-spotlight", "true");
    });

    rerender(
      <ProcessesView
        status={runningStatus}
        onEnable={vi.fn()}
        initialQuery={null}
        initialQueryNonce={2}
        onConsumeInitialQuery={onConsume}
      />,
    );

    // Toggle disabled then re-enabled in place.
    rerender(
      <ProcessesView
        status={disabledStatus}
        onEnable={vi.fn()}
        initialQuery={null}
        initialQueryNonce={2}
        onConsumeInitialQuery={onConsume}
      />,
    );
    rerender(
      <ProcessesView
        status={runningStatus}
        onEnable={vi.fn()}
        initialQuery={null}
        initialQueryNonce={2}
        onConsumeInitialQuery={onConsume}
      />,
    );

    await waitFor(() => {
      expect(screen.getByText("Code.exe")).toBeInTheDocument();
    });
    expect(document.querySelector('tr[data-spotlight="true"]')).toBeNull();
  });

  it("cancels cold-CPU scroll re-center on keyboard scroll even when scrollTo is a no-op or synchronous auto scroll", async () => {
    vi.useFakeTimers();
    const originalScrollTo = HTMLElement.prototype.scrollTo;
    const originalMatchMedia = window.matchMedia;

    // Simulate Chromium/WebView2 where scrollTo exists and prefers-reduced-motion forces synchronous auto scroll.
    HTMLElement.prototype.scrollTo = function (
      optionsOrX?: ScrollToOptions | number,
      y?: number,
    ) {
      const top =
        typeof optionsOrX === "object" && optionsOrX !== null
          ? (optionsOrX.top ?? 0)
          : (y ?? 0);
      this.scrollTop = top;
      this.dispatchEvent(new Event("scroll"));
    };
    window.matchMedia = vi.fn().mockReturnValue({
      matches: true,
      media: "(prefers-reduced-motion: reduce)",
      onchange: null,
      addListener: vi.fn(),
      removeListener: vi.fn(),
      addEventListener: vi.fn(),
      removeEventListener: vi.fn(),
      dispatchEvent: vi.fn(),
    });

    try {
      const makeList = (targetCpuTenths: number): ProcessesSnapshot["processes"] => {
        const list: ProcessesSnapshot["processes"] = [];
        // Put target at index 0 alphabetically so initial desiredTop === 0 (a no-op scrollTo!).
        list.push({
          pid: 3120,
          parentPid: null,
          name: "aaa-culprit.exe",
          exePath: null,
          commandLine: null,
          creationTime: null,
          cpuTenths: targetCpuTenths,
          memoryKb: 10_000,
          ioBytesPerSec: 0,
          priority: "normal",
          protected: false,
          protectedReason: null,
          accessLimited: false,
          hasWindow: false,
          tamed: false,
          listeningPorts: [],
        });
        for (let i = 1; i <= 35; i += 1) {
          list.push({
            pid: 5000 + i,
            parentPid: null,
            name: `app-${String(i).padStart(2, "0")}.exe`,
            exePath: null,
            commandLine: null,
            creationTime: null,
            // When primed, give all filler processes higher CPU so aaa-culprit.exe drops to the bottom!
            cpuTenths: targetCpuTenths > 0 ? 500 : 0,
            memoryKb: 10_000,
            ioBytesPerSec: 0,
            priority: "normal",
            protected: false,
            protectedReason: null,
            accessLimited: false,
            hasWindow: false,
            tamed: false,
            listeningPorts: [],
          });
        }
        return list;
      };

      const coldSnapshot: ProcessesSnapshot = {
        ...sampleSnapshot,
        processes: makeList(0),
      };
      const warmSnapshot: ProcessesSnapshot = {
        ...sampleSnapshot,
        processes: makeList(10),
      };

      mockCommands.getProcessesSnapshot
        .mockResolvedValueOnce({ status: "ok", data: coldSnapshot })
        .mockResolvedValueOnce({ status: "ok", data: warmSnapshot });

      render(
        <ProcessesView
          status={runningStatus}
          onEnable={vi.fn()}
          initialQuery="focus:cpu:3120:aaa-culprit.exe"
          initialQueryNonce={1}
        />,
      );

      await act(async () => {
        await Promise.resolve();
      });

      const scrollContainer = document.querySelector(
        ".caliber-scroll",
      ) as HTMLDivElement;
      expect(scrollContainer.scrollTop).toBe(0);

      // User scrolls via keyboard (PageDown + resulting browser scroll event) before 400ms prime resolves.
      fireEvent.keyDown(scrollContainer, { key: "PageDown" });
      scrollContainer.scrollTop = 300;
      fireEvent.scroll(scrollContainer);

      await act(async () => {
        vi.advanceTimersByTime(400);
        await Promise.resolve();
      });
      expect(mockCommands.getProcessesSnapshot).toHaveBeenCalledTimes(2);
      // Warm snapshot dropped aaa-culprit.exe to bottom (~1600px), but user scrolled manually -> MUST stay at 300.
      expect(scrollContainer.scrollTop).toBe(300);
    } finally {
      HTMLElement.prototype.scrollTo = originalScrollTo;
      window.matchMedia = originalMatchMedia;
      vi.useRealTimers();
    }
  });

  it("renders_io_column_with_cold_dash_and_primes_after_400ms_on_top_io", async () => {
    vi.useFakeTimers();
    try {
      const coldIoSnapshot: ProcessesSnapshot = {
        ...sampleSnapshot,
        ioReady: false,
      };
      const warmIoSnapshot: ProcessesSnapshot = {
        ...sampleSnapshot,
        ioReady: true,
        processes: sampleSnapshot.processes.map((proc) =>
          proc.pid === 3120
            ? { ...proc, ioBytesPerSec: 12_582_912 }
            : proc,
        ),
      };
      mockCommands.getProcessesSnapshot
        .mockResolvedValueOnce({ status: "ok", data: coldIoSnapshot })
        .mockResolvedValueOnce({ status: "ok", data: warmIoSnapshot });

      render(
        <ProcessesView
          status={runningStatus}
          onEnable={vi.fn()}
          initialQuery="top:io"
        />,
      );

      await act(async () => {
        await Promise.resolve();
      });

      expect(screen.getByRole("button", { name: /^I\/O$/ })).toBeInTheDocument();
      expect(screen.getAllByText("—").length).toBeGreaterThan(0);

      await act(async () => {
        vi.advanceTimersByTime(400);
        await Promise.resolve();
      });
      expect(mockCommands.getProcessesSnapshot).toHaveBeenCalledTimes(2);
      expect(screen.getByText("12.0 MB/s")).toBeInTheDocument();
    } finally {
      vi.useRealTimers();
    }
  });

  it("tames_collapsed_parent_as_group_and_expanded_row_as_single_pid", async () => {
    render(<ProcessesView status={runningStatus} onEnable={vi.fn()} />);

    await waitFor(() => {
      expect(screen.getByText("listening ports")).toBeInTheDocument();
    });
    fireEvent.click(screen.getByRole("button", { name: "Processes" }));

    // Collapsed parent Code.exe (with child node.exe) tames as a group (includeChildren = true)
    const groupTameBtn = screen.getByRole("button", {
      name: /Enable Efficiency mode for Code\.exe group/i,
    });
    fireEvent.click(groupTameBtn);
    await waitFor(() => {
      expect(mockCommands.setProcessTamed).toHaveBeenCalledWith(
        1000,
        "Code.exe",
        "133800000000000001",
        true,
        true,
      );
    });

    // Protected row System (PID 4) has a disabled Efficiency button
    const systemTameBtn = screen.getByRole("button", {
      name: /Efficiency mode for System PID 4/i,
    });
    expect(systemTameBtn).toBeDisabled();

    // Expanding Code.exe and clicking node.exe's Efficiency button tames single PID (includeChildren = false)
    fireEvent.click(
      screen.getByRole("button", { name: /Expand Code\.exe/i }),
    );
    const singleTameBtn = screen.getByRole("button", {
      name: /Enable Efficiency mode for node\.exe PID 3120/i,
    });
    fireEvent.click(singleTameBtn);
    await waitFor(() => {
      expect(mockCommands.setProcessTamed).toHaveBeenCalledWith(
        3120,
        "node.exe",
        "133800000000000002",
        true,
        false,
      );
    });
  });

  it("displays_efficiency_pill_and_tamed_summary_chip_without_win32_jargon", async () => {
    const tamedSnapshot: ProcessesSnapshot = {
      ...sampleSnapshot,
      processes: sampleSnapshot.processes.map((proc) =>
        proc.pid === 3120 ? { ...proc, tamed: true, priority: "idle" } : proc,
      ),
    };
    mockCommands.getProcessesSnapshot.mockResolvedValue({
      status: "ok",
      data: tamedSnapshot,
    });

    render(<ProcessesView status={runningStatus} onEnable={vi.fn()} />);

    await waitFor(() => {
      expect(screen.getByText(/1 tamed/i)).toBeInTheDocument();
    });
    fireEvent.click(screen.getByRole("button", { name: "Processes" }));

    // Collapsed parent Code.exe has 1/2 eligible processes tamed -> "Efficiency 1/2"
    expect(screen.getByText("Efficiency 1/2")).toBeInTheDocument();
    expect(document.body.textContent).not.toContain("EcoQoS");
  });

  it("landing_directly_on_lock_deep_link_runs_inspection_with_zero_snapshot_polls", async () => {
    mockCommands.inspectFileLocks.mockResolvedValue({
      status: "ok",
      data: {
        queriedPaths: ["C:\\Dev\\target"],
        registeredFileCount: 12,
        discoveredFileCount: 12,
        truncated: false,
        reparseSkippedCount: 0,
        missingPaths: [],
        hasDirectoryInput: true,
        holders: [],
        capturedAt: "2026-12-10T12:00:00Z",
      },
    });

    render(
      <ProcessesView
        status={runningStatus}
        onEnable={vi.fn()}
        initialQuery="lock:C%3A%5CDev%5Ctarget"
      />,
    );

    await waitFor(() => {
      expect(mockCommands.inspectFileLocks).toHaveBeenCalledWith([
        "C:\\Dev\\target",
      ]);
    });
    expect(mockCommands.getProcessesSnapshot).not.toHaveBeenCalled();
    expect(
      screen.queryByRole("searchbox", { name: "Filter processes and ports" }),
    ).not.toBeInTheDocument();
  });

  it("file_locks_renders_all_five_states_loading_empty_error_degraded_and_ready", async () => {
    // 1. Initial empty state
    render(<ProcessesView status={runningStatus} onEnable={vi.fn()} />);
    await waitFor(() => {
      expect(screen.getByRole("button", { name: "File Locks" })).toBeInTheDocument();
    });
    fireEvent.click(screen.getByRole("button", { name: "File Locks" }));
    expect(screen.getByText(/Inspect file or folder locks/i)).toBeInTheDocument();

    // 2. Loading skeleton state
    let resolveInspect!: (val: unknown) => void;
    mockCommands.inspectFileLocks.mockReturnValueOnce(
      new Promise((resolve) => {
        resolveInspect = resolve;
      }),
    );
    const input = screen.getByLabelText(/File or folder path to inspect/i);
    fireEvent.change(input, { target: { value: "C:\\Dev\\target" } });
    fireEvent.click(screen.getByRole("button", { name: /Check Locks/i }));
    expect(
      document.querySelector('[aria-busy="true"]'),
    ).not.toBeNull();

    // 3. Degraded empty-holders directory report (zero Win32 jargon)
    await act(async () => {
      resolveInspect({
        status: "ok",
        data: {
          queriedPaths: ["C:\\Dev\\target"],
          registeredFileCount: 64,
          discoveredFileCount: 150,
          truncated: true,
          reparseSkippedCount: 2,
          missingPaths: ["C:\\gone"],
          hasDirectoryInput: true,
          holders: [],
          capturedAt: "2026-12-10T12:00:00Z",
        },
      });
      await Promise.resolve();
    });
    expect(screen.getByText(/Sampled 64 highest-priority files out of 150/i)).toBeInTheDocument();
    expect(screen.getByText(/Skipped 2 links or cloud-only placeholders/i)).toBeInTheDocument();
    expect(screen.getByText(/1 path\(s\) no longer exist on disk/i)).toBeInTheDocument();
    expect(screen.getByText(/No open file locks were found among user-accessible processes/i)).toBeInTheDocument();
    expect(document.body.textContent).not.toContain("RmGetList");

    // 4. Error state with Retry
    mockCommands.inspectFileLocks.mockResolvedValueOnce({
      status: "error",
      error: {
        code: "unavailable",
        category: "platform",
        message: "Windows Restart Manager reached its session limit.",
        detail: null,
        recoverable: true,
      },
    });
    fireEvent.click(screen.getByRole("button", { name: /Re-check/i }));
    await waitFor(() => {
      expect(
        screen.getByText(/Windows Restart Manager reached its session limit/i),
      ).toBeInTheDocument();
    });

    // 5. Ready holders table
    mockCommands.inspectFileLocks.mockResolvedValueOnce({
      status: "ok",
      data: {
        queriedPaths: ["C:\\Dev\\target"],
        registeredFileCount: 4,
        discoveredFileCount: 4,
        truncated: false,
        reparseSkippedCount: 0,
        missingPaths: [],
        hasDirectoryInput: true,
        holders: [
          {
            pid: 3120,
            processName: "node.exe",
            displayName: "Node.js",
            exePath: "C:\\Program Files\\nodejs\\node.exe",
            commandLine: "node dev-server.js",
            creationTime: "133800000000000002",
            appType: "console",
            serviceName: null,
            protected: false,
            protectedReason: null,
            accessLimited: false,
            hasWindow: false,
            tamed: false,
          },
        ],
        capturedAt: "2026-12-10T12:00:00Z",
      },
    });
    fireEvent.click(screen.getByRole("button", { name: /Retry/i }));
    await waitFor(() => {
      expect(screen.getByText("Node.js")).toBeInTheDocument();
      expect(screen.getByText("Console")).toBeInTheDocument();
      expect(
        screen.getByText((_, node) =>
          Boolean(
            node?.tagName === "SPAN" &&
              /Checked 4 files · 1 locking process found/i.test(
                node.textContent ?? "",
              ),
          ),
        ),
      ).toBeInTheDocument();
    });
  });

  it("file_locks_actions_work_without_loaded_snapshot_and_terminate_auto_rechecks_after_250ms", async () => {
    vi.useFakeTimers();
    try {
      mockCommands.inspectFileLocks.mockResolvedValue({
        status: "ok",
        data: {
          queriedPaths: ["C:\\Dev\\held.db"],
          registeredFileCount: 1,
          discoveredFileCount: 1,
          truncated: false,
          reparseSkippedCount: 0,
          missingPaths: [],
          hasDirectoryInput: false,
          holders: [
            {
              pid: 3120,
              processName: "node.exe",
              displayName: "Node.js",
              exePath: "C:\\Program Files\\nodejs\\node.exe",
              commandLine: "node dev-server.js",
              creationTime: "133800000000000002",
              appType: "console",
              serviceName: null,
              protected: false,
              protectedReason: null,
              accessLimited: false,
              hasWindow: false,
              tamed: false,
            },
          ],
          capturedAt: "2026-12-10T12:00:00Z",
        },
      });

      render(
        <ProcessesView
          status={runningStatus}
          onEnable={vi.fn()}
          initialQuery="lock:C%3A%5CDev%5Cheld.db"
        />,
      );

      await act(async () => {
        await Promise.resolve();
      });
      expect(mockCommands.getProcessesSnapshot).not.toHaveBeenCalled();
      expect(screen.getByText("Node.js")).toBeInTheDocument();

      // Tame updates holder row directly without polling ProcessesSnapshot
      await act(async () => {
        fireEvent.click(
          screen.getByRole("button", {
            name: /Enable Efficiency mode for node\.exe PID 3120/i,
          }),
        );
        await Promise.resolve();
      });
      expect(mockCommands.setProcessTamed).toHaveBeenCalledWith(
        3120,
        "node.exe",
        "133800000000000002",
        true,
        false,
      );
      expect(mockCommands.getProcessesSnapshot).not.toHaveBeenCalled();
      expect(screen.getByText("Efficiency")).toBeInTheDocument();

      // Open folder works directly
      await act(async () => {
        fireEvent.click(
          screen.getByRole("button", {
            name: /Open folder for node\.exe PID 3120/i,
          }),
        );
        await Promise.resolve();
      });
      expect(mockCommands.revealProcessFolder).toHaveBeenCalledWith(3120);

      // Terminate opens TerminateDialog, skips snapshot refresh, and rechecks locks after 250ms
      fireEvent.click(
        screen.getByRole("button", { name: /Terminate node\.exe PID 3120/i }),
      );
      await act(async () => {
        fireEvent.click(
          screen.getByRole("button", { name: /Terminate Process/i }),
        );
        await Promise.resolve();
      });
      expect(mockCommands.terminateProcess).toHaveBeenCalledWith(
        3120,
        "node.exe",
        "133800000000000002",
      );
      expect(mockCommands.getProcessesSnapshot).not.toHaveBeenCalled();
      expect(mockCommands.inspectFileLocks).toHaveBeenCalledTimes(1);

      await act(async () => {
        vi.advanceTimersByTime(250);
        await Promise.resolve();
      });
      expect(mockCommands.inspectFileLocks).toHaveBeenCalledTimes(2);

      // Focus in Processes switches tabs, hydrates snapshot on demand, and spotlights PID 3120
      await act(async () => {
        fireEvent.click(
          screen.getByRole("button", {
            name: /Focus node\.exe PID 3120 in Processes/i,
          }),
        );
        await Promise.resolve();
        await Promise.resolve();
      });
      expect(mockCommands.getProcessesSnapshot).toHaveBeenCalledTimes(1);
      expect(document.querySelector('tr[data-spotlight="true"]')).not.toBeNull();
    } finally {
      vi.useRealTimers();
    }
  });

  it("browse_buttons_invoke_picker_and_cancel_leaves_view_clean", async () => {
    render(
      <ProcessesView
        status={runningStatus}
        onEnable={vi.fn()}
        activeTab="locks"
        onTabChange={vi.fn()}
      />,
    );

    fireEvent.click(screen.getByRole("button", { name: /Browse File/i }));
    await waitFor(() => {
      expect(mockCommands.pickLockTargetPath).toHaveBeenCalledWith(false);
    });
    fireEvent.click(screen.getByRole("button", { name: /Browse Folder/i }));
    await waitFor(() => {
      expect(mockCommands.pickLockTargetPath).toHaveBeenCalledWith(true);
    });
    expect(mockCommands.inspectFileLocks).not.toHaveBeenCalled();
  });

  it("disabled_module_preserves_lock_deep_link_until_enabled", async () => {
    const onConsume = vi.fn();
    mockCommands.inspectFileLocks.mockResolvedValue({
      status: "ok",
      data: {
        queriedPaths: ["C:\\a", "C:\\b"],
        registeredFileCount: 2,
        discoveredFileCount: 2,
        truncated: false,
        reparseSkippedCount: 0,
        missingPaths: [],
        hasDirectoryInput: false,
        holders: [],
        capturedAt: "2026-12-10T12:00:00Z",
      },
    });

    const { rerender } = render(
      <ProcessesView
        status={disabledStatus}
        onEnable={vi.fn()}
        initialQuery="locks:C%3A%5Ca|C%3A%5Cb"
        initialQueryNonce={1}
        onConsumeInitialQuery={onConsume}
      />,
    );

    expect(onConsume).not.toHaveBeenCalled();
    expect(mockCommands.inspectFileLocks).not.toHaveBeenCalled();

    rerender(
      <ProcessesView
        status={runningStatus}
        onEnable={vi.fn()}
        initialQuery="locks:C%3A%5Ca|C%3A%5Cb"
        initialQueryNonce={1}
        onConsumeInitialQuery={onConsume}
      />,
    );

    await waitFor(() => {
      expect(mockCommands.inspectFileLocks).toHaveBeenCalledWith([
        "C:\\a",
        "C:\\b",
      ]);
    });
    expect(onConsume).toHaveBeenCalledTimes(1);
    expect(
      screen.getByText(/Inspecting 2 locked paths/i),
    ).toBeInTheDocument();
  });

  it("check_locks_cta_uses_the_primary_button_whose_contrast_tokens_test_covers", () => {
    render(
      <ProcessesView
        status={runningStatus}
        onEnable={vi.fn()}
        activeTab="locks"
        onTabChange={vi.fn()}
      />,
    );

    const checkBtn = screen.getByRole("button", { name: /Check Locks/i });
    expect(checkBtn).toHaveClass("caliber-btn", "caliber-btn-primary");
    expect(checkBtn.className).not.toMatch(/(?:^|\s)(?:hover:)?(?:bg|text)-\[/);
  });

  it("focus_in_processes_from_file_locks_refreshes_stale_snapshot_before_spotlighting_new_pid", async () => {
    const freshSnapshot: ProcessesSnapshot = {
      ...sampleSnapshot,
      processes: [
        ...sampleSnapshot.processes,
        {
          pid: 7788,
          parentPid: null,
          name: "new-locker.exe",
          exePath: "C:\\Tools\\new-locker.exe",
          commandLine: "new-locker.exe --hold",
          creationTime: "133800000000009999",
          cpuTenths: 5,
          memoryKb: 32_768,
          ioBytesPerSec: 0,
          priority: "normal",
          protected: false,
          protectedReason: null,
          accessLimited: false,
          hasWindow: false,
          tamed: false,
          listeningPorts: [],
        },
      ],
    };

    mockCommands.getProcessesSnapshot
      .mockResolvedValueOnce({ status: "ok", data: sampleSnapshot })
      .mockResolvedValueOnce({ status: "ok", data: freshSnapshot });

    mockCommands.inspectFileLocks.mockResolvedValue({
      status: "ok",
      data: {
        queriedPaths: ["C:\\Dev\\fresh.db"],
        registeredFileCount: 1,
        discoveredFileCount: 1,
        truncated: false,
        reparseSkippedCount: 0,
        missingPaths: [],
        hasDirectoryInput: false,
        holders: [
          {
            pid: 7788,
            processName: "new-locker.exe",
            displayName: "New Locker",
            exePath: "C:\\Tools\\new-locker.exe",
            commandLine: "new-locker.exe --hold",
            creationTime: "133800000000009999",
            appType: "console",
            serviceName: null,
            protected: false,
            protectedReason: null,
            accessLimited: false,
            hasWindow: false,
            tamed: false,
          },
        ],
        capturedAt: "2026-12-10T12:00:00Z",
      },
    });

    // 1. Open Processes normally so an initial snapshot (without PID 7788) is cached.
    render(<ProcessesView status={runningStatus} onEnable={vi.fn()} />);
    await waitFor(() => {
      expect(mockCommands.getProcessesSnapshot).toHaveBeenCalledTimes(1);
    });

    // 2. Switch to File Locks and inspect a file locked by newly started PID 7788.
    fireEvent.click(screen.getByRole("button", { name: "File Locks" }));
    const input = screen.getByLabelText(/File or folder path to inspect/i);
    fireEvent.change(input, { target: { value: "C:\\Dev\\fresh.db" } });
    fireEvent.click(screen.getByRole("button", { name: /Check Locks/i }));

    await waitFor(() => {
      expect(screen.getByText("New Locker")).toBeInTheDocument();
    });

    // 3. Focus in Processes must refresh snapshot and spotlight PID 7788 without false "already exited" toast.
    fireEvent.click(
      screen.getByRole("button", {
        name: /Focus new-locker\.exe PID 7788 in Processes/i,
      }),
    );

    await waitFor(() => {
      expect(mockCommands.getProcessesSnapshot).toHaveBeenCalledTimes(2);
      const spotlightRow = document.querySelector('tr[data-spotlight="true"]');
      expect(spotlightRow).not.toBeNull();
      expect(spotlightRow?.textContent).toContain("new-locker.exe");
    });
    expect(
      screen.queryByText(/new-locker\.exe \(PID 7788\) has already exited/i),
    ).not.toBeInTheDocument();
  });

  it("stops live polling on host windowVisibilityEvent(false) and resumes on (true)", async () => {
    vi.useFakeTimers();
    try {
      mockCommands.getProcessesSnapshot.mockResolvedValue({
        status: "ok",
        data: sampleSnapshot,
      });

      const { unmount } = render(
        <ProcessesView status={runningStatus} onEnable={vi.fn()} />,
      );
      await act(async () => {
        await Promise.resolve();
        await Promise.resolve();
      });
      expect(mockCommands.getProcessesSnapshot).toHaveBeenCalledTimes(1);

      // Visible: polls after 2s interval.
      await act(async () => {
        await vi.advanceTimersByTimeAsync(2000);
      });
      expect(mockCommands.getProcessesSnapshot).toHaveBeenCalledTimes(2);

      // Host window hidden via tray (document.visibilityState remains "visible" on WebView2).
      await act(async () => {
        emitWindowVisibility(false);
        await Promise.resolve();
      });
      await act(async () => {
        await vi.advanceTimersByTimeAsync(10_000);
      });
      expect(mockCommands.getProcessesSnapshot).toHaveBeenCalledTimes(2);

      // Restored visible: resumes polling cleanly.
      await act(async () => {
        emitWindowVisibility(true);
        await Promise.resolve();
      });
      await act(async () => {
        await vi.advanceTimersByTimeAsync(2000);
      });
      expect(mockCommands.getProcessesSnapshot).toHaveBeenCalledTimes(3);

      unmount();
    } finally {
      vi.useRealTimers();
    }
  });

  it("surfaces mutation error alert and preserves process priority when setProcessPriority fails", async () => {
    mockCommands.setProcessPriority.mockResolvedValueOnce({
      status: "error",
      error: {
        code: "permission_denied",
        category: "permission",
        message: "Access denied while changing process priority",
        detail: null,
        recoverable: true,
      },
    });

    render(<ProcessesView status={runningStatus} onEnable={vi.fn()} />);

    await waitFor(() => {
      expect(screen.getByText(":3000")).toBeInTheDocument();
    });

    fireEvent.click(screen.getByRole("button", { name: "Processes" }));
    fireEvent.click(
      screen.getByRole("button", {
        name: "Expand Code.exe (1 child process)",
      }),
    );

    const prioritySelect = (await screen.findByLabelText(
      "CPU priority for node.exe PID 3120",
    )) as HTMLSelectElement;
    expect(prioritySelect.value).toBe("normal");

    fireEvent.change(prioritySelect, { target: { value: "below_normal" } });

    await waitFor(() => {
      expect(mockCommands.setProcessPriority).toHaveBeenCalledWith(
        3120,
        "node.exe",
        "133800000000000002",
        "below_normal",
      );
      expect(screen.getByRole("alert")).toHaveTextContent(
        "Access denied while changing process priority",
      );
    });

    // Priority dropdown remains at the authoritative snapshot value ("normal"), not corrupted.
    expect(prioritySelect.value).toBe("normal");
  });

  it("rechecks file locks after toast undo when File Locks tab is active in uncontrolled mode", async () => {
    mockCommands.inspectFileLocks.mockResolvedValue({
      status: "ok",
      data: {
        queriedPaths: ["C:\\Dev\\held.db"],
        registeredFileCount: 1,
        discoveredFileCount: 1,
        truncated: false,
        reparseSkippedCount: 0,
        missingPaths: [],
        hasDirectoryInput: false,
        holders: [
          {
            pid: 3120,
            processName: "node.exe",
            displayName: "Node.js",
            exePath: "C:\\Program Files\\nodejs\\node.exe",
            commandLine: "node dev-server.js",
            creationTime: "133800000000000002",
            appType: "console",
            serviceName: null,
            protected: false,
            protectedReason: null,
            accessLimited: false,
            hasWindow: false,
            tamed: false,
          },
        ],
        capturedAt: "2026-12-10T12:00:00Z",
      },
    });
    mockCommands.undoAuditEntry.mockResolvedValue({
      status: "ok",
      data: {
        originalEntryId: "audit-tame-1",
        summary: "Removed Efficiency mode from node.exe (PID 3120).",
        undoEntry: {
          id: "audit-undo-1",
          timestamp: "2026-12-10T12:00:05Z",
          module: "processes",
          action: "audit.undo",
          target: "node.exe (PID 3120)",
          dryRun: false,
          outcome: "success",
          errorCode: null,
          undoHint: null,
          undoAction: null,
          undoesEntryId: "audit-tame-1",
        },
      },
    });

    // Uncontrolled mode (`activeTab` omitted): deep-link activates localTab = "locks".
    render(
      <ProcessesView
        status={runningStatus}
        onEnable={vi.fn()}
        initialQuery="lock:C%3A%5CDev%5Cheld.db"
      />,
    );

    await waitFor(() => {
      expect(screen.getByText("Node.js")).toBeInTheDocument();
    });
    expect(mockCommands.inspectFileLocks).toHaveBeenCalledTimes(1);

    fireEvent.click(
      screen.getByRole("button", {
        name: /Enable Efficiency mode for node\.exe PID 3120/i,
      }),
    );

    await waitFor(() => {
      expect(mockCommands.setProcessTamed).toHaveBeenCalledTimes(1);
    });

    act(() => {
      emitAuditLogUpdated({
        entry: {
          id: "audit-tame-1",
          timestamp: "2026-12-10T12:00:02Z",
          module: "processes",
          action: "process.tame",
          target: "node.exe (PID 3120)",
          dryRun: false,
          outcome: "success",
          errorCode: null,
          undoHint: "Untame node.exe (PID 3120)",
          undoAction: {
            kind: "untame_processes",
            targetName: "node.exe",
            targets: [
              {
                pid: 3120,
                processName: "node.exe",
                creationTime: "133800000000000002",
              },
            ],
          },
          undoesEntryId: null,
        },
      });
    });

    const undoButton = await screen.findByRole("button", { name: "Undo" });
    fireEvent.click(undoButton);

    await waitFor(() => {
      expect(mockCommands.undoAuditEntry).toHaveBeenCalledWith("audit-tame-1");
      expect(mockCommands.inspectFileLocks).toHaveBeenCalledTimes(2);
    });
  });

  it("renders terminate errors inside TerminateDialog and aggregates all ports for the same PID", async () => {
    const multiPortSnapshot: ProcessesSnapshot = {
      ...sampleSnapshot,
      ports: [
        {
          protocol: "tcp",
          localAddr: "127.0.0.1",
          localPort: 3000,
          pid: 4242,
          processName: "node.exe",
          exePath: "C:\\Program Files\\nodejs\\node.exe",
          creationTime: "100",
          state: "LISTEN",
          protected: false,
          protectedReason: null,
          accessLimited: false,
        },
        {
          protocol: "tcp",
          localAddr: "127.0.0.1",
          localPort: 9229,
          pid: 4242,
          processName: "node.exe",
          exePath: "C:\\Program Files\\nodejs\\node.exe",
          creationTime: "100",
          state: "LISTEN",
          protected: false,
          protectedReason: null,
          accessLimited: false,
        },
      ],
    };
    mockCommands.getProcessesSnapshot.mockResolvedValue({
      status: "ok",
      data: multiPortSnapshot,
    });
    mockCommands.terminateProcess.mockResolvedValueOnce({
      status: "error",
      error: {
        code: "permission_denied",
        category: "permission",
        message: "Access denied while terminating node.exe.",
        detail: null,
        recoverable: false,
      },
    });

    render(<ProcessesView status={runningStatus} onEnable={vi.fn()} />);
    await waitFor(() => {
      expect(screen.getByText(":3000")).toBeInTheDocument();
    });

    fireEvent.click(
      screen.getAllByRole("button", { name: "Terminate node.exe PID 4242" })[0]!,
    );
    const dialog = document.querySelector("dialog.caliber-dialog") as HTMLElement;
    expect(within(dialog).getByText("3000, 9229")).toBeInTheDocument();

    fireEvent.click(
      within(dialog).getByRole("button", { name: "Terminate Process" }),
    );
    await waitFor(() => {
      expect(within(dialog).getByRole("alert")).toHaveTextContent(
        "Access denied while terminating node.exe.",
      );
    });
    expect(screen.getAllByRole("alert")).toHaveLength(1);
  });

  it("keeps File Locks tab reachable on snapshot loadError and shows accessLimitedCount inline instead of Degraded banner", async () => {
    mockCommands.getProcessesSnapshot.mockResolvedValueOnce({
      status: "error",
      error: {
        code: "unavailable",
        category: "unavailable",
        message: "Snapshot scan failed.",
        detail: null,
        recoverable: true,
      },
    });

    render(<ProcessesView status={runningStatus} onEnable={vi.fn()} />);
    await waitFor(() => {
      expect(screen.getByText("Snapshot scan failed.")).toBeInTheDocument();
    });

    // Tab switcher stays visible and clickable even when Ports/Processes fails initial load.
    fireEvent.click(screen.getByRole("button", { name: "File Locks" }));
    expect(
      screen.getByText(/Inspect file or folder locks/i),
    ).toBeInTheDocument();

    // Switch back to Port Finder after Retry succeeds with accessLimitedCount > 0 -> inline summary, no Degraded banner.
    mockCommands.getProcessesSnapshot.mockResolvedValueOnce({
      status: "ok",
      data: { ...sampleSnapshot, accessLimitedCount: 7 },
    });
    fireEvent.click(screen.getByRole("button", { name: "Port Finder" }));
    fireEvent.click(screen.getByRole("button", { name: "Retry" }));
    await waitFor(() => {
      expect(screen.getByText("7")).toBeInTheDocument();
      expect(screen.getByText(/read-only/i)).toBeInTheDocument();
    });
    expect(screen.queryByText(/Degraded/i)).not.toBeInTheDocument();
  });

  it("exposes a keyboard-scrollable named region on the ProcessExplorer table", async () => {
    render(<ProcessesView status={runningStatus} onEnable={vi.fn()} />);
    await waitFor(() => {
      expect(screen.getByText(":3000")).toBeInTheDocument();
    });

    fireEvent.click(screen.getByRole("button", { name: "Processes" }));

    const table = screen.getByRole("table");
    const region = screen.getByRole("region", {
      name: /Active processes with PID, CPU usage/i,
    });
    expect(region).toHaveAttribute("tabindex", "0");
    expect(region).toContainElement(table);
  });

  it("sorts PortsTab columns with sticky header, aria-sort, status announcement, and WCAG 2.5.3 Terminate label", async () => {
    render(<ProcessesView status={runningStatus} onEnable={vi.fn()} />);
    await waitFor(() => {
      expect(screen.getByText(":3000")).toBeInTheDocument();
    });

    const table = screen.getByRole("table");
    const region = screen.getByRole("region", {
      name: /Active listening TCP and UDP ports/i,
    });
    expect(region).toHaveAttribute("tabindex", "0");
    expect(table.querySelector("thead")?.className).toContain("sticky");

    // Visible label matches accessible name ("Terminate ...") per WCAG 2.5.3.
    const termNodeBtn = screen.getByRole("button", {
      name: "Terminate node.exe PID 3120",
    });
    expect(termNodeBtn).toHaveTextContent("Terminate");
    expect(termNodeBtn).not.toHaveTextContent("Kill");

    // Default sort: Port ascending (:445 before :3000).
    const portHeader = screen.getByRole("columnheader", { name: "Port" });
    const pidHeader = screen.getByRole("columnheader", { name: "PID" });
    expect(portHeader).toHaveAttribute("aria-sort", "ascending");
    expect(pidHeader).not.toHaveAttribute("aria-sort");

    const rowPorts = () =>
      within(table)
        .getAllByText(/^:(445|3000)$/)
        .map((el) => el.textContent);
    expect(rowPorts()).toEqual([":445", ":3000"]);

    // Click Port again -> descending (:3000 before :445).
    fireEvent.click(within(portHeader).getByRole("button", { name: "Port" }));
    expect(portHeader).toHaveAttribute("aria-sort", "descending");
    expect(rowPorts()).toEqual([":3000", ":445"]);
    expect(screen.getByRole("status")).toHaveTextContent(
      "Sorted by Port, descending, 2 rows",
    );

    // Click Owner Process -> ascending (node.exe before System).
    const processHeader = screen.getByRole("columnheader", {
      name: "Owner Process",
    });
    fireEvent.click(
      within(processHeader).getByRole("button", { name: "Owner Process" }),
    );
    expect(portHeader).not.toHaveAttribute("aria-sort");
    expect(processHeader).toHaveAttribute("aria-sort", "ascending");
    expect(rowPorts()).toEqual([":3000", ":445"]);
  });

  it("pins the Actions column in all three tables so row actions stay reachable", async () => {
    mockCommands.pickLockTargetPath.mockResolvedValue({
      status: "ok",
      data: "C:\\Dev\\target",
    });
    mockCommands.inspectFileLocks.mockResolvedValue({
      status: "ok",
      data: {
        queriedPaths: ["C:\\Dev\\target"],
        registeredFileCount: 1,
        discoveredFileCount: 1,
        truncated: false,
        reparseSkippedCount: 0,
        missingPaths: [],
        hasDirectoryInput: false,
        holders: [
          {
            pid: 3120,
            processName: "node.exe",
            displayName: "Node.js",
            exePath: "C:\\Program Files\\nodejs\\node.exe",
            commandLine: null,
            creationTime: "133800000000000002",
            appType: "console",
            serviceName: null,
            protected: false,
            protectedReason: null,
            accessLimited: false,
            hasWindow: false,
            tamed: false,
          },
        ],
        capturedAt: "2026-12-07T14:00:00Z",
      },
    });
    render(<ProcessesView status={runningStatus} onEnable={vi.fn()} />);
    await waitFor(() => {
      expect(screen.getByText(":3000")).toBeInTheDocument();
    });

    const expectPinnedActions = () => {
      expect(screen.getByRole("columnheader", { name: "Actions" })).toHaveClass(
        "caliber-pinned-actions",
      );
      const terminateButtons = screen.getAllByRole("button", {
        name: /^Terminate /,
      });
      expect(terminateButtons.length).toBeGreaterThan(0);
      for (const button of terminateButtons) {
        expect(button.closest("td")).toHaveClass("caliber-pinned-actions");
      }
    };

    expectPinnedActions();
    fireEvent.click(screen.getByRole("button", { name: "Processes" }));
    expectPinnedActions();

    fireEvent.click(screen.getByRole("button", { name: "File Locks" }));
    fireEvent.click(screen.getByRole("button", { name: "Browse File" }));
    await waitFor(() => {
      expect(screen.getByText("Node.js")).toBeInTheDocument();
    });
    expectPinnedActions();
  });

  it("drops I/O before PID as the workspace narrows, but never the sorted column", async () => {
    render(<ProcessesView status={runningStatus} onEnable={vi.fn()} />);
    await waitFor(() => {
      expect(screen.getByText(":3000")).toBeInTheDocument();
    });
    fireEvent.click(screen.getByRole("button", { name: "Processes" }));

    const hideRule = (name: string): string | undefined => {
      const header = screen.getByRole<HTMLTableCellElement>("columnheader", {
        name,
      });
      const cell = screen
        .getByRole("button", { name: "Terminate Code.exe PID 1000" })
        .closest("tr")?.cells[header.cellIndex];
      const rule = (el: Element | undefined) =>
        Array.from(el?.classList ?? []).find((c) => c.endsWith(":hidden"));
      // Header and body must hide together or the columns fall out of line.
      expect(rule(cell)).toBe(rule(header));
      return rule(header);
    };

    expect(hideRule("I/O")).toBe("@max-[860px]:hidden");
    expect(hideRule("PID")).toBe("@max-[760px]:hidden");
    for (const name of ["Process", "CPU", "Memory", "Priority", "Actions"]) {
      expect(hideRule(name)).toBeUndefined();
    }

    fireEvent.click(screen.getByRole("button", { name: "I/O" }));
    expect(hideRule("I/O")).toBeUndefined();
    expect(hideRule("PID")).toBe("@max-[760px]:hidden");

    fireEvent.click(screen.getByRole("button", { name: "PID" }));
    expect(hideRule("I/O")).toBe("@max-[860px]:hidden");
    expect(hideRule("PID")).toBeUndefined();
  });

  it("drops PID in Port Finder as the workspace narrows, unless sorted by it", async () => {
    render(<ProcessesView status={runningStatus} onEnable={vi.fn()} />);
    await waitFor(() => {
      expect(screen.getByText(":3000")).toBeInTheDocument();
    });

    const pidHeader = screen.getByRole<HTMLTableCellElement>("columnheader", {
      name: "PID",
    });
    const pidCell = () =>
      screen
        .getByRole("button", { name: "Terminate node.exe PID 3120" })
        .closest("tr")?.cells[pidHeader.cellIndex];

    expect(pidHeader).toHaveClass("@max-[800px]:hidden");
    expect(pidCell()).toHaveClass("@max-[800px]:hidden");

    fireEvent.click(screen.getByRole("button", { name: "PID" }));
    expect(pidHeader).not.toHaveClass("@max-[800px]:hidden");
    expect(pidCell()).not.toHaveClass("@max-[800px]:hidden");
  });

  it("keeps badge details in the process name tooltip when badges do not fit", async () => {
    mockCommands.getProcessesSnapshot.mockResolvedValue({
      status: "ok",
      data: {
        ...sampleSnapshot,
        processes: sampleSnapshot.processes.map((proc) =>
          proc.pid === 3120
            ? { ...proc, tamed: true, listeningPorts: [3000, 3001, 3002, 3003] }
            : proc,
        ),
      },
    });
    render(<ProcessesView status={runningStatus} onEnable={vi.fn()} />);
    await waitFor(() => {
      expect(screen.getByText(":3000")).toBeInTheDocument();
    });
    expect(screen.getByText("System")).toHaveAttribute(
      "title",
      "System · Protected",
    );

    fireEvent.click(screen.getByRole("button", { name: "Processes" }));
    expect(screen.getByText("System")).toHaveAttribute(
      "title",
      "System · Protected · Port 445",
    );
    // Collapsed parent: only the child is tamed, which no other control on the row shows.
    expect(screen.getByText("Code.exe")).toHaveAttribute(
      "title",
      expect.stringMatching(/^Code\.exe · Efficiency 1\/\d+ · \d+ processes/),
    );

    fireEvent.click(screen.getByRole("button", { name: "Expand all" }));
    expect(screen.getByText("node.exe")).toHaveAttribute(
      "title",
      "node.exe · Efficiency · Ports 3000, 3001, 3002, 3003",
    );
  });
});
