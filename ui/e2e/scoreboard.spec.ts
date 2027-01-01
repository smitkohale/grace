import { readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { type APIRequestContext, expect, type Page, test } from "@playwright/test";
import { contrastProblems } from "./contrast";
import { open } from "./open";

// The Scoreboard (M9), end to end: real sessions that broke a rule are counted,
// and each number leads to its lines; then the whole screen with two AIs, from
// a made-up answer, in light and dark, and down to 320 px.

const auth = { Authorization: "Bearer e2e-token" };
const repo = join(import.meta.dirname, "..", "..");
const SESSIONS = 5;

type Project = { id: number; name: string; path: string; has_rules: boolean };
let project: Project;

test.describe.configure({ mode: "serial" });

const get = async (request: APIRequestContext, path: string) =>
  (await request.get(path, { headers: auth })).json();

/** Reads what's new, and waits until it's read. */
async function scan(request: APIRequestContext) {
  const ended = async () => (await get(request, "/api/scan")).running === false;
  await expect.poll(ended, { timeout: 20_000 }).toBe(true);
  await request.post("/api/scan", { headers: auth });
  await expect.poll(ended, { timeout: 20_000 }).toBe(true);
}

test.beforeAll(async ({ request }) => {
  await request.put("/api/config", { headers: auth, data: { onboarding_done: true } });
  await scan(request);
  const projects = (await get(request, "/api/projects")) as Project[];
  const maple = projects.find((one) => one.name === "Maple & Moss");
  if (!maple) throw new Error("the fixture project wasn't found");
  project = maple;
  // Also when this file runs alone.
  if (!maple.has_rules) {
    const rules = [{ id: "R1", text: "Use pnpm, never npm.", pinned: false }];
    const data = { rules };
    const setup = `/api/projects/${project.id}/rules/setup`;
    expect((await request.post(setup, { headers: auth, data })).ok()).toBe(true);
  }
  const check = { type: "bash_forbid", pattern: String.raw`\bnpm install\b` };
  const put = `/api/projects/${project.id}/rules/R1/check`;
  expect((await request.put(put, { headers: auth, data: { check } })).ok()).toBe(true);

  // Sessions that run npm install, after the check was added. Each is read by
  // itself: the delivery check looks at a project's latest session.
  const [any] = (await get(request, "/api/sessions")) as { source_file: string; tool: string }[];
  const all = (await get(request, "/api/sessions")) as { source_file: string; tool: string }[];
  const claude = all.find((one) => one.tool === "claude_code") ?? any;
  if (!claude) throw new Error("there's no session to put the new ones next to");
  const recordedIn = JSON.stringify(String.raw`C:\Users\Test User\Projects\Maple & Moss`);
  const fixture = readFileSync(
    join(repo, "tests/fixtures/claude_code/verdict_ignored.jsonl"),
    "utf8",
  ).replaceAll("\r\n", "\n");
  for (let n = 1; n <= SESSIONS; n += 1) {
    const id = `99999999-9999-4999-8999-99999999999${n}`;
    const start = Date.now();
    let line = 0;
    const text = fixture
      .replaceAll(recordedIn.slice(1, -1), JSON.stringify(project.path).slice(1, -1))
      .replaceAll("66666666-6666-4666-8666-666666666601", id)
      .replace(
        /"timestamp":"[^"]+"/g,
        () => `"timestamp":"${new Date(start + line++).toISOString()}"`,
      );
    writeFileSync(join(dirname(claude.source_file), `${id}.jsonl`), text);
    await scan(request);
  }
});

