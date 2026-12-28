import type { Cite } from "./api";

/** A session, opened at the transcript line a finding cites (R11). */
export function lineHref(at: Pick<Cite, "session_ref" | "line_no">): string {
  return `/sessions/${at.session_ref}/line/${at.line_no}`;
}
