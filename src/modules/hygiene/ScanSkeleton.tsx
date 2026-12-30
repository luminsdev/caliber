/** Placeholder rows until a first scan reports its first result. */
export function ScanSkeleton({ label }: { label: string }) {
  return (
    <div aria-busy="true" aria-label={label} className="caliber-ledger">
      {[0, 1, 2].map((index) => (
        <div
          key={index}
          className="flex items-center justify-between gap-4 py-3.5"
        >
          <div className="min-w-0 flex-1 space-y-1.5">
            <div className="caliber-skeleton h-4 w-44 max-w-full rounded-md" />
            <div className="caliber-skeleton h-3 w-72 max-w-full rounded-md" />
          </div>
          <div className="caliber-skeleton h-4 w-20 shrink-0 rounded-md" />
        </div>
      ))}
    </div>
  );
}
