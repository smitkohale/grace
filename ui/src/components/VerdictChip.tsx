/** A verdict's label as a chip (DESIGN §3, Why it broke), such as "Lost in hand-off". */
export function VerdictChip({ label }: { label: string }) {
  return (
    <span className="inline-flex items-center rounded-full border border-amber-strong bg-surface px-2.5 py-0.5 text-sm font-medium text-ink">
      {label}
    </span>
  );
}
