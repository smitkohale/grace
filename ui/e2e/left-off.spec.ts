import { existsSync, readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { expect, type Page, test } from "@playwright/test";
import { expectSameFiles, snapshot } from "./files";

// M3's done-when, end to end: after setup, Home answers "where was I?" in
// under a second. Then the Tasks tab, and the note for new sessions with its
// Undo. Runs after the other screens (see playwright.config.ts), since they
// need setup unfinished and only their own tasks.

const auth = { Authorization: "Bearer e2e-token" };
const card = (page: Page) => page.getByRole("region", { name: "Maple & Moss" });

test.describe.configure({ mode: "serial" });

test("after setup, Home says where I was, in under a second", async ({ page, request }) => {
  await request.put("/api/config", { headers: auth, data: { onboarding_done: false } });
  await page.addInitScript(() => {
    const timed = window as Window & { first_card?: number };
    new MutationObserver((_, observer) => {
      const headings = [...document.querySelectorAll("h2")];
      if (headings.some((heading) => heading.textContent === "Maple & Moss")) {
        timed.first_card = performance.now();
        observer.disconnect();
      }
    }).observe(document, { childList: true, subtree: true });
  });
  await page.goto("/#token=e2e-token");
  await page.getByRole("button", { name: "Let's go" }).click();
  await page.getByRole("button", { name: "Continue" }).click({ timeout: 20_000 });
  await page.getByRole("button", { name: "Skip setup" }).click();

  await expect(page).toHaveURL(/#\/home$/);
  await expect(card(page).getByText(/^Claude Code · /)).toBeVisible({ timeout: 20_000 });
  await expect(card(page).getByRole("link", { name: "“Keep going”" })).toBeVisible();
  await expect(card(page).getByRole("link", { name: "Fix the loader" })).toBeVisible();
  await expect(card(page).getByText("Carry on with “Fix the loader”.")).toBeVisible();

  // Opening Grace again: from nothing to the card, by the page's own clock.
  await page.reload();
  await expect(card(page)).toBeVisible();
  const ms = await page.evaluate(() => (window as Window & { first_card?: number }).first_card);
  test.info().annotations.push({ type: "Home's first card", description: `${ms?.toFixed(0)} ms` });
  expect(ms).toBeLessThan(1_000);
});

test("the Tasks tab has the AI's tasks and mine", async ({ page }) => {
  await page.goto("/#token=e2e-token");
  await card(page).getByRole("link", { name: "Open project Maple & Moss" }).click();
  const tabs = page.getByRole("navigation", { name: "Project" });
  await tabs.getByRole("link", { name: "Tasks" }).click();

  // One of mine shows on Home until it's done.
  await page.getByRole("textbox", { name: "Add a task" }).fill("Order the autumn teas");
  await page.getByRole("button", { name: "Add", exact: true }).click();
  const mine = page.getByRole("checkbox", { name: "Order the autumn teas" });
  await expect(mine).not.toBeChecked();
  const home = page.getByRole("navigation", { name: "Main" }).getByRole("link", { name: "Home" });
  await home.click();
  await expect(card(page).getByText("Order the autumn teas")).toBeVisible();
  await page.goBack();
  await mine.click();
  await expect(mine).toBeChecked();
  await home.click();
  await expect(card(page).getByText("Order the autumn teas")).toHaveCount(0);

  // Deleting has an Undo.
  await page.goBack();
  await page.getByRole("button", { name: "Delete “Order the autumn teas”" }).click();
  await expect(mine).toHaveCount(0);
  await page.getByRole("button", { name: "Undo" }).click();
  await expect(mine).toBeChecked();

  // An AI's task opens its session where the task was set.
  await page.getByRole("link", { name: "Fix the loader" }).click();
  await expect(page.getByText("Starting at line 9.")).toBeVisible();
});

test("new sessions can be told where I left off, and Undo takes it back", async ({
  page,
  request,
}) => {
  const projects = (await (await request.get("/api/projects", { headers: auth })).json()) as {
    name: string;
    path: string;
  }[];
  const project = projects.find(({ name }) => name === "Maple & Moss");
  if (!project) throw new Error("the fixture project wasn't found");
  const settings = join(project.path, ".claude", "settings.local.json");
  const briefs = join(project.path, "..", "..", "..", "grace", "briefs");
  const before = snapshot(project.path);

  await page.goto("/#token=e2e-token");
  await card(page).getByRole("link", { name: "Open project Maple & Moss" }).click();
  await expect(
    page.getByRole("link", { name: "Worked on “Wire up the build” in Claude Code" }),
  ).toBeVisible();
  const brief = page.getByRole("switch", { name: "Tell new sessions where you left off" });
  await expect(brief).not.toBeChecked();
  await page.getByText("What the note says now").click();
  await expect(page.getByText("Keep going", { exact: false }).last()).toBeVisible();

  // The change is shown first, and nothing is written before the yes.
  await brief.click();
  await expect(page.getByText("settings.local.json").first()).toBeVisible();
  expect(existsSync(settings)).toBe(false);
  await page.getByRole("button", { name: "Turn on" }).click();
  // Grace says this only once the note came back from her hook.
  await expect(
    page.getByText("Done. The next session in this project starts with the note."),
  ).toBeVisible({ timeout: 20_000 });
  await expect(brief).toBeChecked();
  expect(readFileSync(settings, "utf8")).toContain("hook claude-code session-start");
  const [note] = readdirSync(briefs);
  if (!note) throw new Error("no brief was written");
  expect(readFileSync(join(briefs, note), "utf8")).toContain("Keep going");

  await page.getByRole("button", { name: "Undo" }).click();
  await expect(page.getByText("Undone.")).toBeVisible();
  await expect(brief).not.toBeChecked();
  expectSameFiles(before, snapshot(project.path));
  expect(readdirSync(briefs)).toHaveLength(0);
});
