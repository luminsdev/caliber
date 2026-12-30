/** Decoration for a size that is written next to it. `share` is between 0 and 1. */
export function SizeBar({ share }: { share: number }) {
  // Any size above zero stays visible as a sliver.
  const percent = share > 0 ? Math.min(100, Math.max(1, share * 100)) : 0;

  return (
    <div
      aria-hidden="true"
      className="h-1.5 w-full overflow-hidden rounded-full bg-[var(--fill)]"
    >
      <div
        className="h-full rounded-full bg-[var(--ink-secondary)]"
        style={{ width: `${percent}%` }}
      />
    </div>
  );
}
