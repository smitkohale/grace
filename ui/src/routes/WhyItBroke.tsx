import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { ArrowLeft, CircleDot } from "lucide-react";
import { Fragment, type ReactNode, useId, useState } from "react";
import { Link, useLocation } from "wouter";
import { BOUNDARY_ICON } from "../components/boundaryIcons";
import { ChangesPreview, chosenOptional } from "../components/ChangesPreview";
import { HookHelp } from "../components/HookHelp";
import { MomentOffer, MomentRow, useFoundMoment } from "../components/MomentOffer";
import { StatusCube } from "../components/StatusCube";
import { Button } from "../components/ui/button";
import { Card } from "../components/ui/card";
import { Skeleton } from "../components/ui/skeleton";
import { VerdictChip } from "../components/VerdictChip";
import {
  ApiError,
  type AppliedFix,
  api,
  type Change,
  errorMessage,
  type FixPlan,
  type Incident,
  type TimelineItem,
  type ToolId,
} from "../lib/api";
import { relativeTime } from "../lib/time";
import { isUpToCodex, useHooks } from "../lib/useHooks";
import { usePageTitle } from "../lib/usePageTitle";
import { t } from "../strings/en";

/** Verdict sentences put commands in backticks; show those as code. */
function withCode(text: string): ReactNode {
  const parts = text.split("`");
  if (parts.length < 3 || parts.length % 2 === 0) return text;
  const nodes: ReactNode[] = [];
  let offset = 0;
  for (const [index, part] of parts.entries()) {
    nodes.push(
      index % 2 === 1 ? (
        <code key={offset} className="font-mono text-[0.9em]">
          {part}
        </code>
      ) : (
        part
      ),
    );
    offset += part.length + 1;
  }
  return nodes;
}

/** Why a rule broke (DESIGN §3): the sentence, the verdict, the moment, and one fix. */
export function WhyItBroke({ id }: { id: number }) {
  usePageTitle(t.why.pageTitle);
  const incident = useQuery({
    queryKey: ["incident", id],
    queryFn: () => api.incident(id),
    // An alert can lead here just after the page showed the problem as fixed.
    staleTime: 0,
  });
  const notFound = incident.error instanceof ApiError && incident.error.status === 404;

  return (
    <div className="mx-auto max-w-5xl px-4 py-6 sm:px-8 sm:py-8">
      <Link
        href="/problems"
        className="inline-flex items-center gap-1 text-teal-strong hover:underline"
      >
        <ArrowLeft className="size-4" aria-hidden="true" />
        {t.why.back}
      </Link>
      {incident.isPending && (
        <div className="mt-6 space-y-3">
          <Skeleton className="h-9 w-2/3" />
          <Skeleton className="h-5 w-1/2" />
          <Skeleton className="h-40" />
        </div>
      )}
      {incident.isError && (
        <p role="alert" className="mt-6 text-coral">
          {notFound ? t.why.notFound : t.why.loadError}
        </p>
      )}
      {incident.data && <Report incident={incident.data} />}
    </div>
  );
}

