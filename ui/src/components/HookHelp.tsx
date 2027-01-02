import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { ExternalLink } from "lucide-react";
import { useEffect, useState } from "react";
import {
  type AppliedSwitch,
  api,
  errorMessage,
  type HookRun,
  type SwitchPlan,
  type ToolId,
} from "../lib/api";
import { useHooks } from "../lib/useHooks";
import { t } from "../strings/en";
import { ChangesPreview, chosenOptional } from "./ChangesPreview";
import { BusyButton } from "./ui/busy-button";
import { Button } from "./ui/button";
import { Card } from "./ui/card";
import { Skeleton } from "./ui/skeleton";

/** What the hook is for: a project's blocks, or its note for new chats. */
export type HookUse = "blocks" | "note";

/** Puts Grace's hook in the settings of the AIs that don't have it. */
export interface HookRepair {
  preview: () => Promise<SwitchPlan>;
  apply: (files: string[]) => Promise<AppliedSwitch>;
}

/**
 * What's left to do when something is on in Grace, but an AI doesn't run it:
 * add it to that AI's settings, or press Trust in Codex, which Grace never does
 * for anyone. Gone once it's done. Without `repair`, only what's to do in Codex.
 */
export function HookHelp({
  projectId,
  use,
  repair,
  id,
}: {
  projectId: number;
  use: HookUse;
  repair?: HookRepair;
  /** For what leads here to give it the focus. */
  id?: string;
}) {
  const queryClient = useQueryClient();
  const runs = useHooks(projectId).data?.[use] ?? [];
  const missing = runs.filter((run) => run.state !== "on" && (repair || run.state !== "off"));
  const waits = missing.some((run) => run.tool === "codex");
  const codexRuns = runs.some((run) => run.tool === "codex" && run.state === "on");
  const [waited, setWaited] = useState(false);
  useEffect(() => {
    if (waits) setWaited(true);
  }, [waits]);
  const [added, setAdded] = useState<AppliedSwitch | null>(null);
  const refresh = async () => {
    for (const queryKey of [["project", projectId], ["changes"], ["change-groups"]]) {
      await queryClient.invalidateQueries({ queryKey });
    }
  };
  const undo = useMutation({
    mutationFn: (group: number) => api.undoGroup(group),
    onSuccess: async () => {
      setAdded(null);
      await refresh();
    },
  });
  const group = added?.group_id ?? null;
  const done = waited && codexRuns;
  if (missing.length === 0 && !done && !added) return null;

  return (
    <section id={id} tabIndex={-1} aria-label={t.hooks.label} className="mt-4 space-y-3">
      {missing.map((run) => (
        <Card key={run.tool} className="space-y-3 px-4 py-3">
          {run.state === "off" && repair ? (
            <Add
              use={use}
              tool={run.tool}
              repair={repair}
              onAdded={async (made) => {
                setAdded(made);
                await refresh();
              }}
            />
          ) : (
            <InCodex use={use} state={run.state} />
          )}
        </Card>
      ))}
      {done && <p role="status">{t.hooks.done[use]}</p>}
      {added?.problem && (
        <p role="alert" className="text-coral">
          {t.brief.problem(added.problem)}
        </p>
      )}
      {group !== null && (
        <p className="flex flex-wrap items-center gap-3">
          <span>{t.hooks.added}</span>
          <Button
            variant="secondary"
            size="sm"
            onClick={() => undo.mutate(group)}
            disabled={undo.isPending}
          >
            {t.changeSwitch.undo}
          </Button>
        </p>
      )}
      {undo.isError && (
        <p role="alert" className="text-coral">
          {errorMessage(undo.error, t.connections.undoError)}
        </p>
      )}
    </section>
  );
}

function InCodex({ use, state }: { use: HookUse; state: HookRun["state"] }) {
  const opening = useMutation({ mutationFn: api.openCodexHooks });
  const off = state === "switched_off";
  const app = opening.data?.app;
  return (
    <>
      <div>
        <p className="font-medium">{off ? t.hooks.switchedOff[use] : t.hooks.trust[use]}</p>
        <p className="mt-1 text-muted">{off ? t.hooks.offMeans[use] : t.hooks.trustMeans[use]}</p>
      </div>
      <ol className="list-decimal space-y-1 pl-5">
        <li>{t.hooks.openPage}</li>
        <li>{off ? t.hooks.switchOn(t.hooks.entry[use]) : t.hooks.press(t.hooks.entry[use])}</li>
        <li>{t.hooks.newChat}</li>
      </ol>
      <div className="flex flex-wrap items-center gap-x-3 gap-y-2">
        <BusyButton
          busy={opening.isPending}
          icon={ExternalLink}
          onClick={() => {
            if (!opening.isPending) opening.mutate();
          }}
        >
          {t.hooks.open}
        </BusyButton>
        <span aria-live="polite" className="min-w-0 text-muted">
          {opening.isSuccess && t.hooks.opened(app ?? null)}
        </span>
      </div>
      {opening.isError && (
        <p role="alert" className="text-coral">
          {errorMessage(opening.error, t.hooks.openError)}
        </p>
      )}
      <p className="text-sm text-muted">{t.hooks.command}</p>
    </>
  );
}

function Add({
  use,
  tool,
  repair,
  onAdded,
}: {
  use: HookUse;
  tool: ToolId;
  repair: HookRepair;
  onAdded: (made: AppliedSwitch) => Promise<void>;
}) {
  const name = t.toolNames[tool];
  const [skipped, setSkipped] = useState<string[]>([]);
  const plan = useQuery({
    queryKey: ["hook-repair", use, tool],
    queryFn: repair.preview,
    gcTime: 0,
    staleTime: 0,
  });
  const add = useMutation({
    mutationFn: () => repair.apply(chosenOptional(plan.data?.changes ?? [], skipped)),
    onSuccess: onAdded,
  });
  return (
    <>
      <div>
        <p className="font-medium">{t.hooks.missing[use](name)}</p>
        <p className="mt-1 text-muted">{t.hooks.change}</p>
      </div>
      {plan.isPending && <Skeleton className="h-16" />}
      {plan.data && (
        <ChangesPreview
          changes={plan.data.changes}
          skipped={skipped}
          onSkippedChange={setSkipped}
        />
      )}
      {(plan.isError || add.isError) && (
        <p role="alert" className="text-coral">
          {errorMessage(add.error ?? plan.error, t.changeSwitch.error)}
        </p>
      )}
      <Button onClick={() => add.mutate()} disabled={!plan.data || add.isPending}>
        {t.hooks.add[use](name)}
      </Button>
    </>
  );
}
