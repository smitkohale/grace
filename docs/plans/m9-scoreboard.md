# Grace M9 (Scoreboard, the engine) Implementation Plan

> Started on 2027-01-01 with the maintainer's OK to build without waiting for answers. This covers the engine, its API route and its CLI command. No screen, no public scoreboard, no other M9 work.

**Goal:** from your own sessions, see how well each AI keeps your rules, by tool, model and version. Every number is a count out of a total, and leads back to the sessions behind it.

**Spec:** `docs/GRACE_SPEC.md` §8.10, and §4, §8.2, §8.3, §8.5, §8.6, §11, §12.

## The three measures

| Measure | What is counted | What it's compared by |
|---|---|---|
| Rules that arrived | rules that arrived, out of those checked, at each context change | sessions where every rule arrived every time, out of those with a rule checked |
| Sessions with a broken rule | as in M5: sessions with a problem, out of all sessions | sessions where a check caught a break, out of those where a check was watching |
| Hand-offs that lost a rule | hand-offs that lost a rule, out of those Grace could check | the same, out of those that brought a rule along |

The first number is the one people know from "From your projects". The second is the fair one:

- Sixteen rules in one session arrive or get lost together, so they aren't sixteen separate tries. A session is.
- An AI can't be caught breaking a rule where no check was watching, so such a session says nothing good about it. And what people flag, or an AI reports about itself, depends on who looks, so only checks count there.
- A hand-off with no rule to bring along can't lose one.

## Which model and version

- **Model:** each answer and each tool call in a session has its model. A break belongs to the model that made the call. A delivery belongs to the model that got the request. A session that two models worked in counts once for each, so the models' sessions can add up to more than the tool's.
- **Claude Code's version:** every line of its transcript has one, but the database keeps only the last. So Grace reads one early line of each session back. If it says the same version, that's the version. If not, she looks for the line where it changed, halving the distance each time, and gives each part its own version. Only the version is read.
- **Codex's version:** a chat has the version it started with, and nothing when Codex is updated later. Once the same Codex app has started another chat on another version, the rest of an older chat is "unknown".
- **"unknown"** also when a file can't be read, or a flagged turn had two models. A session with a break that could be anyone's counts only under "unknown": otherwise the others would look better than the records show.

## Enough, and chance

- Under **5** sessions (or hand-offs) in the fair count, a measure says "Not enough yet". Same minimum as M5.
- AIs are compared only when both have enough: tools with tools, models with models, and each version of a model with the version used most. "unknown" is never compared.
- **Fisher's exact test** answers: if both were equally good, how often would luck alone give a difference at least this big? Tools, models and versions each get a third of 5%, split over the comparisons made there, so the risk of even one wrong claim stays under 5%. Comparing all versions with each other made 1,378 pairs on the large database, and then nothing could stand out. Otherwise: "could be chance". It's exact for small numbers and needs no dependency.
- Lists are in the order of how much each was used, never of how well it did.
- It describes your sessions. AIs that got different work or rules can differ for that reason, and the explanation says so.

## Numbers in "From your projects" that were wrong

M5's function is replaced. Its definitions stay, but three cases were counted wrongly, and change:

1. **A hand-off nobody has answered yet counted as one that lost nothing.** Nothing had been checked. It's left out until the AI answers. The same goes for one where a rule couldn't be checked and none was seen lost.
2. **A hand-off counted for the AI it was meant for, even if the note was sent in another one.** It now counts for the AI that got it.
3. **A chat that goes on from another and repeats its lines** (older Codex versions) counted that chat's context changes a second time.

## Choices

- **Period:** sessions last active in the last 90 days, and hand-offs made in them, as in M5.
- **Every level has its own count** (tool, model, version), because unknowns and shared sessions don't simply add up.
- **Evidence:** the answer lists each session once (file, session, project), and every measure points at them with line and turn: each context change checked and the rules it missed, each break, each hand-off's note. A session without a break is cited by the line where that AI first answered.
- **With a project,** a break counts where it happened, as on the Overview.
- **Fast path:** Suggest needs only the tools' totals, so it reads no transcript and looks up no model.
- **No migration.** Storing the version on each event would save reading transcript lines back. Not needed at the speed measured ("Speed"); worth adding the next time the parser's version goes up anyway.
- **No new dependency.**

## Limits worth knowing

