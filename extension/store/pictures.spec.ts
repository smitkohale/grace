// The store's pictures. The popup is the real one, working on a made-up chat
// page that looks like no one's site, with a stand-in for Grace.
import { mkdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import type { BrowserContext, Page } from "@playwright/test";
import { CHATS, expect, pair, test } from "../e2e/browser.ts";

const OUT = join(import.meta.dirname, "../../docs/store/pictures");
const GRACE = readFileSync(
  join(import.meta.dirname, "../../assets/brand/mascot/renders/grace-512.webp"),
).toString("base64");

/** In the words and the order of a real pack (crates/grace-core/src/pack.rs). */
const PACK = `Please help me with my project Maple & Moss. This is what you need to know. Grace, an app on my computer, put it together on 2026-12-17 12:00 UTC.

## About me
I run a small plant shop.
I like short answers.

## Rules to follow
- [R1] Prices are in euros.
- [R2] Never promise a delivery date.

## Decisions already made
- [D1] The spring sale starts on 1 March. (2026-12-01)

## Where I left off
In progress: “Write the sale page”. To do: “Pick the photos”.`;

const TALK = `
  <div class="me" data-testid="user-message"><p>Write a headline for our spring sale.</p></div>
  <div class="ai font-claude-response"><p>“Spring is here: bring some green home.”</p></div>
  <div class="me" data-testid="user-message"><p>Shorter, please.</p></div>
  <div class="ai font-claude-response"><p>“Bring spring home.”</p></div>`;

const chatPage = (talk: string) => `<!doctype html>
<html lang="en"><head><meta charset="utf-8"><title>Spring sale</title><style>
  body { zoom: 2; margin: 0; height: 620px; display: flex; flex-direction: column;
    background: #fff; color: #35312e; font: 15px/1.5 Inter, system-ui, sans-serif; }
  header { padding: 12px 24px; border-bottom: 1px solid #ddd5cd; color: #6f665f; font-weight: 600; }
  main { flex: 1; display: flex; flex-direction: column; gap: 14px; padding: 22px 24px; }
  p { margin: 0; }
  .me { align-self: flex-end; padding: 8px 14px; border-radius: 8px; background: #efe7df; }
  .ai { align-self: flex-start; }
  [data-box] { min-height: 44px; margin: 0 24px 24px; padding: 10px 14px;
    border: 1px solid #b3a9a1; border-radius: 8px; font-size: 13px; white-space: pre-wrap; outline: 0; }
</style></head><body>
  <header>An example chat</header><main>${talk}</main>
  <div data-testid="chat-input" contenteditable="true" data-box></div>
</body></html>`;

async function openChat(context: BrowserContext, talk: string): Promise<Page> {
  await context.route(`${new URL(CHATS.claude).origin}/**`, (route) =>
    route.fulfill({ contentType: "text/html", body: chatPage(talk) }),
  );
  await context.route("http://127.0.0.1:24723/**/packs", (route) =>
    route.fulfill({ json: { text: PACK } }),
  );
  const chat = await context.newPage();
  await chat.setViewportSize({ width: 1520, height: 1240 });
  await chat.goto(CHATS.claude);
  return chat;
}

async function draw(context: BrowserContext, file: string, size: [number, number], html: string) {
  const page = await context.newPage();
  await page.setViewportSize({ width: size[0], height: size[1] });
  await page.setContent(`<style>
    * { box-sizing: border-box; margin: 0; }
    body { overflow: hidden; width: 100vw; height: 100vh; position: relative; color: #fff;
      background: #137879; font-family: Inter, system-ui, sans-serif; }
    img { position: absolute; }
  </style>${html}`);
  await page.evaluate(() => Promise.all([...document.images].map((image) => image.decode())));
  mkdirSync(OUT, { recursive: true });
  await page.screenshot({ path: join(OUT, file) });
  await page.close();
}

const inline = (png: Buffer) => `data:image/png;base64,${png.toString("base64")}`;

async function picture(
  context: BrowserContext,
  file: string,
  words: string,
  chat: Page,
  popup: Page,
) {
  await popup.setViewportSize({ width: 640, height: 1400 });
  // The picture shows it larger than life, so it's drawn larger too.
  await popup.evaluate(() => {
    document.documentElement.style.zoom = "2";
    (document.activeElement as HTMLElement | null)?.blur();
  });
  const front = inline(await popup.locator("body").screenshot());
  const back = inline(await chat.screenshot());
  await draw(
    context,
    file,
    [1280, 800],
    `<h1 style="position:absolute;left:48px;top:48px;width:700px;font-size:42px;line-height:1.2">${words}</h1>
     <img src="${back}" style="left:48px;top:184px;width:760px;border-radius:8px">
     <img src="${front}" style="right:48px;top:48px;width:400px;border-radius:8px;box-shadow:0 12px 40px #0008">`,
  );
}

test("1: add project info", async ({ context, grace, popupFor }) => {
  const chat = await openChat(context, "");
  const popup = await popupFor(chat);
  await pair(popup, grace);
  await popup.getByRole("button", { name: "Add my project info" }).press("Enter");
  await expect(popup.getByRole("status")).toContainText("send it yourself");
  await expect(chat.locator("[data-box]")).toContainText("Pick the photos");
  await picture(context, "1-insert.png", "Start a chat with your project info in it", chat, popup);
});

test("2: see what goes in", async ({ context, grace, popupFor }) => {
  const chat = await openChat(context, "");
  const popup = await popupFor(chat);
  await pair(popup, grace);
  await popup.getByRole("button", { name: "See what goes in" }).press("Enter");
  await expect(popup.getByRole("region", { name: "See what goes in" })).toBeVisible();
  await picture(context, "2-look.png", "See what goes in before it does", chat, popup);
});

test("3: save a chat", async ({ context, grace, popupFor }) => {
  const chat = await openChat(context, TALK);
  const popup = await popupFor(chat);
  await pair(popup, grace);
  await popup.getByRole("button", { name: "Save this chat" }).press("Enter");
  await expect(popup.getByRole("status")).toContainText("Saved 4 messages");
  await picture(context, "3-save.png", "Save a chat to your own computer", chat, popup);
});

test("4: pair", async ({ context, popupFor }) => {
  const chat = await openChat(context, TALK);
  const popup = await popupFor(chat);
  await popup.getByLabel("Code from Grace").fill("123456");
  await picture(context, "4-pair.png", "Know what it reads before you say yes", chat, popup);
});

// The store says to keep words out of these two, and to fill them.
const tile = (height: number, left: string) =>
  `<div style="position:absolute;inset:0;background:radial-gradient(circle at 50% 45%,#55c9cd 0,#137879 75%)"></div>
   <img src="data:image/webp;base64,${GRACE}" style="height:${height}px;${left};top:50%;transform:translate(-50%,-50%)">`;

test("the two tiles", async ({ context }) => {
  await draw(context, "tile-440x280.png", [440, 280], tile(250, "left:50%"));
  await draw(context, "marquee-1400x560.png", [1400, 560], tile(500, "left:50%"));
});

test("each picture has the size the store asks for", () => {
  const sizes: Record<string, [number, number]> = {
    "1-insert.png": [1280, 800],
    "2-look.png": [1280, 800],
    "3-save.png": [1280, 800],
    "4-pair.png": [1280, 800],
    "tile-440x280.png": [440, 280],
    "marquee-1400x560.png": [1400, 560],
  };
  for (const [file, size] of Object.entries(sizes)) {
    const png = readFileSync(join(OUT, file));
    expect([png.readUInt32BE(16), png.readUInt32BE(20)], file).toEqual(size);
  }
});
