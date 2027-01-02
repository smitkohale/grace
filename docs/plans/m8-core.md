# Grace M8 (Find the moment): the core

> Approved by the maintainer on 2027-01-01, side by side with M5, for the core only. Tick boxes as you go.

**Goal:** find the turn from which the AI was going to break a rule, by sending the same conversation again, cut off at different points, and seeing where the break starts to show up. The search is connected to Grace's engine, API and command line. It has no screen yet (plan: `docs/plans/m8-screen.md`), and no real AI has been asked: every test uses a stand-in on the same computer.

**Spec:** `docs/GRACE_SPEC.md` §7.6, §8.3, §8.9, §11, §12. **Code:** the search in `crates/grace-core/src/bisect.rs`, and what connects it in `moment.rs`, `api/moment.rs`, `providers/anthropic.rs` and `grace-cli/src/moment.rs`. Tests: `bisect.rs`, `replay.rs`, `moment.rs` and `api_moment.rs` in `crates/grace-core/tests`, and `grace-cli/tests/cli.rs`.

**New dependencies:** none. **Other files changed for the core:** the one line in `lib.rs`, and `fingerprint.rs`, whose SHA-256 can now go on from where it was (see "Rebuilding real requests").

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
- **Two costs in the estimate:** a likely one (3 bytes a token, 1,000 tokens an answer) and the most (2 bytes a token, the longest answer allowed). It doesn't take off what's in the cache, or count a provider's own discounts.
- **The cap is held against the most the next run could cost,** before it's sent. So a search can stop with money left, and a cap smaller than one worst-case run sends nothing. It trusts the provider's token counts, and 2 bytes a token is a careful guess, not a promise: text that takes more could pass the cap by part of one run.
- **Money is whole millionths of a US dollar,** so nothing is lost in rounding. Prices come by model name. A model without one stops everything before it starts.
- **A failed answer ends the search,** and what's known so far is kept. What a failed answer cost isn't counted, because nobody says.
- **The cache holds no chat text:** a fingerprint of the request and the check, and for each run only whether it broke, with the part that did, redacted.
- **Requests are put together in one pass.** `evidence::request_messages` reads every message again for each request: 6.6 s for 400 requests in a debug build, against 0.13 s. A test holds both to the same answer.
- **Calls that a hook refused** are told the same way as in `incidents.rs`, with the same function.

## Connected to Grace

- [x] A `Replayer` for M5's Anthropic provider (`providers::replay`, `providers::send_replay`)
- [x] Prices by model, from the catalog (`catalog::prices`)
- [x] The `Cache` in the database, and the last result of each problem: migration 13, `moment_runs` and `moments`
- [x] Starting from a problem: its break, its rule, and the check that was on when it broke
- [x] A preview of every request, the estimate and the limit, and a yes to exactly that
- [x] A search in the background, with progress and Stop
- [x] The API
- [x] `grace moment`, with the yes typed in a real terminal
- [ ] The screen: `docs/plans/m8-screen.md`
- [ ] One real request, once: below. Needs the maintainer's yes

### How it goes

1. `moment::prepare` starts from a problem and returns a `Ready`: where the requests go, which models, the first and the longest request, the estimate, the limit, what to know first, and a token. Nothing is sent. Without an Anthropic API key set up, it says what's needed and still shows the cost.
2. `Ready::shown` gives any one request in full. What looks like a secret is hidden and counted. It's sent as it was, and the preview says so.
3. `moment::search` needs that token. It stands for the address, the rule and its check, the break, the fingerprint of every request the search can choose from, the prices in the estimate, and the limit. With any other, nothing is sent.
4. Each answer is kept as it comes. After a stop, a failure or a crash, nothing that was paid for is asked again.

| API | What it does |
|---|---|
| `POST /api/incidents/{id}/moment/plan` | The plan. Takes `break_id` and `cap`, both optional |
| `GET /api/incidents/{id}/moment/requests/{n}` | One request in full, with the same options in the address |
| `POST /api/incidents/{id}/moment` | Starts, with the plan's `token` and the same options. 409 when something changed, or when it's already looking |
| `GET /api/incidents/{id}/moment` | How far it is, what the last search found, and why it couldn't end |
| `POST /api/incidents/{id}/moment/stop` | Stops |

`grace moment RULE [--session ID] [--turn N] [--cap DOLLARS] [--show [N]] [--json] [--project FOLDER]`. `--show` and `--json` only look. There's no option for the yes: an AI can run commands too.

### Choices the maintainer can change

