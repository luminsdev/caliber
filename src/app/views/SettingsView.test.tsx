import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type {
  AppConfig,
  AuditLogUpdatedEvent,
  ModuleStatus,
  UpdateDownloadProgressEvent,
} from "@/shared/ipc";

const mockCommands = vi.hoisted(() => ({
  getLaunchAtSignIn: vi.fn(),
  setLaunchAtSignIn: vi.fn(),
  getSelfDiagnostics: vi.fn(),
  checkForUpdates: vi.fn(),
  openReleasePage: vi.fn(),
  downloadAndInstallUpdate: vi.fn(),
  cancelUpdateDownload: vi.fn(),
}));

let progressListener:
  | ((event: { payload: UpdateDownloadProgressEvent }) => void)
  | null = null;
const mockProgressUnlisten = vi.hoisted(() => vi.fn());

let auditListener:
  | ((event: { payload: AuditLogUpdatedEvent }) => void)
  | null = null;

const mockEvents = vi.hoisted(() => ({
  auditLogUpdatedEvent: {
    listen: vi.fn(
      async (cb: (event: { payload: AuditLogUpdatedEvent }) => void) => {
        auditListener = cb;
        return () => {};
      },
    ),
  },
  updateDownloadProgressEvent: {
    listen: vi.fn(
      async (cb: (event: { payload: UpdateDownloadProgressEvent }) => void) => {
        progressListener = cb;
        return mockProgressUnlisten;
      },
    ),
  },
}));

