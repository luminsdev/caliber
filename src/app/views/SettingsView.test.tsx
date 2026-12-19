import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { AppConfig, ModuleStatus } from "@/shared/ipc";

const mockCommands = vi.hoisted(() => ({
  getSelfDiagnostics: vi.fn(),
}));

vi.mock("@/shared/ipc", () => ({
  commands: mockCommands,
}));

import { SettingsView, type SettingsViewProps } from "./SettingsView";

const baseConfig: AppConfig = {
  schemaVersion: 7,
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
    tempMinAgeHours: 24,
    radarThresholdMb: 250,
    radarExtraRoots: [],
  },
  monitor: {
    sampleIntervalMs: 1000,
    sensorsEnabled: true,
    acpiThermalFallback: true,
    fpsEnabled: false,
    prometheusEnabled: false,
    prometheusPort: 9464,
  },
  sessions: {
    focus: { tameApps: [] },
    game: { tameApps: [] },
    battery: { tameApps: [] },
    present: { tameApps: [] },
  },
  calibration: {
    dismissed: false,
  },
};

const baseModules: ModuleStatus[] = [
  { id: "monitor", name: "Monitor", enabled: true, health: { state: "running" } },
  { id: "power", name: "Power", enabled: true, health: { state: "running" } },
  {
    id: "processes",
    name: "Processes",
    enabled: true,
    health: { state: "running" },
  },
  { id: "hygiene", name: "Hygiene", enabled: true, health: { state: "running" } },
];

function renderSettings(overrides: Partial<SettingsViewProps> = {}) {
  const onUpdateSessionProfiles = vi.fn().mockResolvedValue(undefined);
  const onOpenCalibration = vi.fn();
  const props: SettingsViewProps = {
    config: baseConfig,
    modules: baseModules,
    hotkeyStatus: { state: "registered", shortcut: "Alt+Space" },
    hotkeyError: null,
    systemScheme: "dark",
    busyModules: new Set(),
    savingSettings: false,
    savingMonitorSettings: false,
    savingHotkey: false,
    savingSessionProfiles: false,
    onToggleModule: vi.fn(),
    onUpdateShellSettings: vi.fn(),
    onUpdateMonitorConfig: vi.fn().mockResolvedValue(undefined),
    onUpdatePaletteShortcut: vi.fn().mockResolvedValue(true),
    onDismissHotkeyError: vi.fn(),
    onUpdateSessionProfiles,
    onToggleWindow: vi.fn(),
    onOpenCalibration,
    ...overrides,
  };
  return {
    ...render(<SettingsView {...props} />),
    onUpdateSessionProfiles: props.onUpdateSessionProfiles,
    onOpenCalibration: props.onOpenCalibration,
  };
}

