import { readFileSync } from "node:fs";
import { join } from "node:path";
import { beforeEach, expect, test } from "vitest";
import type { SiteId } from "../lib/contract.ts";
import { adapterFor } from "../lib/page.ts";
import { chatgpt } from "../lib/sites/chatgpt.ts";
import { claude } from "../lib/sites/claude.ts";
import { gemini } from "../lib/sites/gemini.ts";

function open(site: SiteId) {
  const html = readFileSync(join(import.meta.dirname, `../stand-in/pages/${site}.html`), "utf8");
  const page = new DOMParser().parseFromString(html, "text/html");
  document.title = page.title;
  document.body.innerHTML = page.body.innerHTML;
}
const at = (url: string) => new URL(url);

beforeEach(() => {
  document.body.innerHTML = "";
  document.title = "";
});

test("reads a chat on chatgpt.com", () => {
  open("chatgpt");
  expect(adapterFor(chatgpt).read(at("https://chatgpt.com/g/g-1/c/a1-b2?model=x#end"))).toEqual({
    chat: {
      site: "chatgpt",
      chat_id: "a1-b2",
      url: "https://chatgpt.com/g/g-1/c/a1-b2",
      title: "Spring menu",
      messages: [
        { role: "user", text: "Write a menu.\nKeep it short." },
        {
          role: "assistant",
          text: [
            "## Menu",
            "",
            "Two dishes & a drink:",
            "",
            "- Soup",
            "- Bread",
            "",
            "```",
            "<ul>",
            "  <li>Soup</li>",
            "</ul>",
            "```",
          ].join("\n"),
        },
        { role: "user", text: "[No text: a picture or a file]" },
        { role: "assistant", text: "A nice photo of soup." },
      ],
    },
  });
});

test("reads a chat on claude.ai", () => {
  open("claude");
  expect(adapterFor(claude).read(at("https://claude.ai/chat/c-9"))).toEqual({
    chat: {
      site: "claude",
      chat_id: "c-9",
      url: "https://claude.ai/chat/c-9",
      title: "Spring menu",
      messages: [
        { role: "user", text: "Write a menu.\n\nKeep it short." },
        { role: "assistant", text: "Two dishes:\n\n1. Soup\n2. Bread" },
        { role: "user", text: "Thanks" },
        { role: "assistant", text: "You're welcome." },
      ],
    },
  });
});

test("reads a chat on gemini.google.com, without the model's thinking", () => {
  open("gemini");
  expect(adapterFor(gemini).read(at("https://gemini.google.com/app/77"))).toEqual({
    chat: {
      site: "gemini",
      chat_id: "77",
      url: "https://gemini.google.com/app/77",
      title: "Spring menu",
      messages: [
        { role: "user", text: "Write a menu.\n\nKeep it short." },
        { role: "assistant", text: "Soup.\n\nBread." },
      ],
    },
  });
});

test("a message inside another counts once", () => {
  document.body.innerHTML = `<div data-testid="user-message">Hi</div>
    <div class="font-claude-response"><div class="font-claude-response">Hello</div></div>`;
  const read = adapterFor(claude).read(at("https://claude.ai/chat/1"));
  expect(read).toMatchObject({ chat: { messages: [{ text: "Hi" }, { text: "Hello" }] } });
});

test("a formula is kept as it was written, once", () => {
  document.body.innerHTML = `<div data-message-author-role="user">Area?</div>
    <div data-message-author-role="assistant"><p>It is <span class="katex"><math><semantics>
    <mrow><mi>x</mi><mn>2</mn></mrow><annotation encoding="application/x-tex">x^2</annotation>
    </semantics></math><span aria-hidden="true">x2</span></span>.</p></div>`;
  const read = adapterFor(chatgpt).read(at("https://chatgpt.com/c/1"));
  expect(read).toMatchObject({ chat: { messages: [{}, { text: "It is $x^2$." }] } });
});

test("a code viewer keeps its lines", () => {
  document.body.innerHTML = `<div data-message-author-role="user">Code?</div>
    <div data-message-author-role="assistant"><pre><div>js<button>Copy</button></div>
    <div><pre class="cm-content"><span>let a;</span><br><span>  let b;</span></pre></div></pre></div>`;
  const read = adapterFor(chatgpt).read(at("https://chatgpt.com/c/1"));
  const text = ["```", "let a;", "  let b;", "```"].join("\n");
  expect(read).toMatchObject({ chat: { messages: [{}, { text }] } });
});

test("a list inside a list is indented", () => {
  document.body.innerHTML = `<div data-testid="user-message">List?</div>
    <div class="font-claude-response"><ul><li>Soup<ul><li>Leek</li></ul></li><li>Bread</li></ul></div>`;
  const read = adapterFor(claude).read(at("https://claude.ai/chat/1"));
  expect(read).toMatchObject({ chat: { messages: [{}, { text: "- Soup\n  - Leek\n- Bread" }] } });
});

test("a table keeps its rows and cells apart", () => {
  document.body.innerHTML = `<div data-message-author-role="user">Prices?</div>
    <div data-message-author-role="assistant"><table><tr><th>Dish</th><th>Price</th></tr>
    <tr><td>Soup</td><td>4</td></tr></table></div>`;
  const read = adapterFor(chatgpt).read(at("https://chatgpt.com/c/1"));
  expect(read).toMatchObject({ chat: { messages: [{}, { text: "Dish | Price\nSoup | 4" }] } });
});

test("a new chat has nothing to save", () => {
  document.body.innerHTML = '<div id="prompt-textarea" contenteditable="true"></div>';
  expect(adapterFor(chatgpt).read(at("https://chatgpt.com/"))).toEqual({ problem: "empty" });
});

test("a redesigned page is not recognised", async () => {
  document.body.innerHTML = '<div class="new-look">Write a menu.</div>';
  const page = adapterFor(chatgpt);
  expect(page.read(at("https://chatgpt.com/c/1"))).toEqual({ problem: "unknown-page" });
  expect(page.read(at("https://chatgpt.com/"))).toEqual({ problem: "unknown-page" });
  expect(await page.insert("Context")).toEqual({ problem: "no-box" });
});

test("half a conversation is not saved", () => {
  open("claude");
  for (const answer of document.querySelectorAll(".font-claude-response"))
    answer.className = "new-look";
  expect(adapterFor(claude).read(at("https://claude.ai/chat/1"))).toEqual({ problem: "one-side" });
});
