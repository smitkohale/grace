import { useQuery } from "@tanstack/react-query";
import {
  ClipboardList,
  Forward,
  ListChecks,
  ListPlus,
  type LucideIcon,
  MessageSquare,
  Signpost,
} from "lucide-react";
import { useId } from "react";
import { Link } from "wouter";
import { BriefSwitch } from "../components/BriefSwitch";
import { BOUNDARY_ICON } from "../components/boundaryIcons";
import { ScanProblem } from "../components/ScanProblem";
import { Card } from "../components/ui/card";
import { Skeleton } from "../components/ui/skeleton";
import { api, type OverviewItem } from "../lib/api";
import { lineHref } from "../lib/links";
import { clock, DAY_MS, dayName, dayOf, duration } from "../lib/time";
import { useScan } from "../lib/useScan";
import { t } from "../strings/en";

interface Line {
  icon: LucideIcon;
  text: string;
  more?: string;
  href?: string;
}

/** What a line says, and what it opens. A decision or a task of yours opens nothing. */
function line(item: OverviewItem): Line {
  switch (item.kind) {
    case "session": {
      const title = item.title ?? item.last_prompt ?? t.sessions.untitled;
      const { duration_ms: ms, files_changed: files } = item;
      // One that was left open for days didn't take days.
      const length = ms !== null && ms < DAY_MS ? duration(ms) : null;
      return {
        icon: MessageSquare,
        text: t.overview.session(title, t.toolNames[item.tool]),
        more: [length, files > 0 && t.overview.filesChanged(files)].filter(Boolean).join(" · "),
        href: `/sessions/${item.session_ref}`,
      };
    }
    case "handoff":
      return {
        icon: Forward,
        text: t.overview.handoff(
          t.toolNames[item.to],
          item.got && t.handoff.what(item.got, item.note),
        ),
        href: `/handoffs/${item.mark}`,
      };
    case "context_change":
      return {
        icon: BOUNDARY_ICON[item.change],
        text: t.detail.boundary[item.change],
        href: lineHref(item.source),
      };
    case "problem":
      return {
        icon: ClipboardList,
        text: t.overview.problem(item.rule_id, item.rule_text),
        href: `/problems/${item.incident_id}`,
      };
    case "decision":
      return { icon: Signpost, text: t.overview.decision(item.id, item.text) };
    case "task_added":
      return { icon: ListPlus, text: t.overview.taskAdded(item.text) };
    case "task_done":
      return item.source
        ? {
            icon: ListChecks,
            text: t.overview.taskDone(item.text),
            href: lineHref(item.source),
          }
        : { icon: ListChecks, text: t.overview.yourTaskDone(item.text) };
  }
}

/** The items by day on this computer's clock, newest day first. */
function byDay(items: OverviewItem[]): [string, OverviewItem[]][] {
  const days = new Map<string, OverviewItem[]>();
  for (const item of items) {
    const day = dayOf(item.at);
    days.set(day, [...(days.get(day) ?? []), item]);
  }
  return [...days].sort(([a], [b]) => (a < b ? 1 : -1));
}

function Day({ day, items }: { day: string; items: OverviewItem[] }) {
  const headingId = useId();
  // A decision has only its day, so it comes after the day's timed lines.
  const timed = items.filter((item) => item.at !== day);
  const untimed = items.filter((item) => item.at === day);
  return (
    <section aria-labelledby={headingId} className="mt-6">
      <h3 id={headingId} className="font-display text-base font-semibold">
        {dayName(day)}
      </h3>
      <Card className="mt-2 overflow-hidden">
        <ol className="divide-y divide-line">
          {[...timed, ...untimed].map((item, index) => {
            const { icon: Icon, text, more, href } = line(item);
            return (
              <li
                // biome-ignore lint/suspicious/noArrayIndexKey: the list is only ever replaced whole
                key={`${item.kind}-${item.at}-${index}`}
                className="flex items-start gap-3 px-4 py-2.5"
              >
                <Icon className="mt-0.5 size-4 shrink-0 text-teal-strong" aria-hidden="true" />
                <div className="min-w-0 flex-1 break-words">
                  <span data-what>
                    {href ? (
                      <Link href={href} className="underline-offset-4 hover:underline">
                        {text}
                      </Link>
                    ) : (
                      text
                    )}
                  </span>
                  {more && <p className="text-sm text-muted">{more}</p>}
                </div>
                {item.at !== day && (
                  <time dateTime={item.at} className="shrink-0 font-mono text-xs text-muted">
                    {clock(item.at)}
                  </time>
                )}
              </li>
            );
          })}
        </ol>
      </Card>
    </section>
  );
}

/**
 * A project's Overview tab (DESIGN §3): the switch for new sessions, then the
 * last 7 days, newest first.
 */
export function ProjectOverview({ id }: { id: number }) {
  const headingId = useId();
  const scan = useScan();
  const overview = useQuery({
    queryKey: ["project", id, "overview"],
    queryFn: () => api.overview(id),
  });
  const items = overview.data?.items;

  return (
    <>
      <ScanProblem scan={scan} />
      <BriefSwitch projectId={id} />
      <section className="mt-8" aria-labelledby={headingId}>
        <h2 id={headingId} className="font-display text-lg font-semibold">
          {t.overview.heading}
        </h2>
        {overview.isPending && <Skeleton className="mt-3 h-32" />}
        {overview.isError && (
          <p role="alert" className="mt-3 text-coral">
            {t.overview.loadError}
          </p>
        )}
        {items && items.length === 0 && !scan.failed && (
          <p className="mt-1 text-muted">{t.overview.empty}</p>
        )}
        {items && items.length > 0 && (
          <>
            <p className="text-muted">{t.overview.help}</p>
            {byDay(items).map(([day, happened]) => (
              <Day key={day} day={day} items={happened} />
            ))}
          </>
        )}
      </section>
    </>
  );
}
