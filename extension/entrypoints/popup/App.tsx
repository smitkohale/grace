import { useCallback, useEffect, useRef, useState } from "react";
import face from "../../../assets/brand/mascot/renders/grace-128.webp";
import type { Project, SiteId } from "../../lib/contract.ts";
import { type connect, GraceError } from "../../lib/grace.ts";
import type { Insertion, Reading } from "../../lib/page.ts";
import {
  maybeSaved,
  pageProblems,
  SITE_NAMES,
  strings,
  tooOld,
  troubles,
} from "../../lib/strings.ts";

export interface OpenTab {
  id: number;
  site: SiteId;
}

/** What the popup remembers: its pairing, and the last project (null: none). */
export interface Kept {
  token?: string;
  project?: number | null;
}

/** Everything outside the popup: Grace, the browser and the page. */
export interface Outside {
  pair(code: string): Promise<string>;
  connect(token: string): ReturnType<typeof connect>;
  recall(): Promise<Kept>;
  remember(more: Kept): Promise<void>;
  forget(): Promise<void>;
  /** The open tab, if it's one of the three sites. */
  openTab(): Promise<OpenTab | null>;
  insert(tab: OpenTab, text: string): Promise<Insertion | { problem: "no-page" }>;
  read(tab: OpenTab): Promise<Reading | { problem: "no-page" }>;
  copy(text: string): Promise<void>;
}

interface Note {
  words: string;
  bad?: boolean;
  /** One thing to do about it. */
  action?: { label: string; run: () => void };
}

function explain(err: unknown): string {
  return troubles[err instanceof GraceError ? err.kind : "failed"];
}

const isUnpaired = (err: unknown) => err instanceof GraceError && err.kind === "unpaired";

function NoteBox({ note }: { note: Note | null }) {
  // Both regions are always there, so screen readers notice what's put in them.
  const body = note && (
    <>
      <p>{note.words}</p>
      {note.action && (
        <button type="button" className="other" onClick={note.action.run}>
          {note.action.label}
        </button>
      )}
    </>
  );
  return (
    <>
      <div role="status">{!note?.bad && body}</div>
      {note?.bad && (
        <div role="alert" className="bad">
          {body}
        </div>
      )}
    </>
  );
}

function PairForm({ outside, onPaired }: { outside: Outside; onPaired: (token: string) => void }) {
  const [code, setCode] = useState("");
  const [note, setNote] = useState<Note | null>(null);
  const busy = useRef(false);
  const input = useRef<HTMLInputElement>(null);
  useEffect(() => input.current?.focus(), []);

  async function submit() {
    if (busy.current) return;
    const digits = code.replace(/\D/g, "");
    if (digits.length !== 6) return setNote({ words: strings.sixDigits, bad: true });
    busy.current = true;
    setNote({ words: strings.wait });
    try {
      const token = await outside.pair(digits);
      await outside.remember({ token });
      onPaired(token);
    } catch (err) {
      const old = err instanceof GraceError && err.kind === "gone";
      setNote({ words: old ? tooOld : explain(err), bad: true });
    } finally {
      busy.current = false;
    }
  }

  return (
    <form
      onSubmit={(event) => {
        event.preventDefault();
        submit();
      }}
    >
      <h2>{strings.pairTitle}</h2>
      <section id="about" aria-labelledby="about-title" className="about">
        <h3 id="about-title">{strings.aboutTitle}</h3>
        <p>{strings.aboutSave}</p>
        <p>{strings.aboutInsert}</p>
        <p>{strings.aboutWhen}</p>
      </section>
      <p>{strings.pairHow}</p>
      <label htmlFor="code">{strings.code}</label>
      <input
        id="code"
        ref={input}
        inputMode="numeric"
        autoComplete="off"
        value={code}
        onChange={(event) => setCode(event.target.value)}
      />
      <button type="submit" className="main" aria-describedby="about">
        {strings.pair}
      </button>
      <NoteBox note={note} />
    </form>
  );
}

interface ActionsProps {
  outside: Outside;
  grace: ReturnType<typeof connect>;
  tab: OpenTab;
  projects: Project[];
  first: number | null;
  onUnpaired: () => void;
}

