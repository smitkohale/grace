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
        // Lets a test press the extension's button: see popupFor.
        "--enable-unsafe-extension-debugging",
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
      // A press on the extension's button gives it this one tab (activeTab).
      await page.bringToFront();
      await press(context, id, page.url());
      // The popup that opened is out of Playwright's reach, so the tests use one
      // in a tab of its own. It loads behind the chat's tab, so the chat is the
      // open tab, as it is for the real popup.
      const popup = await context.newPage();
      await page.bringToFront();
      await popup.goto(`chrome-extension://${id}/popup.html`);
      return popup;
    });
  },
});

/** Presses the extension's button on a tab, and closes the popup that opens. */
async function press(context: BrowserContext, id: string, url: string) {
  const browser = await context.browser()?.newBrowserCDPSession();
  if (!browser) throw new Error("This Chromium can't press the button.");
  const { targetInfos } = await browser.send("Target.getTargets", { filter: [{ type: "tab" }] });
  const tab = targetInfos.find((target) => target.url === url);
  if (!tab) throw new Error(`No tab shows ${url}.`);
  // Playwright's types don't have this command yet.
  const send = browser.send as unknown as (command: string, about: object) => Promise<unknown>;
  await send.call(browser, "Extensions.triggerAction", { id, targetId: tab.targetId });
  const opened = async () => {
    const all = (await browser.send("Target.getTargets")).targetInfos;
    return all.find((target) => target.url === `chrome-extension://${id}/popup.html`);
  };
  await expect.poll(opened).toBeTruthy();
  const popup = await opened();
  if (popup) await browser.send("Target.closeTarget", { targetId: popup.targetId });
  await expect.poll(opened).toBeFalsy();
  await browser.detach();
}

// The buttons are pressed by keyboard: a click waits for a tab in the
// background to be drawn, which takes a second, and this shows the keys work.
export async function pair(popup: Page, grace: StandIn) {
  await popup.getByLabel("Code from Grace").fill(grace.showCode());
  await popup.getByRole("button", { name: "Agree and pair" }).press("Enter");
  await expect(popup.getByRole("button", { name: "Unpair this browser" })).toBeVisible();
}

export { expect };