function Report({ incident }: { incident: Incident }) {
  const timelineId = useId();
  const fixId = useId();
  const { row } = incident;
  const moment = useFoundMoment(incident);
  const later = moment ? incident.timeline.find((item) => item.line_no > moment.line_no) : null;
  const only = incident.breaks.length === 1 ? incident.breaks[0] : null;
  const noteOf = (item: Incident["breaks"][number]) =>
    item.note &&
    (item.found_by === "report"
      ? t.why.itsNote(t.toolNames[row.tool], item.note)
      : t.why.note(item.note));

  return (
    <>
      <header className="mt-4">
        <p className="text-muted">{t.why.meta(row.project_name, relativeTime(row.opened_at))}</p>
        <h1 className="mt-1 font-display text-2xl font-semibold tracking-tight break-words">
          {withCode(incident.sentence)}
        </h1>
        <div className="mt-3 flex flex-wrap items-center gap-x-3 gap-y-2">
          <VerdictChip label={incident.label} />
          <span className="text-muted">{t.why.confidence[incident.confidence]}</span>
        </div>
        <p className="mt-2 break-words">{incident.explanation}</p>
        {incident.confidence_reasons.length > 0 && (
          <p className="mt-1 text-sm text-muted">{incident.confidence_reasons.join(" ")}</p>
        )}
        {only?.note && <p className="mt-2 break-words">{noteOf(only)}</p>}
        {incident.breaks.length > 1 && (
          <div className="mt-3">
            <p>{t.why.breaks(row.rule_id, incident.breaks.length)}</p>
            <ul className="mt-1 space-y-1">
              {incident.breaks.map((item) => (
                <li key={item.id} className="flex flex-wrap items-baseline gap-x-3">
                  <span className="font-mono text-xs text-muted">
                    {t.why.breakAt(item.line_no, item.turn, row.tool)}
                  </span>
                  {item.matched && <code className="font-mono text-sm">{item.matched}</code>}
                  {item.note && <span className="break-words">{noteOf(item)}</span>}
                </li>
              ))}
            </ul>
          </div>
        )}
        {incident.session_ref !== null && (
          <Link
            href={`/sessions/${incident.session_ref}`}
            className="mt-2 inline-block text-teal-strong underline"
          >
            {t.why.openSession}
          </Link>
        )}
      </header>

      <section className="mt-8" aria-labelledby={timelineId}>
        <h2 id={timelineId} className="font-display text-lg font-semibold">
          {t.why.timeline}
        </h2>
        <p className="text-muted">{t.why.timelineHelp(row.rule_id, t.toolNames[row.tool])}</p>
        <ol className="mt-3 space-y-2" aria-labelledby={timelineId}>
          {incident.timeline.map((item) => (
            <Fragment key={`${item.kind}-${item.line_no}`}>
              {moment && item === later && (
                <MomentRow
                  ruleId={row.rule_id}
                  at={t.why.at(moment.line_no, moment.turn, row.tool)}
                />
              )}
              <TimelineRow item={item} ruleId={row.rule_id} tool={row.tool} />
            </Fragment>
          ))}
        </ol>
        <MomentOffer incident={incident} />
      </section>

      <section className="mt-8" aria-labelledby={fixId}>
        <h2 id={fixId} className="font-display text-lg font-semibold">
          {t.why.fixHeading}
        </h2>
        <FixPanel incident={incident} />
      </section>

      <Evidence id={row.id} />
    </>
  );
}

function TimelineRow({ item, ruleId, tool }: { item: TimelineItem; ruleId: string; tool: ToolId }) {
  const at = (
    <span className="ml-auto font-mono text-xs text-muted">
      {t.why.at(item.line_no, item.turn, tool)}
    </span>
  );
  if (item.kind === "break") {
    return (
      <li>
        <Card className="flex flex-wrap items-center gap-x-3 gap-y-1 border-coral px-4 py-3">
          <CircleDot className="size-5 text-coral" aria-hidden="true" />
          <span className="font-medium">{t.why.brokeHere(ruleId)}</span>
          {at}
        </Card>
      </li>
    );
  }
  const Icon = BOUNDARY_ICON[item.kind];
  return (
    <li>
      <Card className="flex flex-wrap items-center gap-x-3 gap-y-1 px-4 py-3">
        <Icon
          className={
            item.kind === "compaction" ? "size-5 text-amber-strong" : "size-5 text-teal-strong"
          }
          aria-hidden="true"
        />
        <span className="font-medium">{t.detail.boundary[item.kind]}</span>
        <StatusCube status={item.delivery ?? "not_checked"} tool={ruleId} />
        {at}
      </Card>
    </li>
  );
}

