import { useQuery } from "@tanstack/react-query";
import { type ReactNode, useEffect, useId, useRef, useState } from "react";
import { Link, useLocation } from "wouter";
import { ScanProblem } from "../components/ScanProblem";
import { Button } from "../components/ui/button";
import { Card } from "../components/ui/card";
import { Skeleton } from "../components/ui/skeleton";
import { ApiError, api } from "../lib/api";
import { lineHref } from "../lib/links";
import {
  type Ai,
  type Comparison,
  type Measure,
  type MeasureName,
  type ScoreboardData,
  type ScoreRow,
  type ScoreSource,
  type Spot,
  scoreboardHref,
} from "../lib/scoreboard";
import { usePageTitle } from "../lib/usePageTitle";
import { useScan } from "../lib/useScan";
import { GraceMascot } from "../mascot/GraceMascot";
import { t } from "../strings/en";

const PERIODS = [30, 90, 365];
const USUAL = 90;
const MEASURES: MeasureName[] = ["arrived", "broke", "lost"];
/** How many sessions or pairs to show at a time: there can be thousands. */
const AT_ONCE = 20;
const FIELD = "max-w-full min-w-0 rounded-control border border-muted bg-surface px-2 py-1.5";

/** How the person's AIs kept their rules (DESIGN §3), in counts and never ranked. */
export function Scoreboard({ days: asked, project: of }: { days?: string; project?: string }) {
  usePageTitle(t.scoreboard.title);
  const [, go] = useLocation();
  const scan = useScan();
  const days = PERIODS.includes(Number(asked)) ? Number(asked) : USUAL;
  const project = of && /^\d+$/.test(of) ? Number(of) : null;
  // A scan refreshes everything about sessions, and this is.
  const board = useQuery({
    queryKey: ["sessions", "scoreboard", days, project],
    queryFn: () => api.scoreboard(days, project),
  });
  const projects = useQuery({ queryKey: ["projects"], queryFn: api.projects });
  const gone = board.error instanceof ApiError && board.error.status === 404;
  const shown = projects.data?.find((one) => one.id === project);
  const look = (nextDays: number, nextProject: number | null) =>
    go(scoreboardHref(nextDays, nextProject), { replace: true });

  return (
    <div className="mx-auto max-w-5xl px-4 py-6 sm:px-8 sm:py-8">
      <h1 className="font-display text-3xl font-semibold tracking-tight">{t.scoreboard.title}</h1>
      <p className="mt-1 max-w-2xl text-muted">{t.scoreboard.subtitle}</p>
      <div className="mt-6 flex flex-wrap gap-x-6 gap-y-3">
        <label className="min-w-0">
          <span className="block font-medium">{t.scoreboard.period}</span>
          <select
            className={`${FIELD} mt-1`}
            value={days}
            onChange={(event) => look(Number(event.target.value), project)}
          >
            {PERIODS.map((one) => (
              <option key={one} value={one}>
                {t.scoreboard.lastDays(one)}
              </option>
            ))}
          </select>
        </label>
        <label className="min-w-0">
          <span className="block font-medium">{t.scoreboard.project}</span>
          <select
            className={`${FIELD} mt-1`}
            value={project ?? ""}
            onChange={(event) => look(days, event.target.value ? Number(event.target.value) : null)}
          >
            <option value="">{t.scoreboard.everyProject}</option>
            {project !== null && !shown && <option value={project}>{t.scoreboard.thisOne}</option>}
            {projects.data?.map((one) => (
              <option key={one.id} value={one.id}>
                {one.name}
              </option>
            ))}
          </select>
        </label>
      </div>
      <ScanProblem scan={scan} />
      <p role="status" className="mt-6 text-muted">
        {board.data && board.data.tools.length > 0
          ? t.scoreboard.order(board.data.tools.length)
          : ""}
      </p>
      {board.isPending && <Skeleton className="h-64" />}
      {board.isError && (
        <p role="alert" className="text-coral">
          {gone ? t.scoreboard.gone : t.scoreboard.loadError}
        </p>
      )}
      {/* After a failed check, nothing here doesn't mean there's nothing. */}
      {board.data?.tools.length === 0 && !(scan.failed && !scan.scanning) && (
        <Nothing days={days} reading={scan.scanning} inProject={project !== null} />
      )}
      {board.data && board.data.tools.length > 0 && (
        // Another period or project starts with everything folded.
        <div key={`${days}-${project}`}>
          <Hint
            board={board.data}
            rules={projects.data?.some(
              (one) => one.has_rules && (project === null || one.id === project),
            )}
            project={project}
          />
          <ul className="mt-3 space-y-4">
            {board.data.tools.map((tool) => (
              <li key={tool.tool}>
                <Tool row={tool} board={board.data} />
              </li>
            ))}
          </ul>
          <SideBySide board={board.data} />
          <Method least={board.data.least} />
        </div>
      )}
    </div>
  );
}

