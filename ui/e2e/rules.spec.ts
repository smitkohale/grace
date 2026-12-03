import { readFileSync } from "node:fs";
import { join } from "node:path";
import { expect, type Page, test } from "@playwright/test";

// M1's done-when, end to end: set up rules, see a rule lost at compaction,
// connect AGENTS.md, and undo it byte for byte. Runs before the other specs
// (see playwright.config.ts), so the fixture project starts with no rules.

const auth = { Authorization: "Bearer e2e-token" };

async function open(page: Page, hash: string) {
  await page.goto("/#token=e2e-token");
  await page.evaluate((target) => {
    location.hash = target;
  }, hash);
}

test("set up rules, see R2 lost at compaction, connect AGENTS.md and undo it", async ({
  page,
  request,
}) => {
  await request.post("/api/scan", { headers: auth });
  await expect
    .poll(async () => {
      const projects = await (await request.get("/api/projects", { headers: auth })).json();
      return (projects as unknown[]).length;
    })
    .toBe(1);
  const [project] = (await (await request.get("/api/projects", { headers: auth })).json()) as {
    id: number;
    path: string;
  }[];
  if (!project) throw new Error("the fixture project wasn't found");
  const agentsFile = join(project.path, "AGENTS.md");
  const original = readFileSync(agentsFile);

  // Set up: rules found in AGENTS.md and CLAUDE.md arrive ticked.
  await open(page, "#/projects");
  await page.getByRole("link", { name: /Maple & Moss/ }).click();
  await expect(page.getByText("No rules yet for this project.")).toBeVisible({ timeout: 20_000 });
  await page.getByRole("checkbox", { name: "Keep: Prefer small commits." }).uncheck();
  await page.getByRole("switch", { name: "Notify me if R2 is lost" }).click();
  await page.getByRole("button", { name: "Save rules" }).click();

  // The delivery check: R2 lost after the compaction in "Wire up the build".
  const r2 = page.getByRole("listitem", { name: /^R2/ });
  await expect(r2.getByText("Lost", { exact: true })).toBeVisible({ timeout: 20_000 });
  await expect(page.getByRole("listitem", { name: /^R1/ }).getByText("Reached")).toBeVisible();
  await expect(page.getByText("Checked in “Wire up the build”")).toBeVisible();
  await r2.getByText("Show evidence").click();
  await expect(
    r2.getByText("Context compacted at line 11. First request after it: line 17."),
  ).toBeVisible();

  // Connect: only AGENTS.md, after seeing the change.
  await page.getByRole("link", { name: "Review changes" }).click();
  await expect(page.getByText(/Add a rules block with 2 rules to AGENTS\.md/)).toBeVisible();
  await page.getByRole("checkbox", { name: "Change CLAUDE.md" }).uncheck();
  await page.getByRole("button", { name: "Connect" }).click();
  // AGENTS.md is done; the CLAUDE.md import is still offered.
  await expect(
    page.getByText("AGENTS.md has your latest rules, but CLAUDE.md doesn't load it yet."),
  ).toBeVisible({ timeout: 20_000 });
  const connected = readFileSync(agentsFile, "utf8");
  expect(connected).toContain("<!-- grace:begin");
  expect(connected).toContain("- [R2] Never edit files in migrations/.");
  expect(connected.startsWith(original.toString("utf8"))).toBe(true);

  // Undo from Connections puts the file back exactly.
  await open(page, "#/connections");
  await page.getByRole("button", { name: /Undo: Add a rules block/ }).click();
  await expect(page.getByText("Undone")).toBeVisible();
  expect(readFileSync(agentsFile).equals(original)).toBe(true);
});
