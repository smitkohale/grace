// Reads the chat on a page, and puts text in its chat box. lib/sites/ has what
// differs per site. This runs inside the page, and only after a click in the
// popup. It never sends: it presses no key and clicks nothing.
import type { Chat, Message, SiteId } from "./contract.ts";
import { textOf } from "./text.ts";

/** What Grace needs to know about one site. Each selector can go out of date. */
export interface Site {
  id: SiteId;
  /** The chat box. */
  box: string;
  /** What the person wrote, and what the AI answered: one element per message. */
  user: string;
  assistant: string;
  /** Parts of a message that aren't the message. */
  skip?: string;
  /** Finds the chat's id in the address. */
  chatId: RegExp;
}

export type Reading = { chat: Chat } | { problem: "empty" | "unknown-page" | "one-side" };
export type Insertion = { done: true } | { problem: "no-box" | "not-whole" };
export interface Page {
  read(address: URL): Reading;
  insert(text: string): Promise<Insertion>;
}

const NO_TEXT = "[No text: a picture or a file]";
/** The site's name, which it adds to the page's title. */
const SITE_NAME = /\s+[-|–—]\s+(ChatGPT|Claude|Gemini|Google Gemini)$/;

/** Only letters: an editor may turn spaces, dashes or numbers into something else. */
function letters(text: string | null): string {
  return (text ?? "").replace(/\P{L}/gu, "");
}

export function adapterFor(site: Site): Page {
  return {
    read(address) {
      const chatId = site.chatId.exec(address.pathname)?.[1] ?? null;
      const all = `${site.user}, ${site.assistant}`;
      const messages = [...document.querySelectorAll(all)]
        .filter((element) => !element.parentElement?.closest(all))
        .map(
          (element): Message => ({
            role: element.matches(site.user) ? "user" : "assistant",
            text: textOf(element, site.skip) || NO_TEXT,
          }),
        );
      if (!messages.length) {
        const isNew = !chatId && document.querySelector(site.box);
        return { problem: isNew ? "empty" : "unknown-page" };
      }
      if (new Set(messages.map((message) => message.role)).size < 2) return { problem: "one-side" };
      return {
        chat: {
          site: site.id,
          chat_id: chatId,
          url: address.origin + address.pathname,
          title: document.title.replace(SITE_NAME, ""),
          messages,
        },
      };
    },

    async insert(text) {
      const box = [...document.querySelectorAll<HTMLElement>(site.box)].find(
        (element) => element.getClientRects().length > 0,
      );
      if (!box) return { problem: "no-box" };
      const before = letters(box.textContent);
      const hasDraft = box.textContent?.trim();
      box.focus();
      const end = document.createRange();
      end.selectNodeContents(box);
      end.collapse(false);
      const selection = getSelection();
      selection?.removeAllRanges();
      selection?.addRange(end);
      const plain = text.replace(/\r\n?/g, "\n").trim();
      // Deprecated, but it's the one way that every editor takes as typing, so
      // the site notices the text and Ctrl+Z takes it out again.
      document.execCommand("insertText", false, hasDraft ? `\n\n${plain}` : plain);
      // Editors look at what changed a moment later, and may refuse it.
      await new Promise((resolve) => setTimeout(resolve, 150));
      const after = letters(box.textContent);
      const wanted = letters(plain);
      const whole = after.endsWith(wanted) && after.length >= before.length + wanted.length;
      return whole ? { done: true } : { problem: "not-whole" };
    },
  };
}