function Actions({ outside, grace, tab, projects, first, onUnpaired }: ActionsProps) {
  const [projectId, setProjectId] = useState(first);
  const [pack, setPack] = useState<string | null>(null);
  const [shown, setShown] = useState(false);
  const [note, setNote] = useState<Note | null>(null);
  const busy = useRef(false);
  const [waiting, setWaiting] = useState(false);
  const site = SITE_NAMES[tab.site];
  const project = projects.find((one) => one.id === projectId);

  /** Runs one thing at a time, and explains what goes wrong. */
  async function run(work: () => Promise<Note | null>) {
    if (busy.current) return;
    busy.current = true;
    setWaiting(true);
    setNote({ words: strings.wait });
    try {
      setNote(await work());
    } catch (err) {
      if (isUnpaired(err)) onUnpaired();
      else setNote({ words: explain(err), bad: true });
    } finally {
      busy.current = false;
      setWaiting(false);
    }
  }

  async function getPack(id: number): Promise<string> {
    const text = pack ?? (await grace.pack(id, tab.site));
    setPack(text);
    return text;
  }

  const choose = (id: number | null) =>
    run(async () => {
      setProjectId(id);
      setPack(null);
      setShown(false);
      await outside.remember({ project: id });
      return null;
    });

  const look = (id: number) =>
    run(async () => {
      if (!shown) await getPack(id);
      setShown(!shown);
      return null;
    });

  const copy = (text: string) =>
    run(async () => {
      try {
        await outside.copy(text);
        return { words: strings.copied };
      } catch {
        return { words: strings.copyFailed, bad: true };
      }
    });

  const insert = (id: number) =>
    run(async () => {
      const text = await getPack(id);
      const result = await outside.insert(tab, text);
      if ("done" in result) return { words: strings.inserted };
      return {
        words: pageProblems[result.problem](site),
        bad: true,
        action: { label: strings.copy, run: () => copy(text) },
      };
    });

  const save = () =>
    run(async () => {
      const result = await outside.read(tab);
      if ("problem" in result) return { words: pageProblems[result.problem](site), bad: true };
      let id: string;
      try {
        id = await grace.save(result.chat, projectId);
      } catch (err) {
        if (err instanceof GraceError && err.kind === "timeout")
          return { words: maybeSaved, bad: true };
        throw err;
      }
      const undo = () =>
        run(async () => {
          try {
            await grace.undoSave(id);
          } catch (err) {
            if (isUnpaired(err)) throw err;
            return { words: explain(err), bad: true, action: { label: strings.undo, run: undo } };
          }
          return { words: strings.undone };
        });
      return {
        words: strings.saved(result.chat.messages.length, project?.name ?? strings.name),
        action: { label: strings.undo, run: undo },
      };
    });

  return (
    <>
      <label htmlFor="project">{strings.project}</label>
      <select
        id="project"
        aria-disabled={waiting}
        value={projectId ?? ""}
        onChange={(event) => choose(event.target.value ? Number(event.target.value) : null)}
      >
        {projects.map((one) => (
          <option key={one.id} value={one.id}>
            {one.name}
          </option>
        ))}
        <option value="">{strings.noProject}</option>
      </select>
      {project ? (
        <>
          <button
            type="button"
            aria-disabled={waiting}
            className="main"
            onClick={() => insert(project.id)}
          >
            {strings.insert}
          </button>
          <button
            type="button"
            aria-disabled={waiting}
            className="quiet"
            aria-expanded={shown}
            onClick={() => look(project.id)}
          >
            {shown ? strings.hide : strings.look}
          </button>
          {shown && (
            // Focusable, so the keyboard can scroll it.
            // biome-ignore lint/a11y/noNoninteractiveTabindex: a region that scrolls
            <section aria-label={strings.look} className="pack" tabIndex={0}>
              {pack}
            </section>
          )}
        </>
      ) : (
        <p>{projects.length ? strings.pickProject : strings.noProjects}</p>
      )}
      <button type="button" aria-disabled={waiting} className="other" onClick={save}>
        {strings.save}
      </button>
      <NoteBox note={note} />
    </>
  );
}

type View =
  | { at: "loading" }
  | { at: "pairing"; note?: string }
  | { at: "trouble"; words: string }
  | { at: "elsewhere" }
  | {
      at: "ready";
      grace: ReturnType<typeof connect>;
      tab: OpenTab;
      projects: Project[];
      first: number | null;
    };

export function App({ outside }: { outside: Outside }) {
  const [view, setView] = useState<View>({ at: "loading" });

  const forget = useCallback(
    async (note?: string) => {
      await outside.forget();
      setView({ at: "pairing", note });
    },
    [outside],
  );

  const load = useCallback(async () => {
    const kept = await outside.recall();
    if (!kept.token) return setView({ at: "pairing" });
    const tab = await outside.openTab();
    if (!tab) return setView({ at: "elsewhere" });
    const grace = outside.connect(kept.token);
    try {
      const projects = await grace.projects();
      const last = kept.project === null || projects.some((one) => one.id === kept.project);
      const first = last ? (kept.project ?? null) : (projects[0]?.id ?? null);
      setView({ at: "ready", grace, tab, projects, first });
    } catch (err) {
      if (isUnpaired(err)) return forget(troubles.unpaired);
      const old = err instanceof GraceError && err.kind === "gone";
      setView({ at: "trouble", words: old ? tooOld : explain(err) });
    }
  }, [outside, forget]);

  useEffect(() => {
    load();
  }, [load]);

  async function unpair() {
    const { token } = await outside.recall();
    try {
      if (token) await outside.connect(token).unpair();
      await forget();
    } catch (err) {
      await forget(isUnpaired(err) ? undefined : strings.unpairedHereOnly);
    }
  }

  return (
    <>
      <header>
        <img src={face} alt="" width="40" height="40" />
        <h1>{strings.name}</h1>
      </header>
      <main>
        {view.at === "loading" && <p>{strings.wait}</p>}
        {view.at === "pairing" && (
          <>
            {view.note && <NoteBox note={{ words: view.note, bad: true }} />}
            <PairForm outside={outside} onPaired={load} />
          </>
        )}
        {view.at === "elsewhere" && <p>{strings.elsewhere}</p>}
        {view.at === "trouble" && (
          <NoteBox
            note={{
              words: view.words,
              bad: true,
              action: { label: strings.tryAgain, run: load },
            }}
          />
        )}
        {view.at === "ready" && (
          <Actions
            outside={outside}
            grace={view.grace}
            tab={view.tab}
            projects={view.projects}
            first={view.first}
            onUnpaired={() => forget(troubles.unpaired)}
          />
        )}
      </main>
      {view.at !== "pairing" && view.at !== "loading" && (
        <footer>
          <button type="button" className="quiet" onClick={unpair}>
            {strings.unpair}
          </button>
        </footer>
      )}
    </>
  );
}
