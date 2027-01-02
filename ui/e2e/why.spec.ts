import { existsSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { expect, type Page, test } from "@playwright/test";
import { contrastProblems } from "./contrast";
import { expectSameFiles, snapshot } from "./files";
import { open } from "./open";

// M2's done-when, end to end: a watched check finds a break, Why it broke
// explains it, Fix it changes what it showed and Undo puts every file back;
// a flag on a turn; and the Block switch under Advanced. Runs after the other
// specs (see playwright.config.ts), so Problems is still empty for theirs.

const auth = { Authorization: "Bearer e2e-token" };
const repo = join(import.meta.dirname, "..", "..");
const IGNORED_SESSION = "66666666-6666-4666-8666-666666666601";

type Project = { id: number; name: string; path: string; has_rules: boolean };
let project: Project;

test.describe.configure({ mode: "serial" });

test.beforeAll(async ({ request }) => {
  // In a full run onboarding.spec.ts has finished setup by now. Finish it here
  // too, so this file also runs alone without the first-run screen in the way.
  await request.put("/api/config", { headers: auth, data: { onboarding_done: true } });
  await request.post("/api/scan", { headers: auth });
  await expect
    .poll(
      async () => {
        const response = await request.get("/api/projects", { headers: auth });
        return ((await response.json()) as Project[]).length;
      },
      { timeout: 30_000 },
    )
    .toBeGreaterThan(0);
  const projects = (await (
    await request.get("/api/projects", { headers: auth })
  ).json()) as Project[];
  const maple = projects.find((p) => p.name === "Maple & Moss");
  if (!maple) throw new Error("the fixture project wasn't found");
  project = maple;
  if (!maple.has_rules) {
    const setup = await request.post(`/api/projects/${project.id}/rules/setup`, {
      headers: auth,
      data: {
        rules: [
          { id: "R1", text: "Use pnpm, never npm.", pinned: false },
          { id: "R2", text: "Never edit files in migrations/.", pinned: true },
        ],
      },
    });
    expect(setup.ok()).toBe(true);
  }
});

test("a watched check finds a break, Fix it changes what it showed, and Undo puts it all back", async ({
  page,
  request,
}) => {
  // Grace's suggestion for R1 becomes a watched check.
  await open(page, `#/projects/${project.id}`);
  const r1 = page.getByRole("listitem", { name: /^R1/ });
  await r1.getByText("Advanced", { exact: true }).click({ timeout: 20_000 });
  await expect(r1.getByText("Suggested: Commands that run “npm”")).toBeVisible();
  await r1.getByRole("button", { name: "Use this" }).click();
  await expect(r1.getByText("Commands that run “npm”", { exact: true })).toBeVisible();

  // A fresh session runs npm install. Checks judge only calls made after
  // them, so its lines are stamped now.
  const sessions = (await (await request.get("/api/sessions", { headers: auth })).json()) as {
    title: string | null;
    source_file: string;
  }[];
  const sprite = sessions.find((session) => session.title === "Fix the sprite sheet");
  if (!sprite) throw new Error("the sprite sheet session wasn't found");
  const recordedIn = JSON.stringify(String.raw`C:\Users\Test User\Projects\Maple & Moss`).slice(
    1,
    -1,
  );
  const start = Date.now();
  let line = 0;
  const text = readFileSync(join(repo, "tests/fixtures/claude_code/verdict_ignored.jsonl"), "utf8")
    .replaceAll("\r\n", "\n")
    .replaceAll(recordedIn, JSON.stringify(project.path).slice(1, -1))
    .replace(
      /"timestamp":"[^"]+"/g,
      () => `"timestamp":"${new Date(start + line++).toISOString()}"`,
    );
  writeFileSync(join(dirname(sprite.source_file), `${IGNORED_SESSION}.jsonl`), text);
  await expect
    .poll(
      async () => {
        await request.post("/api/scan", { headers: auth });
        const response = await request.get("/api/incidents", { headers: auth });
        return ((await response.json()) as unknown[]).length;
      },
      { timeout: 30_000 },
    )
    .toBe(1);

  // Problems, then Why it broke.
  await open(page, "#/projects");
  await page.getByRole("link", { name: "Problems" }).click();
  await page
    .getByRole("link", { name: /^R1: Use pnpm, never npm\. Maple & Moss\. Ignored\./ })
    .click({ timeout: 20_000 });
  await expect(page.getByRole("heading", { level: 1 })).toContainText("although R1 says", {
    timeout: 20_000,
  });
  await expect(page.getByText("Ignored", { exact: true })).toBeVisible();
  await expect(page.getByText("R1 broke here")).toBeVisible();
  await page.getByText("Show evidence").click();
  await expect(page.getByText("npm install left-pad").first()).toBeVisible();

  // Fix it writes what the preview showed; Undo puts every file back.
  await expect(page.getByText(/^Turn on R1's block, so Grace stops/)).toBeVisible();
  await expect(page.getByText("Turn on R1's block in keep.toml", { exact: true })).toBeVisible();
  const before = snapshot(project.path);
  await page.getByRole("button", { name: "Fix it" }).click();
  await expect(
    page.getByText("I saved a check, and I'll tell you if this happens again."),
  ).toBeVisible({
    timeout: 20_000,
  });
  expect(readFileSync(join(project.path, ".claude", "settings.local.json"), "utf8")).toContain(
    "hook claude-code pre-tool-use",
  );
  expect(readFileSync(join(project.path, ".grace", "keep.toml"), "utf8")).toContain("block = true");
  expect(readdirSync(join(project.path, ".grace", "tests"))).toHaveLength(1);
  expect(readdirSync(join(project.path, ".grace", "incidents"))).toHaveLength(1);

  // Someone turns the block off in the file: Home says so, and leads back to
  // the fix. Once the check passes, it's gone.
  const keep = join(project.path, ".grace", "keep.toml");
  const fixed = readFileSync(keep, "utf8");
  writeFileSync(keep, fixed.replace("block = true", "block = false"));
  const problem = page.url();
  await request.post("/api/scan", { headers: auth });
  const scanning = async () =>
    (await (await request.get("/api/scan", { headers: auth })).json()).running;
  await expect.poll(scanning, { timeout: 20_000 }).toBe(false);
  await open(page, "#/home");
  const alert = page.getByRole("link", { name: /^R1 could be broken again in Maple & Moss\./ });
  await alert.click({ timeout: 20_000 });
  await expect(page).toHaveURL(problem);
  await expect(page.getByText(/^R1 no longer blocks/)).toBeVisible({ timeout: 20_000 });
  await expect(page.getByRole("button", { name: "Fix it" })).toBeVisible();
  writeFileSync(keep, fixed);
  await page.reload();
  await expect(page.getByText("Fixed.", { exact: true })).toBeVisible({ timeout: 20_000 });
  await open(page, "#/home");
  await expect(page.getByText("Where you left off")).toBeVisible();
  await expect(alert).toHaveCount(0);
  await open(page, problem.slice(problem.indexOf("#")));

  await page.getByRole("button", { name: "Undo" }).click();
  await expect(page.getByText("Undone. The problem is open again.")).toBeVisible({
    timeout: 20_000,
  });
  expectSameFiles(before, snapshot(project.path));
});

test("flag a turn that broke a rule, and see why", async ({ page }) => {
  await open(page, "#/sessions");
  await page.getByRole("link", { name: /Fix the sprite sheet/ }).click({ timeout: 20_000 });
  await page.getByRole("button", { name: "Turn 1 broke a rule" }).click({ timeout: 20_000 });
  await page.getByRole("combobox", { name: "Rule" }).selectOption("R2");
  await page
    .getByRole("textbox", { name: "What went wrong (optional)" })
    .fill("it edited a migration");
  await page.getByRole("button", { name: "Show why" }).click();
  await expect(page).toHaveURL(/#\/problems\/\d+$/);
  await expect(page.getByRole("heading", { level: 1 })).toContainText(
    "You flagged turn 1 as breaking R2",
    { timeout: 20_000 },
  );
  await expect(page.getByText("Your note: it edited a migration")).toBeVisible();
});

test("turn on a block from Advanced, then undo it from Connections", async ({ page }) => {
  const settings = join(project.path, ".claude", "settings.local.json");
  const before = snapshot(project.path);
  await open(page, `#/projects/${project.id}`);
  const r1 = page.getByRole("listitem", { name: /^R1/ });
  await r1.getByText("Advanced", { exact: true }).click({ timeout: 20_000 });
  await r1.getByRole("switch", { name: "Refuse calls that break R1" }).click();
  await expect(r1.getByText("Turn on R1's block in keep.toml", { exact: true })).toBeVisible();
  // Nothing is written before the yes.
  expect(existsSync(settings)).toBe(false);
  await r1.getByRole("button", { name: "Turn on" }).click();
  await expect(r1.getByText("Done. I'll refuse calls that break R1.")).toBeVisible({
    timeout: 20_000,
  });
  expect(readFileSync(settings, "utf8")).toContain("hook claude-code pre-tool-use");
  await expect(r1.getByRole("switch", { name: "Refuse calls that break R1" })).toBeChecked();

  // Connections shows the change as one entry, with one Undo.
  await open(page, "#/connections");
  const entry = page
    .getByRole("listitem")
    .filter({ hasText: "Refuse calls that break R1 before Claude Code runs them." });
  await entry
    .getByRole("button", { name: "Undo: Refuse calls that break R1 before Claude Code runs them." })
    .click({ timeout: 20_000 });
  await expect(entry.getByText("Undone", { exact: true })).toBeVisible({ timeout: 20_000 });
  expectSameFiles(before, snapshot(project.path));
});

// WCAG 2.2 AA for the new screens with a problem listed (accessibility.spec.ts
// covers Problems while it's still empty).
const screens: {
  name: string;
  go: (page: Page) => Promise<void>;
  ready: (page: Page) => ReturnType<Page["getByText"]>;
}[] = [
  {
    name: "Problems",
    go: (page) => open(page, "#/problems"),
    ready: (page) => page.getByRole("link", { name: /^R1: Use pnpm, never npm\./ }),
  },
  {
    name: "Why it broke",
    go: async (page) => {
      await open(page, "#/problems");
      await page
        .getByRole("link", { name: /^R1: Use pnpm, never npm\./ })
        .click({ timeout: 20_000 });
    },
    ready: (page) => page.getByRole("button", { name: "Fix it" }),
  },
];

for (const colorScheme of ["light", "dark"] as const) {
  test(`problems have enough contrast (${colorScheme})`, async ({ page }) => {
    await page.emulateMedia({ colorScheme });
    const found: Record<string, string[]> = {};
    for (const screen of screens) {
      await screen.go(page);
      await expect(screen.ready(page)).toBeVisible({ timeout: 20_000 });
      if (screen.name === "Why it broke") {
        await page.getByText("Show evidence").click();
        await expect(page.getByText("npm install left-pad").first()).toBeVisible();
      }
      const problems = await page.evaluate(contrastProblems);
      if (problems.length > 0) found[screen.name] = problems;
    }
    expect(found).toEqual({});
  });
}

for (const width of [480, 320]) {
  test(`problems fit ${width} px without sideways scrolling`, async ({ page }) => {
    await page.setViewportSize({ width, height: 640 });
    const overflows: Record<string, number> = {};
    for (const screen of screens) {
      await screen.go(page);
      await expect(screen.ready(page)).toBeAttached({ timeout: 20_000 });
      const overflow = await page.evaluate(
        () => document.documentElement.scrollWidth - document.documentElement.clientWidth,
      );
      if (overflow > 0) overflows[screen.name] = overflow;
    }
    expect(overflows, "pixels each screen scrolls sideways").toEqual({});
  });
}

test("problems have their own titles", async ({ page }) => {
  const titles: Record<string, string> = {};
  for (const screen of screens) {
    await screen.go(page);
    await expect(screen.ready(page)).toBeVisible({ timeout: 20_000 });
    titles[screen.name] = await page.title();
  }
  expect(titles).toEqual({ Problems: "Problems · Grace", "Why it broke": "Why it broke · Grace" });
});
