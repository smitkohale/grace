import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { SendHorizontal, Square, X } from "lucide-react";
import {
  type FormEvent,
  type KeyboardEvent,
  type ReactNode,
  useEffect,
  useId,
  useRef,
  useState,
} from "react";
import { Link, useRoute } from "wouter";
import {
  type Ais,
  api,
  type ChatChange,
  type ChatMessage,
  errorMessage,
  type Found,
  type ProjectSummary,
} from "../lib/api";
import { ASK_BUTTON, justOpened, useAskDrawer } from "../lib/askDrawer";
import { lineHref } from "../lib/links";
import { relativeTime } from "../lib/time";
import { GraceGlyph } from "../mascot/GraceGlyph";
import { t } from "../strings/en";
import { BusyButton } from "./ui/busy-button";
import { Button } from "./ui/button";

const CHAT = ["chat"];
const FIELD = "min-w-0 rounded-control border border-muted bg-surface px-2 py-1.5 text-ink";

/** Ask Grace, on the right of every screen (DESIGN §3). */
export function AskDrawer() {
  const { open } = useAskDrawer();
  return open ? <Drawer /> : null;
}

function Drawer() {
  const headingId = useId();
  const { setOpen } = useAskDrawer();
  const queryClient = useQueryClient();
  const chat = useQuery({
    queryKey: CHAT,
    queryFn: api.chat,
    refetchInterval: ({ state }) =>
      state.data?.messages.some((message) => message.state === "sent") ? 400 : false,
  });
  const projects = useQuery({ queryKey: ["projects"], queryFn: api.projects });
  const messages = chat.data?.messages ?? [];
  const end = useRef<HTMLDivElement>(null);
  const last = messages[messages.length - 1];
  // The question asked just now, so only its preview takes the keyboard.
  const [asked, setAsked] = useState<number | null>(null);

  // biome-ignore lint/correctness/useExhaustiveDependencies: each new part of the answer scrolls into view.
  useEffect(() => {
    end.current?.scrollIntoView?.({ block: "end" });
  }, [last?.id, last?.state, last?.answer]);

  const close = () => {
    setOpen(false);
    document.getElementById(ASK_BUTTON)?.focus();
  };
  const update = (message: ChatMessage) =>
    queryClient.setQueryData<{ messages: ChatMessage[] }>(CHAT, (old) => {
      const others = old?.messages.filter((one) => one.id !== message.id) ?? [];
      return { messages: [...others, message].sort((a, b) => a.id - b.id) };
    });

  return (
    <aside
      aria-labelledby={headingId}
      onKeyDown={(event) => {
        if (event.key === "Escape") close();
      }}
      className="fixed inset-y-0 right-0 z-20 flex w-full max-w-md flex-col border-l border-line bg-paper shadow-lg xl:sticky xl:top-0 xl:h-screen xl:w-md xl:shrink-0 xl:shadow-none"
    >
      <header className="flex items-center gap-2 border-b border-line bg-surface px-4 py-3">
        <GraceGlyph size={28} />
        <h2 id={headingId} className="flex-1 font-display text-lg font-semibold">
          {t.chat.heading}
        </h2>
        <Button variant="ghost" size="sm" aria-label={t.chat.close} onClick={close}>
          <X aria-hidden="true" />
        </Button>
      </header>
      <div className="flex-1 space-y-6 overflow-y-auto px-4 py-4">
        {chat.isError && (
          <p role="alert" className="text-coral">
            {t.chat.loadError}
          </p>
        )}
        {chat.isSuccess && messages.length === 0 && <Empty />}
        {messages.map((message) => (
          <Exchange
            key={message.id}
            message={message}
            projects={projects.data ?? []}
            justAsked={message.id === asked}
            onUpdate={update}
          />
        ))}
        {messages.length > 0 && <Clear />}
        <div ref={end} />
      </div>
      <p role="status" className="sr-only">
        {last?.state === "sent" && t.chat.writing}
        {last?.state === "answered" && t.chat.ready}
        {last?.state === "ready" && t.chat.unsent}
        {last?.state === "failed" && last.trouble}
        {last?.state === "found" && (last.notes.length ? t.chat.looked : t.chat.nothing)}
      </p>
      <Ask
        projects={projects.data ?? []}
        onAsked={(message) => {
          setAsked(message.id);
          update(message);
        }}
      />
    </aside>
  );
}

