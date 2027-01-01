# Grace M8 (Find the moment): the core

> Approved by the maintainer on 2027-01-01, side by side with M5, for the core only. Tick boxes as you go.

**Goal:** find the turn from which the AI was going to break a rule, by sending the same conversation again, cut off at different points, and seeing where the break starts to show up. This part has no screens, no API and no real AI: a stand-in model takes the real one's place until M5's providers are on `main`.

**Spec:** `docs/GRACE_SPEC.md` §7.6, §8.3, §8.9, §11, §12. **Code:** `crates/grace-core/src/bisect.rs`, tested in `crates/grace-core/tests/bisect.rs`.

**New dependencies:** none. **Other files changed:** the one line in `lib.rs`.

## How it works

1. **Points.** Every request on record before the break is a point: a place where the AI decided what to do next. A turn can hold many (one per tool call), so a point has a turn and a step.
2. **Rebuild.** A point's request is put together from the transcript: its settings, the system prompt and tools, and its messages, each exactly as recorded. If any of it isn't on record, the point can't be replayed, and the result says which and why.
3. **Replay.** The model is asked N times (3 by default) for its next action, and the rule's own check judges it. Nothing it asks for is ever run.
4. **Search.** A binary search over the points that can be replayed: at most log2(n) + 1 of them are tried. It always ends with both sides tried: the point where it breaks, and the one before, where it doesn't.
5. **Second looks.** A binary search can't notice results that go back and forth, so up to 2 more points are tried afterwards, and what they show goes into the confidence.

## Tasks

- [x] Rebuild a request at an earlier point, and say which can't be
- [x] The `Replayer`, the rule's check on what it answers, and the search
- [x] The cost estimate and the cap
- [x] The cache
- [x] What changed, the evidence, and how sure it is
- [x] Checks, and this plan brought up to date

## Found while building

**Most real chats probably can't be replayed yet.** Claude Code keeps a copy of a message only when it isn't already in the chat: on 2.1.330, 792 copies for 5,156 messages (spec §7.6). The rest are named by a fingerprint alone, and nothing on record says which chat line a fingerprint belongs to. Guessing isn't allowed, so those points count as "can't be replayed", and the result says why. Before the screens are built, someone has to check on a real computer whether the fingerprints can be matched to chat lines for certain. If they can, only `message_lists` in `bisect.rs` changes. If they can't, M8 needs another way to get whole requests.

**Codex can't be replayed at all** this way: it keeps no requests. Each of its points says so.

## Choices made

- **A point is a request, not a turn.** One turn can hold dozens of tool calls, and the break can begin at any of them. The sentence names the turn, and the step only when a turn has several.
- **"Next action" is every tool call in one answer.** The first one that breaks the check counts.
- **"Most runs" is more than half.** 1 of 2 isn't.
- **Second looks are extra, 2 by default,** and can be set to 0. They come after the search, so the search itself stays within log2(n) + 1 points. Without them the confidence is at most medium, unless every point was tried.
- **Only requests from the same source as the last one before the break are points.** Claude Code also asks for things of its own, such as a chat's title.
- **Two costs in the estimate:** a likely one (4 bytes a token, 1,000 tokens an answer) and the most (2 bytes a token, the longest answer allowed). It doesn't take off what's in the cache, or count a provider's own discounts.
- **The cap is held against the most the next run could cost,** before it's sent. So a search can stop with money left, and a cap smaller than one worst-case run sends nothing. It trusts the provider's token counts, and 2 bytes a token is a careful guess, not a promise: text that takes more could pass the cap by part of one run.
- **Money is whole millionths of a US dollar,** so nothing is lost in rounding. Prices come by model name. A model without one stops everything before it starts.
- **A failed answer ends the search,** and what's known so far is kept. What a failed answer cost isn't counted, because nobody says.
- **The cache holds no chat text:** a fingerprint of the request and the check, and for each run only whether it broke, with the part that did, redacted.
- **Requests are put together in one pass.** `evidence::request_messages` reads every message again for each request: 6.6 s for 400 requests in a debug build, against 0.13 s. A test holds both to the same answer.
- **Calls that a hook refused** are told by the same words as in `incidents.rs`, whose own function is private. Share it when both are on `main`.

## To connect once M5 is on `main`

- [ ] A `Replayer` for M5's providers. It sends the request as it was, to the same model, and gives back tool calls under Claude Code's names. An answer that was cut off is an error.
- [ ] Whether a provider takes a recorded request as it is: its settings, and the AI's own thinking, which the desktop app often stores without its text.
- [ ] Prices by model, from wherever M5 keeps them. `Points::models` says which are needed.
- [ ] A `Cache` in the database, with its own migration after M5's.
- [ ] A preview of what gets sent, and a yes, before the first run (spec §12). A request holds the whole chat, unredacted.
- [ ] The screen, the API and the CLI: the estimate and the cap first, then progress in the tray, with a way to stop. A `Replayer` can stop a search by returning an error.
- [ ] `Subject::break_line` and the rule with the check that found the break, from an incident.

## For the other documents, when this is merged

- **STATUS:** M8's core is built and tested with a stand-in model. Nothing uses it yet. Next: the check on a real computer above, then the list above. Open question: can Claude Code's message fingerprints be matched to chat lines?
- **Spec §8.9:** points are requests, named by turn and step. Up to 2 second looks come after the search. Only chats whose requests are whole on record can be replayed, and Codex's can't. The result comes with how sure it is, and why.
- **ARCHITECTURE:** `bisect.rs`: finds the point from which the AI was going to break a rule. It rebuilds earlier requests, asks a model through the `Replayer` trait, judges the answers with the rule's check, and keeps them through the `Cache` trait. It never sends anything itself.
- **Changelog:** nothing until people can use it.

## Checks (2027-01-01, Linux)

- `cargo fmt --all --check` and `cargo clippy -p grace-core -p grace-cli --all-targets -- -D warnings`: clean.
- `cargo test -p grace-core -p grace-cli`: 640 passed, 1 failed, 6 ignored. 51 of them are new.
- The failure is `a_project_folder_that_cannot_be_listed_keeps_its_sessions` in `tests/scan.rs`. It fails on `main` too in this cloud container, which runs as root, and root can open a locked folder. Run as an ordinary user here, it passes.
- Not run: Windows, macOS, the UI and the desktop app. No pull request was opened, so CI hasn't run.
