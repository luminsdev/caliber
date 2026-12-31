import { AlertTriangle } from "lucide-react";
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
      className="caliber-notice flex items-start gap-2.5 px-4 py-2.5 text-[0.875rem] text-[var(--ink-secondary)]"
    >
      <AlertTriangle
        aria-hidden="true"
        className="mt-px h-4 w-4 shrink-0 text-[var(--signal-warn)]"
      />
      <p className="min-w-0">{notices.join(" · ")}</p>
    </div>
  );
}
