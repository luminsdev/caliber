import { describe, expect, it, vi } from "vitest";
import type { ModuleStatus } from "@/shared/ipc";
import {
  resolveModuleHealthBadge,
  resolveModuleStateAction,
  resolveModuleUiState,
} from "./moduleState";

describe("resolveModuleUiState", () => {
  it("prioritizes health error over !enabled so failed stop() is never masked as Disabled", () => {
    const failedStopStatus: ModuleStatus = {
      id: "power",
      name: "Power",
      enabled: false,
      health: {
        state: "error",
        code: "module_stop_failed",
        message: "Failed to release Keep Awake lock",
      },
    };

    const resolved = resolveModuleUiState(failedStopStatus);
    expect(resolved.state).toBe("error");
    expect(resolved.isDisabled).toBe(false);
    expect(resolved.isActive).toBe(false);
    expect(resolved.error?.code).toBe("module_stop_failed");
    expect(resolved.error?.message).toBe("Failed to release Keep Awake lock");

    const badge = resolveModuleHealthBadge(failedStopStatus, {
      disabledLabel: "Disabled · Zero Cost",
    });
    expect(badge).toEqual({ tone: "error", label: "Error" });
  });

  it("resolves disabled, loading, loadError, degraded, and ready states cleanly", () => {
    const disabled: ModuleStatus = {
      id: "hygiene",
      name: "Hygiene",
      enabled: false,
      health: { state: "disabled" },
    };
    expect(resolveModuleUiState(disabled)).toMatchObject({
      state: "empty",
      isDisabled: true,
      isActive: false,
    });

    const running: ModuleStatus = {
      id: "processes",
      name: "Processes",
      enabled: true,
      health: { state: "running" },
    };
    expect(
      resolveModuleUiState(running, { loading: true, hasData: false }).state,
    ).toBe("loading");
    expect(
      resolveModuleUiState(running, { loading: true, hasData: true }).state,
    ).toBe("ready");

    expect(
      resolveModuleUiState(running, {
        degradedReason: "2 elevated processes are read-only",
      }),
    ).toMatchObject({
      state: "degraded",
      degradedReason: "2 elevated processes are read-only",
    });

    const degraded: ModuleStatus = {
      id: "monitor",
      name: "Monitor",
      enabled: true,
      health: { state: "degraded", reason: "HWiNFO offline" },
    };
    expect(
      resolveModuleUiState(degraded, { degradedReason: "Secondary reason" }),
    ).toMatchObject({
      state: "degraded",
      degradedReason: "HWiNFO offline",
    });
  });

  it("gates Retry strictly on active errors and routes lifecycle health errors to Retry Enable", () => {
    const onEnable = vi.fn();
    const onRetry = vi.fn();

    const activeErrorStatus: ModuleStatus = {
      id: "power",
      name: "Power",
      enabled: true,
      health: { state: "running" },
    };
    const activeErrorUi = resolveModuleUiState(activeErrorStatus, {
      loadError: {
        code: "power_api_failed",
        category: "unavailable",
        message: "API unavailable",
        detail: null,
        recoverable: true,
      },
    });
    expect(
      resolveModuleStateAction(activeErrorStatus, activeErrorUi, {
        enableLabel: "Enable Power",
        onEnable,
        onRetry,
      }),
    ).toEqual({ actionLabel: "Retry", onAction: onRetry });

    const startFailedStatus: ModuleStatus = {
      id: "power",
      name: "Power",
      enabled: true,
      health: {
        state: "error",
        code: "module_start_failed",
        message: "Failed to start Power",
      },
    };
    expect(
      resolveModuleStateAction(
        startFailedStatus,
        resolveModuleUiState(startFailedStatus),
        { enableLabel: "Enable Power", onEnable, onRetry },
      ),
    ).toEqual({ actionLabel: "Retry Enable", onAction: onEnable });

    const stopFailedStatus: ModuleStatus = {
      id: "monitor",
      name: "Monitor",
      enabled: false,
      health: {
        state: "error",
        code: "module_stop_failed",
        message: "Failed to stop Monitor",
      },
    };
    expect(
      resolveModuleStateAction(
        stopFailedStatus,
        resolveModuleUiState(stopFailedStatus),
        { enableLabel: "Enable Monitor", onEnable },
      ),
    ).toEqual({ actionLabel: "Retry Enable", onAction: onEnable });

    const unknownActiveFlagError: ModuleStatus = {
      id: "processes",
      name: "Processes",
      enabled: true,
      health: {
        state: "error",
        code: "internal",
        message: "Unexpected runtime crash",
      },
    };
    expect(
      resolveModuleStateAction(
        unknownActiveFlagError,
        resolveModuleUiState(unknownActiveFlagError),
        { enableLabel: "Enable Processes", onEnable, onRetry },
      ),
    ).toEqual({});
  });
});
