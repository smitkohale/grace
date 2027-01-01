import { readFileSync } from "node:fs";
import { join } from "node:path";
import { type BrowserContext, test as base, chromium, expect, type Page } from "@playwright/test";
import type { SiteId } from "../lib/contract.ts";
import { startStandIn } from "../stand-in/server.ts";

export const BUILT = join(import.meta.dirname, "../.output/chrome-mv3");
const PAGES = join(import.meta.dirname, "../stand-in/pages");
export const CHATS: Record<SiteId, string> = {
  chatgpt: "https://chatgpt.com/c/a1-b2",
  claude: "https://claude.ai/chat/a1-b2",
  gemini: "https://gemini.google.com/app/a1b2",
};

type StandIn = Awaited<ReturnType<typeof startStandIn>>;

/** A Chromium with the built extension, a stand-in Grace, and made-up sites. */
export const test = base.extend<{
  grace: StandIn;
  context: BrowserContext;
  /** Opens the popup for a page, as a click on the extension would. */
  popupFor: (page: Page) => Promise<Page>;
}>({
  // biome-ignore lint/correctness/noEmptyPattern: Playwright needs the braces
  grace: async ({}, use) => {
    const grace = await startStandIn(24723);
    await use(grace);
    await grace.close();
  },
  // biome-ignore lint/correctness/noEmptyPattern: Playwright needs the braces
  context: async ({}, use) => {
    const context = await chromium.launchPersistentContext("", {
      headless: true,
      // GRACE_CHROMIUM names a Chromium to use instead of the one Playwright installs.
      ...(process.env.GRACE_CHROMIUM
        ? { executablePath: process.env.GRACE_CHROMIUM }
        : { channel: "chromium" }),
      args: [
        `--disable-extensions-except=${BUILT}`,
        `--load-extension=${BUILT}`,
        // Nothing here may reach a real site.
        "--no-proxy-server",
        "--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1",
      ],
    });
    for (const [site, address] of Object.entries(CHATS)) {
      await context.route(`${new URL(address).origin}/**`, (route) => {
        const script = new URL(route.request().url()).pathname === "/editor.js";
        const body = readFileSync(join(PAGES, script ? "editor.js" : `${site}.html`), "utf8");
        return route.fulfill({ contentType: script ? "text/javascript" : "text/html", body });
      });
    }
    await use(context);
    await context.close();
  },
  popupFor: async ({ context }, use) => {
    const list = await context.newPage();
    await list.goto("chrome://extensions");
    const id = await list.evaluate(async () => {
      // biome-ignore lint/suspicious/noExplicitAny: only this page has it
      const [grace] = await (globalThis as any).chrome.developerPrivate.getExtensionsInfo();
      return grace.id as string;
    });
    await list.close();
    await use(async (page) => {
      // The popup opens in a tab of its own here. It loads behind the chat's
      // tab, so the chat is the open tab, as it is for the real popup.
      const popup = await context.newPage();
      await page.bringToFront();
      await popup.goto(`chrome-extension://${id}/popup.html`);
      return popup;
    });
  },
});

// The buttons are pressed by keyboard: a click waits for a tab in the
// background to be drawn, which takes a second, and this shows the keys work.
export async function pair(popup: Page, grace: StandIn) {
  await popup.getByLabel("Code from Grace").fill(grace.showCode());
  await popup.getByRole("button", { name: "Pair", exact: true }).press("Enter");
  await expect(popup.getByRole("button", { name: "Unpair this browser" })).toBeVisible();
}

export { expect };
