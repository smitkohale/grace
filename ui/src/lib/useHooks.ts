import { useQuery } from "@tanstack/react-query";
import { t } from "../strings/en";
import { api, type HookRun } from "./api";

const LOOK_AGAIN_MS = 4_000;

/** Codex passes over it until the person does something there, not in Grace. */
export const isUpToCodex = ({ state }: HookRun) => state === "waiting" || state === "switched_off";

/** The AIs that don't run it yet, by name. */
export const notRunBy = (runs: HookRun[] = []) =>
  runs.filter((run) => run.state !== "on").map((run) => t.toolNames[run.tool]);

/** Whether each AI runs what's on in a project. Looks again while Codex waits. */
export function useHooks(project: number | null) {
  return useQuery({
    queryKey: ["project", project, "hooks"],
    queryFn: () => api.hooks(project as number),
    enabled: project !== null,
    refetchInterval: ({ state: { data } }) =>
      data && [...data.blocks, ...data.note].some(isUpToCodex) ? LOOK_AGAIN_MS : false,
  });
}
