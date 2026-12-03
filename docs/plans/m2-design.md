# Grace M2 (Why it broke): design

*Approved by the maintainer on 2026-12-03. `docs/plans/m2.md` turns it into tasks.*

**Spec:** `docs/GRACE_SPEC.md` §8.3, §9, §11. **Design:** `docs/DESIGN.md` §2–4.

## Why

When an AI breaks one of your rules, Grace tells you why, where and what to do, with no AI involved: one plain sentence, the moment on a timeline, the transcript lines as evidence, and one **Fix it** you can undo. It saves a short report and a test, so the same break can't come back without you knowing. From M2, Grace can also stop a rule from being broken, by blocking the tool call.

M2 ends Phase 1 ("Prove", Claude Code first). The private alpha and the first five-person user test come right after, so M2 has to work for people who didn't build it.

## What we know that shapes it

Observed on this machine on 2026-12-03 (Claude Code 2.1.330, desktop app), from entry types and line numbers only:

1. **Claude Code re-attaches instruction files after a compaction.** In both compactions where instruction files had been loaded (session `ed6248b0…` line 6374, session `2aec166e…` line 2832), every loaded file (CLAUDE.md, AGENTS.md, MEMORY.md) came back before the first request. A third compacted session had never loaded any. So for rules in Grace's AGENTS.md block, "Lost at a context change" should be rare on today's Claude Code. The likely verdicts are **Never loaded** (CLAUDE.md shadowing AGENTS.md), **Ignored** and **Overridden**, and blocking is the fix that matters most.
2. **SessionStart hooks with the `compact` matcher run in the desktop app.** Their output arrives before the first request after the compaction, and the transcript records them (`hook_success`, `hook_additional_context`).
3. **No PreToolUse hook has run on this machine yet,** so whether the transcript records one is unknown.
4. **There's no `claude` CLI here** (desktop app only), so Grace can't install a Claude Code plugin. It writes its hooks into Claude Code's settings files instead.
5. **Tool calls are stored as one-line summaries** of at most 160 characters. Checks need the full command or edit, so they read it back from the transcript by line, the way the delivery check reads rule text.
6. **Rules imported from AGENTS.md and CLAUDE.md have no checks.** Without help, only the user's flag would catch a break.
7. **The database race** (STATUS Queue item 5) matters more once M2 adds writers: flags, incidents, and checks during scans.

## Decided with the maintainer (2026-12-03)

1. **Explain and block.** Fix it for "Ignored" adds a block for that rule.
2. **Cite, don't quote.** Reports and tests in the project's `.grace/` folder name the session, line and turn, and quote only the rule and the part that broke it (say, `npm install`). The full evidence stays in the app, read from the user's own transcript.
3. **Grace's own hook** does the blocking (spec §8.3), not Claude Code's permission rules.

## Goals

- Every verdict in spec §8.3 is decided correctly, with no AI, on one fixture per verdict, and every finding cites file, session, line and turn (R10, R11).
- Breaks are found two ways, by watched checks on tool calls and by the user's "This broke a rule". Calls that Grace blocks are counted.
- Fix it, with undo, for every verdict M2 can fix, and plain advice for the rest.
- Blocking that stays out of the way: opt-in per rule, at most 30 ms of Grace's own time per call (p95), never stopping work because Grace itself failed, and undone in one click.
- A report and a test saved with each fix. `grace test` says whether each fix still holds.

## Not in M2

| Left out | Where it goes |
|---|---|
| The AI judge for rules without checks | M5, with AI providers |
| The fix for "Lost in hand-off" (pack budgets) | M4. The verdict itself is in M2. |
| "Cut short" by Ollama's context window | M6 |
| Quick check (Readback) as part of the "Ignored" fix | M7 |
| Codex and other tools | M4 and later. M2 is Claude Code only. |
| Grace's Claude Code plugin and MCP server | M4 |
| Deleting a rule; turning notifications off | Queue |
| Clicking a notification to open the screen | Blocked by the notification plugin, as in M1 |