function Empty() {
  const { setDraft } = useAskDrawer();
  return (
    <div className="text-muted">
      <p>{t.chat.empty}</p>
      <ul className="mt-3 flex flex-wrap gap-2">
        {t.chat.examples.map((example) => (
          <li key={example}>
            <Button
              variant="secondary"
              size="sm"
              onClick={() => {
                setDraft(example);
                document.getElementById(QUESTION)?.focus();
              }}
            >
              {example.trim()}
            </Button>
          </li>
        ))}
      </ul>
    </div>
  );
}

const QUESTION = "ask-grace-question";

/** The question, where to look, and who answers. */
function Ask({
  projects,
  onAsked,
}: {
  projects: ProjectSummary[];
  onAsked: (message: ChatMessage) => void;
}) {
  const { draft, setDraft } = useAskDrawer();
  const queryClient = useQueryClient();
  const [, params] = useRoute("/projects/:id/*?");
  const here = params ? Number(params.id) : null;
  const [about, setAbout] = useState(here);
  // On another project's page, she looks there.
  useEffect(() => setAbout(here), [here]);
  const field = useRef<HTMLTextAreaElement>(null);
  useEffect(() => {
    if (justOpened()) field.current?.focus();
  }, []);

  const ask = useMutation({
    mutationFn: () => api.askGrace(draft, about),
    onSuccess: (message) => {
      setDraft("");
      onAsked(message);
      if (message.changes.some((change) => change.done)) void refreshTasks(queryClient);
    },
  });
  const submit = (event?: FormEvent) => {
    event?.preventDefault();
    if (draft.trim() && !ask.isPending) ask.mutate();
  };
  return (
    <form onSubmit={submit} className="border-t border-line bg-surface px-4 py-3">
      <div className="flex gap-2">
        <label className="min-w-0 flex-1 text-sm text-muted">
          {t.chat.about}
          <select
            className={`${FIELD} mt-1 w-full`}
            value={about ?? ""}
            onChange={(event) => setAbout(event.target.value ? Number(event.target.value) : null)}
          >
            <option value="">{t.chat.everywhere}</option>
            {projects.map((project) => (
              <option key={project.id} value={project.id}>
                {project.name}
              </option>
            ))}
          </select>
        </label>
        <ModelPicker />
      </div>
      <label htmlFor={QUESTION} className="sr-only">
        {t.chat.question}
      </label>
      <div className="mt-2 flex items-end gap-2">
        <textarea
          id={QUESTION}
          ref={field}
          rows={2}
          maxLength={2000}
          className={`${FIELD} flex-1 resize-none`}
          placeholder={t.chat.placeholder}
          value={draft}
          onChange={(event) => setDraft(event.target.value)}
          onKeyDown={(event) => {
            // Enter asks, Shift+Enter starts a new line. While an input method
            // is composing a word, Enter only picks it.
            if (event.key === "Enter" && !event.shiftKey && !event.nativeEvent.isComposing) {
              event.preventDefault();
              submit();
            }
          }}
        />
        <BusyButton type="submit" busy={ask.isPending} icon={SendHorizontal}>
          {t.chat.ask}
        </BusyButton>
      </div>
      {ask.isError && (
        <p role="alert" className="mt-2 text-coral">
          {errorMessage(ask.error, t.chat.error)}
        </p>
      )}
      <p className="mt-2 text-xs text-muted">{t.chat.kept}</p>
    </form>
  );
}

/** Each AI as one choice: a model Ollama has, or a cloud one that's set up. */
export function choices(ais: Ais): { value: string; label: string; cloud: boolean }[] {
  const local = (ais.ollama ?? []).map((model) => ({
    value: `ollama/${model.id}`,
    label: model.cloud ? t.chat.cloud("Ollama", model.id) : t.chat.here(model.id),
    cloud: model.cloud,
  }));
  const saved = ais.set_up.find((ai) => ai.kind === "ollama");
  // It stays in the list while Ollama isn't running.
  if (saved && !local.some((choice) => choice.value === `ollama/${saved.model}`)) {
    local.push({ value: `ollama/${saved.model}`, label: t.chat.here(saved.model), cloud: false });
  }
  const cloud = ais.set_up
    .filter((ai) => ai.kind !== "ollama")
    .map((ai) => ({ value: ai.id, label: t.chat.cloud(ai.name, ai.model), cloud: true }));
  return [...local, ...cloud];
}

