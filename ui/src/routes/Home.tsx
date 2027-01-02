import { useQuery } from "@tanstack/react-query";
import { CircleDot } from "lucide-react";
import { type ReactNode, useId } from "react";
import { Link } from "wouter";
import { ContinueButton } from "../components/ContinueButton";
import { PackLink } from "../components/PackLink";
import { ReaderOffer } from "../components/ReaderOffer";
import { ScanProblem } from "../components/ScanProblem";
import { Card } from "../components/ui/card";
import { Skeleton } from "../components/ui/skeleton";
import {
  api,
  type HomeData,
  type NeedsALook,
  type NextStep,
  type ResumeCard,
  type Uncommitted,
} from "../lib/api";
import { lineHref } from "../lib/links";
import { DAY_MS, duration, relativeTime } from "../lib/time";
import { usePageTitle } from "../lib/usePageTitle";
import { useReaders } from "../lib/useReaders";
import { useScan } from "../lib/useScan";
import { GraceMascot } from "../mascot/GraceMascot";
import { t } from "../strings/en";

/** How many of each list a card shows. */
const SHOWN = 5;

/** When today began on this computer's clock. */
function todayFrom(): number {
  const now = new Date();
  return new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime();
}

/**
 * The next step, with uncommitted changes from git, which load after the
 * card: they come after a problem or a task in progress (spec §8.4).
 */
function stepWith(step: NextStep, uncommitted: Uncommitted | null | undefined): NextStep {
  const files = uncommitted?.files.length ?? 0;
  if (files > 0 && (step.kind === "last_asked" || step.kind === "open_session")) {
    return { kind: "uncommitted", files };
  }
  return step;
}

function NextStepBox({ step }: { step: NextStep }) {
  const [sentence, link] = (() => {
    switch (step.kind) {
      case "problem":
        return [
          t.home.step.problem(step.rule_id, step.rule_text),
          { href: `/problems/${step.incident_id}`, label: t.home.seeWhy(step.rule_id) },
        ];
      case "task":
        return [
          t.home.step.task(step.text),
          { href: lineHref(step.at), label: t.home.openSession },
        ];
      case "uncommitted":
        return [t.home.step.uncommitted(step.files), null];
      case "last_asked":
        return [
          t.home.step.lastAsked(step.text),
          { href: lineHref(step.at), label: t.home.openSession },
        ];
      case "open_session":
        return [
          t.home.step.openSession,
          { href: `/sessions/${step.session_ref}`, label: t.home.openSession },
        ];
    }
  })();
  return (
    <div className="mt-4 rounded-control border border-teal-strong/40 bg-paper px-4 py-3">
      <p className="text-sm font-medium text-muted">{t.home.nextStep}</p>
      <p className="mt-1 break-words">{sentence}</p>
      {link && (
        <Link href={link.href} className="mt-2 inline-block text-teal-strong underline">
          {link.label}
        </Link>
      )}
    </div>
  );
}

function Detail({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className="mt-3">
      <h3 className="text-sm font-medium text-muted">{label}</h3>
      <div className="mt-1">{children}</div>
    </div>
  );
}

