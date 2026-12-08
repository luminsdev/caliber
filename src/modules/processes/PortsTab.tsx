import { FolderOpen, Lock, Shield, Skull } from "lucide-react";
import type { PortBinding } from "@/shared/ipc";
import type { TerminateTarget } from "./TerminateDialog";

export interface PortsTabProps {
  ports: PortBinding[];
  query: string;
  busyAction: string | null;
  onRevealFolder: (pid: number) => void;
  onRequestTerminate: (target: TerminateTarget) => void;
  onInteractionPauseChange?: (paused: boolean) => void;
}

function matchesPortQuery(binding: PortBinding, normalized: string): boolean {
  if (!normalized) return true;
  const tokens = normalized.split(/\s+/).filter(Boolean);
  const haystack =
    `${binding.localPort} ${binding.protocol} ${binding.localAddr} ${binding.pid} ${binding.processName} ${binding.exePath ?? ""}`.toLowerCase();
  return tokens.every((tok) => haystack.includes(tok));
}

export function PortsTab({
  ports,
  query,
  busyAction,
  onRevealFolder,
  onRequestTerminate,
  onInteractionPauseChange,
}: PortsTabProps) {
  const normalized = query.trim().toLowerCase();
  const filtered = ports.filter((binding) =>
    matchesPortQuery(binding, normalized),
  );

  if (filtered.length === 0) {
    return (
      <div className="rounded-xl border border-dashed border-[var(--border-default)] bg-[var(--well)]/60 px-6 py-10 text-center">
        <p className="text-[0.8125rem] font-medium text-[var(--ink-primary)]">
          {normalized
            ? `No listening ports match "${query.trim()}"`
            : "No active listening TCP/UDP ports found"}
        </p>
        <p className="mt-1 text-xs text-[var(--ink-muted)]">
          Try a port number such as <code className="font-mono">3000</code>,{" "}
          <code className="font-mono">5173</code>, or a process name like{" "}
          <code className="font-mono">node</code>.
        </p>
      </div>
    );
  }

  return (
    <div
      onMouseEnter={() => onInteractionPauseChange?.(true)}
      onMouseLeave={() => onInteractionPauseChange?.(false)}
      className="caliber-table-region overflow-x-auto rounded-xl border border-[var(--border-subtle)] bg-[var(--surface-raised)]"
    >
      <table className="w-full border-collapse text-left text-xs">
        <thead>
          <tr className="border-b border-[var(--border-subtle)] bg-[var(--well)]/55 text-[0.6875rem] font-medium tracking-[0.04em] text-[var(--ink-muted)] uppercase">
            <th className="px-3.5 py-2.5">Port</th>
            <th className="px-3.5 py-2.5">Address</th>
            <th className="px-3.5 py-2.5">Owner Process</th>
            <th className="px-3.5 py-2.5 text-right">PID</th>
            <th className="px-3.5 py-2.5 text-right">Actions</th>
          </tr>
        </thead>
        <tbody className="divide-y divide-[var(--border-subtle)]">
          {filtered.map((binding) => {
            const key = `${binding.protocol}-${binding.localAddr}-${binding.localPort}-${binding.pid}`;
            const cannotTerminate =
              binding.protected || binding.accessLimited || busyAction !== null;
            const terminateTitle = binding.protected
              ? (binding.protectedReason ?? "Protected Windows process")
              : binding.accessLimited
                ? "Requires administrator privileges"
                : `Terminate ${binding.processName} (PID ${binding.pid})`;

            return (
              <tr
                key={key}
                className="transition-colors duration-100 hover:bg-[var(--surface-hover)]/50"
              >
                <td className="whitespace-nowrap px-3.5 py-2.5">
                  <div className="flex items-center gap-2">
                    <span className="font-mono text-[0.8125rem] font-medium tabular-nums text-[var(--ink-primary)]">
                      :{binding.localPort}
                    </span>
                    <span className="rounded-md border border-[var(--border-subtle)] bg-[var(--well)] px-1.5 py-0.5 font-mono text-[0.6875rem] uppercase text-[var(--ink-secondary)]">
                      {binding.protocol}
                    </span>
                  </div>
                </td>
                <td className="whitespace-nowrap px-3.5 py-2.5 font-mono text-[0.75rem] tabular-nums text-[var(--ink-secondary)]">
                  {binding.localAddr}
                </td>
                <td className="max-w-[300px] px-3.5 py-2.5">
                  <div className="flex items-center gap-1.5">
                    <span className="truncate font-medium text-[var(--ink-primary)]">
                      {binding.processName}
                    </span>
                    {binding.protected ? (
                      <span
                        title={
                          binding.protectedReason ?? "Protected system process"
                        }
                        className="inline-flex shrink-0 items-center gap-1 rounded-full border border-[var(--border-subtle)] bg-[var(--well)] px-1.5 py-0.5 text-[0.6875rem] font-medium text-[var(--ink-muted)]"
                      >
                        <Shield aria-hidden="true" className="h-2.5 w-2.5" />
                        Protected
                      </span>
                    ) : binding.accessLimited ? (
                      <span
                        title="Requires administrator privileges to modify"
                        className="inline-flex shrink-0 items-center gap-1 rounded-full border border-[var(--border-subtle)] bg-[var(--well)] px-1.5 py-0.5 text-[0.6875rem] font-medium text-[var(--ink-muted)]"
                      >
                        <Lock aria-hidden="true" className="h-2.5 w-2.5" />
                        Read-only
                      </span>
                    ) : null}
                  </div>
                  {binding.exePath ? (
                    <p
                      className="mt-0.5 truncate font-mono text-[0.6875rem] text-[var(--ink-muted)]"
                      title={binding.exePath}
                    >
                      {binding.exePath}
                    </p>
                  ) : null}
                </td>
                <td className="whitespace-nowrap px-3.5 py-2.5 text-right font-mono tabular-nums text-[var(--ink-secondary)]">
                  {binding.pid}
                </td>
                <td className="whitespace-nowrap px-3.5 py-2.5 text-right">
                  <div className="inline-flex items-center gap-1.5">
                    <button
                      type="button"
                      disabled={!binding.exePath || busyAction !== null}
                      title={
                        binding.exePath
                          ? "Open executable folder in Explorer"
                          : "Executable path unavailable"
                      }
                      aria-label={`Open folder for ${binding.processName} PID ${binding.pid}`}
                      onClick={() => onRevealFolder(binding.pid)}
                      className="caliber-pressable inline-flex h-7 w-7 cursor-pointer items-center justify-center rounded-md border border-[var(--border-subtle)] bg-[var(--surface)] text-[var(--ink-secondary)] hover:border-[var(--border-default)] hover:bg-[var(--surface-hover)] hover:text-[var(--ink-primary)] disabled:cursor-not-allowed disabled:opacity-40"
                    >
                      <FolderOpen aria-hidden="true" className="h-3.5 w-3.5" />
                    </button>
                    <button
                      type="button"
                      disabled={cannotTerminate}
                      title={terminateTitle}
                      aria-label={`Terminate ${binding.processName} PID ${binding.pid}`}
                      onClick={() =>
                        onRequestTerminate({
                          pid: binding.pid,
                          name: binding.processName,
                          creationTime: binding.creationTime,
                          exePath: binding.exePath,
                          ports: [binding.localPort],
                        })
                      }
                      className="caliber-pressable inline-flex h-7 cursor-pointer items-center gap-1 rounded-md border border-[color-mix(in_oklab,var(--signal-danger)_35%,transparent)] bg-[var(--signal-danger-soft)] px-2 text-[0.6875rem] font-medium text-[var(--signal-danger)] hover:brightness-110 disabled:cursor-not-allowed disabled:border-[var(--border-subtle)] disabled:bg-[var(--well)] disabled:text-[var(--ink-muted)] disabled:opacity-55"
                    >
                      <Skull aria-hidden="true" className="h-3 w-3" />
                      Kill
                    </button>
                  </div>
                </td>
              </tr>
            );
          })}
        </tbody>
      </table>
    </div>
  );
}
