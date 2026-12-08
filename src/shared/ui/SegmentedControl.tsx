import { cn } from "./cn";

export interface SegmentedOption<T extends string> {
  value: T;
  label: string;
  hint?: string;
}

export interface SegmentedControlProps<T extends string> {
  options: readonly SegmentedOption<T>[];
  value: T | null;
  disabled?: boolean;
  ariaLabel: string;
  onChange: (value: T) => void;
  className?: string;
}

export function SegmentedControl<T extends string>({
  options,
  value,
  disabled = false,
  ariaLabel,
  onChange,
  className,
}: SegmentedControlProps<T>) {
  const activeIndex =
    value === null
      ? -1
      : options.findIndex((option) => option.value === value);
  const count = Math.max(1, options.length);

  return (
    <div
      role="group"
      aria-label={ariaLabel}
      className={cn(
        "relative inline-grid items-center rounded-lg border border-[var(--border-subtle)] bg-[var(--well)] p-0.5",
        className,
      )}
      style={{ gridTemplateColumns: `repeat(${count}, minmax(0, 1fr))` }}
    >
      {activeIndex >= 0 ? (
        <span
          aria-hidden="true"
          className="pointer-events-none absolute inset-y-0.5 left-0.5 rounded-[0.375rem] border border-[var(--border-subtle)] bg-[var(--surface-raised)] shadow-[var(--shadow-control)] transition-transform duration-180 ease-[var(--ease-snappy)]"
          style={{
            width: `calc((100% - 4px) / ${count})`,
            transform: `translateX(${activeIndex * 100}%)`,
          }}
        />
      ) : null}
      {options.map((option) => {
        const selected = value !== null && option.value === value;
        return (
          <button
            key={option.value}
            type="button"
            aria-pressed={selected}
            disabled={disabled}
            onClick={() => onChange(option.value)}
            className={cn(
              "relative z-10 cursor-pointer rounded-[0.375rem] px-3 py-1.5 text-[0.8125rem] font-medium whitespace-nowrap transition-colors duration-150 disabled:cursor-not-allowed disabled:opacity-50",
              selected
                ? "text-[var(--ink-primary)]"
                : "text-[var(--ink-muted)] hover:text-[var(--ink-secondary)]",
            )}
          >
            <span>{option.label}</span>
            {option.hint ? (
              <span className="ml-1 text-[0.6875rem] font-normal text-[var(--ink-muted)]">
                ({option.hint})
              </span>
            ) : null}
          </button>
        );
      })}
    </div>
  );
}
