import { useEffect, useRef } from "react";
import { FolderSearch } from "lucide-react";
import { formatLocalTime } from "@/shared/format";
import type { DriveStorageOverview, HygieneConfig } from "@/shared/ipc";
import { ErrorBanner } from "@/shared/ui/ErrorBanner";
import { FolderExplorer } from "./FolderExplorer";
import { ScanNotices } from "./ScanNotices";
import { ScannerSettingsPanel } from "./ScannerSettingsPanel";
import { ScanSkeleton } from "./ScanSkeleton";
import { ScanToolbar } from "./ScanToolbar";
import { SpaceCoverageNote } from "./SpaceCoverageNote";
import { SpaceRadarSection } from "./SpaceRadarSection";
import { StorageOverviewStrip } from "./StorageOverviewStrip";
import { useFolderExplorer } from "./useFolderExplorer";
import type { SectionScan } from "./useHygieneState";

export interface SpaceTabProps {
  config: HygieneConfig;
  scan: SectionScan;
  storageOverview: DriveStorageOverview | null;
  loadingOverview: boolean;
  overviewError: string | null;
  savingConfig: boolean;
  onScan: () => void;
  onCancelScan: () => void;
  onRefreshOverview: () => void;
  onOpenRecycleBin: () => void;
  onRevealPath: (path: string) => void;
  onSaveConfig: (config: HygieneConfig) => Promise<boolean>;
}

/** Shows where disk space went. Nothing in this tab can delete a file. */
export function SpaceTab({
  config,
  scan,
  storageOverview,
  loadingOverview,
  overviewError,
  savingConfig,
  onScan,
  onCancelScan,
  onRefreshOverview,
  onOpenRecycleBin,
  onRevealPath,
  onSaveConfig,
}: SpaceTabProps) {
  const { report, live, scanning } = scan;
  const explorer = useFolderExplorer();
  const contentRef = useRef<HTMLDivElement>(null);
  const analyzeButtonRef = useRef<HTMLButtonElement>(null);
  const exploredPathRef = useRef<string | null>(null);
  const exploredPath = explorer.target?.path ?? null;

  // Leaving the explorer puts the keyboard focus back where it was opened.
  useEffect(() => {
    const leftPath = exploredPathRef.current;
    exploredPathRef.current = exploredPath;
    if (leftPath === null || exploredPath !== null) return;
    const rows =
      contentRef.current?.querySelectorAll<HTMLElement>("[data-radar-path]") ??
      [];
    const row = [...rows].find((item) => item.dataset.radarPath === leftPath);
    (row ?? analyzeButtonRef.current)?.focus();
  }, [exploredPath]);

  if (explorer.target !== null) {
    return (
      <div className="space-y-5">
        <ErrorBanner error={explorer.error} onDismiss={explorer.dismissError} />
        <FolderExplorer explorer={explorer} onRevealPath={onRevealPath} />
      </div>
    );
  }

  return (
    <div ref={contentRef} className="space-y-5">
      <StorageOverviewStrip
        overview={storageOverview}
        loading={loadingOverview}
        error={overviewError}
        onRefresh={onRefreshOverview}
        onOpenRecycleBin={onOpenRecycleBin}
      />

      <ScanToolbar
        scan={scan}
        label="Measure Folders"
        busyLabel="Measuring..."
        onScan={onScan}
        onCancel={onCancelScan}
        options={
          <>
            <button
              ref={analyzeButtonRef}
              type="button"
              disabled={scanning}
              onClick={() => void explorer.pickAndOpen()}
              className="caliber-pressable inline-flex cursor-pointer items-center gap-1.5 rounded-lg bg-[var(--fill)] px-3.5 py-1.5 font-medium text-[var(--ink-primary)] hover:bg-[var(--fill-hover)] disabled:cursor-not-allowed disabled:text-[var(--ink-muted)]"
            >
              <FolderSearch aria-hidden="true" className="h-3.5 w-3.5" />
              Analyze Folder...
            </button>
            <span className="text-[var(--ink-muted)]">
              Read-only. This tab never deletes anything.
            </span>
          </>
        }
      >
        {report && !live ? (
          <span className="tabular-nums">
            Measured {formatLocalTime(report.scannedAt)}
          </span>
        ) : null}
      </ScanToolbar>

      <ErrorBanner error={explorer.error} onDismiss={explorer.dismissError} />

      {report ? (
        <div className="space-y-5" aria-busy={live}>
          <ScanNotices {...scan} />
          <SpaceRadarSection
            items={report.spaceRadar}
            thresholdMb={config.radarThresholdMb}
            emptyLabel={
              live
                ? "Still measuring..."
                : report.incomplete
                  ? "Nothing was measured before the scan was cancelled."
                  : null
            }
            canExplore={!scanning}
            onExplore={(item) =>
              void explorer.open({
                name: item.name,
                path: item.path,
                radarBytes: item.bytes,
              })
            }
            onRevealPath={onRevealPath}
          />
          {report.spaceCoverage ? (
            <SpaceCoverageNote
              coverage={report.spaceCoverage}
              canExplore={!scanning}
              onExplore={({ name, path }) =>
                void explorer.open({ name, path, radarBytes: null })
              }
            />
          ) : null}
        </div>
      ) : scanning ? (
        <ScanSkeleton label="Measuring folders" />
      ) : (
        <div className="border-y border-[var(--border-subtle)] px-6 py-12 text-center">
          <p className="text-[1.0625rem] font-semibold tracking-[-0.01em] text-[var(--ink-primary)]">
            See what fills your drive
          </p>
          <p className="mx-auto mt-1 max-w-[56ch] text-[0.8125rem] text-[var(--ink-muted)]">
            Caliber measures app data, tool caches, virtual disks, and large
            installers, then lists them from largest to smallest. Open one to see what is
            inside.
          </p>
        </div>
      )}

      <ScannerSettingsPanel
        section="space"
        config={config}
        savingConfig={savingConfig}
        onSaveConfig={onSaveConfig}
      />
    </div>
  );
}
