import { useEffect, useRef, type ReactNode } from "react";
import { ScanSearch } from "lucide-react";
import { cn } from "@/shared/ui/cn";
import { ScanProgress } from "./ScanProgress";
import type { SectionScan } from "./useHygieneState";

export interface ScanToolbarProps {
  scan: SectionScan;
  label: string;
  busyLabel: string;
  disabled?: boolean;
  onScan: () => void;
  onCancel: () => void;
  /** Scan options, next to the button. */
  options?: ReactNode;
  /** Context at the end of the row. */
  children?: ReactNode;
}

export function ScanToolbar({
  scan,
  label,
  busyLabel,
  disabled = false,
  onScan,
  onCancel,
  options,
  children,
}: ScanToolbarProps) {
  const { report, live, scanning, progress, cancelling } = scan;
  const scanButtonRef = useRef<HTMLButtonElement>(null);
  const cancelledFromHereRef = useRef(false);

  useEffect(() => {
    if (scanning || !cancelledFromHereRef.current) return;
    cancelledFromHereRef.current = false;
    // The Cancel button is gone, so keyboard focus would restart at the top of the page.
    if (document.activeElement === document.body) {
      scanButtonRef.current?.focus();
    }
  }, [scanning]);

  // Until there is a result, scanning is the main action of the tab.
  const isPrimary = report === null || live;

  return (
    <div className="space-y-3">
      <div className="flex flex-wrap items-center gap-x-4 gap-y-2.5 text-[0.8125rem]">
        <button
          ref={scanButtonRef}
          type="button"
          disabled={scanning || disabled}
          onClick={onScan}
          className={cn(
            "caliber-pressable inline-flex cursor-pointer items-center gap-1.5 rounded-lg px-3.5 py-1.5 font-medium disabled:cursor-not-allowed disabled:bg-[var(--fill)] disabled:text-[var(--ink-muted)]",
            isPrimary
              ? "bg-[var(--accent-solid)] text-[var(--accent-on-solid)] hover:bg-[var(--accent-solid-hover)]"
              : "bg-[var(--fill)] text-[var(--ink-primary)] hover:bg-[var(--fill-hover)]",
          )}
        >
          <ScanSearch aria-hidden="true" className="h-3.5 w-3.5" />
          {scanning ? busyLabel : label}
        </button>
        {options}
        {children ? (
          <div className="ml-auto flex flex-wrap items-center gap-x-4 gap-y-1 text-[var(--ink-muted)]">
            {children}
          </div>
        ) : null}
      </div>

      {scanning ? (
        <ScanProgress
          progress={progress}
          cancelling={cancelling}
          onCancel={() => {
            cancelledFromHereRef.current = true;
            onCancel();
          }}
        />
      ) : null}
    </div>
  );
}
