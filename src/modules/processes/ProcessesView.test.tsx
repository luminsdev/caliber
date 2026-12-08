import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { ModuleStatus, ProcessesSnapshot } from "@/shared/ipc";

const mockCommands = vi.hoisted(() => ({
  getProcessesSnapshot: vi.fn(),
  terminateProcess: vi.fn(),
  setProcessPriority: vi.fn(),
  revealProcessFolder: vi.fn(),
}));

vi.mock("@/shared/ipc", () => ({
  commands: mockCommands,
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
      priority: null,
      protected: true,
      protectedReason: "Core Windows kernel process",
      accessLimited: true,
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
      priority: "normal",
      protected: false,
      protectedReason: null,
      accessLimited: false,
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
      priority: "normal",
      protected: false,
      protectedReason: null,
      accessLimited: false,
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
  capturedAt: "2026-12-07T14:00:00Z",
};

describe("ProcessesView", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mockCommands.getProcessesSnapshot.mockResolvedValue({
      status: "ok",
      data: sampleSnapshot,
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
        name: "Expand Code.exe (1 child processes)",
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

  it("surfaces structured IPC load error with retry action", async () => {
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

    render(<ProcessesView status={runningStatus} onEnable={vi.fn()} />);

    await waitFor(() => {
      expect(screen.getByText("IP Helper table unavailable")).toBeInTheDocument();
    });
  });
});
