import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { CloudUpload } from "lucide-react";
import {
  type FormEvent,
  type RefObject,
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { errorMessage } from "../lib/api";
import { copyText } from "../lib/copy";
import { type OllamaNow, outside } from "../lib/outside";
import { t } from "../strings/en";
import { Button } from "./ui/button";
import { Card } from "./ui/card";
import { Skeleton } from "./ui/skeleton";
import { Switch } from "./ui/switch";

const words = t.outside.ollama;
/** A held request waits two minutes, so the question has to come up soon. */
const LOOK_MS = 1_500;
/** Longer than a double-click, and shorter than it takes to read a question. */
const SETTLE_MS = 600;

/**
 * Changes something, and shows how things are afterwards. `done` comes even
 * when what was pressed is gone by then.
 */
function useChange<T>(change: (input: T) => Promise<OllamaNow>, done?: () => void) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async (input: T) => {
      // A look that began before this would show how it was.
      await queryClient.cancelQueries({ queryKey: ["ollama"] });
      return change(input);
    },
    onSuccess: (now) => {
      queryClient.setQueryData(["ollama"], now);
      done?.();
    },
  });
}

/** Ollama through Grace, on Connections (spec §8.7). Off until the person turns it on. */
export function OllamaProxy() {
  const headingId = useId();
  const ollama = useQuery({
    queryKey: ["ollama"],
    queryFn: outside.ollama,
    refetchInterval: ({ state }) => (state.data?.on ? LOOK_MS : false),
  });
  const turn = useChange((on: boolean) => outside.setOllama({ on }));
  const now = ollama.data;
  /** For when the button that was pressed is gone: the keyboard goes on from here. */
  const heading = useRef<HTMLHeadingElement>(null);
  const backToHeading = () => heading.current?.focus();
  // A notification about a question opens this page, and the question is far
  // down. One that comes later doesn't move the page under the person.
  const questions = useRef<HTMLDivElement>(null);
  const opened = useRef(false);
  useEffect(() => {
    if (!now || opened.current) return;
    opened.current = true;
    if (now.waiting.length > 0) questions.current?.scrollIntoView({ block: "center" });
  }, [now]);
  // When an answered question goes, the next one moves into its place. The
  // second press of a double-click would answer that one, unread.
  const moved = useRef(0);
  const before = useRef<string[]>([]);
  useLayoutEffect(() => {
    const waiting = now?.waiting ?? [];
    if (before.current.some((model) => !waiting.includes(model))) moved.current = Date.now();
    before.current = waiting;
  }, [now]);
  return (
    <section className="mt-8" aria-labelledby={headingId}>
      <h2 ref={heading} tabIndex={-1} id={headingId} className="font-display text-lg font-semibold">
        {words.heading}
      </h2>
      <p className="text-muted">{words.help}</p>
      {ollama.isPending && <Skeleton className="mt-3 h-20" />}
      {ollama.isError && !now && (
        <p role="alert" className="mt-2 text-coral">
          {words.loadError}
        </p>
      )}
      <div ref={questions} aria-live="polite">
        {now?.waiting.map((model) => (
          <CloudQuestion key={model} model={model} moved={moved} done={backToHeading} />
        ))}
      </div>
      {now && (
        <Card className="mt-3 space-y-3 px-4 py-3">
          <div className="flex items-center gap-3">
            <Switch
              checked={turn.isPending ? turn.variables : now.on}
              onCheckedChange={(on) => turn.mutate(on)}
              disabled={turn.isPending}
              aria-label={words.toggle}
            />
            <span aria-hidden="true">{words.toggle}</span>
          </div>
          {turn.isError && (
            <p role="alert" className="text-coral">
              {errorMessage(turn.error, words.error)}
            </p>
          )}
          {!now.on && <p className="text-muted">{words.off}</p>}
          {now.on && !now.running && (
            <p role="alert" className="text-coral">{`${words.trouble} ${now.trouble ?? ""}`}</p>
          )}
          {now.running && <Address address={now.address} />}
          <Answers cloud={now.cloud} done={backToHeading} />
          {now.on && <Pages pages={now.pages} />}
        </Card>
      )}
    </section>
  );
}

function Address({ address }: { address: string }) {
  const [copied, setCopied] = useState<boolean | null>(null);
  return (
    <div>
      <p>{words.running}</p>
      <div className="mt-1 flex flex-wrap items-center gap-x-3 gap-y-2">
        <code className="font-mono break-all select-all">{address}</code>
        <Button
          variant="secondary"
          size="sm"
          onClick={() => void copyText(address).then(setCopied)}
        >
          {words.copy}
        </Button>
        <span role="status" className="empty:hidden">
          {copied === null ? null : copied ? words.copied : words.copyFailed}
        </span>
      </div>
      <p className="mt-1 text-sm text-muted">{words.closes}</p>
    </div>
  );
}

