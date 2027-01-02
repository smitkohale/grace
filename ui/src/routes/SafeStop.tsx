import { useMutation, useQueryClient } from "@tanstack/react-query";
import { Camera } from "lucide-react";
import { useId, useState } from "react";
import { Link } from "wouter";
import { NotInAntigravity } from "../components/NotInAntigravity";
import { PreviewSwitch } from "../components/PreviewSwitch";
import { SafeStopHooks } from "../components/SafeStopHooks";
import { SafeStopNotices } from "../components/SafeStopNotices";
import { BusyButton } from "../components/ui/busy-button";
import { Button } from "../components/ui/button";
import { Card } from "../components/ui/card";
import { Skeleton } from "../components/ui/skeleton";
import { errorMessage } from "../lib/api";
import {
  backHref,
  type Checkpoint,
  type SafeStopState,
  safeStop,
  useSafeStop,
} from "../lib/safeStop";
import { dateTime, relativeTime } from "../lib/time";
import { notRunBy } from "../lib/useHooks";
import { t } from "../strings/en";

/** How many checkpoints the list shows before "Show all". */
const FIRST = 8;

const iso = (ms: number) => new Date(ms).toISOString();

/**
 * A project's Safe stop tab (spec §8.8): what needs the person, the switch,
 * the checkpoints, and what those leave out. Going back is SafeStopBack.
 */
export function SafeStop({ id }: { id: number }) {
  const state = useSafeStop(id);
  return (
    <>
      {state.isPending && <Skeleton className="mt-6 h-40" />}
      {state.isError && (
        <div className="mt-6 flex flex-wrap items-center gap-3">
          <p role="alert" className="text-coral">
            {errorMessage(state.error, t.safeStop.loadError)}
          </p>
          <Button variant="secondary" size="sm" onClick={() => void state.refetch()}>
            {t.safeStop.back.retry}
          </Button>
        </div>
      )}
      {state.data && (
        <>
          <p className="mt-6 text-muted">{t.safeStop.means}</p>
          <SafeStopNotices projectId={id} state={state.data} />
          <OnOff id={id} state={state.data} />
          {state.data.on && <NotInAntigravity about="safeStop" />}
          {!state.data.unavailable && <Checkpoints id={id} state={state.data} />}
          <LeavesOut />
        </>
      )}
    </>
  );
}

function OnOff({ id, state }: { id: number; state: SafeStopState }) {
  const queryClient = useQueryClient();
  const notIn = notRunBy(state.runs);
  return (
    <>
      <Card className="mt-6 px-4 py-4">
        {state.unavailable && (
          <div className={state.on ? "mb-4 space-y-1" : "space-y-1"}>
            <p className="font-medium">{t.safeStop.cant}</p>
            <p className="break-words">{state.unavailable}</p>
          </div>
        )}
        {/* One that's on can still be turned off where it stopped working. */}
        {(!state.unavailable || state.on) && (
          <PreviewSwitch
            on={state.on}
            label={t.safeStop.label}
            name={t.safeStop.name}
            help={t.safeStop.help}
            previewKey={["safe-stop-preview", id]}
            preview={(on) => safeStop.preview(id, on)}
            apply={(on, files) => safeStop.set(id, on, files)}
            done={(on) => {
              if (!on) return t.safeStop.off;
              return notIn.length > 0 ? t.hooks.almost(notIn) : t.safeStop.on;
            }}
            problem={t.safeStop.problem}
            onChanged={() => queryClient.invalidateQueries({ queryKey: ["project", id] })}
          />
        )}
      </Card>
      {state.on && !state.unavailable && <SafeStopHooks projectId={id} runs={state.runs} />}
    </>
  );
}

function Checkpoints({ id, state }: { id: number; state: SafeStopState }) {
  const headingId = useId();
  const queryClient = useQueryClient();
  const [all, setAll] = useState(false);
  const { checkpoints } = state;
  const shown = all ? checkpoints : checkpoints.slice(0, FIRST);
  const make = useMutation({
    mutationFn: async () => {
      const made = await safeStop.make(id);
      // The engine makes none when the newest one holds the same.
      return { isNew: !checkpoints.some((one) => one.id === made.id) };
    },
    onSuccess: () => queryClient.invalidateQueries({ queryKey: ["project", id] }),
  });
  return (
    <section className="mt-8" aria-labelledby={headingId}>
      <div className="flex flex-wrap items-center justify-between gap-3">
        <h2 id={headingId} className="font-display text-lg font-semibold">
          {t.safeStop.heading}
        </h2>
        <BusyButton
          variant="secondary"
          busy={make.isPending}
          icon={Camera}
          onClick={() => {
            if (!make.isPending) make.mutate();
          }}
        >
          {t.safeStop.make}
        </BusyButton>
      </div>
      <p role="status" className={make.isSuccess ? "mt-2" : undefined}>
        {make.isSuccess && (make.data.isNew ? t.safeStop.made : t.safeStop.same)}
      </p>
      {make.isError && (
        <p role="alert" className="mt-2 text-coral">
          {errorMessage(make.error, t.safeStop.makeError)}
        </p>
      )}
      {checkpoints.length === 0 ? (
        <p className="mt-2 text-muted">{state.on ? t.safeStop.empty : t.safeStop.emptyOff}</p>
      ) : (
        <>
          <Card className="mt-3 overflow-hidden">
            <ol className="divide-y divide-line">
              {shown.map((one) => (
                <Row key={one.id} project={id} one={one} />
              ))}
            </ol>
          </Card>
          {!all && checkpoints.length > FIRST && (
            <Button variant="link" className="mt-2 px-0" onClick={() => setAll(true)}>
              {t.safeStop.showAll(checkpoints.length)}
            </Button>
          )}
          <p className="mt-2 text-sm text-muted">{t.safeStop.limits}</p>
        </>
      )}
    </section>
  );
}

function Row({ project, one }: { project: number; one: Checkpoint }) {
  const at = iso(one.made_ms);
  const why = t.safeStop.reason[one.reason];
  return (
    <li className="flex flex-wrap items-baseline justify-between gap-x-4 gap-y-1 px-4 py-2.5">
      <div className="min-w-0">
        <p>{why}</p>
        <p className="text-sm break-words text-muted">
          <time dateTime={at}>{`${relativeTime(at)}, ${dateTime(at)}`}</time>
          {one.branch && ` · ${t.safeStop.branch(one.branch)}`}
        </p>
      </div>
      <Link
        href={backHref(project, one.id)}
        aria-label={t.safeStop.seeFrom(dateTime(at), why)}
        className="text-teal-strong underline"
      >
        {t.safeStop.see}
      </Link>
    </li>
  );
}

function LeavesOut() {
  const headingId = useId();
  const words = t.safeStop.leavesOut;
  return (
    <section className="mt-8" aria-labelledby={headingId}>
      <h2 id={headingId} className="font-display text-lg font-semibold">
        {words.heading}
      </h2>
      <p className="mt-1">{words.intro}</p>
      <ul className="mt-2 list-disc space-y-1 pl-5">
        {words.items.map((item) => (
          <li key={item}>{item}</li>
        ))}
      </ul>
      <p className="mt-2 text-muted">{words.also}</p>
    </section>
  );
}
