// A stand-in for Grace's local API, until the Rust side exists. It follows the
// contract in docs/plans/m6-extension.md, holds made-up data, and keeps
// everything in memory. It shows what you save, and forgets it when it stops.
//
//   pnpm -C extension stand-in     listens where Grace would, and shows a code
import { randomBytes, randomInt } from "node:crypto";
import { createServer, type IncomingMessage } from "node:http";
import type { AddressInfo } from "node:net";
import { pathToFileURL } from "node:url";
import { API, type PackRequest, type Project, type SaveRequest } from "../lib/contract.ts";

const SITES = ["chatgpt", "claude", "gemini"];
const CODE_LASTS = 5 * 60_000;
const MAX_BODY = 10 * 1024 * 1024;

class Refusal extends Error {
  status: number;
  constructor(status: number, message: string) {
    super(message);
    this.status = status;
  }
}

/** What a pack looks like, more or less. Grace writes the real one. */
function packText(project: Project, site: string): string {
  // The second project's is long, to try that on a real site.
  const more = Array.from(
    { length: 80 },
    (_, i) =>
      `- R${i + 3}: Made-up rule ${i + 3}, only here to make this context long enough to try.`,
  );
  return [
    `Context for ${project.name}, from Grace (for ${site})`,
    "",
    "Rules:",
    "- R1: Use pnpm, never npm.",
    "- R2: Prices are in <b>euros</b> & include tax.",
    ...(project.id === 2 ? more : []),
    "",
    "Where I left off: the spring menu page. Next: add a price to every item.",
    ...(project.id === 2 ? ["", "This is the last line."] : []),
  ].join("\n");
}

/** What was saved, for the person trying the extension. */
export function summary(chat: SaveRequest): string {
  const messages = chat.messages.map(({ role, text }, index) => {
    const start = text.replace(/\s+/g, " ");
    const shown = start.length > 60 ? `${start.slice(0, 60)}…` : start;
    return `  ${index + 1}. ${role}, ${text.length} characters: ${shown}`;
  });
  return [`Saved “${chat.title}” from ${chat.site}: ${messages.length} messages`, ...messages].join(
    "\n",
  );
}

function isText(value: unknown): value is string {
  return typeof value === "string";
}

