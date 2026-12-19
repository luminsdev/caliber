import { useCallback, useEffect, useRef, useState } from "react";
import {
  commands,
  events,
  type AppBootstrap,
  type AppConfig,
  type AppError,
  type HygieneConfig,
  type ModuleId,
  type ModuleStatus,
  type MonitorConfig,
  type ThemeMode,
  type WindowLabel,
} from "@/shared/ipc";
import { useTauriEvent } from "@/shared/hooks/useTauriEvent";

export interface UseShellBootstrapOptions {
  onActionError: (error: AppError | null) => void;
}

export interface UseShellBootstrapResult {
  bootstrap: AppBootstrap | null;
  bootError: AppError | null;
  loadingBoot: boolean;
  busyModules: ReadonlySet<ModuleId>;
  savingSettings: boolean;
  savingMonitorSettings: boolean;
  savingHotkey: boolean;
  hotkeyError: AppError | null;
  loadBootstrap: () => Promise<void>;
  toggleModule: (module: ModuleId, enabled: boolean) => Promise<void>;
  updateShellSettings: (
    theme: ThemeMode,
    startMinimized: boolean,
  ) => Promise<void>;
  updateMonitorConfig: (next: MonitorConfig) => Promise<void>;
  updateHygieneConfig: (next: HygieneConfig) => Promise<AppConfig | null>;
  setCalibrationDismissed: (dismissed: boolean) => Promise<void>;
  toggleWindow: (label: WindowLabel) => Promise<void>;
  updatePaletteShortcut: (shortcut: string) => Promise<boolean>;
  clearHotkeyError: () => void;
  applyConfigUpdate: (config: AppConfig) => void;
}

interface PendingBootOverlay {
  config?: AppBootstrap["config"];
  hotkeyStatus?: AppBootstrap["hotkeyStatus"];
  moduleHealth?: Partial<Record<ModuleId, ModuleStatus["health"]>>;
}