## Must not happen

- A broken or missing Grace stops someone's work. Grace's hook fails open and says so in its log.
- Transcript text lands in the user's repository.
- Grace changes Claude Code's settings without showing the change and getting a yes, or puts a machine-specific path where a team would commit it.
- Grace nags: more than one notification per problem, or alerts for calls it blocked as asked.
- Claude Code feels slower.
- A hook opens Grace's database.

## Approaches considered (for blocking)

| Approach | Trade-off | Outcome |
|---|---|---|
| **Grace's own PreToolUse hook** | Covers all four check types, tells the AI the rule's words, and logs every decision. A process starts on each matching call, and the command must work on Windows with a space in the path. | **Chosen** |
| Claude Code's deny rules plus the hook | No process for commands and paths, but two mechanisms to explain, undo and diagnose, and most blocks say only "denied". | Fallback for commands and paths if the hook misses its budget on Windows |
| Claude Code's deny rules alone | Can't check text in edits or "run this first". | Dropped |
| A hook that asks the desktop app's local API | Fails whenever the app isn't running. | Dropped |
| A Claude Code plugin | Needs the `claude` CLI, which desktop-only users don't have. | M4 |

## The design

Everything below is Claude's proposal unless it's in "Decided with the maintainer" above.

### 1. The database race first

M2's first task fixes STATUS Queue item 5, starting from the two parked tests:
- every store transaction begins with `BEGIN IMMEDIATE`;
- the switch to WAL mode is retried while SQLite reports busy;
- migrations re-read the schema version under the write lock.

### 2. Checks on rules

A rule can carry one check in `.grace/keep.toml` (spec §8.1):

```toml
check = { type = "bash_forbid", pattern = '\bnpm install\b', block = true }
check = { type = "path_forbid", glob = "migrations/**" }
check = { type = "text_forbid", pattern = 'console\.log' }
check = { type = "require_before", first = '\bpnpm test\b', then = '\bgit commit\b' }
```

- `bash_forbid`: a Bash command matching `pattern`.
- `path_forbid`: a file edit (Edit, Write, MultiEdit, NotebookEdit) on a path matching `glob`, relative to the project folder.
  - Paths are compared with `/` separators, and case-insensitively on Windows.
  - Shell commands that touch files aren't covered, and the app says so ("Edits only: commands aren't checked").
- `text_forbid`: text matching `pattern` in what an edit writes, in files within the rule's `applies_to` (default: everything).
- `require_before`: a command matching `then` with no command matching `first` since the session's previous `then`, such as tests before each commit.
- `block = true`: the hook enforces the check. Without it, the check is watched, and breaks are found afterwards.
- In the app, checks are plain words under "Advanced": "Block commands containing …", "Block edits in …", "Block text in edits …", "Run … before …". Plain text becomes a whole-word pattern. The file accepts regular expressions for power users.
- **Suggested checks:** Grace proposes a check from the rule's words, using a small fixed list of phrasings. For example, "never edit … X" becomes "block edits in X"; "use A, never B" or "never run B" becomes "block commands containing B"; "run X before Y" becomes "run X before Y". Suggestions are shown for confirmation, never applied silently.

### 3. Finding breaks

- **Watched checks** run on each scan (desktop live mode and `grace serve`). They look only at tool calls not checked yet, in projects whose rules have checks. Full inputs are read back from the transcript by line and tool-use ID, and the 100 MB parse budget still holds.
- **Checks apply from the moment they're added.** Older tool calls aren't judged by newer rules.
- **"This broke a rule"** on any turn of a session, with a rule picker and an optional note. Also `grace flag R1 --last --turn 41 "it ran npm install"`.
  - It's offered only in projects with rules. Elsewhere, the app points to setting up rules first.
