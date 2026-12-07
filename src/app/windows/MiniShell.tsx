import { useEffect, useState } from "react";
import { X } from "lucide-react";
import { commands, events, type ThemeMode } from "@/shared/ipc";
import { useThemeSync } from "@/shared/hooks/useThemeSync";
import { StatusDot } from "@/shared/ui/StatusDot";

const METRIC_SLOTS = [
  { label: "CPU", value: "—" },
  { label: "GPU", value: "—" },
  { label: "RAM", value: "—" },
  { label: "FPS", value: "—" },
] as const;

export function MiniShell() {
  const [theme, setTheme] = useState<ThemeMode>("dark");
  useThemeSync(theme);

  useEffect(() => {
    document.title = "Caliber Mini";
    document.documentElement.classList.add("window-transparent");
    document.body.classList.add("window-transparent");

    let active = true;
    const hydrate = async () => {
      const boot = await commands.getAppBootstrap();
      if (active && boot.status === "ok") {
        setTheme(boot.data.config.theme);
      }
    };
    void hydrate();

    let unlisten: (() => void) | null = null;
    const subscribe = async () => {
      try {
        const stop = await events.configUpdatedEvent.listen((evt) => {
          if (active) {
            setTheme(evt.payload.config.theme);
          }
        });
        if (!active) {
          stop();
        } else {
          unlisten = stop;
        }
      } catch (err) {
        console.warn("Failed to subscribe to Mini theme sync:", err);
      }
    };
    void subscribe();

    return () => {
      active = false;
      unlisten?.();
      document.documentElement.classList.remove("window-transparent");
      document.body.classList.remove("window-transparent");
    };
  }, []);

  const handleHide = () => {
    void commands.toggleWindow("mini");
  };

  return (
    <div className="h-full w-full p-1">
      <main
        data-tauri-drag-region
        className="mini-drag-region caliber-squircle group flex h-full w-full items-center justify-between gap-3 rounded-2xl border border-[var(--border-default)] bg-[color-mix(in_oklab,var(--surface)_90%,transparent)] px-3.5 text-[var(--ink-primary)] shadow-[inset_0_1px_0_var(--specular-top)] backdrop-blur-xl"
      >
        <div className="flex min-w-0 items-center gap-3">
          <div className="flex shrink-0 items-center gap-2">
            <StatusDot tone="degraded" />
            <span className="text-xs font-semibold tracking-[-0.01em] text-[var(--ink-primary)]">
              Mini
            </span>
          </div>

          <span
            aria-hidden="true"
            className="h-4 w-px shrink-0 bg-[var(--border-subtle)]"
          />

          <div
            className="flex min-w-0 items-center gap-3.5 tabular-nums"
            title="Live telemetry lands in Milestone 3"
          >
            {METRIC_SLOTS.map((slot) => (
              <div key={slot.label} className="flex items-baseline gap-1.5">
                <span className="text-[0.6875rem] font-medium text-[var(--ink-muted)]">
                  {slot.label}
                </span>
                <span className="font-mono text-xs font-medium text-[var(--ink-secondary)]">
                  {slot.value}
                </span>
              </div>
            ))}
          </div>

          <span className="hidden truncate rounded-md border border-[var(--border-subtle)] bg-[var(--well)]/80 px-1.5 py-0.5 text-[0.6875rem] font-medium text-[var(--ink-muted)] sm:inline-block">
            M3 Telemetry
          </span>
        </div>

        <button
          type="button"
          aria-label="Hide Mini Mode"
          onClick={handleHide}
          className="caliber-no-drag caliber-pressable flex h-6 w-6 shrink-0 cursor-pointer items-center justify-center rounded-md text-[var(--ink-muted)] opacity-75 transition-opacity duration-150 group-hover:opacity-100 hover:bg-[var(--surface-hover)] hover:text-[var(--ink-primary)] focus-visible:opacity-100"
        >
          <X aria-hidden="true" className="h-3.5 w-3.5" />
        </button>
      </main>
    </div>
  );
}