export function useShellBootstrap({
  onActionError,
}: UseShellBootstrapOptions): UseShellBootstrapResult {
  const [bootstrap, setBootstrap] = useState<AppBootstrap | null>(null);
  const [bootError, setBootError] = useState<AppError | null>(null);
  const [loadingBoot, setLoadingBoot] = useState(true);
  const [busyModules, setBusyModules] = useState<ReadonlySet<ModuleId>>(
    () => new Set(),
  );
  const [savingSettings, setSavingSettings] = useState(false);
  const [savingMonitorSettings, setSavingMonitorSettings] = useState(false);
  const [savingHotkey, setSavingHotkey] = useState(false);
  const [hotkeyError, setHotkeyError] = useState<AppError | null>(null);

  const mountedRef = useRef(true);
  const busyModulesRef = useRef<Set<ModuleId>>(new Set());
  const bootLoadSeqRef = useRef(0);
  const bootInFlightRef = useRef(false);
  const pendingBootOverlayRef = useRef<PendingBootOverlay>({});
  const onActionErrorRef = useRef(onActionError);

  useEffect(() => {
    onActionErrorRef.current = onActionError;
  }, [onActionError]);

  const mergePendingBootOverlay = (data: AppBootstrap): AppBootstrap => {
    const overlay = pendingBootOverlayRef.current;
    const nextConfig = overlay.config ?? data.config;
    const nextHotkey = overlay.hotkeyStatus ?? data.hotkeyStatus;
    const healthOverrides = overlay.moduleHealth;
    const nextModules =
      overlay.config || healthOverrides
        ? data.modules.map((mod) => {
            const override = healthOverrides?.[mod.id];
            return {
              ...mod,
              enabled: nextConfig.modules[mod.id],
              health: override ?? mod.health,
            };
          })
        : data.modules;
    return {
      ...data,
      config: nextConfig,
      hotkeyStatus: nextHotkey,
      modules: nextModules,
    };
  };

  const loadBootstrap = async () => {
    const seq = ++bootLoadSeqRef.current;
    if (!bootInFlightRef.current) {
      pendingBootOverlayRef.current = {};
    }
    bootInFlightRef.current = true;
    setLoadingBoot(true);
    setBootError(null);
    try {
      const result = await commands.getAppBootstrap();
      if (!mountedRef.current || seq !== bootLoadSeqRef.current) return;
      if (result.status === "ok") {
        setBootstrap(mergePendingBootOverlay(result.data));
        setBootError(null);
      } else {
        setBootError(result.error);
      }
    } finally {
      if (mountedRef.current && seq === bootLoadSeqRef.current) {
        pendingBootOverlayRef.current = {};
        bootInFlightRef.current = false;
        setLoadingBoot(false);
      }
    }
  };

  useEffect(() => {
    mountedRef.current = true;
    let cancelled = false;
    const bootSeq = ++bootLoadSeqRef.current;
    if (!bootInFlightRef.current) {
      pendingBootOverlayRef.current = {};
    }
    bootInFlightRef.current = true;

    const hydrate = async () => {
      try {
        const bootResult = await commands.getAppBootstrap();
        if (cancelled) return;

        if (bootSeq === bootLoadSeqRef.current) {
          if (bootResult.status === "ok") {
            setBootstrap(mergePendingBootOverlay(bootResult.data));
            setBootError(null);
          } else {
            setBootError(bootResult.error);
          }
          setLoadingBoot(false);
        }
      } finally {
        if (!cancelled && bootSeq === bootLoadSeqRef.current) {
          pendingBootOverlayRef.current = {};
          bootInFlightRef.current = false;
        }
      }
    };

    void hydrate();
    return () => {
      cancelled = true;
      mountedRef.current = false;
      if (bootSeq === bootLoadSeqRef.current) {
        bootLoadSeqRef.current += 1;
        pendingBootOverlayRef.current = {};
        bootInFlightRef.current = false;
      }
    };
  }, []);

  useTauriEvent(events.moduleHealthEvent, (payload) => {
    if (bootInFlightRef.current) {
      pendingBootOverlayRef.current = {
        ...pendingBootOverlayRef.current,
        moduleHealth: {
          ...pendingBootOverlayRef.current.moduleHealth,
          [payload.module]: payload.health,
        },
      };
    }
    setBootstrap((prev) => {
      if (!prev) return prev;
      return {
        ...prev,
        modules: prev.modules.map((mod) =>
          mod.id === payload.module ? { ...mod, health: payload.health } : mod,
        ),
      };
    });
  });

  useTauriEvent(events.configUpdatedEvent, (payload) => {
    if (bootInFlightRef.current) {
      pendingBootOverlayRef.current = {
        ...pendingBootOverlayRef.current,
        config: payload.config,
      };
    }
    setBootstrap((prev) =>
      prev
        ? {
            ...prev,
            config: payload.config,
            modules: prev.modules.map((mod) => ({
              ...mod,
              enabled: payload.config.modules[mod.id],
            })),
          }
        : prev,
    );
  });

  useTauriEvent(events.hotkeyStatusUpdatedEvent, (payload) => {
    if (bootInFlightRef.current) {
      pendingBootOverlayRef.current = {
        ...pendingBootOverlayRef.current,
        hotkeyStatus: payload.status,
      };
    }
    if (payload.status.state !== "conflict") {
      setHotkeyError(null);
    }
    setBootstrap((prev) =>
      prev ? { ...prev, hotkeyStatus: payload.status } : prev,
    );
  });

  const toggleModule = async (module: ModuleId, enabled: boolean) => {
    if (busyModulesRef.current.has(module)) return;
    busyModulesRef.current.add(module);
    setBusyModules(new Set(busyModulesRef.current));
    onActionErrorRef.current(null);
    try {
      const result = await commands.setModuleEnabled(module, enabled);
      if (!mountedRef.current) return;
      if (result.status === "ok") {
        setBootstrap((prev) => {
          if (!prev) return prev;
          return {
            ...prev,
            config: {
              ...prev.config,
              modules: { ...prev.config.modules, [module]: enabled },
            },
            modules: prev.modules.map((m) =>
              m.id === module ? result.data : m,
            ),
          };
        });
      } else {
        onActionErrorRef.current(result.error);
      }
    } finally {
      busyModulesRef.current.delete(module);
      if (mountedRef.current) {
        setBusyModules(new Set(busyModulesRef.current));
      }
    }
  };

  const updateShellSettings = async (
    theme: ThemeMode,
    startMinimized: boolean,
  ) => {
    setSavingSettings(true);
    onActionErrorRef.current(null);
    try {
      const result = await commands.updateShellSettings(theme, startMinimized);
      if (!mountedRef.current) return;
      if (result.status === "ok") {
        setBootstrap((prev) =>
          prev ? { ...prev, config: result.data } : prev,
        );
      } else {
        onActionErrorRef.current(result.error);
      }
    } finally {
      if (mountedRef.current) {
        setSavingSettings(false);
      }
    }
  };

  const updateMonitorConfig = async (next: MonitorConfig) => {
    setSavingMonitorSettings(true);
    onActionErrorRef.current(null);
    try {
      const result = await commands.updateMonitorConfig(next);
      if (!mountedRef.current) return;
      if (result.status === "ok") {
        setBootstrap((prev) =>
          prev ? { ...prev, config: result.data } : prev,
        );
      } else {
        onActionErrorRef.current(result.error);
      }
    } finally {
      if (mountedRef.current) {
        setSavingMonitorSettings(false);
      }
    }
  };

  const updateHygieneConfig = async (
    next: HygieneConfig,
  ): Promise<AppConfig | null> => {
    onActionErrorRef.current(null);
    const result = await commands.updateHygieneConfig(next);
    if (!mountedRef.current) return null;
    if (result.status === "ok") {
      setBootstrap((prev) =>
        prev ? { ...prev, config: result.data } : prev,
      );
      return result.data;
    }
    onActionErrorRef.current(result.error);
    return null;
  };

  const setCalibrationDismissed = async (dismissed: boolean) => {
    onActionErrorRef.current(null);
    const result = await commands.setCalibrationDismissed(dismissed);
    if (!mountedRef.current) return;
    if (result.status === "ok") {
      setBootstrap((prev) =>
        prev ? { ...prev, config: result.data } : prev,
      );
    } else {
      onActionErrorRef.current(result.error);
    }
  };

  const toggleWindow = async (label: WindowLabel) => {
    onActionErrorRef.current(null);
    const result = await commands.toggleWindow(label);
    if (!mountedRef.current) return;
    if (result.status === "error") {
      onActionErrorRef.current(result.error);
    }
  };

  const clearHotkeyError = useCallback(() => {
    setHotkeyError(null);
  }, []);

  const updatePaletteShortcut = async (shortcut: string): Promise<boolean> => {
    setSavingHotkey(true);
    setHotkeyError(null);
    try {
      const result = await commands.updatePaletteShortcut(shortcut);
      if (!mountedRef.current) return false;
      if (result.status === "ok") {
        setBootstrap((prev) =>
          prev
            ? {
                ...prev,
                hotkeyStatus: result.data,
                config: {
                  ...prev.config,
                  paletteShortcut:
                    result.data.state === "registered"
                      ? result.data.shortcut
                      : result.data.state === "disabled"
                        ? ""
                        : prev.config.paletteShortcut,
                },
              }
            : prev,
        );
        return result.data.state !== "conflict";
      }
      setHotkeyError(result.error);
      return false;
    } finally {
      if (mountedRef.current) {
        setSavingHotkey(false);
      }
    }
  };

  const applyConfigUpdate = useCallback((config: AppConfig) => {
    setBootstrap((prev) =>
      prev
        ? {
            ...prev,
            config,
            modules: prev.modules.map((mod) => ({
              ...mod,
              enabled: config.modules[mod.id],
            })),
          }
        : prev,
    );
  }, []);

  return {
    bootstrap,
    bootError,
    loadingBoot,
    busyModules,
    savingSettings,
    savingMonitorSettings,
    savingHotkey,
    hotkeyError,
    loadBootstrap,
    toggleModule,
    updateShellSettings,
    updateMonitorConfig,
    updateHygieneConfig,
    setCalibrationDismissed,
    toggleWindow,
    updatePaletteShortcut,
    clearHotkeyError,
    applyConfigUpdate,
  };
}