function Nothing({
  days,
  reading,
  inProject,
}: {
  days: number;
  reading: boolean;
  inProject: boolean;
}) {
  return (
    <Card className="flex flex-col items-center gap-4 px-6 py-12 text-center">
      <GraceMascot state={reading ? "thinking" : "sleeping"} size="card" />
      <p role="status" className="max-w-md text-base">
        {reading ? t.sessions.reading : t.scoreboard.empty(days, inProject)}
      </p>
    </Card>
  );
}

/** What's missing before there can be more to count: one thing at a time. */
function Hint({
  board,
  rules,
  project,
}: {
  board: ScoreboardData;
  /** Whether any project has rules. Not known yet at first. */
  rules: boolean | undefined;
  project: number | null;
}) {
  const watched = board.tools.some((tool) => tool.broke.fair.total > 0);
  if (rules === undefined || (rules && watched)) return null;
  const say = rules ? t.scoreboard.noChecks : t.scoreboard.noRules;
  return (
    <Card className="mt-3 px-5 py-4">
      <p>{say.text}</p>
      <Link
        href={project === null ? "/projects" : `/projects/${project}`}
        className="mt-2 inline-block text-teal-strong underline-offset-4 hover:underline"
      >
        {project === null ? t.scoreboard.pickProject : t.scoreboard.openRules}
      </Link>
    </Card>
  );
}

/** A fold that makes what's inside only once it's opened. */
function Fold({
  label,
  about,
  children,
}: {
  label: string;
  /** For screen readers, when the label alone could be any of several. */
  about?: string;
  children: () => ReactNode;
}) {
  const [open, setOpen] = useState(false);
  return (
    <details onToggle={(event) => setOpen(event.currentTarget.open)}>
      <summary className="w-fit max-w-full cursor-pointer py-1 break-words text-teal-strong">
        {label}
        {about && <span className="sr-only">: {about}</span>}
      </summary>
      {open && children()}
    </details>
  );
}

/** "Claude Code", "claude-opus-5-5" or "Version 2.1.330", as a heading has it. */
function partName(ai: Ai): string {
  if (ai.version !== null) return t.scoreboard.version(ai.version);
  return ai.model === null ? ai.name : t.scoreboard.model(ai.model);
}

/** All of it, for where the headings above aren't at hand. */
function fullName(ai: Ai): string {
  const model = ai.model === null ? [] : [t.scoreboard.model(ai.model)];
  const version = ai.version === null ? [] : [t.scoreboard.version(ai.version)];
  return [ai.name, ...model, ...version].join(", ");
}

function Tool({ row, board }: { row: ScoreRow; board: ScoreboardData }) {
  return (
    <Card className="px-5 py-4">
      <h2 className="font-display text-lg font-semibold">{row.name}</h2>
      <p className="text-muted">{t.scoreboard.sessions(row.sessions)}</p>
      <Measures row={row} board={board} />
      <div className="mt-4 border-t border-line pt-3">
        <Fold label={t.scoreboard.models(row.parts.length)} about={row.name}>
          {() => (
            <ul className="mt-2 space-y-5 border-l border-line pl-4">
              {row.parts.map((model) => (
                <li key={model.model}>
                  <Model row={model} board={board} />
                </li>
              ))}
            </ul>
          )}
        </Fold>
      </div>
    </Card>
  );
}

