import { useState } from "react";
import {
  AlertTriangle,
  FlaskConical,
  FolderPlus,
  Trash2,
  X,
} from "lucide-react";
import type {
  CacheScanReport,
  CacheTargetSummary,
  CleanCachesResult,
  HygieneConfig,
} from "@/shared/ipc";
import { formatBytes } from "@/shared/format";
import type { CleanConfirmSummary } from "./CleanConfirmDialog";

export interface CacheCleanerTabProps {
  config: HygieneConfig;
  scanReport: CacheScanReport | null;
  scanning: boolean;
  cleaning: boolean;
  savingConfig: boolean;
  lastCleanResult: CleanCachesResult | null;
  onScan: (includeProjectArtifacts: boolean) => void;
  onRequestClean: (summary: CleanConfirmSummary) => void;
  onSaveConfig: (config: HygieneConfig) => void;
}

export function CacheCleanerTab({
  config,
  scanReport,
  scanning,
  cleaning,
  savingConfig,
  lastCleanResult,
  onScan,
  onRequestClean,
  onSaveConfig,
}: CacheCleanerTabProps) {
  const [selectedTargetIds, setSelectedTargetIds] = useState<string[]>([]);
  const [selectedArtifacts, setSelectedArtifacts] = useState<string[]>([]);
  const [includeProjects, setIncludeProjects] = useState(
    config.projectScanRoots.length > 0,
  );
  const [newRootInput, setNewRootInput] = useState("");
  const [staleDaysInput, setStaleDaysInput] = useState(config.staleDays);

  const toggleTarget = (id: string) => {
    setSelectedTargetIds((prev) =>
      prev.includes(id) ? prev.filter((item) => item !== id) : [...prev, id],
    );
  };

  const toggleArtifact = (path: string) => {
    setSelectedArtifacts((prev) =>
      prev.includes(path)
        ? prev.filter((item) => item !== path)
        : [...prev, path],
    );
  };

  const handleAddRoot = (event: React.FormEvent) => {
    event.preventDefault();
    const trimmed = newRootInput.trim();
    if (!trimmed) return;
    onSaveConfig({
      projectScanRoots: [...config.projectScanRoots, trimmed],
      staleDays: staleDaysInput,
    });
    setNewRootInput("");
    setIncludeProjects(true);
  };

  const handleRemoveRoot = (root: string) => {
    onSaveConfig({
      projectScanRoots: config.projectScanRoots.filter((r) => r !== root),
      staleDays: staleDaysInput,
    });
  };

  const targets = scanReport?.targets ?? [];
  const artifacts = scanReport?.projectArtifacts ?? [];
  const validSelectedTargets = targets.filter(
    (t) => selectedTargetIds.includes(t.id) && t.exists && (t.totalBytes ?? 0) > 0,
  );
  const validSelectedArtifacts = artifacts.filter((a) =>
    selectedArtifacts.includes(a.path),
  );
  const selectedBytes =
    validSelectedTargets.reduce((sum, t) => sum + (t.totalBytes ?? 0), 0) +
    validSelectedArtifacts.reduce((sum, a) => sum + (a.totalBytes ?? 0), 0);

  const systemTargets = targets.filter((t) => t.category === "system");
  const devTargets = targets.filter((t) => t.category === "developer");

  const renderTargetRow = (target: CacheTargetSummary) => {
    const checked = selectedTargetIds.includes(target.id);
    const selectable = target.exists && (target.totalBytes ?? 0) > 0;

    return (
      <div
        key={target.id}
        className="flex flex-wrap items-start justify-between gap-3 px-4 py-3"
      >
        <label className="flex min-w-0 flex-1 cursor-pointer items-start gap-3">
          <input
            type="checkbox"
            checked={checked}
            disabled={!selectable || cleaning}
            aria-label={`Select ${target.name}`}
            onChange={() => toggleTarget(target.id)}
            className="mt-0.5 h-4 w-4 shrink-0 rounded border-[var(--border-default)] accent-[var(--accent-solid)] disabled:opacity-40"
          />
          <div className="min-w-0 space-y-0.5">
            <div className="flex flex-wrap items-center gap-2">
              <span className="text-[0.8125rem] font-medium text-[var(--ink-primary)]">
                {target.name}
              </span>
              {!target.exists ? (
                <span className="rounded-md border border-[var(--border-subtle)] bg-[var(--well)] px-1.5 py-0.5 text-[0.625rem] text-[var(--ink-muted)]">
                  Not present
                </span>
              ) : null}
              {target.reparseSkippedCount > 0 ? (
                <span className="rounded-md border border-[var(--border-subtle)] bg-[var(--well)] px-1.5 py-0.5 text-[0.625rem] tabular-nums text-[var(--ink-muted)]">
                  {target.reparseSkippedCount} link(s) skipped
                </span>
              ) : null}
            </div>
            <p className="text-xs text-[var(--ink-muted)]">
              {target.description}
            </p>
            <p
              className="truncate font-mono text-[0.6875rem] text-[var(--ink-muted)]"
              title={target.rootPath}
            >
              {target.rootPath}
            </p>
          </div>
        </label>

        <div className="shrink-0 text-right font-mono tabular-nums">
          <p className="text-[0.8125rem] font-medium text-[var(--ink-primary)]">
            {formatBytes(target.totalBytes)}
          </p>
          <p className="text-[0.6875rem] text-[var(--ink-muted)]">
            {target.fileCount} files
          </p>
        </div>
      </div>
    );
  };

  return (
    <div className="space-y-5">
      {/* Action Bar */}
      <div className="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-[var(--border-subtle)] bg-[var(--surface-raised)] px-4 py-3">
        <div className="space-y-0.5">
          <p className="text-[0.8125rem] font-medium text-[var(--ink-primary)]">
            Dry-Run Preview First
          </p>
          <p className="text-xs text-[var(--ink-muted)]">
            Scan verified cache folders before removing anything. Cleanup sends
            files to the Windows Recycle Bin by default.
          </p>
        </div>
        <div className="flex flex-wrap items-center gap-2">
          <button
            type="button"
            disabled={scanning || cleaning}
            onClick={() => onScan(includeProjects)}
            className="caliber-pressable inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-[var(--border-default)] bg-[var(--surface)] px-3 py-1.5 text-xs font-medium text-[var(--ink-primary)] hover:bg-[var(--surface-hover)] disabled:opacity-50"
          >
            <FlaskConical aria-hidden="true" className="h-3.5 w-3.5" />
            {scanning ? "Scanning..." : "Scan Caches (Dry Run)"}
          </button>

          <button
            type="button"
            disabled={
              cleaning ||
              scanning ||
              (validSelectedTargets.length === 0 &&
                validSelectedArtifacts.length === 0)
            }
            onClick={() =>
              onRequestClean({
                targetIds: validSelectedTargets.map((t) => t.id),
                targetNames: validSelectedTargets.map((t) => t.name),
                artifactPaths: validSelectedArtifacts.map((a) => a.path),
                estimatedBytes: selectedBytes,
              })
            }
            className="caliber-pressable inline-flex cursor-pointer items-center gap-1.5 rounded-lg bg-[var(--accent-solid)] px-3.5 py-1.5 text-xs font-medium text-white hover:brightness-110 disabled:cursor-not-allowed disabled:opacity-45"
          >
            <Trash2 aria-hidden="true" className="h-3.5 w-3.5" />
            Clean Selected
            {selectedBytes > 0 ? ` (${formatBytes(selectedBytes)})` : ""}
          </button>
        </div>
      </div>

      {/* Partial / Locked Files Banner after Clean */}
      {lastCleanResult &&
      (lastCleanResult.skippedLockedCount > 0 ||
        lastCleanResult.failedCount > 0) ? (
        <div
          role="status"
          className="space-y-2 rounded-xl border border-[color-mix(in_oklab,var(--signal-warn)_35%,transparent)] bg-[var(--signal-warn-soft)] px-4 py-3 text-xs"
        >
          <div className="flex items-center gap-2 font-medium text-[var(--ink-primary)]">
            <AlertTriangle
              aria-hidden="true"
              className="h-4 w-4 shrink-0 text-[var(--signal-warn)]"
            />
            <span className="tabular-nums">
              Reclaimed {formatBytes(lastCleanResult.reclaimedBytes)} (
              {lastCleanResult.deletedCount} removed,{" "}
              {lastCleanResult.skippedLockedCount} locked skipped
              {lastCleanResult.failedCount > 0
                ? `, ${lastCleanResult.failedCount} failed`
                : ""}
              )
            </span>
          </div>
          {lastCleanResult.failures.length > 0 ? (
            <ul className="space-y-1 pl-6 font-mono text-[0.6875rem] text-[var(--ink-secondary)]">
              {lastCleanResult.failures.slice(0, 5).map((item) => (
                <li key={item.path} className="truncate" title={item.path}>
                  {item.path} — {item.reason}
                </li>
              ))}
            </ul>
          ) : null}
        </div>
      ) : null}

      {/* Dry-Run Results */}
      {!scanReport ? (
        <div className="rounded-xl border border-dashed border-[var(--border-default)] bg-[var(--well)]/60 px-6 py-10 text-center">
          <p className="text-[0.8125rem] font-medium text-[var(--ink-primary)]">
            Ready for dry-run inspection
          </p>
          <p className="mt-1 text-xs text-[var(--ink-muted)]">
            Click <strong className="text-[var(--ink-primary)]">Scan Caches (Dry Run)</strong>{" "}
            to measure Windows Temp, shader caches, and developer package stores
            without modifying any files.
          </p>
        </div>
      ) : (
        <div className="space-y-5">
          {scanReport.warnings.length > 0 ? (
            <div className="rounded-xl border border-[color-mix(in_oklab,var(--signal-warn)_30%,transparent)] bg-[var(--signal-warn-soft)] px-4 py-2.5 text-xs text-[var(--ink-secondary)]">
              {scanReport.warnings.join(" · ")}
            </div>
          ) : null}

          {systemTargets.length > 0 ? (
            <section className="space-y-2">
              <div className="flex items-baseline justify-between">
                <h2 className="text-[0.875rem] font-semibold text-[var(--ink-primary)]">
                  System Caches
                </h2>
                <span className="font-mono text-xs tabular-nums text-[var(--ink-muted)]">
                  {formatBytes(
                    systemTargets.reduce(
                      (sum, t) => sum + (t.totalBytes ?? 0),
                      0,
                    ),
                  )}
                </span>
              </div>
              <div className="divide-y divide-[var(--border-subtle)] overflow-hidden rounded-xl border border-[var(--border-subtle)] bg-[var(--surface-raised)]">
                {systemTargets.map(renderTargetRow)}
              </div>
            </section>
          ) : null}

          {devTargets.length > 0 ? (
            <section className="space-y-2">
              <div className="flex items-baseline justify-between">
                <h2 className="text-[0.875rem] font-semibold text-[var(--ink-primary)]">
                  Developer Caches
                </h2>
                <span className="font-mono text-xs tabular-nums text-[var(--ink-muted)]">
                  {formatBytes(
                    devTargets.reduce(
                      (sum, t) => sum + (t.totalBytes ?? 0),
                      0,
                    ),
                  )}
                </span>
              </div>
              <div className="divide-y divide-[var(--border-subtle)] overflow-hidden rounded-xl border border-[var(--border-subtle)] bg-[var(--surface-raised)]">
                {devTargets.map(renderTargetRow)}
              </div>
            </section>
          ) : null}

          {artifacts.length > 0 ? (
            <section className="space-y-2">
              <div className="flex items-baseline justify-between">
                <h2 className="text-[0.875rem] font-semibold text-[var(--ink-primary)]">
                  Stale Project Artifacts
                </h2>
                <span className="font-mono text-xs tabular-nums text-[var(--ink-muted)]">
                  {artifacts.length} folder(s)
                </span>
              </div>
              <div className="divide-y divide-[var(--border-subtle)] overflow-hidden rounded-xl border border-[var(--border-subtle)] bg-[var(--surface-raised)]">
                {artifacts.map((artifact) => (
                  <div
                    key={artifact.path}
                    className="flex flex-wrap items-start justify-between gap-3 px-4 py-3"
                  >
                    <label className="flex min-w-0 flex-1 cursor-pointer items-start gap-3">
                      <input
                        type="checkbox"
                        checked={selectedArtifacts.includes(artifact.path)}
                        disabled={cleaning}
                        onChange={() => toggleArtifact(artifact.path)}
                        className="mt-0.5 h-4 w-4 shrink-0 rounded border-[var(--border-default)] accent-[var(--accent-solid)]"
                      />
                      <div className="min-w-0 space-y-0.5">
                        <div className="flex flex-wrap items-center gap-2">
                          <span className="text-[0.8125rem] font-medium text-[var(--ink-primary)]">
                            {artifact.projectName}
                          </span>
                          <span className="rounded-md border border-[var(--border-subtle)] bg-[var(--well)] px-1.5 py-0.5 font-mono text-[0.625rem] text-[var(--ink-secondary)]">
                            {artifact.kind === "node_modules"
                              ? "node_modules"
                              : "target"}
                          </span>
                          <span className="text-[0.6875rem] tabular-nums text-[var(--ink-muted)]">
                            {artifact.daysSinceModified}d untouched
                          </span>
                        </div>
                        <p
                          className="truncate font-mono text-[0.6875rem] text-[var(--ink-muted)]"
                          title={artifact.path}
                        >
                          {artifact.path}
                        </p>
                      </div>
                    </label>
                    <div className="shrink-0 text-right font-mono tabular-nums">
                      <p className="text-[0.8125rem] font-medium text-[var(--ink-primary)]">
                        {formatBytes(artifact.totalBytes)}
                      </p>
                      <p className="text-[0.6875rem] text-[var(--ink-muted)]">
                        {artifact.fileCount} files
                      </p>
                    </div>
                  </div>
                ))}
              </div>
            </section>
          ) : null}
        </div>
      )}

      {/* Stale Project Scan Roots Configuration */}
      <section className="space-y-2.5">
        <div className="flex flex-wrap items-baseline justify-between gap-2">
          <h2 className="text-[0.875rem] font-semibold text-[var(--ink-primary)]">
            Stale Project Folder Scanner
          </h2>
          <p className="text-xs text-[var(--ink-muted)]">
            Scans only directories you explicitly list for stale{" "}
            <code className="font-mono">node_modules</code> and{" "}
            <code className="font-mono">target</code> folders.
          </p>
        </div>

        <div className="space-y-3 rounded-xl border border-[var(--border-subtle)] bg-[var(--surface-raised)] p-4 text-xs">
          <div className="flex flex-wrap items-center justify-between gap-3">
            <label className="inline-flex cursor-pointer items-center gap-2 text-[var(--ink-secondary)]">
              <input
                type="checkbox"
                checked={includeProjects}
                onChange={(event) => setIncludeProjects(event.target.checked)}
                className="h-3.5 w-3.5 rounded accent-[var(--accent-solid)]"
              />
              <span>Include stale project folders when scanning</span>
            </label>

            <label className="inline-flex items-center gap-2 text-[var(--ink-secondary)]">
              <span>Stale threshold (days):</span>
              <input
                type="number"
                min={1}
                max={365}
                value={staleDaysInput}
                onChange={(event) => {
                  const nextDays = Math.max(
                    1,
                    Math.min(365, Number(event.target.value) || 1),
                  );
                  setStaleDaysInput(nextDays);
                }}
                onBlur={() => {
                  if (staleDaysInput !== config.staleDays) {
                    onSaveConfig({
                      projectScanRoots: config.projectScanRoots,
                      staleDays: staleDaysInput,
                    });
                  }
                }}
                className="w-18 rounded-md border border-[var(--border-default)] bg-[var(--surface)] px-2 py-1 font-mono tabular-nums text-[var(--ink-primary)] outline-none focus:border-[var(--accent)]"
              />
            </label>
          </div>

          <form onSubmit={handleAddRoot} className="flex flex-wrap gap-2">
            <input
              type="text"
              aria-label="Add project scan directory"
              value={newRootInput}
              onChange={(event) => setNewRootInput(event.target.value)}
              placeholder="e.g. C:\Dev\Projects"
              className="min-w-[220px] flex-1 rounded-lg border border-[var(--border-default)] bg-[var(--surface)] px-3 py-1.5 font-mono text-xs text-[var(--ink-primary)] outline-none placeholder:text-[var(--ink-muted)] focus:border-[var(--accent)]"
            />
            <button
              type="submit"
              disabled={savingConfig || !newRootInput.trim()}
              className="caliber-pressable inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-[var(--border-default)] bg-[var(--surface)] px-3 py-1.5 text-xs font-medium text-[var(--ink-primary)] hover:bg-[var(--surface-hover)] disabled:opacity-45"
            >
              <FolderPlus aria-hidden="true" className="h-3.5 w-3.5" />
              Add Folder
            </button>
          </form>

          {config.projectScanRoots.length > 0 ? (
            <ul className="flex flex-wrap gap-1.5">
              {config.projectScanRoots.map((root) => (
                <li
                  key={root}
                  className="inline-flex items-center gap-1.5 rounded-md border border-[var(--border-subtle)] bg-[var(--well)] px-2 py-1 font-mono text-[0.6875rem] text-[var(--ink-secondary)]"
                >
                  <span>{root}</span>
                  <button
                    type="button"
                    aria-label={`Remove scan root ${root}`}
                    onClick={() => handleRemoveRoot(root)}
                    className="cursor-pointer rounded p-0.5 text-[var(--ink-muted)] hover:text-[var(--ink-primary)]"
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
      </section>
    </div>
  );
}
