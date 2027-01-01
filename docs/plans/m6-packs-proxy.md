# M6, engine core: context packs and the Ollama proxy

Started 2027-01-01, ahead of the rest of M6, because the maintainer asked for it (this replaces R2's wait for this part). Engine only: no screens, API routes, CLI commands or database changes yet. What those must do is under "To connect later".

## Files

- `crates/grace-core/src/pack.rs`, tests in `crates/grace-core/tests/pack.rs`
- `crates/grace-core/src/ollama_proxy.rs`, tests in `crates/grace-core/tests/ollama_proxy.rs`
- two lines in `crates/grace-core/src/lib.rs`

No other file changes and no new dependencies.

## Steps

- [x] 1. Context packs
- [x] 2. Proxy: reading a request, and what Ollama will cut
- [x] 3. Proxy: listening, guarding, forwarding, streaming
- [x] 4. Checks and a review of the whole

Connecting it, from 2027-01-01. The maintainer asked for these parts to be joined to the real Grace, still without screens (this replaces R2's wait).

- [x] 5. The profile, `grace pack` and the pack's API route
- [x] 6. Ollama's cloud models: held until the person says yes
- [ ] 7. Proxy requests as sessions, `grace proxy ollama`, the setting and its API, notifications
- [ ] 8. Grace's side of the browser extension: listener, pairing, packs, saved chats
- [ ] 9. Checks and a review of the whole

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

## Known limits

- **Ollama's own word** is all Grace has for where a model runs. If a later version names it in another way, and the model's name doesn't say so either, Grace won't notice. Look at this again with each large release of Ollama.
- **With the default window, the report comes late.** It's only known for sure once the model is loaded, so the first report can arrive as the answer starts. An answer that doesn't stream with `keep_alive: 0` can have unloaded the model by then, and the window stays unknown.
- **Rules without Grace's IDs** aren't found in a prompt.
- Nothing was tried on a real Ollama. Before release: a long chat with rules in the first message, one with rules in the system message, and `ollama ps` beside what Grace reports.

## To connect later

- **Profile:** store it, with a screen where the person writes and approves it. `Ask.profile` takes the approved text and nothing else.
- **CLI:** `grace pack [project] --for chatgpt|claude|gemini|generic [--budget N]` prints the pack, and on stderr its size and what was left out. `grace proxy ollama` runs `ollama_proxy::start` with `Options::default()` until Ctrl+C, and prints the address to use and each `Seen::warning`.
- **API:** `GET /api/projects/{id}/pack?for=…&budget=…` returns `Pack`, for the app and, once paired, the browser extension. Turning the proxy on and off goes with the settings.
- **Screens:** "Continue in ChatGPT / Claude / Gemini" on the project card and page copies `Pack.text`, after showing it with what was left out. An offer to set up the proxy, off at first, says which address to give the other app. The desktop app keeps the `Proxy` handle.
- **Database:** one migration, for proxy sessions: tool `ollama`, the app's path, model, messages, size, window, fit and rules at risk. The sink that writes them has to tell which requests are one chat: each has the earlier messages in it. It calls `Seen::warning` and sends one notification for each chat and rule, not for each request.
- **Verdict:** a rule that's certain to be cut is evidence for "Cut short" (§8.3), and its fix is a larger context window.
- **M5's HTTP client isn't needed** for either part. If M5 adds an Ollama client that reads `/api/show`, the two should share that.

## For the shared documents

- **Spec §7.6 and §8.7:** what Ollama cuts, as above, in place of "trimmed from the front"; the order in which the window is found. **§6:** the proxy uses the standard library.
- **Spec §8.7 and DESIGN:** the sizes for each chat, what goes first, and the words in `pack.rs` and `Seen::warning`.
- **ARCHITECTURE:** `pack.rs` and `ollama_proxy.rs` in §3; the proxy out of "planned, not built"; in §6, "No network" gains the proxy: loopback on both sides, known pages only.
- **SECURITY_CHECKLIST:** "Every outgoing connection is local" now also finds `ollama_proxy.rs`, where `start` refuses any address but this computer's.
- **CHANGELOG:** nothing until people can use it.
- **STATUS:** M6's packs and proxy have their engine core, on `claude/brave-cerf-12ft6h`; the rest of this plan is open.
