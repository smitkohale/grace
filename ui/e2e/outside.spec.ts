import { createServer, type Server } from "node:http";
import { type APIRequestContext, expect, type Page, test } from "@playwright/test";
import { contrastProblems } from "./contrast";
import { open } from "./open";

// M6's screens, end to end: say who you are, take a project to a web chat, let
// an app reach a stand-in Ollama through Grace, see what its model didn't get,
// delete that chat, and pair a browser. No AI is involved, and nothing leaves
// this computer. Runs last (see playwright.config.ts): it uses the addresses
// that apps and the browser extension know Grace by.

const auth = { Authorization: "Bearer e2e-token" };
const PROXY = "http://127.0.0.1:11435";
const EXTENSION = "http://127.0.0.1:24723/api/extension/v1";
const ORIGIN = `chrome-extension://${"abcdefghijklmnop".repeat(2)}`;
const RULE = "Use pnpm, never npm.";

/** The models that got a chat, as the stand-in saw them. */
const asked: string[] = [];
let ollama: Server;
let project: number;

test.describe.configure({ mode: "serial" });

test.beforeAll(async ({ request }) => {
  ollama = createServer((got, reply) => {
    let body = "";
    got.on("data", (part) => {
      body += part;
    });
    got.on("end", () => {
      const remote = body.includes("big:cloud") ? { remote_host: "https://ollama.com:443" } : {};
      if (got.url === "/api/show") {
        reply.end(JSON.stringify({ ...remote, parameters: "num_ctx 2048" }));
      } else if (got.url === "/api/chat") {
        asked.push(JSON.parse(body).model);
        reply.end(JSON.stringify({ message: { role: "assistant", content: "Fine." }, done: true }));
      } else {
        reply.end(JSON.stringify({ models: [] }));
      }
    });
  });
  await new Promise<void>((ready) => ollama.listen(4330, "127.0.0.1", ready));
  await request.put("/api/config", { headers: auth, data: { onboarding_done: true } });
  const projects = (await (await request.get("/api/projects", { headers: auth })).json()) as {
    id: number;
    name: string;
  }[];
  project = projects.find((one) => one.name === "Maple & Moss")?.id ?? 0;
  expect(project).toBeGreaterThan(0);
});

test.afterAll(async ({ request }) => {
  await request.put("/api/ollama", { headers: auth, data: { on: false } });
  await request.put("/api/profile", { headers: auth, data: { text: "" } });
  await new Promise((closed) => ollama.close(closed));
});

/** Both themes have enough contrast, and nothing is cut off at 320 px. */
async function looksRight(page: Page) {
  const was = page.viewportSize();
  for (const colorScheme of ["light", "dark"] as const) {
    await page.emulateMedia({ colorScheme });
    expect(await page.evaluate(contrastProblems), colorScheme).toEqual([]);
  }
  await page.setViewportSize({ width: 320, height: 640 });
  const sideways = () =>
    page.evaluate(
      () => document.documentElement.scrollWidth - document.documentElement.clientWidth,
    );
  expect(await sideways(), "pixels it scrolls sideways at 320 px").toBe(0);
  if (was) await page.setViewportSize(was);
}

/** An app that uses Ollama through Grace. */
const chat = (request: APIRequestContext, model: string, words: string) =>
  request.post(`${PROXY}/api/chat`, {
    data: {
      model,
      stream: false,
      messages: [
        { role: "system", content: `- [R1] ${RULE}` },
        { role: "user", content: words },
      ],
    },
  });

test("what you say about yourself goes into the text for a web chat", async ({ page }) => {
  await page.context().grantPermissions(["clipboard-read", "clipboard-write"]);
  await open(page, "#/connections");
  const you = page.getByRole("region", { name: "About you" });
  await you.getByRole("textbox").fill("I run a plant shop.");
  await you.getByRole("button", { name: "Save" }).press("Enter");
  await expect(you.getByText(/^Saved\./)).toBeVisible();

  await page.evaluate((id) => {
    location.hash = `#/projects/${id}`;
  }, project);
  await page.getByRole("link", { name: /ChatGPT, Claude or Gemini$/ }).press("Enter");
  const text = page.getByRole("region", { name: "The text" });
  await expect(text).toContainText("I run a plant shop.");
  await expect(text).toContainText(RULE);
  await expect(page).toHaveTitle("Continue in ChatGPT: Maple & Moss · Grace");
  await looksRight(page);

  // With the keyboard: the next chat, then its text.
  await page.getByRole("radio", { name: "ChatGPT" }).focus();
  await page.keyboard.press("ArrowRight");
  await page.getByRole("button", { name: "Copy for Claude" }).press("Enter");
  await expect(page.getByText(/^Copied\. Open a new chat in Claude/)).toBeVisible();
  const copied = await page.evaluate(() => navigator.clipboard.readText());
  expect(copied).toContain("I run a plant shop.");
  expect(copied).toContain(RULE);

  await page.goBack();
  await open(page, "#/connections");
  await you.getByRole("textbox").fill("");
  await you.getByRole("button", { name: "Save" }).press("Enter");
  await expect(you.getByText(/^Removed\./)).toBeVisible();
  await you.getByRole("button", { name: "Undo" }).press("Enter");
  await expect(you.getByRole("textbox")).toHaveValue("I run a plant shop.");
});

