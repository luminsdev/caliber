import { useEffect, useState } from "react";
import {
  AppWindow,
  CornerDownLeft,
  Cpu,
  PictureInPicture2,
  Search,
  Sparkles,
  X,
  Zap,
} from "lucide-react";
import { commands } from "@/shared/ipc";
import { cn } from "@/shared/ui/cn";
import { Kbd } from "@/shared/ui/Kbd";

interface PaletteItem {
  id: string;
  label: string;
  description: string;
  group: "Actions" | "Upcoming";
  shortcut?: string;
  badge?: string;
  icon: typeof Zap;
  disabled?: boolean;
  run?: () => Promise<void>;
}

const PALETTE_ITEMS: readonly PaletteItem[] = [
  {
    id: "toggle-mini",
    label: "Toggle Mini Mode",
    description: "Show or hide the always-on-top compact telemetry overlay",
    group: "Actions",
    icon: PictureInPicture2,
    run: async () => {
      await commands.toggleWindow("mini");
      await commands.toggleWindow("palette");
    },
  },
  {
    id: "focus-main",
    label: "Toggle Main Workbench",
    description: "Show or hide the primary Caliber desktop window",
    group: "Actions",
    icon: AppWindow,
    run: async () => {
      await commands.toggleWindow("main");
      await commands.toggleWindow("palette");
    },
  },
  {
    id: "awake-2h",
    label: "awake 2h",
    description: "Keep Windows awake for 2 hours via SetThreadExecutionState",
    group: "Upcoming",
    badge: "M1",
    icon: Zap,
    disabled: true,
  },
  {
    id: "power-high",
    label: "power high",
    description: "Switch active Windows Power Plan to High Performance",
    group: "Upcoming",
    badge: "M1",
    icon: Zap,
    disabled: true,
  },
  {
    id: "port-3000",
    label: "port 3000",
    description: "Inspect TCP/UDP owner of port 3000 with guarded termination",
    group: "Upcoming",
    badge: "M2",
    icon: Cpu,
    disabled: true,
  },
  {
    id: "clean-caches",
    label: "clean cargo",
    description: "Run dry-run preview on safe local developer cache targets",
    group: "Upcoming",
    badge: "M2",
    icon: Sparkles,
    disabled: true,
  },
];

