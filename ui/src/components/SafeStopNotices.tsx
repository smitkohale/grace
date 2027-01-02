import { useMutation, useQueryClient } from "@tanstack/react-query";
import { CircleAlert, Hand, type LucideIcon, TriangleAlert } from "lucide-react";
import { type ReactNode, useId, useRef, useState } from "react";
import { Link } from "wouter";
import { errorMessage } from "../lib/api";
import { backHref, type SafeStopState, safeStop, stateKey } from "../lib/safeStop";
import { dateTime } from "../lib/time";
import { t } from "../strings/en";
import { Button } from "./ui/button";
import { Card } from "./ui/card";

/** What needs the person: each says what happened, and has one next step. */
export function SafeStopNotices({ projectId, state }: { projectId: number; state: SafeStopState }) {
  // The button that took a notice away is gone with it, so the keyboard goes on from here.
  const top = useRef<HTMLDivElement>(null);
  const onGone = () => top.current?.focus();
  return (
    <div ref={top} tabIndex={-1} className="space-y-3 outline-none [&:not(:empty)]:mt-6">
      {state.cut_off && <CutOff projectId={projectId} cutOff={state.cut_off} onGone={onGone} />}
      {state.asked && (
        <Asked projectId={projectId} state={state} asked={state.asked} onGone={onGone} />
      )}
      {state.missed.length > 0 && <Missed missed={state.missed} canMake={!state.unavailable} />}
    </div>
  );
}

function Notice({
  icon: Icon,
  colour,
  title,
  children,
}: {
  icon: LucideIcon;
  colour: string;
  title: string;
  children: ReactNode;
}) {
  const id = useId();
  return (
    <section aria-labelledby={id}>
      <Card className="flex items-start gap-3 px-4 py-4">
        <Icon className={`mt-0.5 size-5 shrink-0 ${colour}`} aria-hidden="true" />
        <div className="min-w-0 flex-1 space-y-2">
          <h2 id={id} className="font-display text-base font-semibold break-words">
            {title}
          </h2>
          {children}
        </div>
      </Card>
    </section>
  );
}

function Failed({ error, fallback }: { error: unknown; fallback: string }) {
  return (
    <p role="alert" className="text-coral">
      {errorMessage(error, fallback)}
    </p>
  );
}

function CutOff({
  projectId,
  cutOff,
  onGone,
}: {
  projectId: number;
  onGone: () => void;
  cutOff: NonNullable<SafeStopState["cut_off"]>;
}) {
  const words = t.safeStop.cutOff;
  const queryClient = useQueryClient();
  const [stays, setStays] = useState(false);
  const settle = useMutation({
    mutationFn: () => safeStop.settle(projectId),
    onSuccess: (state) => {
      setStays(state.cut_off !== null);
      if (state.cut_off === null) onGone();
      queryClient.setQueryData(stateKey(projectId), state);
    },
  });
  const folders = (
    <ul className="mt-1 space-y-1">
      {cutOff.folders.map((folder) => (
        <li key={folder} className="font-mono text-xs break-all">
          {folder}
        </li>
      ))}
    </ul>
  );
  return (
    <Notice icon={TriangleAlert} colour="text-coral" title={words.title}>
      <p>{cutOff.bring_back ? words.body : words.noCheckpoint}</p>
      {cutOff.bring_back ? (
        <details>
          <summary className="cursor-pointer text-teal-strong">{words.folders}</summary>
          {folders}
        </details>
      ) : (
        folders
      )}
      <div className="flex flex-wrap items-center gap-3 pt-1">
        {cutOff.bring_back && (
          <Button asChild>
            <Link href={backHref(projectId, cutOff.bring_back)}>{words.bring}</Link>
          </Button>
        )}
        <Button
          variant={cutOff.bring_back ? "ghost" : "secondary"}
          onClick={() => settle.mutate()}
          disabled={settle.isPending}
        >
          {words.fine}
        </Button>
      </div>
      {stays && <p role="status">{words.stays}</p>}
      {settle.isError && <Failed error={settle.error} fallback={words.error} />}
    </Notice>
  );
}

/** The newest checkpoint from before the one that was made when the AI asked. */
function before(asked: NonNullable<SafeStopState["asked"]>, state: SafeStopState) {
  const at = state.checkpoints.findIndex((one) => one.id === asked.checkpoint);
  return at < 0
    ? state.checkpoints.find((one) => one.made_ms < Date.parse(asked.at))
    : state.checkpoints[at + 1];
}

function Asked({
  projectId,
  state,
  asked,
  onGone,
}: {
  projectId: number;
  onGone: () => void;
  state: SafeStopState;
  asked: NonNullable<SafeStopState["asked"]>;
}) {
  const words = t.safeStop.asked;
  const queryClient = useQueryClient();
  const tool = asked.ai && t.toolNames[asked.ai];
  const elsewhere = state.asked_in;
  const from = elsewhere ? undefined : before(asked, state);
  const dismiss = useMutation({
    mutationFn: () => safeStop.dismiss(projectId),
    onSuccess: async (now) => {
      onGone();
      queryClient.setQueryData(stateKey(projectId), now);
      await queryClient.invalidateQueries({ queryKey: ["home"] });
    },
  });
  return (
    <Notice icon={Hand} colour="text-amber-strong" title={words.title(tool)}>
      <p className="break-words">{asked.text ? words.says(tool, asked.text) : words.silent}</p>
      {elsewhere ? (
        <p className="text-muted">
          {words.elsewhere} <span className="font-mono text-xs break-all">{elsewhere}</span>.{" "}
          {words.notFromHere}
        </p>
      ) : (
        <p className="text-muted">
          {asked.checkpoint && `${words.kept} `}
          {!from && words.none}
        </p>
      )}
      <div className="flex flex-wrap items-center gap-3 pt-1">
        {from && (
          <Button asChild className="h-auto min-h-9 py-1.5 whitespace-normal">
            <Link href={backHref(projectId, from.id)}>{words.look}</Link>
          </Button>
        )}
        <Button
          variant={from ? "ghost" : "secondary"}
          onClick={() => dismiss.mutate()}
          disabled={dismiss.isPending}
        >
          {words.dismiss}
        </Button>
      </div>
      {dismiss.isError && <Failed error={dismiss.error} fallback={words.error} />}
    </Notice>
  );
}

function Missed({ missed, canMake }: { missed: SafeStopState["missed"]; canMake: boolean }) {
  const words = t.safeStop.missed;
  return (
    <Notice icon={CircleAlert} colour="text-amber-strong" title={words.title(missed.length)}>
      <p>{canMake ? `${words.body} ${words.next}` : words.body}</p>
      <details>
        <summary className="cursor-pointer text-teal-strong">{words.when}</summary>
        <ul className="mt-2 space-y-2">
          {missed.map((note, index) => {
            const tool = note.ai ? t.toolNames[note.ai] : words.anAi;
            return (
              // biome-ignore lint/suspicious/noArrayIndexKey: two can share their time, and the list is replaced whole
              <li key={`${note.at}-${index}`} className="break-words">
                <span>{note.tool_use_id ? words.command(tool) : words.session(tool)}</span>
                <span className="text-muted">{`, ${dateTime(note.at)}`}</span>
                {note.text && <p className="text-sm text-muted">{note.text}</p>}
              </li>
            );
          })}
        </ul>
      </details>
    </Notice>
  );
}
