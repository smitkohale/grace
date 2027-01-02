import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { ArrowLeft, Copy, ExternalLink, Forward } from "lucide-react";
import { useEffect, useId, useState } from "react";
import { Link } from "wouter";
import { ReaderOffer } from "../components/ReaderOffer";
import { ScanProblem } from "../components/ScanProblem";
import { StatusCube } from "../components/StatusCube";
import { BusyButton } from "../components/ui/busy-button";
import { Button } from "../components/ui/button";
import { Card } from "../components/ui/card";
import { Skeleton } from "../components/ui/skeleton";
import {
  ApiError,
  type Arrival,
  type Arrived,
  api,
  errorMessage,
  type HandoffView,
} from "../lib/api";
import { copyText, pasteKeys } from "../lib/copy";
import { leading } from "../lib/handoffs";
import { lineHref } from "../lib/links";
import { relativeTime } from "../lib/time";
import { continueHref, openApp, type Sent, useSent } from "../lib/useCarryOn";
import { usePageTitle } from "../lib/usePageTitle";
import { useReaders } from "../lib/useReaders";
import { useScan } from "../lib/useScan";
import { GraceMascot } from "../mascot/GraceMascot";
import { t } from "../strings/en";

const SOON_MS = 4_000;
const LATER_MS = 30_000;
/** How long she looks every few seconds before she looks less often. */
const EAGER_MS = 5 * 60_000;

/** While the window is in view, looks for what's new every few seconds. */
function useWatch(on: boolean, look: () => Promise<void>) {
  useEffect(() => {
    if (!on) return;
    const since = Date.now();
    let timer = 0;
    let over = false;
    const wait = () => {
      const eager = Date.now() - since < EAGER_MS;
      timer = window.setTimeout(next, eager ? SOON_MS : LATER_MS);
    };
    const next = async () => {
      if (document.visibilityState === "visible") await look();
      if (!over) wait();
    };
    wait();
    return () => {
      over = true;
      window.clearTimeout(timer);
    };
  }, [on, look]);
}

/** A hand-off (spec §8.5): what to do in the other AI, then what arrived there. */
export function HandoffPage({ mark }: { mark: string }) {
  const scan = useScan();
  const handoff = useQuery({ queryKey: ["handoff", mark], queryFn: () => api.handoff(mark) });
  const view = handoff.data;
  const arrival = view && leading(view.arrivals);
  const moved = arrival !== undefined;
  useWatch(view?.reads === true && !arrival?.got, scan.rescan);
  usePageTitle(view && t.handoff.pageTitle(t.toolNames[view.to_tool], moved, view.project.name));
  const unknown = handoff.error instanceof ApiError && handoff.error.status === 404;

  return (
    <div className="mx-auto max-w-5xl px-4 py-6 sm:px-8 sm:py-8">
      <Link
        href={view ? `/projects/${view.project.id}/overview` : "/projects"}
        className="inline-flex items-center gap-1 text-teal-strong hover:underline"
      >
        <ArrowLeft className="size-4 shrink-0" aria-hidden="true" />
        {view?.project.name ?? t.projects.title}
      </Link>
      {handoff.isPending && <Skeleton className="mt-6 h-48" />}
      {handoff.isError && !view && (
        <p role="alert" className="mt-6 text-coral">
          {unknown ? t.handoff.notFound : t.handoff.loadError}
        </p>
      )}
      {view && (
        <>
          <h1 className="mt-4 font-display text-3xl font-semibold tracking-tight">
            {t.handoff.title(t.toolNames[view.to_tool], moved)}
          </h1>
          <ScanProblem scan={scan} />
          <Report view={view} scan={scan} />
        </>
      )}
    </div>
  );
}

/** What there is to say about a chat with the note. */
function received({ tool, got, note }: Arrival): string {
  const name = t.toolNames[tool];
  return got ? t.handoff.received(name, t.handoff.what(got, note)) : t.handoff.noteIsIn(name);
}

function headline(view: HandoffView, sent: Sent | undefined): string {
  const arrival = leading(view.arrivals);
  const tool = t.toolNames[view.to_tool];
  if (arrival) return received(arrival);
  if (sent?.opening) return t.handoff.opening(tool);
  return sent?.app && sent.filled ? t.handoff.pressEnter(tool) : t.handoff.paste(tool);
}