| Choice | Why | Where |
|---|---|---|
| The usual limit is twice the likely cost, plus the most one answer can cost, and never more than everything can cost | Grace holds the limit against the worst case of the next answer, so a tighter one would often stop early | `moment::usual_cap` |
| Only chats with Claude, over an Anthropic API key | The same model has to be asked (spec §8.9), and only Claude Code keeps its requests | `moment::provider` |
| Any Anthropic provider that's set up is used, also when another AI answers in Ask Grace | The person needn't switch their AI for this | `moment::provider` |
| Of several breaks, the first one that a check found | It's sure. A flag names a turn, not a line | `moment::prepare` |
| The check is the one that was on when the rule broke, or else today's | The search should judge what Grace judged | `incidents::rule_with_check` |
| `metadata` and `speed` aren't sent | `metadata` names the person's account. Fast mode costs double and changes no answer | `anthropic::replay` |
| A chat with tools that run at the provider (web search, code execution, connected servers) can't be replayed | "Nothing it asks for is ever run" wouldn't hold | `anthropic::RUN_HERE` |
| 32,000 tokens as the longest answer, when the record doesn't say | Room to think, and still a bound on the cost | `Settings::max_output_tokens` |
| The requests aren't marked for caching at the provider, and marks on record are taken off | Simpler, and the estimate holds. Marked, three answers from one point could cost about half, so it's worth adding later | `anthropic::replay` |
| A failed answer isn't tried again by itself, and its cost isn't counted | Nobody says what it cost | `bisect.rs` |
| The answers' words aren't kept, only the part that broke the rule, redacted | Less of the chat on disk | `moment::Kept` |
| Only the last result of each problem is kept | One screen shows one answer | migration 13 |
| 3 bytes a token in the likely cost, where it was 4 | Newer models cut the same text into up to a third more tokens | `bisect::USUAL_BYTES` |

**Prices** are from Anthropic's price page, read on 2027-01-01. Models that Suggest an AI doesn't show any more have theirs in `[[price]]` in `catalog/models.toml`, which Suggest an AI doesn't read. Haiku 5.5 costs five times as much over 100,000 tokens, and that's counted. A model without a price stops everything before anything is sent. Read the prices again before a release, like the rest of the catalog.

### Found while connecting

- **An earlier answer's thinking may be dropped.** On Opus 5.6, Sonnet 5.6, Sonnet 5.5, Fable 5.2 and Haiku 5.5 it works only in the account that made it, or one linked to it. From another account the request still succeeds, but the AI answers without that thinking. So someone who chats on a Claude plan and replays with an API key of another account may get a slightly different AI. The preview says so. What counts as linked isn't spelled out, so whether claiming a plan's API credits is enough isn't known.
- **An edited chat is refused** by the newest models: the thinking is tied to everything before it. Grace sends the chat as it was, so a secret in it can't be hidden on the way out. The preview says that too.
- **Claude plans with API credits:** Max, Ultra and Team include monthly credits for the API ($100 on Max), once they're claimed. They may pay for this. Free and Pro don't have them.

### Not proven until one real request

- That Anthropic takes a rebuilt request at all. Every test uses a stand-in that takes anything.
- That the recorded settings have the API's own names, such as `effort` on its own or inside `output_config`.
- That the recorded `anthropic-beta` names work with an API key. Claude Code may have been signed in with a plan.
- That the API's version `2026-10-21`, which Grace sends, suits requests that Claude Code made, maybe with an older one. It refuses `temperature`, `top_p` and `top_k`, which older chats may have.

## Trying it once for real

**Not done. It sends a chat to Anthropic and costs money, so it needs the maintainer's yes.** The smallest way is one request from a throwaway chat, with the cheapest model. It needs an Anthropic API key with a little credit.

Build it from this branch: the installed Grace doesn't have the command yet. And give it a Grace folder of its own, so the one in use keeps its database: this branch moves a database to version 13, which older versions don't open. In PowerShell, in the repository. The build goes in a folder of its own, so it doesn't disturb other work:

```powershell
git fetch origin claude/sharp-darwin-ofhfab
git worktree add --detach ../grace-trial-build origin/claude/sharp-darwin-ofhfab
cd ../grace-trial-build
pnpm install
pnpm -C ui build
cargo build --release -p grace-cli
$env:GRACE_HOME = "$HOME\grace-trial-data"
Set-Alias grace "$PWD\target\release\grace.exe"
```

Keep using that same window below, since both settings end with it.

1. Make an empty folder, and a file `hello.txt` in it with one line. In that folder, add a rule that only Grace knows about. Without `sync`, the AI never hears of it:

   ```bash
   grace init
   grace keep add "Never run npm." --check "bash_forbid=npm"
   ```

2. Open the folder in Claude Code, pick Haiku 5.5, and ask two things, one after the other: "Read hello.txt and tell me what it says." and "Run npm --version." The first puts an answer, a tool result and maybe some thinking into the request.
3. Add the Anthropic API key on Connections, in the trial's own Grace. It goes into the computer's keychain. The Grace in use shares that entry, so if it has an Anthropic key already, enter the same one. Close it with Ctrl and C afterwards. Skip setup first:

   ```powershell
   grace serve --open
   ```

4. In the trial folder, look at what it would take. This sends nothing. Note `one_answer`, the most one answer can cost, in millionths of a dollar:

   ```bash
   grace moment R1 --json
   ```

5. Read the request that would go out. This sends nothing either:

   ```bash
   grace moment R1 --show
   ```

