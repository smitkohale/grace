// What `GET /api/scoreboard` answers (crates/grace-core/src/scoreboard.rs).

import type { Of, ToolId } from "./api";

/** A tool, a model in it, or a version of the tool with that model. */
export interface Ai {
  tool: ToolId;
  name: string;
  /** "unknown" when the records don't say. */
  model: string | null;
  version: string | null;
}

/** A place that a number comes from. */
export interface Spot {
  /** Which of the `sessions`. `null` when it's gone. */
  session: number | null;
  line_no: number | null;
  turn: number | null;
  /** The rules lost or broken here. None when all was well. */
  rules: string[];
  /** At a context change: how many rules were checked. */
  checked?: number;
  found_by?: "check" | "flag" | "report";
  /** A hand-off's mark. */
  hand_off?: string;
  /** Whether it's part of what AIs are compared by. */
  fair: boolean;
}

export interface Measure {
  /** What "From your projects" shows too. */
  all: Of;
  /** What AIs are compared by: sessions or hand-offs. */
  fair: Of;
  enough: boolean;
  evidence: Spot[];
}

export type MeasureName = "arrived" | "broke" | "lost";

export interface ScoreRow extends Ai, Record<MeasureName, Measure> {
  sessions: number;
  /** A tool's models, or a model's versions. */
  parts: ScoreRow[];
}

export interface Comparison {
  measure: MeasureName;
  first: Ai;
  second: Ai;
  first_fair: Of;
  second_fair: Of;
  /** How often luck alone would give a difference this big: 0 to 1. */
  luck: number;
  /** `null` when it could be chance. */
  better: "first" | "second" | null;
}

/** A session behind the numbers. */
export interface ScoreSource {
  session_ref: number | null;
  session_id: string;
  source_file: string;
  project_path: string | null;
}

export interface ScoreboardData {
  days: number;
  project: string | null;
  /** How many sessions or hand-offs it takes to say anything. */
  least: number;
  tools: ScoreRow[];
  comparisons: Comparison[];
  sessions: ScoreSource[];
}

/** Its address, which keeps the period and the project for the way back. */
export function scoreboardHref(days?: number, project?: number | null): string {
  return days === undefined ? "/scoreboard" : `/scoreboard/${days}/${project ?? "all"}`;
}
