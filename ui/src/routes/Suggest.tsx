import { useMutation } from "@tanstack/react-query";
import { ExternalLink, Sparkles } from "lucide-react";
import { type FormEvent, type ReactNode, useId, useState } from "react";
import { Link } from "wouter";
import { Address } from "../components/AiForm";
import { BusyButton } from "../components/ui/busy-button";
import { Card } from "../components/ui/card";
import { Switch } from "../components/ui/switch";
import { api, errorMessage, type Suggestion, type Suggestions } from "../lib/api";
import { scoreboardHref } from "../lib/scoreboard";
import { usePageTitle } from "../lib/usePageTitle";
import { t } from "../strings/en";

/** Which AI suits a job (DESIGN §3): the facts, and how it did for you. */
export function Suggest() {
  usePageTitle(t.suggest.title);
  const jobId = useId();
  const [job, setJob] = useState("");
  const [free, setFree] = useState(false);
  const [local, setLocal] = useState(false);
  const suggest = useMutation({ mutationFn: api.suggest });
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (job.trim() && !suggest.isPending) suggest.mutate({ job, free, local });
  };
  // A switch changes what's on screen at once.
  const again = (next: { free: boolean; local: boolean }) => {
    setFree(next.free);
    setLocal(next.local);
    if ((suggest.data || suggest.isPending) && job.trim()) suggest.mutate({ job, ...next });
  };
  return (
    <div className="mx-auto max-w-5xl px-4 py-6 sm:px-8 sm:py-8">
      <h1 className="font-display text-3xl font-semibold tracking-tight">{t.suggest.title}</h1>
      <p className="mt-1 max-w-2xl text-muted">{t.suggest.subtitle}</p>
      <p className="mt-2">
        <ScoreboardLink>{t.scoreboard.fromSuggest}</ScoreboardLink>
      </p>
      <form onSubmit={submit} className="mt-6 max-w-2xl">
        <label htmlFor={jobId} className="font-medium">
          {t.suggest.job}
        </label>
        <div className="mt-1 flex flex-wrap gap-2">
          <input
            id={jobId}
            className="min-w-60 flex-1 rounded-control border border-muted bg-surface px-3 py-2 text-ink"
            value={job}
            maxLength={500}
            placeholder={t.suggest.placeholder}
            onChange={(event) => setJob(event.target.value)}
          />
          <BusyButton type="submit" icon={Sparkles} busy={suggest.isPending} disabled={!job.trim()}>
            {t.suggest.go}
          </BusyButton>
        </div>
      </form>
      <div className="mt-4 flex flex-wrap gap-x-6 gap-y-3">
        <Toggle label={t.suggest.free} on={free} onChange={(on) => again({ free: on, local })} />
        <Toggle label={t.suggest.local} on={local} onChange={(on) => again({ free, local: on })} />
      </div>
      {suggest.isError && (
        <p role="alert" className="mt-6 text-coral">
          {errorMessage(suggest.error, t.suggest.error)}
        </p>
      )}
      <p role="status" className="sr-only">
        {suggest.data && t.suggest.count(suggest.data.picks.length)}
      </p>
      {suggest.data && <Picks found={suggest.data} switches={free || local} local={local} />}
    </div>
  );
}

function ScoreboardLink({ children }: { children: ReactNode }) {
  return (
    <Link href={scoreboardHref()} className="text-teal-strong underline-offset-4 hover:underline">
      {children}
    </Link>
  );
}

function Toggle({
  label,
  on,
  onChange,
}: {
  label: string;
  on: boolean;
  onChange: (on: boolean) => void;
}) {
  return (
    // biome-ignore lint/a11y/noLabelWithoutControl: the switch is a button inside it.
    <label className="flex items-center gap-2">
      <Switch checked={on} onCheckedChange={onChange} aria-label={label} />
      {label}
    </label>
  );
}