export function PaletteShell() {
  const [query, setQuery] = useState("");
  const [selectedIndex, setSelectedIndex] = useState(0);

  const normalized = query.trim().toLowerCase();
  const filtered = PALETTE_ITEMS.filter(
    (item) =>
      !normalized ||
      item.label.toLowerCase().includes(normalized) ||
      item.description.toLowerCase().includes(normalized),
  );

  const clampedIndex =
    filtered.length === 0 ? 0 : Math.min(selectedIndex, filtered.length - 1);

  const executeItem = (item: PaletteItem | undefined) => {
    if (!item || item.disabled || !item.run) return;
    void item.run();
  };

  useEffect(() => {
    document.title = "Caliber Command Palette";
    document.documentElement.classList.add("window-transparent");
    document.body.classList.add("window-transparent");

    return () => {
      document.documentElement.classList.remove("window-transparent");
      document.body.classList.remove("window-transparent");
    };
  }, []);

  const handleKeyDown = (event: React.KeyboardEvent) => {
    if (event.key === "Escape") {
      event.preventDefault();
      void commands.toggleWindow("palette");
      return;
    }
    if (event.key === "ArrowDown") {
      event.preventDefault();
      if (filtered.length > 0) {
        setSelectedIndex((prev) => (prev + 1) % filtered.length);
      }
      return;
    }
    if (event.key === "ArrowUp") {
      event.preventDefault();
      if (filtered.length > 0) {
        setSelectedIndex(
          (prev) => (prev - 1 + filtered.length) % filtered.length,
        );
      }
      return;
    }
    if (event.key === "Enter") {
      event.preventDefault();
      executeItem(filtered[clampedIndex]);
    }
  };

  return (
    <div className="h-full w-full p-1.5" onKeyDown={handleKeyDown}>
      <main className="caliber-squircle flex h-full w-full flex-col overflow-hidden rounded-2xl border border-[var(--border-default)] bg-[color-mix(in_oklab,var(--surface)_96%,transparent)] shadow-[var(--shadow-overlay)] backdrop-blur-xl">
        {/* Search Input Row */}
        <div className="flex h-13 shrink-0 items-center gap-3 border-b border-[var(--border-subtle)] px-4">
          <Search
            aria-hidden="true"
            className="h-4 w-4 shrink-0 text-[var(--ink-muted)]"
          />
          <label htmlFor="palette-input" className="sr-only">
            Command Palette query
          </label>
          <input
            id="palette-input"
            type="text"
            autoFocus
            value={query}
            onChange={(event) => {
              setQuery(event.target.value);
              setSelectedIndex(0);
            }}
            placeholder="Type a command (e.g. awake 2h, power high, port 3000)..."
            className="w-full bg-transparent text-[0.875rem] text-[var(--ink-primary)] outline-none placeholder:text-[var(--ink-muted)]"
          />
          <button
            type="button"
            aria-label="Close Command Palette"
            onClick={() => void commands.toggleWindow("palette")}
            className="caliber-pressable flex h-6 w-6 shrink-0 cursor-pointer items-center justify-center rounded-md text-[var(--ink-muted)] hover:bg-[var(--surface-hover)] hover:text-[var(--ink-primary)]"
          >
            <X aria-hidden="true" className="h-3.5 w-3.5" />
          </button>
        </div>

        {/* Filtered Command Results */}
        <div className="caliber-scroll flex-1 p-2">
          {filtered.length === 0 ? (
            <div className="flex h-full flex-col items-center justify-center gap-1 text-center">
              <p className="text-[0.8125rem] font-medium text-[var(--ink-primary)]">
                No matching commands
              </p>
              <p className="text-xs text-[var(--ink-muted)]">
                Global hotkey (<Kbd>Alt+Space</Kbd>) and module routing expand in
                Milestone 1.
              </p>
            </div>
          ) : (
            <ul role="listbox" aria-label="Commands" className="space-y-0.5">
              {filtered.map((item, index) => {
                const Icon = item.icon;
                const isSelected = index === clampedIndex;
                return (
                  <li key={item.id} role="option" aria-selected={isSelected}>
                    <button
                      type="button"
                      disabled={item.disabled}
                      onMouseEnter={() => setSelectedIndex(index)}
                      onClick={() => executeItem(item)}
                      className={cn(
                        "flex w-full items-center justify-between gap-3 rounded-lg px-3 py-2 text-left transition-colors duration-100",
                        item.disabled
                          ? "cursor-default opacity-60"
                          : "cursor-pointer",
                        isSelected
                          ? "bg-[var(--surface-hover)] text-[var(--ink-primary)]"
                          : "text-[var(--ink-secondary)] hover:bg-[var(--surface-hover)]/60",
                      )}
                    >
                      <span className="flex min-w-0 items-center gap-3">
                        <span className="flex h-7 w-7 shrink-0 items-center justify-center rounded-md border border-[var(--border-subtle)] bg-[var(--surface-raised)] text-[var(--ink-secondary)]">
                          <Icon aria-hidden="true" className="h-3.5 w-3.5" />
                        </span>
                        <span className="min-w-0">
                          <span className="block truncate text-[0.8125rem] font-medium text-[var(--ink-primary)]">
                            {item.label}
                          </span>
                          <span className="block truncate text-xs text-[var(--ink-muted)]">
                            {item.description}
                          </span>
                        </span>
                      </span>

                      <span className="flex shrink-0 items-center gap-2">
                        {item.badge ? (
                          <span className="rounded-md border border-[var(--border-subtle)] bg-[var(--well)] px-1.5 py-0.5 font-mono text-[0.6875rem] text-[var(--ink-muted)]">
                            {item.badge}
                          </span>
                        ) : isSelected ? (
                          <CornerDownLeft
                            aria-hidden="true"
                            className="h-3.5 w-3.5 text-[var(--ink-muted)]"
                          />
                        ) : null}
                      </span>
                    </button>
                  </li>
                );
              })}
            </ul>
          )}
        </div>

        {/* Shortcut Legend Footer */}
        <footer className="flex h-8 shrink-0 items-center justify-between border-t border-[var(--border-subtle)] bg-[var(--well)]/75 px-4 text-[0.6875rem] text-[var(--ink-muted)]">
          <div className="flex items-center gap-3">
            <span className="inline-flex items-center gap-1">
              <Kbd>↑↓</Kbd> Navigate
            </span>
            <span className="inline-flex items-center gap-1">
              <Kbd>↵</Kbd> Run
            </span>
            <span className="inline-flex items-center gap-1">
              <Kbd>Esc</Kbd> Dismiss
            </span>
          </div>
          <span className="font-mono text-[0.6875rem]">Caliber Palette</span>
        </footer>
      </main>
    </div>
  );
}
