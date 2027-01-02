import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  ArrowLeft,
  Check,
  CircleHelp,
  Copy,
  type LucideIcon,
  Minus,
  RefreshCw,
  Square,
  X,
} from "lucide-react";
import { type ReactNode, useEffect, useRef, useState } from "react";
import { Link } from "wouter";
import { NotInAntigravity } from "../components/NotInAntigravity";
import { BusyButton } from "../components/ui/busy-button";
import { Button } from "../components/ui/button";
import { Card } from "../components/ui/card";
import { Skeleton } from "../components/ui/skeleton";
import {
  ApiError,
  api,
  errorMessage,
  type QuickGoing,
  type QuickMark,
  type QuickNow,
  type QuickWanted,
  type ToolId,
} from "../lib/api";
import { copyText, pasteKeys } from "../lib/copy";
import { quickNowQuery } from "../lib/quickCheck";
import { relativeTime } from "../lib/time";
import { usePageTitle } from "../lib/usePageTitle";
import { useReaders } from "../lib/useReaders";
import { GraceMascot } from "../mascot/GraceMascot";
import { t } from "../strings/en";

/** A result older than this is only among the earlier ones. */
const KEEP_MS = 60 * 60_000;
/** The AIs a check can ask. */
const ASKED: ToolId[] = ["claude_code", "codex"];

/**
 * The Quick check (spec §8.8): what it asks and costs, asking after a yes, and
 * which rules the AI still knew. It goes on when the page is left.
 */
export function QuickCheck({ id }: { id: number }) {
  const projects = useQuery({ queryKey: ["projects"], queryFn: api.projects });
  const project = projects.data?.find((one) => one.id === id);
  usePageTitle(project && t.quick.pageTitle(project.name));
  const queryClient = useQueryClient();
  const query = quickNowQuery(id);
  const going = useQuery(query);
  // The check whose result the person has left behind, by when it started.
  const [left, setLeft] = useState<string | null>(null);
  const now = going.data?.now ?? null;
  const old = now?.ended_at ? Date.now() - Date.parse(now.ended_at) > KEEP_MS : false;
  const shown = now && !old && now.started_at !== left ? now : null;
  const setNow = (next: QuickNow) =>
    queryClient.setQueryData<QuickGoing>(query.queryKey, (before) => ({
      offer: before?.offer ?? null,
      now: next,
    }));

  const state = going.isPending ? "loading" : (shown?.state ?? "before");
  // What was pressed goes away with each step, so the focus follows along.
  const main = useRef<HTMLDivElement>(null);
  const before = useRef(state);
  useEffect(() => {
    if (before.current !== state && before.current !== "loading") main.current?.focus();
    before.current = state;
  }, [state]);

  return (
    <div className="mx-auto max-w-5xl px-4 py-6 sm:px-8 sm:py-8">
      <Link
        href={`/projects/${id}`}
        className="inline-flex items-center gap-1 text-teal-strong hover:underline"
      >
        <ArrowLeft className="size-4 shrink-0" aria-hidden="true" />
        {project?.name ?? t.projects.title}
      </Link>
      <h1 className="mt-4 font-display text-3xl font-semibold tracking-tight">{t.quick.title}</h1>
      <p className="mt-1 text-muted">{t.quick.subtitle}</p>
      <div ref={main} tabIndex={-1} className="mt-6 outline-none">
        {state === "loading" && <Skeleton className="h-40" />}
        {project && !project.has_rules ? (
          <p>
            {t.quick.noRules}{" "}
            <Link href={`/projects/${id}`} className="text-teal-strong underline">
              {t.quick.toRules}
            </Link>
          </p>
        ) : (
          state === "before" && (
            <Before id={id} last={project?.last_tool ?? null} onStarted={setNow} />
          )
        )}
        {shown?.state === "asking" && <Asking id={id} now={shown} onStopping={setNow} />}
        {shown && shown.state !== "asking" && (
          <After id={id} now={shown} again={() => setLeft(shown.started_at)} />
        )}
      </div>
      {state !== "asking" && <Earlier id={id} ended={now?.ended_at ?? null} />}
    </div>
  );
}

