import { expect, type Page, test } from "@playwright/test";
import { contrastProblems } from "./contrast";
import { open } from "./open";

// What only the desktop window shows: the note that closing it doesn't stop
// Grace. The page thinks it's in the app, and this file answers its commands.
// accessibility.spec.ts checks every other part of these screens.

async function openInTheApp(page: Page) {
  await page.addInitScript(() => {
    const invoke = async (command: string) =>
      command === "api_info" ? { base_url: "", token: "e2e-token" } : null;
    Object.assign(window, { __TAURI_INTERNALS__: { invoke } });
  });
  await open(page, "#/projects");
  await expect(page.getByRole("note")).toBeVisible({ timeout: 20_000 });
}

for (const colorScheme of ["light", "dark"] as const) {
  test(`the tray note has enough contrast (${colorScheme})`, async ({ page }) => {
    await page.emulateMedia({ colorScheme });
    await openInTheApp(page);
    expect(await page.evaluate(contrastProblems)).toEqual([]);
  });
}

// The app's smallest window, the same at 200% zoom, and WCAG's reflow test.
for (const [width, height] of [
  [960, 640],
  [480, 320],
  [320, 640],
] as const) {
  test(`the tray note fits a ${width} by ${height} window`, async ({ page }) => {
    await page.setViewportSize({ width, height });
    await openInTheApp(page);
    const overflow = await page.evaluate(
      () => document.documentElement.scrollWidth - document.documentElement.clientWidth,
    );
    expect(overflow, "pixels the page scrolls sideways").toBeLessThanOrEqual(0);
    await expect(page.getByRole("note")).toBeInViewport({ ratio: 1 });
    await expect(page.getByRole("link", { name: "Projects" }).first()).toBeInViewport();
    await expect(page.getByRole("heading", { name: "Projects" })).toBeInViewport();
  });
}

test("the tray note goes away for good with the keyboard", async ({ page }) => {
  await openInTheApp(page);
  await page.getByRole("button", { name: "Got it" }).press("Enter");
  await expect(page.getByRole("note")).toHaveCount(0);
  await page.reload();
  await expect(page.getByRole("link", { name: "Projects" }).first()).toBeVisible();
  await expect(page.getByRole("note")).toHaveCount(0);
});
