import { useEffect, useState } from "react";
import { Search, X } from "lucide-react";
import { commands } from "@/shared/ipc";

export function PaletteShell() {
  const [query, setQuery] = useState("");

  useEffect(() => {
    document.title = "Caliber Command Palette";
    document.documentElement.classList.add("window-transparent");
    document.body.classList.add("window-transparent");

    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        void commands.toggleWindow("palette");
      }
    };
    window.addEventListener("keydown", onKeyDown);

    return () => {
      window.removeEventListener("keydown", onKeyDown);
      document.documentElement.classList.remove("window-transparent");
      document.body.classList.remove("window-transparent");
    };
  }, []);

  return (
    <main className="flex h-full w-full flex-col overflow-hidden rounded-xl border border-[var(--rule)] bg-[var(--surface)] shadow-2xl">
      <div className="flex items-center gap-2 border-b border-[var(--rule)] px-4 py-3">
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
          onChange={(event) => setQuery(event.target.value)}
          placeholder="Type a command (e.g. awake 2h, power high, port 3000)..."
          className="w-full bg-transparent text-sm text-[var(--ink-primary)] outline-none placeholder:text-[var(--ink-muted)]"
        />
        <button
          type="button"
          aria-label="Close Command Palette"
          onClick={() => void commands.toggleWindow("palette")}
          className="rounded p-1 text-[var(--ink-muted)] hover:bg-[var(--surface-hover)] hover:text-[var(--ink-primary)]"
        >
          <X aria-hidden="true" className="h-4 w-4" />
        </button>
      </div>
      <div className="flex flex-1 flex-col items-start justify-center gap-1.5 p-5 text-xs text-[var(--ink-secondary)]">
        <p className="font-medium text-[var(--ink-primary)]">
          Command Palette Shell (Milestone 0)
        </p>
        <p>
          Global hotkey (<kbd>Alt+Space</kbd>) and actionable command routing
          arrive in Milestone 1 alongside the Power module.
        </p>
        <p className="text-[var(--ink-muted)]">Press Escape to dismiss.</p>
      </div>
    </main>
  );
}