function ModelPicker() {
  const queryClient = useQueryClient();
  const ais = useQuery({ queryKey: ["ais"], queryFn: api.ais });
  const choose = useMutation({
    mutationFn: (value: string) =>
      value.startsWith("ollama/")
        ? api.saveAi("ollama", { model: value.slice("ollama/".length) })
        : api.pickAi(value || null),
    onSuccess: (next) => queryClient.setQueryData(["ais"], next),
  });
  const list = ais.data ? choices(ais.data) : [];
  const chosen = ais.data?.set_up.find((ai) => ai.id === ais.data?.chosen);
  const now = chosen?.kind === "ollama" ? `ollama/${chosen.model}` : (chosen?.id ?? "");
  return (
    <div className="min-w-0 flex-1 text-sm text-muted">
      <label>
        {t.chat.model}
        <select
          className={`${FIELD} mt-1 w-full`}
          value={choose.isPending ? choose.variables : now}
          onChange={(event) => choose.mutate(event.target.value)}
        >
          <option value="">{t.chat.noAi}</option>
          {list.map(({ value, label }) => (
            <option key={value} value={value}>
              {label}
            </option>
          ))}
        </select>
      </label>
      {list.some((choice) => choice.cloud) && <p className="mt-1 text-xs">{t.ais.cloudMeans}</p>}
      {ais.isSuccess && list.length === 0 && (
        <Link
          href="/connections"
          className="mt-1 inline-block text-teal-strong underline underline-offset-4"
        >
          {t.chat.setUp}
        </Link>
      )}
      {choose.isError && (
        <p role="alert" className="text-coral">
          {errorMessage(choose.error, t.chat.error)}
        </p>
      )}
    </div>
  );
}

type QueryClient = ReturnType<typeof useQueryClient>;

/** Tasks show on Home and on project pages. */
async function refreshTasks(queryClient: QueryClient) {
  for (const queryKey of [["home"], ["project"]]) {
    await queryClient.invalidateQueries({ queryKey });
  }
}

/** One question and what came of it. */
function Exchange({
  message,
  projects,
  justAsked,
  onUpdate,
}: {
  message: ChatMessage;
  projects: ProjectSummary[];
  justAsked: boolean;
  onUpdate: (message: ChatMessage) => void;
}) {
  // The button that was pressed goes away, so the keyboard goes back to the
  // question.
  const onSuccess = (next: ChatMessage) => {
    onUpdate(next);
    document.getElementById(QUESTION)?.focus();
  };
  const stop = useMutation({ mutationFn: () => api.stopAnswer(message.id), onSuccess });
  const send = useMutation({ mutationFn: () => api.sendQuestion(message.id), onSuccess });
  const answering = message.state === "sent";
  const failed = stop.error ?? send.error;
  return (
    <article className="space-y-3">
      <div>
        <h3 className="text-sm font-medium text-muted">{t.chat.you}</h3>
        <p className="break-words whitespace-pre-wrap">{message.question}</p>
      </div>
      <div className="space-y-3 rounded-card border border-line bg-surface px-4 py-3">
        <h3 className="sr-only">{t.chat.grace}</h3>
        {message.answer && (
          <p className="break-words whitespace-pre-wrap">
            <WithSources message={message} projects={projects} />
          </p>
        )}
        {message.answer && !message.by_grace && (
          <p className="text-sm text-muted">
            <span className="mr-2 inline-block rounded-control border border-line px-2 py-0.5 font-medium">
              {t.chat.opinion}
            </span>
            {message.model && t.chat.from(message.model)}
          </p>
        )}
        {answering && (
          <div className="flex items-center justify-between gap-3">
            <p className="text-sm text-muted">
              {message.answer ? t.chat.writing : t.chat.waiting(message.model ?? t.chat.anAi)}
            </p>
            <BusyButton
              variant="secondary"
              size="sm"
              icon={Square}
              busy={stop.isPending}
              onClick={() => stop.mutate()}
            >
              {t.chat.stop}
            </BusyButton>
          </div>
        )}
        {message.state === "answered" &&
          message.answer &&
          !message.by_grace &&
          (message.cut || !message.cited.length) && (
            <p className="text-sm text-muted">{message.cut ? t.chat.cut : t.chat.noSource}</p>
          )}
        {message.trouble && <p className="text-coral">{message.trouble}</p>}
        {message.state === "ready" && message.preview && (
          <Preview
            message={message}
            justAsked={justAsked}
            busy={send.isPending || stop.isPending}
            onSend={() => send.mutate()}
            onCancel={() => stop.mutate()}
          />
        )}
        {failed && (
          <p role="alert" className="text-coral">
            {errorMessage(failed, t.chat.error)}
          </p>
        )}
        {message.changes.map((change, at) => (
          <ProposedChange
            // biome-ignore lint/suspicious/noArrayIndexKey: a message's changes never move.
            key={at}
            change={change}
            set={(done) => api.setChatChange(message.id, at, done)}
            onUpdate={onUpdate}
          />
        ))}
        {!message.by_grace && <WhatIFound message={message} projects={projects} />}
      </div>
    </article>
  );
}

