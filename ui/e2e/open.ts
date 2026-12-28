import type { Page } from "@playwright/test";

/**
 * Opens a screen of the app the way the browser does with Grace's link. The
 * start screen sends people to setup or Home once Grace answers; moving on
 * before that can race it and lose, so this waits for it first.
 */
export async function open(page: Page, hash: string) {
  await page.goto("/#token=e2e-token");
  await page.waitForURL(/#\/(welcome|home)$/);
  await page.evaluate((target) => {
    location.hash = target;
  }, hash);
}