- **Blocked calls aren't breaks.** They're counted on the rule ("Blocked 3 times this week") from the hook log.
- **Incidents:** one per rule per session. Later breaks of the same rule in the same session join its timeline.
  - An incident found by a check sends one desktop notification, like M1's alerts, and the tray's status line names the latest one.
  - When one scan finds several new incidents, for example after days with the app closed, Grace sends a single notification that counts them.
  - A flag doesn't notify, because the user just made it.
  - An incident stays open until a fix is applied, and opens again if that fix is undone. "Not now" leaves it open, without reminders.

### 4. Verdicts

The evidence is what the model received when it acted: the last API request recorded before the breaking tool call. On 2.1.330 that request comes right before the reply it produced. For a flagged turn without a specific call, it's the turn's last request.

Grace classifies the rule in that request with M1's delivery check (reached, cut short, changed, lost), then decides:

1. **The rule is absent.**
   - It was in no earlier request of the session → **Never loaded**, with the reason Grace can show:
     - CLAUDE.md loaded without AGENTS.md (shadowing);
     - AGENTS.md loaded without the rule (Grace's block wasn't synced yet);
     - the file holding the rule wasn't loaded.
   - It was in an earlier request → **Lost at a context change**, naming the change in between: compaction, resume or model switch. A hand-off gives **Lost in hand-off**.
2. **The rule is cut short** → **Cut short**, naming the file and where its text stopped.
3. **The rule is present.** "Changed" counts as present, with a note that the wording differed.
   - A later instruction asks for what the rule forbids → **Overridden**, citing both. That's a user message, another instruction file, a tool result or memory whose text matches the rule's check.
   - The rule had a block active at that moment, yet the call went through → **Safety check didn't fire**. The reason comes from Grace's hook log:
     - no entry: the hook didn't run;
     - an error: it failed open;
     - an allow: the check didn't match this call.
   - Otherwise → **Ignored**.

More rules for the verdicts:
- **Decided once.** A verdict is decided when its break is recorded, and stored. Editing a rule later doesn't rewrite past verdicts.
- **Per break.** Each break keeps its own verdict. The incident leads with its first break's verdict, and its timeline shows later breaks whose verdicts differ.
- **Confidence** is high, medium or low, with reasons.
  - High: the request is on record and the rule's presence is clear.
  - Medium: some of the request's messages are unavailable, only instruction attachments exist (before Claude Code 2.1.300), or the verdict rests on a pattern (Overridden).
  - Low: no request is on record.
- **One sentence** per verdict, in DESIGN §4's words. For example: "Claude Code ran `npm install` although R1 says pnpm. R1 was in what it received, and nothing contradicted it."
- **Lost in hand-off** is decided by the same engine on a hand-off boundary. No Claude Code transcript has one, so its fixture is built in the store until M4 brings a real source.
- **Block history:** Grace records when each block is turned on and off, so it knows whether a block was active at the time of a call.
- **No block to add:** when a break wasn't a tool call (a flagged reply, say), "Ignored" gets advice, because a block can only stop tool calls.

### 5. Fix it

| Verdict | Fix it in M2 |
|---|---|
| Never loaded | M1's Connect: sync the rule into AGENTS.md, or add `@AGENTS.md` to CLAUDE.md |
| Lost at a context change | Pin the rule and add the re-send hook (SessionStart, matcher `compact`) |
| Lost in hand-off | Advice only (M4) |
| Cut short | Advice: which file, how long it is, and where it stopped |
| Overridden | Record which one wins as a Decision. Decisions show on the Rules tab and in Grace's AGENTS.md block, under "Decisions". |
| Safety check didn't fire | Repair Grace's hook entry and run the hook self-test. If the check didn't match, suggest widening its pattern. |
| Ignored | Add a block for the rule, suggesting a check if it has none |

