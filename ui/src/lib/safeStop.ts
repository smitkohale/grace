// Safe stop (M7, api/safe_stop.rs): its switch, a project's checkpoints, and
// going back to one.

import { useQuery } from "@tanstack/react-query";
import {
  ApiError,
  type AppliedSwitch,
  type HookRun,
  request,
  type SwitchPlan,
  type ToolId,
} from "./api";
import { isUpToCodex } from "./useHooks";

export type Reason = "session_start" | "risky_command" | "before_restore" | "asked";

export type LeftOut =
  | "credentials"
  | "other_repository"
  | "too_big"
  | "unreadable"
  | "name"
  | "link"
  | "ignored"
  | "graces";

export interface Checkpoint {
  id: string;
  made_ms: number;
  reason: Reason;
  branch: string | null;
}

/** One thing that happened: an AI asked, or there was no checkpoint. */
export interface Note {
  at: string;
  ai: ToolId | null;
  tool_use_id: string | null;
  checkpoint: string | null;
  text: string | null;
}

export interface SafeStopState {
  on: boolean;
  /** Why it can't work in this folder. */
  unavailable: string | null;
  runs: HookRun[];
  /** Newest first. */
  checkpoints: Checkpoint[];
  cut_off: { folders: string[]; bring_back: string | null } | null;
  asked: Note | null;
  /** The worktree it asked from: the checkpoints here have nothing of it. */
  asked_in: string | null;
  missed: Note[];
}

export interface BackPreview {
  checkpoint: Checkpoint;
  files: { path: string; what: "changes" | "appears" | "goes" }[];
  staged: string[];
  files_only: boolean;
  left_alone: { path: string; why: LeftOut }[];
  head_moved: boolean;
  commits_since: number;
  /** Stands for the folder as this preview saw it. */
  seen: string;
}

export interface WentBack {
  undo: Checkpoint | null;
  did: BackPreview;
  /** Where the originals are, when `undo` may not have them just so. */
  kept: string | null;
  /** Why the AI won't hear of it. */
  problem: string | null;
}

export interface AppliedSafeStop extends AppliedSwitch {
  checkpoint: Checkpoint | null;
}

const at = (project: number, path: string) => `/api/projects/${project}${path}`;
const post = <T>(path: string, body: unknown = {}) =>
  request<T>(path, { method: "POST", body: JSON.stringify(body) });

export const safeStop = {
  state: (project: number) => request<SafeStopState>(at(project, "/safe-stop")),
  preview: (project: number, on: boolean) =>
    request<SwitchPlan>(at(project, `/safe-stop/preview?on=${on}`)),
  set: (project: number, on: boolean, files: string[]) =>
    post<AppliedSafeStop>(at(project, "/safe-stop"), { on, files }),
  dismiss: (project: number) => post<SafeStopState>(at(project, "/safe-stop/dismiss")),
  settle: (project: number) => post<SafeStopState>(at(project, "/safe-stop/settle")),
  make: (project: number) => post<Checkpoint>(at(project, "/checkpoints")),
  look: (project: number, checkpoint: string) =>
    request<BackPreview>(at(project, `/checkpoints/${encodeURIComponent(checkpoint)}`)),
  /** Only ever from the person's own press of the button. */
  goBack: (project: number, checkpoint: string, seen: string) =>
    post<WentBack>(at(project, `/checkpoints/${encodeURIComponent(checkpoint)}/restore`), {
      seen,
      yes: true,
    }),
};

/** Which refusal it was, such as "changed" or "gone"; null for anything else. */
export function refusal(error: unknown): { kind: string; about?: unknown } | null {
  if (!(error instanceof ApiError)) return null;
  try {
    const { stop } = JSON.parse(error.message) as { stop?: { kind?: unknown; about?: unknown } };
    return typeof stop?.kind === "string" ? { kind: stop.kind, about: stop.about } : null;
  } catch {
    return null;
  }
}

const LOOK_AGAIN_MS = 4_000;

export const stateKey = (project: number) => ["project", project, "safe-stop"];

/** How things are in a project. Looks again while Codex waits for the person. */
export function useSafeStop(project: number) {
  return useQuery({
    queryKey: stateKey(project),
    queryFn: () => safeStop.state(project),
    refetchInterval: ({ state: { data } }) =>
      data?.runs.some(isUpToCodex) ? LOOK_AGAIN_MS : false,
  });
}

export const backHref = (project: number, checkpoint: string) =>
  `/projects/${project}/safe-stop/${encodeURIComponent(checkpoint)}`;
export const listHref = (project: number) => `/projects/${project}/safe-stop`;