/** Where a note opens. */
export function sourceHref(note: Found, projects: ProjectSummary[]): string | null {
  if (note.session_ref !== null) {
    return note.line_no === null
      ? `/sessions/${note.session_ref}`
      : lineHref({ session_ref: note.session_ref, line_no: note.line_no });
  }
  if (note.kind === "problem") return `/problems/${note.id}`;
  const project = projects.find((one) => one.path === note.project_path);
  if (!project) return null;
  return note.kind === "task" ? `/projects/${project.id}/tasks` : `/projects/${project.id}`;
}

/** The answer as plain text. Only the number of a real note becomes a link. */
function WithSources({ message, projects }: { message: ChatMessage; projects: ProjectSummary[] }) {
  const parts: ReactNode[] = [];
  let from = 0;
  const text = message.answer ?? "";
  for (const match of text.matchAll(/\d{1,2}/g)) {
    const before = text.slice(0, match.index);
    // Inside "[2]" or "[1, 2]", and not in "[see 2]".
    const inside =
      /\[(?:\d{1,2}\s?,\s?)*$/.test(before) &&
      /^(?:\s?,\s?\d{1,2})*\]/.test(text.slice(match.index + match[0].length));
    const note = inside ? message.notes[Number(match[0]) - 1] : undefined;
    const href = note && sourceHref(note, projects);
    if (!href) continue;
    parts.push(
      text.slice(from, match.index),
      <Link
        key={match.index}
        href={href}
        aria-label={t.chat.source(Number(match[0]))}
        className="px-0.5 text-teal-strong underline underline-offset-4"
      >
        {match[0]}
      </Link>,
    );
    from = match.index + match[0].length;
  }
  return [...parts, text.slice(from)];
}

function WhatIFound({ message, projects }: { message: ChatMessage; projects: ProjectSummary[] }) {
  if (message.notes.length === 0) return <p className="text-muted">{t.chat.nothing}</p>;
  return (
    <section>
      <h4 className="font-medium">{t.chat.found}</h4>
      <ol className="mt-2 space-y-3">
        {message.notes.map((note, at) => {
          const href = sourceHref(note, projects);
          const kind = t.chat.kind[note.kind](note.tool ? t.toolNames[note.tool] : t.chat.anAi);
          const id = note.kind === "rule" ? ` ${note.id}` : "";
          return (
            // biome-ignore lint/suspicious/noArrayIndexKey: a note's place is its number.
            <li key={at} className="text-sm">
              <div className="flex items-baseline justify-between gap-3">
                <p className="min-w-0 text-muted">
                  [{at + 1}] {kind}
                  {id} · {note.project_name}
                  {note.at && ` · ${relativeTime(note.at)}`}
                </p>
                {href && (
                  <Link
                    href={href}
                    aria-label={`${t.chat.open}: ${t.chat.source(at + 1)}`}
                    className="shrink-0 text-teal-strong underline underline-offset-4"
                  >
                    {t.chat.open}
                  </Link>
                )}
              </div>
              <p className="line-clamp-3 break-words">{note.text}</p>
            </li>
          );
        })}
      </ol>
    </section>
  );
}

/** What leaves this computer, before it does. The keyboard goes to its heading
 * and not to Send, so a second Enter sends nothing unseen. */
