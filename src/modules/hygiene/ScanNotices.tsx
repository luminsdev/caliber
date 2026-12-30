import type { SectionScan } from "./useHygieneState";

const INCOMPLETE_SCAN_NOTICE =
  "The last scan was cancelled before it finished, so some locations are missing and totals may be too low.";

/** Says what a finished scan could not measure. */
export function ScanNotices({ report, live }: SectionScan) {
  const notices = [
    ...(report?.incomplete && !live ? [INCOMPLETE_SCAN_NOTICE] : []),
    ...(report?.warnings ?? []),
  ];
  if (notices.length === 0) return null;

  return (
    <div
      role="status"
      className="rounded-xl bg-[var(--signal-warn-soft)] px-4 py-2.5 text-[0.8125rem] text-[var(--ink-secondary)] forced-colors:border"
    >
      {notices.join(" · ")}
    </div>
  );
}