- Each fix is described in plain words, shows the exact changes on request, is applied only after a yes, and can be undone from the Why it broke screen and from Connections (R4, R12).
- A fix's changes are recorded together, `keep.toml` included, so one undo reverts the whole fix, report and test included. Today `keep.toml` writes skip the change history, so this is new.
- Applying a fix also saves the report and the test (section 7), and the preview lists them. Verdicts that only get advice offer "Save report" instead.
- The re-send hook is offered only as this fix. Connect doesn't add it up front, because Claude Code already re-sends instruction files (finding 1).

### 6. Grace's hooks

- **The `grace` CLI on disk.** The desktop app bundles the CLI as a sidecar and copies it to `~/.grace/bin/` the first time a hook is needed, and again after an update. `grace serve` users get the same from the running binary. This adds about 3 MB to each installer, within budget.
- **Where hooks go:** the project's `.claude/settings.local.json`, which is per user and not committed.
  - Grace adds its own entries and leaves everything else untouched. The write is backed up and undoable.
  - If the file isn't valid JSON, Grace changes nothing and says why.
  - If the project is a git repository that doesn't ignore this file, the same preview offers to add it to `.gitignore`.
  - Disconnect and "Remove Grace completely" take Grace's entries out again. The uninstaller should too, if Tauri's installers allow it. If the binary is gone but an entry is left, the hook fails open.
- **Entries:**
  - PreToolUse, with a matcher for only the tools the project's blocks need: `Bash`, or `Edit|Write|MultiEdit|NotebookEdit`.
  - SessionStart with matcher `compact`, only after the re-send fix.
  - Each entry has a timeout, so a stuck hook can't hold Claude Code up.
- **`grace hook claude-code pre-tool-use`** reads the call from stdin and finds the project: the nearest folder with `.grace/keep.toml`. It applies that project's blocks, then either refuses in the rule's own words ("R1: Use pnpm, never npm.") or says nothing.
  - It never opens the database.
  - For `require_before`, it keeps a tiny per-session note under `~/.grace/state/`.
- **`grace hook claude-code session-start`:** after a compaction, sends the pinned rules as extra context.
- **Failing open:** if Grace's hook hits an error of its own, the call goes ahead and the error is logged.
- **The hook log:** every decision goes to `~/.grace/logs/hooks-YYYY-MM-DD.jsonl` (time, session, tool-use ID, tool, decision, rule, matched part). Logs are kept for 30 days.
- **Self-test:** `grace hook self-test` runs the installed command with a sample call for each block, and checks that it refuses. The "Safety check didn't fire" fix uses it, and the app can run it too.
- **Budget:** 30 ms p95 of Grace's own time per call (spec §11), with a release-mode speed test like the parser's.
- **First, a spike on this machine** (disposable, before anything builds on it). It finds out:
  - how the desktop app runs hook commands on Windows, and a command that works when the path contains a space;
  - whether the desktop app reads `.claude/settings.local.json`;
  - the full round-trip time, as well as Grace's own time;
  - whether PreToolUse runs show up in the transcript;
  - whether a refusal holds in every permission mode.

  If Grace's own time misses the 30 ms budget, commands and paths fall back to Claude Code's deny rules (see the approaches table). The full round trip includes whatever shell Claude Code starts, which Grace can't control. If it's over 100 ms p95 on this machine, Claude brings the numbers back to the maintainer before building on the hook.

### 7. Reports and tests (cite, don't quote)

- **The report**, `.grace/incidents/<date>-<rule>.md`, uses the spec's no-blame sections: Summary, Timeline, Evidence, Probable Cause, Contributing factors, Fix, Test.
  - Evidence is citations only: transcript file name, session ID, line and turn.
  - The only quoted text is the rule, the part that broke it, and the user's own note from a flag. The part that broke it is:
    - for a command or text check, the text the pattern matched;
    - for a path check, the path relative to the project;
    - for "run this first", the matched command and the command that should have come first.