describe("SettingsView Session Modes", () => {
  beforeEach(() => {
    vi.clearAllMocks();
  });

  it("adds and removes per-mode Efficiency mode apps and validates invalid path input", async () => {
    const { onUpdateSessionProfiles, rerender } = renderSettings();

    expect(
      screen.getByRole("heading", { name: "Session Modes" }),
    ).toBeInTheDocument();
    expect(
      screen.getByText(/No background apps configured for Focus mode/i),
    ).toBeInTheDocument();

    const input = screen.getByLabelText("Add background app for Focus mode");

    // Path separators must be rejected with inline guidance and zero IPC call.
    fireEvent.change(input, { target: { value: "C:\\bad.exe" } });
    fireEvent.click(screen.getByRole("button", { name: "Add App" }));
    expect(screen.getByRole("alert")).toHaveTextContent(/process name only/i);
    expect(onUpdateSessionProfiles).not.toHaveBeenCalled();

    // Valid app name saves cleanly.
    fireEvent.change(input, { target: { value: "discord" } });
    fireEvent.click(screen.getByRole("button", { name: "Add App" }));
    await waitFor(() => {
      expect(onUpdateSessionProfiles).toHaveBeenCalledWith({
        focus: { tameApps: ["discord"] },
        game: { tameApps: [] },
        battery: { tameApps: [] },
        present: { tameApps: [] },
      });
    });

    // Re-render with saved discord chip and remove it.
    rerender(
      <SettingsView
        config={{
          ...baseConfig,
          sessions: {
            ...baseConfig.sessions,
            focus: { tameApps: ["discord"] },
          },
        }}
        modules={baseModules}
        hotkeyStatus={{ state: "registered", shortcut: "Alt+Space" }}
        hotkeyError={null}
        systemScheme="dark"
        busyModules={new Set()}
        savingSettings={false}
        savingMonitorSettings={false}
        savingHotkey={false}
        savingSessionProfiles={false}
        onToggleModule={vi.fn()}
        onUpdateShellSettings={vi.fn()}
        onUpdateMonitorConfig={vi.fn().mockResolvedValue(undefined)}
        onUpdatePaletteShortcut={vi.fn().mockResolvedValue(true)}
        onDismissHotkeyError={vi.fn()}
        onUpdateSessionProfiles={onUpdateSessionProfiles}
        onToggleWindow={vi.fn()}
        onOpenCalibration={vi.fn()}
      />,
    );

    fireEvent.click(
      screen.getByRole("button", { name: "Remove discord from Focus mode" }),
    );
    await waitFor(() => {
      expect(onUpdateSessionProfiles).toHaveBeenLastCalledWith({
        focus: { tameApps: [] },
        game: { tameApps: [] },
        battery: { tameApps: [] },
        present: { tameApps: [] },
      });
    });
  });

  it("displays a calm inline note when Processes module is disabled", () => {
    renderSettings({
      config: {
        ...baseConfig,
        modules: { ...baseConfig.modules, processes: false },
      },
      modules: baseModules.map((m) =>
        m.id === "processes"
          ? { ...m, enabled: false, health: { state: "disabled" } }
          : m,
      ),
    });

    expect(
      screen.getByText(
        /Processes module is disabled — Efficiency mode rules will be skipped until enabled\./i,
      ),
    ).toBeInTheDocument();
  });

  it("triggers_onOpenCalibration_from_system_calibration_row", () => {
    const { onOpenCalibration } = renderSettings();
    fireEvent.click(screen.getByRole("button", { name: "Open Calibration" }));
    expect(onOpenCalibration).toHaveBeenCalledTimes(1);
  });

  it("supports hotkey key-capture recorder, Win display, inline error, and retry registration", async () => {
    const onUpdatePaletteShortcut = vi.fn().mockResolvedValue(true);
    const onDismissHotkeyError = vi.fn();
    renderSettings({
      config: { ...baseConfig, paletteShortcut: "Ctrl+Super+K" },
      hotkeyStatus: {
        state: "conflict",
        shortcut: "Ctrl+Super+K",
        reason: "Already in use by another app.",
      },
      hotkeyError: {
        code: "shortcut_invalid",
        category: "user",
        message: "Unsupported shortcut syntax",
        detail: null,
        recoverable: true,
      },
      onUpdatePaletteShortcut,
      onDismissHotkeyError,
    });

    expect(screen.getAllByText(/Ctrl\+Win\+K/).length).toBeGreaterThan(0);
    expect(
      screen.getByText(/Unsupported shortcut syntax/i),
    ).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Retry Registration" }));
    expect(onUpdatePaletteShortcut).toHaveBeenCalledWith("Ctrl+Super+K");

    fireEvent.click(screen.getByRole("button", { name: "Record" }));
    expect(
      screen.getByRole("button", { name: "Listening... (Esc)" }),
    ).toHaveAttribute("aria-pressed", "true");

    // Bare key displays inline validation message and stays listening.
    fireEvent.keyDown(window, { key: "k", code: "KeyK" });
    expect(
      screen.getByText(/Include at least one modifier key/i),
    ).toBeInTheDocument();

    // Valid chord captures, displays Win, and calls onUpdatePaletteShortcut immediately.
    fireEvent.keyDown(window, {
      key: " ",
      code: "Space",
      ctrlKey: true,
      metaKey: true,
    });
    await waitFor(() => {
      expect(onUpdatePaletteShortcut).toHaveBeenCalledWith("Ctrl+Win+Space");
    });
  });

  it("displays legacy Super shortcut as Win initially without rewriting manual input or conflict prose", () => {
    renderSettings({
      config: { ...baseConfig, paletteShortcut: "Ctrl+Super+K" },
      hotkeyStatus: {
        state: "conflict",
        shortcut: "Ctrl+Super+K",
        reason: "Already reserved by Meta Super tool.",
      },
    });

    const shortcutInput = screen.getByLabelText(
      "Custom Command Palette global shortcut",
    );
    expect(shortcutInput).toHaveValue("Ctrl+Win+K");
    expect(
      screen.getByText(/Already reserved by Meta Super tool\./),
    ).toBeInTheDocument();

    fireEvent.change(shortcutInput, { target: { value: "Super+K" } });
    expect(shortcutInput).toHaveValue("Super+K");
  });

  it("orders user-facing sections ahead of modules/diagnostics and discloses Prometheus Port and Self-Footprint panels on demand", async () => {
    mockCommands.getSelfDiagnostics.mockResolvedValueOnce({
      status: "ok",
      data: {
        capturedAt: "2026-12-18T10:15:00Z",
        rustBudgetBytes: 52_428_800,
        hostMemoryBytes: 25_165_824,
        webviewMemoryBytes: 85_983_232,
        childMemoryBytes: 0,
        totalMemoryBytes: 111_149_056,
        processes: [
          {
            pid: 4242,
            name: "caliber.exe",
            role: "caliber_host",
            memoryBytes: 25_165_824,
            cpuUsagePercent: 0.4,
          },
        ],
      },
    });

    const { rerender } = renderSettings();

    const sectionHeadings = screen
      .getAllByRole("heading", { level: 2 })
      .map((el) => el.textContent?.trim());
    expect(sectionHeadings).toEqual([
      "Appearance & Startup",
      "Auxiliary Windows & Global Hotkey",
      "Modules",
      "Session Modes",
      "Monitor & Exporter",
      "Self-Footprint Diagnostics",
    ]);

    // Prometheus Port is hidden while Local Prometheus Exporter is disabled.
    expect(screen.queryByLabelText("Prometheus Port")).not.toBeInTheDocument();

    // Self-Footprint Diagnostics starts collapsed until toggled or Refresh is clicked.
    const diagToggle = screen.getByRole("button", {
      name: "Self-Footprint Diagnostics",
    });
    expect(diagToggle).toHaveAttribute("aria-expanded", "false");
    expect(
      screen.queryByText(/Click Refresh to measure Caliber host working set/i),
    ).not.toBeInTheDocument();

    fireEvent.click(diagToggle);
    expect(diagToggle).toHaveAttribute("aria-expanded", "true");
    expect(
      screen.getByText(/Click Refresh to measure Caliber host working set/i),
    ).toBeInTheDocument();

    // Enabling Prometheus discloses Prometheus Port.
    rerender(
      <SettingsView
        config={{
          ...baseConfig,
          monitor: { ...baseConfig.monitor, prometheusEnabled: true },
        }}
        modules={baseModules}
        hotkeyStatus={{ state: "registered", shortcut: "Alt+Space" }}
        hotkeyError={null}
        systemScheme="dark"
        busyModules={new Set()}
        savingSettings={false}
        savingMonitorSettings={false}
        savingHotkey={false}
        savingSessionProfiles={false}
        onToggleModule={vi.fn()}
        onUpdateShellSettings={vi.fn()}
        onUpdateMonitorConfig={vi.fn().mockResolvedValue(undefined)}
        onUpdatePaletteShortcut={vi.fn().mockResolvedValue(true)}
        onDismissHotkeyError={vi.fn()}
        onUpdateSessionProfiles={vi.fn().mockResolvedValue(undefined)}
        onToggleWindow={vi.fn()}
        onOpenCalibration={vi.fn()}
      />,
    );
    expect(screen.getByLabelText("Prometheus Port")).toBeInTheDocument();

    // Clicking Refresh fetches diagnostics and renders a local <time> element.
    fireEvent.click(screen.getByRole("button", { name: "Refresh" }));
    await waitFor(() => {
      expect(screen.getByText("caliber.exe")).toBeInTheDocument();
    });
    const timeEl = document.querySelector(
      'time[datetime="2026-12-18T10:15:00Z"]',
    );
    expect(timeEl).not.toBeNull();
    expect(timeEl).toHaveAttribute("title", "2026-12-18T10:15:00Z");
  });
});
