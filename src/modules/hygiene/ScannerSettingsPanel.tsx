import { useEffect, useRef, useState, type FormEvent } from "react";
import {
  ChevronDown,
  ChevronRight,
  FolderOpen,
  FolderPlus,
  X,
} from "lucide-react";
import { commands, type HygieneConfig } from "@/shared/ipc";
import type { ScanSection } from "./hygieneSession";

type NumericKey = "staleDays" | "tempMinAgeHours" | "radarThresholdMb";
type RootsKey = "projectScanRoots" | "radarExtraRoots";

interface NumericSetting {
  key: NumericKey;
  label: string;
  hint: string;
  min: number;
  max: number;
}

interface SectionSettings {
  description: string;
  summarize: (config: HygieneConfig) => string;
  numbers: readonly NumericSetting[];
  roots: {
    key: RootsKey;
    max: number;
    title: string;
    hint: string;
    addLabel: string;
    browseLabel: string;
    placeholder: string;
    duplicateNotice: string;
    removeLabel: string;
    empty: string;
  };
}

function countLabel(count: number, singular: string): string {
  return `${count} ${singular}${count === 1 ? "" : "s"}`;
}

const SECTION_SETTINGS: Record<ScanSection, SectionSettings> = {
  cleanUp: {
    description: "Project folders and the age limits that protect recent files.",
    summarize: (config) =>
      `${countLabel(config.projectScanRoots.length, "project folder")} · ${config.staleDays}d stale · ${config.tempMinAgeHours}h guard`,
    numbers: [
      {
        key: "staleDays",
        label: "Stale threshold (days)",
        hint: "Range: 1–365 days",
        min: 1,
        max: 365,
      },
      {
        key: "tempMinAgeHours",
        label: "Temp age guard (hours)",
        hint: "0 includes recent temp files (0–168h)",
        min: 0,
        max: 168,
      },
    ],
    roots: {
      key: "projectScanRoots",
      max: 20,
      title: "Project Folders",
      hint: "Searched for node_modules, target, .venv, .next, and other build folders next to a project file.",
      addLabel: "Add project scan directory",
      browseLabel: "Browse project scan directory",
      placeholder: "e.g. C:\\Dev\\Projects",
      duplicateNotice:
        "This directory is already included in your project scan roots.",
      removeLabel: "Remove scan root",
      empty: "No project folders added yet.",
    },
  },
  space: {
    description: "The smallest folder to list, and extra folders to measure.",
    summarize: (config) =>
      `${config.radarThresholdMb.toLocaleString()} MB threshold · ${countLabel(config.radarExtraRoots.length, "custom folder")}`,
    numbers: [
      {
        key: "radarThresholdMb",
        label: "Space Radar threshold (MB)",
        hint: "Range: 50–10,000 MB",
        min: 50,
        max: 10_000,
      },
    ],
    roots: {
      key: "radarExtraRoots",
      max: 10,
      title: "Custom Space Radar Folders",
      hint: "Measured in addition to app data, tool caches, and Downloads.",
      addLabel: "Add Space Radar directory",
      browseLabel: "Browse Space Radar directory",
      placeholder: "e.g. C:\\tmp",
      duplicateNotice:
        "This directory is already included in your Space Radar roots.",
      removeLabel: "Remove radar root",
      empty: "No custom folders added yet.",
    },
  },
};

const FIELD_CLASS =
  "border border-[var(--border-default)] bg-[var(--surface)] text-[var(--ink-primary)] focus:border-[var(--accent)] disabled:opacity-50";
const BUTTON_CLASS =
  "caliber-pressable inline-flex cursor-pointer items-center gap-1.5 rounded-lg bg-[var(--fill)] px-3 py-1.5 text-[0.8125rem] font-medium text-[var(--ink-primary)] hover:bg-[var(--fill-hover)] disabled:cursor-not-allowed disabled:opacity-45";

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
  /** Shows only the settings that change what this section measures. */
  section: ScanSection;
  config: HygieneConfig;
  savingConfig: boolean;
  onSaveConfig: (config: HygieneConfig) => Promise<boolean>;
  onRootAdded?: () => void;
}