test("from Suggest an AI to the sessions behind a number, with the keyboard, and back", async ({
  page,
}) => {
  await open(page, "#/suggest");
  await page.getByRole("link", { name: "See how your AIs have kept your rules" }).press("Enter");
  await expect(page.getByRole("heading", { level: 1, name: "Scoreboard" })).toBeVisible();
  await expect(page).toHaveTitle("Scoreboard · Grace");
  await expect(page.getByRole("link", { name: "Suggest an AI" })).toHaveAttribute(
    "aria-current",
    "page",
  );
  const project = page.getByRole("combobox", { name: "Project" });
  await project.selectOption({ label: "Maple & Moss" });
  await page.getByLabel("Period").selectOption("30");
  await expect(page).toHaveURL(/#\/scoreboard\/30\/\d+$/);

  const claude = page.getByRole("listitem").filter({
    has: page.getByRole("heading", { level: 2, name: "Claude Code" }),
  });
  const measured = (label: string) =>
    claude.locator("dl > div", { has: page.locator("dt", { hasText: label }) });
  const broke = measured("Sessions with a broken rule");
  await expect(broke.getByText(/^\d+ of \d+$/)).toBeVisible({ timeout: 20_000 });
  await expect(
    broke.getByText(/^Where a check was watching, it caught one in \d+ of/),
  ).toBeVisible();
  const arrived = measured("Rules that arrived");
  await expect(arrived.getByText(/^Every rule arrived in \d+ of \d+ sessions\.$/)).toBeVisible();

  await broke.locator("summary").press("Enter");
  const places = broke.getByRole("listitem");
  await expect(places.first()).toContainText("R1 broke: a check caught it");
  await expect(places.first()).toContainText(/Maple & Moss · [\w-]+\.jsonl · line 6 · turn 1/);
  await places.first().getByRole("link").press("Enter");
  await expect(page).toHaveURL(/#\/sessions\/\d+\/line\/6$/);
  await expect(page.getByText("Starting at line 6.")).toBeVisible({ timeout: 20_000 });
  await page.goBack();
  await expect(page).toHaveURL(/#\/scoreboard\/30\/\d+$/);
  await expect(page.getByLabel("Period")).toHaveValue("30");
  await expect(project.locator("option:checked")).toHaveText("Maple & Moss");
});

const of = (count: number, total: number) => ({ count, total });
const measure = (all: object, fair: { count: number; total: number }, evidence: object[]) => ({
  all,
  fair,
  enough: fair.total >= 5,
  evidence,
});
const ai = (tool: string, name: string, model: string | null, version: string | null) => ({
  tool,
  name,
  model,
  version,
});
const LONG_MODEL = "a-model-with-a-very-long-name-that-has-to-break-somewhere-2027-01-01";

/** Two AIs, many sessions, and everything the screen can show at once. */
function full() {
  const sessions = Array.from({ length: 30 }, (_, at) => ({
    session_ref: at === 1 ? null : 1,
    session_id: `s${at}`,
    source_file: `/home/someone/.codex/sessions/2026/12/20/rollout-2026-12-20T10-00-00-01a2c000-0000-7000-8000-0000000000${at + 10}.jsonl`,
    project_path: "/home/someone/Projects/Maple & Moss",
  }));
  const arrived = (bad: number) =>
    sessions.map((_, session) => ({
      session,
      line_no: 1234,
      turn: 12,
      rules: session < bad ? ["R1", "R2"] : [],
      checked: 6,
      fair: true,
    }));
  const row = (one: object, used: number, bad: number, parts: object[]) => ({
    ...one,
    sessions: used,
    arrived: measure(of(180 - 2 * bad, 180), of(30 - bad, 30), arrived(bad)),
    broke: measure(of(1, 30), of(0, 3), [
      { session: 1, line_no: 7, turn: 1, rules: ["R2"], found_by: "report", fair: false },
      { session: 2, line_no: 3, turn: 1, rules: [], fair: false },
    ]),
    lost: measure(of(1, 6), of(1, 5), [
      { session: null, line_no: null, turn: null, rules: ["R1"], hand_off: "7K2F", fair: true },
    ]),
    parts,
  });
  const tool = (id: string, name: string, model: string, used: number, bad: number) => {
    const of = (version: string) => row(ai(id, name, model, version), 15, bad, []);
    const versions = [of("2.1.330"), of("unknown")];
    const models = [
      row(ai(id, name, model, null), used, bad, versions),
      row(ai(id, name, "unknown", null), 1, 0, [row(ai(id, name, "unknown", "unknown"), 1, 0, [])]),
    ];
    return row(ai(id, name, null, null), used, bad, models);
  };
  const pair = (model: [string, string] | null, name: string, better: string | null) => ({
    measure: name,
    first: ai("codex", "Codex", model ? model[0] : null, null),
    second: ai("claude_code", "Claude Code", model ? model[1] : null, null),
    first_fair: of(10, 30),
    second_fair: of(28, 30),
    luck: better ? 0.000002 : 0.37,
    better,
  });
  return {
    days: 90,
    project: null,
    least: 5,
    tools: [
      tool("codex", "Codex", LONG_MODEL, 40, 20),
      tool("claude_code", "Claude Code", "claude-opus-5-5", 31, 2),
    ],
    comparisons: [
      pair(null, "arrived", "second"),
      pair(null, "lost", null),
      pair([LONG_MODEL, "claude-opus-5-5"], "arrived", "second"),
    ],
    sessions,
    method: [],
  };
}

/** The full screen, with every fold open. */
async function everythingOpen(page: Page) {
  await page.route("**/api/scoreboard?*", (route) => route.fulfill({ json: full() }));
  await open(page, "#/scoreboard");
  await expect(page.getByRole("heading", { level: 2, name: "Codex" })).toBeVisible();
  // Opening one makes the ones inside it.
  const closed = page.getByRole("main").locator("details:not([open]) > summary");
  while ((await closed.count()) > 0) await closed.first().click();
  await expect(page.getByText("No clear difference.")).toBeVisible();
}

for (const colorScheme of ["light", "dark"] as const) {
  test(`everything on it has enough contrast and fits 480 and 320 px (${colorScheme})`, async ({
    page,
  }) => {
    await page.emulateMedia({ colorScheme });
    await everythingOpen(page);
    expect(await page.evaluate(contrastProblems)).toEqual([]);
    for (const width of [480, 320]) {
      await page.setViewportSize({ width, height: 640 });
      const sideways = await page.evaluate(
        () => document.documentElement.scrollWidth - document.documentElement.clientWidth,
      );
      expect(sideways, `pixels it scrolls sideways at ${width}`).toBeLessThanOrEqual(0);
    }
  });
}

test("each part has a name of its own, and no number is a bare percentage", async ({ page }) => {
  await everythingOpen(page);
  const main = page.getByRole("main");
  await expect(main).not.toContainText("%");
  const order = main.getByRole("status").filter({ hasText: "AIs" });
  await expect(order).toHaveText("2 AIs, the one you used most first. This isn't a ranking.");
  const names = await main.locator("summary").allTextContents();
  expect(names).toContain("See the 30 sessions: Rules that arrived, Codex");
  expect(names).toContain(
    "See the 30 sessions: Rules that arrived, Claude Code, claude-opus-5-5, Version 2.1.330",
  );
  expect(names.filter((name, at) => names.indexOf(name) !== at)).toEqual([]);
  await expect(main.getByText("Every rule arrived more often with Claude Code.")).toBeVisible();
  // Each AI has itself, two models and two versions, and too little to say here.
  await expect(main.getByText("It takes 5 sessions with a check watching. So far: 3.")).toHaveCount(
    10,
  );
});

test("a project without sessions in that time says so, and a missing one too", async ({ page }) => {
  await page.route("**/api/scoreboard?*", (route) =>
    route.fulfill({ json: { ...full(), tools: [], comparisons: [], sessions: [] } }),
  );
  await open(page, "#/scoreboard");
  await expect(page.getByText(/^No sessions in the last 90 days\./)).toBeVisible({
    timeout: 20_000,
  });
  await page.unroute("**/api/scoreboard?*");
  await open(page, "#/scoreboard/90/999999");
  await expect(page.getByRole("alert")).toHaveText(
    "I couldn't find that project. Pick another one.",
    { timeout: 20_000 },
  );
  expect(await page.evaluate(contrastProblems)).toEqual([]);
});
