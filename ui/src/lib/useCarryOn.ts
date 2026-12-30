import {
  type QueryClient,
  skipToken,
  useMutation,
  useQuery,
  useQueryClient,
} from "@tanstack/react-query";
import { useRef } from "react";
import { useLocation } from "wouter";
import { t } from "../strings/en";
import { api, errorMessage, type HandoffApp, type ToolId } from "./api";
import { copyText } from "./copy";
import { wouldMiss } from "./handoffs";

/** From the project's last session, or its last one with `from`. */
export interface Way {
  project: number;
  to: ToolId;
  from?: ToolId;
}

/** The page that says what the other AI wouldn't get, and asks. */
export function continueHref({ project, to, from }: Way): string {
  const path = `/projects/${project}/continue/${to}`;
  return from ? `${path}/from/${from}` : path;
}

export function planQuery({ project, to, from }: Way) {
  return {
    queryKey: ["handoff-plan", project, to, from ?? null],
    queryFn: () => api.handoffPlan(project, to, from),
  };
}

/** What Grace has done with a note. */
export interface Sent {
  copied: boolean;
  opening: boolean;
  /** The app she opened, if there's one she knows. */
  app: HandoffApp | null;
  /** The note went with it, so its message box has it. */
  filled: boolean;
  /** Why no app opened. */
  problem: string | null;
}

const sentKey = (mark: string) => ["handoff-sent", mark];

/** What she did since the window opened: an old hand-off's page claims nothing. */
export function useSent(mark: string): Sent | undefined {
  return useQuery<Sent>({ queryKey: sentKey(mark), queryFn: skipToken }).data;
}

/** Opens the other app with the note, and remembers how that went. */
export async function openApp(queryClient: QueryClient, mark: string, copied: boolean) {
  const nothing: Sent = { copied, opening: false, app: null, filled: false, problem: null };
  const remember = (sent: Partial<Sent>) =>
    queryClient.setQueryData<Sent>(sentKey(mark), { ...nothing, ...sent });
  const before = queryClient.getQueryData<Sent>(sentKey(mark));
  remember({ opening: true, app: before?.app ?? null });
  try {
    remember(await api.openHandoff(mark));
  } catch (error) {
    remember({ problem: errorMessage(error, t.handoff.error) });
  }
}

/** To ask first when something wouldn't arrive, to add it, or to go on as it is. */
export type How = "ask" | "add" | "as_it_is";

/**
 * Carries on in another AI (spec §8.5): writes the note, copies it, opens the
 * other app and shows the hand-off's page. A page can only copy while it has
 * the focus, so that comes before the app opens.
 */
export function useCarryOn(way: Way) {
  const queryClient = useQueryClient();
  const [, navigate] = useLocation();
  const running = useRef(false);
  const carryOn = useMutation({
    mutationFn: async (how: How) => {
      if (how === "ask") {
        const plan = await queryClient.fetchQuery({ ...planQuery(way), staleTime: 0 });
        if (wouldMiss(plan).length > 0) {
          navigate(continueHref(way));
          return;
        }
      }
      const { project, to, from } = way;
      const { handoff } = await api.startHandoff(project, { to, from, add_rules: how === "add" });
      const opened = openApp(queryClient, handoff.mark, await copyText(handoff.note));
      navigate(`/handoffs/${handoff.mark}`);
      for (const queryKey of [["project", project], ["changes"], ["change-groups"]]) {
        void queryClient.invalidateQueries({ queryKey });
      }
      await opened;
    },
    onSettled: () => {
      running.current = false;
    },
  });
  return {
    go: (how: How) => {
      if (running.current) return;
      running.current = true;
      carryOn.mutate(how);
    },
    /** What it's doing now, if anything. */
    doing: carryOn.isPending ? carryOn.variables : null,
    problem: carryOn.isError ? errorMessage(carryOn.error, t.handoff.error) : null,
  };
}