- The delivery check is saved only for the session that was each project's latest when Grace looked, so deliveries cover fewer sessions than breaks do.
- A version that changed and changed back between two lines that agree isn't noticed.
- If Codex was updated and no new chat was started since, nothing on record shows it.
- Only Claude Code is read as writing its version in every line. Any other tool is treated like Codex: the version the chat started with. A new adapter (M6, M7, Antigravity, Cursor) has to check which of the two fits.
- A session that two models worked in counts for both, so those two aren't quite independent when they're compared.
- Hand-offs whose chats are gone keep the result Grace saved, under "unknown" and the AI they were meant for.

## Tasks

- [x] The plan
- [x] `scoreboard.rs`: the counts for each tool, and `suggest.rs` uses them
- [x] Models and versions
- [x] Enough, and chance
- [x] `GET /api/scoreboard` and `grace scoreboard`
- [x] Speed on a large made-up database

## Speed

`cargo test --release -p grace-core --test scoreboard_speed -- --ignored --nocapture`, on the Linux build machine: 2,000 sessions in 90 days, 2 million events, 645 MB, 128,000 rule checks, 200 hand-offs, one session in ten with two models and one in twenty updated partway.

| What | Time |
|---|---|
| The whole Scoreboard | 224 ms |
| One project of 20 | 51 ms |
| From your projects, both tools | 64 ms |

Not measured on Windows, where opening a transcript costs more. The Scoreboard opens one for each Claude Code session in the period. The whole answer is 2.6 MB of JSON at that size, nearly all of it evidence.

Found on the way: SQLite doesn't pick the `events_kind` index by itself for `session_ref = ? AND kind = ?`, and reads through the whole session. `INDEXED BY events_kind` made that lookup about 40 times faster here. Other queries with the same shape may gain too; they weren't touched.

## What the screen needs

- **Data:** `GET /api/scoreboard?days=90&project=ID`, both optional. `days` is 1 to 3650, `project` the project's number. 400 and 404 say what's wrong.
  - `tools[]`, each with `sessions`, `arrived`, `broke`, `lost`, and `parts[]` (its models, and in those its versions), in the order to show them.
  - Each measure has `all` and `fair` (`count`, `total`), `enough`, and `evidence[]`.
  - `evidence[].session` is a place in `sessions[]`. Its `session_ref` opens the session page at `line_no`; `null` means there's only the file name to show. `hand_off` opens the hand-off's page. An empty `rules` means all was well there.
  - `comparisons[]`: `measure`, `first`, `second`, their fair counts, `luck` (0 to 1), and `better`: `first`, `second` or `null` for "could be chance".
  - `method[]`: the explanation, in plain words. For the screen these belong in `en.ts`, with `least` and `days` filled in.
- **Show:** a card for each tool with the three counts ("212 of 220", never a bare percentage), its models and versions folded under it, "Not enough yet" with what it takes, and a way from each number to its sessions. A period (30, 90, 365 days) and a project to choose. One "How this is counted" part.
- **Don't** sort by how well an AI did, and don't colour one as the winner unless `better` says so.
- **States:** no sessions at all, sessions but no rules or checks yet (point to Rules), loading, and a failed scan (`ScanProblem`).
- Draw the evidence when it's opened: there can be thousands of places.
- The API only reads what the last scan found. The screen starts one as the others do (`useScan`).

## For the shared documents

- **STATUS:** M9's Scoreboard engine is built on `claude/m9-scoreboard` (this plan): counts by tool, model and version, `GET /api/scoreboard`, `grace scoreboard`. Next: its screen. Three numbers in "From your projects" were wrong and are fixed (above). Open question: store the version on each event the next time the parser's version goes up?
- **Spec §8.10:** the three measures with their two counts, the minimum of 5, Fisher's exact test, "unknown", and the CLI command. **§8.6:** "From your projects" comes from `scoreboard.rs`; a hand-off counts once its AI has answered, and for the AI that got the note.
- **DESIGN:** a Scoreboard screen as above. The name table has "Scoreboard / Retention Index" with the code name `retention`; the code uses `scoreboard`.
- **ARCHITECTURE:** in the names table, Scoreboard is `scoreboard.rs`. In §3: "`scoreboard.rs`: how well each AI kept the rules, by tool, model and version, and the counts behind "From your projects". It only reads: the database, and one line of a Claude Code transcript to learn its version." In the API list, `scoreboard.rs`; in the CLI's files, `scoreboard.rs`.
- **CHANGELOG:** Added: `grace scoreboard`, how well each AI kept your rules. Fixed: "From your projects" counted hand-offs that nobody had answered, counted some for the wrong AI, and counted context changes twice in some older Codex chats.
