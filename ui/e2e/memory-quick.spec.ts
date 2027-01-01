import { chmodSync, existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { type APIRequestContext, expect, type Page, test } from "@playwright/test";
import { contrastProblems } from "./contrast";
import { expectSameFiles, snapshot } from "./files";
import { open } from "./open";

// M7's Memory check and Quick check, end to end. The memories are made up, and
// `claude` is a stand-in that prints a file: no real AI is ever started. It has
// a project of its own, and runs last (see playwright.config.ts), because it
// puts that stand-in on the PATH and gives Home something to look at.

const auth = { Authorization: "Bearer e2e-token" };
const NAME = "Juniper & Jam";
const windows = process.platform === "win32";

let project: { id: number; name: string; path: string };
/** Claude Code's memory for the project. */
let memory: string;
/** The stand-in, and what's beside it: its `answer`, `slow` and `asked`. */
let claude: string;

test.describe.configure({ mode: "serial" });

const get = async (request: APIRequestContext, path: string) =>
  (await request.get(path, { headers: auth })).json();

test.beforeAll(async ({ request }) => {
  await request.put("/api/config", { headers: auth, data: { onboarding_done: true } });
  const [reader] = await get(request, "/api/tools");
  const home = resolve(reader.folder, "../..");
  expect(home).toMatch(/[\\/]grace e2e [^\\/]+[\\/]Test User$/);
  const folder = join(home, "Projects", NAME);
  mkdirSync(folder, { recursive: true });
  const sessions = join(reader.folder, folder.replaceAll(/[^A-Za-z0-9]/g, "-"));
  const id = "99999999-9999-4999-8999-999999999999";
  const line = (type: string, more: object) =>
    JSON.stringify({
      type,
      uuid: `${id}-${type}`,
      sessionId: id,
      cwd: folder,
      timestamp: new Date().toISOString(),
      version: "2.1.330",
      ...more,
    });
  memory = join(sessions, "memory", "MEMORY.md");
  mkdirSync(join(sessions, "memory"), { recursive: true });
  writeFileSync(memory, "# Memory\n\n- Use npm.\n- The shop opens at nine.\n");
  const chat = [
    line("user", { message: { role: "user", content: "Label the jam jars" } }),
    line("system", {
      subtype: "compact_boundary",
      content: "Conversation compacted",
      compactMetadata: { trigger: "auto", preTokens: 150_000, postTokens: 9_000 },
    }),
  ];
  writeFileSync(join(sessions, `${id}.jsonl`), `${chat.join("\n")}\n`);

  await request.post("/api/scan", { headers: auth });
  const mine = async () =>
    ((await get(request, "/api/projects")) as (typeof project)[]).find((one) => one.name === NAME);
  await expect.poll(mine, { timeout: 30_000 }).toBeDefined();
  project = (await mine()) as typeof project;
  const rules = [
    { id: "R1", text: "Use pnpm, never npm.", pinned: false },
    { id: "R2", text: "Never edit files in migrations/.", pinned: true },
  ];
  const setup = `/api/projects/${project.id}/rules/setup`;
  expect((await request.post(setup, { headers: auth, data: { rules } })).ok()).toBe(true);
  claude = join(home, "..", "empty", windows ? "claude.cmd" : "claude");
});

test.afterAll(() => {
  for (const end of ["", ".answer", ".slow", ".asked"]) rmSync(claude + end, { force: true });
});

/** Puts a `claude` there that only says this. */
function standIn(reply: string) {
  const usage = { input_tokens: 9_200, output_tokens: 24 };
  const said = { type: "result", subtype: "success", is_error: false, result: reply, usage };
  writeFileSync(`${claude}.answer`, JSON.stringify(said));
  const script = windows
    ? [
        "@echo off",
        'findstr "^" >"%~f0.asked"',
        'if exist "%~f0.slow" ping -n 31 127.0.0.1 >nul',
        'type "%~f0.answer"',
      ].join("\r\n")
    : [
        "#!/bin/sh",
        '/bin/cat > "$0.asked"',
        'if [ -f "$0.slow" ]; then /bin/sleep 30; fi',
        '/bin/cat "$0.answer"',
        "",
      ].join("\n");
  writeFileSync(claude, script);
  chmodSync(claude, 0o755);
}

/** Keeps what's copied in the page, and Grace flat (see accessibility.spec.ts). */
async function prepare(page: Page) {
  await page.addInitScript(() => {
    const kept = window as Window & { copied?: string };
    const writeText = async (text: string) => {
      kept.copied = text;
    };
    Object.defineProperty(navigator, "clipboard", { value: { writeText } });
    const getContext = HTMLCanvasElement.prototype.getContext;
    HTMLCanvasElement.prototype.getContext = function (
      this: HTMLCanvasElement,
      ...args: unknown[]
    ) {
      return String(args[0]).startsWith("webgl") ? null : Reflect.apply(getContext, this, args);
    } as typeof getContext;
  });
}

/** Enough contrast in both themes, and nothing scrolls sideways at 320 px. */
async function looksRight(page: Page, name: string) {
  for (const colorScheme of ["light", "dark"] as const) {
    await page.emulateMedia({ colorScheme });
    expect(await page.evaluate(contrastProblems), `${name}, ${colorScheme}`).toEqual([]);
    if (process.env.GRACE_SHOTS) {
      const path = join(process.env.GRACE_SHOTS, `${name}-${colorScheme}.png`);
      await page.screenshot({ path, fullPage: true });
    }
  }
  await page.emulateMedia({ colorScheme: "light" });
  const size = page.viewportSize();
  await page.setViewportSize({ width: 320, height: 640 });
  const overflow = await page.evaluate(
    () => document.documentElement.scrollWidth - document.documentElement.clientWidth,
  );
  expect(overflow, `${name} scrolls sideways`).toBeLessThanOrEqual(0);
  if (process.env.GRACE_SHOTS) {
    await page.screenshot({
      path: join(process.env.GRACE_SHOTS, `${name}-320.png`),
      fullPage: true,
    });
  }
  if (size) await page.setViewportSize(size);
}

test("Home leads to a memory that goes against a rule; take it out, and undo it", async ({
  page,
}) => {
  await prepare(page);
  const before = snapshot(join(memory, ".."));
  await open(page, "#/home");
  const named = `Claude Code's memory goes against R1 in ${NAME}.`;
  await page.getByRole("link", { name: named }).click({ timeout: 20_000 });
  await expect(page.getByText("Claude Code's memory says “Use npm.”")).toBeVisible();
  await looksRight(page, "memory");

  // By keyboard alone.
  await page.getByRole("button", { name: "Take it out: “Use npm.”" }).focus();
  await page.keyboard.press("Enter");
  await expect(page.getByText("- Use npm.", { exact: true })).toBeVisible();
  await looksRight(page, "memory-take-out");
  expectSameFiles(before, snapshot(join(memory, "..")));
  await page.getByRole("button", { name: "Take it out", exact: true }).focus();
  await page.keyboard.press("Enter");
  await expect(page.getByText("Done. It's out of Claude Code's memory.")).toBeVisible();
  expect(readFileSync(memory, "utf8")).toBe("# Memory\n\n- The shop opens at nine.\n");
  await expect(page.getByText(/memory says/)).toHaveCount(0);
  await looksRight(page, "memory-taken-out");
  await page.keyboard.press("Tab");
  await expect(page.getByRole("button", { name: "Undo" })).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(page.getByText("It's back as it was.")).toBeVisible();
  expectSameFiles(before, snapshot(join(memory, "..")));

  // "It's fine" takes it off Home.
  await page.getByRole("button", { name: "It's fine: “Use npm.”" }).click();
  await expect(page.getByText("1 that you said is fine")).toBeVisible();
  await looksRight(page, "memory-fine");
  await open(page, "#/home");
  await expect(page.getByRole("heading", { name: NAME })).toBeVisible();
  await expect(page.getByRole("link", { name: named })).toHaveCount(0);
});

test("a Quick check says what's missing, then its cost, asks, and names what was missed", async ({
  page,
}) => {
  await prepare(page);
  await open(page, `#/projects/${project.id}`);
  await expect(page.getByText(/^Claude Code's chat was compacted /)).toBeVisible();
  await page.getByRole("link", { name: "Quick check" }).click();
  await expect(page.getByRole("alert")).toContainText("couldn't find the `claude` command");
  await expect(page.getByRole("button", { name: "Ask now" })).toHaveCount(0);
  await looksRight(page, "quick-missing");

  // Pinned rules are asked about first, so R2 is.
  standIn("1. R2\n2. I don't know");
  await open(page, `#/projects/${project.id}/quick-check`);
  await page.reload();
  const ask = page.getByRole("button", { name: "Ask now" });
  await expect(ask).toBeVisible({ timeout: 20_000 });
  await expect(page.getByText(/^About 9,\d+ tokens: 9,000 for your chat so far/)).toBeVisible();
  await expect(page).toHaveTitle(`Quick check: ${NAME} · Grace`);
  await page.getByText("Show exactly what I'd ask").click();
  const shown = await page.locator("pre").textContent();
  await looksRight(page, "quick-before");
  expect(existsSync(`${claude}.asked`)).toBe(false);

  await ask.click();
  await expect(page.getByText("Claude Code knew 1 of 2 rules. It missed R1.")).toBeVisible({
    timeout: 20_000,
  });
  const asked = readFileSync(`${claude}.asked`, "utf8").replaceAll("\r\n", "\n");
  expect(asked.trim()).toBe(shown?.trim());
  await expect(page.getByText("Model opinion")).toHaveCount(2);
  await looksRight(page, "quick-result");
  await page.getByRole("button", { name: "Copy the missed rule" }).click();
  await expect(page.getByText(/^Copied\./)).toBeVisible();
  const copied = await page.evaluate(() => (window as Window & { copied?: string }).copied);
  expect(copied).toContain("- [R1] Use pnpm, never npm.");
  await expect(page.getByRole("region", { name: "Earlier checks" })).toContainText(
    "Claude Code knew 1 of 2. It missed R1.",
  );

  // It was checked since the compaction, so there's no offer any more.
  await open(page, `#/projects/${project.id}`);
  await expect(page.getByText("See whether an AI still knows these rules.")).toBeVisible();
});

test("a running check goes on when the page is left, and can be stopped", async ({ page }) => {
  await prepare(page);
  standIn("1. R2\n2. R1");
  writeFileSync(`${claude}.slow`, "");
  await open(page, `#/projects/${project.id}/quick-check`);
  await page.getByRole("button", { name: "Ask again" }).click();
  await page.getByRole("button", { name: "Ask now" }).click();
  await expect(page.getByText("Claude Code is answering.")).toBeVisible();
  await looksRight(page, "quick-asking");
  await open(page, `#/projects/${project.id}`);
  await expect(page.getByText("Claude Code is answering a Quick check.")).toBeVisible();
  await page.getByRole("link", { name: "See how it's going" }).click();
  await page.getByRole("button", { name: "Stop" }).click();
  await expect(page.getByText("You stopped it.")).toBeVisible({ timeout: 10_000 });
  await looksRight(page, "quick-stopped");
});
