import { useCallback, useEffect, useMemo, useRef } from "react";
import { FolderOpen, Lock, Shield, Skull } from "lucide-react";
import type { PortBinding } from "@/shared/ipc";
import { ProcessIcon } from "./ProcessIcon";
import type { TerminateTarget } from "./TerminateDialog";

export interface PortsTabProps {
  ports: PortBinding[];
  query: string;
  busyAction: string | null;
  getIcon?: (exePath: string | null | undefined) => string | null;
  onRequestIcons?: (exePaths: readonly (string | null | undefined)[]) => void;
  onRevealFolder: (pid: number) => void;
  onRequestTerminate: (target: TerminateTarget) => void;
  onInteractionPauseChange?: (paused: boolean) => void;
}

function matchesPortTokens(
  binding: PortBinding,
  tokens: readonly string[],
): boolean {
  if (tokens.length === 0) return true;
  const haystack =
    `${binding.localPort} ${binding.protocol} ${binding.localAddr} ${binding.pid} ${binding.processName} ${binding.exePath ?? ""}`.toLowerCase();
  return tokens.every((tok) => haystack.includes(tok));
}

export function PortsTab({
  ports,
  query,
  busyAction,
  getIcon,
  onRequestIcons,
  onRevealFolder,
  onRequestTerminate,
  onInteractionPauseChange,
}: PortsTabProps) {
  const containerRef = useRef<HTMLDivElement | null>(null);
  const focusedRef = useRef(false);
  const onPauseChangeRef = useRef(onInteractionPauseChange);

  useEffect(() => {
    onPauseChangeRef.current = onInteractionPauseChange;
  }, [onInteractionPauseChange]);

  // React 19 ref cleanup fires whenever the table container unmounts (0 rows or tab switch).
  const tableRegionRef = useCallback((node: HTMLDivElement | null) => {
    containerRef.current = node;
    return () => {
      containerRef.current = null;
      focusedRef.current = false;
      onPauseChangeRef.current?.(false);
    };
  }, []);

  const normalized = query.trim().toLowerCase();

  const keyedRows = useMemo(() => {
    const tokens = normalized ? normalized.split(/\s+/).filter(Boolean) : [];
    const seen = new Map<string, number>();
    const result: Array<{ key: string; binding: PortBinding }> = [];

    for (const binding of ports) {
      if (tokens.length > 0 && !matchesPortTokens(binding, tokens)) {
        continue;
      }
      const baseKey = `${binding.protocol}-${binding.localAddr}-${binding.localPort}-${binding.pid}-${binding.state}`;
      const count = seen.get(baseKey) ?? 0;
      seen.set(baseKey, count + 1);
      const key = count === 0 ? baseKey : `${baseKey}#${count}`;
      result.push({ key, binding });
    }

    return result;
  }, [ports, normalized]);

  const prevKeyedRowsRef = useRef(keyedRows);
  useEffect(() => {
    if (prevKeyedRowsRef.current === keyedRows) return;
    prevKeyedRowsRef.current = keyedRows;
    if (!focusedRef.current) return;
    const container = containerRef.current;
    const activeEl =
      typeof document !== "undefined" ? document.activeElement : null;
    if (!container || !activeEl || !container.contains(activeEl)) {
      focusedRef.current = false;
      onPauseChangeRef.current?.(false);
    }
  }, [keyedRows]);

  useEffect(() => {
    if (!onRequestIcons || keyedRows.length === 0) return;
    onRequestIcons(keyedRows.map(({ binding }) => binding.exePath));
  }, [onRequestIcons, keyedRows]);

  if (keyedRows.length === 0) {
    return (
      <div className="rounded-xl border border-dashed border-[var(--border-default)] bg-[var(--well)]/60 px-6 py-10 text-center">
        <p className="text-[0.875rem] font-medium text-[var(--ink-primary)]">
          {normalized
            ? `No listening ports match "${query.trim()}"`
            : "No active listening TCP/UDP ports found"}
        </p>
        <p className="mt-1 text-[0.8125rem] text-[var(--ink-muted)]">
          Try a port number such as <code className="font-mono">3000</code>,{" "}
          <code className="font-mono">5173</code>, or a process name like{" "}
          <code className="font-mono">node</code>.
        </p>
      </div>
    );
  }

  return (
    <div
      ref={tableRegionRef}
      onFocusCapture={() => {
        focusedRef.current = true;
        onPauseChangeRef.current?.(true);
      }}
      onBlurCapture={(event) => {
        if (
          !event.currentTarget.contains(event.relatedTarget as Node | null)
        ) {
          focusedRef.current = false;
          onPauseChangeRef.current?.(false);
        }
      }}
      className="caliber-table-region overflow-x-auto rounded-xl border border-[var(--border-subtle)] bg-[var(--surface-raised)]"
    >
      <table className="w-full border-collapse text-left text-[0.8125rem]">
        <caption className="sr-only">
          Active listening TCP and UDP ports with address, owner process, PID,
          and actions
        </caption>
        <thead>
          <tr className="border-b border-[var(--border-subtle)] bg-[var(--well)] text-xs font-medium tracking-[0.04em] text-[var(--ink-muted)] uppercase">
            <th scope="col" className="px-3.5 py-2.5">
              Port
            </th>
            <th scope="col" className="px-3.5 py-2.5">
              Address
            </th>
            <th scope="col" className="px-3.5 py-2.5">
              Owner Process
            </th>
            <th scope="col" className="px-3.5 py-2.5 text-right">
              PID
            </th>
            <th scope="col" className="px-3.5 py-2.5 text-right">
              Actions
            </th>
          </tr>
        </thead>
        <tbody className="divide-y divide-[var(--border-subtle)]">
          {keyedRows.map(({ key, binding }) => {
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
                    <span className="font-mono text-[0.875rem] font-medium tabular-nums text-[var(--ink-primary)]">
                      :{binding.localPort}
                    </span>
                    <span className="rounded-md border border-[var(--border-subtle)] bg-[var(--well)] px-1.5 py-0.5 font-mono text-xs uppercase text-[var(--ink-secondary)]">
                      {binding.protocol}
                    </span>
                  </div>
                </td>
                <td className="whitespace-nowrap px-3.5 py-2.5 font-mono text-[0.8125rem] tabular-nums text-[var(--ink-secondary)]">
                  {binding.localAddr}
                </td>
                <td className="max-w-[300px] px-3.5 py-2.5">
                  <div className="flex min-w-0 items-center gap-2">
                    <ProcessIcon
                      name={binding.processName}
                      iconSrc={getIcon ? getIcon(binding.exePath) : null}
                      protectedProcess={binding.protected}
                    />
                    <div className="min-w-0 flex-1">
                      <div className="flex items-center gap-1.5">
                        <span className="truncate font-medium text-[var(--ink-primary)]">
                          {binding.processName}
                        </span>
                        {binding.protected ? (
                          <span
                            title={
                              binding.protectedReason ??
                              "Protected system process"
                            }
                            className="inline-flex shrink-0 items-center gap-1 rounded-full border border-[var(--border-subtle)] bg-[var(--well)] px-1.5 py-0.5 text-xs font-medium text-[var(--ink-muted)]"
                          >
                            <Shield aria-hidden="true" className="h-2.5 w-2.5" />
                            Protected
                          </span>
                        ) : binding.accessLimited ? (
                          <span
                            title="Requires administrator privileges to modify"
                            className="inline-flex shrink-0 items-center gap-1 rounded-full border border-[var(--border-subtle)] bg-[var(--well)] px-1.5 py-0.5 text-xs font-medium text-[var(--ink-muted)]"
                          >
                            <Lock aria-hidden="true" className="h-2.5 w-2.5" />
                            Read-only
                          </span>
                        ) : null}
                      </div>
                      {binding.exePath ? (
                        <p
                          className="mt-0.5 truncate font-mono text-xs text-[var(--ink-muted)]"
                          title={binding.exePath}
                        >
                          {binding.exePath}
                        </p>
                      ) : null}
                    </div>
                  </div>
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
                      onClick={() => {
                        const pidPorts = Array.from(
                          new Set(
                            ports
                              .filter((item) => item.pid === binding.pid)
                              .map((item) => item.localPort),
                          ),
                        ).sort((a, b) => a - b);
                        onRequestTerminate({
                          pid: binding.pid,
                          name: binding.processName,
                          creationTime: binding.creationTime,
                          exePath: binding.exePath,
                          ports:
                            pidPorts.length > 0 ? pidPorts : [binding.localPort],
                        });
                      }}
                      className="caliber-pressable inline-flex h-7 cursor-pointer items-center gap-1 rounded-md border border-[color-mix(in_oklab,var(--signal-danger)_35%,transparent)] bg-[var(--signal-danger-soft)] px-2 text-xs font-medium text-[var(--signal-danger)] hover:brightness-110 disabled:cursor-not-allowed disabled:border-[var(--border-subtle)] disabled:bg-[var(--well)] disabled:text-[var(--ink-muted)] disabled:opacity-55"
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
