import type { DeliveryStatus } from "../lib/api";
import { cn } from "../lib/cn";
import { t } from "../strings/en";

export type CubeStatus = DeliveryStatus | "not_checked";

/**
 * The status cube (DESIGN §6): solid for reached, half-filled for cut short or
 * changed, hollow for lost, dashed when it isn't checked yet or couldn't be.
 * The shape is always paired with its word, so colour is never the only signal.
 */
export function StatusCube({
  status,
  tool,
  className,
}: {
  status: CubeStatus;
  /** Read out first ("Claude Code: Lost") where several tools share a row. */
  tool?: string;
  className?: string;
}) {
  const unknown = status === "not_checked" || status === "not_on_record";
  return (
    <span data-status={status} className={cn("inline-flex items-center gap-1.5", className)}>
      <svg width="16" height="16" viewBox="0 0 16 16" aria-hidden="true" className="shrink-0">
        {status === "reached" && (
          <rect
            x="2"
            y="2"
            width="12"
            height="12"
            rx="2"
            className="fill-teal stroke-teal-strong"
            strokeWidth="1.5"
          />
        )}
        {(status === "cut_short" || status === "changed") && (
          <>
            <rect
              x="2"
              y="2"
              width="12"
              height="12"
              rx="2"
              className="fill-none stroke-amber-strong"
              strokeWidth="1.5"
            />
            <path
              d="M2.75 8 H13.25 V12.5 a1.25 1.25 0 0 1 -1.25 1.25 H4 a1.25 1.25 0 0 1 -1.25 -1.25 Z"
              className="fill-amber"
            />
          </>
        )}
        {status === "lost" && (
          <rect
            x="2"
            y="2"
            width="12"
            height="12"
            rx="2"
            className="fill-none stroke-coral"
            strokeWidth="1.75"
          />
        )}
        {unknown && (
          <rect
            x="2"
            y="2"
            width="12"
            height="12"
            rx="2"
            className="fill-none stroke-muted"
            strokeWidth="1.5"
            strokeDasharray="2.5 2"
          />
        )}
      </svg>
      {tool && <span className="sr-only">{tool}:</span>}
      <span
        className={cn(
          "text-sm",
          status === "lost" ? "text-coral" : unknown ? "text-muted" : "text-ink",
        )}
      >
        {t.cube[status]}
      </span>
    </span>
  );
}
