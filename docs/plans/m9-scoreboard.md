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
- AIs are compared only when both have enough: tools with tools, models with models, and the versions of one model with each other. "unknown" is never compared.
- **Fisher's exact test** answers: if both were equally good, how often would luck alone give a difference at least this big? Grace names a better one only when that's under 5% after multiplying by the number of comparisons she made. Otherwise: "could be chance". It's exact for small numbers and needs no dependency.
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
- **No migration.** Storing the version on each event would save reading transcript lines back. Not needed at the speed measured (below); worth adding the next time the parser's version goes up anyway.
- **No new dependency.**

## Limits worth knowing

- The delivery check is saved only for the session that was each project's latest when Grace looked, so deliveries cover fewer sessions than breaks do.
- A version that changed and changed back between two lines that agree isn't noticed.
- If Codex was updated and no new chat was started since, nothing on record shows it.

## Tasks

- [ ] The plan
- [ ] `scoreboard.rs`: the counts for each tool, and `suggest.rs` uses them
- [ ] Models and versions
- [ ] Enough, and chance
- [ ] `GET /api/scoreboard` and `grace scoreboard`
- [ ] Speed on a large made-up database
