import { useEffect, useRef, type KeyboardEvent } from "react";
import { ArrowLeft, ChevronRight } from "lucide-react";
import { formatBytes, formatCount } from "@/shared/format";
import { Kbd } from "@/shared/ui/Kbd";
import { FolderContents } from "./FolderContents";
import { CopyFeedback, PathActions } from "./PathActions";
import { ScanProgress } from "./ScanProgress";
import { ScanSkeleton } from "./ScanSkeleton";
import { useCopyText } from "./useCopyText";
import type { FolderExplorer as FolderExplorerState } from "./useFolderExplorer";

export interface FolderExplorerProps {
  explorer: FolderExplorerState;
  onRevealPath: (path: string) => void;
}

function isEditableTarget(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  if (target.isContentEditable) return true;
  const tag = target.tagName;
  return tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT";
}

/** Shows what one folder contains, largest first. It can open and copy paths, never delete. */
export function FolderExplorer({
  explorer,
  onRevealPath,
}: FolderExplorerProps) {
  const { target, listing, leftFolder, measuring } = explorer;
  const copyText = useCopyText();
  const sectionRef = useRef<HTMLElement>(null);
  const headingRef = useRef<HTMLHeadingElement>(null);
  const leftRowRef = useRef<HTMLButtonElement>(null);

  // The row that was pressed is gone, so focus moves with the user: into the folder that opened,
  // or back to the row of the folder that was left. Focus that is elsewhere stays there.
  useEffect(() => {
    const focused = document.activeElement;
    if (focused === document.body || sectionRef.current?.contains(focused)) {
      (leftRowRef.current ?? headingRef.current)?.focus();
    }
  }, [target, listing]);

  if (target === null) return null;

  const crumbs = listing?.crumbs ?? [];
  const parent = crumbs.at(-2);

  const handleKeyDown = (event: KeyboardEvent) => {
    if (
      event.key !== "Backspace" ||
      event.defaultPrevented ||
      event.repeat ||
      event.altKey ||
      event.ctrlKey ||
      event.metaKey ||
      event.shiftKey ||
      isEditableTarget(event.target)
    ) {
      return;
    }
    event.preventDefault();
    if (parent) void explorer.goTo(parent.folder);
    else explorer.close();
  };

  return (
    <section
      ref={sectionRef}
      aria-labelledby="folder-explorer-heading"
      onKeyDown={handleKeyDown}
      className="space-y-4"
    >
      <div className="flex flex-wrap items-center gap-x-3 gap-y-2">
        <button
          type="button"
          onClick={explorer.close}
          className="caliber-pressable caliber-btn"
        >
          <ArrowLeft aria-hidden="true" className="h-4 w-4" />
          Space Radar
        </button>
        {crumbs.length > 1 ? (
          <nav aria-label="Folder path" className="min-w-0 flex-1">
            <ol className="flex flex-wrap items-center gap-x-1 gap-y-1 text-[0.875rem]">
              {crumbs.slice(0, -1).map((crumb) => (
                <li
                  key={crumb.folder}
                  className="flex min-w-0 items-center gap-1"
                >
                  <button
                    type="button"
                    onClick={() => void explorer.goTo(crumb.folder)}
                    className="max-w-48 cursor-pointer truncate rounded-md px-1.5 py-0.5 text-[var(--ink-secondary)] hover:bg-[var(--fill)] hover:text-[var(--ink-primary)]"
                  >
                    {crumb.name}
                  </button>
                  <ChevronRight
                    aria-hidden="true"
                    className="h-4 w-4 shrink-0 text-[var(--ink-muted)]"
                  />
                </li>
              ))}
              <li
                aria-current="location"
                className="max-w-64 truncate px-1.5 py-0.5 text-[var(--ink-primary)]"
              >
                {crumbs.at(-1)?.name}
              </li>
            </ol>
          </nav>
        ) : null}
        {listing ? (
          <p className="ml-auto hidden items-center gap-1.5 text-xs text-[var(--ink-muted)] @3xl:flex">
            <Kbd>Backspace</Kbd> goes up
          </p>
        ) : null}
      </div>

      <CopyFeedback {...copyText} />

      <div className="flex flex-wrap items-start justify-between gap-x-4 gap-y-2">
        <div className="min-w-0 flex-1 basis-64">
          <h2
            ref={headingRef}
            id="folder-explorer-heading"
            tabIndex={-1}
            className="truncate text-[1.125rem] font-semibold tracking-[-0.01em] text-[var(--ink-primary)] outline-none"
          >
            {crumbs.at(-1)?.name ?? target.name}
          </h2>
          <p
            className="truncate font-mono text-xs text-[var(--ink-muted)]"
            title={listing?.path ?? target.path}
          >
            {listing?.path ?? target.path}
          </p>
        </div>
        {listing ? (
          <div className="flex items-center gap-3">
            <p className="text-right text-[0.875rem] tabular-nums text-[var(--ink-muted)]">
              <span className="text-[1.125rem] font-semibold text-[var(--ink-primary)]">
                {formatBytes(listing.bytes)}
              </span>
              <br />
              {formatCount(listing.fileCount, "file")} in{" "}
              {formatCount(listing.folderCount, "subfolder")}
            </p>
            <PathActions
              name={crumbs.at(-1)?.name ?? target.name}
              path={listing.path}
              isFolder
              copyText={copyText}
              onRevealPath={onRevealPath}
            />
          </div>
        ) : null}
      </div>

      {measuring ? (
        <>
          <ScanProgress
            progress={explorer.progress}
            cancelling={explorer.cancelling}
            onCancel={explorer.cancel}
          />
          <ScanSkeleton label="Measuring folder" />
        </>
      ) : null}

      {listing ? (
        <FolderContents
          listing={listing}
          radarBytes={crumbs.length === 1 ? target.radarBytes : null}
          leftFolder={leftFolder}
          leftRowRef={leftRowRef}
          copyText={copyText}
          onOpenFolder={(folder) => void explorer.goTo(folder)}
          onRevealPath={onRevealPath}
        />
      ) : null}
    </section>
  );
}
