import { cn } from "./cn";

export interface SwitchProps {
  id?: string;
  checked: boolean;
  disabled?: boolean;
  busy?: boolean;
  ariaLabel: string;
  onChange: (checked: boolean) => void;
  className?: string;
}

export function Switch({
  id,
  checked,
  disabled = false,
  busy = false,
  ariaLabel,
  onChange,
  className,
}: SwitchProps) {
  const isDisabled = disabled || busy;

  return (
    <button
      id={id}
      type="button"
      role="switch"
      aria-checked={checked}
      aria-busy={busy || undefined}
      aria-label={ariaLabel}
      disabled={isDisabled}
      onClick={() => onChange(!checked)}
      className={cn(
        "relative inline-flex h-[1.375rem] w-10 shrink-0 cursor-pointer items-center rounded-full border p-0.5 transition-[background-color,border-color,opacity] duration-150 ease-out disabled:cursor-not-allowed disabled:opacity-50",
        checked
          ? "border-[var(--accent-solid)] bg-[var(--accent-solid)] forced-colors:border-[Highlight] forced-colors:bg-[Highlight] forced-colors:disabled:border-[GrayText] forced-colors:disabled:bg-[ButtonFace]"
          : "border-[var(--border-strong)] bg-transparent hover:border-[var(--ink-muted)] forced-colors:border-[ButtonBorder] forced-colors:bg-[ButtonFace] forced-colors:disabled:border-[GrayText] forced-colors:disabled:bg-[ButtonFace]",
        className,
      )}
    >
      <span
        aria-hidden="true"
        className={cn(
          "pointer-events-none block h-4 w-4 rounded-full transition-[background-color,transform] duration-150 ease-[var(--ease-snappy)] forced-colors:border-2",
          checked
            ? "translate-x-[1.125rem] bg-[var(--accent-on-solid)] forced-colors:border-[HighlightText] forced-colors:bg-[HighlightText]"
            : "translate-x-0 bg-[var(--ink-secondary)] forced-colors:border-[ButtonText] forced-colors:bg-[ButtonText]",
          isDisabled && "forced-colors:border-[GrayText] forced-colors:bg-[GrayText]",
          busy && "opacity-75",
        )}
      />
    </button>
  );
}
