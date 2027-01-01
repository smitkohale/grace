# M6, engine core: context packs and the Ollama proxy

Started 2027-01-01, ahead of the rest of M6, because the maintainer asked for it (this replaces R2's wait for this part). Engine only: no screens, API routes, CLI commands or database changes yet. What those must do is under "To connect later".

## Files

- `crates/grace-core/src/pack.rs`, tests in `crates/grace-core/tests/pack.rs`
- `crates/grace-core/src/ollama_proxy.rs`, tests in `crates/grace-core/tests/ollama_proxy.rs`
- two lines in `crates/grace-core/src/lib.rs`

No other file changes and no new dependencies.

## Steps

- [x] 1. Context packs
- [ ] 2. Proxy: reading a request, and what Ollama will cut
- [ ] 3. Proxy: listening, guarding, forwarding, streaming
- [ ] 4. Checks and a review of the whole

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
- **The check never holds up a request.** It runs beside it, and a failure or crash in it doesn't touch the answer.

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
