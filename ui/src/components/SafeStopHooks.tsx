import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { ExternalLink } from "lucide-react";
import { useEffect, useId, useState } from "react";
import { api, errorMessage, type HookRun } from "../lib/api";
import { safeStop, stateKey } from "../lib/safeStop";
import { t } from "../strings/en";
import { ChangesPreview, chosenOptional } from "./ChangesPreview";
import { BusyButton } from "./ui/busy-button";
import { Button } from "./ui/button";
import { Card } from "./ui/card";
import { Skeleton } from "./ui/skeleton";

/**
 * What's left to do when Safe stop is on but an AI doesn't run all its hooks:
 * add them, or press Trust in Codex, which Grace never does for anyone.
 * HookHelp does the same for blocks and the note, which are one hook each.
 */
export function SafeStopHooks({ projectId, runs }: { projectId: number; runs: HookRun[] }) {
  const missing = runs.filter((run) => run.state !== "on");
  const waits = missing.some((run) => run.tool === "codex");
  const [waited, setWaited] = useState(false);
  useEffect(() => {
    if (waits) setWaited(true);
  }, [waits]);
  const done = waited && runs.some((run) => run.tool === "codex" && run.state === "on");
  if (missing.length === 0 && !done) return null;
  return (
    <section aria-label={t.safeStop.hooks.label} className="mt-4 space-y-3">
      {missing.map((run) => (
        <Card key={run.tool} className="space-y-3 px-4 py-3">
          {run.state === "off" ? (
            <Add projectId={projectId} run={run} />
          ) : (
            <InCodex off={run.state === "switched_off"} />
          )}
        </Card>
      ))}
      {done && <p role="status">{t.safeStop.hooks.done}</p>}
    </section>
  );
}

function InCodex({ off }: { off: boolean }) {
  const words = t.safeStop.hooks;
  const opening = useMutation({ mutationFn: api.openCodexHooks });
  return (
    <>
      <div>
        <h3 className="font-medium">{off ? words.switchedOff : words.waiting}</h3>
        <p className="mt-1 text-muted">{off ? words.switchedOffMeans : words.waitingMeans}</p>
      </div>
      <ol className="list-decimal space-y-1 pl-5">
        <li>{t.hooks.openPage}</li>
        <li>
          {off ? words.switchOn : words.press}
          <ul className="list-disc pl-5">
            {words.entries.map((entry) => (
              <li key={entry} className="break-words">
                {`“${entry}”`}
              </li>
            ))}
          </ul>
        </li>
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
          {opening.isSuccess && t.hooks.opened(opening.data.app ?? null)}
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

/** An AI that came after the switch, or whose settings lost the hooks. */
function Add({ projectId, run }: { projectId: number; run: HookRun }) {
  const queryClient = useQueryClient();
  const headingId = useId();
  const name = t.toolNames[run.tool];
  const [skipped, setSkipped] = useState<string[]>([]);
  const plan = useQuery({
    queryKey: ["safe-stop-repair", projectId, run.tool],
    queryFn: () => safeStop.preview(projectId, true),
    gcTime: 0,
    staleTime: 0,
  });
  const add = useMutation({
    mutationFn: () =>
      safeStop.set(projectId, true, chosenOptional(plan.data?.changes ?? [], skipped)),
    onSuccess: async () => {
      for (const queryKey of [stateKey(projectId), ["changes"], ["change-groups"]])
        await queryClient.invalidateQueries({ queryKey });
    },
  });
  return (
    <>
      <div>
        <h3 id={headingId} className="font-medium">
          {t.safeStop.hooks.missing(name)}
        </h3>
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
        {t.safeStop.hooks.add(name)}
      </Button>
    </>
  );
}
