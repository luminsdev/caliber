import type { RefObject } from "react";
import { ChevronRight, File as FileIcon, Folder } from "lucide-react";
import { formatBytes, formatCount, formatDaysAgo } from "@/shared/format";
import type { FolderListing } from "@/shared/ipc";
import { PathActions } from "./PathActions";
import { SizeBar } from "./SizeBar";
import type { CopyText } from "./useCopyText";

/** Sizes on disk move a little between two measurements, so small differences are not explained. */
const RADAR_DIFFERENCE_WORTH_EXPLAINING = 0.01;

export interface FolderContentsProps {
  listing: FolderListing;
  /** Size that Space Radar shows for this folder, or `null` if it has no row there. */
  radarBytes: number | null;
  leftFolder: number | null;
  leftRowRef: RefObject<HTMLButtonElement | null>;
  copyText: CopyText;
  onOpenFolder: (folder: number) => void;
  onRevealPath: (path: string) => void;
}

/** Subfolders and the largest files of one folder in one list, largest first. */
export function FolderContents({
  listing,
  radarBytes,
  leftFolder,
  leftRowRef,
  copyText,
  onOpenFolder,
  onRevealPath,
}: FolderContentsProps) {
  const files = listing.files ?? [];
  const rows = [
    ...listing.folders.map((row) => ({ ...row, kind: "folder" as const })),
    ...files.map((row) => ({ ...row, kind: "file" as const })),
  ].sort((a, b) => (b.bytes ?? 0) - (a.bytes ?? 0));

  const notes = [
    ...describeRest(listing),
    ...describeGaps(listing),
    ...describeRadarDifference(listing, radarBytes),
  ];

  return (
    <div className="space-y-3">
      {rows.length === 0 ? (
        <p className="rounded-xl border border-[var(--border-subtle)] bg-[var(--group)] px-5 py-6 text-center text-[0.875rem] text-[var(--ink-muted)]">
          {listing.files === null
            ? "This folder can no longer be read."
            : "This folder is empty."}
        </p>
      ) : (
        <ul className="caliber-ledger" aria-label="Folder contents">
          {rows.map((row) => {
            const share =
              (row.bytes ?? 0) / Math.max(1, listing.bytes ?? 0);
            return (
              <li
                key={row.path}
                className="grid grid-cols-[minmax(0,1fr)_auto] items-center gap-x-4 gap-y-2 py-2.5 @3xl:grid-cols-[minmax(0,1fr)_minmax(8rem,14rem)_auto]"
              >
                <div className="min-w-0">
                  {row.kind === "folder" ? (
                    <button
                      ref={row.folder === leftFolder ? leftRowRef : undefined}
                      type="button"
                      onClick={() => onOpenFolder(row.folder)}
                      className="-ml-1.5 flex max-w-full cursor-pointer items-center gap-2 rounded-md py-0.5 pr-2 pl-1.5 text-left text-[0.9375rem] font-medium text-[var(--ink-primary)] hover:bg-[var(--fill)]"
                    >
                      <Folder
                        aria-hidden="true"
                        className="h-4 w-4 shrink-0 text-[var(--ink-muted)]"
                      />
                      <span className="truncate" title={row.name}>
                        {row.name}
                      </span>
                      <ChevronRight
                        aria-hidden="true"
                        className="h-4 w-4 shrink-0 text-[var(--ink-muted)]"
                      />
                    </button>
                  ) : (
                    <p className="flex items-center gap-2 py-0.5 text-[0.9375rem] text-[var(--ink-primary)]">
                      <FileIcon
                        aria-hidden="true"
                        className="h-4 w-4 shrink-0 text-[var(--ink-muted)]"
                      />
                      <span className="truncate" title={row.name}>
                        {row.name}
                      </span>
                    </p>
                  )}
                  <p className="pl-6 text-xs tabular-nums text-[var(--ink-muted)]">
                    {[
                      row.kind === "folder"
                        ? formatCount(row.fileCount, "file")
                        : null,
                      row.daysSinceModified === null
                        ? null
                        : `changed ${formatDaysAgo(row.daysSinceModified)}`,
                    ]
                      .filter(Boolean)
                      .join(" · ")}
                  </p>
                </div>

                <div className="order-last col-span-2 @3xl:order-none @3xl:col-span-1">
                  <SizeBar share={share} />
                </div>

                <div className="flex items-center gap-3">
                  <div className="w-20 text-right tabular-nums">
                    <p className="text-[1rem] font-semibold text-[var(--ink-primary)]">
                      {formatBytes(row.bytes)}
                    </p>
                    <p className="text-xs text-[var(--ink-muted)]">
                      {formatShare(share)}
                    </p>
                  </div>
                  <PathActions
                    name={row.name}
                    path={row.path}
                    isFolder={row.kind === "folder"}
                    copyText={copyText}
                    onRevealPath={onRevealPath}
                  />
                </div>
              </li>
            );
          })}
        </ul>
      )}

      {notes.length > 0 ? (
        <ul className="space-y-1 text-[0.875rem] text-[var(--ink-muted)]">
          {notes.map((note) => (
            <li key={note}>{note}</li>
          ))}
        </ul>
      ) : null}
    </div>
  );
}

function formatShare(share: number): string {
  const percent = Math.min(100, share * 100);
  return percent > 0 && percent < 1 ? "<1%" : `${Math.round(percent)}%`;
}

/** What is in the folder but not in the list. */
function describeRest(listing: FolderListing): string[] {
  const notes: string[] = [];
  if (listing.unlistedFolderCount > 0) {
    notes.push(
      `${formatCount(listing.unlistedFolderCount, "smaller folder")} not listed: ${formatBytes(listing.unlistedFolderBytes)}.`,
    );
  }
  if (listing.files === null) {
    if (listing.folders.length > 0) {
      notes.push("The files directly in this folder can no longer be read.");
    }
    return notes;
  }
  const listedBytes = listing.files.reduce(
    (sum, file) => sum + (file.bytes ?? 0),
    0,
  );
  const restCount = listing.directFileCount - listing.files.length;
  const restBytes = Math.max(0, (listing.directBytes ?? 0) - listedBytes);
  if (listing.hasUnindexedFolders) {
    notes.push(
      `This folder has more subfolders than Caliber can list. They and the smaller files take ${formatBytes(restBytes)}.`,
    );
  } else if (restCount > 0) {
    notes.push(
      `${formatCount(restCount, "smaller file")} not listed: ${formatBytes(restBytes)}.`,
    );
  }
  return notes;
}

/** Why the real size can be larger than the shown one. */
function describeGaps(listing: FolderListing): string[] {
  const notes: string[] = [];
  if (listing.capped) {
    notes.push(
      "This folder has too many items to measure completely, so its size is too low.",
    );
  }
  if (listing.unreadableFolderCount > 0) {
    notes.push(
      `${formatCount(listing.unreadableFolderCount, "folder")} could not be read, so the real size can be larger.`,
    );
  }
  if (listing.skippedLinkCount > 0) {
    notes.push(
      `${formatCount(listing.skippedLinkCount, "link or cloud item")} not counted, because the data is stored elsewhere.`,
    );
  }
  return notes;
}

function describeRadarDifference(
  listing: FolderListing,
  radarBytes: number | null,
): string[] {
  if (
    radarBytes === null ||
    (listing.bytes ?? 0) - radarBytes <=
      radarBytes * RADAR_DIFFERENCE_WORTH_EXPLAINING
  ) {
    return [];
  }
  return [
    `Space Radar shows ${formatBytes(radarBytes)} here, because it leaves out caches that Clean Up measures and folders with a row of their own.`,
  ];
}