function Model({ row, board }: { row: ScoreRow; board: ScoreboardData }) {
  const [only, ...more] = row.parts;
  return (
    <>
      <h3 className="font-medium break-words">{partName(row)}</h3>
      <p className="text-muted">
        {t.scoreboard.sessions(row.sessions)}
        {/* With one version, its numbers are the model's. */}
        {only && more.length === 0 && ` · ${partName(only)}`}
      </p>
      <Measures row={row} board={board} />
      {more.length > 0 && (
        <div className="mt-2">
          <Fold label={t.scoreboard.versions(row.parts.length)} about={fullName(row)}>
            {() => (
              <ul className="mt-2 space-y-5 border-l border-line pl-4">
                {row.parts.map((version) => (
                  <li key={version.version}>
                    <h4 className="font-medium break-words">{partName(version)}</h4>
                    <p className="text-muted">{t.scoreboard.sessions(version.sessions)}</p>
                    <Measures row={version} board={board} />
                  </li>
                ))}
              </ul>
            )}
          </Fold>
        </div>
      )}
    </>
  );
}

function Measures({ row, board }: { row: ScoreRow; board: ScoreboardData }) {
  return (
    <dl className="mt-3 grid gap-x-6 gap-y-4 md:grid-cols-3">
      {MEASURES.map((name) => (
        <div key={name} className="min-w-0">
          <dt className="text-muted">{t.scoreboard[name].label}</dt>
          <dd>
            <OneMeasure name={name} measure={row[name]} row={row} board={board} />
          </dd>
        </div>
      ))}
    </dl>
  );
}

function OneMeasure({
  name,
  measure,
  row,
  board,
}: {
  name: MeasureName;
  measure: Measure;
  row: ScoreRow;
  board: ScoreboardData;
}) {
  const words = t.scoreboard[name];
  const sessions = new Set(measure.evidence.map((spot) => spot.session)).size;
  const behind =
    name === "lost"
      ? t.scoreboard.seeHandoffs(measure.evidence.length)
      : t.scoreboard.see(sessions);
  return (
    <>
      {measure.enough ? (
        <>
          <p className="text-lg font-medium">{t.scoreboard.of(measure.all)}</p>
          <p className="text-sm text-muted">{words.fair(measure.fair)}</p>
        </>
      ) : (
        <>
          <p className="text-lg font-medium">{t.scoreboard.notEnough}</p>
          <p className="text-sm text-muted">{words.takes(board.least, measure.fair.total)}</p>
        </>
      )}
      {measure.evidence.length > 0 && (
        <div className="mt-1 text-sm">
          <Fold label={behind} about={`${words.label}, ${fullName(row)}`}>
            {() => <Places name={name} spots={measure.evidence} sessions={board.sessions} />}
          </Fold>
        </div>
      )}
    </>
  );
}

/** Some of a long list, and a button for more that leaves the keyboard at what it added. */
function Pages<T>({
  items,
  label,
  children,
}: {
  items: T[];
  label: string;
  children: (item: T) => ReactNode;
}) {
  const [shown, setShown] = useState(AT_ONCE);
  const list = useRef<HTMLUListElement>(null);
  const added = useRef<number | null>(null);
  useEffect(() => {
    if (added.current === null || shown <= added.current) return;
    const first = list.current?.children[added.current];
    added.current = null;
    if (first instanceof HTMLElement) first.focus();
  }, [shown]);
  return (
    <>
      <ul ref={list} aria-label={label} className="mt-1 space-y-2">
        {items.slice(0, shown).map((item, at) => (
          // The list never changes order while it's open.
          // biome-ignore lint/suspicious/noArrayIndexKey: two items can be the same.
          <li key={at} tabIndex={-1} className="break-words">
            {children(item)}
          </li>
        ))}
      </ul>
      {items.length > shown && (
        <Button
          variant="secondary"
          size="sm"
          className="mt-2"
          onClick={() => {
            added.current = shown;
            setShown(shown + AT_ONCE);
          }}
        >
          {t.scoreboard.more(Math.min(AT_ONCE, items.length - shown), items.length - shown)}
        </Button>
      )}
    </>
  );
}

const lastPart = (path: string) => path.split(/[\\/]/).pop() ?? path;