function FixPanel({ incident }: { incident: Incident }) {
  const queryClient = useQueryClient();
  const [, navigate] = useLocation();
  const decisionId = useId();
  const id = incident.row.id;
  // A fix that no longer holds can be made again.
  const failed = incident.row.state === "fixed" ? incident.failed_test : null;
  const group = incident.row.state === "fixed" && !failed ? incident.fix_group : null;
  const [skipped, setSkipped] = useState<string[]>([]);
  const [decision, setDecision] = useState<string | null>(null);
  const [applied, setApplied] = useState<AppliedFix | null>(null);
  const [undone, setUndone] = useState(false);
  const [report, setReport] = useState<Change | null>(null);
  // A block that Codex broke may wait for the person to do something there.
  const project = incident.row.tool === "codex" ? incident.project_id : null;
  const hooks = useHooks(project);
  const verdict = incident.breaks[0]?.verdict;
  const upToCodex =
    verdict?.kind === "safety_check_didnt_fire" &&
    verdict.reason !== "didnt_match" &&
    (hooks.data?.blocks ?? []).some((run) => run.tool === "codex" && isUpToCodex(run));
  const preview = useQuery({
    queryKey: ["incident", id, "fix"],
    queryFn: () => api.fixPreview(id),
    enabled: group === null,
  });
  const refresh = async () => {
    for (const queryKey of [
      ["incident", id],
      ["incidents"],
      ["changes"],
      ["change-groups"],
      ["project"],
      ["home"],
    ]) {
      await queryClient.invalidateQueries({ queryKey });
    }
  };
  const apply = useMutation({
    mutationFn: (plan: FixPlan) => {
      const files = chosenOptional(plan.changes, skipped);
      return api.applyFix(
        id,
        plan.kind === "decision"
          ? { files, decision_text: decision ?? plan.decision_text }
          : { files },
      );
    },
    onSuccess: async (result) => {
      setApplied(result);
      setUndone(false);
      await refresh();
    },
  });
  const undo = useMutation({
    mutationFn: (fixGroup: number) => api.undoGroup(fixGroup),
    onSuccess: async () => {
      setApplied(null);
      setUndone(true);
      await refresh();
    },
  });
  const fine = useMutation({
    mutationFn: () => api.testIsFine(id),
    onSuccess: refresh,
  });
  const save = useMutation({
    mutationFn: () => api.saveReport(id),
    onSuccess: async (change) => {
      setReport(change);
      await refresh();
    },
  });

  if (group !== null) {
    return (
      <>
        <Card className="mt-3 space-y-2 px-4 py-3">
          <p className="font-medium">{t.why.fixed}</p>
          <p>{t.why.testSaved}</p>
          {applied?.self_test && (
            <div>
              <p>{t.why.selfTest}</p>
              <ul className="mt-1 list-disc pl-5">
                {applied.self_test.map((result) => (
                  <li key={`${result.rule_id} ${result.tool} ${result.sample}`}>
                    {t.why.selfTestResult(result.rule_id, result.refused, result.message)}
                  </li>
                ))}
              </ul>
            </div>
          )}
          <Button variant="secondary" onClick={() => undo.mutate(group)} disabled={undo.isPending}>
            {t.why.undo}
          </Button>
          {undo.isError && (
            <p role="alert" className="text-coral">
              {errorMessage(undo.error, t.why.undoError)}
            </p>
          )}
        </Card>
        {project !== null && <HookHelp projectId={project} use="blocks" />}
      </>
    );
  }

  return (
    <div className="mt-3 space-y-4">
      {undone && <p role="status">{t.why.undone}</p>}
      {failed && (
        <Card className="space-y-2 px-4 py-3">
          <p className="font-medium">{t.why.testFailed}</p>
          <p className="break-words">{failed.message}</p>
          <p className="text-sm break-words text-muted">{t.why.testFile(failed.file)}</p>
          <Button variant="ghost" onClick={() => fine.mutate()} disabled={fine.isPending}>
            {t.why.testFine}
          </Button>
          {fine.isError && (
            <p role="alert" className="text-coral">
              {errorMessage(fine.error, t.why.testFineError)}
            </p>
          )}
        </Card>
      )}
      {preview.isPending && <Skeleton className="h-24" />}
      {preview.isError && (
        <p role="alert" className="text-coral">
          {errorMessage(preview.error, t.why.fixError)}
        </p>
      )}
      {preview.data?.kind === "advice" && (
        <>
          {upToCodex && project !== null ? (
            <HookHelp projectId={project} use="blocks" />
          ) : (
            preview.data.advice && <p className="break-words">{preview.data.advice}</p>
          )}
          {report ? (
            <p role="status" className="break-all">
              {t.why.reportSaved(report.path)}
            </p>
          ) : (
            <div className="flex flex-wrap items-center gap-3">
              <Button
                size="lg"
                variant={upToCodex ? "secondary" : undefined}
                onClick={() => save.mutate()}
                disabled={save.isPending}
              >
                {t.why.saveReport}
              </Button>
              <Button variant="ghost" size="lg" onClick={() => navigate("/problems")}>
                {t.why.notNow}
              </Button>
            </div>
          )}
          {save.isError && (
            <p role="alert" className="text-coral">
              {errorMessage(save.error, t.why.fixError)}
            </p>
          )}
        </>
      )}
      {preview.data && preview.data.kind !== "advice" && (
        <>
          <p className="break-words">{preview.data.summary}</p>
          {preview.data.changes.length > 0 && (
            <ChangesPreview
              changes={preview.data.changes}
              skipped={skipped}
              onSkippedChange={setSkipped}
            />
          )}
          {preview.data.kind === "decision" && (
            <div>
              <label htmlFor={decisionId} className="block font-medium">
                {t.why.decisionLabel}
              </label>
              <textarea
                id={decisionId}
                value={decision ?? preview.data.decision_text ?? ""}
                onChange={(event) => setDecision(event.target.value)}
                rows={2}
                className="mt-1 w-full rounded-control border border-muted bg-surface px-3 py-2 text-ink"
              />
            </div>
          )}
          <div className="flex flex-wrap items-center gap-3">
            <Button
              size="lg"
              onClick={() => preview.data && apply.mutate(preview.data)}
              disabled={apply.isPending}
            >
              {t.why.fixIt}
            </Button>
            <Button
              variant="ghost"
              size="lg"
              onClick={() => navigate("/problems")}
              disabled={apply.isPending}
            >
              {t.why.notNow}
            </Button>
          </div>
          {apply.isError && (
            <p role="alert" className="text-coral">
              {errorMessage(apply.error, t.why.fixError)}
            </p>
          )}
        </>
      )}
    </div>
  );
}

