import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { createServer, type Server, type ServerResponse } from "node:http";
import { dirname, join } from "node:path";
import { type APIRequestContext, expect, type Page, test } from "@playwright/test";
import { runs, swayedChat } from "./bisect-chat";
import { contrastProblems } from "./contrast";
import { open } from "./open";

// Find the moment (M8), end to end, with a stand-in for Anthropic: see what
// goes out and what it costs, say yes, watch it, stop it, and read the answer.
// No AI is involved, and nothing leaves this computer. Runs after the other
// specs (see playwright.config.ts).

const auth = { Authorization: "Bearer e2e-token" };
const SESSION = "44444444-4444-4444-8444-444444444444";
const SECRET = "sk-ant-made-up-key-for-tests-0123456789";
const ADDRESS = "127.0.0.1:4335";

/** What was sent to the stand-in, in full. */
const sent: string[] = [];
let anthropic: Server;
/** While it's set, every answer after the fourth waits. */
let held: (() => void)[] | null = null;
let settings = "";
let before: string | null = null;
let problem: number;

function answer(body: string, reply: ServerResponse) {
  const go = () => reply.end(runs(body.includes("npm is fine") ? "npm install" : "pnpm install"));
  if (held && sent.length > 4) held.push(go);
  else go();
}

function letGo() {
  const waiting = held ?? [];
  held = null;
  for (const go of waiting) go();
}

const get = async (request: APIRequestContext, path: string) =>
  (await request.get(path, { headers: auth })).json();

test.describe.configure({ mode: "serial" });

test.beforeAll(async ({ request }) => {
  anthropic = createServer((asked, reply) => {
    let body = "";
    asked.on("data", (part) => {
      body += part;
    });
    asked.on("end", () => {
      sent.push(body);
      answer(body, reply);
    });
  });
  await new Promise<void>((ready) => anthropic.listen(4335, "127.0.0.1", ready));

  await request.put("/api/config", { headers: auth, data: { onboarding_done: true } });
  await request.post("/api/scan", { headers: auth });
  const maple = async () => {
    const all = (await get(request, "/api/projects")) as {
      id: number;
      name: string;
      path: string;
      has_rules: boolean;
    }[];
    return all.find((one) => one.name === "Maple & Moss");
  };
  await expect.poll(async () => (await maple())?.id, { timeout: 30_000 }).toBeTruthy();
  const project = await maple();
  if (!project) throw new Error("the fixture project wasn't found");
  if (!project.has_rules) {
    await request.post(`/api/projects/${project.id}/rules/setup`, {
      headers: auth,
      data: { rules: [{ id: "R1", text: "Use pnpm, never npm.", pinned: false }] },
    });
  }
  // R1 may have its check from why.spec.ts already.
  const check = await request.put(`/api/projects/${project.id}/rules/R1/check`, {
    headers: auth,
    data: { check: { type: "bash_forbid", pattern: String.raw`\bnpm\b` } },
  });
  expect(check.ok(), await check.text()).toBe(true);

  const session = ((await get(request, "/api/sessions")) as { source_file: string }[]).find((one) =>
    one.source_file.includes("11111111-1111"),
  );
  if (!session) throw new Error("the fixture session wasn't found");
  writeFileSync(
    join(dirname(session.source_file), `${SESSION}.jsonl`),
    swayedChat(project.path, SESSION, SECRET),
  );
  await expect
    .poll(
      async () => {
        await request.post("/api/scan", { headers: auth });
        const all = (await get(request, "/api/incidents")) as { id: number }[];
        for (const { id } of all) {
          const plan = await request.post(`/api/incidents/${id}/moment/plan`, {
            headers: auth,
            data: {},
          });
          if (plan.ok()) problem = id;
        }
        return problem;
      },
      { timeout: 30_000 },
    )
    .toBeTruthy();
  // The home folder serve.mjs made, which is thrown away.
  settings = join(project.path, "..", "..", "..", "grace", "config.toml");
  before = existsSync(settings) ? readFileSync(settings, "utf8") : null;
});

test.afterAll(async () => {
  letGo();
  if (before !== null) writeFileSync(settings, before);
  await new Promise((closed) => anthropic.close(closed));
});

const screen = () => `#/problems/${problem}/moment`;

/** In light and dark, at full width and narrow: readable, and nothing cut. */
async function looksRight(page: Page, name: string) {
  const size = page.viewportSize();
  await page.emulateMedia({ reducedMotion: "reduce" });
  for (const colorScheme of ["light", "dark"] as const) {
    await page.emulateMedia({ colorScheme });
    expect(await page.evaluate(contrastProblems), `${name}, ${colorScheme}`).toEqual([]);
    if (process.env.GRACE_SHOTS) {
      // The page takes a moment to follow the theme.
      await page.waitForTimeout(400);
      await page.screenshot({
        path: join(process.env.GRACE_SHOTS, `${name}-${colorScheme}.png`),
        fullPage: true,
      });
    }
  }
  for (const width of [480, 320]) {
    await page.setViewportSize({ width, height: 640 });
    const over = await page.evaluate(
      () => document.documentElement.scrollWidth - document.documentElement.clientWidth,
    );
    expect(over, `${name}, pixels it scrolls sideways at ${width} px`).toBeLessThanOrEqual(0);
  }
  if (process.env.GRACE_SHOTS) {
    await page.screenshot({
      path: join(process.env.GRACE_SHOTS, `${name}-320.png`),
      fullPage: true,
    });
  }
  if (size) await page.setViewportSize(size);
  await page.emulateMedia({ colorScheme: null, reducedMotion: null });
}