/** Where a number comes from (R11). What went wrong comes first. */
function Places({
  name,
  spots,
  sessions,
}: {
  name: MeasureName;
  spots: Spot[];
  sessions: ScoreSource[];
}) {
  const bad = spots.filter((spot) => spot.rules.length > 0);
  const fine = spots.filter((spot) => spot.rules.length === 0);
  return (
    <Pages items={[...bad, ...fine]} label={t.scoreboard[name].label}>
      {(spot) => <Place name={name} spot={spot} sessions={sessions} />}
    </Pages>
  );
}

/** Antigravity's log of a chat, where its database is gone. It counts in steps. */
const LOG = "transcript_full.jsonl";

function Place({
  name,
  spot,
  sessions,
}: {
  name: MeasureName;
  spot: Spot;
  sessions: ScoreSource[];
}) {
  const source = spot.session === null ? undefined : sessions[spot.session];
  const said = t.scoreboard[name].spot(spot);
  const where = source
    ? t.scoreboard.where({
        project: source.project_path && lastPart(source.project_path),
        file: lastPart(source.source_file),
        line: spot.line_no,
        inSteps: source.source_file.endsWith(".db") || lastPart(source.source_file) === LOG,
        turn: spot.turn,
      })
    : t.scoreboard.sessionGone;
  const ref = source?.session_ref ?? null;
  const href = spot.hand_off
    ? `/handoffs/${spot.hand_off}`
    : ref !== null
      ? spot.line_no !== null
        ? lineHref({ session_ref: ref, line_no: spot.line_no })
        : `/sessions/${ref}`
      : null;
  const both = (
    <>
      <span className="block">{said}</span>
      <span className="block text-xs wrap-anywhere text-muted">{where}</span>
    </>
  );
  if (!href) return both;
  return (
    <Link href={href} className="group block">
      <span className="block text-teal-strong underline-offset-4 group-hover:underline">
        {said}
      </span>
      <span className="block text-xs wrap-anywhere text-muted">{where}</span>
    </Link>
  );
}

function SideBySide({ board }: { board: ScoreboardData }) {
  const heading = useId();
  const tools = board.comparisons.filter((one) => one.first.model === null);
  const parts = board.comparisons.filter((one) => one.first.model !== null);
  const pair = (one: Comparison) => <Pair one={one} />;
  return (
    <section className="mt-8" aria-labelledby={heading}>
      <h2 id={heading} className="font-display text-xl font-semibold">
        {t.scoreboard.sideBySide}
      </h2>
      {tools.length === 0 ? (
        <p className="mt-2 text-muted">{t.scoreboard.nothingToCompare(board.least)}</p>
      ) : (
        <div className="mt-2">
          <Pages items={tools} label={t.scoreboard.sideBySide}>
            {pair}
          </Pages>
        </div>
      )}
      {parts.length > 0 && (
        <div className="mt-3">
          <Fold label={t.scoreboard.comparedParts(parts.length)}>
            {() => (
              <Pages items={parts} label={t.scoreboard.comparedParts(parts.length)}>
                {pair}
              </Pages>
            )}
          </Fold>
        </div>
      )}
    </section>
  );
}

/** Two AIs by one measure. Nobody is ahead when it could be chance. */
function Pair({ one }: { one: Comparison }) {
  const words = t.scoreboard[one.measure];
  const first = `${fullName(one.first)} ${t.scoreboard.of(one.first_fair)}`;
  const second = `${fullName(one.second)} ${t.scoreboard.of(one.second_fair)}`;
  const better = one.better === null ? null : one[one.better];
  return (
    <Card className="px-4 py-3">
      <p className="font-medium">
        {better ? words.better(fullName(better)) : t.scoreboard.noDifference}
      </p>
      <p className="mt-1">{t.scoreboard.pair(words.compared, first, second)}</p>
      <p className="mt-1 text-sm text-muted">
        {better ? t.scoreboard.luck(one.luck) : t.scoreboard.chance}
      </p>
    </Card>
  );
}

function Method({ least }: { least: number }) {
  return (
    <div className="mt-8">
      <Fold label={t.scoreboard.how}>
        {() => (
          <ul className="mt-2 max-w-2xl list-disc space-y-2 pl-5">
            {t.scoreboard.method(least).map((line) => (
              <li key={line}>{line}</li>
            ))}
          </ul>
        )}
      </Fold>
    </div>
  );
}