export function ScannerSettingsPanel({
  section,
  config,
  savingConfig,
  onSaveConfig,
  onRootAdded,
}: ScannerSettingsPanelProps) {
  const settings = SECTION_SETTINGS[section];
  const { numbers, roots } = settings;
  const configuredRoots = config[roots.key];
  const rootsFull = configuredRoots.length >= roots.max;

  const [expanded, setExpanded] = useState(false);
  const [newRoot, setNewRoot] = useState("");
  const [rootNotice, setRootNotice] = useState<string | null>(null);
  const [picking, setPicking] = useState(false);
  const [drafts, setDrafts] = useState<Partial<Record<NumericKey, string>>>({});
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

  const resolveNumbers = (
    base: HygieneConfig,
  ): Partial<Record<NumericKey, number>> =>
    Object.fromEntries(
      numbers.map(({ key, min, max }) => {
        const draft = drafts[key];
        return [
          key,
          draft === undefined
            ? base[key]
            : parseAndClampInt(draft, base[key], min, max),
        ];
      }),
    );

  const saveRoots = async (nextRoots: string[]): Promise<boolean> => {
    const latest = configRef.current;
    const saved = await onSaveConfig({
      ...latest,
      ...resolveNumbers(latest),
      [roots.key]: nextRoots,
    });
    if (saved && mountedRef.current) setDrafts({});
    return saved;
  };

  const addRoot = async (raw: string): Promise<boolean> => {
    const path = raw.trim();
    if (savingConfig || !path) return false;

    const current = configRef.current[roots.key];
    if (current.length >= roots.max) {
      setRootNotice(`You can add up to ${roots.max} folders.`);
      return false;
    }
    const key = normalizeScanRootKey(path);
    if (current.some((existing) => normalizeScanRootKey(existing) === key)) {
      setRootNotice(roots.duplicateNotice);
      return false;
    }

    setRootNotice(null);
    const saved = await saveRoots([...current, path]);
    if (saved && mountedRef.current) onRootAdded?.();
    return saved;
  };

  const handleSubmitRoot = async (event: FormEvent) => {
    event.preventDefault();
    const saved = await addRoot(newRoot);
    if (saved && mountedRef.current) setNewRoot("");
  };

  const handleBrowse = async () => {
    setRootNotice(null);
    setPicking(true);
    try {
      const result = await commands.pickHygieneProjectRoot();
      if (!mountedRef.current) return;
      if (result.status === "error") {
        setRootNotice(result.error.message);
      } else if (result.data !== null) {
        await addRoot(result.data);
      }
    } finally {
      if (mountedRef.current) setPicking(false);
    }
  };

  const handleRemoveRoot = (root: string) => {
    setRootNotice(null);
    void saveRoots(configuredRoots.filter((existing) => existing !== root));
  };

  const handleNumberBlur = async (key: NumericKey) => {
    const resolved = resolveNumbers(config);
    if (numbers.every((setting) => resolved[setting.key] === config[setting.key])) {
      setDrafts((prev) => ({ ...prev, [key]: undefined }));
      return;
    }

    const saved = await onSaveConfig({ ...config, ...resolved });
    if (!mountedRef.current) return;
    setDrafts((prev) =>
      saved
        ? {}
        : Object.fromEntries(
            numbers
              .filter((setting) => prev[setting.key] !== undefined)
              .map((setting) => [setting.key, String(resolved[setting.key])]),
          ),
    );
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
            <ChevronDown
              aria-hidden="true"
              className="h-4 w-4 text-[var(--ink-muted)]"
            />
          ) : (
            <ChevronRight
              aria-hidden="true"
              className="h-4 w-4 text-[var(--ink-muted)]"
            />
          )}
          <span id="scanner-settings-heading">Scanner Settings</span>
        </button>
        <p className="text-[0.8125rem] tabular-nums text-[var(--ink-muted)]">
          {expanded ? settings.description : settings.summarize(config)}
        </p>
      </div>

      {expanded ? (
        <div
          id="scanner-settings-body"
          className="caliber-ledger text-[0.8125rem]"
        >
          <div className="flex flex-wrap gap-x-10 gap-y-4 py-4">
            {numbers.map(({ key, label, hint, min, max }) => (
              <label key={key} className="space-y-1.5">
                <span className="block font-medium text-[var(--ink-primary)]">
                  {label}
                </span>
                <input
                  type="number"
                  min={min}
                  max={max}
                  value={drafts[key] ?? String(config[key])}
                  disabled={savingConfig}
                  onChange={(event) =>
                    setDrafts((prev) => ({ ...prev, [key]: event.target.value }))
                  }
                  onBlur={() => void handleNumberBlur(key)}
                  className={`w-28 rounded-md px-2.5 py-1 tabular-nums ${FIELD_CLASS}`}
                />
                <span className="block text-xs text-[var(--ink-muted)]">
                  {hint}
                </span>
              </label>
            ))}
          </div>

          <div className="space-y-2.5 py-4">
            <div className="flex flex-wrap items-baseline justify-between gap-x-4 gap-y-1">
              <span className="font-medium text-[var(--ink-primary)]">
                {roots.title}
              </span>
              <span className="text-xs text-[var(--ink-muted)]">
                {roots.hint}
              </span>
            </div>

            <form
              onSubmit={(event) => void handleSubmitRoot(event)}
              className="space-y-1.5"
            >
              <div className="flex flex-wrap gap-2">
                <input
                  type="text"
                  aria-label={roots.addLabel}
                  value={newRoot}
                  disabled={savingConfig || rootsFull}
                  onChange={(event) => {
                    setNewRoot(event.target.value);
                    setRootNotice(null);
                  }}
                  placeholder={roots.placeholder}
                  className={`min-w-[220px] flex-1 rounded-lg px-3 py-1.5 font-mono text-[0.8125rem] placeholder:text-[var(--ink-muted)] ${FIELD_CLASS}`}
                />
                <button
                  type="button"
                  aria-label={roots.browseLabel}
                  disabled={savingConfig || picking || rootsFull}
                  onClick={() => void handleBrowse()}
                  className={BUTTON_CLASS}
                >
                  <FolderOpen aria-hidden="true" className="h-3.5 w-3.5" />
                  Browse
                </button>
                <button
                  type="submit"
                  disabled={savingConfig || !newRoot.trim() || rootsFull}
                  className={BUTTON_CLASS}
                >
                  <FolderPlus aria-hidden="true" className="h-3.5 w-3.5" />
                  Add Folder
                </button>
              </div>
              {rootNotice ? (
                <p role="status" className="text-[var(--signal-warn)]">
                  {rootNotice}
                </p>
              ) : null}
            </form>

            {configuredRoots.length > 0 ? (
              <ul className="flex flex-wrap gap-1.5">
                {configuredRoots.map((root) => (
                  <li
                    key={root}
                    className="inline-flex items-center gap-1.5 rounded-md bg-[var(--fill)] px-2 py-1 font-mono text-xs text-[var(--ink-secondary)]"
                  >
                    <span>{root}</span>
                    <button
                      type="button"
                      disabled={savingConfig}
                      aria-label={`${roots.removeLabel} ${root}`}
                      onClick={() => handleRemoveRoot(root)}
                      className="cursor-pointer rounded p-0.5 text-[var(--ink-muted)] hover:text-[var(--ink-primary)] disabled:opacity-50"
                    >
                      <X aria-hidden="true" className="h-3 w-3" />
                    </button>
                  </li>
                ))}
              </ul>
            ) : (
              <p className="text-[var(--ink-muted)]">{roots.empty}</p>
            )}
          </div>
        </div>
      ) : null}
    </section>
  );
}
