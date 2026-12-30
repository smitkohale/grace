import { useQuery } from "@tanstack/react-query";
import { ArrowLeft, Forward, RefreshCw } from "lucide-react";
import { Link } from "wouter";
import { ChangesPreview } from "../components/ChangesPreview";
import { BusyButton } from "../components/ui/busy-button";
import { Card } from "../components/ui/card";
import { Skeleton } from "../components/ui/skeleton";
import { api, type Carried, errorMessage, type HandoffPlan } from "../lib/api";
import { wouldMiss } from "../lib/handoffs";
import { planQuery, useCarryOn, type Way } from "../lib/useCarryOn";
import { usePageTitle } from "../lib/usePageTitle";
import { t } from "../strings/en";

/**
 * Before carrying on in another AI: what it wouldn't get, the change that puts
 * that right, and going on without (spec §8.5).
 */
export function ContinueIn(way: Way) {
  const tool = t.toolNames[way.to];
  const projects = useQuery({ queryKey: ["projects"], queryFn: api.projects });
  const project = projects.data?.find((one) => one.id === way.project);
  usePageTitle(project && t.handoff.continueLabel(tool, project.name));
  const plan = useQuery(planQuery(way));

  return (
    <div className="mx-auto max-w-5xl px-4 py-6 sm:px-8 sm:py-8">
      <Link
        href={`/projects/${way.project}/overview`}
        className="inline-flex items-center gap-1 text-teal-strong hover:underline"
      >
        <ArrowLeft className="size-4 shrink-0" aria-hidden="true" />
        {project?.name ?? t.projects.title}
      </Link>
      <h1 className="mt-4 font-display text-3xl font-semibold tracking-tight">
        {t.handoff.continueIn(tool)}
      </h1>
      {plan.isPending && <Skeleton className="mt-6 h-40" />}
      {plan.isError && (
        <p role="alert" className="mt-6 text-coral">
          {errorMessage(plan.error, t.handoff.error)}
        </p>
      )}
      {plan.data && !plan.isError && (
        <Choice
          way={way}
          plan={plan.data}
          checking={plan.isFetching}
          checkAgain={() => void plan.refetch()}
        />
      )}
    </div>
  );
}

function Choice({
  way,
  plan,
  checking,
  checkAgain,
}: {
  way: Way;
  plan: HandoffPlan;
  checking: boolean;
  checkAgain: () => void;
}) {
  const { go, doing, problem } = useCarryOn(way);
  const tool = t.toolNames[way.to];
  const missing = wouldMiss(plan);
  const failed = problem && (
    <p role="alert" className="text-coral">
      {problem}
    </p>
  );

  if (missing.length === 0) {
    const none = plan.rules.length + plan.decisions.length === 0;
    return (
      <div className="mt-6 space-y-4">
        <p role="status">{none ? t.handoff.noRules(tool) : t.handoff.allLoad(tool)}</p>
        <BusyButton size="lg" busy={doing !== null} icon={Forward} onClick={() => go("as_it_is")}>
          {t.handoff.continueIn(tool)}
        </BusyButton>
        {failed}
      </div>
    );
  }

  const canAdd = plan.changes.length > 0;
  return (
    <div className="mt-6 space-y-4">
      <p role="status" className="text-lg font-medium break-words">
        {t.handoff.wouldMiss(
          tool,
          missing.map((one) => one.id),
        )}
      </p>
      <Missing tool={tool} missing={missing} />
      {canAdd && (
        <>
          <p>{t.handoff.change}</p>
          <ChangesPreview changes={plan.changes} skipped={[]} onSkippedChange={() => {}} />
        </>
      )}
      {plan.advice && <p className="break-words">{plan.advice}</p>}
      <div className="flex flex-wrap items-center gap-3">
        {canAdd ? (
          <BusyButton size="lg" busy={doing === "add"} onClick={() => go("add")}>
            {plan.advice ? t.handoff.addSome : t.handoff.add(missing.length)}
          </BusyButton>
        ) : (
          <BusyButton size="lg" busy={checking} icon={RefreshCw} onClick={checkAgain}>
            {t.handoff.checkAgain}
          </BusyButton>
        )}
        <BusyButton
          variant="ghost"
          size="lg"
          busy={doing === "as_it_is"}
          onClick={() => go("as_it_is")}
        >
          {t.handoff.without(missing.length)}
        </BusyButton>
      </div>
      {failed}
    </div>
  );
}

function Missing({ tool, missing }: { tool: string; missing: Carried[] }) {
  return (
    <Card>
      <ul aria-label={t.handoff.missing(tool)} className="divide-y divide-line">
        {missing.map((one) => (
          <li key={one.id} className="px-4 py-2.5 break-words">
            <span className="mr-2 font-mono text-xs text-muted">{one.id}</span>
            {one.text}
          </li>
        ))}
      </ul>
    </Card>
  );
}
