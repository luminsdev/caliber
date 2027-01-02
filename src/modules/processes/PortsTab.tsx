import { useCallback, useEffect, useId, useMemo, useRef, useState } from "react";
import {
  ArrowDown,
  ArrowUp,
  Crosshair,
  FolderOpen,
  Lock,
  Shield,
} from "lucide-react";
import type { PortBinding, ProcessInfo } from "@/shared/ipc";
import {
  createPortOwnerLookup,
  describePortOwnerContext,
  type PortOwner,
} from "./portOwner";
import { EndProcessButton } from "./EndProcessButton";
import { ProcessIcon } from "./ProcessIcon";
import { revealFocusedControl } from "./revealFocusedControl";
import type { TerminateTarget } from "./TerminateDialog";

type PortSortKey = "port" | "address" | "process" | "pid";
type SortDirection = "asc" | "desc";

const collator = new Intl.Collator(undefined, {
  numeric: true,
  sensitivity: "base",
});

// PID drops out as the workspace narrows, unless the table is sorted by it.
const PID_COLUMN_HIDE_CLASS = "@max-[800px]:hidden";
// Then Address moves under the port, so that the owner process stays in view.
const ADDRESS_COLUMN_HIDE_CLASS = "@max-[560px]:hidden";

const SORT_LABELS: Record<PortSortKey, string> = {
  port: "Port",
  address: "Address",
  process: "Owner Process",
  pid: "PID",
};

export interface PortsTabProps {
  ports: PortBinding[];
  processes: ProcessInfo[];
  query: string;
  busyAction: string | null;
  getIcon?: (exePath: string | null | undefined) => string | null;
  onRequestIcons?: (exePaths: readonly (string | null | undefined)[]) => void;
  onFocusProcess: (pid: number, processName: string) => void;
  onRevealFolder: (pid: number) => void;
  onRequestTerminate: (target: TerminateTarget) => void;
  onInteractionPauseChange?: (paused: boolean) => void;
}

function matchesPortTokens(
  owner: PortOwner,
  binding: PortBinding,
  tokens: readonly string[],
): boolean {
  if (tokens.length === 0) return true;
  const identity =
    `${binding.localPort} ${binding.protocol} ${binding.localAddr} ${binding.pid} ${binding.processName} ${binding.exePath ?? ""}`.toLowerCase();
  const context =
    `${owner.commandLine ?? ""} ${owner.parent.kind === "running" ? owner.parent.name : ""}`.toLowerCase();
  // A bare number asks for a port or PID, so it must not match command arguments.
  return tokens.every(
    (tok) =>
      identity.includes(tok) || (!/^\d+$/.test(tok) && context.includes(tok)),
  );
}

function comparePortBindings(
  a: PortBinding,
  b: PortBinding,
  sortKey: PortSortKey,
  sortDir: SortDirection,
): number {
  const factor = sortDir === "asc" ? 1 : -1;
  let primary: number;
  if (sortKey === "port") {
    primary = a.localPort - b.localPort;
  } else if (sortKey === "pid") {
    primary = a.pid - b.pid;
  } else if (sortKey === "address") {
    primary = collator.compare(a.localAddr, b.localAddr);
  } else {
    primary = collator.compare(a.processName, b.processName);
  }
  if (primary !== 0) {
    return primary * factor;
  }
  if (a.localPort !== b.localPort) {
    return a.localPort - b.localPort;
  }
  const protoCmp = collator.compare(a.protocol, b.protocol);
  if (protoCmp !== 0) {
    return protoCmp;
  }
  const addrCmp = collator.compare(a.localAddr, b.localAddr);
  if (addrCmp !== 0) {
    return addrCmp;
  }
  return a.pid - b.pid;
}

