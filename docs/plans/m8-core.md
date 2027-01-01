# Grace M8 (Find the moment): the core

> Approved by the maintainer on 2027-01-01, side by side with M5, for the core only. Tick boxes as you go.

**Goal:** find the turn from which the AI was going to break a rule, by sending the same conversation again, cut off at different points, and seeing where the break starts to show up. This part has no screens, no API and no real AI: a stand-in model takes the real one's place until M5's providers are on `main`.

**Spec:** `docs/GRACE_SPEC.md` §7.6, §8.3, §8.9, §11, §12. **Code:** `crates/grace-core/src/bisect.rs`, tested in `crates/grace-core/tests/bisect.rs`.

**New dependencies:** none. **Other files changed:** the one line in `lib.rs`, and `fingerprint.rs`, whose SHA-256 can now go on from where it was (see "Rebuilding real requests").

## How it works

1. **Points.** Every request on record before the break is a point: a place where the AI decided what to do next. A turn can hold many (one per tool call), so a point has a turn and a step.
2. **Rebuild.** A point's request is put together from the transcript: its settings, the system prompt and tools, and its messages, each exactly as recorded. Each message is found by its fingerprint, in a copy or in the chat itself. The whole is then checked against the request's own `requestDigest`. If any of it isn't on record, or the check fails, the point can't be replayed, and the result says why.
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
- [x] Check every rebuilt request against its `requestDigest`
- [x] Find messages in the chat itself: one line, an answer's lines, or the `user` lines between two answers
- [x] One pass over the file, without holding the chat in memory, and timed
- [x] A first check on the maintainer's computer, and the three mistakes it found
- [x] The same check again with the fixes (below): on `87d8c36`, 6,578 of 6,578 requests in 16 chats, none missed, in 24.7 s

## Found while building

**Most messages have no copy.** Claude Code keeps a copy of a message only when it isn't already in the chat: on 2.1.330, 792 copies for 5,156 messages (spec §7.6). The rest are named by a fingerprint alone. A read-only check on the maintainer's computer (2.1.330 to 2.1.358, desktop app) found how those fingerprints are made, and every one could be matched to lines of the same chat. The next section builds on that.

**Codex can't be replayed at all** this way: it keeps no requests. Each of its points says so.

## Rebuilding real requests

**Fingerprints** are SHA-256 of compact JSON with sorted keys, as JavaScript writes it. String content counts as one text block, and cache marks are left out.

**A message** can be in any of these, and the first one in the file is used:

- its copy (`api-request-blob`);
- one `user` or `assistant` line;
- the lines of one answer, joined by `message.id`;
- every `user` line between two `assistant` lines, joined in order: tool results, and words that came with them. A request inside such a run has the part before it, and a later one can have the whole run.

**Every request** is put together and compared with its `requestDigest`. Without a digest, or with another one, it can't be replayed. It's checked again when it's read back to be sent. If the chat's file changed in between, the search stops and says so (`Stop::ChatChanged`).

