// The popup's way out: the browser, the open page, and Grace.
import { browser } from "wxt/browser";
import type { Kept, OpenTab, Outside } from "../entrypoints/popup/App.tsx";
import type { SiteId } from "./contract.ts";
import { connect, pair } from "./grace.ts";

const HOSTS: Record<string, SiteId> = {
  "chatgpt.com": "chatgpt",
  "claude.ai": "claude",
  "gemini.google.com": "gemini",
};

/** Editors undo edits made within a second of each other as one. */
const UNDO_GAP = 1100;

const memory = browser.storage.local;

/** Puts the site's adapter into the page, then asks it for something. */
async function inPage<Args extends unknown[], Result>(
  tab: OpenTab,
  ask: (...args: Args) => Result,
  args: Args,
): Promise<Awaited<Result> | { problem: "no-page" }> {
  const target = { tabId: tab.id };
  try {
    await browser.scripting.executeScript({ target, files: [`/${tab.site}.js`] });
    const [answer] = await browser.scripting.executeScript({ target, func: ask, args });
    return (answer?.result as Awaited<Result> | undefined) ?? { problem: "no-page" };
  } catch {
    return { problem: "no-page" };
  }
}

export const outside: Outside = {
  pair: (code) => pair(code),
  connect: (token) => connect(token),
  recall: () => memory.get<Kept>(["token", "project"]),
  async remember(more) {
    // Keeps the token from scripts inside pages.
    await memory.setAccessLevel({ accessLevel: "TRUSTED_CONTEXTS" });
    await memory.set(more);
  },
  forget: () => memory.clear(),
  async openTab() {
    const [tab] = await browser.tabs.query({ active: true, currentWindow: true });
    // The press that opened the popup lets it see this one tab. On other sites it stops here.
    if (tab?.id === undefined || !tab.url) return null;
    const { protocol, hostname } = new URL(tab.url);
    const site = protocol === "https:" ? HOSTS[hostname] : undefined;
    return site ? { id: tab.id, site } : null;
  },
  // These two functions are sent into the page, so they can use nothing from here.
  async insert(tab, text) {
    // What the person typed came before the popup opened. Waiting until that's
    // a step of its own lets Ctrl+Z take out the project info and leave their words.
    await new Promise((resolve) => setTimeout(resolve, UNDO_GAP - performance.now()));
    return inPage(tab, (words: string) => globalThis.gracePage.insert(words), [text]);
  },
  read: (tab) => inPage(tab, () => globalThis.gracePage.read(new URL(location.href)), []),
  copy: (text) => navigator.clipboard.writeText(text),
};
