import { renameSync, rmSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";
import { type APIRequestContext, expect, test } from "@playwright/test";
import { contrastProblems } from "./contrast";
import { open } from "./open";

// A check that fails for real: a file sits where Claude Code keeps its
// sessions, so they can't be listed. Everything is put back at the end.

const auth = { Authorization: "Bearer e2e-token" };

/**
 * Where Claude Code's sessions are in the throwaway home that `serve.mjs`
 * made. It never answers with a folder anywhere else: this test moves it away.
 */
async function throwawaySessions(request: APIRequestContext): Promise<string> {
  const get = async (path: string) => (await request.get(path, { headers: auth })).json();
  await request.post("/api/scan", { headers: auth });
  // Windows can't move a folder while one of its files is being read.
  await expect.poll(async () => (await get("/api/scan")).running, { timeout: 20_000 }).toBe(false);
  const [project] = await get("/api/projects");
  expect(project?.path).toMatch(/[\\/]grace e2e [^\\/]+[\\/]Test User[\\/]Projects[\\/][^\\/]+$/);
  return resolve(project.path, "../../.claude/projects");
}

test("a failed check says so, and clears once trying again works", async ({ page, request }) => {
  const sessions = await throwawaySessions(request);
  const away = `${sessions} away`;
  const alert = page.getByRole("alert");
  const allClear = page.getByText(/^No problems found\./);

  renameSync(sessions, away);
  writeFileSync(sessions, "");
  try {
    await open(page, "#/problems");
    await expect(alert).toHaveText(
      "I couldn't read all of Claude Code's session files, so what you see here may be out of date. Your data is safe.",
      { timeout: 20_000 },
    );
    await expect(allClear).toBeHidden();
    const why = page.getByText(/couldn't list/);
    await expect(why).toBeHidden();
    await page.getByText("Show details").click();
    await expect(why).toBeVisible();

    for (const colorScheme of ["light", "dark"] as const) {
      await page.emulateMedia({ colorScheme });
      expect(await page.evaluate(contrastProblems), colorScheme).toEqual([]);
    }
    // WCAG's reflow test: the path in the details mustn't widen the page.
    await page.setViewportSize({ width: 320, height: 640 });
    const sideways = await page.evaluate(
      () => document.documentElement.scrollWidth - document.documentElement.clientWidth,
    );
    expect(sideways, "pixels the page scrolls sideways").toBeLessThanOrEqual(0);

    // Trying again with nothing changed says so again, as a new alert that
    // screen readers read out. It comes once that try has ended.
    await alert.evaluate((first) => first.setAttribute("data-first", ""));
    await page.getByRole("button", { name: "Try again" }).click();
    await expect(alert).not.toHaveAttribute("data-first");
  } finally {
    rmSync(sessions);
    renameSync(away, sessions);
  }

  await page.getByRole("button", { name: "Try again" }).click();
  await expect(allClear).toBeVisible({ timeout: 20_000 });
  await expect(alert).toBeHidden();
});
