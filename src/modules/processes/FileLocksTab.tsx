import { useEffect, useState } from "react";
import {
  CheckCircle2,
  ChevronDown,
  Crosshair,
  FileSearch,
  FolderOpen,
  FolderSearch,
  Info,
  Leaf,
  Lock,
  RefreshCw,
  Search,
  Shield,
  Skull,
  X,
} from "lucide-react";
import type {
  AppError,
  FileLockHolder,
  FileLockReport,
  LockAppType,
} from "@/shared/ipc";
import { ErrorBanner } from "@/shared/ui/ErrorBanner";
import { ProcessIcon } from "./ProcessIcon";
import type { TerminateTarget } from "./TerminateDialog";

const LOCK_APP_TYPE_LABELS: Record<LockAppType, string> = {
  unknown: "Unknown",
  main_window: "App",
  other_window: "Background",
  service: "Service",
  explorer: "Explorer",
  console: "Console",
  critical: "Critical",
};

export interface FileLocksTabProps {
  inputText: string;
  onInputTextChange: (value: string) => void;
  batchPaths: string[];
  inspectedPaths?: string[];
  report: FileLockReport | null;
  checking: boolean;
  picking: boolean;
  error: AppError | null;
  busyAction: string | null;
  getIcon?: (exePath: string | null | undefined) => string | null;
  onRequestIcons?: (exePaths: readonly (string | null | undefined)[]) => void;
  onInspectPaths: (paths: readonly string[]) => void;
  onPickPath: (pickFolder: boolean) => void;
  onRecheck: () => void;
  onClearBatch: () => void;
  onClearError: () => void;
  onFocusProcess: (holder: FileLockHolder) => void;
  onToggleTame: (holder: FileLockHolder) => void;
  onRevealFolder: (pid: number) => void;
  onRequestTerminate: (target: TerminateTarget) => void;
}