function Report({ view, scan }: { view: HandoffView; scan: ReturnType<typeof useScan> }) {
  const sent = useSent(view.mark);
  const { readers } = useReaders();
  const [showsNote, setShowsNote] = useState(false);
  const arrival = leading(view.arrivals);
  const others = view.arrivals.filter((one) => one !== arrival);
  const unread = view.reads ? undefined : readers.find((one) => one.tool === view.to_tool);

  return (
    <>
      <Card className="mt-6 flex flex-wrap items-start gap-x-6 gap-y-4 px-5 py-4">
        {!scan.failed && <GraceMascot state={arrival?.got ? "idle" : "carrying"} size="card" />}
        <div className="min-w-0 flex-1 basis-64">
          <p role="status" className="text-lg font-medium break-words">
            {headline(view, sent)}
          </p>
          {arrival ? (
            <Outcome view={view} arrival={arrival} />
          ) : (
            <Sending view={view} sent={sent} showNote={() => setShowsNote(true)} />
          )}
        </div>
      </Card>
      {unread && (
        <div className="mt-4">
          <ReaderOffer reader={unread} needed rescan={scan.rescan} />
        </div>
      )}
      {arrival?.got && <Rules all={[...arrival.rules, ...arrival.decisions]} />}
      {others.length > 0 && <Others arrivals={others} />}
      {view.group_id !== null && <Added groupId={view.group_id} />}
      <details
        className="mt-8"
        open={showsNote}
        onToggle={(event) => setShowsNote(event.currentTarget.open)}
      >
        <summary className="cursor-pointer text-teal-strong">{t.handoff.show}</summary>
        <pre className="mt-2 max-h-72 overflow-auto rounded-control border border-line bg-paper p-3 font-mono text-xs whitespace-pre-wrap break-words">
          {view.note}
        </pre>
      </details>
    </>
  );
}

/** What's left for the person to do. Grace never presses Enter for them. */
function stepsFor(tool: string, sent: Sent | undefined, copied: boolean): string[] {
  const { asks, steps } = t.handoff;
  const keys = pasteKeys();
  const first = (sent?.app && asks[sent.app]) || null;
  const rest =
    sent?.app && sent.filled
      ? [copied ? steps.pasteIfEmpty(keys) : steps.copyIfEmpty]
      : [steps.newChat(tool), copied ? steps.paste(keys) : steps.copy];
  return [...(first ? [first] : []), ...rest, steps.send];
}

function Sending({
  view,
  sent,
  showNote,
}: {
  view: HandoffView;
  sent: Sent | undefined;
  showNote: () => void;
}) {
  const queryClient = useQueryClient();
  const tool = t.toolNames[view.to_tool];
  // What the button here did, which is newer than what Continue did.
  const [copiedHere, setCopiedHere] = useState<boolean | null>(null);
  const copied = copiedHere ?? sent?.copied ?? false;
  const copy = async () => {
    const worked = await copyText(view.note);
    setCopiedHere(worked);
    if (!worked) showNote();
  };
  const open = async () => {
    if (sent?.opening) return;
    // It may not be the last thing they copied any more.
    const worked = await copyText(view.note);
    setCopiedHere(null);
    await openApp(queryClient, view.mark, worked);
  };
  const app = sent?.app ? t.handoff.apps[sent.app] : null;
  // Without one, there's nothing to open again.
  const hasApp = !sent || sent.opening || sent.app !== null || sent.problem !== null;

  return (
    <>
      {sent && !sent.opening && (
        <>
          {sent.problem && (
            <p role="alert" className="mt-1 break-words">
              {sent.problem}
            </p>
          )}
          <p className="mt-1 text-muted">
            {[
              app && t.handoff.opened(app, sent.filled),
              !sent.filled && sent.copied && t.handoff.isCopied,
            ]
              .filter(Boolean)
              .join(" ")}
          </p>
        </>
      )}
      {!sent?.opening && (
        <>
          <ol aria-label={t.handoff.next} className="mt-3 list-decimal space-y-1 pl-5">
            {stepsFor(tool, sent, copied).map((step) => (
              <li key={step}>{step}</li>
            ))}
          </ol>
          {!(app && sent?.filled) && (
            <p className="mt-2 font-mono text-xs break-all text-muted">{view.project.path}</p>
          )}
        </>
      )}
      <div className="mt-4 flex flex-wrap items-center gap-2">
        {hasApp && (
          <BusyButton
            variant="secondary"
            busy={sent?.opening ?? false}
            icon={ExternalLink}
            onClick={() => void open()}
          >
            {app ? t.handoff.openAgain(app) : t.handoff.open(tool)}
          </BusyButton>
        )}
        <Button variant="secondary" onClick={() => void copy()}>
          <Copy aria-hidden="true" />
          {t.handoff.copy}
        </Button>
        <span aria-live="polite" className="text-muted">
          {copiedHere !== null && (copiedHere ? t.handoff.copied : t.handoff.copyFailed)}
        </span>
      </div>
      {view.reads && <p className="mt-4 text-muted">{t.handoff.watching}</p>}
    </>
  );
}