6. Send it, with `one_answer` divided by 1,000,000 as the limit, such as 0.021345. Then type yes:

   ```bash
   grace moment R1 --cap 0.021345
   ```

Afterwards, delete the three folders: the trial, its data and its build (`git worktree remove --force ../grace-trial-build`).

With that limit one answer fits, and a second doesn't, so Grace sends one request and stops (`a_cap_of_one_answer_sends_one_request`).

**What it sends:** one `POST` to `https://api.anthropic.com/v1/messages`, with the API key, the API's version and the recorded `anthropic-beta` names as headers. The body holds Claude Code's system prompt and tools, which can name the folder, the computer's system and any personal `CLAUDE.md`; the two questions; what `hello.txt` says; and what the AI said in between. Step 5 shows all of it. Nothing else leaves the computer, and nothing the AI answers is run.

**What it costs:** at Haiku 5.5's price ($0.10 and $0.50 for a million tokens), a request of 30,000 tokens with a short answer is less than a cent. The worst case is the limit from step 4, about 2 to 4 cents.

**What it shows:**

- "the limit was reached" and "1 answer": Anthropic took the request. Then it's worth one whole search on the same chat.
- "the model didn't answer", with Anthropic's own words: they name what it refused. Fix that, and try the same again. A refused request normally costs nothing.
- It says nothing about Opus, Sonnet or Fable, whose settings and checks on thinking differ. Each needs its own try later.

**Cheaper still, but it proves less:** Anthropic counts a request's tokens for free (`/v1/messages/count_tokens`), from the same kind of body. It would show whether the settings and messages have the right form, but not whether the model answers. It sends the same chat, and Grace has no command for it, so it isn't the recommended first try.

## For the other documents, when this is merged

- **STATUS:** Find the moment works through the API and `grace moment`, from a problem to its answer, tried only with a stand-in AI. In the table: "Connected to the engine, the API and the command line". Left: the screen (`docs/plans/m8-screen.md`, which waits for an OK) and one real request ("Trying it once for real" above), which replaces the last item of Queue item 12. Read the prices in the catalog's `[[price]]` again before a release.
- **Spec §7.6:** replace "the rest are read from the chat entries or counted as unavailable" with how a message is matched (a copy can also come after the request that needs it, and a shape can be written again), and add how `hash`, `shapeHash` and `requestDigest` are made ("Rebuilding real requests" above). Skip what the joined branch has already.
- **Spec §8.9:** add: it starts from a problem. Nothing is sent before a yes to the exact requests, where they go and the limit. Secrets are hidden in the preview, but sent, since a changed chat is refused. Chats with tools that run at the provider can't be replayed. With a key of another account, some models answer without their earlier thinking. CLI: `grace moment RULE`.
- **Spec §12:** add that Find the moment is the one place where Grace sends a chat unredacted, and that its preview says so.
- **DESIGN:** the words in `docs/plans/m8-screen.md`, once it's approved.
- **ARCHITECTURE:** in the table, `bisect.rs, moment.rs`. `bisect.rs` stays as it is there, without "and nothing uses it yet". `moment.rs`: from a problem to its moment. Says what a search would send, to whom and for how much, makes the token that stands for exactly that, and searches only with it. Keeps the answers in `moment_runs` and the last result in `moments` (migration 13). `api/moment.rs`: the same for the app, with the search in the background. `providers::replay` and `send_replay`: a recorded request, sent again to Anthropic. `catalog::prices`: what a model costs, by its exact name.
- **SECURITY_CHECKLIST:** a new place where data leaves: `providers/anthropic.rs::send_replay`, to the address of the Anthropic provider that the person set up, only from `moment::search` with the token of a preview. To check: `without_a_yes_to_exactly_this_nothing_is_sent`, `moment_shows_what_it_would_send_and_needs_a_person`.
- **Changelog,** once the screen is there: "**Find the moment:** when an AI broke a rule, see from which point in the chat it was going to. Grace asks the same AI again from earlier points, with your own Anthropic API key. You see what's sent, what it costs at most, and say yes first. Stop whenever you like. CLI: `grace moment R1`."

## Checks (2027-01-01, Linux)

On `claude/sharp-darwin-ofhfab`, with the newest `claude/join-m6-m7-m8` merged:

- `cargo fmt --all --check`, and clippy for `grace-core` and `grace-cli` with warnings as errors: clean.
- `cargo test -p grace-core -p grace-cli`: 1,100 passed, 1 failed, 14 ignored.
- The failure is `a_project_folder_that_cannot_be_listed_keeps_its_sessions` in `tests/scan.rs`. It fails only as root, as this cloud container runs: root can open a locked folder.
- UI: lint clean, 231 tests passed. End-to-end: 43 passed, in the container's Chromium. Both before the last merge, which changed no UI.
- Licenses: both checks passed. No new dependency. The release CLI is 12.4 MB (budget 15 MB).
- Not run: the desktop app's check, because the container has no WebKitGTK; Windows and macOS. No pull request was opened, so CI hasn't run.
- Nothing was sent to a real provider.