test("a cloud model waits for your yes, and no keeps it here", async ({ page, request }) => {
  await open(page, "#/connections");
  const section = page.getByRole("region", { name: "Ollama through me" });
  await section.getByRole("switch").press("Space");
  await expect(section.getByText(PROXY)).toBeVisible();

  const held = chat(request, "big:cloud", "May I?");
  const question = section.getByRole("group", { name: "An app wants to use big:cloud" });
  await expect(question).toBeVisible();
  await looksRight(page);
  expect(asked).toEqual([]);
  await question.getByRole("button", { name: /^Keep it here/ }).press("Enter");
  expect((await held).ok()).toBe(false);
  expect(asked).toEqual([]);
  await expect(section.getByText("You said no")).toBeVisible();

  await section.getByRole("button", { name: /^Ask me again/ }).press("Enter");
  const again = chat(request, "big:cloud", "And now?");
  // For 0.6 s after an answered question goes, a press counts as its double-click.
  await expect(question).toBeVisible();
  await page.waitForTimeout(700);
  await question.getByRole("button", { name: /^Let it go/ }).press("Enter");
  expect((await again).ok()).toBe(true);
  expect(asked).toEqual(["big:cloud"]);
});

test("a chat that's too long names the rule its model didn't get, and can be deleted", async ({
  page,
  request,
}) => {
  expect((await chat(request, "small:2b", `Water the ferns. ${"moss ".repeat(6000)}`)).ok()).toBe(
    true,
  );
  await open(page, "#/sessions");
  const row = page.getByRole("link", { name: /Water the ferns/ });
  await row.click({ timeout: 20_000 });
  const got = page.getByRole("region", { name: "What the model got" });
  await expect(got.getByText("It's too long, so Ollama cuts the start.")).toBeVisible();
  await expect(got.getByText(RULE)).toBeVisible();
  await looksRight(page);

  await page.getByRole("button", { name: "Delete this chat" }).press("Enter");
  await expect(page.getByRole("button", { name: "Keep it" })).toBeFocused();
  await looksRight(page);
  await page.getByRole("button", { name: "Delete for good" }).press("Enter");
  await page.waitForURL(/#\/sessions$/);
  await expect(page.getByRole("link", { name: /May I|And now/ }).first()).toBeVisible();
  await expect(row).toHaveCount(0);
});

test("a browser pairs with the code, and can be unpaired", async ({ page, request }) => {
  await open(page, "#/connections");
  const section = page.getByRole("region", { name: "Browser extension" });
  await section.getByRole("button", { name: "Pair a browser" }).press("Enter");
  const said = section.getByText(/^Pairing code:/);
  await expect(said).toBeAttached();
  await looksRight(page);
  const code = (await said.textContent())?.replace(/\D/g, "");
  const paired = await request.post(`${EXTENSION}/pair`, {
    headers: { Origin: ORIGIN },
    data: { code },
  });
  expect(paired.ok()).toBe(true);
  const { token } = await paired.json();
  await expect(section.getByText(/ is paired\.$/)).toBeVisible();
  const projects = () =>
    request.get(`${EXTENSION}/projects`, { headers: { Authorization: `Bearer ${token}` } });
  expect((await projects()).status()).toBe(200);

  await section.getByRole("button", { name: /^Unpair/ }).press("Enter");
  await expect(section.getByText(/ is unpaired\./)).toBeVisible();
  // With no browser left, she may stop listening altogether.
  const status = await projects().then(
    (answer) => answer.status(),
    () => 0,
  );
  expect([0, 401]).toContain(status);
});
