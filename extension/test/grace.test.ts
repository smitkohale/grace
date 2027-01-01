// @vitest-environment node
import { createServer, type Server } from "node:http";
import type { AddressInfo } from "node:net";
import { afterEach, beforeEach, expect, test } from "vitest";
import type { Chat } from "../lib/contract.ts";
import { connect, pair } from "../lib/grace.ts";
import { startStandIn } from "../stand-in/server.ts";

const chat: Chat = {
  site: "claude",
  chat_id: "abc",
  url: "https://claude.ai/chat/abc",
  title: "Spring menu",
  messages: [{ role: "user", text: "Hi" }],
};

let standIn: Awaited<ReturnType<typeof startStandIn>>;
let other: Server | undefined;
const fetchAsIs = globalThis.fetch;
beforeEach(async () => {
  standIn = await startStandIn(0);
  // Chromium adds the Origin itself, and none to a GET.
  globalThis.fetch = (url, options) => {
    const headers = new Headers(options?.headers);
    if (options?.method !== "GET") headers.set("Origin", `chrome-extension://${"a".repeat(32)}`);
    return fetchAsIs(url, { ...options, headers });
  };
});
afterEach(async () => {
  globalThis.fetch = fetchAsIs;
  await standIn.close();
  other?.closeAllConnections();
  other?.close();
  other = undefined;
});

/** Something that isn't Grace, or is in trouble, and always answers the same. */
async function answering(status: number, body: string): Promise<string> {
  const server = createServer((_, response) => response.writeHead(status).end(body));
  other = server;
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  return `http://127.0.0.1:${(server.address() as AddressInfo).port}`;
}

async function paired() {
  return connect(await pair(standIn.showCode(), standIn.url), standIn.url);
}

test("pairs, lists projects and gets a pack", async () => {
  const grace = await paired();
  expect(await grace.projects()).toEqual(standIn.projects);
  expect(await grace.pack(1, "claude")).toContain("Maple & Moss");
});

test("saves a chat, then takes it back", async () => {
  const grace = await paired();
  const id = await grace.save(chat, 2);
  expect([...standIn.chats.values()]).toEqual([{ ...chat, project_id: 2 }]);
  await grace.undoSave(id);
  expect(standIn.chats.size).toBe(0);
  // Someone may have removed it in Grace already.
  await grace.undoSave(id);
});

test("unpairing ends the pairing in Grace too", async () => {
  const grace = await paired();
  await grace.unpair();
  await expect(grace.projects()).rejects.toMatchObject({ kind: "unpaired" });
});

test("a wrong code says so", async () => {
  await expect(pair("000000", standIn.url)).rejects.toMatchObject({ kind: "bad-code" });
});

test("a project that's gone says so", async () => {
  const grace = await paired();
  await expect(grace.pack(99, "claude")).rejects.toMatchObject({ kind: "gone" });
});

test("Grace not running says so", async () => {
  const url = standIn.url;
  await standIn.close();
  await expect(connect("t", url).projects()).rejects.toMatchObject({ kind: "unreachable" });
  standIn = await startStandIn(0);
});

test.each([
  [403, "refused"],
  [413, "too-big"],
  [500, "failed"],
])("status %i is %s", async (status, kind) => {
  const url = await answering(status, "{}");
  await expect(connect("t", url).save(chat, null)).rejects.toMatchObject({ kind });
});

test.each(["<h1>Another program</h1>", "null", '{"projects":[{"id":"1","name":"x"}]}'])(
  "an answer that isn't Grace's is not used: %s",
  async (body) => {
    const url = await answering(200, body);
    await expect(connect("t", url).projects()).rejects.toMatchObject({ kind: "not-grace" });
  },
);

test("gives up when no answer comes", async () => {
  const server = createServer(() => {});
  other = server;
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  const url = `http://127.0.0.1:${(server.address() as AddressInfo).port}`;
  await expect(connect("t", url, 50).projects()).rejects.toMatchObject({ kind: "timeout" });
});
