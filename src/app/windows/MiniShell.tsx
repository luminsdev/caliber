import { useEffect } from "react";
import { X } from "lucide-react";
import { commands } from "@/shared/ipc";

export function MiniShell() {
  useEffect(() => {
    document.title = "Caliber Mini";
    document.documentElement.classList.add("window-transparent");
    document.body.classList.add("window-transparent");
    return () => {
      document.documentElement.classList.remove("window-transparent");
      document.body.classList.remove("window-transparent");
    };
  }, []);

  const handleHide = () => {
    void commands.toggleWindow("mini");
  };

  return (
    <main className="mini-drag-region flex h-full w-full items-center justify-between gap-4 rounded-xl border border-white/15 bg-[#0b0d17]/85 px-4 text-slate-100 backdrop-blur-md">
      <div className="flex items-center gap-4 tabular-nums">
        <span className="text-xs font-semibold tracking-wider text-indigo-400 uppercase">
          Caliber Mini
        </span>
        <span className="text-xs text-slate-400">
          Telemetry overlay shell ready (live metrics land in Milestone 3)
        </span>
      </div>
      <button
        type="button"
        aria-label="Hide Mini Mode"
        onClick={handleHide}
        className="rounded-md p-1.5 text-slate-300 hover:bg-white/10 hover:text-white"
      >
        <X aria-hidden="true" className="h-4 w-4" />
      </button>
    </main>
  );
}
