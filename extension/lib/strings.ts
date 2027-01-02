// Every word the popup shows (docs/DESIGN.md §4).
import type { SiteId } from "./contract.ts";
import type { Trouble } from "./grace.ts";

export const SITE_NAMES: Record<SiteId, string> = {
  chatgpt: "ChatGPT",
  claude: "Claude",
  gemini: "Gemini",
};

export const strings = {
  name: "Grace",
  wait: "One moment…",
  tryAgain: "Try again",

  pairTitle: "Pair with Grace",
  pairHow:
    "Open the Grace app on this computer, go to Settings, and choose Pair a browser. Then type the code it shows.",
  code: "Code from Grace",
  aboutTitle: "What I read, and where it goes",
  aboutInsert:
    "Add my project info puts your rules, decisions and where you left off in the chat box. You read it and send it yourself.",
  aboutSave:
    "Save this chat reads the open chat: its messages, title and address. They go to the Grace app on this computer, and nowhere else. Grace keeps the chat and can quote it in your project info.",
  aboutWhen: "I do each one only when you press its button.",
  pair: "Agree and pair",
  sixDigits: "The code has six digits. Check it in Grace, then try again.",
  unpair: "Unpair this browser",
  unpairedHereOnly:
    "I forgot the pairing here, but couldn't tell Grace. To end it there too, open Settings in the Grace app.",

  elsewhere: "Open a chat on ChatGPT, Claude or Gemini, then click me again.",
  project: "Project",
  noProject: "No project",
  noProjects: "There are no projects in Grace yet, so there's no project info to add.",
  pickProject: "Pick a project to add its info.",
  insert: "Add my project info",
  look: "See what goes in",
  hide: "Hide what goes in",
  save: "Save this chat",
  undo: "Undo",
  copy: "Copy it instead",

  inserted: "Your project info is in the chat box. Read it, then send it yourself.",
  copied: "Copied. Paste it into the chat box.",
  copyFailed: "I couldn't copy it. Choose See what goes in, and copy it from there.",
  saved: (count: number, project: string) =>
    `Saved ${count} messages to ${project}. That's what this page has loaded. If the chat is longer, scroll up and save it again.`,
  undone: "Done. I took that save back.",
};

/** What went wrong between the popup and Grace, and what to do. */
export const troubles: Record<Trouble, string> = {
  unreachable: "I can't reach Grace on this computer. Open the Grace app, then try again.",
  timeout: "Grace didn't answer in time. Open the Grace app, then try again.",
  "not-grace":
    "I got an answer I don't understand from where Grace should be. Restart the Grace app, then try again.",
  "bad-code":
    "That code didn't work. A code lasts five minutes and works once. Get a new one in Grace, then try again.",
  unpaired: "Grace doesn't know this browser any more. Pair it again to carry on.",
  refused: "Grace didn't accept this browser. Unpair it here, then pair it again.",
  gone: "That project isn't in Grace any more. Close this window, open it again and pick another.",
  "too-big": "This chat is too big for Grace, so nothing was saved.",
  failed: "Something went wrong in Grace. Your data is safe. Try again in a moment.",
};
export const tooOld =
  "This Grace is too old for the extension. Update the Grace app, then try again.";
export const maybeSaved =
  "Grace didn't answer in time, so I can't tell whether the chat was saved. Look in the Grace app before you try again.";

/** What went wrong on the page, and what to do. */
export const pageProblems = {
  empty: () => "There's nothing to save yet. Start the chat first.",
  "unknown-page": (site: string) =>
    `I don't recognise this page, so I saved nothing. If it's still loading, try again in a moment. If not, ${site} may have changed its page, and I need an update.`,
  "one-side": (site: string) =>
    `I can see only one side of this chat, so I saved nothing. If ${site} is still answering, try again when it's done. If not, its page may have changed, and I need an update.`,
  "no-box": (site: string) =>
    `I can't find the chat box on this page, so I put nothing in. If the page is still loading, try again in a moment. If not, ${site} may have changed it, and I need an update.`,
  "not-whole": () =>
    "Your project info didn't go in properly. Check what's in the chat box, or copy the info and paste it.",
  "no-page": () => "I can't get into this page. Reload it, then try again.",
};
