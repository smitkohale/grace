// Requests to Grace on this computer. Every answer is checked before use:
// another program could be listening at her address.
import {
  API,
  type Chat,
  GRACE,
  type PackReply,
  type PackRequest,
  type PairReply,
  type PairRequest,
  type Project,
  type ProjectsReply,
  type SaveReply,
  type SaveRequest,
  type SiteId,
} from "./contract.ts";

export type Trouble =
  | "unreachable"
  | "timeout"
  | "not-grace"
  | "bad-code"
  | "unpaired"
  | "refused"
  | "gone"
  | "too-big"
  | "failed";

export class GraceError extends Error {
  kind: Trouble;
  constructor(kind: Trouble) {
    super(kind);
    this.kind = kind;
  }
}

const BY_STATUS: Record<number, Trouble> = {
  401: "unpaired",
  403: "refused",
  404: "gone",
  413: "too-big",
};

interface Call {
  method: "GET" | "POST" | "DELETE";
  path: string;
  body?: unknown;
  token?: string;
  base: string;
  patience: number;
}

async function call({ method, path, body, token, base, patience }: Call): Promise<unknown> {
  const headers: Record<string, string> = {};
  if (token !== undefined) headers.Authorization = `Bearer ${token}`;
  if (body !== undefined) headers["Content-Type"] = "application/json";
  let status: number;
  let text: string;
  try {
    const reply = await fetch(`${base}${API}${path}`, {
      method,
      headers,
      body: body === undefined ? undefined : JSON.stringify(body),
      credentials: "omit",
      cache: "no-store",
      redirect: "error",
      signal: AbortSignal.timeout(patience),
    });
    status = reply.status;
    text = await reply.text();
  } catch (err) {
    const late = err instanceof DOMException && err.name === "TimeoutError";
    throw new GraceError(late ? "timeout" : "unreachable");
  }
  if (status < 200 || status > 299) {
    if (status === 400 && path === "/pair") throw new GraceError("bad-code");
    throw new GraceError(BY_STATUS[status] ?? "failed");
  }
  if (status === 204) return undefined;
  try {
    return JSON.parse(text);
  } catch {
    throw new GraceError("not-grace");
  }
}

/** The answer, if it has the shape the contract gives it. */
function checked<T>(answer: unknown, fits: (answer: T) => boolean): T {
  if (typeof answer === "object" && answer !== null && fits(answer as T)) return answer as T;
  throw new GraceError("not-grace");
}

function isProject(project: Project | null): boolean {
  return Number.isInteger(project?.id) && typeof project?.name === "string";
}

const PATIENCE = 15_000;

/** Trades the code that Grace shows for a token. */
export async function pair(code: string, base = GRACE, patience = PATIENCE): Promise<string> {
  const body: PairRequest = { code };
  const answer = await call({ method: "POST", path: "/pair", body, base, patience });
  return checked<PairReply>(answer, (a) => typeof a.token === "string" && a.token !== "").token;
}

export function connect(token: string, base = GRACE, patience = PATIENCE) {
  const ask = (method: Call["method"], path: string, body?: unknown) =>
    call({ method, path, body, token, base, patience });
  return {
    async projects(): Promise<Project[]> {
      const answer = await ask("GET", "/projects");
      return checked<ProjectsReply>(
        answer,
        (a) => Array.isArray(a.projects) && a.projects.every(isProject),
      ).projects;
    },
    async pack(project: number, site: SiteId): Promise<string> {
      const body: PackRequest = { project_id: project, for: site };
      const answer = await ask("POST", "/packs", body);
      return checked<PackReply>(answer, (a) => typeof a.text === "string").text;
    },
    /** Saves the chat, and returns what undoSave needs. */
    async save(chat: Chat, project: number | null): Promise<string> {
      const body: SaveRequest = { ...chat, project_id: project };
      const answer = await ask("POST", "/chats", body);
      return checked<SaveReply>(answer, (a) => typeof a.id === "string").id;
    },
    async undoSave(id: string): Promise<void> {
      try {
        await ask("DELETE", `/chats/${encodeURIComponent(id)}`);
      } catch (err) {
        // Already removed, in Grace: that's what was asked.
        if (!(err instanceof GraceError && err.kind === "gone")) throw err;
      }
    },
    async unpair(): Promise<void> {
      await ask("DELETE", "/pair");
    },
  };
}
