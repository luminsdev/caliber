import { useEffect, useRef, useState } from "react";
import {
  ChevronDown,
  ChevronRight,
  FolderOpen,
  FolderPlus,
  X,
} from "lucide-react";
import { commands, type HygieneConfig } from "@/shared/ipc";

const STALE_DAYS_MIN = 1;
const STALE_DAYS_MAX = 365;
const TEMP_AGE_MIN = 0;
const TEMP_AGE_MAX = 168;
const RADAR_THRESHOLD_MIN = 50;
const RADAR_THRESHOLD_MAX = 10_000;
const PROJECT_SCAN_ROOTS_MAX = 20;
const RADAR_EXTRA_ROOTS_MAX = 10;

function normalizeScanRootKey(raw: string): string {
  const unified = raw.trim().replace(/\\/g, "/");
  const prefix = unified.startsWith("//") ? "//" : "";
  const body = unified
    .slice(prefix.length)
    .replace(/\/+/g, "/")
    .replace(/\/+$/, "");
  return `${prefix}${body}`.toLowerCase();
}

function parseAndClampInt(
  raw: string,
  fallback: number,
  min: number,
  max: number,
): number {
  const trimmed = raw.trim();
  if (!trimmed) return fallback;
  const parsed = Number(trimmed);
  if (!Number.isFinite(parsed)) return fallback;
  return Math.max(min, Math.min(max, Math.round(parsed)));
}

export interface ScannerSettingsPanelProps {
  config: HygieneConfig;
  savingConfig: boolean;
  onSaveConfig: (config: HygieneConfig) => Promise<boolean>;
  onProjectRootAdded?: () => void;
  onProjectRootsEmptied?: () => void;
}

