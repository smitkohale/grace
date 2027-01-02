import { readdirSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";
import type { Page } from "@playwright/test";
import { contrastProblems } from "../../ui/e2e/contrast.ts";
import type { SiteId } from "../lib/contract.ts";
import { startStandIn } from "../stand-in/server.ts";
import { BUILT, CHATS, expect, pair, test } from "./browser.ts";

const sent = (page: Page) => page.evaluate(() => (window as unknown as { sent: string[] }).sent);

for (const site of Object.keys(CHATS) as SiteId[]) {
  test(`${site}: adds project info without sending, and saves the chat`, async ({
    context,
    grace,
    popupFor,
  }) => {
    const chat = await context.newPage();
    await chat.goto(CHATS[site]);
    const box = chat.locator("[data-box]");
    await box.click();
    await chat.keyboard.type("My question");
    const popup = await popupFor(chat);
    await pair(popup, grace);

    await popup.getByRole("button", { name: "See what goes in" }).press("Enter");
    const shown = await popup.getByRole("region", { name: "See what goes in" }).innerText();
    expect(shown).toContain(`for ${site}`);
    await popup.getByRole("button", { name: "Add my project info" }).press("Enter");
    await expect(popup.getByRole("status")).toContainText("send it yourself");

    const lines = (text: string) => text.split("\n").filter((line) => line.trim());
    expect(lines(await box.innerText())).toEqual(["My question", ...lines(shown)]);
    // The text stays text.
    await expect(box.locator("b")).toHaveCount(0);
    expect(await sent(chat)).toEqual([]);

    // Only the context goes: what was typed just before it stays.
    await chat.keyboard.press("Control+z");
    expect((await box.innerText()).trim()).toBe("My question");

    await popup.getByRole("button", { name: "Save this chat" }).press("Enter");
    await expect(popup.getByRole("status")).toContainText("messages to Maple & Moss");
    const [saved] = [...grace.chats.values()];
    expect(saved).toMatchObject({ site, url: CHATS[site], title: "Spring menu", project_id: 1 });
    expect(saved?.messages[0]).toMatchObject({ role: "user" });
    expect(saved?.messages[0]?.text).toMatch(/^Write a menu\.\n+Keep it short\.$/);
    expect(saved?.messages.some((message) => message.role === "assistant")).toBe(true);
    expect(JSON.stringify(saved)).not.toMatch(/Copy|Good response|said|Thinking|My question/);

    await popup.getByRole("button", { name: "Undo" }).press("Enter");
    await expect(popup.getByRole("status")).toContainText("took that save back");
    expect(grace.chats.size).toBe(0);
    expect(await sent(chat)).toEqual([]);
  });
}

test("a long pack goes in whole", async ({ context, grace, popupFor }) => {
  const chat = await context.newPage();
  await chat.goto(CHATS.claude);
  const popup = await popupFor(chat);
  await pair(popup, grace);
  await popup.getByLabel("Project").selectOption("Harbour Notes");
  await popup.getByRole("button", { name: "Add my project info" }).press("Enter");
  await expect(popup.getByRole("status")).toContainText("send it yourself");
  await expect(chat.locator("[data-box]")).toContainText("This is the last line.");
  expect(await sent(chat)).toEqual([]);
});

test("stays paired, and keeps its token from scripts in the page", async ({
  context,
  grace,
  popupFor,
}) => {
  const chat = await context.newPage();
  await chat.goto(CHATS.claude);
  await pair(await popupFor(chat), grace);
  const popup = await popupFor(chat);
  await popup.getByRole("button", { name: "Save this chat" }).press("Enter");
  await expect(popup.getByRole("status")).toContainText("Saved 4 messages");

  const inPage = await popup.evaluate(async () => {
    // biome-ignore lint/suspicious/noExplicitAny: the extension's own API
    const { chrome } = globalThis as any;
    const [tab] = await chrome.tabs.query({ url: "https://claude.ai/*" });
    const [answer] = await chrome.scripting.executeScript({
      target: { tabId: tab.id },
      func: () =>
        // biome-ignore lint/suspicious/noExplicitAny: the extension's own API
        (globalThis as any).chrome.storage.local.get().then(
          () => "readable",
          () => "refused",
        ),
    });
    return answer.result;
  });
  expect(inPage).toBe("refused");

  await popup.getByRole("button", { name: "Unpair this browser" }).press("Enter");
  await expect(popup.getByLabel("Code from Grace")).toBeFocused();
});

test("says so when a page isn't recognised, and when Grace isn't open", async ({
  context,
  grace,
  popupFor,
}) => {
  const chat = await context.newPage();
  await chat.goto(CHATS.gemini);
  const popup = await popupFor(chat);
  await pair(popup, grace);
  await chat.evaluate(() => {
    document.body.innerHTML = "<main>A new look</main>";
  });
  await popup.getByRole("button", { name: "Save this chat" }).press("Enter");
  await expect(popup.getByRole("alert")).toContainText("I don't recognise this page");
  await popup.getByRole("button", { name: "Add my project info" }).press("Enter");
  await expect(popup.getByRole("alert")).toContainText("I can't find the chat box");
  expect(grace.chats.size).toBe(0);

  await grace.close();
  const again = await popupFor(chat);
  await expect(again.getByRole("alert")).toContainText("Open the Grace app");
  const restarted = await startStandIn(24723);
  await again.getByRole("button", { name: "Try again" }).press("Enter");
  // A Grace that lost the pairing asks for it again.
  await expect(again.getByRole("alert")).toContainText("Pair it again");
  await restarted.close();
});

test("when the site throws the text out, offers to copy it", async ({
  context,
  grace,
  popupFor,
}) => {
  const chat = await context.newPage();
  await chat.goto(CHATS.chatgpt);
  await chat.evaluate(() => {
    const box = document.querySelector("[data-box]");
    box?.addEventListener("input", () => box.replaceChildren());
  });
  const popup = await popupFor(chat);
  await pair(popup, grace);
  await popup.getByRole("button", { name: "Add my project info" }).press("Enter");
  await expect(popup.getByRole("alert")).toContainText("didn't go in properly");
  await expect(popup.getByRole("button", { name: "Copy it instead" })).toBeVisible();
});

test("does nothing on other sites", async ({ context, grace, popupFor }) => {
  await context.route("https://example.com/**", (route) => route.fulfill({ body: "Hello" }));
  const other = await context.newPage();
  await other.goto("https://example.com/");
  const popup = await popupFor(other);
  await popup.getByLabel("Code from Grace").fill(grace.showCode());
  await popup.getByRole("button", { name: "Agree and pair" }).press("Enter");
  await expect(popup.getByText("Open a chat on ChatGPT, Claude or Gemini")).toBeVisible();
  await expect(popup.getByRole("button", { name: "Save this chat" })).toHaveCount(0);
});

test("asks for these permissions and no more, and talks only to Grace", async ({
  context,
  popupFor,
}) => {
  const manifest = JSON.parse(readFileSync(join(BUILT, "manifest.json"), "utf8"));
  expect(manifest.permissions).toEqual(["activeTab", "scripting", "storage"]);
  expect(manifest.host_permissions).toEqual(["http://127.0.0.1:24723/*"]);
  for (const part of [
    "background",
    "content_scripts",
    "externally_connectable",
    "optional_host_permissions",
    "optional_permissions",
    "web_accessible_resources",
  ])
    expect(manifest[part], part).toBeUndefined();

  const popup = await popupFor(await context.newPage());
  for (const address of ["https://chatgpt.com/", "http://127.0.0.1:24724/"]) {
    const reached = await popup.evaluate(
      (url) =>
        fetch(url).then(
          () => true,
          () => false,
        ),
      address,
    );
    expect(reached, address).toBe(false);
  }
});

test("reaches the tab where its button was pressed, and no other", async ({
  context,
  grace,
  popupFor,
}) => {
  const other = await context.newPage();
  await other.goto(CHATS.gemini);
  const chat = await context.newPage();
  await chat.goto(CHATS.claude);
  const popup = await popupFor(chat);
  await pair(popup, grace);
  const reached = await popup.evaluate(async () => {
    // biome-ignore lint/suspicious/noExplicitAny: the extension's own API
    const { chrome } = globalThis as any;
    const tabs: { id: number; active: boolean; url?: string }[] = await chrome.tabs.query({});
    const pages = tabs.filter((tab) => !tab.url?.startsWith("chrome-extension:"));
    return Promise.all(
      pages.map(async (tab) => {
        const ran = chrome.scripting.executeScript({ target: { tabId: tab.id }, func: () => 1 });
        return [
          tab.active,
          tab.url ?? null,
          await ran.then(
            () => true,
            () => false,
          ),
        ];
      }),
    );
  });
  expect(reached).toContainEqual([true, CHATS.claude, true]);
  expect(reached.filter(([, , ran]) => ran)).toHaveLength(1);
  expect(reached.filter(([, url]) => url)).toHaveLength(1);
});

test("fits a narrow popup and is easy to read, in light and dark", async ({
  context,
  grace,
  popupFor,
}, info) => {
  const chat = await context.newPage();
  await chat.goto(CHATS.claude);
  const popup = await popupFor(chat);
  await popup.setViewportSize({ width: 320, height: 560 });
  const fits = () =>
    popup.evaluate(
      () => document.documentElement.scrollWidth <= document.documentElement.clientWidth,
    );
  // Chrome's popups are at most 600 pixels high, and the yes has to be in sight.
  expect(await popup.evaluate(() => document.documentElement.offsetHeight)).toBeLessThan(600);
  for (const colorScheme of ["light", "dark"] as const) {
    await popup.emulateMedia({ colorScheme });
    expect(await fits()).toBe(true);
    expect(await popup.evaluate(contrastProblems)).toEqual([]);
    await popup.screenshot({ path: info.outputPath(`pair-${colorScheme}.png`) });
  }
  await pair(popup, grace);
  await popup.getByRole("button", { name: "See what goes in" }).press("Enter");
  await expect(popup.getByRole("region", { name: "See what goes in" })).toBeVisible();
  await popup.getByRole("button", { name: "Save this chat" }).press("Enter");
  await expect(popup.getByRole("status")).toContainText("Saved");
  for (const colorScheme of ["light", "dark"] as const) {
    await popup.emulateMedia({ colorScheme });
    expect(await fits()).toBe(true);
    expect(await popup.evaluate(contrastProblems)).toEqual([]);
    await popup.screenshot({ path: info.outputPath(`main-${colorScheme}.png`) });
  }
});

test("stays small", () => {
  const files = readdirSync(BUILT, { recursive: true, encoding: "utf8" });
  const size = files.reduce((sum, file) => sum + statSync(join(BUILT, file)).size, 0);
  expect(size).toBeLessThan(400 * 1024);
});