- **The test**, `.grace/tests/<incident>.toml`, holds the rule, the verdict, the fix, and the facts needed to re-check it. For a block, that's the matched part of the call. For a delivery verdict, it's the files and the context change.
- **`grace test`** re-checks each test against the current setup:
  - the block still stops the matched part;
  - the rule is still pinned and the re-send hook is installed;
  - CLAUDE.md still imports AGENTS.md;
  - the Decision still exists;
  - the self-test passes.

  It exits non-zero when a check fails, so it fits CI.

### 8. Screens

- **Problems** in the sidebar, after Projects (DESIGN §3 layout). It lists incidents, newest first, each with its rule, project, verdict chip and time, and has a friendly empty state with Grace.
- **Why it broke** (DESIGN §3):
  - one sentence;
  - the verdict chip with a one-line explanation;
  - a timeline of the session, with its context changes, the rule's delivery at each one, and the break marked;
  - **Fix it** and **Not now**;
  - **Show evidence**, with the transcript lines read live from the local transcript (quoting inside the app is fine);
  - after a fix, the line "I saved a test so this can't come back silently."
- **Session detail:** "This broke a rule" on each turn.
- **Rules tab:**
  - each rule's check, in plain words under Advanced, with Grace's suggestion and a Block switch (same preview and yes as the fix);
  - how often Grace blocked each rule;
  - a link to Why it broke for a rule with an open incident;
  - the project's decisions.
- **Connect** (setup step 4 and project connect) adds no hooks. DESIGN step 4 changes to match.
- The accessibility checks cover the new screens.

### 9. CLI

- `grace flag`
- `grace why R1 [--last|--session ID] [--json]`
- `grace incidents [--project PATH]`
- `grace test [--project PATH]`
- `grace keep add … --check …` (spec §8.1)
- `grace hook claude-code <event>` and `grace hook self-test`

### 10. Storage

- A new migration, since released ones never change. It adds incidents (with their breaks and verdicts), flags, block on/off times, and a group for each fix's changes.
- Hook logs and the `require_before` notes live in files under `~/.grace/`, outside the database.

## Tests

- Fixtures, all synthetic ("Maple & Moss"), one per verdict:
  - shadowing (never loaded);
  - a rule lost at a compaction;
  - cut short;
  - overridden by a later user message;
  - a block that didn't fire;
  - ignored;
  - lost in hand-off, built in the store.
- Unit tests for:
  - each check type and the suggester;
  - the hook's decisions, from stdin to stdout;
  - the settings merge: others' entries kept, idempotent, exact undo;
  - the sidecar path with a space in it;
  - reports and tests (snapshots), and `grace test`.
- Playwright:
  - a watched check finds a break → Why it broke → Fix it → undo;
  - flag a turn;
  - turn on a block from Advanced.
- A release-mode speed test for the hook.
- On this machine: the spike, then a real Claude Code session where the hook stops a forbidden command.

## Docs to change (R14)

- Spec §7.6: Claude Code re-attaches loaded instruction files after a compaction (2.1.330).
- Spec §8.3: the likely verdicts, blocking through Grace's own hook, cite-don't-quote reports and tests, and what's deferred (AI judge, hand-off fix, Ollama).
- Spec §9 and DESIGN §2 step 4: hooks go in `.claude/settings.local.json`, and Connect adds none up front.
- DESIGN §3: the Problems page and the Why it broke details.
- STATUS: the decisions and the queue.

## Done when

- Spec §14: all verdicts correct on fixtures, Fix it works with undo, and the test is saved.
- The hook stops a forbidden command in a real Claude Code session on this machine, within budget.
- The checks are green in CI, and `v0.2.0` is tagged. The private alpha follows once the queue's "Before the private alpha" items are done.

## Left to the builder

Table layouts, API shapes, sentence templates, how the timeline is drawn, the suggester's phrase list, whether plain-text patterns are case-sensitive, file names, and the build order in `docs/plans/m2.md`.

Checks need no new dependency: grace-core already has `regex`, and globs can be translated into patterns. If the plan prefers a glob library, it asks first and notes the size (R6).
