import { useInfiniteQuery, useQuery } from "@tanstack/react-query";
import {
  ArrowLeft,
  Bot,
  Camera,
  CircleHelp,
  CornerDownLeft,
  FileText,
  Forward,
  Layers,
  ListChecks,
  type LucideIcon,
  MessageSquare,
  RotateCcw,
  Shuffle,
  Webhook,
  Wrench,
} from "lucide-react";
import { useEffect, useRef } from "react";
import { Link } from "wouter";
import { BOUNDARY_ICON } from "../components/boundaryIcons";
import { FlagTurn } from "../components/FlagTurn";
import { KeptChat } from "../components/KeptChat";
import { Button } from "../components/ui/button";
import { Card } from "../components/ui/card";
import { Skeleton } from "../components/ui/skeleton";
import { ApiError, api, type BoundaryRow, type EventKind } from "../lib/api";
import { cn } from "../lib/cn";
import { dateTime, relativeTime } from "../lib/time";
import { usePageTitle } from "../lib/usePageTitle";
import { t } from "../strings/en";

const EVENT_ICON: Record<EventKind, LucideIcon> = {
  user_message: MessageSquare,
  assistant_message: Bot,
  tool_call: Wrench,
  tool_result: CornerDownLeft,
  request_snapshot: Camera,
  instruction_load: FileText,
  compaction: Layers,
  resume: RotateCcw,
  model_switch: Shuffle,
  handoff: Forward,
  task_update: ListChecks,
  hook_run: Webhook,
  unknown: CircleHelp,
};

function boundaryDetail(boundary: BoundaryRow): string | null {
  const d = boundary.detail;
  switch (boundary.kind) {
    case "compaction":
      return t.detail.compaction(
        String(d.trigger ?? "auto"),
        typeof d.pre_tokens === "number" ? d.pre_tokens : undefined,
        typeof d.post_tokens === "number" ? d.post_tokens : undefined,
      );
    case "model_switch":
      return `${String(d.from)} → ${String(d.to)}`;
    default:
      return null;
  }
}