export function PortsTab({
  ports,
  processes,
  query,
  busyAction,
  getIcon,
  onRequestIcons,
  onFocusProcess,
  onRevealFolder,
  onRequestTerminate,
  onInteractionPauseChange,
}: PortsTabProps) {
  const captionId = useId();
  const [sortKey, setSortKey] = useState<PortSortKey>("port");
  const [sortDir, setSortDir] = useState<SortDirection>("asc");
  const [sortAnnouncement, setSortAnnouncement] = useState("");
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
    const filtered: Array<{
      key: string;
      binding: PortBinding;
      owner: PortOwner;
    }> = [];
    const findOwner = createPortOwnerLookup(processes);

    for (const binding of ports) {
      const owner = findOwner(binding);
      if (!matchesPortTokens(owner, binding, tokens)) {
        continue;
      }
      const baseKey = `${binding.protocol}-${binding.localAddr}-${binding.localPort}-${binding.pid}-${binding.state}`;
      const count = seen.get(baseKey) ?? 0;
      seen.set(baseKey, count + 1);
      const key = count === 0 ? baseKey : `${baseKey}#${count}`;
      filtered.push({ key, binding, owner });
    }

    filtered.sort((a, b) =>
      comparePortBindings(a.binding, b.binding, sortKey, sortDir),
    );
    return filtered;
  }, [ports, processes, normalized, sortKey, sortDir]);

  const handleSort = (nextKey: PortSortKey) => {
    const nextDir: SortDirection =
      nextKey === sortKey ? (sortDir === "asc" ? "desc" : "asc") : "asc";
    setSortKey(nextKey);
    setSortDir(nextDir);
    setSortAnnouncement(
      `Sorted by ${SORT_LABELS[nextKey]}, ${nextDir === "asc" ? "ascending" : "descending"}, ${keyedRows.length} rows`,
    );
  };

  const renderSortIcon = (col: PortSortKey) => {
    if (sortKey !== col) return null;
    return sortDir === "asc" ? (
      <ArrowUp aria-hidden="true" className="h-3.5 w-3.5 shrink-0" />
    ) : (
      <ArrowDown aria-hidden="true" className="h-3.5 w-3.5 shrink-0" />
    );
  };

  const reconcileFocus = useCallback((container: HTMLElement | null) => {
    if (!focusedRef.current) return;
    const activeEl =
      typeof document !== "undefined" ? document.activeElement : null;
    if (!container || !activeEl || !container.contains(activeEl)) {
      focusedRef.current = false;
      onPauseChangeRef.current?.(false);
    }
  }, []);

  const prevKeyedRowsRef = useRef(keyedRows);
  useEffect(() => {
    if (prevKeyedRowsRef.current === keyedRows) return;
    prevKeyedRowsRef.current = keyedRows;
    reconcileFocus(containerRef.current);
  }, [keyedRows, reconcileFocus]);

  // Reconcile detached DOM focus when a focused action button becomes disabled during an action
  // (Chromium/WebView2 drops focus to document.body without firing blur on the table region).
  const prevBusyActionRef = useRef(busyAction);
  useEffect(() => {
    if (prevBusyActionRef.current === busyAction) return;
    prevBusyActionRef.current = busyAction;
    reconcileFocus(containerRef.current);
  }, [busyAction, reconcileFocus]);

  useEffect(() => {
    if (!onRequestIcons || keyedRows.length === 0) return;
    onRequestIcons(keyedRows.map(({ binding }) => binding.exePath));
  }, [onRequestIcons, keyedRows]);

  if (keyedRows.length === 0) {
    return (
      <div className="rounded-xl border border-[var(--border-subtle)] bg-[var(--group)] px-6 py-10 text-center">
        <p className="text-[0.9375rem] font-medium text-[var(--ink-primary)]">
          {normalized
            ? `No listening ports match "${query.trim()}"`
            : "No active listening TCP/UDP ports found"}
        </p>
        <p className="mt-1 text-[0.875rem] text-[var(--ink-muted)]">
          Try a port number such as <code className="font-mono">3000</code>,{" "}
          <code className="font-mono">5173</code>, or a process name like{" "}
          <code className="font-mono">node</code>.
        </p>
      </div>
    );
  }

  return (
    <>
      <div role="status" className="sr-only">
        {sortAnnouncement}
      </div>
      <div
        ref={tableRegionRef}
        tabIndex={0}
        role="region"
        aria-labelledby={captionId}
        onFocusCapture={(event) => {
          revealFocusedControl(event.currentTarget, event.target);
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
        className="caliber-table-region caliber-scroll max-h-[min(64vh,640px)] overflow-x-auto overflow-y-auto rounded-xl border border-[var(--border-subtle)] bg-[var(--group)]"
      >
        <table className="w-full border-collapse text-left text-[0.875rem]">
          <caption id={captionId} className="sr-only">
            Active listening TCP and UDP ports with address, owner process and
            its command line and parent, PID, and actions
          </caption>
          <thead className="sticky top-0 z-10 bg-[var(--group)] shadow-[inset_0_-1px_0_var(--border-subtle)]">
            <tr className="text-[0.875rem] font-medium text-[var(--ink-muted)] [&>th]:font-medium">
              <th
                scope="col"
                aria-sort={
                  sortKey === "port"
                    ? sortDir === "asc"
                      ? "ascending"
                      : "descending"
                    : undefined
                }
                className="bg-[var(--group)] px-3.5 py-2.5 @max-[1000px]:px-2"
              >
                <button
                  type="button"
                  aria-description="Sortable"
                  onClick={() => handleSort("port")}
                  className="inline-flex cursor-pointer items-center gap-1 hover:text-[var(--ink-primary)]"
                >
                  Port
                  {renderSortIcon("port")}
                </button>
              </th>
              <th
                scope="col"
                aria-sort={
                  sortKey === "address"
                    ? sortDir === "asc"
                      ? "ascending"
                      : "descending"
                    : undefined
                }
                className={`bg-[var(--group)] px-3.5 py-2.5 @max-[1000px]:px-2 ${
                  sortKey === "address" ? "" : ADDRESS_COLUMN_HIDE_CLASS
                }`}
              >
                <button
                  type="button"
                  aria-description="Sortable"
                  onClick={() => handleSort("address")}
                  className="inline-flex cursor-pointer items-center gap-1 hover:text-[var(--ink-primary)]"
                >
                  Address
                  {renderSortIcon("address")}
                </button>
              </th>
              <th
                scope="col"
                aria-sort={
                  sortKey === "process"
                    ? sortDir === "asc"
                      ? "ascending"
                      : "descending"
                    : undefined
                }
                className="w-full max-w-0 min-w-[190px] bg-[var(--group)] px-3.5 py-2.5 @max-[1000px]:px-2 @max-[730px]:min-w-[160px] @max-[460px]:min-w-[132px]"
              >
                <button
                  type="button"
                  aria-description="Sortable"
                  onClick={() => handleSort("process")}
                  className="inline-flex cursor-pointer items-center gap-1 hover:text-[var(--ink-primary)]"
                >
                  Owner Process
                  {renderSortIcon("process")}
                </button>
              </th>
              <th
                scope="col"
                aria-sort={
                  sortKey === "pid"
                    ? sortDir === "asc"
                      ? "ascending"
                      : "descending"
                    : undefined
                }
                className={`bg-[var(--group)] px-3.5 py-2.5 text-right @max-[1000px]:px-2 ${
                  sortKey === "pid" ? "" : PID_COLUMN_HIDE_CLASS
                }`}
              >
                <button
                  type="button"
                  aria-description="Sortable"
                  onClick={() => handleSort("pid")}
                  className="inline-flex cursor-pointer items-center justify-end gap-1 hover:text-[var(--ink-primary)]"
                >
                  PID
                  {renderSortIcon("pid")}
                </button>
              </th>
              <th
                scope="col"
                className="caliber-pinned-actions px-3.5 py-2.5 text-right @max-[1000px]:px-2"
              >
                Actions
              </th>
            </tr>
          </thead>
          <tbody className="divide-y divide-[var(--border-subtle)]">
            {keyedRows.map(({ key, binding, owner }) => {
              const ownerDetail = owner.commandArguments ?? binding.exePath;
              const pidPorts = [
                ...new Set(
                  ports
                    .filter((item) => item.pid === binding.pid)
                    .map((item) => item.localPort),
                ),
              ].sort((a, b) => a - b);

              return (
                <tr
                  key={key}
                  className="transition-colors duration-100 hover:bg-[var(--surface-hover)]/50"
                >
                  <td className="whitespace-nowrap px-3.5 py-2.5 @max-[1000px]:px-2">
                    <div className="flex items-center gap-2">
                      <span className="text-[0.9375rem] font-semibold tabular-nums text-[var(--accent)]">
                        :{binding.localPort}
                      </span>
                      <span className="rounded-md bg-[var(--fill)] px-1.5 py-0.5 font-mono text-[0.875rem] text-[var(--ink-secondary)]">
                        {binding.protocol}
                      </span>
                    </div>
                    {sortKey === "address" ? null : (
                      <p className="mt-0.5 hidden max-w-[104px] text-xs break-all whitespace-normal text-[var(--ink-secondary)] @max-[560px]:block">
                        {binding.localAddr}
                      </p>
                    )}
                  </td>
                  <td
                    className={`px-3.5 py-2.5 text-[0.875rem] tabular-nums text-[var(--ink-secondary)] @max-[1000px]:px-2 ${
                      sortKey === "address" ? "" : ADDRESS_COLUMN_HIDE_CLASS
                    }`}
                  >
                    <div className="w-max max-w-[152px] break-all @max-[900px]:max-w-[116px] @max-[730px]:max-w-[100px]">
                      {binding.localAddr}
                    </div>
                  </td>
                  <td className="w-full max-w-0 min-w-[190px] px-3.5 py-2.5 @max-[1000px]:px-2 @max-[730px]:min-w-[160px] @max-[460px]:min-w-[132px]">
                    <div className="flex min-w-0 items-center gap-2">
                      <ProcessIcon
                        name={binding.processName}
                        iconSrc={getIcon ? getIcon(binding.exePath) : null}
                        protectedProcess={binding.protected}
                      />
                      <div className="min-w-0 flex-1">
                        <div className="flex min-w-0 items-center gap-1.5">
                          <span
                            title={
                              binding.protected
                                ? `${binding.processName} · Protected`
                                : binding.accessLimited
                                  ? `${binding.processName} · Read-only`
                                  : binding.processName
                            }
                            className="max-w-full shrink-0 truncate font-medium text-[var(--ink-primary)]"
                          >
                            {binding.processName}
                          </span>
                          <div className="caliber-badge-run">
                            {binding.protected ? (
                              <span
                                title={
                                  binding.protectedReason ??
                                  "Protected system process"
                                }
                                className="inline-flex shrink-0 items-center gap-1 rounded-full bg-[var(--fill)] px-1.5 py-0.5 text-xs font-medium text-[var(--ink-muted)]"
                              >
                                <Shield aria-hidden="true" className="h-3 w-3" />
                                Protected
                              </span>
                            ) : binding.accessLimited ? (
                              <span
                                title="Requires administrator privileges to modify"
                                className="inline-flex shrink-0 items-center gap-1 rounded-full bg-[var(--fill)] px-1.5 py-0.5 text-xs font-medium text-[var(--ink-muted)]"
                              >
                                <Lock aria-hidden="true" className="h-3 w-3" />
                                Read-only
                              </span>
                            ) : null}
                          </div>
                        </div>
                        {ownerDetail ? (
                          <p
                            className="mt-0.5 line-clamp-2 font-mono text-xs break-all text-[var(--ink-secondary)]"
                            title={owner.commandLine ?? ownerDetail}
                          >
                            {ownerDetail}
                          </p>
                        ) : null}
                        <p className="mt-0.5 text-xs text-[var(--ink-muted)]">
                          {describePortOwnerContext(owner)}
                        </p>
                      </div>
                    </div>
                  </td>
                  <td
                    className={`whitespace-nowrap px-3.5 py-2.5 text-right font-mono tabular-nums text-[var(--ink-secondary)] @max-[1000px]:px-2 ${
                      sortKey === "pid" ? "" : PID_COLUMN_HIDE_CLASS
                    }`}
                  >
                    {binding.pid}
                  </td>
                  <td className="caliber-pinned-actions whitespace-nowrap px-3.5 py-2.5 text-right @max-[1000px]:px-2">
                    <div className="inline-flex items-center gap-1.5">
                      <button
                        type="button"
                        title={`Focus ${binding.processName} (PID ${binding.pid}) in Processes`}
                        aria-label={`Focus ${binding.processName} PID ${binding.pid} in Processes`}
                        onClick={() =>
                          onFocusProcess(binding.pid, binding.processName)
                        }
                        className="caliber-pressable caliber-btn caliber-btn-icon caliber-btn-quiet caliber-btn-sm"
                      >
                        <Crosshair aria-hidden="true" className="h-4 w-4" />
                      </button>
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
                        className="caliber-pressable caliber-btn caliber-btn-icon caliber-btn-quiet caliber-btn-sm"
                      >
                        <FolderOpen aria-hidden="true" className="h-4 w-4" />
                      </button>
                      <EndProcessButton
                        target={{
                          pid: binding.pid,
                          name: binding.processName,
                          creationTime: binding.creationTime,
                          exePath: binding.exePath,
                          ports: pidPorts,
                          hasWindow: owner.hasWindow,
                        }}
                        disabled={
                          binding.protected ||
                          binding.accessLimited ||
                          busyAction !== null
                        }
                        disabledReason={
                          binding.protected
                            ? (binding.protectedReason ??
                              "Protected Windows process")
                            : binding.accessLimited
                              ? "Requires administrator privileges"
                              : undefined
                        }
                        showLabel
                        onRequest={onRequestTerminate}
                      />
                    </div>
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
      </div>
    </>
  );
}