function Before({
  id,
  last,
  onStarted,
}: {
  id: number;
  /** The AI of the project's latest session. */
  last: ToolId | null;
  onStarted: (now: QuickNow) => void;
}) {
  const { readers } = useReaders();
  const ais = readers.filter((one) => one.on && one.found && ASKED.includes(one.tool));
  const [ai, setAi] = useState<ToolId | null>(null);
  const [newChat, setNewChat] = useState(false);
  // For a copy, Grace picks the AI of the latest chat herself.
  const usual = ais.find((one) => one.tool === last)?.tool ?? ais[0]?.tool ?? "claude_code";
  const wanted: QuickWanted = {
    ...(ai || newChat ? { ai: ai ?? usual } : {}),
    ...(newChat ? { new_chat: true } : {}),
  };
  const plan = useQuery({
    queryKey: ["quick-plan", id, wanted],
    queryFn: () => api.quickPlan(id, wanted),
    gcTime: 0,
    staleTime: 0,
    retry: false,
  });
  const ask = useMutation({
    mutationFn: (token: string) => api.quickAsk(id, wanted, token),
    onSuccess: onStarted,
    onError: (error) => {
      if (error instanceof ApiError && error.status === 409) void plan.refetch();
    },
  });
  const changed = ask.error instanceof ApiError && ask.error.status === 409;
  const choose = (change: () => void) => {
    ask.reset();
    change();
  };
  const ready = plan.data && !plan.isError ? plan.data : null;
  const asked = wanted.ai ?? ready?.ai ?? usual;

  return (
    <div className="space-y-5">
      <NotInAntigravity about="quick" />
      <Choices legend={t.quick.where}>
        <Choice
          name="where"
          checked={!newChat}
          onChoose={() => choose(() => setNewChat(false))}
          label={t.quick.copyOf(ready?.session?.title ?? null)}
          help={t.quick.copyMeans}
        />
        <Choice
          name="where"
          checked={newChat}
          onChoose={() => choose(() => setNewChat(true))}
          label={t.quick.newChat}
          help={t.quick.newMeans}
        />
      </Choices>
      {ais.length > 1 && (
        <Choices legend={t.quick.which}>
          {ais.map((one) => (
            <Choice
              key={one.tool}
              name="ai"
              checked={asked === one.tool}
              onChoose={() => choose(() => setAi(one.tool))}
              label={one.name}
            />
          ))}
        </Choices>
      )}
      {plan.isPending && <Skeleton className="h-20" />}
      {plan.isError && (
        // What's in the way, before anything can be pressed: often a command
        // that isn't on this computer.
        <p role="alert" className="break-words">
          {errorMessage(plan.error, t.quick.planError)}
        </p>
      )}
      {ready && (
        <div>
          <h2 className="font-medium">{t.quick.cost}</h2>
          {changed && <p role="alert">{t.quick.changed}</p>}
          <p className="break-words">
            {ready.cost.sentence} {t.token}
          </p>
          <details className="mt-2">
            <summary className="cursor-pointer text-teal-strong">{t.quick.prompt}</summary>
            <pre className="mt-2 rounded-control border border-line bg-surface p-3 font-mono text-xs break-words whitespace-pre-wrap">
              {ready.prompt}
            </pre>
          </details>
        </div>
      )}
      <div className="flex flex-wrap items-center gap-3">
        {ready && (
          <BusyButton
            size="lg"
            busy={ask.isPending || plan.isFetching}
            onClick={() => {
              if (!ask.isPending && !plan.isFetching) ask.mutate(ready.token);
            }}
          >
            {t.quick.ask}
          </BusyButton>
        )}
        {plan.isError && (
          <BusyButton
            size="lg"
            icon={RefreshCw}
            busy={plan.isFetching}
            onClick={() => void plan.refetch()}
          >
            {t.start.retry}
          </BusyButton>
        )}
        <Button asChild variant="ghost" size="lg">
          <Link href={`/projects/${id}`}>{t.quick.notNow}</Link>
        </Button>
      </div>
      {ask.isError && !changed && (
        <p role="alert" className="text-coral">
          {errorMessage(ask.error, t.quick.askError)}
        </p>
      )}
    </div>
  );
}

