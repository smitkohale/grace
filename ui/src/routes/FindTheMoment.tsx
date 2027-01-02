import { keepPreviousData, useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { ArrowLeft, ArrowRight, Send, Square, TriangleAlert } from "lucide-react";
import { type ReactNode, type RefObject, useEffect, useId, useRef, useState } from "react";
import { Link } from "wouter";
import { canLook } from "../components/MomentOffer";
import { BusyButton } from "../components/ui/busy-button";
import { Button } from "../components/ui/button";
import { Card } from "../components/ui/card";
import { Skeleton } from "../components/ui/skeleton";
import { ApiError, api, errorMessage, type Incident } from "../lib/api";
import {
  amount,
  dollars,
  type Moment,
  type MomentNow,
  type MomentPlan,
  momentApi,
  momentQuery,
  type Outcome,
  type Step,
  setMoment,
  size,
  type Wanted,
} from "../lib/moment";
import { usePageTitle } from "../lib/usePageTitle";
import { GraceMascot } from "../mascot/GraceMascot";
import { t } from "../strings/en";

const FOLD = "cursor-pointer text-teal-strong underline-offset-4 hover:underline";

/**
 * From where in the chat an AI was going to break a rule (spec §8.9): first
 * what it takes, sent only after a yes, then how far it is, then the answer.
 */
export function FindTheMoment({ id }: { id: number }) {
  const incident = useQuery({ queryKey: ["incident", id], queryFn: () => api.incident(id) });
  const now = useQuery(momentQuery(id));
  const rule = incident.data?.row.rule_id;
  usePageTitle(rule ? t.moment.pageTitle(rule) : t.moment.title);
  const notFound = incident.error instanceof ApiError && incident.error.status === 404;
  const failed = incident.isError || now.isError;

  return (
    <div className="mx-auto max-w-5xl px-4 py-6 sm:px-8 sm:py-8">
      <Link
        href={`/problems/${id}`}
        className="inline-flex items-center gap-1 text-teal-strong hover:underline"
      >
        <ArrowLeft className="size-4 shrink-0" aria-hidden="true" />
        {t.moment.back}
      </Link>
      <h1 className="mt-4 font-display text-3xl font-semibold tracking-tight">
        {rule ? t.moment.pageTitle(rule) : t.moment.title}
      </h1>
      {incident.data && (
        <p className="mt-1 break-words text-muted">
          {incident.data.row.project_name} · “{incident.data.row.rule_text}”
        </p>
      )}
      {failed && (
        <div role="alert" className="mt-6">
          <p className="text-coral">{notFound ? t.why.notFound : t.moment.lookError}</p>
          {!notFound && (
            <Button
              className="mt-3"
              onClick={() => {
                void incident.refetch();
                void now.refetch();
              }}
            >
              {t.moment.tryAgain}
            </Button>
          )}
        </div>
      )}
      {!failed && (incident.isPending || now.isPending) && <Skeleton className="mt-6 h-40" />}
      {!failed && incident.data && now.data && <Stages incident={incident.data} now={now.data} />}
    </div>
  );
}

function Stages({ incident, now }: { incident: Incident; now: MomentNow }) {
  const [again, setAgain] = useState(false);
  const heading = useRef<HTMLHeadingElement>(null);
  const { running, last, problem } = now;
  const stage = running ? "looking" : last && !problem && !again ? "found" : "plan";

  // What had the keyboard's focus goes away with its stage. Elsewhere on the
  // page, such as in Ask Grace, the focus stays.
  const shown = useRef(stage);
  useEffect(() => {
    if (shown.current === stage) return;
    shown.current = stage;
    const focused = document.activeElement;
    if (!focused || focused === document.body) heading.current?.focus();
  }, [stage]);

  return (
    <>
      {/* Stays on the page through every stage, so that screen readers notice
          what changes: the start, every fifth answer and the end. */}
      <p role="status" className="sr-only">
        {running
          ? `${t.moment.lookingHeading}. ${running.answers >= 5 ? t.moment.progressLabel : ""} ${
              running.answers >= 5 ? Math.floor(running.answers / 5) * 5 : ""
            }`
          : stage === "found" && last?.result.sentence}
      </p>
      {running && <Looking id={incident.row.id} running={running} heading={heading} />}
      {stage === "found" && last && (
        <Found
          incident={incident}
          moment={last.result}
          heading={heading}
          onAgain={() => setAgain(true)}
        />
      )}
      {stage === "plan" && (
        <Plan
          incident={incident}
          problem={problem}
          hasAnswers={last !== null}
          heading={heading}
          onStarted={() => setAgain(false)}
        />
      )}
    </>
  );
}

type Heading = RefObject<HTMLHeadingElement | null>;

function StageHeading({ heading, children }: { heading: Heading; children: ReactNode }) {
  return (
    <h2 ref={heading} tabIndex={-1} className="font-display text-lg font-semibold">
      {children}
    </h2>
  );
}

// ----- before: what it takes -----

function Plan({
  incident,
  problem,
  hasAnswers,
  heading,
  onStarted,
}: {
  incident: Incident;
  problem: string | null;
  hasAnswers: boolean;
  heading: Heading;
  onStarted: () => void;
}) {
  const id = incident.row.id;
  const client = useQueryClient();
  const whichId = useId();
  const [wanted, setWanted] = useState<Wanted>({});
  /** The limit as it's typed, or `null` while it's Grace's own. */
  const [typed, setTyped] = useState<string | null>(null);
  const cap = typed === null ? undefined : amount(typed);
  const plan = useQuery({
    queryKey: ["moment", id, "plan", wanted],
    queryFn: () => momentApi.plan(id, wanted),
    placeholderData: keepPreviousData,
    retry: false,
    // A yes is to what's on the screen, so an old plan is never shown again.
    staleTime: 0,
    gcTime: 0,
  });

  // A changed limit makes a new plan, once the typing stops.
  useEffect(() => {
    if (!cap || cap === wanted.cap) return;
    const timer = setTimeout(() => setWanted((before) => ({ ...before, cap })), 500);
    return () => clearTimeout(timer);
  }, [cap, wanted.cap]);

  const settled = !plan.isFetching && (typed === null || cap === wanted.cap);
  const start = useMutation({
    mutationFn: (token: string) => momentApi.start(id, wanted, token),
    onSuccess: (now) => {
      setMoment(client, id, now);
      onStarted();
    },
    // The plan is out of date, or a search runs already. Either way, look.
    onError: () => void client.invalidateQueries({ queryKey: ["moment", id] }),
  });
  const conflict = start.error instanceof ApiError && start.error.status === 409;
  const back = (
    <Button asChild variant="ghost" size="lg">
      <Link href={`/problems/${id}`}>{t.moment.notNow}</Link>
    </Button>
  );

  return (
    <section className="mt-6 space-y-4">
      {problem && (
        <p role="alert" className="break-words text-coral">
          {t.moment.failed(problem)}
        </p>
      )}
      <StageHeading heading={heading}>{t.moment.planHeading}</StageHeading>
      <p>{t.moment.intro}</p>
      {hasAnswers && <p>{t.moment.keptNote}</p>}
      {plan.isPending && (
        <div aria-busy="true">
          <p className="text-muted">{t.moment.reading}</p>
          <Skeleton className="mt-3 h-40" />
        </div>
      )}
      {plan.isError && (
        <Refused
          incident={incident}
          why={errorMessage(plan.error, t.moment.planError)}
          known={plan.error instanceof ApiError && plan.error.status === 400}
          onAgain={() => void plan.refetch()}
        />
      )}
      {incident.breaks.length > 1 && (plan.data || wanted.break_id !== undefined) && (
        <div>
          <label htmlFor={whichId} className="block font-medium">
            {t.moment.which}
          </label>
          <select
            id={whichId}
            value={wanted.break_id ?? plan.data?.break_id}
            onChange={(event) => {
              // Another break costs something else, so the limit is Grace's again.
              setWanted({ break_id: Number(event.target.value) });
              setTyped(null);
            }}
            className="mt-1 h-9 w-full max-w-md rounded-control border border-muted bg-surface px-2 text-ink"
          >
            {incident.breaks.map((one) => (
              <option key={one.id} value={one.id}>
                {t.moment.whichOne(one.line_no, one.turn, one.matched)}
              </option>
            ))}
          </select>
        </div>
      )}
      {plan.data && !plan.isError && (
        <>
          <Takes plan={plan.data} />
          <SeeRequests key={`${plan.data.break_id}`} id={id} plan={plan.data} wanted={wanted} />
          <Limit
            value={typed ?? dollars(plan.data.cap).slice(1)}
            bad={cap === null}
            onChange={setTyped}
          />
          <p role="status" className="text-sm text-muted">
            {!settled && cap !== null && t.moment.workingOut}
          </p>
          {plan.data.needs ? (
            <>
              <p className="break-words font-medium">{plan.data.needs}</p>
              <div className="flex flex-wrap items-center gap-3">
                <Button asChild size="lg">
                  <Link href="/connections">{t.moment.addKey}</Link>
                </Button>
                {back}
              </div>
            </>
          ) : (
            <>
              <Secrets count={plan.data.secrets} />
              {start.isError && (
                <p role="alert" className="break-words text-coral">
                  {conflict ? t.moment.changed : errorMessage(start.error, t.moment.startError)}
                </p>
              )}
              <div className="flex flex-wrap items-center gap-3">
                <BusyButton
                  size="lg"
                  icon={Send}
                  busy={start.isPending}
                  disabled={!settled}
                  onClick={() => {
                    const token = plan.data?.token;
                    if (token && !start.isPending) start.mutate(token);
                  }}
                >
                  {t.moment.send}
                </BusyButton>
                {back}
              </div>
            </>
          )}
        </>
      )}
    </section>
  );
}

/** Why there's nothing to send, and the one thing to do about it. */
function Refused({
  incident,
  why,
  known,
  onAgain,
}: {
  incident: Incident;
  why: string;
  /** Grace's own reason: trying again wouldn't change it. */
  known: boolean;
  onAgain: () => void;
}) {
  // The engine's words (`moment::prepare`), held by its tests.
  const noCheck = why.includes("has no check") && incident.project_id !== null;
  return (
    <div className="space-y-4">
      <p role="alert" className="break-words">
        {why}
      </p>
      {known ? (
        <Button asChild size="lg">
          {noCheck ? (
            <Link href={`/projects/${incident.project_id}`}>{t.moment.addCheck}</Link>
          ) : (
            <Link href={`/problems/${incident.row.id}`}>{t.moment.backToWhy}</Link>
          )}
        </Button>
      ) : (
        <Button size="lg" onClick={onAgain}>
          {t.moment.tryAgain}
        </Button>
      )}
    </div>
  );
}

function Takes({ plan }: { plan: MomentPlan }) {
  const { estimate, last } = plan;
  return (
    <Card className="space-y-2 px-4 py-3">
      <p className="font-medium break-words">
        {plan.to ? t.moment.going(plan.to.name) : t.moment.notGoing}
      </p>
      {plan.to && <p className="text-sm text-muted">{t.ais.cloudMeans}</p>}
      <ul className="list-disc space-y-1 pl-5 break-words">
        <li>{t.moment.asks(plan.models.join(", "))}</li>
        <li>{t.moment.upTo(last.turn, last.messages, size(last.bytes))}</li>
        <li>{t.moment.answers(estimate.runs, estimate.points, plan.points)}</li>
        {plan.missing > 0 && <li>{t.moment.missing(plan.missing)}</li>}
      </ul>
      <p className="font-medium">{t.moment.cost(dollars(estimate.likely))}</p>
      {plan.notes.map((note) => (
        <p key={note} className="text-sm break-words text-muted">
          {note}
        </p>
      ))}
    </Card>
  );
}

/** Always in view above Send: what looks like a secret goes out too. */
function Secrets({ count }: { count: number }) {
  return (
    <p className="flex gap-3 rounded-card border border-amber-strong px-4 py-3 font-medium">
      <TriangleAlert className="mt-0.5 size-5 shrink-0 text-amber-strong" aria-hidden="true" />
      <span>{t.moment.secrets(count)}</span>
    </p>
  );
}

function Limit({
  value,
  bad,
  onChange,
}: {
  value: string;
  bad: boolean;
  onChange: (typed: string) => void;
}) {
  const id = useId();
  return (
    <div>
      <label htmlFor={id} className="block font-medium">
        {t.moment.limit}
      </label>
      <input
        id={id}
        inputMode="decimal"
        autoComplete="off"
        value={value}
        aria-invalid={bad}
        aria-describedby={bad ? `${id}-bad` : undefined}
        onChange={(event) => onChange(event.target.value)}
        className="mt-1 h-9 w-32 rounded-control border border-muted bg-surface px-3 text-ink"
      />
      {bad && (
        <p id={`${id}-bad`} role="alert" className="mt-1 text-coral">
          {t.moment.badLimit}
        </p>
      )}
    </div>
  );
}

/** The requests in full, one at a time: each can be megabytes long. */
function SeeRequests({ id, plan, wanted }: { id: number; plan: MomentPlan; wanted: Wanted }) {
  const [open, setOpen] = useState(false);
  const [number, setNumber] = useState(plan.first.number);
  const shown = useQuery({
    queryKey: ["moment", id, "request", plan.token, number],
    queryFn: () => momentApi.request(id, number, wanted),
    enabled: open && plan.to !== null,
    retry: false,
    gcTime: 0,
    placeholderData: keepPreviousData,
  });
  // Without an AI to send it to, there's no request to show yet.
  if (plan.to === null) return null;
  const go = (step: number) => setNumber(Math.min(plan.points, Math.max(1, number + step)));
  const step: Step | undefined = shown.data?.step;
  return (
    <details onToggle={(event) => setOpen(event.currentTarget.open)}>
      <summary className={FOLD}>{t.moment.seeIt}</summary>
      <div className="mt-3 space-y-2">
        <div className="flex flex-wrap items-center gap-2">
          <Button
            variant="secondary"
            size="sm"
            aria-disabled={number === 1}
            aria-label={t.moment.previous}
            className="aria-disabled:opacity-50"
            onClick={() => go(-1)}
          >
            <ArrowLeft aria-hidden="true" />
          </Button>
          <p role="status">
            {t.moment.request(number, plan.points, step?.number === number ? step.turn : null)}
          </p>
          <Button
            variant="secondary"
            size="sm"
            aria-disabled={number === plan.points}
            aria-label={t.moment.next}
            className="aria-disabled:opacity-50"
            onClick={() => go(1)}
          >
            <ArrowRight aria-hidden="true" />
          </Button>
        </div>
        {shown.isPending && <Skeleton className="h-40" />}
        {shown.isError && (
          <p role="alert" className="break-words text-coral">
            {errorMessage(shown.error, t.moment.requestError)}
          </p>
        )}
        {shown.data && !shown.isError && (
          <div aria-busy={shown.isPlaceholderData} className="space-y-2">
            <p>{t.moment.hiddenHere(shown.data.hidden)}</p>
            <p className="text-sm break-all text-muted">{t.moment.exactly(shown.data.to)}</p>
            {shown.data.betas && (
              <p className="font-mono text-xs break-all text-muted">
                anthropic-beta: {shown.data.betas}
              </p>
            )}
            {/* A text field, so the keyboard can reach it, scroll it and copy from it. */}
            <textarea
              readOnly
              rows={14}
              aria-label={t.moment.request(number, plan.points, shown.data.step.turn)}
              className="w-full resize-y rounded-control border border-muted bg-paper p-2 font-mono text-xs"
              value={shown.data.body}
            />
          </div>
        )}
      </div>
    </details>
  );
}

// ----- meanwhile -----

function Looking({
  id,
  running,
  heading,
}: {
  id: number;
  running: NonNullable<MomentNow["running"]>;
  heading: Heading;
}) {
  const client = useQueryClient();
  const stop = useMutation({
    mutationFn: () => momentApi.stop(id),
    onSuccess: (now) => setMoment(client, id, now),
  });
  const stopping = running.stopping || stop.isPending;
  return (
    <section className="mt-6 flex flex-wrap items-start gap-6">
      <div className="min-w-0 flex-1 basis-72 space-y-3">
        <StageHeading heading={heading}>{t.moment.lookingHeading}</StageHeading>
        <p>
          {t.moment.progress(
            running.answers,
            running.most_answers,
            dollars(running.spent),
            dollars(running.cap),
          )}
        </p>
        <progress
          aria-label={t.moment.progressLabel}
          value={running.answers}
          max={running.most_answers}
          className="block h-2.5 w-full max-w-md appearance-none overflow-hidden rounded-full border border-muted bg-surface [&::-moz-progress-bar]:bg-teal-strong [&::-webkit-progress-bar]:bg-transparent [&::-webkit-progress-value]:bg-teal-strong"
        />
        <p className="text-muted">{t.moment.leave}</p>
        <BusyButton
          variant="secondary"
          size="lg"
          icon={Square}
          busy={stopping}
          onClick={() => !stopping && stop.mutate()}
        >
          {stopping ? t.moment.stopping : t.moment.stop}
        </BusyButton>
        {stop.isError && (
          <p role="alert" className="text-coral">
            {t.moment.stopError}
          </p>
        )}
      </div>
      <GraceMascot state="thinking" size="card" />
    </section>
  );
}

// ----- after: what it found -----

/** What a search that ended early knows so far. */
function knownSoFar(outcome: Extract<Outcome, { type: "stopped" }>): string {
  const after = outcome.clean?.point.turn ?? null;
  const until = outcome.broken?.point.turn ?? null;
  return after !== null && after === until
    ? t.moment.knownTurn(after)
    : t.moment.known(after, until);
}

function Found({
  incident,
  moment,
  heading,
  onAgain,
}: {
  incident: Incident;
  moment: Moment;
  heading: Heading;
  onAgain: () => void;
}) {
  const { outcome } = moment;
  const stopped = outcome.type === "stopped" ? outcome : null;
  const tried = [...moment.tried].sort((a, b) => a.point.line_no - b.point.line_no);
  const back = (main: boolean) => (
    <Button asChild size="lg" variant={main ? "primary" : "ghost"}>
      <Link href={`/problems/${incident.row.id}`}>{t.moment.backToWhy}</Link>
    </Button>
  );
  return (
    <section className="mt-6 space-y-5">
      <StageHeading heading={heading}>{t.moment.foundHeading}</StageHeading>
      <div className="space-y-2">
        <p className="text-lg font-medium break-words">{moment.sentence}</p>
        {stopped?.why.type === "model_failed" && (
          <p className="break-words">{t.moment.providerSaid(stopped.why.error)}</p>
        )}
        {stopped ? (
          <p>
            {knownSoFar(stopped)} {moment.runs > 0 && t.moment.keptNote}
          </p>
        ) : (
          <p className="text-muted">{t.moment.opinion}</p>
        )}
      </div>
      {moment.changed.length > 0 && (
        <div>
          <h3 className="font-medium">{t.moment.before}</h3>
          <Card className="mt-2">
            <ul className="divide-y divide-line">
              {moment.changed.map((one) => (
                <li
                  key={`${one.line}:${one.what}`}
                  className="flex flex-wrap items-baseline gap-x-3 px-4 py-2.5"
                >
                  <span className="break-words">{one.what}</span>
                  <span className="font-mono text-xs text-muted">
                    {t.moment.line(one.line, one.turn)}
                  </span>
                  {canLook(incident) && (
                    <Link
                      href={`/sessions/${incident.session_ref}/line/${one.line}`}
                      aria-label={t.moment.showLine(one.what, one.line)}
                      className="ml-auto text-teal-strong underline"
                    >
                      {t.moment.show}
                    </Link>
                  )}
                </li>
              ))}
            </ul>
          </Card>
        </div>
      )}
      {!stopped && (
        <div>
          <p className="font-medium">{t.why.confidence[moment.confidence]}</p>
          {moment.confidence_reasons.map((reason) => (
            <p key={reason} className="text-sm break-words text-muted">
              {reason}
            </p>
          ))}
        </div>
      )}
      {moment.tried.length > 0 && (
        <details>
          <summary className={FOLD}>{t.moment.tried}</summary>
          <ul className="mt-2 space-y-1">
            {tried.map((one) => (
              <li key={one.point.line_no} className="flex flex-wrap gap-x-3">
                <span className="font-mono text-xs leading-6 text-muted">
                  {t.moment.line(one.point.line_no, one.point.turn)}
                </span>
                {t.moment.triedOne(one.broke, one.runs)}
              </li>
            ))}
          </ul>
        </details>
      )}
      <p className="text-sm text-muted">
        {t.moment.took(moment.runs, dollars(moment.spent))}{" "}
        {stopped?.why.type === "stopped_by_you" && t.moment.stopCosts}
      </p>
      <div className="flex flex-wrap items-center gap-3">
        {!stopped && back(true)}
        <Button size="lg" variant={stopped ? "primary" : "ghost"} onClick={onAgain}>
          {stopped?.why.type === "cap_reached" ? t.moment.higher : t.moment.again}
        </Button>
        {stopped && back(false)}
      </div>
    </section>
  );
}