/** One chat, from its start or from the line of its file that a finding cites. */
export function SessionDetail({ id, line }: { id: number; line?: number }) {
  const detail = useInfiniteQuery({
    queryKey: ["session", id, line ?? null],
    queryFn: ({ pageParam }) => api.session(id, { after: pageParam, fromLine: line }),
    initialPageParam: undefined as number | undefined,
    getNextPageParam: (page) => page.next_after ?? undefined,
  });

  const first = detail.data?.pages[0];
  const session = first?.session;
  const events = detail.data?.pages.flatMap((page) => page.events) ?? [];
  const notFound = detail.error instanceof ApiError && detail.error.status === 404;
  // The list starts at the cited line, so that's its first event.
  const cited = useRef<HTMLLIElement>(null);
  const opensAtLine = line !== undefined && events.length > 0;
  useEffect(() => {
    if (opensAtLine) cited.current?.focus();
  }, [opensAtLine]);
  usePageTitle(session ? (session.title ?? t.sessions.untitled) : undefined);
  // "This broke a rule" needs the project's rules.
  const projects = useQuery({
    queryKey: ["projects"],
    queryFn: api.projects,
    enabled: Boolean(session?.project_path),
  });
  const project = projects.data?.find((p) => p.path === session?.project_path);
  const rules = useQuery({
    queryKey: ["project", project?.id, "rules"],
    queryFn: () => api.projectRules(project?.id ?? 0),
    enabled: project?.has_rules === true,
  });
  // Grace can't see what a web chat received, so she couldn't say why it broke a rule.
  const isWeb = session !== undefined && ["chatgpt", "claude", "gemini"].includes(session.tool);
  const flagRules = rules.data?.has_rules && !isWeb ? rules.data.rules : [];
  // The first event of each turn, where its flag goes.
  const turnStarts = new Map<number, number>();
  for (const event of events) {
    if (event.turn !== null && !turnStarts.has(event.turn)) turnStarts.set(event.turn, event.seq);
  }

  return (
    <div className="mx-auto max-w-5xl px-4 py-6 sm:px-8 sm:py-8">
      <Link
        href="/sessions"
        className="inline-flex items-center gap-1 text-teal-strong hover:underline"
      >
        <ArrowLeft className="size-4" aria-hidden="true" />
        {t.detail.back}
      </Link>

      {detail.isPending && (
        <div className="mt-6 space-y-3">
          <Skeleton className="h-9 w-2/3" />
          <Skeleton className="h-5 w-1/2" />
          <Skeleton className="h-40" />
        </div>
      )}
      {detail.isError && (
        <p role="alert" className="mt-6 text-coral">
          {notFound ? t.detail.notFound : t.sessions.loadError}
        </p>
      )}

      {session && first && (
        <>
          <header className="mt-4">
            <h1 className="font-display text-3xl font-semibold tracking-tight break-words">
              {session.title ?? t.sessions.untitled}
            </h1>
            <p className="mt-1 text-muted">
              {[
                session.project_name,
                session.last_active_at
                  ? `${t.detail.lastActive} ${relativeTime(session.last_active_at)}`
                  : null,
                t.sessions.turns(session.turns),
                session.models.join(", ") || null,
                session.version
                  ? t.detail.version(t.toolNames[session.tool], session.version)
                  : t.toolNames[session.tool],
              ]
                .filter(Boolean)
                .join(" · ")}
            </p>
            <details className="mt-2 text-muted">
              <summary className="cursor-pointer">{t.detail.source}</summary>
              <p className="mt-1 font-mono text-xs break-all">{session.source_file}</p>
            </details>
          </header>
          <KeptChat session={session} />

          <section className="mt-8" aria-labelledby="context-changes">
            <h2 id="context-changes" className="font-display text-lg font-semibold">
              {t.detail.contextChanges}
            </h2>
            <p className="text-muted">
              {t.detail.contextChangesHelp}
              {first.boundaries.some((one) => typeof one.detail.pre_tokens === "number") &&
                ` ${t.token}`}
            </p>
            <ol className="mt-3 space-y-2">
              {first.boundaries.map((boundary) => {
                const Icon = BOUNDARY_ICON[boundary.kind];
                const extra = boundaryDetail(boundary);
                const mark = boundary.kind === "handoff" ? boundary.detail.mark : null;
                return (
                  <li key={`${boundary.kind}-${boundary.event_seq}-${boundary.line_no}`}>
                    <Card className="flex flex-wrap items-center gap-x-3 gap-y-1 px-4 py-3">
                      <Icon
                        className={
                          boundary.kind === "compaction"
                            ? "size-5 text-amber-strong"
                            : "size-5 text-teal-strong"
                        }
                        aria-hidden="true"
                      />
                      <span className="font-medium">{t.detail.boundary[boundary.kind]}</span>
                      {extra && <span className="text-muted">{extra}</span>}
                      {typeof mark === "string" && (
                        <Link href={`/handoffs/${mark}`} className="text-teal-strong underline">
                          {t.detail.seeHandoff}
                        </Link>
                      )}
                      <span className="ml-auto font-mono text-xs text-muted">
                        {dateTime(boundary.timestamp)} ·{" "}
                        {t.detail.line(boundary.line_no, session.tool)}
                      </span>
                    </Card>
                  </li>
                );
              })}
            </ol>
          </section>

          <section className="mt-8" aria-labelledby="what-happened">
            <h2 id="what-happened" className="font-display text-lg font-semibold">
              {t.detail.events}
            </h2>
            <p className="text-muted">{t.detail.turnHelp}</p>
            {line !== undefined && (
              <p className="flex flex-wrap gap-x-3">
                <span className="text-muted">{t.detail.fromLine(line, session.tool)}</span>
                <Link href={`/sessions/${id}`} className="text-teal-strong underline">
                  {t.detail.fromStart}
                </Link>
              </p>
            )}
            <Card className="mt-3 overflow-hidden">
              <ol className="divide-y divide-line">
                {events.map((event, index) => {
                  const Icon = EVENT_ICON[event.kind] ?? CircleHelp;
                  const isCited = line !== undefined && index === 0;
                  return (
                    <li
                      key={event.seq}
                      ref={isCited ? cited : undefined}
                      tabIndex={isCited ? -1 : undefined}
                      className={cn(
                        "flex flex-wrap items-start gap-x-3 gap-y-2 px-4 py-2.5",
                        // Its focus ring goes inside: the card clips what's outside.
                        isCited &&
                          "border-l-4 border-l-teal-strong bg-paper pl-3 -outline-offset-2!",
                      )}
                    >
                      <Icon
                        className="mt-0.5 size-4 shrink-0 text-teal-strong"
                        aria-hidden="true"
                      />
                      {/* On a narrow screen, where it happened goes below this. */}
                      <span className="min-w-0 flex-1 basis-48 break-words">{event.summary}</span>
                      <span className="ml-auto shrink-0 font-mono text-xs text-muted">
                        {event.turn !== null && `${t.detail.turn(event.turn)} · `}
                        {t.detail.line(event.line_no, session.tool)}
                      </span>
                      {event.turn !== null &&
                        turnStarts.get(event.turn) === event.seq &&
                        flagRules.length > 0 && (
                          <FlagTurn sessionId={id} turn={event.turn} rules={flagRules} />
                        )}
                    </li>
                  );
                })}
              </ol>
            </Card>
            {detail.hasNextPage && (
              <Button
                variant="secondary"
                className="mt-3"
                onClick={() => void detail.fetchNextPage()}
                disabled={detail.isFetchingNextPage}
              >
                {t.detail.more}
              </Button>
            )}
          </section>
        </>
      )}
    </div>
  );
}