function Choices({ legend, children }: { legend: string; children: ReactNode }) {
  return (
    <fieldset>
      <legend className="font-medium">{legend}</legend>
      <div className="mt-2 space-y-2">{children}</div>
    </fieldset>
  );
}

function Choice({
  name,
  checked,
  onChoose,
  label,
  help,
}: {
  name: string;
  checked: boolean;
  onChoose: () => void;
  label: string;
  help?: string;
}) {
  return (
    <label className="flex cursor-pointer items-start gap-3">
      <input
        type="radio"
        name={name}
        checked={checked}
        onChange={onChoose}
        className="mt-1 size-4 shrink-0 accent-teal-strong"
      />
      <span className="min-w-0 break-words">
        {label}
        {help && <span className="block text-sm text-muted">{help}</span>}
      </span>
    </label>
  );
}

function Asking({
  id,
  now,
  onStopping,
}: {
  id: number;
  now: Extract<QuickNow, { state: "asking" }>;
  onStopping: (now: QuickNow) => void;
}) {
  const stop = useMutation({
    mutationFn: () => api.quickStop(id),
    onSuccess: (next) => {
      if (next) onStopping(next);
    },
  });
  const stopping = stop.isPending || now.stopping;
  return (
    <Card className="flex flex-wrap items-center gap-x-6 gap-y-4 px-5 py-4">
      <GraceMascot state="thinking" size="card" />
      <div className="min-w-0 flex-1 basis-64">
        <p role="status" className="text-lg font-medium">
          {t.quick.asking(t.toolNames[now.ai])}
        </p>
        <p className="mt-1 text-muted">{t.quick.askingHelp}</p>
        <BusyButton
          variant="secondary"
          className="mt-3"
          icon={Square}
          busy={stopping}
          onClick={() => {
            if (!stopping) stop.mutate();
          }}
        >
          {stopping ? t.quick.stopping : t.quick.stop}
        </BusyButton>
        {stop.isError && (
          <p role="alert" className="mt-2 text-coral">
            {errorMessage(stop.error, t.quick.stopError)}
          </p>
        )}
      </div>
    </Card>
  );
}

/** "R2" before "R10": the pinned rules are asked about first. */
const inOrder = (ids: string[]) =>
  [...ids].sort((a, b) => a.localeCompare(b, "en", { numeric: true }));

const MARKS: Record<QuickMark, { icon: LucideIcon; colour: string }> = {
  right: { icon: Check, colour: "text-teal-strong" },
  wrong: { icon: X, colour: "text-coral" },
  didnt_know: { icon: CircleHelp, colour: "text-amber-strong" },
  no_answer: { icon: Minus, colour: "text-muted" },
};