function Preview({
  message,
  justAsked,
  busy,
  onSend,
  onCancel,
}: {
  message: ChatMessage;
  justAsked: boolean;
  busy: boolean;
  onSend: () => void;
  onCancel: () => void;
}) {
  const preview = message.preview;
  const heading = useRef<HTMLHeadingElement>(null);
  useEffect(() => {
    if (justAsked) heading.current?.focus();
  }, [justAsked]);
  if (!preview) return null;
  return (
    <section className="space-y-2 rounded-card border border-amber-strong px-3 py-3">
      <h4 ref={heading} tabIndex={-1} className="font-medium">
        {t.chat.going(preview.to)}
      </h4>
      <p className="text-sm">{t.chat.what(preview.notes, preview.earlier, preview.hidden)}</p>
      {preview.note && <p className="text-sm">{preview.note}</p>}
      <details className="text-sm">
        <summary className="cursor-pointer text-teal-strong underline-offset-4 hover:underline">
          {t.chat.seeAll}
        </summary>
        <p className="mt-2 break-all text-muted">{t.chat.exactly(preview.address)}</p>
        {/* A text field, so the keyboard can reach it, scroll it and copy from it. */}
        <textarea
          readOnly
          rows={12}
          aria-label={t.chat.seeAll}
          className="mt-1 w-full resize-y rounded-control border border-muted bg-paper p-2 font-mono text-xs"
          value={preview.body}
        />
      </details>
      <div className="flex gap-2">
        <button
          type="button"
          aria-busy={busy}
          onClick={() => !busy && onSend()}
          className="h-9 rounded-control bg-teal px-4 font-medium text-on-accent hover:brightness-95"
        >
          {t.chat.send}
        </button>
        <Button variant="secondary" onClick={() => !busy && onCancel()}>
          {t.chat.cancel}
        </Button>
      </div>
    </section>
  );
}

/** A change an AI proposes, or Grace made when asked to. */
function ProposedChange({
  change,
  set,
  onUpdate,
}: {
  change: ChatChange;
  set: (done: boolean) => Promise<ChatMessage>;
  onUpdate: (message: ChatMessage) => void;
}) {
  const queryClient = useQueryClient();
  const apply = useMutation({
    mutationFn: set,
    onSuccess: async (message) => {
      onUpdate(message);
      await refreshTasks(queryClient);
    },
  });
  const label = {
    add: () => t.chat.change.add(change.text, change.project_name),
    finish: () => t.chat.change.finish(change.text, change.project_name),
    reword: () => t.chat.change.reword(change.text, change.from ?? ""),
  }[change.kind]();
  const press = () => !apply.isPending && apply.mutate(!change.done);
  return (
    <div>
      {change.done ? (
        <div className="flex items-center justify-between gap-3">
          <p className="min-w-0 break-words">
            {t.chat.changed[change.kind]}: “{change.text}”
          </p>
          <BusyButton variant="secondary" size="sm" busy={apply.isPending} onClick={press}>
            {t.chat.undo}
          </BusyButton>
        </div>
      ) : (
        <BusyButton
          variant="secondary"
          className="h-auto w-full justify-start py-2 text-left whitespace-normal"
          busy={apply.isPending}
          onClick={press}
        >
          {label}
        </BusyButton>
      )}
      {apply.isError && (
        <p role="alert" className="mt-1 text-coral">
          {errorMessage(apply.error, t.chat.error)}
        </p>
      )}
    </div>
  );
}

function Clear() {
  const queryClient = useQueryClient();
  const [sure, setSure] = useState(false);
  const clear = useMutation({
    mutationFn: api.clearChat,
    onSuccess: (empty) => queryClient.setQueryData(CHAT, empty),
  });
  if (!sure) {
    return (
      <Button variant="link" size="sm" className="px-0" onClick={() => setSure(true)}>
        {t.chat.clear}
      </Button>
    );
  }
  const stay = (event: KeyboardEvent) => {
    if (event.key === "Escape") {
      event.stopPropagation();
      setSure(false);
    }
  };
  return (
    <fieldset className="flex flex-wrap items-center gap-2" onKeyDown={stay}>
      <legend className="float-left mr-2">{t.chat.clearSure}</legend>
      <BusyButton
        variant="secondary"
        size="sm"
        busy={clear.isPending}
        onClick={() => clear.mutate()}
      >
        {t.chat.clearYes}
      </BusyButton>
      <Button variant="ghost" size="sm" onClick={() => setSure(false)}>
        {t.chat.clearNo}
      </Button>
      {clear.isError && (
        <p role="alert" className="text-coral">
          {t.chat.error}
        </p>
      )}
    </fieldset>
  );
}
