import { type QueryClient, queryOptions } from "@tanstack/react-query";
import { type Citation, request } from "./api";

/** Find the moment (spec §8.9): what a search would send, one under way, and what it found. */

/** What to look into. Left out, Grace picks. */
export interface Wanted {
  break_id?: number;
  /** In millionths of a US dollar, like every cost here. */
  cap?: number;
}

export interface Point {
  turn: number | null;
  step: number;
  line_no: number;
}

/** A request that can be sent. */
export interface Step extends Point {
  /** From 1, in the chat's order. */
  number: number;
  bytes: number;
  messages: number;
}

export interface MomentPlan {
  incident_id: number;
  break_id: number;
  rule_id: string;
  points: number;
  missing: number;
  /** The one it sends first. */
  first: Step;
  /** The one just before the break, nearly always the longest. */
  last: Step;
  models: string[];
  /** `null` without an AI that can be asked. */
  to: { name: string; address: string } | null;
  estimate: { points: number; runs: number; likely: number; most: number; one_answer: number };
  cap: number;
  /** Parts of all it can send that look like a secret. They're sent too. */
  secrets: number;
  notes: string[];
  needs: string | null;
  /** Stands for exactly this plan. */
  token: string | null;
}

export interface ShownRequest {
  step: Step;
  to: string;
  betas: string;
  body: string;
  hidden: number;
}

export interface Tally {
  point: Point;
  broke: number;
  runs: number;
  part: string | null;
}

export type Stop =
  | { type: "cap_reached" | "stopped_by_you" | "chat_changed" }
  | { type: "model_failed"; error: string };

export type Outcome =
  | { type: "found"; at: Tally; before: Tally }
  | { type: "from_the_start"; at: Tally }
  | { type: "not_reproduced"; last: Tally }
  | { type: "comes_and_goes"; seen: Tally; last: Tally }
  | { type: "stopped"; why: Stop; clean: Tally | null; broken: Tally | null }
  | { type: "nothing_to_replay" };

export interface Moment {
  rule_id: string;
  outcome: Outcome;
  sentence: string;
  changed: Citation[];
  confidence: "high" | "medium" | "low";
  confidence_reasons: string[];
  tried: Tally[];
  runs: number;
  spent: number;
}

export interface MomentNow {
  running: {
    answers: number;
    spent: number;
    stopping: boolean;
    most_answers: number;
    cap: number;
  } | null;
  last: { break_id: number; found_at: string; result: Moment } | null;
  /** Why the last one couldn't end, when that's on Grace. */
  problem: string | null;
}

const at = (id: number, rest = "") => `/api/incidents/${id}/moment${rest}`;
const post = (body: unknown) => ({ method: "POST", body: JSON.stringify(body) });

export const momentApi = {
  now: (id: number) => request<MomentNow>(at(id)),
  plan: (id: number, wanted: Wanted) => request<MomentPlan>(at(id, "/plan"), post(wanted)),
  /** One request in full. The plan's options are needed to find it again. */
  request: (id: number, number: number, wanted: Wanted) => {
    const query = new URLSearchParams();
    for (const [name, value] of Object.entries(wanted)) query.set(name, String(value));
    return request<ShownRequest>(at(id, `/requests/${number}?${query}`));
  },
  /** The person's yes to the plan with this token. */
  start: (id: number, wanted: Wanted, token: string) =>
    request<MomentNow>(at(id), post({ ...wanted, token })),
  stop: (id: number) => request<MomentNow>(at(id, "/stop"), { method: "POST" }),
};

/** Asked again every second while a search runs. */
export const momentQuery = (id: number) =>
  queryOptions({
    queryKey: ["moment", id],
    queryFn: () => momentApi.now(id),
    refetchInterval: (query) => (query.state.data?.running ? 1_000 : false),
  });

export const setMoment = (client: QueryClient, id: number, now: MomentNow) =>
  client.setQueryData(momentQuery(id).queryKey, now);

/** Such as "$1.20", rounded up, so it's never less than it is. */
export function dollars(millionths: number): string {
  return `$${(Math.ceil(millionths / 10_000) / 100).toFixed(2)}`;
}

/** An amount the person typed, in millionths. `null` when it isn't one. */
export function amount(typed: string): number | null {
  const text = typed
    .trim()
    .replace(/^\$\s*/, "")
    .replace(",", ".");
  if (!/^(\d+\.?\d*|\.\d+)$/.test(text)) return null;
  const millionths = Math.round(Number(text) * 1_000_000);
  return millionths > 0 && millionths <= 1e12 ? millionths : null;
}

export function size(bytes: number): string {
  return bytes >= 1_000_000
    ? `${(bytes / 1_000_000).toFixed(1)} MB`
    : `${Math.ceil(bytes / 1000)} KB`;
}