/** What didn't arrive, what to do about it, and the line that shows it. */
function Outcome({ view, arrival }: { view: HandoffView; arrival: Arrival }) {
  const tool = t.toolNames[arrival.tool];
  const all = [...arrival.rules, ...arrival.decisions];
  const ids = (some: Arrived[]) => some.map((one) => one.id);
  const lost = all.filter((one) => one.loads && one.status === "lost");
  // They knew that these wouldn't load, so it's no news to them.
  const left = all.filter(
    ({ loads, status }) =>
      !loads && status !== null && status !== "reached" && status !== "not_on_record",
  );
  const cited = { session_ref: arrival.session_ref, line_no: arrival.request_line };

  return (
    <>
      {lost.length > 0 && arrival.elsewhere && (
        <>
          <p className="mt-2">{t.handoff.elsewhere(tool)}</p>
          <p className="font-mono text-xs break-all text-muted">{arrival.elsewhere}</p>
        </>
      )}
      {lost.length > 0 && !arrival.elsewhere && (
        <p className="mt-2 break-words">
          {t.handoff.lost(tool, ids(lost))} {t.handoff.newChat}
        </p>
      )}
      {left.length > 0 && <p className="mt-2 text-muted">{t.handoff.onPurpose(ids(left))}</p>}
      <div className="mt-3 flex flex-wrap items-center gap-x-4 gap-y-2">
        {lost.length > 0 && (
          <Button asChild>
            <Link
              href={continueHref({
                project: view.project.id,
                to: view.to_tool,
                from: view.from_tool,
              })}
            >
              <Forward aria-hidden="true" />
              {t.handoff.again(t.toolNames[view.to_tool])}
            </Link>
          </Button>
        )}
        <Link
          href={lineHref({ ...cited, line_no: cited.line_no ?? arrival.line_no })}
          className="text-teal-strong underline"
        >
          {cited.line_no === null ? t.handoff.noteLine : t.handoff.checkedLine}
        </Link>
      </div>
    </>
  );
}

function Rules({ all }: { all: Arrived[] }) {
  const headingId = useId();
  if (all.length === 0) return null;
  return (
    <section className="mt-8" aria-labelledby={headingId}>
      <h2 id={headingId} className="font-display text-lg font-semibold">
        {t.handoff.rules}
      </h2>
      <ul aria-labelledby={headingId} className="mt-3 space-y-2">
        {all.map((one) => (
          <li key={one.id}>
            <Card className="flex flex-wrap items-start gap-x-4 gap-y-2 px-4 py-3">
              <StatusCube status={one.status ?? "not_checked"} className="w-32 shrink-0" />
              <div className="min-w-0 flex-1 basis-56 break-words">
                <p>
                  <span className="mr-2 font-mono text-xs text-muted">{one.id}</span>
                  {one.text}
                </p>
                {one.why && <p className="mt-1 text-muted">{one.why}</p>}
              </div>
            </Card>
          </li>
        ))}
      </ul>
    </section>
  );
}

function Others({ arrivals }: { arrivals: Arrival[] }) {
  const headingId = useId();
  return (
    <section className="mt-8" aria-labelledby={headingId}>
      <h2 id={headingId} className="font-display text-lg font-semibold">
        {t.handoff.others}
      </h2>
      <ul aria-labelledby={headingId} className="mt-2 space-y-1">
        {arrivals.map((arrival) => (
          <li key={arrival.session_ref} className="break-words">
            <Link href={lineHref(arrival)} className="text-teal-strong underline">
              {received(arrival)}
            </Link>{" "}
            <span className="text-muted">{relativeTime(arrival.at)}</span>
          </li>
        ))}
      </ul>
    </section>
  );
}

/** The rules that Grace put where the other AI loads them, with Undo (R4). */
function Added({ groupId }: { groupId: number }) {
  const headingId = useId();
  const queryClient = useQueryClient();
  const groups = useQuery({ queryKey: ["change-groups"], queryFn: api.changeGroups });
  const group = groups.data?.find((one) => one.id === groupId);
  const undo = useMutation({
    mutationFn: () => api.undoGroup(groupId),
    onSuccess: async () => {
      for (const queryKey of [["change-groups"], ["changes"], ["project"]]) {
        await queryClient.invalidateQueries({ queryKey });
      }
    },
  });
  if (!group) return null;
  return (
    <section className="mt-8" aria-labelledby={headingId}>
      <h2 id={headingId} className="font-display text-lg font-semibold">
        {t.handoff.changed}
      </h2>
      <Card className="mt-2 flex flex-wrap items-center gap-x-4 gap-y-2 px-4 py-3">
        <div className="min-w-0 flex-1 basis-56">
          <p className="break-words">{group.summary}</p>
          {group.changes.map((change) => (
            <p key={change.id} className="font-mono text-xs break-all text-muted">
              {change.path}
            </p>
          ))}
        </div>
        {group.undone_at ? (
          <span className="text-muted">{t.connections.undone}</span>
        ) : (
          <Button
            variant="secondary"
            onClick={() => undo.mutate()}
            disabled={undo.isPending}
            aria-label={t.connections.undoLabel(group.summary)}
          >
            {t.connections.undo}
          </Button>
        )}
        {undo.isError && (
          <p role="alert" className="basis-full text-coral">
            {errorMessage(undo.error, t.connections.undoError)}
          </p>
        )}
      </Card>
    </section>
  );
}
