import { useEffect, useState } from "react";
import { FolderPlus } from "lucide-react";
import { commands } from "@/shared/ipc";

export interface ProjectFolderPromptProps {
  disabled: boolean;
  onAdd: (path: string) => void;
}

/** Offers folders to scan while none are set. Nothing is added until the user picks one. */
export function ProjectFolderPrompt({
  disabled,
  onAdd,
}: ProjectFolderPromptProps) {
  const [suggestions, setSuggestions] = useState<string[]>([]);
  const [pickError, setPickError] = useState<string | null>(null);
  const [picking, setPicking] = useState(false);

  useEffect(() => {
    let active = true;
    void commands.getHygieneProjectRootSuggestions().then((res) => {
      // Without suggestions the user can still choose a folder.
      if (active && res.status === "ok") setSuggestions(res.data);
    });
    return () => {
      active = false;
    };
  }, []);

  const handleChoose = async () => {
    setPickError(null);
    setPicking(true);
    const res = await commands.pickHygieneProjectRoot();
    setPicking(false);
    if (res.status === "error") {
      setPickError(res.error.message);
    } else if (res.data !== null) {
      onAdd(res.data);
    }
  };

  return (
    <section
      aria-labelledby="project-folder-prompt-heading"
      className="flex flex-wrap items-center justify-between gap-x-6 gap-y-2.5 border-y border-[var(--border-subtle)] py-3 text-[0.8125rem]"
    >
      <div className="min-w-0 flex-1 basis-72">
        <h2
          id="project-folder-prompt-heading"
          className="font-medium text-[var(--ink-primary)]"
        >
          Do you keep projects on this PC?
        </h2>
        <p className="text-[var(--ink-muted)]">
          Add their folder to also find old node_modules, target, and .venv
          folders.
        </p>
        {pickError ? (
          <p role="alert" className="text-[var(--signal-warn)]">
            {pickError}
          </p>
        ) : null}
      </div>
      <div className="flex flex-wrap items-center gap-2">
        {suggestions.map((path) => (
          <button
            key={path}
            type="button"
            disabled={disabled}
            aria-label={`Add project folder ${path}`}
            onClick={() => onAdd(path)}
            className="caliber-pressable inline-flex h-8 max-w-full cursor-pointer items-center gap-1.5 rounded-lg bg-[var(--fill)] px-2.5 text-[var(--ink-primary)] hover:bg-[var(--fill-hover)] disabled:cursor-not-allowed disabled:opacity-45"
          >
            <FolderPlus
              aria-hidden="true"
              className="h-3.5 w-3.5 shrink-0 text-[var(--ink-muted)]"
            />
            <span className="truncate font-mono text-xs">{path}</span>
          </button>
        ))}
        <button
          type="button"
          disabled={disabled || picking}
          onClick={() => void handleChoose()}
          className="caliber-pressable h-8 cursor-pointer rounded-lg bg-[var(--fill)] px-2.5 font-medium text-[var(--ink-primary)] hover:bg-[var(--fill-hover)] disabled:cursor-not-allowed disabled:opacity-45"
        >
          Choose Folder...
        </button>
      </div>
    </section>
  );
}
