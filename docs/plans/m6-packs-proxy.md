# M6: context packs, the Ollama proxy and the extension's side of Grace

Started 2027-01-01, ahead of the rest of M6, because the maintainer asked for it (this replaces R2's wait for this part). Everything but the screens is joined to the real Grace. What the screens need is under "For the screens".

## Files

In `crates/grace-core/src/`, each with tests in `tests/` or beside it:

- `pack.rs`, `profile.rs`, `api/packs.rs`: packs and the approved profile
- `ollama_proxy.rs`: the proxy itself. `ollama_chats.rs`: what Grace keeps, tells and asks. `ollama_switch.rs`, `api/ollama.rs`: on and off
- `saved_chats.rs`: chats Grace keeps the transcript of herself
- `browsers.rs`, `web_chats.rs`, `api/extension.rs`: the browser extension
- `api/beside.rs`: starts what runs beside the API

In `crates/grace-cli/src/`: `pack.rs`, `proxy.rs`.

Small changes elsewhere: registering lines in `lib.rs`, `api/mod.rs`, both `main.rs`; migration 11; the settings in `config.rs`; three web chats in `event.rs` and the UI's names; quoting in `resume.rs`; `manifest::latest_session`. No new dependencies.

## Steps

- [x] 1. Context packs
- [x] 2. Proxy: reading a request, and what Ollama will cut
- [x] 3. Proxy: listening, guarding, forwarding, streaming
- [x] 4. Checks and a review of the whole

Connecting it, from 2027-01-01. The maintainer asked for these parts to be joined to the real Grace, still without screens (this replaces R2's wait).

- [x] 5. The profile, `grace pack` and the pack's API route
- [x] 6. Ollama's cloud models: held until the person says yes
- [x] 7. Proxy requests as sessions, `grace proxy ollama`, the setting and its API, notifications
- [x] 8. Grace's side of the browser extension: listener, pairing, packs, saved chats
- [x] 9. Checks and a review of the whole

## Context packs

`pack::build(store, project, ask, now_ms)` returns the text, its estimated size, its budget and what was left out. `ask` holds the target, an optional budget and the approved profile.

- **Order on the page:** who it's for, About me, Rules, Decisions, Where I left off, what was left out, Current task (last, where chats look first).
- **Importance, most first:** the current task (always there); pinned rules; other rules; the last session and its tasks; decisions, newest first; my own to-dos and open problems; the profile; files changed.
- **A part is in whole or out.** Rules are never shortened. Rules left out are named by ID in the pack itself, so the other AI and the person both know. When something more important didn't fit, nothing less important goes in its place.
- **A budget too small** for the heading, the task and the names of the rules left out is an error that says how much is needed.
- **Reuse:** "Where I left off" is the hand-off's own note (`resume::handoff_note`), less its request, next step and mark. Size is `resume::estimate_tokens`, which guesses high, so a pack that fits by it fits for real.
- **Nothing on the page gives away a folder path**, since those often hold the person's name.

## Ollama proxy

`ollama_proxy::start(options, sink)` returns a handle that stops it. Standard library only, one thread per connection.

- **Forwarding:** the request and answer go through byte for byte. Only the headers about the connection itself change (`Connection`, `Keep-Alive`, `Proxy-Connection`, `Expect`), because each connection carries one request. Answers stream as they come. When the person's app hangs up, so does Grace, so Ollama stops working on it.
- **This computer only:** it refuses to start unless both addresses are loopback and differ. A request must name this computer in `Host` (DNS rebinding) and ask for a plain path.
- **Web pages:** a request with an `Origin` that isn't in `allowed_origins` is refused, and so is one a browser marks as coming from another site (`Sec-Fetch-Site`). Apps and scripts send neither.
- **The check of the rules never holds up a request.** It runs beside it, and a failure or crash in it doesn't touch the answer.

### What leaves this computer

Ollama runs some models on its own servers, through the same address as the ones on this computer. Before a request goes on, Grace reads all of it and asks Ollama about its model (`/api/show`). It's a cloud model when that names a `remote_host` or `remote_model`, or when its name ends in `cloud`.

- **A request to a cloud model is held** until the person says yes to that model, for two minutes at most. Without a yes, the app gets a 403 that says what to do, and nothing was sent.
- **When in doubt, nothing is sent:** a request that doesn't name one model, isn't JSON, or is over 64 MB; a model that Ollama doesn't know; no clear answer from Ollama; a crash in Grace's own sink.
- **Every address is checked,** also ones Grace doesn't know and ones written in another way, such as `/api/%63hat`. The exceptions hold nothing for a model to read: `show`, `pull`, `push`, `create`, `copy`, `delete` and `blobs`, and requests without a body. `push` publishes a model on purpose, so it isn't held.

### What Ollama cuts (R14: the spec is only partly right)

Spec §7.6 and §8.7 say prompts are trimmed from the front, where the rules sit. In Ollama's chats (`/api/chat`, `/v1/…`) that isn't how it starts:

1. Whole messages are dropped, oldest first. System messages and the last message always stay.
2. Only if those alone don't fit is the prompt itself cut from the front.

So rules in a system message survive a long chat, and rules in the first user message don't. Rules in either are lost when what stays is too big. Source: the comment on `chatPrompt` in Ollama's `server/prompt.go`, as web write-ups up to v0.40 quote it. Not tried on a real Ollama yet.

### The model's real window

In this order: `options.num_ctx` in the request (`/api/` only); `num_ctx` in the model's own settings (`/api/show`); `serving_context_length` there, in newer versions; otherwise what the loaded model got (`context_length` in `/api/ps`), read once Ollama starts to answer, because the default depends on the graphics memory and older settings may still be loaded. Never more than the model was made for (`<family>.context_length` in `/api/show`). If none of these says, the window is unknown and Grace doesn't guess.

### How sure she is

Grace can't count a model's tokens exactly, so she makes a low and a high guess. A rule is **cut** when even the low one cuts it, and **may be cut** when only the high one does. Only "cut" is worth a notification.

Rules are found as Grace writes them: `[R1] …` at the start of a line, in AGENTS.md's block and in packs. Without any, the report still says how much of the prompt is at risk.

## Choices made

- **Sizes for each chat** are Grace's own: 2,000 tokens for ChatGPT, 4,000 for Claude and Gemini, 1,000 for any other chat, which can be a small model. They aren't limits those companies publish.
- **A rule that doesn't fit holds back everything less important**, decisions included. Shorter rules still go in.
- **A pack doesn't ask git** for uncommitted changes: a web chat can't see the files.
- **The current task** is the one in progress, else the AI's next task, else the person's first own to-do, else what they last asked.
- **No session yet** still makes a pack, with the rules there are. A project folder that's gone is an error, since the rules can't be read.
- **Emails are always redacted** in packs, as in the hand-off's note.
- **Pages on `localhost`** aren't trusted by default. Ollama trusts them itself, so a web app on this computer that talks to Ollama from the page needs its address in `allowed_origins`. Ollama still applies its own list after Grace's.
- **The proxy uses the standard library, not axum and tokio** as spec §6 has it. Passing bytes on needs no web framework, and tokio's reading and writing helpers would be a new feature to turn on. It works without the `server` feature.
- **Requests over 64 MB, and ones that aren't JSON, are refused,** since Grace can't see where they would go. That includes sound files sent to `/v1/audio/…` and compressed requests. Before cloud models were held, those went through unread.
- **A yes is for one model,** not for all of them, and lasts until it's taken back.
- **At most 64 connections** at once; the next gets a 503.
- **The sink gets what was asked, not the answer.** An app sends the whole chat each time, so earlier answers are in it, and only the last one is missing.

- **Ollama can search the web for a model,** also one on this computer, by asking its own servers. A request with such a tool (`web_search…`) is held like one to a cloud model, under the name "web search". That newer versions do this is from memory and wasn't tried.

## Known limits

- **Ollama's own word** is all Grace has for where a model runs. If a later version names it in another way, and the model's name doesn't say so either, Grace won't notice. Look at this again with each large release of Ollama.
- **With the default window, the report comes late.** It's only known for sure once the model is loaded, so the first report can arrive as the answer starts. An answer that doesn't stream with `keep_alive: 0` can have unloaded the model by then, and the window stays unknown.
- **Rules without Grace's IDs** aren't found in a prompt.
- Nothing was tried on a real Ollama. Before release: a long chat with rules in the first message, one with rules in the system message, and `ollama ps` beside what Grace reports.

## Chats Grace keeps herself

What apps ask Ollama and web chats people save have no transcript of their own. Grace writes one, redacted, at `chats/<32 hex digits>.jsonl` in her folder, in lines her evidence reader already knows, and stores it as a session. So search, evidence with line numbers and where you left off work without special cases.

- **Which requests are one chat:** an app sends the whole chat each time. Grace compares fingerprints with the 50 latest chats. It's the same one when the request has all its messages and maybe more, or when only the last one differs and at least two are the same, or when it starts with at least the last three (an app that left out the oldest). Two chats that start with the same single question and nothing else become one.
- **Single prompts** (`/api/generate`, `/v1/completions`) share a session per model and day, at most 200 in one. An editor that completes code sends one for every few letters.
- **Chats with Ollama have no project.** The request doesn't say which folder it's about.
- **Deleting:** `DELETE /api/sessions/{id}` removes a chat and its file, only for chats Grace keeps herself. It can't be undone, since the person wants it gone, so the screen must ask first.
- **A cloud model** brings one notification, and again after ten minutes if apps keep trying. Settings that can't be read count as no answer yet.

## Grace's side of the extension

The contract is in `m6-extension.md`. Chosen here, where it left room:

- **She listens only when needed:** once a browser is paired or a code is asked for, and then until Grace quits.
- **Everything but GET needs an Origin,** and it has to be the paired one. Two `Host`, `Origin` or `Authorization` headers are refused. Only Chromium's extensions can pair.
- **The token is checked before the chat is read.** A chat over 10 MB is still read to its end, up to 64 MB, so the browser sees the 413.
- **`url`** has to be on the site the chat says it's from, over https, since a screen can show it as a link.
- **Projects whose folder is gone** aren't offered, and a pack or save for one is a 404.
- **Quoted:** a pack's current task from a web chat reads "From a ChatGPT chat I saved: “…”", and a hand-off doesn't ask an AI to carry on with it.
- **Rule delivery** looks at the latest session with an AI that gets rules, so a web chat saved after it hides nothing.
- **Emails in a saved chat** follow the person's redaction setting, as in any session. Chats with Ollama always have them redacted.

Tried by hand on 2027-01-01, not in the tests: the built extension from `claude/amazing-thompson-pj2edd` in Chromium with this Grace, on its made-up pages. Pairing, inserting, saving, undoing and unpairing worked for all three sites. Run its `e2e` against the real Grace once both are on main.

## Limits of these parts

- **Deleting `grace.db` by hand** leaves the files in `chats/` behind, and nothing reads them back in.
- **A saved web chat counts as the project's last session.** The card then has no changed files, as for any session without edits. Open tasks and a hand-off that lost rules stay, since 2027-01-01's review.
- **A saved web chat can't be said to break a rule,** because nothing says what it received.
- **`grace proxy ollama` and the app** can't both have the proxy's address. The second one says so.
- **The address of a saved web chat** is stored, but no API returns it yet.
- **`config.toml`** has no lock. Two changes in the same instant from two places (the app and the CLI) can lose one. That was so before.

## For the screens

All under `/api`, with the main token.

- **Profile:** `GET /profile` gives `null` or `{text, approved_at}`. `PUT /profile {text}` gives `{profile, before}`; put `before.text` back for Undo. Empty text removes it. At most 2,000 characters.
- **Continue in ChatGPT, Claude or Gemini:** `GET /projects/{id}/pack?for=chatgpt|claude|gemini|generic&budget=N` gives `{target, text, tokens, budget, left_out}`. Show the text and what was left out before copying.
- **Ollama proxy, on Connections:** `GET /ollama` gives `{on, pages, cloud, running, trouble, address, waiting}`. `PUT /ollama {on, pages}`, each optional; 409 when it can't start, 400 for a page that isn't an address. Say which address to give the other app, and that it's off until switched on.
- **The question about a cloud model:** look at `GET /ollama` every second or two while the page is open. For each name in `waiting`, ask whether requests to it may leave this computer, then `PUT /ollama/cloud {model, allow}`. An app waits two minutes. `cloud` lists earlier answers; `allow: null` takes one back.
- **A chat with Ollama:** `GET /sessions/{id}/requests` gives each request's `size`, `window`, `fit`, `refuses` and `rules_at_risk` (`certain` or not). `DELETE /sessions/{id}`, after asking.
- **Browser extension, on Connections:** `GET /extension` gives `{address, listening, trouble, code, browsers}`. `POST /extension/code` shows a code (`{digits, expires_at}`), 409 when the address is taken; look again every second or two to see the browser appear. `DELETE /extension/code` when the person closes it. `DELETE /extension/browsers/{id}` unpairs.
- **Sessions** can now have `chatgpt`, `claude` and `gemini` as their `tool`. The names are in `en.ts`.
- **Notifications** open the app but not yet the right page.

## Still to do

- The screens above, and **Verdict**: a rule that's certain to be cut is evidence for "Cut short" (§8.3), and its fix is a larger context window.
- A try on a real Ollama, as listed under "Known limits", with a cloud model too.
- A try of the extension on the real sites by someone signed in.

## For the shared documents

- **Spec §7.6 and §8.7:** what Ollama cuts, as above, in place of "trimmed from the front"; the order in which the window is found. **§6:** the proxy uses the standard library.
- **Spec §8.7 and DESIGN:** the sizes for each chat, what goes first, and the words in `pack.rs` and `Seen::warning`.
- **ARCHITECTURE:** `pack.rs` and `ollama_proxy.rs` in §3; the proxy out of "planned, not built"; in §6, "No network" gains the proxy: loopback on both sides, known pages only.
- **SECURITY_CHECKLIST:** "Every outgoing connection is local" now also finds `ollama_proxy.rs`, where `start` refuses any address but this computer's.
- **CHANGELOG:** "`grace pack` puts your rules and where you left off into a text for any chat", "`grace proxy ollama` keeps your chats with Ollama and says when a model doesn't get your rules"; the rest once it has screens.
- **Spec §6 and §7.2:** the extension's own address, 127.0.0.1:24723. **§8.7:** cloud models are held until a yes. **§12:** Ollama's cloud models are the one way words could leave through the proxy, and need that yes.
- **SECURITY_CHECKLIST, new:** the extension's listener (`api/extension.rs`, guards in `tests/extension.rs`); tokens of browsers only as hashes; chats Grace keeps are redacted in `chats/`.
- **ARCHITECTURE:** the files above; migration 11; `chats/` in Grace's folder; what runs beside the API and on which addresses (11435 and 24723).
- **STATUS:** M6's packs and proxy and the extension's side of Grace work without screens, on `claude/brave-cerf-12ft6h`.