function ProjectCard({ card }: { card: ResumeCard }) {
  const headingId = useId();
  const uncommitted = useQuery({
    // Apart from ["home"], so a scan doesn't run git for every card again.
    queryKey: ["uncommitted", card.project.id],
    queryFn: () => api.uncommitted(card.project.id),
    staleTime: 30_000,
  });
  const session = card.last_session;
  const parts: string[] = [t.toolNames[session.tool], relativeTime(session.last_active_at)];
  if (session.duration_ms !== null && session.duration_ms < DAY_MS) {
    parts.push(duration(session.duration_ms));
  } else if (session.started_at) {
    parts.push(t.home.started(relativeTime(session.started_at)));
  }
  // 0 when you typed nothing: something else started the session.
  if (session.turns > 0) parts.push(t.home.turns(session.turns));
  const files = card.files_changed;
  const shownFiles = files.recent.slice(0, SHOWN);
  const tasks = card.open_tasks.slice(0, SHOWN);
  const changed = uncommitted.data?.files.length ?? 0;

  return (
    <Card className="px-5 py-4">
      <section aria-labelledby={headingId}>
        <div className="flex flex-wrap items-baseline justify-between gap-x-4 gap-y-1">
          <h2 id={headingId} className="font-display text-xl font-semibold break-words">
            {card.project.name}
          </h2>
          <Link
            href={`/projects/${card.project.id}/overview`}
            aria-label={t.home.openProjectLabel(card.project.name)}
            className="text-teal-strong underline"
          >
            {t.home.openProject}
          </Link>
        </div>
        <p className="text-muted">{t.home.lastSession(parts.filter(Boolean))}</p>

        {card.last_asked && (
          <Detail label={t.home.youAsked}>
            <Link
              href={lineHref(card.last_asked.at)}
              className="break-words underline-offset-4 hover:underline"
            >
              {t.home.quote(card.last_asked.text)}
            </Link>
          </Detail>
        )}
        {files.total > 0 && (
          <Detail label={t.home.filesChanged}>
            <ul className="space-y-0.5">
              {shownFiles.map((file) => (
                <li key={file.path} className="font-mono text-sm break-all">
                  {file.path}
                </li>
              ))}
              {files.total > shownFiles.length && (
                <li className="text-muted">{t.home.more(files.total - shownFiles.length)}</li>
              )}
            </ul>
          </Detail>
        )}
        {tasks.length > 0 && (
          <Detail label={t.home.openTasks}>
            <ul className="space-y-0.5">
              {tasks.map((task) => (
                <li key={`${task.at.session_ref}-${task.text}`} className="break-words">
                  <Link href={lineHref(task.at)} className="underline-offset-4 hover:underline">
                    {task.text}
                  </Link>
                  {task.status === "in_progress" && (
                    <span className="ml-2 inline-flex items-center gap-1 rounded-full border border-teal-strong px-2 text-sm text-teal-strong">
                      <CircleDot className="size-3" aria-hidden="true" />
                      {t.home.inProgress}
                    </span>
                  )}
                </li>
              ))}
              {card.open_tasks.length > tasks.length && (
                <li className="text-muted">{t.home.more(card.open_tasks.length - tasks.length)}</li>
              )}
            </ul>
          </Detail>
        )}
        {card.your_tasks.length > 0 && (
          <Detail label={t.home.yourTasks}>
            <ul className="space-y-0.5">
              {card.your_tasks.slice(0, SHOWN).map((task) => (
                <li key={task.id} className="break-words">
                  {task.text}
                </li>
              ))}
              {card.your_tasks.length > SHOWN && (
                <li className="text-muted">{t.home.more(card.your_tasks.length - SHOWN)}</li>
              )}
            </ul>
          </Detail>
        )}
        {card.open_problems.length > 0 && (
          <Detail label={t.home.problems}>
            <ul className="space-y-0.5">
              {card.open_problems.map((problem) => (
                <li key={problem.incident_id} className="break-words">
                  <Link
                    href={`/problems/${problem.incident_id}`}
                    className="underline-offset-4 hover:underline"
                  >
                    {`${problem.rule_id} ${problem.rule_text}`}
                  </Link>
                </li>
              ))}
            </ul>
          </Detail>
        )}
        {changed > 0 && <p className="mt-3 text-muted">{t.home.uncommitted(changed)}</p>}
        <NextStepBox step={stepWith(card.next_step, uncommitted.data)} />
        <div className="mt-4 space-y-2">
          <ContinueButton project={card.project.id} name={card.project.name} last={session.tool} />
          <PackLink project={card.project.id} name={card.project.name} />
        </div>
      </section>
    </Card>
  );
}

