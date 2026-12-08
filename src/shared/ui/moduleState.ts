import type { AppError, ModuleStatus } from "@/shared/ipc";
import type { UiState } from "./ModuleStateView";
import type { HealthTone } from "./StatusDot";

export interface ModuleHealthBadge {
  tone: HealthTone;
  label: string;
}

export interface ResolveModuleUiStateOptions {
  loading?: boolean;
  hasData?: boolean;
  loadError?: AppError | null;
  degradedReason?: string | null;
  empty?: boolean;
}

export interface ResolvedModuleUiState {
  state: UiState;
  isActive: boolean;
  isDisabled: boolean;
  degradedReason: string | undefined;
  error: AppError | null;
}

export function isModuleStatusActive(status: ModuleStatus): boolean {
  return (
    status.enabled &&
    status.health.state !== "disabled" &&
    status.health.state !== "error"
  );
}

export function resolveModuleHealthBadge(
  status: ModuleStatus,
  options?: { disabledLabel?: string },
): ModuleHealthBadge {
  if (status.health.state === "error") {
    return { tone: "error", label: "Error" };
  }
  if (!status.enabled || status.health.state === "disabled") {
    return {
      tone: "disabled",
      label: options?.disabledLabel ?? "Disabled",
    };
  }
  if (status.health.state === "running") {
    return { tone: "running", label: "Running" };
  }
  return { tone: "degraded", label: "Degraded" };
}

export function resolveModuleUiState(
  status: ModuleStatus,
  opts: ResolveModuleUiStateOptions = {},
): ResolvedModuleUiState {
  const isActive = isModuleStatusActive(status);

  // Check health error before !status.enabled so a failed module.stop() error
  // is never masked as "Disabled · Zero Cost".
  if (status.health.state === "error") {
    return {
      state: "error",
      isActive: false,
      isDisabled: false,
      degradedReason: undefined,
      error: {
        code: status.health.code,
        category: "internal",
        message: status.health.message,
        detail: null,
        recoverable: true,
      },
    };
  }

  if (!status.enabled || status.health.state === "disabled") {
    return {
      state: "empty",
      isActive: false,
      isDisabled: true,
      degradedReason: undefined,
      error: null,
    };
  }

  const hasData = opts.hasData ?? false;
  if (opts.loading && !hasData) {
    return {
      state: "loading",
      isActive,
      isDisabled: false,
      degradedReason: undefined,
      error: null,
    };
  }

  if (opts.loadError && !hasData) {
    return {
      state: "error",
      isActive,
      isDisabled: false,
      degradedReason: undefined,
      error: opts.loadError,
    };
  }

  if (status.health.state === "degraded") {
    return {
      state: "degraded",
      isActive,
      isDisabled: false,
      degradedReason: status.health.reason,
      error: null,
    };
  }

  const extraDegraded = opts.degradedReason?.trim() || undefined;
  if (extraDegraded) {
    return {
      state: "degraded",
      isActive,
      isDisabled: false,
      degradedReason: extraDegraded,
      error: null,
    };
  }

  if (opts.empty) {
    return {
      state: "empty",
      isActive,
      isDisabled: false,
      degradedReason: undefined,
      error: null,
    };
  }

  return {
    state: "ready",
    isActive,
    isDisabled: false,
    degradedReason: undefined,
    error: null,
  };
}

export interface ResolveModuleStateActionOptions {
  enableLabel: string;
  onEnable: () => void;
  onRetry?: () => void;
}

export interface ModuleStateAction {
  actionLabel?: string;
  onAction?: () => void;
}

export function resolveModuleStateAction(
  status: ModuleStatus,
  resolvedUi: ResolvedModuleUiState,
  opts: ResolveModuleStateActionOptions,
): ModuleStateAction {
  if (resolvedUi.isDisabled) {
    return {
      actionLabel: opts.enableLabel,
      onAction: opts.onEnable,
    };
  }

  if (resolvedUi.state === "error") {
    if (resolvedUi.isActive) {
      if (opts.onRetry) {
        return {
          actionLabel: "Retry",
          onAction: opts.onRetry,
        };
      }
      return {};
    }

    if (
      status.health.state === "error" &&
      (!status.enabled ||
        status.health.code === "module_start_failed" ||
        status.health.code === "module_stop_failed")
    ) {
      return {
        actionLabel: "Retry Enable",
        onAction: opts.onEnable,
      };
    }
  }

  return {};
}
