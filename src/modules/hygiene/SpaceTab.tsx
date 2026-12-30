import { formatLocalTime } from "@/shared/format";
import type { DriveStorageOverview, HygieneConfig } from "@/shared/ipc";
import { ScanNotices } from "./ScanNotices";
import { ScannerSettingsPanel } from "./ScannerSettingsPanel";
import { ScanSkeleton } from "./ScanSkeleton";
import { ScanToolbar } from "./ScanToolbar";
import { SpaceRadarSection } from "./SpaceRadarSection";
import { StorageOverviewStrip } from "./StorageOverviewStrip";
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

  return (
    <div className="space-y-5">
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
          <span className="text-[var(--ink-muted)]">
            Read-only. This tab never deletes anything.
          </span>
        }
      >
        {report && !live ? (
          <span className="tabular-nums">
            Measured {formatLocalTime(report.scannedAt)}
          </span>
        ) : null}
      </ScanToolbar>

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
            onRevealPath={onRevealPath}
          />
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
            installers, then lists them from largest to smallest.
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