export function FileLocksTab({
  inputText,
  onInputTextChange,
  batchPaths,
  inspectedPaths = [],
  report,
  checking,
  picking,
  error,
  busyAction,
  getIcon,
  onRequestIcons,
  onInspectPaths,
  onPickPath,
  onRecheck,
  onClearBatch,
  onClearError,
  onFocusProcess,
  onToggleTame,
  onRevealFolder,
  onRequestTerminate,
}: FileLocksTabProps) {
  const [showBatchPaths, setShowBatchPaths] = useState(false);

  useEffect(() => {
    if (!onRequestIcons || !report || report.holders.length === 0) return;
    onRequestIcons(report.holders.map((holder) => holder.exePath));
  }, [onRequestIcons, report]);

  const trimmedInput = inputText.trim();
  const canSubmit = trimmedInput.length > 0 && !checking && !picking;
  const isBusy = busyAction !== null;

  const handleSubmit = (event: React.FormEvent) => {
    event.preventDefault();
    if (!canSubmit) return;
    onInspectPaths([trimmedInput]);
  };

  const degradedNotes: string[] = [];
  if (report) {
    if (report.truncated) {
      degradedNotes.push(
        `Sampled ${report.registeredFileCount} highest-priority files out of ${report.discoveredFileCount} discovered in this folder for fast Standard User inspection.`,
      );
    }
    if (report.reparseSkippedCount > 0) {
      degradedNotes.push(
        `Skipped ${report.reparseSkippedCount} links or cloud-only placeholders without downloading them.`,
      );
    }
    if (report.missingPaths.length > 0) {
      degradedNotes.push(
        `${report.missingPaths.length} path(s) no longer exist on disk.`,
      );
    }
  }

  const emptyLockNote =
    report && report.holders.length === 0
      ? report.hasDirectoryInput
        ? "No open file locks were found among user-accessible processes. Terminals open in this folder without open files, or elevated system services (such as Windows Defender), are not visible under Standard User privileges."
        : "No user-accessible process currently holds a lock on this file. Locks held by elevated or system services are not visible under Standard User privileges."
      : null;

  return (
    <div className="space-y-4">
      {/* Query Bar */}
      <form
        onSubmit={handleSubmit}
        className="space-y-3 rounded-xl border border-[var(--border-subtle)] bg-[var(--surface-raised)] p-3.5"
      >
        {batchPaths.length > 1 ? (
          <div className="space-y-2 rounded-lg bg-[var(--signal-info-soft)] px-3 py-2 text-xs text-[var(--ink-primary)]">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <span className="font-medium tabular-nums">
                Inspecting {batchPaths.length} locked paths from Hygiene
              </span>
              <div className="flex items-center gap-1.5">
                <button
                  type="button"
                  aria-expanded={showBatchPaths}
                  onClick={() => setShowBatchPaths((prev) => !prev)}
                  className="inline-flex cursor-pointer items-center gap-1 rounded px-1.5 py-0.5 text-xs font-medium text-[var(--ink-secondary)] hover:bg-[var(--surface-hover)] hover:text-[var(--ink-primary)]"
                >
                  {showBatchPaths ? "Hide paths" : "Show paths"}
                  <ChevronDown
                    aria-hidden="true"
                    className={`h-3 w-3 transition-transform duration-150 ${showBatchPaths ? "rotate-180" : ""}`}
                  />
                </button>
                <button
                  type="button"
                  onClick={() => {
                    setShowBatchPaths(false);
                    onClearBatch();
                  }}
                  className="inline-flex cursor-pointer items-center gap-1 rounded px-1.5 py-0.5 text-xs font-medium text-[var(--ink-secondary)] hover:bg-[var(--surface-hover)] hover:text-[var(--ink-primary)]"
                >
                  <X aria-hidden="true" className="h-3 w-3" />
                  Clear batch
                </button>
              </div>
            </div>
            {showBatchPaths ? (
              <ul className="caliber-scroll max-h-28 space-y-1 overflow-y-auto border-t border-[color-mix(in_oklab,var(--signal-info)_20%,transparent)] pt-2 font-mono text-xs text-[var(--ink-secondary)]">
                {batchPaths.map((path) => (
                  <li key={path} className="truncate" title={path}>
                    {path}
                  </li>
                ))}
              </ul>
            ) : null}
          </div>
        ) : null}

        <div className="flex flex-wrap items-center gap-2">
          <div className="relative min-w-[220px] flex-1">
            <Search
              aria-hidden="true"
              className="pointer-events-none absolute top-1/2 left-2.5 h-3.5 w-3.5 -translate-y-1/2 text-[var(--ink-muted)]"
            />
            <input
              type="text"
              aria-label="File or folder path to inspect"
              value={inputText}
              disabled={checking || picking}
              onChange={(event) => onInputTextChange(event.target.value)}
              placeholder="Paste a file or folder path (e.g. C:\Dev\project\target)..."
              className="w-full rounded-lg border border-[var(--border-default)] bg-[var(--surface)] py-1.5 pr-3 pl-8 font-mono text-[0.8125rem] text-[var(--ink-primary)] placeholder:font-sans placeholder:text-[var(--ink-muted)] focus:border-[var(--accent)] disabled:opacity-60"
            />
          </div>

          <button
            type="button"
            disabled={checking || picking}
            onClick={() => onPickPath(false)}
            className="caliber-pressable inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-[var(--border-default)] bg-[var(--surface)] px-2.5 py-1.5 text-[0.8125rem] font-medium text-[var(--ink-primary)] hover:bg-[var(--surface-hover)] disabled:cursor-not-allowed disabled:opacity-50"
          >
            <FileSearch aria-hidden="true" className="h-3.5 w-3.5" />
            Browse File
          </button>

          <button
            type="button"
            disabled={checking || picking}
            onClick={() => onPickPath(true)}
            className="caliber-pressable inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-[var(--border-default)] bg-[var(--surface)] px-2.5 py-1.5 text-[0.8125rem] font-medium text-[var(--ink-primary)] hover:bg-[var(--surface-hover)] disabled:cursor-not-allowed disabled:opacity-50"
          >
            <FolderSearch aria-hidden="true" className="h-3.5 w-3.5" />
            Browse Folder
          </button>

          <button
            type="submit"
            disabled={!canSubmit}
            className="caliber-pressable inline-flex cursor-pointer items-center gap-1.5 rounded-lg bg-[var(--accent-solid)] px-3.5 py-1.5 text-[0.8125rem] font-medium text-[var(--accent-on-solid)] hover:bg-[var(--accent-solid-hover)] disabled:cursor-not-allowed disabled:opacity-50"
          >
            <Lock aria-hidden="true" className="h-3.5 w-3.5" />
            Check Locks
          </button>
        </div>
      </form>

      {/* Error state */}
      {error ? (
        <div className="space-y-2">
          <ErrorBanner
            error={error}
            onDismiss={onClearError}
            dismissLabel="Dismiss file lock error"
          />
          <div className="flex justify-end">
            <button
              type="button"
              disabled={checking}
              onClick={onRecheck}
              className="caliber-pressable inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-[var(--border-default)] bg-[var(--surface-raised)] px-3 py-1.5 text-[0.8125rem] font-medium text-[var(--ink-primary)] hover:bg-[var(--surface-hover)] disabled:opacity-50"
            >
              <RefreshCw aria-hidden="true" className="h-3.5 w-3.5" />
              Retry
            </button>
          </div>
        </div>
      ) : null}

      {/* Loading state */}
      {checking ? (
        <div
          aria-busy="true"
          aria-label="Inspecting file locks"
          className="divide-y divide-[var(--border-subtle)] overflow-hidden rounded-xl border border-[var(--border-subtle)] bg-[var(--surface-raised)]"
        >
          {[0, 1, 2].map((index) => (
            <div
              key={index}
              className="flex items-center justify-between gap-4 px-4 py-3.5"
            >
              <div className="space-y-1.5">
                <div className="caliber-skeleton h-4 w-48 rounded-md" />
                <div className="caliber-skeleton h-3 w-72 rounded-md" />
              </div>
              <div className="flex items-center gap-2">
                <div className="caliber-skeleton h-4 w-14 rounded-md" />
                <div className="caliber-skeleton h-7 w-24 rounded-md" />
              </div>
            </div>
          ))}
        </div>
      ) : !report ? (
        /* Initial Empty State */
        <div className="rounded-xl border border-dashed border-[var(--border-default)] bg-[var(--well)]/60 px-6 py-10 text-center">
          <p className="text-[0.875rem] font-medium text-[var(--ink-primary)]">
            Inspect file or folder locks without kernel drivers
          </p>
          <p className="mx-auto mt-1 max-w-[58ch] text-[0.8125rem] text-[var(--ink-muted)]">
            Paste any file or build folder path above, pick one with{" "}
            <strong className="text-[var(--ink-primary)]">Browse File</strong> /{" "}
            <strong className="text-[var(--ink-primary)]">Browse Folder</strong>,
            or run{" "}
            <code className="rounded bg-[var(--surface-raised)] px-1.5 py-0.5 font-mono text-xs text-[var(--ink-primary)]">
              lock &lt;path&gt;
            </code>{" "}
            from the Command Palette.
          </p>
        </div>
      ) : (
        <div className="space-y-3">
          {/* Summary Strip */}
          <div className="flex flex-wrap items-center justify-between gap-2 text-[0.8125rem] text-[var(--ink-muted)] tabular-nums">
            <div className="flex min-w-0 flex-wrap items-center gap-x-1.5 gap-y-0.5">
              <span>
                Checked{" "}
                <strong className="font-mono text-[var(--ink-primary)]">
                  {report.registeredFileCount}
                </strong>{" "}
                {report.registeredFileCount === 1 ? "file" : "files"} ·{" "}
                <strong className="font-mono text-[var(--ink-primary)]">
                  {report.holders.length}
                </strong>{" "}
                {report.holders.length === 1
                  ? "locking process"
                  : "locking processes"}{" "}
                found
              </span>
              {inspectedPaths.length === 1 ? (
                <span
                  className="max-w-[38ch] truncate font-mono text-xs text-[var(--ink-secondary)]"
                  title={inspectedPaths[0]}
                >
                  · {inspectedPaths[0]}
                </span>
              ) : inspectedPaths.length > 1 ? (
                <span className="text-xs text-[var(--ink-secondary)]">
                  · {inspectedPaths.length} paths
                </span>
              ) : null}
            </div>

            <button
              type="button"
              disabled={checking}
              onClick={onRecheck}
              className="caliber-pressable inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-[var(--border-default)] bg-[var(--surface-raised)] px-2.5 py-1 text-xs font-medium text-[var(--ink-primary)] hover:bg-[var(--surface-hover)] disabled:opacity-50"
            >
              <RefreshCw aria-hidden="true" className="h-3 w-3" />
              Re-check
            </button>
          </div>

          {/* Degraded / Skipped Notes */}
          {degradedNotes.length > 0 ? (
            <div
              role="status"
              className="flex items-start gap-2.5 rounded-xl border border-[color-mix(in_oklab,var(--signal-warn)_30%,transparent)] bg-[var(--signal-warn-soft)] px-3.5 py-3 text-[0.8125rem] text-[var(--ink-secondary)]"
            >
              <Info
                aria-hidden="true"
                className="mt-0.5 h-4 w-4 shrink-0 text-[var(--signal-warn)]"
              />
              <ul className="space-y-1">
                {degradedNotes.map((note) => (
                  <li key={note}>{note}</li>
                ))}
              </ul>
            </div>
          ) : null}

          {/* Calm No-Locks Result */}
          {emptyLockNote ? (
            <div
              role="status"
              className="flex items-start gap-2.5 rounded-xl border border-[var(--border-subtle)] bg-[var(--well)]/50 px-4 py-4 text-[0.8125rem]"
            >
              <CheckCircle2
                aria-hidden="true"
                className="mt-0.5 h-4 w-4 shrink-0 text-[var(--signal-ok)]"
              />
              <div className="space-y-1">
                <p className="font-medium text-[var(--ink-primary)]">
                  No open file locks found
                </p>
                <p className="max-w-[65ch] text-[var(--ink-secondary)]">
                  {emptyLockNote}
                </p>
              </div>
            </div>
          ) : null}

          {/* Ready Holders Table */}
          {report.holders.length > 0 ? (
            <div className="caliber-scroll overflow-x-auto rounded-xl border border-[var(--border-subtle)] bg-[var(--surface-raised)]">
              <table className="w-full border-collapse text-left text-[0.8125rem]">
                <caption className="sr-only">
                  Processes currently holding open locks on the inspected paths
                </caption>
                <thead className="bg-[var(--well)] shadow-[inset_0_-1px_0_var(--border-subtle)]">
                  <tr className="text-xs font-medium tracking-[0.04em] text-[var(--ink-muted)] uppercase">
                    <th scope="col" className="px-3.5 py-2.5">
                      Process
                    </th>
                    <th scope="col" className="px-3 py-2.5 text-right">
                      PID
                    </th>
                    <th scope="col" className="px-3 py-2.5">
                      Type
                    </th>
                    <th
                      scope="col"
                      className="caliber-pinned-actions px-3.5 py-2.5 text-right"
                    >
                      Actions
                    </th>
                  </tr>
                </thead>
                <tbody className="divide-y divide-[var(--border-subtle)]">
                  {report.holders.map((holder) => {
                    const readOnly = holder.protected || holder.accessLimited;
                    const disabledReason = holder.protected
                      ? (holder.protectedReason ?? "Protected system process")
                      : holder.accessLimited
                        ? "Requires administrator privileges"
                        : undefined;
                    const typeLabel =
                      LOCK_APP_TYPE_LABELS[holder.appType] ?? "Unknown";

                    return (
                      <tr
                        key={`${holder.pid}-${holder.creationTime ?? "none"}`}
                        className="hover:bg-[var(--surface-hover)]/50"
                      >
                        <td className="w-full max-w-0 min-w-[200px] px-3.5 py-2.5">
                          <div className="flex min-w-0 items-center gap-2">
                            <ProcessIcon
                              name={holder.processName}
                              iconSrc={getIcon ? getIcon(holder.exePath) : null}
                              protectedProcess={holder.protected}
                            />
                            <div className="min-w-0 flex-1">
                              <div className="flex min-w-0 flex-wrap items-center gap-1.5">
                                <span className="truncate font-medium text-[var(--ink-primary)]">
                                  {holder.displayName}
                                </span>
                                {holder.displayName.toLowerCase() !==
                                holder.processName.toLowerCase() ? (
                                  <span className="truncate font-mono text-xs text-[var(--ink-muted)]">
                                    {holder.processName}
                                  </span>
                                ) : null}
                                {holder.serviceName ? (
                                  <span className="shrink-0 rounded border border-[var(--border-subtle)] bg-[var(--well)] px-1.5 py-0.5 font-mono text-xs leading-none text-[var(--ink-secondary)]">
                                    {holder.serviceName}
                                  </span>
                                ) : null}
                                {holder.tamed ? (
                                  <span className="inline-flex shrink-0 items-center gap-1 rounded-full border border-[color-mix(in_oklab,var(--signal-ok)_32%,transparent)] bg-[var(--signal-ok-soft)] px-1.5 py-0.5 text-xs leading-none font-medium text-[var(--signal-ok)]">
                                    <Leaf
                                      aria-hidden="true"
                                      className="h-2.5 w-2.5"
                                    />
                                    Efficiency
                                  </span>
                                ) : null}
                                {holder.protected ? (
                                  <span
                                    title={disabledReason}
                                    className="inline-flex shrink-0 items-center gap-1 rounded-full border border-[var(--border-subtle)] bg-[var(--well)] px-1.5 py-0.5 text-xs leading-none text-[var(--ink-muted)]"
                                  >
                                    <Shield
                                      aria-hidden="true"
                                      className="h-2.5 w-2.5"
                                    />
                                    Protected
                                  </span>
                                ) : holder.accessLimited ? (
                                  <span
                                    title={disabledReason}
                                    className="inline-flex shrink-0 items-center gap-1 rounded-full border border-[var(--border-subtle)] bg-[var(--well)] px-1.5 py-0.5 text-xs leading-none text-[var(--ink-muted)]"
                                  >
                                    <Lock
                                      aria-hidden="true"
                                      className="h-2.5 w-2.5"
                                    />
                                    Read-only
                                  </span>
                                ) : null}
                              </div>
                              {holder.commandLine || holder.exePath ? (
                                <p
                                  className="mt-0.5 truncate font-mono text-xs text-[var(--ink-muted)]"
                                  title={
                                    holder.commandLine ??
                                    holder.exePath ??
                                    undefined
                                  }
                                >
                                  {holder.commandLine ?? holder.exePath}
                                </p>
                              ) : null}
                            </div>
                          </div>
                        </td>
                        <td className="whitespace-nowrap px-3 py-2.5 text-right font-mono tabular-nums text-[var(--ink-secondary)]">
                          {holder.pid}
                        </td>
                        <td className="whitespace-nowrap px-3 py-2.5 text-[var(--ink-secondary)]">
                          {typeLabel}
                        </td>
                        <td className="caliber-pinned-actions whitespace-nowrap px-3.5 py-2.5 text-right">
                          <div className="inline-flex items-center justify-end gap-1.5">
                            <button
                              type="button"
                              title={`Focus ${holder.processName} (PID ${holder.pid}) in Processes`}
                              aria-label={`Focus ${holder.processName} PID ${holder.pid} in Processes`}
                              onClick={() => onFocusProcess(holder)}
                              className="caliber-pressable inline-flex h-7 w-7 cursor-pointer items-center justify-center rounded-md border border-[var(--border-subtle)] bg-[var(--surface)] text-[var(--ink-secondary)] hover:border-[var(--border-default)] hover:bg-[var(--surface-hover)] hover:text-[var(--ink-primary)]"
                            >
                              <Crosshair
                                aria-hidden="true"
                                className="h-3.5 w-3.5"
                              />
                            </button>
                            <button
                              type="button"
                              disabled={readOnly || isBusy}
                              aria-pressed={holder.tamed}
                              title={
                                disabledReason ??
                                (holder.tamed
                                  ? `Untame ${holder.processName} (PID ${holder.pid}) and restore normal priority`
                                  : `Tame ${holder.processName} (PID ${holder.pid}) into Efficiency mode`)
                              }
                              aria-label={
                                holder.tamed
                                  ? `Restore normal priority for ${holder.processName} PID ${holder.pid}`
                                  : `Enable Efficiency mode for ${holder.processName} PID ${holder.pid}`
                              }
                              onClick={() => onToggleTame(holder)}
                              className={
                                holder.tamed
                                  ? "caliber-pressable inline-flex h-7 w-7 cursor-pointer items-center justify-center rounded-md border border-[color-mix(in_oklab,var(--signal-ok)_38%,transparent)] bg-[var(--signal-ok-soft)] text-[var(--signal-ok)] hover:bg-[color-mix(in_oklab,var(--signal-ok)_20%,transparent)] disabled:cursor-not-allowed disabled:opacity-45"
                                  : "caliber-pressable inline-flex h-7 w-7 cursor-pointer items-center justify-center rounded-md border border-[var(--border-subtle)] bg-[var(--surface)] text-[var(--ink-secondary)] hover:border-[var(--border-default)] hover:bg-[var(--surface-hover)] hover:text-[var(--ink-primary)] disabled:cursor-not-allowed disabled:opacity-40"
                              }
                            >
                              <Leaf
                                aria-hidden="true"
                                className="h-3.5 w-3.5"
                              />
                            </button>
                            <button
                              type="button"
                              disabled={!holder.exePath || isBusy}
                              title={
                                holder.exePath
                                  ? "Reveal executable in File Explorer"
                                  : "Executable path unavailable"
                              }
                              aria-label={`Open folder for ${holder.processName} PID ${holder.pid}`}
                              onClick={() => onRevealFolder(holder.pid)}
                              className="caliber-pressable inline-flex h-7 w-7 cursor-pointer items-center justify-center rounded-md border border-[var(--border-subtle)] bg-[var(--surface)] text-[var(--ink-secondary)] hover:border-[var(--border-default)] hover:bg-[var(--surface-hover)] hover:text-[var(--ink-primary)] disabled:cursor-not-allowed disabled:opacity-40"
                            >
                              <FolderOpen
                                aria-hidden="true"
                                className="h-3.5 w-3.5"
                              />
                            </button>
                            <button
                              type="button"
                              disabled={readOnly || isBusy}
                              title={
                                disabledReason ??
                                `Terminate ${holder.processName} (PID ${holder.pid})`
                              }
                              aria-label={`Terminate ${holder.processName} PID ${holder.pid}`}
                              onClick={() =>
                                onRequestTerminate({
                                  pid: holder.pid,
                                  name: holder.processName,
                                  creationTime: holder.creationTime,
                                  exePath: holder.exePath,
                                  ports: [],
                                })
                              }
                              className="caliber-pressable inline-flex h-7 w-7 cursor-pointer items-center justify-center rounded-md border border-[color-mix(in_oklab,var(--signal-danger)_35%,transparent)] bg-[var(--signal-danger-soft)] text-[var(--signal-danger)] hover:bg-[color-mix(in_oklab,var(--signal-danger)_20%,transparent)] disabled:cursor-not-allowed disabled:border-[var(--border-subtle)] disabled:bg-[var(--well)] disabled:text-[var(--ink-muted)] disabled:opacity-55"
                            >
                              <Skull
                                aria-hidden="true"
                                className="h-3.5 w-3.5"
                              />
                            </button>
                          </div>
                        </td>
                      </tr>
                    );
                  })}
                </tbody>
              </table>
            </div>
          ) : null}
        </div>
      )}
    </div>
  );
}
