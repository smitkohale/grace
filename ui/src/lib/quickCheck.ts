import { api, type QuickGoing } from "./api";

const POLL_MS = 1_000;

/** How a project's latest check is going, asked again while it runs. */
export function quickNowQuery(project: number) {
  return {
    queryKey: ["project", project, "quick-now"],
    queryFn: () => api.quickNow(project),
    staleTime: 0,
    refetchInterval: (query: { state: { data?: QuickGoing } }) =>
      query.state.data?.now?.state === "asking" ? POLL_MS : (false as const),
  };
}
