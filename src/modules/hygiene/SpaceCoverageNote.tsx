import { ChevronRight } from "lucide-react";
import { formatCount } from "@/shared/format";
import type { SkippedLocation, SpaceCoverage } from "@/shared/ipc";

export interface SpaceCoverageNoteProps {
  coverage: SpaceCoverage;
  canExplore: boolean;
  onExplore: (location: SkippedLocation) => void;
}

/** Names what Space Radar left out, so its list is not mistaken for the whole drive. */
export function SpaceCoverageNote({
  coverage,
  canExplore,
  onExplore,
}: SpaceCoverageNoteProps) {
  const { skipped, unreadableFolderCount } = coverage;

  return (
    <section
      aria-labelledby="space-coverage-heading"
      className="space-y-2 text-[0.8125rem] text-[var(--ink-secondary)]"
    >
      <h2
        id="space-coverage-heading"
        className="text-[0.9375rem] font-semibold text-[var(--ink-primary)]"
      >
        Not Measured
      </h2>
      {skipped.length > 0 ? (
        <>
          <p className="max-w-[72ch]">
            Space Radar leaves out folders with personal files or installed apps.
            Open one to see what is inside.
          </p>
          <ul className="flex flex-wrap gap-1.5">
            {skipped.map((location) => (
              <li key={location.path}>
                <button
                  type="button"
                  data-radar-path={location.path}
                  disabled={!canExplore}
                  aria-label={`Look inside ${location.name}`}
                  title={location.path}
                  onClick={() => onExplore(location)}
                  className="caliber-pressable inline-flex cursor-pointer items-center gap-1 rounded-md bg-[var(--fill)] py-1 pr-1.5 pl-2 font-medium text-[var(--ink-primary)] hover:bg-[var(--fill-hover)] disabled:cursor-default disabled:text-[var(--ink-muted)] disabled:hover:bg-[var(--fill)]"
                >
                  {location.name}
                  <ChevronRight
                    aria-hidden="true"
                    className="h-3.5 w-3.5 shrink-0 text-[var(--ink-muted)]"
                  />
                </button>
              </li>
            ))}
          </ul>
        </>
      ) : null}
      <p className="max-w-[72ch] text-[var(--ink-muted)]">
        The Windows folder, Program Files, OneDrive, and network folders are never
        measured.
        {unreadableFolderCount > 0
          ? ` Windows did not let Caliber read ${formatCount(unreadableFolderCount, "folder")}, so some sizes are too low.`
          : null}
      </p>
    </section>
  );
}