vi.mock("@/shared/ipc", () => ({
  commands: mockCommands,
  events: mockEvents,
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
    appVersion: "1.0.0",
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

beforeEach(() => {
  mockCommands.getLaunchAtSignIn.mockResolvedValue({
    status: "ok",
    data: "off",
  });
});

describe("SettingsView launch at sign-in", () => {
  const toggle = () =>
    screen.getByRole("switch", { name: "Start when you sign in to Windows" });

  beforeEach(() => {
    vi.clearAllMocks();
  });

  it("shows what Windows reports and changes it", async () => {
    mockCommands.setLaunchAtSignIn.mockResolvedValue({
      status: "ok",
      data: "on",
    });
    renderSettings();
    expect(toggle()).toBeDisabled();
    await waitFor(() => expect(toggle()).toBeEnabled());
    expect(toggle()).not.toBeChecked();

    fireEvent.click(toggle());
    await waitFor(() => expect(toggle()).toBeChecked());
    expect(mockCommands.setLaunchAtSignIn).toHaveBeenCalledWith(true);
  });

  it("follows changes made in Task Manager and by undo", async () => {
    mockCommands.getLaunchAtSignIn.mockResolvedValue({
      status: "ok",
      data: "on",
    });
    renderSettings();
    await waitFor(() => expect(toggle()).toBeChecked());

    mockCommands.getLaunchAtSignIn.mockResolvedValue({
      status: "ok",
      data: "off",
    });
    fireEvent.focus(window);
    await waitFor(() => expect(toggle()).not.toBeChecked());

    mockCommands.getLaunchAtSignIn.mockResolvedValue({
      status: "ok",
      data: "on",
    });
    act(() =>
      auditListener?.({
        payload: {
          entry: {
            id: "undo-1",
            timestamp: "2026-12-31T00:00:00Z",
            module: "shell",
            action: "sign_in.disable.undo",
            target: "Caliber starts at sign-in again.",
            dryRun: false,
            outcome: "success",
            errorCode: null,
            undoHint: null,
            undoAction: null,
            undoesEntryId: "entry-1",
          },
        },
      }),
    );
    await waitFor(() => expect(toggle()).toBeChecked());
  });

  it("offers to replace the entry of another copy", async () => {
    mockCommands.getLaunchAtSignIn.mockResolvedValue({
      status: "ok",
      data: "other_copy",
    });
    renderSettings();
    expect(
      await screen.findByText(/a copy of Caliber from another folder/),
    ).toBeInTheDocument();
    expect(toggle()).toBeEnabled();
    expect(toggle()).not.toBeChecked();
  });

  it("explains a change that Windows refused and shows the real state", async () => {
    mockCommands.setLaunchAtSignIn.mockResolvedValue({
      status: "error",
      error: {
        code: "unavailable",
        category: "unavailable",
        message: "Windows did not keep the change.",
        detail: null,
        recoverable: true,
      },
    });
    renderSettings();
    await waitFor(() => expect(toggle()).toBeEnabled());
    fireEvent.click(toggle());

    expect(await screen.findByRole("alert")).toHaveTextContent(
      "Windows did not keep the change.",
    );
    expect(toggle()).not.toBeChecked();
    fireEvent.click(
      screen.getByRole("button", { name: "Dismiss sign-in error" }),
    );
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  });

  it("clears a previous sign-in load error when a subsequent focus refresh succeeds", async () => {
    mockCommands.getLaunchAtSignIn
      .mockResolvedValueOnce({
        status: "error",
        error: {
          code: "unavailable",
          category: "unavailable",
          message: "Registry temporarily unavailable.",
          detail: null,
          recoverable: true,
        },
      })
      .mockResolvedValueOnce({
        status: "ok",
        data: "on",
      });

    renderSettings();

    expect(await screen.findByRole("alert")).toHaveTextContent(
      "Registry temporarily unavailable.",
    );

    fireEvent(window, new Event("focus"));

    await waitFor(() => {
      expect(screen.queryByRole("alert")).not.toBeInTheDocument();
      expect(toggle()).toBeEnabled();
      expect(toggle()).toBeChecked();
    });
  });
});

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
        appVersion="1.0.0"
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
      "About & Updates",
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
        appVersion="1.0.0"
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

describe("SettingsView About & Updates", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    progressListener = null;
    mockCommands.openReleasePage.mockResolvedValue({ status: "ok", data: null });
    mockCommands.cancelUpdateDownload.mockResolvedValue({
      status: "ok",
      data: null,
    });
  });

  it("never checks for updates automatically on mount and opens Releases page on click", async () => {
    renderSettings({ appVersion: "1.0.0" });

    expect(mockCommands.checkForUpdates).not.toHaveBeenCalled();
    expect(screen.getByText("v1.0.0")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Releases" }));
    await waitFor(() => {
      expect(mockCommands.openReleasePage).toHaveBeenCalledWith(null);
    });
  });

  it("renders up_to_date and ahead results inside a polite live region", async () => {
    mockCommands.checkForUpdates
      .mockResolvedValueOnce({
        status: "ok",
        data: {
          status: "up_to_date",
          currentVersion: "1.0.0",
          latestVersion: "1.0.0",
          releaseName: null,
          releaseUrl: "https://github.com/luminsdev/caliber/releases/tag/v1.0.0",
          publishedAt: "2026-12-19T00:00:00Z",
          checkedAt: "2026-12-19T12:00:00Z",
          installerName: null,
          installerSizeBytes: null,
          canInstallInApp: false,
        },
      })
      .mockResolvedValueOnce({
        status: "ok",
        data: {
          status: "ahead",
          currentVersion: "1.0.0",
          latestVersion: "0.9.9",
          releaseName: null,
          releaseUrl: "https://github.com/luminsdev/caliber/releases/tag/v0.9.9",
          publishedAt: null,
          checkedAt: "2026-12-19T12:05:00Z",
          installerName: null,
          installerSizeBytes: null,
          canInstallInApp: false,
        },
      });

    renderSettings();
    const checkBtn = screen.getByRole("button", { name: "Check for Updates" });

    fireEvent.click(checkBtn);
    await waitFor(() => {
      expect(screen.getByText("You're up to date")).toBeInTheDocument();
    });
    expect(screen.getByText("latest v1.0.0")).toBeInTheDocument();
    const liveRegion = screen.getByText("You're up to date").closest("[aria-live]");
    expect(liveRegion).toHaveAttribute("aria-live", "polite");
    expect(liveRegion).not.toHaveAttribute("role", "status");

    fireEvent.click(checkBtn);
    await waitFor(() => {
      expect(screen.getByText("Ahead of latest release")).toBeInTheDocument();
    });
    expect(screen.getByText("latest v0.9.9")).toBeInTheDocument();
  });

  it("renders update_available without signature as fallback Open Release Page", async () => {
    mockCommands.checkForUpdates.mockResolvedValueOnce({
      status: "ok",
      data: {
        status: "update_available",
        currentVersion: "1.0.0",
        latestVersion: "1.1.0",
        releaseName: "Manual Updates & Polish",
        releaseUrl: "https://github.com/luminsdev/caliber/releases/tag/v1.1.0",
        publishedAt: "2026-12-20T08:00:00Z",
        checkedAt: "2026-12-20T09:00:00Z",
        installerName: "Caliber_1.1.0_x64-setup.exe",
        installerSizeBytes: 12 * 1024 * 1024,
        canInstallInApp: false,
      },
    });

    renderSettings();
    fireEvent.click(screen.getByRole("button", { name: "Check for Updates" }));

    await waitFor(() => {
      expect(
        screen.getByText("Caliber v1.1.0 is available"),
      ).toBeInTheDocument();
    });
    expect(screen.getByText("Manual Updates & Polish")).toBeInTheDocument();
    expect(screen.getByText("SHA256SUMS.txt")).toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: "Download & Install" }),
    ).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Open Release Page" }));
    await waitFor(() => {
      expect(mockCommands.openReleasePage).toHaveBeenCalledWith(
        "https://github.com/luminsdev/caliber/releases/tag/v1.1.0",
      );
    });
  });

  it("streams download, verification, and install handoff for signed releases", async () => {
    mockCommands.checkForUpdates.mockResolvedValueOnce({
      status: "ok",
      data: {
        status: "update_available",
        currentVersion: "1.1.1",
        latestVersion: "1.2.0",
        releaseName: "Verified In-App Updates",
        releaseUrl: "https://github.com/luminsdev/caliber/releases/tag/v1.2.0",
        publishedAt: "2026-12-20T08:00:00Z",
        checkedAt: "2026-12-20T09:00:00Z",
        installerName: "Caliber_1.2.0_x64-setup.exe",
        installerSizeBytes: 10 * 1024 * 1024,
        canInstallInApp: true,
      },
    });

    let resolveInstall!: (value: { status: "ok"; data: "launched" }) => void;
    mockCommands.downloadAndInstallUpdate.mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          resolveInstall = resolve;
        }),
    );

    renderSettings({ appVersion: "1.1.1" });
    fireEvent.click(screen.getByRole("button", { name: "Check for Updates" }));

    await waitFor(() => {
      expect(
        screen.getByRole("button", { name: "Download & Install" }),
      ).toBeInTheDocument();
    });
    expect(screen.getByText("10 MB")).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "Release Page" }),
    ).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Download & Install" }));

    await waitFor(() => {
      expect(mockCommands.downloadAndInstallUpdate).toHaveBeenCalledWith(
        "1.2.0",
      );
    });
    expect(
      screen.getByRole("button", { name: "Check for Updates" }),
    ).toBeDisabled();

    act(() => {
      progressListener?.({
        payload: {
          progress: {
            version: "1.2.0",
            stage: "downloading",
            downloadedBytes: 5 * 1024 * 1024,
            totalBytes: 10 * 1024 * 1024,
          },
        },
      });
    });

    const bar = screen.getByRole("progressbar", {
      name: "Update download progress",
    });
    expect(bar).toHaveAttribute("aria-valuenow", "50");
    expect(screen.getByText(/5 MB \/ 10 MB \(50%\)/)).toBeInTheDocument();

    act(() => {
      progressListener?.({
        payload: {
          progress: {
            version: "1.2.0",
            stage: "verifying",
            downloadedBytes: 10 * 1024 * 1024,
            totalBytes: 10 * 1024 * 1024,
          },
        },
      });
    });
    expect(
      screen.getByText("Verifying Ed25519 signature..."),
    ).toBeInTheDocument();

    act(() => {
      resolveInstall({ status: "ok", data: "launched" });
    });

    await waitFor(() => {
      expect(
        screen.getByText(/Launching installer — Caliber will restart shortly/i),
      ).toBeInTheDocument();
    });
    expect(mockProgressUnlisten).toHaveBeenCalledTimes(1);
  });

  it("cancels an active update download cleanly without showing an error banner", async () => {
    mockCommands.checkForUpdates.mockResolvedValueOnce({
      status: "ok",
      data: {
        status: "update_available",
        currentVersion: "1.1.1",
        latestVersion: "1.2.0",
        releaseName: null,
        releaseUrl: "https://github.com/luminsdev/caliber/releases/tag/v1.2.0",
        publishedAt: null,
        checkedAt: "2026-12-20T09:00:00Z",
        installerName: "Caliber_1.2.0_x64-setup.exe",
        installerSizeBytes: 10 * 1024 * 1024,
        canInstallInApp: true,
      },
    });

    let resolveInstall!: (value: { status: "ok"; data: "cancelled" }) => void;
    mockCommands.downloadAndInstallUpdate.mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          resolveInstall = resolve;
        }),
    );

    renderSettings({ appVersion: "1.1.1" });
    fireEvent.click(screen.getByRole("button", { name: "Check for Updates" }));
    await waitFor(() => {
      expect(
        screen.getByRole("button", { name: "Download & Install" }),
      ).toBeInTheDocument();
    });

    fireEvent.click(screen.getByRole("button", { name: "Download & Install" }));
    await waitFor(() => {
      expect(screen.getByRole("button", { name: "Cancel" })).toBeInTheDocument();
    });

    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    expect(mockCommands.cancelUpdateDownload).toHaveBeenCalledTimes(1);

    act(() => {
      progressListener?.({
        payload: {
          progress: {
            version: "1.2.0",
            stage: "cancelled",
            downloadedBytes: 2 * 1024 * 1024,
            totalBytes: 10 * 1024 * 1024,
          },
        },
      });
    });
    expect(
      screen.queryByText(/Launching installer/i),
    ).not.toBeInTheDocument();

    act(() => {
      resolveInstall({ status: "ok", data: "cancelled" });
    });

    await waitFor(() => {
      expect(
        screen.getByText("Update download cancelled."),
      ).toBeInTheDocument();
    });
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "Download & Install" }),
    ).toBeEnabled();
  });

  it("surfaces signature verification errors while keeping retry and Release Page available", async () => {
    mockCommands.checkForUpdates.mockResolvedValueOnce({
      status: "ok",
      data: {
        status: "update_available",
        currentVersion: "1.1.1",
        latestVersion: "1.2.0",
        releaseName: null,
        releaseUrl: "https://github.com/luminsdev/caliber/releases/tag/v1.2.0",
        publishedAt: null,
        checkedAt: "2026-12-20T09:00:00Z",
        installerName: "Caliber_1.2.0_x64-setup.exe",
        installerSizeBytes: 10 * 1024 * 1024,
        canInstallInApp: true,
      },
    });
    mockCommands.downloadAndInstallUpdate.mockResolvedValueOnce({
      status: "error",
      error: {
        code: "unavailable",
        category: "unavailable",
        message:
          "Update signature verification failed. The downloaded installer was discarded.",
        detail: "InvalidSignature",
        recoverable: true,
      },
    });

    renderSettings({ appVersion: "1.1.1" });
    fireEvent.click(screen.getByRole("button", { name: "Check for Updates" }));
    await waitFor(() => {
      expect(
        screen.getByRole("button", { name: "Download & Install" }),
      ).toBeInTheDocument();
    });

    fireEvent.click(screen.getByRole("button", { name: "Download & Install" }));

    await waitFor(() => {
      expect(
        screen.getByText(/Update signature verification failed/i),
      ).toBeInTheDocument();
    });
    expect(
      screen.getByRole("button", { name: "Download & Install" }),
    ).toBeEnabled();
    expect(
      screen.getByRole("button", { name: "Release Page" }),
    ).toBeEnabled();
  });

  it("surfaces update check errors in a dismissible ErrorBanner", async () => {
    mockCommands.checkForUpdates.mockResolvedValueOnce({
      status: "error",
      error: {
        code: "unavailable",
        category: "unavailable",
        message: "GitHub API rate limit reached. Try again later.",
        detail: "http_status=429",
        recoverable: true,
      },
    });

    renderSettings();
    fireEvent.click(screen.getByRole("button", { name: "Check for Updates" }));

    await waitFor(() => {
      expect(
        screen.getByText(/GitHub API rate limit reached/i),
      ).toBeInTheDocument();
    });

    fireEvent.click(
      screen.getByRole("button", { name: "Dismiss update check error" }),
    );
    expect(
      screen.queryByText(/GitHub API rate limit reached/i),
    ).not.toBeInTheDocument();
  });

  it("surfaces openReleasePage failures in the update ErrorBanner", async () => {
    mockCommands.openReleasePage.mockResolvedValueOnce({
      status: "error",
      error: {
        code: "internal",
        category: "internal",
        message: "Failed to open the release page.",
        detail: "shell_execute_code=5",
        recoverable: false,
      },
    });

    renderSettings();
    fireEvent.click(screen.getByRole("button", { name: "Releases" }));

    await waitFor(() => {
      expect(
        screen.getByText(/Failed to open the release page/i),
      ).toBeInTheDocument();
    });
  });

  it("sets the interface size without touching the saved configuration", async () => {
    const onUpdateShellSettings = vi.fn();
    renderSettings({ onUpdateShellSettings });
    await waitFor(() =>
      expect(
        screen.getByRole("switch", { name: "Start when you sign in to Windows" }),
      ).toBeEnabled(),
    );
    const sizes = within(screen.getByRole("group", { name: "Interface Size" }));

    fireEvent.click(sizes.getByRole("button", { name: "125%" }));

    expect(sizes.getByRole("button", { pressed: true })).toHaveTextContent(
      "125%",
    );
    expect(onUpdateShellSettings).not.toHaveBeenCalled();
    fireEvent.click(sizes.getByRole("button", { name: "100%" }));
  });
});