**First run on real chats** (the maintainer's laptop, reported by another session): 2,309 of 6,544 requests were rebuilt, and none of those had a wrong digest. `cacheControl[].path` was read correctly. The rest failed for three reasons, now fixed:

- 2,105: the system prompt and tools are written again later under the same hash, and Grace kept the last line instead of the first.
- 2,130, for two reasons together: a copy can be written after the request that needs it, and it hid the chat line before it; and words between tool results were left out of the message.

A Node copy of the logic rebuilt every request with these changes, and then so did the Rust version at `87d8c36`: 6,578 of 6,578 requests in the maintainer's 16 real Claude Code chats, none missed, in 24.7 seconds, printing only counts. Whether a provider accepts a rebuilt request is untested, and trying it needs the maintainer's yes.

Looking for the same kind of mistake found one more, not seen in real chats: when a later request had the same id, the earlier one got its messages. Lists are now kept by the request's line.

**Time** (release build, Linux, 4 cores, a made-up chat with no copies but the rules):

| Chat | Requests | Largest request | Time to check all | Time to read one back |
|---|---|---|---|---|
| 20 MB | 1,198 | 0.8 MB | 1.6 s | 7 ms |
| 20 MB | 1,198 | 4 MB | 1.4 s | 33 ms |
| 100 MB | 5,861 | 0.8 MB | 7.0 s | 20 ms |

- Memory peaked within 1 MB of what the test already held (153 MB) on the 100 MB chat.
- Hashing each request from its start took 4.9 s and 19.0 s for the 20 MB chats. That's why `fingerprint.rs` changed: a request goes on from the last message it shares with the one before.
- Most of what's left is hashing the system prompt and tools, which come after the messages in every digest.
- To run the 20 MB ones: `cargo test --release -p grace-core --test bisect a_long_chat -- --ignored --nocapture`

**To confirm on a real computer:** this reads the chats in `~/.claude/projects`, or in the folder that `GRACE_CHATS` names. It changes none of them, keeps its own database in a temporary folder that it deletes, and prints only counts.

`cargo test --release -p grace-core --test bisect real_chats -- --ignored --nocapture`

"Requests not rebuilt" should be 0, or close to it, with a count for each reason.

**Not known yet:**

- **Parts that come only after the request.** When nothing before a request holds a message or its system prompt, the request counts as not on record, even if a copy comes later. The Node copy found no such request.
- **A request that builds on a later one** counts as building on one that isn't on record. Not seen either.
- **Keys that are whole numbers** (`{"10": …, "9": …}`) are sorted as text. JavaScript can order them by number, so a message with such keys may not be found.
- **Half a letter.** Output cut in the middle of an emoji can't be read by `serde_json`, so a message with it counts as not on record.

**Tests:** when this was first built, no existing test relied on a copy being the only source, and none of their checks changed. Their made-up chats had no `requestDigest`, so the helper that writes them now adds one. `bisect_chats/by_node.jsonl` takes its fingerprints from JavaScript instead of Rust. After the first real run, two tests that held the wrong rules were replaced: a copy always comes first, and words between results are left out. The made-up chats with results also got the answer that asked for them, as real ones have. 599,923 random numbers were also written the same as in JavaScript, in a run that isn't kept.

## Choices made

- **One message, one place.** When several lines or a copy match a fingerprint, the first one in the file is used: the content is the same. The same goes for a system prompt that's written more than once.
- **Everything a request needs must be in the file before it at least once.** What's written again later doesn't matter. That's what lets one pass do, and lets each part go after the last request that has it.
- **Only an `assistant` line ends a run of `user` lines.** Every `user` line counts, whatever is in it.
- **16 answers can have lines still to come.** A 17th closes the oldest, which bounds memory. At worst a message isn't found; it can't be wrong.
- **Cache marks are checked but not put back in the `Request`.** They only change what a replay costs, and M5's provider can set its own.
- **Results sent again with more of them** don't count as "left out" in what changed.
- **`Points::request` gives an error, not `None`,** because it reads the file.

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

- **STATUS:** M8's core is built and tested with a stand-in model. It rebuilds whole requests from Claude Code chats, each checked against its own fingerprint. Nothing uses it yet. Next: the counts-only check on a real computer above, then the list above.
- **Spec §7.6:** replace "the rest are read from the chat entries or counted as unavailable" with how a message is matched (a copy can also come after the request that needs it, and a shape can be written again), and add how `hash`, `shapeHash` and `requestDigest` are made ("Rebuilding real requests" above).
- **Spec §8.9:** points are requests, named by turn and step. Up to 2 second looks come after the search. Only chats whose requests are whole on record can be replayed, and Codex's can't. The result comes with how sure it is, and why.
- **ARCHITECTURE:** `bisect.rs`: finds the point from which the AI was going to break a rule. It rebuilds earlier requests from the transcript in one pass, checks each against its `requestDigest`, asks a model through the `Replayer` trait, judges the answers with the rule's check, and keeps them through the `Cache` trait. It never sends anything itself.
- **Changelog:** nothing until people can use it.

## Checks (2027-01-01, Linux)

- `cargo fmt --all --check` and `cargo clippy -p grace-core -p grace-cli --all-targets -- -D warnings`: clean.
- `cargo test -p grace-core -p grace-cli`: 690 passed, 1 failed, 8 ignored.
- The failure is `a_project_folder_that_cannot_be_listed_keeps_its_sessions` in `tests/scan.rs`. It fails on `main` too in this cloud container, which runs as root, and root can open a locked folder. Run as an ordinary user here, it passes.
- Not run: Windows, macOS, the UI and the desktop app. No pull request was opened, so CI hasn't run.