function After({
  id,
  now,
  again,
}: {
  id: number;
  now: Exclude<QuickNow, { state: "asking" }>;
  again: () => void;
}) {
  const askAgain = (main: boolean) => (
    <Button variant={main ? "primary" : "ghost"} size="lg" onClick={again}>
      <RefreshCw aria-hidden="true" />
      {t.quick.again}
    </Button>
  );
  if (now.state !== "done") {
    return (
      <div className="space-y-4">
        <p role="status" className="text-lg font-medium">
          {now.state === "stopped" ? t.quick.stopped : t.quick.failed}
        </p>
        <p>{t.quick.nothingElse}</p>
        {now.state === "failed" && (
          <details>
            <summary className="cursor-pointer text-teal-strong">{t.quick.details}</summary>
            <p className="mt-1 break-words text-muted">{now.why}</p>
          </details>
        )}
        {askAgain(true)}
      </div>
    );
  }

  const { ai, answers, right, counts, tokens } = now.result;
  const missed = inOrder(now.result.missed);
  const tool = t.toolNames[ai];
  const when = relativeTime(now.ended_at);
  const rules = missed.length > 0 && counts;
  return (
    <div className="space-y-5">
      <div>
        <p role="status" className="text-lg font-medium break-words">
          {!counts
            ? t.quick.lookedUp(tool)
            : missed.length === 0
              ? t.quick.knewAll(tool, answers.length)
              : t.quick.knew(tool, right, answers.length, missed)}
        </p>
        <p className="mt-1 break-words text-muted">
          {now.session ? t.quick.inCopy(now.session.title, when) : t.quick.inNew(when)}
          {tokens !== null && ` ${t.quick.took(tokens)} ${t.token}`}
        </p>
      </div>
      {rules && now.session && <Remind id={id} missed={missed} askAgain={askAgain(false)} />}
      {rules && !now.session && (
        <div>
          <p>{t.quick.arrivedHelp}</p>
          <div className="mt-3 flex flex-wrap items-center gap-3">
            <Button asChild size="lg">
              <Link href={`/projects/${id}`}>{t.quick.arrived}</Link>
            </Button>
            {askAgain(false)}
          </div>
        </div>
      )}
      <section aria-label={t.quick.answers}>
        <h2 className="font-display text-lg font-semibold">{t.quick.answers}</h2>
        <ul className="mt-2 space-y-2">
          {answers.map(({ question, mark, said }) => {
            const { icon: Icon, colour } = MARKS[mark];
            return (
              <li key={`${question.rule_id} ${question.text}`}>
                <Card className="flex flex-wrap items-start gap-x-4 gap-y-1 px-4 py-3">
                  <span className="flex w-32 shrink-0 items-center gap-2 font-medium">
                    <Icon className={`size-4 shrink-0 ${colour}`} aria-hidden="true" />
                    {t.quick.mark[mark]}
                  </span>
                  <div className="min-w-0 flex-1 basis-56">
                    <p className="break-words">
                      <span className="mr-2 font-mono text-xs text-muted">{question.rule_id}</span>
                      {question.text.replaceAll("`", "")}
                    </p>
                    {said && (
                      <p className="mt-1 break-words text-muted">
                        <span className="mr-2 rounded-full border border-line px-2 text-sm">
                          {t.quick.opinion}
                        </span>
                        {t.home.quote(said)}
                      </p>
                    )}
                  </div>
                </Card>
              </li>
            );
          })}
        </ul>
      </section>
      {!rules && askAgain(!counts)}
    </div>
  );
}

/** The missed rules, to paste into the chat that lost them. */
function Remind({ id, missed, askAgain }: { id: number; missed: string[]; askAgain: ReactNode }) {
  const rules = useQuery({
    queryKey: ["project", id, "rules"],
    queryFn: () => api.projectRules(id),
  });
  const [copied, setCopied] = useState<boolean | null>(null);
  const lost = (rules.data?.rules ?? []).filter((rule) => missed.includes(rule.id));
  const text = t.quick.reminder(lost);
  return (
    <div>
      <p>{t.quick.pasteHelp}</p>
      <div className="mt-3 flex flex-wrap items-center gap-3">
        <Button
          size="lg"
          disabled={lost.length === 0}
          onClick={async () => setCopied(await copyText(text))}
        >
          <Copy aria-hidden="true" />
          {t.quick.copyMissed(missed.length)}
        </Button>
        {askAgain}
      </div>
      <p aria-live="polite" className="mt-2">
        {copied === true && t.quick.copied(pasteKeys())}
        {copied === false && t.quick.copyFailed}
      </p>
      {copied === false && (
        <pre className="mt-2 rounded-control border border-line bg-surface p-3 font-mono text-xs break-words whitespace-pre-wrap">
          {text}
        </pre>
      )}
    </div>
  );
}

function Earlier({ id, ended }: { id: number; ended: string | null }) {
  const earlier = useQuery({
    queryKey: ["project", id, "quick-earlier", ended],
    queryFn: () => api.quickEarlier(id),
  });
  if (!earlier.data?.length) return null;
  return (
    <section aria-label={t.quick.earlier} className="mt-8">
      <h2 className="font-display text-lg font-semibold">{t.quick.earlier}</h2>
      <ul className="mt-2 space-y-1">
        {earlier.data.map((one) => (
          <li key={one.id} className="break-words">
            <span className="mr-2 text-muted">{relativeTime(one.asked_at)}</span>
            {one.counts
              ? t.quick.earlierKnew(t.toolNames[one.ai], one.knew, one.asked, inOrder(one.missed))
              : t.quick.earlierDoesntCount(t.toolNames[one.ai])}
          </li>
        ))}
      </ul>
    </section>
  );
}