/**
 * May a request leave this computer? Keeping it here is the one that stands
 * out: it's what happens anyway when nobody answers.
 */
function CloudQuestion({
  model,
  moved,
  done,
}: {
  model: string;
  /** When the questions last moved up. */
  moved: RefObject<number>;
  done: () => void;
}) {
  const titleId = useId();
  const helpId = useId();
  const answer = useChange((allow: boolean) => outside.answerCloud(model, allow), done);
  const say = (allow: boolean) => {
    if (!answer.isPending && Date.now() - moved.current > SETTLE_MS) answer.mutate(allow);
  };
  return (
    <Card
      role="group"
      aria-labelledby={titleId}
      aria-describedby={helpId}
      className="mt-3 border-amber-strong px-4 py-3"
    >
      <h3 id={titleId} className="flex items-start gap-2 font-medium">
        <CloudUpload className="mt-0.5 size-4 shrink-0 text-amber-strong" aria-hidden="true" />
        <span className="min-w-0 break-words">{words.waiting(model)}</span>
      </h3>
      <p id={helpId} className="mt-1">
        {words.waitingHelp}
      </p>
      <div className="mt-3 flex flex-wrap gap-2">
        <Button onClick={() => say(false)} aria-label={words.keepName(model)}>
          {words.keep}
        </Button>
        <Button variant="secondary" onClick={() => say(true)} aria-label={words.allowName(model)}>
          {words.allow}
        </Button>
      </div>
      {answer.isError && (
        <p role="alert" className="mt-2 text-coral">
          {errorMessage(answer.error, words.error)}
        </p>
      )}
    </Card>
  );
}

/** What the person said before, and a way to take it back. */
function Answers({ cloud, done }: { cloud: Record<string, boolean>; done: () => void }) {
  const headingId = useId();
  const forget = useChange((model: string) => outside.answerCloud(model, null), done);
  const models = Object.entries(cloud);
  if (models.length === 0) return null;
  return (
    <div>
      <h3 id={headingId} className="font-medium">
        {words.answers}
      </h3>
      <ul aria-labelledby={headingId} className="mt-1 space-y-2">
        {models.map(([model, allowed]) => (
          <li key={model} className="flex flex-wrap items-center gap-x-3 gap-y-1">
            <span className="font-mono text-sm break-all">{model}</span>
            <span className="text-muted">{allowed ? words.allowed : words.blocked}</span>
            <Button
              variant="secondary"
              size="sm"
              onClick={() => !forget.isPending && forget.mutate(model)}
              aria-label={words.againName(model)}
            >
              {words.again}
            </Button>
          </li>
        ))}
      </ul>
      {forget.isError && (
        <p role="alert" className="mt-2 text-coral">
          {errorMessage(forget.error, words.error)}
        </p>
      )}
    </div>
  );
}

function Pages({ pages }: { pages: string[] }) {
  const fieldId = useId();
  const [draft, setDraft] = useState("");
  const field = useRef<HTMLInputElement>(null);
  const change = useChange((next: string[]) => outside.setOllama({ pages: next }));
  const add = (event: FormEvent) => {
    event.preventDefault();
    if (!draft.trim() || change.isPending) return;
    change.mutate([...pages, draft.trim()], { onSuccess: () => setDraft("") });
  };
  return (
    <details>
      <summary className="cursor-pointer text-teal-strong">{words.advanced}</summary>
      <p className="mt-1 text-sm text-muted">{words.pagesHelp}</p>
      <ul className="mt-2 space-y-2 empty:hidden">
        {pages.map((page) => (
          <li key={page} className="flex flex-wrap items-center gap-x-3 gap-y-1">
            <span className="font-mono text-sm break-all">{page}</span>
            <Button
              variant="secondary"
              size="sm"
              onClick={() =>
                !change.isPending &&
                change.mutate(
                  pages.filter((other) => other !== page),
                  { onSuccess: () => field.current?.focus() },
                )
              }
              aria-label={words.removeName(page)}
            >
              {words.remove}
            </Button>
          </li>
        ))}
      </ul>
      <form onSubmit={add} className="mt-2 flex flex-wrap items-end gap-2">
        <div className="min-w-0 grow basis-56">
          <label htmlFor={fieldId} className="mb-1 block text-sm font-medium">
            {words.pageLabel}
          </label>
          <input
            ref={field}
            id={fieldId}
            value={draft}
            placeholder={words.pagePlaceholder}
            onChange={(event) => setDraft(event.target.value)}
            className="h-9 w-full rounded-control border border-muted bg-surface px-3 text-ink placeholder:text-muted"
          />
        </div>
        <Button type="submit" variant="secondary">
          {words.add}
        </Button>
      </form>
      {change.isError && (
        <p role="alert" className="mt-2 text-coral">
          {errorMessage(change.error, words.error)}
        </p>
      )}
    </details>
  );
}