/** One thing that needs a look, linked to where to look. */
function look(item: NeedsALook): { key: string; href: string; text: string } {
  switch (item.kind) {
    case "problem":
      return {
        key: `problem-${item.incident_id}`,
        href: `/problems/${item.incident_id}`,
        text: t.home.look.broken(item.rule_id, item.project),
      };
    case "lost":
      return {
        key: `lost-${item.project_id}-${item.at.line_no}-${item.change}`,
        href: `/projects/${item.project_id}`,
        text: t.home.look.lost(
          item.rules.map((rule) => rule.rule_id),
          item.change,
          item.project,
        ),
      };
    case "handoff":
      return {
        key: `handoff-${item.mark}`,
        href: `/handoffs/${item.mark}`,
        text: t.home.look.handoff(
          item.rules.map((rule) => rule.rule_id),
          t.toolNames[item.tool],
          item.project,
        ),
      };
    case "memory":
      return {
        key: `memory-${item.project_id}-${item.source}`,
        href: `/projects/${item.project_id}`,
        text: t.memory.look(t.memory.sources[item.source], item.rules, item.project),
      };
    case "saved_test":
      return {
        key: `saved-test-${item.incident_id}`,
        href: `/problems/${item.incident_id}`,
        text: t.why.testLook(item.rule_id, item.project, item.file),
      };
    case "safe_stop":
      return {
        key: `safe-stop-${item.project_id}`,
        href: `/projects/${item.project_id}/safe-stop`,
        text: t.safeStop.look(item.tool && t.toolNames[item.tool], item.project),
      };
  }
}

/** Grace, with today's status and what needs a look. */
function Greeting({
  data,
  reading,
  tools,
}: {
  data: HomeData | undefined;
  reading: boolean;
  tools: string[];
}) {
  const needsALook = data?.needs_a_look.map(look) ?? [];
  const nothingYet = data?.cards.length === 0 && needsALook.length === 0;
  const status = (() => {
    if (!data) return "";
    if (needsALook.length > 0) return t.home.needsALook(needsALook.length);
    if (nothingYet) return reading ? t.sessions.reading : t.home.empty(tools);
    return data.all_reached_today ? t.home.allReached : t.home.nothingToday;
  })();
  const pose = nothingYet ? (reading ? "thinking" : "sleeping") : "idle";
  return (
    <Card className="flex flex-wrap items-center gap-x-6 gap-y-4 px-5 py-4">
      <GraceMascot state={pose} size="card" />
      <div className="min-w-0 flex-1 basis-64">
        <p role="status" className="text-lg font-medium">
          {status}
        </p>
        {needsALook.length > 0 && (
          <ul aria-label={t.home.look.label} className="mt-2 space-y-1">
            {needsALook.map((item) => (
              <li key={item.key} className="break-words">
                <Link href={item.href} className="text-teal-strong underline">
                  {item.text}
                </Link>
              </li>
            ))}
          </ul>
        )}
      </div>
    </Card>
  );
}

/** Home (DESIGN §3): today's status, then where you left off in each project. */
export function Home() {
  usePageTitle(t.home.pageTitle);
  const scan = useScan();
  const { readers, names } = useReaders();
  const home = useQuery({ queryKey: ["home"], queryFn: () => api.home(todayFrom()) });
  const data = home.data;
  // After a failed scan she still names what needs a look, but can't say that
  // nothing does.
  const greets = scan.failed ? !!data?.needs_a_look.length : data || !home.isError;

  return (
    <div className="mx-auto max-w-5xl px-4 py-6 sm:px-8 sm:py-8">
      <h1 className="font-display text-3xl font-semibold tracking-tight">{t.home.title}</h1>
      <ScanProblem scan={scan} />
      <div className="mt-6 space-y-4">
        {home.isError && (
          <p role="alert" className="text-coral">
            {t.home.loadError}
          </p>
        )}
        {greets && <Greeting data={data} reading={scan.scanning} tools={names} />}
        {readers
          .filter((reader) => reader.offer)
          .map((reader) => (
            <ReaderOffer key={reader.tool} reader={reader} rescan={scan.rescan} />
          ))}
        {home.isPending && <Skeleton className="h-48" />}
        {data && data.cards.length > 0 && (
          <ul className="space-y-4">
            {data.cards.map((card) => (
              <li key={card.project.id}>
                <ProjectCard card={card} />
              </li>
            ))}
          </ul>
        )}
      </div>
    </div>
  );
}