export function ScannerSettingsPanel({
  config,
  savingConfig,
  onSaveConfig,
  onProjectRootAdded,
  onProjectRootsEmptied,
}: ScannerSettingsPanelProps) {
  const [expanded, setExpanded] = useState(false);

  const [newProjectRoot, setNewProjectRoot] = useState("");
  const [projectRootNotice, setProjectRootNotice] = useState<string | null>(
    null,
  );

  const [newRadarRoot, setNewRadarRoot] = useState("");
  const [radarRootNotice, setRadarRootNotice] = useState<string | null>(null);
  const [pickingTarget, setPickingTarget] = useState<"project" | "radar" | null>(
    null,
  );
  const mountedRef = useRef(true);
  const configRef = useRef(config);

  useEffect(() => {
    configRef.current = config;
  }, [config]);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const [staleDaysDraft, setStaleDaysDraft] = useState<string | null>(null);
  const [tempMinAgeDraft, setTempMinAgeDraft] = useState<string | null>(null);
  const [radarThresholdDraft, setRadarThresholdDraft] = useState<string | null>(
    null,
  );

  const staleDaysValue = staleDaysDraft ?? String(config.staleDays);
  const tempMinAgeValue = tempMinAgeDraft ?? String(config.tempMinAgeHours);
  const radarThresholdValue =
    radarThresholdDraft ?? String(config.radarThresholdMb);

  const resolveNumericDrafts = () => ({
    staleDays:
      staleDaysDraft === null
        ? config.staleDays
        : parseAndClampInt(
            staleDaysDraft,
            config.staleDays,
            STALE_DAYS_MIN,
            STALE_DAYS_MAX,
          ),
    tempMinAgeHours:
      tempMinAgeDraft === null
        ? config.tempMinAgeHours
        : parseAndClampInt(
            tempMinAgeDraft,
            config.tempMinAgeHours,
            TEMP_AGE_MIN,
            TEMP_AGE_MAX,
          ),
    radarThresholdMb:
      radarThresholdDraft === null
        ? config.radarThresholdMb
        : parseAndClampInt(
            radarThresholdDraft,
            config.radarThresholdMb,
            RADAR_THRESHOLD_MIN,
            RADAR_THRESHOLD_MAX,
          ),
  });

  const buildMergedConfig = (
    overrides?: Partial<HygieneConfig>,
  ): HygieneConfig => ({
    ...config,
    ...resolveNumericDrafts(),
    ...overrides,
  });

  const clearNumericDrafts = () => {
    setStaleDaysDraft(null);
    setTempMinAgeDraft(null);
    setRadarThresholdDraft(null);
  };

  const commitProjectRoot = async (raw: string): Promise<boolean> => {
    if (savingConfig) return false;
    const trimmed = raw.trim();
    if (!trimmed) return false;

    const latestConfig = configRef.current;
    if (latestConfig.projectScanRoots.length >= PROJECT_SCAN_ROOTS_MAX) {
      setProjectRootNotice(
        `You can configure up to ${PROJECT_SCAN_ROOTS_MAX} project scan directories.`,
      );
      return false;
    }

    const normalizedCandidate = normalizeScanRootKey(trimmed);
    const isDuplicate = latestConfig.projectScanRoots.some(
      (existing) => normalizeScanRootKey(existing) === normalizedCandidate,
    );
    if (isDuplicate) {
      setProjectRootNotice(
        "This directory is already included in your project scan roots.",
      );
      return false;
    }

    setProjectRootNotice(null);
    const saved = await onSaveConfig(
      buildMergedConfig({
        ...latestConfig,
        projectScanRoots: [...latestConfig.projectScanRoots, trimmed],
      }),
    );
    if (saved && mountedRef.current) {
      clearNumericDrafts();
      onProjectRootAdded?.();
    }
    return saved;
  };

  const handleAddProjectRoot = async (event: React.FormEvent) => {
    event.preventDefault();
    const saved = await commitProjectRoot(newProjectRoot);
    if (saved && mountedRef.current) {
      setNewProjectRoot("");
    }
  };

  const handleBrowseProjectRoot = async () => {
    if (
      savingConfig ||
      pickingTarget !== null ||
      config.projectScanRoots.length >= PROJECT_SCAN_ROOTS_MAX
    ) {
      return;
    }
    setProjectRootNotice(null);
    setPickingTarget("project");
    try {
      const result = await commands.pickHygieneProjectRoot();
      if (!mountedRef.current) return;
      if (result.status === "error") {
        setProjectRootNotice(result.error.message);
        return;
      }
      if (result.data === null) {
        return;
      }
      await commitProjectRoot(result.data);
    } finally {
      if (mountedRef.current) {
        setPickingTarget(null);
      }
    }
  };

  const handleRemoveProjectRoot = async (root: string) => {
    setProjectRootNotice(null);
    const nextRoots = config.projectScanRoots.filter((r) => r !== root);
    const saved = await onSaveConfig(
      buildMergedConfig({
        projectScanRoots: nextRoots,
      }),
    );
    if (saved && mountedRef.current) {
      clearNumericDrafts();
      if (nextRoots.length === 0) {
        onProjectRootsEmptied?.();
      }
    }
  };

  const commitRadarRoot = async (raw: string): Promise<boolean> => {
    if (savingConfig) return false;
    const trimmed = raw.trim();
    if (!trimmed) return false;

    const latestConfig = configRef.current;
    if (latestConfig.radarExtraRoots.length >= RADAR_EXTRA_ROOTS_MAX) {
      setRadarRootNotice(
        `You can configure up to ${RADAR_EXTRA_ROOTS_MAX} custom Space Radar directories.`,
      );
      return false;
    }

    const normalizedCandidate = normalizeScanRootKey(trimmed);
    const isDuplicate = latestConfig.radarExtraRoots.some(
      (existing) => normalizeScanRootKey(existing) === normalizedCandidate,
    );
    if (isDuplicate) {
      setRadarRootNotice(
        "This directory is already included in your Space Radar roots.",
      );
      return false;
    }

    setRadarRootNotice(null);
    const saved = await onSaveConfig(
      buildMergedConfig({
        ...latestConfig,
        radarExtraRoots: [...latestConfig.radarExtraRoots, trimmed],
      }),
    );
    if (saved && mountedRef.current) {
      clearNumericDrafts();
    }
    return saved;
  };

  const handleAddRadarRoot = async (event: React.FormEvent) => {
    event.preventDefault();
    const saved = await commitRadarRoot(newRadarRoot);
    if (saved && mountedRef.current) {
      setNewRadarRoot("");
    }
  };

  const handleBrowseRadarRoot = async () => {
    if (
      savingConfig ||
      pickingTarget !== null ||
      config.radarExtraRoots.length >= RADAR_EXTRA_ROOTS_MAX
    ) {
      return;
    }
    setRadarRootNotice(null);
    setPickingTarget("radar");
    try {
      const result = await commands.pickHygieneProjectRoot();
      if (!mountedRef.current) return;
      if (result.status === "error") {
        setRadarRootNotice(result.error.message);
        return;
      }
      if (result.data === null) {
        return;
      }
      await commitRadarRoot(result.data);
    } finally {
      if (mountedRef.current) {
        setPickingTarget(null);
      }
    }
  };

  const handleRemoveRadarRoot = async (root: string) => {
    setRadarRootNotice(null);
    const nextRoots = config.radarExtraRoots.filter((r) => r !== root);
    const saved = await onSaveConfig(
      buildMergedConfig({
        radarExtraRoots: nextRoots,
      }),
    );
    if (saved && mountedRef.current) {
      clearNumericDrafts();
    }
  };

  const handleNumericBlur = async (
    field: "staleDays" | "tempMinAgeHours" | "radarThresholdMb",
  ) => {
    const resolved = resolveNumericDrafts();
    const changed =
      resolved.staleDays !== config.staleDays ||
      resolved.tempMinAgeHours !== config.tempMinAgeHours ||
      resolved.radarThresholdMb !== config.radarThresholdMb;

    if (!changed) {
      if (field === "staleDays") setStaleDaysDraft(null);
      if (field === "tempMinAgeHours") setTempMinAgeDraft(null);
      if (field === "radarThresholdMb") setRadarThresholdDraft(null);
      return;
    }

    const saved = await onSaveConfig(buildMergedConfig());
    if (saved) {
      clearNumericDrafts();
    } else {
      if (staleDaysDraft !== null) {
        setStaleDaysDraft(String(resolved.staleDays));
      }
      if (tempMinAgeDraft !== null) {
        setTempMinAgeDraft(String(resolved.tempMinAgeHours));
      }
      if (radarThresholdDraft !== null) {
        setRadarThresholdDraft(String(resolved.radarThresholdMb));
      }
    }
  };

  return (
    <section aria-labelledby="scanner-settings-heading" className="space-y-2.5">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <button
          type="button"
          aria-expanded={expanded}
          aria-controls="scanner-settings-body"
          onClick={() => setExpanded((prev) => !prev)}
          className="inline-flex cursor-pointer items-center gap-1.5 text-[0.9375rem] font-semibold text-[var(--ink-primary)] hover:text-[var(--ink-secondary)]"
        >
          {expanded ? (
            <ChevronDown aria-hidden="true" className="h-4 w-4 text-[var(--ink-muted)]" />
          ) : (
            <ChevronRight aria-hidden="true" className="h-4 w-4 text-[var(--ink-muted)]" />
          )}
          <span id="scanner-settings-heading">Scanner Settings</span>
        </button>
        <p className="text-[0.8125rem] tabular-nums text-[var(--ink-muted)]">
          {expanded
            ? "Configure project roots, safety thresholds, and custom Space Radar paths."
            : `${config.projectScanRoots.length} project ${config.projectScanRoots.length === 1 ? "root" : "roots"} · ${config.staleDays}d stale · ${config.tempMinAgeHours}h guard · ${config.radarThresholdMb.toLocaleString()} MB radar`}
        </p>
      </div>

      {expanded ? (
        <div
          id="scanner-settings-body"
          className="divide-y divide-[var(--border-subtle)] overflow-hidden rounded-xl border border-[var(--border-subtle)] bg-[var(--surface-raised)] text-[0.8125rem]"
        >
          {/* Numeric Thresholds */}
          <div className="grid gap-4 p-4 @lg:grid-cols-3">
            <label className="space-y-1.5 text-[var(--ink-secondary)]">
              <span className="block font-medium text-[var(--ink-primary)]">
                Stale threshold (days)
              </span>
              <input
                type="number"
                min={STALE_DAYS_MIN}
                max={STALE_DAYS_MAX}
                value={staleDaysValue}
                disabled={savingConfig}
                onChange={(event) => setStaleDaysDraft(event.target.value)}
                onBlur={() => void handleNumericBlur("staleDays")}
                className="w-24 rounded-md border border-[var(--border-default)] bg-[var(--surface)] px-2.5 py-1 font-mono tabular-nums text-[var(--ink-primary)] outline-none focus:border-[var(--accent)] disabled:opacity-50"
              />
              <span className="block text-xs text-[var(--ink-muted)]">
                Range: 1–365 days
              </span>
            </label>

            <label className="space-y-1.5 text-[var(--ink-secondary)]">
              <span className="block font-medium text-[var(--ink-primary)]">
                Temp age guard (hours)
              </span>
              <input
                type="number"
                min={TEMP_AGE_MIN}
                max={TEMP_AGE_MAX}
                value={tempMinAgeValue}
                disabled={savingConfig}
                onChange={(event) => setTempMinAgeDraft(event.target.value)}
                onBlur={() => void handleNumericBlur("tempMinAgeHours")}
                className="w-24 rounded-md border border-[var(--border-default)] bg-[var(--surface)] px-2.5 py-1 font-mono tabular-nums text-[var(--ink-primary)] outline-none focus:border-[var(--accent)] disabled:opacity-50"
              />
              <span className="block text-xs text-[var(--ink-muted)]">
                0 includes recent temp files (0–168h)
              </span>
            </label>

            <label className="space-y-1.5 text-[var(--ink-secondary)]">
              <span className="block font-medium text-[var(--ink-primary)]">
                Space Radar threshold (MB)
              </span>
              <input
                type="number"
                min={RADAR_THRESHOLD_MIN}
                max={RADAR_THRESHOLD_MAX}
                value={radarThresholdValue}
                disabled={savingConfig}
                onChange={(event) => setRadarThresholdDraft(event.target.value)}
                onBlur={() => void handleNumericBlur("radarThresholdMb")}
                className="w-28 rounded-md border border-[var(--border-default)] bg-[var(--surface)] px-2.5 py-1 font-mono tabular-nums text-[var(--ink-primary)] outline-none focus:border-[var(--accent)] disabled:opacity-50"
              />
              <span className="block text-xs text-[var(--ink-muted)]">
                Range: 50–10,000 MB
              </span>
            </label>
          </div>

          {/* Project Scan Roots */}
          <div className="space-y-2.5 p-4">
            <div className="flex flex-wrap items-baseline justify-between gap-2">
              <span className="font-medium text-[var(--ink-primary)]">
                Project Scan Directories
              </span>
              <span className="text-xs text-[var(--ink-muted)]">
                Scans listed directories for manifest-verified build folders (
                <code className="font-mono">node_modules</code>,{" "}
                <code className="font-mono">target</code>,{" "}
                <code className="font-mono">.venv</code>,{" "}
                <code className="font-mono">.next</code>).
              </span>
            </div>

            <form
              onSubmit={(event) => void handleAddProjectRoot(event)}
              className="space-y-1.5"
            >
              <div className="flex flex-wrap gap-2">
                <input
                  type="text"
                  aria-label="Add project scan directory"
                  value={newProjectRoot}
                  disabled={
                    savingConfig ||
                    config.projectScanRoots.length >= PROJECT_SCAN_ROOTS_MAX
                  }
                  onChange={(event) => {
                    setNewProjectRoot(event.target.value);
                    if (projectRootNotice) setProjectRootNotice(null);
                  }}
                  placeholder="e.g. C:\Dev\Projects"
                  className="min-w-[220px] flex-1 rounded-lg border border-[var(--border-default)] bg-[var(--surface)] px-3 py-1.5 font-mono text-[0.8125rem] text-[var(--ink-primary)] outline-none placeholder:text-[var(--ink-muted)] focus:border-[var(--accent)] disabled:opacity-50"
                />
                <button
                  type="button"
                  aria-label="Browse project scan directory"
                  disabled={
                    savingConfig ||
                    pickingTarget !== null ||
                    config.projectScanRoots.length >= PROJECT_SCAN_ROOTS_MAX
                  }
                  onClick={() => void handleBrowseProjectRoot()}
                  className="caliber-pressable inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-[var(--border-default)] bg-[var(--surface)] px-3 py-1.5 text-[0.8125rem] font-medium text-[var(--ink-primary)] hover:bg-[var(--surface-hover)] disabled:cursor-not-allowed disabled:opacity-45"
                >
                  <FolderOpen aria-hidden="true" className="h-3.5 w-3.5" />
                  Browse
                </button>
                <button
                  type="submit"
                  disabled={
                    savingConfig ||
                    !newProjectRoot.trim() ||
                    config.projectScanRoots.length >= PROJECT_SCAN_ROOTS_MAX
                  }
                  className="caliber-pressable inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-[var(--border-default)] bg-[var(--surface)] px-3 py-1.5 text-[0.8125rem] font-medium text-[var(--ink-primary)] hover:bg-[var(--surface-hover)] disabled:cursor-not-allowed disabled:opacity-45"
                >
                  <FolderPlus aria-hidden="true" className="h-3.5 w-3.5" />
                  Add Folder
                </button>
              </div>
              {projectRootNotice ? (
                <p role="status" className="text-[var(--signal-warn)]">
                  {projectRootNotice}
                </p>
              ) : null}
            </form>

            {config.projectScanRoots.length > 0 ? (
              <ul className="flex flex-wrap gap-1.5">
                {config.projectScanRoots.map((root) => (
                  <li
                    key={root}
                    className="inline-flex items-center gap-1.5 rounded-md bg-[var(--well)] px-2 py-1 font-mono text-xs text-[var(--ink-secondary)]"
                  >
                    <span>{root}</span>
                    <button
                      type="button"
                      disabled={savingConfig}
                      aria-label={`Remove scan root ${root}`}
                      onClick={() => void handleRemoveProjectRoot(root)}
                      className="cursor-pointer rounded p-0.5 text-[var(--ink-muted)] hover:text-[var(--ink-primary)] disabled:opacity-50"
                    >
                      <X aria-hidden="true" className="h-3 w-3" />
                    </button>
                  </li>
                ))}
              </ul>
            ) : (
              <p className="text-[var(--ink-muted)]">
                No project scan roots configured yet.
              </p>
            )}
          </div>

          {/* Space Radar Extra Roots */}
          <div className="space-y-2.5 p-4">
            <div className="flex flex-wrap items-baseline justify-between gap-2">
              <span className="font-medium text-[var(--ink-primary)]">
                Custom Space Radar Directories
              </span>
              <span className="text-xs tabular-nums text-[var(--ink-muted)]">
                Read-only inspection ({config.radarExtraRoots.length}/
                {RADAR_EXTRA_ROOTS_MAX})
              </span>
            </div>

            <form
              onSubmit={(event) => void handleAddRadarRoot(event)}
              className="space-y-1.5"
            >
              <div className="flex flex-wrap gap-2">
                <input
                  type="text"
                  aria-label="Add Space Radar directory"
                  value={newRadarRoot}
                  disabled={
                    savingConfig ||
                    config.radarExtraRoots.length >= RADAR_EXTRA_ROOTS_MAX
                  }
                  onChange={(event) => {
                    setNewRadarRoot(event.target.value);
                    if (radarRootNotice) setRadarRootNotice(null);
                  }}
                  placeholder="e.g. C:\tmp"
                  className="min-w-[220px] flex-1 rounded-lg border border-[var(--border-default)] bg-[var(--surface)] px-3 py-1.5 font-mono text-[0.8125rem] text-[var(--ink-primary)] outline-none placeholder:text-[var(--ink-muted)] focus:border-[var(--accent)] disabled:opacity-50"
                />
                <button
                  type="button"
                  aria-label="Browse Space Radar directory"
                  disabled={
                    savingConfig ||
                    pickingTarget !== null ||
                    config.radarExtraRoots.length >= RADAR_EXTRA_ROOTS_MAX
                  }
                  onClick={() => void handleBrowseRadarRoot()}
                  className="caliber-pressable inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-[var(--border-default)] bg-[var(--surface)] px-3 py-1.5 text-[0.8125rem] font-medium text-[var(--ink-primary)] hover:bg-[var(--surface-hover)] disabled:cursor-not-allowed disabled:opacity-45"
                >
                  <FolderOpen aria-hidden="true" className="h-3.5 w-3.5" />
                  Browse
                </button>
                <button
                  type="submit"
                  disabled={
                    savingConfig ||
                    !newRadarRoot.trim() ||
                    config.radarExtraRoots.length >= RADAR_EXTRA_ROOTS_MAX
                  }
                  className="caliber-pressable inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-[var(--border-default)] bg-[var(--surface)] px-3 py-1.5 text-[0.8125rem] font-medium text-[var(--ink-primary)] hover:bg-[var(--surface-hover)] disabled:cursor-not-allowed disabled:opacity-45"
                >
                  <FolderPlus aria-hidden="true" className="h-3.5 w-3.5" />
                  Add Radar Folder
                </button>
              </div>
              {radarRootNotice ? (
                <p role="status" className="text-[var(--signal-warn)]">
                  {radarRootNotice}
                </p>
              ) : null}
            </form>

            {config.radarExtraRoots.length > 0 ? (
              <ul className="flex flex-wrap gap-1.5">
                {config.radarExtraRoots.map((root) => (
                  <li
                    key={root}
                    className="inline-flex items-center gap-1.5 rounded-md bg-[var(--well)] px-2 py-1 font-mono text-xs text-[var(--ink-secondary)]"
                  >
                    <span>{root}</span>
                    <button
                      type="button"
                      disabled={savingConfig}
                      aria-label={`Remove radar root ${root}`}
                      onClick={() => void handleRemoveRadarRoot(root)}
                      className="cursor-pointer rounded p-0.5 text-[var(--ink-muted)] hover:text-[var(--ink-primary)] disabled:opacity-50"
                    >
                      <X aria-hidden="true" className="h-3 w-3" />
                    </button>
                  </li>
                ))}
              </ul>
            ) : (
              <p className="text-[var(--ink-muted)]">
                No custom Space Radar directories configured yet.
              </p>
            )}
          </div>
        </div>
      ) : null}
    </section>
  );
}
