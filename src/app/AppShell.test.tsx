import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { AppBootstrap, AuditEntry } from "@/shared/ipc";

const mockCommands = vi.hoisted(() => ({
  getAppBootstrap: vi.fn(),
  setModuleEnabled: vi.fn(),
  updateShellSettings: vi.fn(),
  updatePaletteShortcut: vi.fn(),
  listAuditEntries: vi.fn(),
  toggleWindow: vi.fn(),
}));

const mockEvents = vi.hoisted(() => ({
  moduleHealthEvent: { listen: vi.fn().mockResolvedValue(() => {}) },
  auditLogUpdatedEvent: { listen: vi.fn().mockResolvedValue(() => {}) },
  configUpdatedEvent: { listen: vi.fn().mockResolvedValue(() => {}) },
  hotkeyStatusUpdatedEvent: { listen: vi.fn().mockResolvedValue(() => {}) },
  mainNavigateEvent: { listen: vi.fn().mockResolvedValue(() => {}) },
}));

vi.mock("@/shared/ipc", () => ({
  commands: mockCommands,
  events: mockEvents,
}));

import { AppShell } from "./AppShell";

const baseBootstrap: AppBootstrap = {
  appVersion: "0.1.0",
  config: {
    schemaVersion: 3,
    theme: "dark",
    startMinimized: false,
    paletteShortcut: "Alt+Space",
    modules: {
      monitor: true,
      power: true,
      processes: true,
      hygiene: true,
    },
    power: {
      keepDisplayOn: true,
      smartIdle: {
        enabled: false,
        idleMinutes: 15,
        maxCpuPercent: 10,
        maxNetKbps: 50,
        action: "display_off",
      },
    },
    hygiene: {
      projectScanRoots: [],
      staleDays: 14,
    },
  },
  configNotice: {
    code: "config_corrupt",
    message: "Restored defaults after corrupt config.",
    backupPath: "C:\\Users\\Test\\AppData\\Roaming\\Caliber\\config.json.corrupt.2026",
  },
  modules: [
    {
      id: "monitor",
      name: "Monitor",
      enabled: true,
      health: { state: "degraded", reason: "Scheduled for M3" },
    },
    {
      id: "power",
      name: "Power",
      enabled: true,
      health: { state: "running" },
    },
    {
      id: "processes",
      name: "Processes",
      enabled: true,
      health: { state: "degraded", reason: "Scheduled for M2" },
    },
    {
      id: "hygiene",
      name: "Hygiene",
      enabled: false,
      health: { state: "disabled" },
    },
  ],
  hotkeyStatus: { state: "registered", shortcut: "Alt+Space" },
};

describe("AppShell", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mockCommands.getAppBootstrap.mockResolvedValue({
      status: "ok",
      data: baseBootstrap,
    });
    mockCommands.listAuditEntries.mockResolvedValue({
      status: "ok",
      data: [] satisfies AuditEntry[],
    });
  });

  it("renders bootstrap view, config recovery notice, and keyboard navigation to Settings", async () => {
    render(<AppShell />);

    await waitFor(() => {
      expect(
        screen.getByRole("heading", { name: "Hardware & FPS Monitor" }),
      ).toBeInTheDocument();
    });

    expect(screen.getByText("Configuration Recovered")).toBeInTheDocument();

    fireEvent.keyDown(window, { key: "6", ctrlKey: true });
    expect(
      screen.getByRole("heading", { name: "Settings" }),
    ).toBeInTheDocument();

    mockCommands.setModuleEnabled.mockResolvedValueOnce({
      status: "ok",
      data: {
        id: "hygiene",
        name: "Hygiene",
        enabled: true,
        health: { state: "degraded", reason: "Scheduled for M2" },
      },
    });

    const hygieneSwitch = screen.getByRole("switch", {
      name: "Toggle Hygiene module",
    });
    expect(hygieneSwitch).toHaveAttribute("aria-checked", "false");
    fireEvent.click(hygieneSwitch);

    await waitFor(() => {
      expect(mockCommands.setModuleEnabled).toHaveBeenCalledWith(
        "hygiene",
        true,
      );
    });
  });

  it("renders empty and populated Audit Log states", async () => {
    render(<AppShell />);
    await waitFor(() => {
      expect(
        screen.getByRole("heading", { name: "Hardware & FPS Monitor" }),
      ).toBeInTheDocument();
    });

    fireEvent.click(screen.getByRole("button", { name: /Audit Log/i }));
    expect(screen.getByText("No recorded actions yet")).toBeInTheDocument();

    mockCommands.listAuditEntries.mockResolvedValueOnce({
      status: "ok",
      data: [
        {
          id: "1",
          timestamp: "2026-12-07T12:00:00Z",
          module: "shell",
          action: "module.disable",
          target: "hygiene",
          dryRun: false,
          outcome: "success",
          undoHint: "Enable Hygiene in Settings",
          errorCode: null,
        },
      ],
    });

    fireEvent.click(screen.getByRole("button", { name: "Refresh" }));
    await waitFor(() => {
      expect(screen.getByText("module.disable")).toBeInTheDocument();
    });

    fireEvent.change(screen.getByLabelText("Filter audit entries"), {
      target: { value: "nonexistent" },
    });
    expect(screen.getByText("No matching audit entries")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Clear filters" }));
    expect(screen.getByText("module.disable")).toBeInTheDocument();
  });

  it("supports titlebar command palette trigger, sidebar collapse, and theme segmented control", async () => {
    mockCommands.toggleWindow.mockResolvedValue({ status: "ok", data: true });
    mockCommands.updateShellSettings.mockResolvedValue({
      status: "ok",
      data: { ...baseBootstrap.config, theme: "light" },
    });

    render(<AppShell />);
    await waitFor(() => {
      expect(
        screen.getByRole("heading", { name: "Hardware & FPS Monitor" }),
      ).toBeInTheDocument();
    });

    fireEvent.click(
      screen.getByRole("button", { name: "Open Command Palette" }),
    );
    expect(mockCommands.toggleWindow).toHaveBeenCalledWith("palette");

    const collapseBtn = screen.getByRole("button", { name: "Collapse sidebar" });
    fireEvent.click(collapseBtn);
    expect(
      screen.getByRole("button", { name: "Expand sidebar" }),
    ).toBeInTheDocument();

    fireEvent.keyDown(window, { key: "6", ctrlKey: true });
    fireEvent.click(screen.getByRole("button", { name: "Light" }));
    await waitFor(() => {
      expect(mockCommands.updateShellSettings).toHaveBeenCalledWith(
        "light",
        false,
      );
    });

    mockCommands.updatePaletteShortcut.mockResolvedValueOnce({
      status: "ok",
      data: { state: "registered", shortcut: "Ctrl+Alt+Space" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Ctrl+Alt+Space" }));
    await waitFor(() => {
      expect(mockCommands.updatePaletteShortcut).toHaveBeenCalledWith(
        "Ctrl+Alt+Space",
      );
    });
  });
});