function Picks({
  found,
  switches,
  local,
}: {
  found: Suggestions;
  /** Whether any is on. */
  switches: boolean;
  local: boolean;
}) {
  return (
    <section className="mt-8" aria-label={t.suggest.results}>
      {found.job.private && !local && <p className="mb-2">{t.suggest.private}</p>}
      {found.picks.length === 0 ? (
        <p>
          {t.suggest.none} {switches && t.suggest.turnOff}
        </p>
      ) : (
        <p className="text-muted">
          {t.suggest.order} {t.token}
        </p>
      )}
      <ol className="mt-3 space-y-4">
        {found.picks.map((pick, at) => (
          <li key={pick.facts.id}>
            <Pick pick={pick} number={at + 1} />
          </li>
        ))}
      </ol>
      {found.too_big > 0 && (
        <p className="mt-4 text-muted">
          {t.suggest.tooBig(found.too_big, found.computer.memory_gb)}
        </p>
      )}
    </section>
  );
}

function Fact({ name, children }: { name: string; children: ReactNode }) {
  return (
    <div className="flex flex-wrap gap-x-2">
      <dt className="text-muted">{name}</dt>
      <dd className="min-w-0 break-words">{children}</dd>
    </div>
  );
}

/** One AI, in two parts that stay apart. */
function Pick({ pick, number }: { pick: Suggestion; number: number }) {
  const { facts } = pick;
  const goodAt = [
    ...pick.matches.map((one) => t.suggest.goodAt[one]),
    ...(pick.reads_long_text ? [t.suggest.longText] : []),
  ];
  return (
    <Card className="px-5 py-4">
      <h2 className="font-display text-lg font-semibold">
        {number}. {facts.name}
      </h2>
      <p className="text-muted">
        {facts.provider}
        {facts.ollama && ` · ${t.suggest.here}`}
      </p>
      <div className="mt-4 grid gap-6 md:grid-cols-2">
        <section>
          <h3 className="font-medium">{t.suggest.why}</h3>
          <p className="mt-1">{facts.why}</p>
          <dl className="mt-3 space-y-1 text-sm">
            {goodAt.length > 0 && <Fact name={t.suggest.suits}>{goodAt.join(", ")}</Fact>}
            {facts.free && <Fact name={t.suggest.freeUse}>{facts.free}</Fact>}
            {facts.input !== null && facts.output !== null && (
              <Fact name={t.suggest.price}>{t.suggest.dollars(facts.input, facts.output)}</Fact>
            )}
            <Fact name={t.suggest.reads}>{t.suggest.tokens(facts.context)}</Fact>
            {pick.needs_gb !== null && (
              <Fact name={t.suggest.needs}>{t.suggest.memory(pick.needs_gb, pick.estimated)}</Fact>
            )}
            {facts.download_gb !== null && (
              <Fact name={t.suggest.download}>{t.suggest.gb(facts.download_gb)}</Fact>
            )}
          </dl>
        </section>
        <section>
          <h3 className="font-medium">{t.suggest.yours}</h3>
          <Yours pick={pick} />
        </section>
      </div>
      <div className="mt-4 border-t border-line pt-3 text-sm text-muted">
        <p className={pick.old ? "text-amber-strong" : undefined}>
          {t.suggest.checked(facts.last_verified)}
          {pick.old && ` ${t.suggest.old}`}
        </p>
        <p className="mt-1 flex items-center gap-2">
          <ExternalLink className="size-4 shrink-0" aria-hidden="true" />
          <Address url={facts.source} />
        </p>
      </div>
    </Card>
  );
}

function Yours({ pick }: { pick: Suggestion }) {
  const { yours } = pick;
  if (!yours?.enough) return <p className="mt-1 text-muted">{t.suggest.notEnough}</p>;
  return (
    <>
      <p className="mt-1 text-muted">{t.suggest.period(yours.name)}</p>
      <dl className="mt-3 space-y-1 text-sm">
        <Fact name={t.suggest.arrived}>
          {yours.arrived.total ? t.suggest.of(yours.arrived) : t.suggest.noneChecked}
        </Fact>
        <Fact name={t.suggest.broke}>{t.suggest.of(yours.broke)}</Fact>
        <Fact name={t.suggest.lost}>
          {yours.lost.total ? t.suggest.of(yours.lost) : t.suggest.noHandoffs}
        </Fact>
      </dl>
      <p className="mt-3 text-sm">
        <ScoreboardLink>{t.scoreboard.fromYours}</ScoreboardLink>
      </p>
    </>
  );
}
