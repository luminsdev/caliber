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
        className="flex flex-wrap items-center justify-between gap-x-4 gap-y-2 rounded-xl bg-[var(--surface-raised)] py-2.5 pr-2.5 pl-4 shadow-[var(--shadow-overlay)]"
      >
        <p role="status" className="min-w-0 text-[0.9375rem] tabular-nums">
          <span className="font-semibold text-[var(--ink-primary)]">
            {count.toLocaleString()} selected ·{" "}
            <span className="text-[var(--accent)]">{formatBytes(bytes)}</span>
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
            className="caliber-pressable caliber-btn caliber-btn-quiet"
          >
            Clear
          </button>
          <button
            type="button"
            disabled={disabled}
            onClick={onClean}
            className="caliber-pressable caliber-btn caliber-btn-primary"
          >
            <Trash2 aria-hidden="true" className="h-4 w-4" />
            Clean Selected
          </button>
        </div>
      </div>
    </div>
  );
}
