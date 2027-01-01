// @vitest-environment node
import { afterEach, beforeEach, expect, test } from "vitest";
import { API, type SaveRequest } from "../lib/contract.ts";
import { startStandIn, summary } from "../stand-in/server.ts";

const ORIGIN = `chrome-extension://${"a".repeat(32)}`;
const OTHER = `chrome-extension://${"b".repeat(32)}`;
const chat: SaveRequest = {
  site: "claude",
  chat_id: "abc",
  url: "https://claude.ai/chat/abc",
  title: "Spring menu",
  project_id: 1,
  messages: [{ role: "user", text: "Hi" }],
};

let grace: Awaited<ReturnType<typeof startStandIn>>;
beforeEach(async () => {
  grace = await startStandIn(0);
});
afterEach(() => grace.close());

function send(method: string, path: string, body?: unknown, headers: Record<string, string> = {}) {
  return fetch(`${grace.url}${API}${path}`, {
    method,
    headers: { Origin: ORIGIN, "Content-Type": "application/json", ...headers },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
}

async function pair() {
  const reply = await send("POST", "/pair", { code: grace.showCode() });
  const { token } = (await reply.json()) as { token: string };
  return { Authorization: `Bearer ${token}` };
}

test("a code pairs one browser, once", async () => {
  const code = grace.showCode();
  expect((await send("POST", "/pair", { code })).status).toBe(200);
  expect((await send("POST", "/pair", { code })).status).toBe(400);
});

test("five wrong codes end the right one", async () => {
  const code = grace.showCode();
  const wrong = code === "000000" ? "000001" : "000000";
  for (let i = 0; i < 5; i++)
    expect((await send("POST", "/pair", { code: wrong })).status).toBe(400);
  expect((await send("POST", "/pair", { code })).status).toBe(400);
});

test("a website is refused, and so is another extension with the token", async () => {
  const auth = await pair();
  for (const origin of ["https://chatgpt.com", "null", OTHER]) {
    expect((await send("GET", "/projects", undefined, { ...auth, Origin: origin })).status).toBe(
      403,
    );
  }
});

test("nothing but pairing is answered without the token", async () => {
  await pair();
  expect((await send("GET", "/projects")).status).toBe(401);
  expect((await send("POST", "/chats", chat)).status).toBe(401);
});

test("a pack is made for one project and one AI", async () => {
  const auth = await pair();
  const { projects } = (await (await send("GET", "/projects", undefined, auth)).json()) as {
    projects: { id: number; name: string }[];
  };
  const reply = await send("POST", "/packs", { project_id: projects[0]?.id, for: "gemini" }, auth);
  expect(((await reply.json()) as { text: string }).text).toContain(projects[0]?.name);
  expect((await send("POST", "/packs", { project_id: 99, for: "gemini" }, auth)).status).toBe(404);
});

test("each save is kept beside the last, and undo takes back only that one", async () => {
  const auth = await pair();
  await send("POST", "/chats", chat, auth);
  const second = await send("POST", "/chats", { ...chat, title: "Later" }, auth);
  expect(second.status).toBe(201);
  const { id } = (await second.json()) as { id: string };
  expect((await send("DELETE", `/chats/${id}`, undefined, auth)).status).toBe(204);
  expect([...grace.chats.values()]).toEqual([chat]);
});

test("a chat of the wrong shape is refused", async () => {
  const auth = await pair();
  const wrong = { ...chat, messages: [{ role: "system", text: "Hi" }] };
  expect((await send("POST", "/chats", wrong, auth)).status).toBe(400);
});

test("unpairing ends the token", async () => {
  const auth = await pair();
  expect((await send("DELETE", "/pair", undefined, auth)).status).toBe(204);
  expect((await send("GET", "/projects", undefined, auth)).status).toBe(401);
});

test("the second project has a long pack, with an end to look for", async () => {
  const auth = await pair();
  const reply = await send("POST", "/packs", { project_id: 2, for: "claude" }, auth);
  const { text } = (await reply.json()) as { text: string };
  expect(text.length).toBeGreaterThan(5000);
  expect(text).toMatch(/This is the last line\.$/);
});

test("says what was saved, in a few words per message", () => {
  const long = { role: "assistant" as const, text: `Soup\n${"x".repeat(200)}` };
  expect(summary({ ...chat, messages: [...chat.messages, long] })).toBe(
    [
      "Saved “Spring menu” from claude: 2 messages",
      "  1. user, 2 characters: Hi",
      `  2. assistant, 205 characters: Soup ${"x".repeat(55)}…`,
    ].join("\n"),
  );
});
