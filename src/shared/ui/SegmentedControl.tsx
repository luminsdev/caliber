import { useRef, useState, type KeyboardEvent } from "react";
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
  size?: "default" | "compact";
}

export function SegmentedControl<T extends string>({
  options,
  value,
  disabled = false,
  ariaLabel,
  onChange,
  className,
  size = "default",
}: SegmentedControlProps<T>) {
  const buttonRefs = useRef<(HTMLButtonElement | null)[]>([]);
  const [focusedIndex, setFocusedIndex] = useState<number | null>(null);

  const activeIndex =
    value === null
      ? -1
      : options.findIndex((option) => option.value === value);
  const count = Math.max(1, options.length);
  const isCompact = size === "compact";
  const focusableIndex =
    focusedIndex !== null && focusedIndex >= 0 && focusedIndex < options.length
      ? focusedIndex
      : activeIndex >= 0
        ? activeIndex
        : 0;

  const handleKeyDown = (
    event: KeyboardEvent<HTMLButtonElement>,
    index: number,
  ) => {
    if (options.length === 0) return;

    let nextIndex: number | null = null;
    if (event.key === "ArrowRight") {
      nextIndex = (index + 1) % options.length;
    } else if (event.key === "ArrowLeft") {
      nextIndex = (index - 1 + options.length) % options.length;
    } else if (event.key === "Home") {
      nextIndex = 0;
    } else if (event.key === "End") {
      nextIndex = options.length - 1;
    }

    if (nextIndex === null) return;
    event.preventDefault();
    setFocusedIndex(nextIndex);
    buttonRefs.current[nextIndex]?.focus();
  };

  return (
    <div
      role="group"
      aria-label={ariaLabel}
      className={cn(
        "relative inline-grid max-w-full items-center rounded-lg bg-[var(--fill)] p-0.5 forced-colors:border forced-colors:border-[ButtonBorder]",
        className,
      )}
      style={{ gridTemplateColumns: `repeat(${count}, minmax(0, 1fr))` }}
    >
      {activeIndex >= 0 ? (
        <span
          aria-hidden="true"
          className="pointer-events-none absolute inset-y-0.5 left-0.5 rounded-[0.375rem] bg-[var(--segment)] shadow-[inset_0_2px_0_0_var(--control-light),0_0_0_1px_var(--segment-edge),0_1px_2px_var(--control-shadow)] transition-transform duration-200 ease-[var(--ease-snappy)] forced-colors:hidden"
          style={{
            width: `calc((100% - 4px) / ${count})`,
            transform: `translateX(${activeIndex * 100}%)`,
          }}
        />
      ) : null}
      {options.map((option, index) => {
        const selected = value !== null && option.value === value;
        return (
          <button
            key={option.value}
            ref={(el) => {
              buttonRefs.current[index] = el;
            }}
            type="button"
            tabIndex={index === focusableIndex ? 0 : -1}
            aria-pressed={selected}
            disabled={disabled}
            onClick={() => onChange(option.value)}
            onFocus={() => setFocusedIndex(index)}
            onKeyDown={(event) => handleKeyDown(event, index)}
            className={cn(
              "relative z-10 cursor-pointer rounded-[0.375rem] border border-transparent font-medium transition-colors duration-150 disabled:cursor-not-allowed disabled:opacity-50",
              isCompact
                ? "px-3 py-1 text-[0.875rem] leading-5 whitespace-nowrap"
                : "flex flex-wrap items-center justify-center gap-x-1 px-2.5 py-1 text-[0.875rem] leading-5 @2xl:flex-nowrap @2xl:px-3.5 @2xl:whitespace-nowrap",
              selected
                ? "text-[var(--segment-ink)] forced-colors:border-[Highlight] forced-colors:bg-[Highlight] forced-colors:text-[HighlightText]"
                : "text-[var(--ink-muted)] hover:text-[var(--ink-primary)]",
            )}
          >
            <span>{option.label}</span>
            {option.hint ? (
              <span
                className={cn(
                  "text-xs font-normal text-[var(--ink-muted)]",
                  selected && "forced-colors:text-[HighlightText]",
                  isCompact && "ml-1",
                )}
              >
                ({option.hint})
              </span>
            ) : null}
          </button>
        );
      })}
    </div>
  );
}
