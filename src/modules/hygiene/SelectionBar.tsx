import { Trash2 } from "lucide-react";
import { formatBytes } from "@/shared/format";

export interface SelectionBarProps {
  count: number;
  bytes: number;
  /** Selected items that the current filter hides. */
  hiddenCount: number;
  disabled: boolean;
  onClear: () => void;
  onClean: () => void;
}

/** Stays at the bottom of the window while something is selected, however long the list is. */
export function SelectionBar({
  count,
  bytes,
  hiddenCount,
  disabled,
  onClear,
  onClean,
}: SelectionBarProps) {
  return (
    // The sheet color behind the bar keeps rows from showing in the gap below it.
    <div className="caliber-selection-bar sticky bottom-0 z-10 rounded-t-xl bg-[var(--surface)] pb-3">
      <div
        role="region"
        aria-label="Selected for cleanup"
        className="flex flex-wrap items-center justify-between gap-x-4 gap-y-2 rounded-xl border border-[var(--border-default)] bg-[var(--surface-raised)] py-2.5 pr-2.5 pl-4 shadow-[var(--shadow-overlay)]"
      >
        <p role="status" className="min-w-0 text-[0.8125rem] tabular-nums">
          <span className="font-semibold text-[var(--ink-primary)]">
            {count.toLocaleString()} selected · {formatBytes(bytes)}
          </span>
          {hiddenCount > 0 ? (
            <span className="ml-2 text-[var(--ink-muted)]">
              Includes {hiddenCount} selected{" "}
              {hiddenCount === 1 ? "item" : "items"} outside the current filter.
            </span>
          ) : null}
        </p>
        <div className="flex shrink-0 items-center gap-2">
          <button
            type="button"
            disabled={disabled}
            onClick={onClear}
            aria-label="Clear selected caches"
            className="caliber-pressable cursor-pointer rounded-lg px-3 py-1.5 text-[0.8125rem] font-medium text-[var(--ink-secondary)] hover:bg-[var(--fill)] hover:text-[var(--ink-primary)] disabled:cursor-not-allowed disabled:opacity-45"
          >
            Clear
          </button>
          <button
            type="button"
            disabled={disabled}
            onClick={onClean}
            className="caliber-pressable inline-flex cursor-pointer items-center gap-1.5 rounded-lg bg-[var(--accent-solid)] px-3.5 py-1.5 text-[0.8125rem] font-medium text-[var(--accent-on-solid)] hover:bg-[var(--accent-solid-hover)] disabled:cursor-not-allowed disabled:bg-[var(--fill)] disabled:text-[var(--ink-muted)]"
          >
            <Trash2 aria-hidden="true" className="h-3.5 w-3.5" />
            Clean Selected
          </button>
        </div>
      </div>
    </div>
  );
}
