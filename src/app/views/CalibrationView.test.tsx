import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type {
  AppConfig,
  AppError,
  AuditEntry,
  CalibrationSnapshot,
  PowerSnapshot,
  SessionState,
} from "@/shared/ipc";

const mockCommands = vi.hoisted(() => ({
  getCalibrationSnapshot: vi.fn(),
  pickHygieneProjectRoot: vi.fn(),
  startKeepAwake: vi.fn(),
  undoAuditEntry: vi.fn(),
  getPowerState: vi.fn(),
  listAuditEntries: vi.fn(),
}));

vi.mock("@/shared/ipc", () => ({
  commands: mockCommands,
}));

import { CalibrationView, type CalibrationViewProps } from "./CalibrationView";

function makeConfig(overrides: Partial<AppConfig> = {}): AppConfig {
  return {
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
    ...overrides,
  };
}

function makeSnapshot(
  overrides: Partial<CalibrationSnapshot> = {},
): CalibrationSnapshot {
  return {
    capturedAt: "2026-12-15T14:00:00Z",
    isElevated: false,
    hotkeyStatus: { state: "registered", shortcut: "Alt+Space" },
    monitorEnabled: true,
    sensorsEnabled: true,
    nvmlDetected: true,
    hwinfoShm: "connected",
    fpsEnabled: false,
    rtssShm: "not_running",
    inPerfLogUsers: true,
    presentmonAvailable: true,
    hygieneEnabled: true,
    projectScanRoots: [],
    powerEnabled: true,
    ...overrides,
  };
}

function makePowerSnapshot(keepAwakeActive = false): PowerSnapshot {
  return {
    keepAwake: {
      active: keepAwakeActive,
      mode: keepAwakeActive ? "timed" : "off",
      keepDisplayOn: false,
      durationMinutes: keepAwakeActive ? 15 : null,
      startedAt: keepAwakeActive ? "2026-12-15T14:01:00Z" : null,
      expiresAt: keepAwakeActive ? "2026-12-15T14:16:00Z" : null,
    },
    plans: [],
    activePlanGuid: null,
    previousPlanGuid: null,
    previousPlanName: null,
    modernStandbyLimited: false,
    plansError: null,
    smartIdle: {
      config: {
        enabled: false,
        idleMinutes: 15,
        maxCpuPercent: 10,
        maxNetKbps: 50,
        action: "display_off",
      },
      phase: { state: "disabled" },
      lastIdleSeconds: null,
      lastCpuPercent: null,
      lastNetKbps: null,
    },
    battery: {
      availability: "not_present",
      powerSource: "ac",
      chargeState: "unknown",
      chargePercent: null,
      powerMw: null,
      estimatedRuntimeSeconds: null,
      designedCapacityMwh: null,
      fullChargedCapacityMwh: null,
      currentCapacityMwh: null,
      healthPercent: null,
      wearPercent: null,
      cycleCount: null,
      voltageMv: null,
      batteryCount: 0,
      capacityRelative: false,
      degradedReason: null,
    },
    sleepLock: {
      available: true,
      systemLock: "clear",
      displayLock: "clear",
      awayModeExternal: false,
      hasExternalLock: false,
      unavailableReason: null,
    },
  };
}

const idleSession: SessionState = {
  status: "idle",
  mode: null,
  startedAt: null,
  knobs: [],
  notice: null,
};

function renderCalibration(overrides: Partial<CalibrationViewProps> = {}) {
  const onUpdatePaletteShortcut = vi.fn().mockResolvedValue(true);
  const onUpdateHygieneConfig = vi
    .fn()
    .mockImplementation(async (next) => makeConfig({ hygiene: next }));
  const onToggleModule = vi.fn().mockResolvedValue(undefined);
  const onToggleWindow = vi.fn();
  const onSetDismissed = vi.fn().mockResolvedValue(undefined);
  const onNavigate = vi.fn();

  const props: CalibrationViewProps = {
    config: makeConfig(),
    hotkeyStatus: { state: "registered", shortcut: "Alt+Space" },
    hotkeyError: null,
    session: idleSession,
    auditEntries: [],
    savingHotkey: false,
    busyModules: new Set(),
    onUpdatePaletteShortcut,
    onDismissHotkeyError: vi.fn(),
    onUpdateHygieneConfig,
    onToggleModule,
    onToggleWindow,
    onSetDismissed,
    onNavigate,
    ...overrides,
  };

  const view = render(<CalibrationView {...props} />);
  return {
    ...view,
    props,
    onUpdatePaletteShortcut,
    onDismissHotkeyError: vi.fn(),
    onUpdateHygieneConfig,
    onToggleModule,
    onToggleWindow,
    onSetDismissed,
    onNavigate,
  };
}

function createDeferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((res) => {
    resolve = res;
  });
  return { promise, resolve };
}

describe("CalibrationView", () => {
  beforeEach(() => {
    vi.resetAllMocks();
    mockCommands.getCalibrationSnapshot.mockResolvedValue({
      status: "ok",
      data: makeSnapshot(),
    });
    mockCommands.getPowerState.mockResolvedValue({
      status: "ok",
      data: makePowerSnapshot(false),
    });
    mockCommands.pickHygieneProjectRoot.mockResolvedValue({
      status: "ok",
      data: null,
    });
    mockCommands.startKeepAwake.mockResolvedValue({
      status: "ok",
      data: makePowerSnapshot(true),
    });
    mockCommands.listAuditEntries.mockResolvedValue({
      status: "ok",
      data: [],
    });
    mockCommands.undoAuditEntry.mockResolvedValue({
      status: "ok",
      data: {
        originalEntryId: "audit-1",
        summary: "Stopped Keep Awake.",
        alreadyUndone: false,
      },
    });
  });

  it("renders_loading_skeleton_then_ready_checklist_with_readiness_count", async () => {
    const deferred = createDeferred<
      { status: "ok"; data: CalibrationSnapshot }
    >();
    mockCommands.getCalibrationSnapshot.mockReturnValueOnce(deferred.promise);

    renderCalibration();

    expect(
      screen.getByRole("heading", { level: 1, name: "System Calibration" }),
    ).toBeInTheDocument();
    expect(screen.getByLabelText("Checking system calibration")).toBeInTheDocument();

    deferred.resolve({
      status: "ok",
      data: makeSnapshot({
        isElevated: false,
        hwinfoShm: "connected",
        inPerfLogUsers: true,
        presentmonAvailable: true,
      }),
    });

    await waitFor(() => {
      expect(screen.getByText("4/5 ready")).toBeInTheDocument();
    });
    expect(screen.getByText("Security Posture")).toBeInTheDocument();
    expect(screen.getByText("Command Palette Shortcut")).toBeInTheDocument();
    expect(
      screen.getByText("Optional Hardware Sensors (HWiNFO64)"),
    ).toBeInTheDocument();
    expect(screen.getByText("Optional Game FPS Tracking")).toBeInTheDocument();
    expect(
      screen.getByText(/Hygiene Project Folders/i),
    ).toBeInTheDocument();
  });

  it("renders_error_banner_with_retry_on_probe_failure", async () => {
    const err: AppError = {
      code: "internal",
      category: "internal",
      message: "Calibration probe timed out.",
      detail: null,
      recoverable: true,
    };
    mockCommands.getCalibrationSnapshot
      .mockResolvedValueOnce({ status: "error", error: err })
      .mockResolvedValueOnce({ status: "ok", data: makeSnapshot() });

    renderCalibration();

    await waitFor(() => {
      expect(screen.getByText("Calibration probe timed out.")).toBeInTheDocument();
    });

    fireEvent.click(screen.getByRole("button", { name: "Retry" }));

    await waitFor(() => {
      expect(screen.getByText("Security Posture")).toBeInTheDocument();
    });
    expect(mockCommands.getCalibrationSnapshot).toHaveBeenCalledTimes(2);
  });

  it("ignores_stale_recheck_response_when_newer_probe_finishes_first", async () => {
    mockCommands.getCalibrationSnapshot.mockResolvedValueOnce({
      status: "ok",
      data: makeSnapshot({ hwinfoShm: "not_running" }),
    });

    renderCalibration();

    await waitFor(() => {
      expect(screen.getByText("Security Posture")).toBeInTheDocument();
    });

    const firstRecheck = createDeferred<
      { status: "ok"; data: CalibrationSnapshot }
    >();
    const secondRecheck = createDeferred<
      { status: "ok"; data: CalibrationSnapshot }
    >();
    mockCommands.getCalibrationSnapshot
      .mockReturnValueOnce(firstRecheck.promise)
      .mockReturnValueOnce(secondRecheck.promise);

    const recheckButton = screen.getByRole("button", { name: "Re-check" });
    fireEvent.click(recheckButton);
    fireEvent.click(recheckButton);

    // Newer probe resolves first with HWiNFO connected.
    secondRecheck.resolve({
      status: "ok",
      data: makeSnapshot({ hwinfoShm: "connected" }),
    });

    await waitFor(() => {
      expect(
        screen.getByText(/Connected to HWiNFO64 read-only shared memory/i),
      ).toBeInTheDocument();
    });

    // Older probe resolves late with offline state — must NOT overwrite newer connected state.
    firstRecheck.resolve({
      status: "ok",
      data: makeSnapshot({ hwinfoShm: "not_running" }),
    });

    await waitFor(() => {
      expect(
        screen.getByText(/Connected to HWiNFO64 read-only shared memory/i),
      ).toBeInTheDocument();
    });
  });

  it("tailors_sensor_guidance_for_amd_or_intel_gpu_without_nvml_and_uses_zero_win32_jargon", async () => {
    mockCommands.getCalibrationSnapshot.mockResolvedValueOnce({
      status: "ok",
      data: makeSnapshot({
        nvmlDetected: false,
        hwinfoShm: "not_running",
        rtssShm: "not_running",
        inPerfLogUsers: false,
      }),
    });

    const { container } = renderCalibration();

    await waitFor(() => {
      expect(
        screen.getByText(/AMD Radeon \/ Intel GPU metrics/i),
      ).toBeInTheDocument();
    });

    const bodyText = container.textContent ?? "";
    for (const forbidden of [
      "OpenProcessToken",
      "TokenElevation",
      "S-1-5-32-559",
      "CheckTokenMembership",
      "Rstrtmgr",
      "CreateWellKnownSid",
      "ERROR_ACCESS_DENIED",
    ]) {
      expect(bodyText).not.toContain(forbidden);
    }
  });

  it("rebinds_hotkey_from_conflict_state_via_preset_pill", async () => {
    const { onUpdatePaletteShortcut } = renderCalibration({
      hotkeyStatus: {
        state: "conflict",
        shortcut: "Alt+Space",
        reason: "Already claimed by PowerToys Run.",
      },
    });

    await waitFor(() => {
      expect(
        screen.getByText(/Already claimed by PowerToys Run/i),
      ).toBeInTheDocument();
    });

    fireEvent.click(screen.getByRole("button", { name: "Ctrl+Alt+Space" }));

    await waitFor(() => {
      expect(onUpdatePaletteShortcut).toHaveBeenCalledWith("Ctrl+Alt+Space");
    });
  });

  it("copies_performance_log_users_command_for_non_admin_fps", async () => {
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, "clipboard", {
      value: { writeText },
      configurable: true,
    });

    mockCommands.getCalibrationSnapshot.mockResolvedValueOnce({
      status: "ok",
      data: makeSnapshot({
        rtssShm: "not_running",
        inPerfLogUsers: false,
        presentmonAvailable: true,
      }),
    });

    renderCalibration();

    await waitFor(() => {
      expect(
        screen.getByRole("button", { name: "Copy Command" }),
      ).toBeInTheDocument();
    });

    fireEvent.click(screen.getByRole("button", { name: "Copy Command" }));

    await waitFor(() => {
      expect(writeText).toHaveBeenCalledWith(
        'net localgroup "Performance Log Users" "%USERNAME%" /add',
      );
    });
  });

  it("adds_hygiene_root_via_folder_picker_ignores_cancel_and_rejects_case_duplicates", async () => {
    const { onUpdateHygieneConfig, rerender, props } = renderCalibration();

    await waitFor(() => {
      expect(
        screen.getByRole("button", { name: "Browse Folder" }),
      ).toBeInTheDocument();
    });

    // Cancelled picker returns null -> silent no-op.
    mockCommands.pickHygieneProjectRoot.mockResolvedValueOnce({
      status: "ok",
      data: null,
    });
    fireEvent.click(screen.getByRole("button", { name: "Browse Folder" }));
    await waitFor(() => {
      expect(mockCommands.pickHygieneProjectRoot).toHaveBeenCalledTimes(1);
    });
    expect(onUpdateHygieneConfig).not.toHaveBeenCalled();

    // Valid folder persists through onUpdateHygieneConfig.
    mockCommands.pickHygieneProjectRoot.mockResolvedValueOnce({
      status: "ok",
      data: "D:\\Repos",
    });
    fireEvent.click(screen.getByRole("button", { name: "Browse Folder" }));
    await waitFor(() => {
      expect(onUpdateHygieneConfig).toHaveBeenCalledWith(
        expect.objectContaining({
          projectScanRoots: ["D:\\Repos"],
        }),
      );
    });

    // Re-render with saved root and verify case/slash duplicate is rejected inline without IPC.
    const configWithRoot = makeConfig({
      hygiene: {
        ...props.config.hygiene,
        projectScanRoots: ["D:\\Repos"],
      },
    });
    rerender(<CalibrationView {...props} config={configWithRoot} />);

    const input = screen.getByLabelText("Add project folder path");
    fireEvent.change(input, { target: { value: "d:/repos/" } });
    fireEvent.click(screen.getByRole("button", { name: "Add" }));

    expect(
      screen.getByText(/already in your project scan roots/i),
    ).toBeInTheDocument();
    expect(onUpdateHygieneConfig).toHaveBeenCalledTimes(1);

    // 20-root cap is enforced inline without IPC.
    const twentyRoots = Array.from({ length: 20 }, (_, i) => `C:\\Repo${i}`);
    rerender(
      <CalibrationView
        {...props}
        config={makeConfig({
          hygiene: {
            ...props.config.hygiene,
            projectScanRoots: twentyRoots,
          },
        })}
      />,
    );
    fireEvent.change(screen.getByLabelText("Add project folder path"), {
      target: { value: "D:\\ExtraRepo" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Add" }));
    expect(screen.getByText(/up to 20 project folders/i)).toBeInTheDocument();
    expect(onUpdateHygieneConfig).toHaveBeenCalledTimes(1);
  });

  it("runs_live_observe_act_undo_tryout_and_guards_disabled_power_or_active_session", async () => {
    const keepAwakeEntry: AuditEntry = {
      id: "audit-ka-1",
      timestamp: "2026-12-15T14:02:00Z",
      module: "power",
      action: "keep_awake.start",
      target: "15m · system awake",
      dryRun: false,
      outcome: "success",
      undoHint: "Stop Keep Awake",
      undoAction: { kind: "stop_keep_awake" },
      undoesEntryId: null,
      errorCode: null,
    };

    mockCommands.listAuditEntries.mockResolvedValueOnce({
      status: "ok",
      data: [keepAwakeEntry],
    });

    const { onNavigate, rerender, props, onToggleModule } = renderCalibration();

    await waitFor(() => {
      expect(
        screen.getByRole("button", { name: "Try Keep Awake (15m)" }),
      ).toBeInTheDocument();
    });

    fireEvent.click(
      screen.getByRole("button", { name: "Try Keep Awake (15m)" }),
    );

    await waitFor(() => {
      expect(mockCommands.startKeepAwake).toHaveBeenCalledWith(15, true);
    });
    await waitFor(() => {
      expect(
        screen.getByRole("button", { name: "Undo Action" }),
      ).toBeInTheDocument();
    });

    fireEvent.click(screen.getByRole("button", { name: "Undo Action" }));

    await waitFor(() => {
      expect(mockCommands.undoAuditEntry).toHaveBeenCalledWith("audit-ka-1");
    });
    await waitFor(() => {
      expect(screen.getByText(/Reverted cleanly/i)).toBeInTheDocument();
    });

    fireEvent.click(screen.getByRole("button", { name: "View Audit Log" }));
    expect(onNavigate).toHaveBeenCalledWith("audit");

    // Active Session Mode guardrail prevents clobbering session state.
    rerender(
      <CalibrationView
        {...props}
        session={{
          status: "active",
          mode: "focus",
          startedAt: "2026-12-15T14:05:00Z",
          knobs: [],
          notice: null,
        }}
      />,
    );
    expect(
      screen.getByText(/Session Mode is currently active/i),
    ).toBeInTheDocument();

    // Disabled Power module shows Zero-Cost notice + Enable Power button without auto-starting.
    rerender(
      <CalibrationView
        {...props}
        config={makeConfig({
          modules: {
            monitor: true,
            power: false,
            processes: true,
            hygiene: true,
          },
        })}
      />,
    );
    const enablePowerBtn = screen.getByRole("button", { name: "Enable Power" });
    expect(enablePowerBtn).toBeInTheDocument();
    fireEvent.click(enablePowerBtn);
    expect(onToggleModule).toHaveBeenCalledWith("power", true);
  });

  it("transitions_tryout_to_verified_when_reverted_externally_via_audit_log", async () => {
    const keepAwakeEntry: AuditEntry = {
      id: "audit-ka-ext",
      timestamp: "2026-12-15T14:02:00Z",
      module: "power",
      action: "keep_awake.start",
      target: "15m · display awake",
      dryRun: false,
      outcome: "success",
      undoHint: "Stop Keep Awake",
      undoAction: { kind: "stop_keep_awake" },
      undoesEntryId: null,
      errorCode: null,
    };

    mockCommands.listAuditEntries.mockResolvedValueOnce({
      status: "ok",
      data: [keepAwakeEntry],
    });

    const { rerender, props } = renderCalibration();

    await waitFor(() => {
      expect(
        screen.getByRole("button", { name: "Try Keep Awake (15m)" }),
      ).toBeInTheDocument();
    });

    fireEvent.click(
      screen.getByRole("button", { name: "Try Keep Awake (15m)" }),
    );
    await waitFor(() => {
      expect(
        screen.getByRole("button", { name: "Undo Action" }),
      ).toBeInTheDocument();
    });

    rerender(
      <CalibrationView
        {...props}
        auditEntries={[
          {
            ...keepAwakeEntry,
            id: "audit-ka-ext-undo",
            action: "keep_awake.start.undo",
            undoAction: null,
            undoesEntryId: "audit-ka-ext",
          },
          keepAwakeEntry,
        ]}
      />,
    );

    expect(screen.getByText(/Reverted cleanly/i)).toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: "Undo Action" }),
    ).not.toBeInTheDocument();
  });

  it("orders core workflow before optional integrations and collapses shortcut presets when registered", async () => {
    const { container } = renderCalibration();

    await waitFor(() => {
      expect(screen.getByText("Security Posture")).toBeInTheDocument();
    });

    const headings = Array.from(container.querySelectorAll("ol h2")).map((el) =>
      el.textContent?.trim(),
    );
    expect(headings).toEqual([
      "Security Posture",
      "Command Palette Shortcut",
      "Hygiene Project Folders & Reversible Control Check",
      "Optional Hardware Sensors (HWiNFO64)",
      "Optional Game FPS Tracking",
    ]);

    // When hotkey is registered cleanly, presets stay tucked behind "Change shortcut".
    expect(
      screen.queryByRole("button", { name: "Ctrl+Alt+Space" }),
    ).not.toBeInTheDocument();
    const changeBtn = screen.getByRole("button", { name: "Change shortcut" });
    expect(changeBtn).toHaveAttribute("aria-expanded", "false");

    fireEvent.click(changeBtn);
    expect(
      screen.getByRole("button", { name: "Ctrl+Alt+Space" }),
    ).toBeInTheDocument();
  });

  it("uses shimmer skeleton classes instead of animate-pulse while loading", () => {
    const deferred = createDeferred<
      { status: "ok"; data: CalibrationSnapshot }
    >();
    mockCommands.getCalibrationSnapshot.mockReturnValueOnce(deferred.promise);

    const { container } = renderCalibration();
    expect(container.querySelectorAll(".caliber-skeleton").length).toBeGreaterThan(
      0,
    );
    expect(container.querySelector(".animate-pulse")).toBeNull();
  });
});