test("without a key, it says what's missing", async ({ page }) => {
  await open(page, `#/problems/${problem}`);
  await expect(page.getByText(/^See from where in the chat the AI was going/)).toBeVisible({
    timeout: 20_000,
  });
  await looksRight(page, "why-before");
  await page.getByRole("link", { name: "Find the moment", exact: true }).click();
  await expect(page.getByText(/needs an API key from Anthropic/)).toBeVisible({ timeout: 20_000 });
  await expect(page.getByRole("link", { name: "Go to Connections" })).toBeVisible();
  await expect(page.getByRole("button", { name: "Send and look" })).toHaveCount(0);
  await looksRight(page, "no-key");
  // The place it names is there, by that name.
  await expect(page.getByText(/on Connections, under “Who writes my answers”/)).toBeVisible();
  await page.getByRole("link", { name: "Go to Connections" }).click();
  await expect(page.getByRole("heading", { name: "Who writes my answers" })).toBeVisible();
});

test("it shows what goes out, and sends nothing before a yes", async ({ page }) => {
  const provider = `\n[ai.providers.other]\nkind = "anthropic"\naddress = "http://${ADDRESS}"\nmodel = "m"\nkeyless = true\n`;
  writeFileSync(settings, (before ?? "") + provider);
  await open(page, screen());
  const send = page.getByRole("button", { name: "Send and look" });
  await expect(send).toBeVisible({ timeout: 20_000 });
  await expect(page).toHaveTitle("Find the moment for R1 · Grace");
  // In view without opening anything, and above the button.
  const warning = page.getByText(/^1 part of this chat looks like a secret/);
  await expect(warning).toBeVisible();
  const [above, button] = [await warning.boundingBox(), await send.boundingBox()];
  expect(above && button && above.y + above.height <= button.y).toBe(true);

  await page.getByText("See what's sent").click();
  const text = page.getByRole("textbox", { name: /^Request \d of 8/ });
  await expect(text).toHaveValue(/Add dish/);
  await expect(text).not.toHaveValue(new RegExp(SECRET));
  await expect(page.getByText("1 part looks like a secret. Hidden here, but sent.")).toBeVisible();
  await page.getByRole("button", { name: "Next request" }).click();
  await looksRight(page, "plan");

  const limit = page.getByLabel("Stop before it can go over, in US dollars");
  await limit.fill("nothing");
  await expect(page.getByText("Write an amount in dollars, such as 2.50.")).toBeVisible();
  await expect(send).toBeDisabled();
  await looksRight(page, "bad-limit");
  await limit.fill("3");
  await expect(send).toBeEnabled();
  expect(sent).toEqual([]);
});

test("stop it, and what it knows is kept", async ({ page }) => {
  held = [];
  await open(page, screen());
  await page.getByRole("button", { name: "Send and look" }).click({ timeout: 20_000 });
  await expect(page.getByRole("heading", { name: "I'm looking" })).toBeFocused();
  await expect(page.getByText(/^4 of at most \d+ answers/)).toBeVisible();
  await looksRight(page, "looking");
  await page.getByRole("button", { name: "Stop", exact: true }).click();
  await expect(page.getByRole("button", { name: /^Stopping/ })).toBeVisible();
  letGo();
  await expect(page.getByRole("heading", { name: "What I found" })).toBeVisible({
    timeout: 20_000,
  });
  await expect(page.getByText(/^So far I know this much/)).toBeVisible();
  await looksRight(page, "stopped");
});

test("look again, and find the moment", async ({ page }) => {
  await open(page, screen());
  await page.getByRole("button", { name: "Look again" }).click({ timeout: 20_000 });
  await page.getByRole("button", { name: "Send and look" }).click({ timeout: 20_000 });
  await expect(page.getByText(/^Turn 5: from here/).last()).toBeVisible({ timeout: 30_000 });
  // Everything the page promised: the chat as it was, its secret too.
  expect(sent.length).toBeGreaterThan(1);
  expect(sent.every((body) => body.includes(SECRET))).toBe(true);
  await page.getByText("Every point I tried").click();
  await looksRight(page, "found");
  await page
    .getByRole("link", { name: /^Show:/ })
    .first()
    .click();
  await expect(page).toHaveURL(/#\/sessions\/\d+\/line\/\d+/);

  await open(page, `#/problems/${problem}`);
  await expect(page.getByText("From here, the AI was going to break R1")).toBeVisible({
    timeout: 20_000,
  });
  await expect(page.getByText(/^Turn 5: from here/)).toBeVisible();
  await looksRight(page, "why-after");
});