function isSave(body: unknown): body is SaveRequest {
  const chat = body as SaveRequest | null;
  return (
    typeof chat === "object" &&
    chat !== null &&
    SITES.includes(chat.site) &&
    (chat.chat_id === null || isText(chat.chat_id)) &&
    isText(chat.url) &&
    !/[?#]/.test(chat.url) &&
    isText(chat.title) &&
    (chat.project_id === null || Number.isInteger(chat.project_id)) &&
    Array.isArray(chat.messages) &&
    chat.messages.length > 0 &&
    chat.messages.every((m) => ["user", "assistant"].includes(m?.role) && isText(m?.text))
  );
}

async function readJson(request: IncomingMessage): Promise<unknown> {
  const parts: Buffer[] = [];
  let size = 0;
  for await (const part of request) {
    size += part.length;
    if (size > MAX_BODY) throw new Refusal(413, "That chat is too big for Grace.");
    parts.push(part);
  }
  try {
    return JSON.parse(Buffer.concat(parts).toString("utf8"));
  } catch {
    throw new Refusal(400, "That isn't JSON.");
  }
}

export async function startStandIn(port: number, onSave?: (chat: SaveRequest) => void) {
  const projects: Project[] = [
    { id: 1, name: "Maple & Moss" },
    { id: 2, name: "Harbour Notes" },
  ];
  const chats = new Map<string, SaveRequest>();
  const paired = new Map<string, string>(); // token -> origin
  let code: { digits: string; until: number; tries: number } | null = null;
  let saves = 0;

  async function answer(request: IncomingMessage): Promise<[number, unknown?]> {
    const own = `127.0.0.1:${(server.address() as AddressInfo).port}`;
    if (request.headers.host !== own) throw new Refusal(403, "Grace only answers 127.0.0.1.");
    const origin = request.headers.origin;
    // Chromium sends no Origin with an extension's GET.
    if (origin !== undefined && !/^chrome-extension:\/\/[a-p]{32}$/.test(origin))
      throw new Refusal(403, "This page isn't allowed to talk to Grace.");

    const path = request.url ?? "";
    if (!path.startsWith(`${API}/`)) throw new Refusal(404, "Not found.");
    const route = `${request.method} ${path.slice(API.length)}`;

    if (route === "POST /pair") {
      const given = ((await readJson(request)) as { code?: unknown } | null)?.code;
      const live = code && code.until > Date.now() ? code : null;
      if (!live || !origin || given !== live.digits) {
        if (live && ++live.tries >= 5) code = null;
        throw new Refusal(400, "That code is wrong or has expired.");
      }
      code = null;
      const token = randomBytes(32).toString("hex");
      paired.set(token, origin);
      return [200, { token }];
    }

    const token = request.headers.authorization?.replace(/^Bearer /, "") ?? "";
    const pairedOrigin = paired.get(token);
    if (!pairedOrigin) throw new Refusal(401, "This browser isn't paired with Grace.");
    if (origin !== undefined && origin !== pairedOrigin)
      throw new Refusal(403, "This extension isn't the one that was paired.");

    const known = (id: number | null) => projects.find((project) => project.id === id);
    if (route === "DELETE /pair") {
      paired.delete(token);
      return [204];
    }
    if (route === "GET /projects") return [200, { projects }];
    if (route === "POST /packs") {
      const wanted = (await readJson(request)) as PackRequest | null;
      if (!wanted || !SITES.includes(wanted.for)) throw new Refusal(400, "For which AI?");
      const project = known(wanted.project_id);
      if (!project) throw new Refusal(404, "Not found.");
      return [200, { text: packText(project, wanted.for) }];
    }
    if (route === "POST /chats") {
      const chat = await readJson(request);
      if (!isSave(chat)) throw new Refusal(400, "That isn't a chat.");
      if (chat.project_id !== null && !known(chat.project_id)) throw new Refusal(404, "Not found.");
      const id = `save-${++saves}`;
      chats.set(id, chat);
      onSave?.(chat);
      return [201, { id }];
    }
    const save = /^DELETE \/chats\/([\w-]+)$/.exec(route)?.[1];
    if (save && chats.delete(save)) return [204];
    throw new Refusal(404, "Not found.");
  }

  const server = createServer(async (request, response) => {
    const [status, body] = await answer(request).catch((err: unknown): [number, unknown] => [
      err instanceof Refusal ? err.status : 500,
      { error: err instanceof Error ? err.message : String(err) },
    ]);
    response.writeHead(status, { "Content-Type": "application/json", "Cache-Control": "no-store" });
    response.end(body === undefined ? undefined : JSON.stringify(body));
  });
  await new Promise<void>((resolve, reject) => {
    server.once("error", reject);
    server.listen(port, "127.0.0.1", resolve);
  });

  return {
    url: `http://127.0.0.1:${(server.address() as AddressInfo).port}`,
    projects,
    chats,
    /** What the person would see on Connections. */
    showCode(): string {
      const digits = String(randomInt(1_000_000)).padStart(6, "0");
      code = { digits, until: Date.now() + CODE_LASTS, tries: 0 };
      return digits;
    },
    close(): Promise<void> {
      server.closeAllConnections();
      return new Promise((resolve) => server.close(() => resolve()));
    },
  };
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const grace = await startStandIn(24723, (chat) => console.log(summary(chat)));
  console.log(`A stand-in for Grace listens on ${grace.url}.`);
  const show = () => console.log(`Pairing code, good for five minutes: ${grace.showCode()}`);
  show();
  setInterval(show, CODE_LASTS);
}