function Evidence({ id }: { id: number }) {
  const [wanted, setWanted] = useState(false);
  const evidence = useQuery({
    queryKey: ["incident", id, "evidence"],
    queryFn: () => api.evidence(id),
    enabled: wanted,
  });
  return (
    <details
      className="mt-8"
      onToggle={(event) => {
        if (event.currentTarget.open) setWanted(true);
      }}
    >
      <summary className="cursor-pointer text-teal-strong">{t.why.evidence}</summary>
      {evidence.isLoading && <p className="mt-2 text-muted">{t.why.evidenceLoading}</p>}
      {evidence.isError && (
        <p role="alert" className="mt-2 text-coral">
          {t.why.evidenceError}
        </p>
      )}
      {evidence.data && (
        <ol className="mt-3 space-y-3">
          {evidence.data.map((line) => (
            <li key={`${line.file}:${line.line}:${line.label}`}>
              <p className="font-medium">{line.label}</p>
              <p className="font-mono text-xs break-all text-muted">
                {t.why.evidenceSource(line.file, line.line, line.turn)}
              </p>
              <pre className="mt-1 max-h-72 overflow-auto rounded-control border border-line bg-paper p-3 font-mono text-xs whitespace-pre-wrap break-words">
                {line.text}
              </pre>
            </li>
          ))}
        </ol>
      )}
    </details>
  );
}
