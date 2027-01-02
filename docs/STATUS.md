# Status

**Current milestone:** everything up to M9 is built, and on `main` since 2027-01-02: M6 (Everywhere), M7 (Safety), M8 (Find the moment) and M9 (the Scoreboard, and Antigravity), with their screens (pull requests 17 and 18), the security review's fixes (20), and six smaller pieces (19, "The six pieces"). Next: try it all on the maintainer's Windows computer (Queue item 12), and fix what that shows. The engine parts of M6 to M8 are on `main` since 2027-01-01 (pull request 14), and the browser extension's store package since 2027-01-02 (pull request 16). Before it: M5, Ask Grace and Suggest an AI, on `main` since 2027-01-01 (pull requests 12 and 13), from the plan the maintainer approved that day (`docs/plans/m5.md`). Before it: M4, Hand-off, on `main` since 2027-01-01 (`docs/plans/m4.md`). Building comes first now: releases, signing, the website and testers wait until M9 is done (Decisions). Before it: M3, Where you left off, on `main` since 2026-12-29, from the plan the maintainer approved on 2026-12-17 (`docs/plans/m3.md`; its checkboxes show where it stands). `0.3.0` is public as an early preview since 2026-12-29. Before it: M2, Why it broke, tagged `v0.2.0` on 2026-12-11 (`docs/plans/m2-design.md`, `docs/plans/m2.md`); M1, Rules and delivery check, tagged `v0.1.0` on 2026-12-03 (`docs/plans/m1.md`). M0, M1 and M2 close with the maintainer's checks in the Queue.
**Last session:** 2027-01-02. The real installers were tried on GitHub's Windows, macOS and Linux, and what that showed was fixed ("The real installers"). Before it, the same day: Six finished pieces were joined ("The six pieces"), and everything that was ready went into `main`. Before it, the same day: M8's screen was built, and fitted to the other screens ("M8's screen"). Before it, the same day: Seven finished branches were joined, looked at and reviewed ("The second join"). On 2027-01-01, the five branches with M6, M7 and M8's engine parts were joined ("M6, M7 and M8 progress"). The session before, the same day, built M5 from start to end ("M5 progress"). On 2026-12-31: M4's Tasks 0 to 8 are done on the branch: Codex's sessions, delivery and verdicts there, the hand-off, its screens, blocks in Codex, and letting the AIs ask Grace. Task 9's real story, speed limits and fresh review are done too. On `main` the same day: on Windows, crash reports now stay on the computer ("Before the public beta"). So is "About Grace", with the license of everything she's built with; the Linux AppImage didn't meet R16, so Grace no longer makes one. All of it goes out with the next release. Decisions from M1 are in `docs/HANDOFF.md`; the code map is `docs/ARCHITECTURE.md`.

## Done

- Build spec v2 (`docs/GRACE_SPEC.md`) and design guide (`docs/DESIGN.md`) written, 2026-11-26
- Mascot master render added to `assets/brand/grace-mascot.png`; logo added as `assets/brand/logo.jpeg`
- 2026-11-27: dev tools installed (MSVC Build Tools 2022, Rust 1.100.0, GitHub CLI 2.106.0 signed in, Blender 5.3.0, pnpm 12.23.0; Node 22.22.2, Git 2.55 already present)
- 2026-11-27: project moved out of OneDrive to `C:\dev\grace` (OneDrive would sync build output; short path with no spaces)
- 2026-11-27: read-only discovery done (findings below)

## Decisions

- **Mascot is a live, interactive 3D model** (maintainer, 2026-11-27). Replaces DESIGN.md's "CSS only, no live 3D". Only a 2D render exists, so the model is built by script in Blender (`grace.blend` -> `grace.glb`, flat colours, target under 300 KB) and drawn with three.js. Small sizes use still renders of the same model. Update DESIGN.md and spec budgets in the same change.

- **Window RAM budget raised to 250 MB** (maintainer, 2026-11-27), so live 3D Grace fits. WebView2 alone uses about 170 MB, and live Grace adds about 45 MB while she's on screen. Spec §11 updated.

- **Free to build, ship and use** (maintainer, 2026-11-27): permissive open-source dependencies only, free CI and hosting, no paid services. New rule R16 in AGENTS.md; spec §4 principle 9.
- **Made with the M0 plan (2026-11-27):**
  - public repo `smitkohale/grace`, created at the end of M0 after one more check with the maintainer;
  - Apache-2.0 license;
  - Windows signing through the SignPath Foundation (free for open source); macOS unsigned with the "Open Anyway" step;
  - website at `smitkohale.github.io/grace`;
  - the leaf logo on the website and README only, with the app icon from Grace's head;
  - small boxy arms, hidden at rest.
  - See `docs/adr/0001-stack-mascot-free.md`.
- **Grace's own hook, though a refusal takes about 0.1 s** (maintainer, 2026-12-04). The hook spike measured p50 107 ms and p95 175 ms end to end, over the M2 plan's 100 ms gate. Grace's own share is under 2 ms; the rest is Claude Code starting the hook through Git Bash and handling its reply. Claude Code's deny rules would skip that cost, but they can't refuse in the rule's words, check text or "run this first", or count blocks. The hook only runs for the tools a block covers, in projects with a block.
- **Explain and block; cite, don't quote** (maintainer, 2026-12-03, with the M2 design). Fix it for an Ignored rule turns on a block for it. Reports and tests in a project's `.grace/` folder cite the transcript (file, session, line, turn) and quote only the rule, the part that broke it and the person's own note. The full evidence stays in the app.
- **M2's merge commits keep their email address** (maintainer, 2026-12-11). GitHub made the merge commits for pull requests #1 and #2 with the account's personal address. Changing them would mean rewriting `main`, and GitHub would still show them on the pull requests. Queue item 7 keeps later merges on the no-reply address.
- **No Linux AppImage** (maintainer, 2027-01-01). It carries GPL and LGPL system libraries, which R16 doesn't allow. Linux gets the `.deb`; systems that can't install one have no download for now. Details under "Other people's licenses" in the Queue.
- **An early preview first** (maintainer, 2026-12-17). To publish sooner, `v0.2.0` went public as a GitHub pre-release, and the first five-person test runs on it. The maintainer asked for it to be published before their own install check, so the release CLI's first scan was checked on real sessions instead, and the maintainer installs the Windows build before sending the link to anyone. The website, auto-update and the in-app feedback button move to before the public beta. Until then the README is the homepage, with download steps and a "Report a problem" link to a GitHub issue form. Spec §5 updated.

- **Build first, then production** (maintainer, 2026-12-29). Grace gets built to the end, M4 to M9, before any more work on releases, Windows signing, the website, auto-update, testers, the public beta or the launch. It replaces "publish as soon as possible" from 2026-12-17. `0.3.0`, which was nearly out, still gets finished. Spec §5 and §14 updated.
- **Everything in M5 to M9 stays in** (maintainer, 2027-01-01, passed on by the planning session, like the two below). That includes the browser extension, M8 and support for more AI tools. Publishing waits until it is built. The aim is to have everything built around 10 January, or 15 to 20 January if needed.
- **No Apple developer account** (maintainer, 2027-01-01): it costs $99 a year. The Chrome Web Store's one-time fee of about $5 is accepted, as an exception to R16.
- **Medium effort for Grace's sessions** (maintainer, 2027-01-01), from now on.
- **M5's plan approved** (maintainer, 2027-01-01), with every recommended answer (`docs/plans/m5.md`).
- **M6, M7, M8 and M9's engine parts started side by side** (maintainer, 2027-01-01), each in its own session, ahead of rule R2's usual plan and OK for each milestone. Their plans were written as they were built. The maintainer also approved joining the five branches for M6 to M8 into one pull request. Merging that into `main` needs their own yes.
- **The finished screens, M8, the Scoreboard and Antigravity joined into one pull request** (maintainer, 2027-01-01, passed on by the planning session). Merging that into `main` needs their own yes. They also confirmed the four choices in `docs/plans/m7-screens.md`. The other plans' choices are still theirs to change.
- **Linux notifications through `notify-rust`** (maintainer, 2027-01-01): named as a dependency. Tauri's plugin already brings it, so no package is new.
- **Find the moment's screen** (maintainer, 2027-01-02, passed on by the planning session): it has a page of its own, the limit can be changed, the button shows without a key, and a notification tells when a search ends.
- **Rust 1.89 is the oldest version that builds Grace** (2027-01-01), up from 1.88, for Safe stop's file locks.

## Discovery findings (2026-11-27)

| Tool | Installed | Sessions |
|---|---|---|
| Claude Code | Desktop app (Code tab); `claude` CLI not on PATH | `~/.claude/projects/<encoded-path>/<id>.jsonl`, 3 files (2.4–20 MB), all v2.1.330 |
| Codex | data folder present; `codex` not on PATH | `~/.codex/sessions/YYYY/MM/DD/rollout-*.jsonl`, 11 files, no `.zst` yet; index is `state_5.sqlite` (spec says `state.db`) |
| Antigravity CLI | `agy` 1.1.5 | `~/.gemini/antigravity-cli/` (`history.jsonl`, conversation cache); IDE data in `~/.gemini/antigravity/brain/` |
| Ollama | no (API not responding) | n/a |
| Cursor | no | n/a |

Credential files seen by name only and never opened: `~/.codex/auth.json`, `~/.gemini/oauth_creds.json`, `~/.gemini/google_accounts.json`.

**Claude Code 2.1.330 entry types** (counted across 3 transcripts, no content read):
- Messages: `user`, `assistant` (content blocks `text`, `thinking`, `tool_use`, `tool_result`, `image`)
- Request records (delivery-check evidence), content-addressed:
  - `api-request`: `params` (model, betas, thinking, effort), `shapeHash`, `tail` (blob hashes), `keep`, `cacheControl`, `requestDigest`
  - `api-request-shape`: `shape.system` (system prompt blocks) + `shape.tools`, keyed by `shapeHash`
  - `api-request-blob`: one message keyed by `hash`
- Instruction evidence: attachment `instructions` (`files[]` with `path`, `type: "Project"`, `content`), attachment `prompt_snapshot` (`systemPrompt[]`)
- Compaction: `system` / `compact_boundary` with `compactMetadata` (`trigger`, `preTokens`, `postTokens`, preserved segment), then a `user` entry with `isCompactSummary`, plus `compact_file_reference` attachments
- Resume / fork: `derived-from` (`sessions[]` with `id`, `via`); `relocated` (cwd change)
- Hooks: `system` / `stop_hook_summary`, attachment `hook_additional_context` (`hookEvent`, `hookName`)
- Other attachments: `environment`, `model`, `date`, `file`, `edited_text_file`, `skill_listing`, `deferred_tools_*`, `mcp_instructions_delta`, `agent_listing_delta`, `auto_mode`, `session_context`, `credential_org`, `queued_command`, `silent_turn_reminder`, `thinking_drop`, `remote_session_change`
- Bookkeeping: `custom-title`, `agent-name`, `last-prompt`, `queue-operation`, `mode`, `tools-used`, `data-flow-records`, `atis-latch`, `file-history-snapshot`, `file-history-delta`, `cost-state`

**Spec corrections to make in the M0 commit (R14):**
- Task lists in Desktop sessions come from `mcp__ccd_turn__update_plan`, not TodoWrite/TaskCreate (none seen). Adapter must support all three.
- Request snapshots are split into shape + blobs, deduplicated by hash. Rebuilding a full request needs the blob chain; confirm how `tail`/`keep` cover earlier messages.
- Codex index file is `state_5.sqlite`, not `state.db`.
- `claude` CLI may be absent when only the Desktop app is used: connecting Claude Code can't rely on `claude plugin install`.

## M0 progress (2026-11-27)

Done and committed, with tests green (Rust fmt, clippy and tests; Biome, Vitest; Playwright in Edge):
- Tasks 0–5 in `docs/plans/m0.md`:
  - repo setup and spec fixes;
  - event model and redaction;
  - Claude Code reader (parses 100 MB in 1.9 s);
  - SQLite store with incremental scans;
  - `grace doctor`, `grace sessions`, `grace serve`;
  - the UI: onboarding steps 1–2, Sessions list, session detail.
- Checked against this machine's real transcripts. That found three things, now fixed:
  - turns count from 1;
  - two new attachment types, caught by the drift log;
  - stored sessions are re-read when the parser version changes.

Task 6, 3D mascot, done:
- `assets/brand/mascot/build_grace.py` builds `grace.glb` (177 KB) from pixel measurements of the master render. `--compare` renders an aligned front view for overlays.
- `ui/src/mascot/` shows her live with three.js. It matches the master's camera (about 6° down, long lens), sampled colours and soft studio light with shadows.
- Stills (WebP, 6–28 KB) and the app icon come from `ui/scripts/render-stills.mjs`.
- DESIGN.md §5/§7 and spec §11 updated.
- The repo is public at https://github.com/smitkohale/grace (maintainer said yes on 2026-11-27).

Tasks 7–8, desktop app and CI, done:
- `app/src-tauri` runs the engine in-process. The local API binds a random 127.0.0.1 port with a fresh token, and the window gets both through the `api_info` command. Icons come from Grace's head.
- Checked on this machine through WebView2's debugging port: Find your tools shows the real tools, and Continue opens the Sessions list.
- RAM (debug build; private working set, WebView2 included):
  - about 165–175 MB on Sessions;
  - 215 MB with live 3D Grace on screen;
  - 207 MB on Sessions after onboarding;
  - the engine itself uses 4–10 MB.
  - All within the 250 MB budget, raised from 200 MB by the maintainer so live 3D Grace fits. Measuring also found three GPU-memory leaks in the mascot, now fixed.
- CI (`.github/workflows/ci.yml`) is green on Windows, macOS and Linux:
  - engine and CLI checks;
  - UI lint, tests and build;
  - onboarding end to end;
  - desktop app lint on Linux;
  - license allowlists;
  - CLI size (7.1 MB of 15 MB).
- `release.yml` builds draft installers on `v*` tags.
- Scope note: bundling the `grace` CLI as a sidecar moves to M1, where hooks first need it. M0's app runs the engine in-process.

Task 9, ship:
- Tagged `v0.0.1`. The release workflow built one draft release (private until published) with four installers:

  | Installer | Size |
  |---|---|
  | Windows | 3.86 MB |
  | macOS (universal) | 9.54 MB |
  | Linux `.deb` | 4.73 MB |
  | Linux `.AppImage` | 79.43 MB |

- The AppImage carries its own copy of the Linux web engine, so it can't meet the 20 MB budget. Per R14, the spec and `check-sizes.mjs` now report it without budgeting it. The Linux job of the `v0.0.1` run still shows that size failure; the next tag will be green.
- Tagged `v0.0.2` with the accessibility fixes and desktop zoom (below). Its draft release has the same four installers: Windows 3.87 MB, macOS 9.54 MB, `.deb` 4.73 MB and `.AppImage` 79.43 MB. Every job passed. `v0.0.1`'s draft was deleted at the maintainer's request; its tag stays.

Accessibility pass (2026-11-27), done:
- New end-to-end checks (`ui/e2e/accessibility.spec.ts`) cover every M0 screen, in light and dark:
  - text and input contrast;
  - no sideways scrolling at 480 px (the smallest window at 200% zoom) or 320 px;
  - a skip control that reaches the main content;
  - a title for each screen;
  - clear screen-reader names for session rows;
  - an announced tool count;
  - Grace holding still with reduced motion.
- They found, and these fixes resolve:
  - the "Found" and "Not found" chips and the "1 compaction" label below 4.5:1 contrast;
  - a search-box border at 1.2:1;
  - a Sessions list that cut off its columns at 200% zoom;
  - a skip link that reloaded the page instead of moving focus;
  - every screen titled just "Grace".
- Dark mode also hid the eyes of the sidebar logo; fixed.
- The desktop window can now be zoomed with Ctrl or Cmd and + or −. That isn't tried by hand yet; it ships in the next installer.

## M1 progress (2026-12-03)

All 8 tasks are done; details and evidence are in `docs/plans/m1.md`. Built test-first throughout.
- **Rules:** `.grace/keep.toml`, imported from AGENTS.md and CLAUDE.md, and written into Grace's block in AGENTS.md.
- **Change history:** every file Grace writes is backed up, and undo restores the exact bytes. Undo refuses if the file was edited since.
- **Evidence:** a blob index, and requests rebuilt from base/keep/tail.
  - Real data showed that only injected messages get blobs: 792 blobs for 5,156 referenced messages. Spec §7.6 updated (R14).
- **The delivery check:** reached, cut short, changed or lost at each context change, plus CLAUDE.md shadowing. `grace manifest` exits 1 when a pinned rule is lost.
  - On this machine it found R16 lost at the start of the session that built M0 (R16 was added mid-session) and reached after the compaction.
- **API and screens:**
  - setup steps 3–4, Projects with the Rules tab and status cubes, and Connections with Undo;
  - all covered by the accessibility checks;
  - one end-to-end test walks the whole flow: set up rules, see R2 lost at line 17, connect AGENTS.md, undo byte for byte.
- **Live mode:**
  - a watcher triggers a rescan and a check, with one notification per lost pinned rule;
  - the tray has a status line, Open Grace, Pause Grace and Quit;
  - memory: 150.6 MB with the window open, 5.5 MB in the tray (budgets 250 and 60).
- **Plan decisions written into the spec and DESIGN.md:**
  - live checks come from the file watcher, not hooks;
  - hooks and the CLI sidecar move to M2;
  - Connect writes the AGENTS.md block and the `@AGENTS.md` line in CLAUDE.md;
  - closing the window keeps Grace in the tray;
  - a new "Changed" cube.
- **Not checked yet** (Queue item 1): seeing the notification itself, reopening the window from the tray, and Ctrl and + zoom.
- **`v0.1.0` draft release** (private until published):

  | Installer | Size |
  |---|---|
  | Windows | 4.14 MB |
  | macOS (universal) | 10.21 MB |

  - Linux didn't build. Tauri's tray feature needs an appindicator library when packaging, and the release workflow now installs it. The next tag will build Linux too.

## M2 progress (2026-12-03)

Built on the branch `m2-why-it-broke`. The checkboxes in `docs/plans/m2.md` show each step.
- **Task 1, the database race (Queue item 5): fixed.**
  - **Cause:** SQLite waits out its busy timeout only when a connection asks to write while it holds no other lock. A connection that has started reading and then writes is refused at once, because waiting could deadlock. `Store` did that in three places: switching a new database to WAL mode, running migrations, and `write_session`.
  - **What it broke:** on a first run of `grace serve`, the scan could lose to the first screen request, store nothing, and the project never appeared (CI's failure on `2ba459b`). In the desktop app, two scans at once could fail a round without telling anyone.
  - **Fix:** every transaction takes the write lock as it begins (`BEGIN IMMEDIATE`), and the switch to WAL mode retries while SQLite reports busy. Migrations re-read the schema version once they hold the write lock, and run in one transaction. The busy timeout went from 5 to 15 s, since one session's parse can hold the lock for up to 10 s.
  - **Evidence:** the two race tests in `crates/grace-core/tests/store.rs` failed with "database is locked", then passed five runs in a row. They now run in every `cargo test`. Fresh `grace serve` starts lost their scan 0 times in 20, down from 9.
- **Task 2, the hook spike: done.** One real Claude Code session (2.1.334, the desktop app) in a throwaway project.
  - Hooks run through Git Bash, a quoted path with spaces works, and the desktop app reads `.claude/settings.local.json`. Refusals held in default, accept-edits and auto modes.
  - Grace's own time is 1.8 ms (p95), but a refusal takes about 0.1 s end to end (p95 175 ms). Claude Code starts each hook through Git Bash and then handles its reply. That's over the plan's 100 ms gate, and the maintainer said go ahead.
  - The findings are under Task 2 in the plan and in spec §9.
- **Task 3, parser v3: done.** Tool calls, user messages and tool results keep their line's byte offset, so Grace reads a whole command back from the transcript instead of its first 160 characters. Every session is read again once after the update. 100 MB still parses in under a second (0.92 s).
- **Task 4, checks on rules: done.** A rule can carry a check that Grace tests without AI: a command (Bash or PowerShell), edits in a folder, text written into files, or "run this first".
  - `grace keep add "…" --check KIND=VALUE` adds a watched check. A pattern Grace can't read is explained in one line.
  - Grace suggests a check from the rule's own words: "Use pnpm, never npm." gives "commands containing `npm`".
  - New dependency `globset` (with `bstr`), both under MIT-allowed licenses. The CLI is 8.03 MB on Windows; globset and the new code add about 155 KB of it.
- **Task 5, change groups and undo: done.**
  - Changes made together, such as one Fix it, are undone together or not at all. A refusal names the file that stopped it.
  - When a file changed after Grace wrote it, undo now takes out just Grace's part (a line, a rule's pin and check, or a decision) and keeps a copy of the file first. Before, it refused.
  - Decisions now appear in Grace's block in AGENTS.md, under their own heading.
- **Task 6, Grace's hook: done.** `grace hook claude-code pre-tool-use` refuses a tool call that a rule with Block on forbids, in the rule's own words ("R1: Use pnpm, never npm."). After a compaction, `session-start` sends the pinned rules back.
  - When something inside Grace goes wrong, the call goes ahead and the reason goes to the hook log (`~/.grace/logs`, kept 30 days).
  - Grace's own time is 5.9 ms at p95, within the 30 ms budget.
  - `grace hook self-test` sends a sample call for each block through the hook and checks that it's refused.
- **Task 7, Claude Code's settings and the CLI on disk: done.**
  - Grace adds its hook entries to `.claude/settings.local.json` and keeps everything else in the file as it was. Undo takes out only Grace's entries, even after Claude Code has saved new permissions there.
  - The hook runs Grace's own copy of the CLI in `~/.grace/bin`. Updating that copy works on Windows while a hook is running it.
  - `grace hook remove --all` takes Grace's hooks out of every project, for the Windows uninstaller. `grace hook self-test` now tests the entry as Claude Code would run it.
  - Nothing turns a block on yet: the Block switch comes with the screens (Task 12).
- **Task 8, the verdicts: done** (built before Tasks 6–7, which wait for the spike).
  - With no AI, Grace decides why a rule broke from what Claude Code received just before it acted: never loaded, lost at a context change or in a hand-off, cut short, overridden, safety check didn't fire, or ignored.
  - Each verdict has one sentence, a confidence with its reasons, and the transcript lines it rests on. For example: "Claude Code ran `npm install` although R1 says “Use pnpm, never npm.” R1 was in what it received, and nothing contradicted it."
- **Task 9, finding breaks: done** (2026-12-10).
  - Each scan judges new tool calls against the checks that were on when they ran: each call once, a growing session incrementally. Calls the hook refused aren't breaks.
  - One incident per rule per session. Each break keeps the verdict decided when it was found, and an incident reopens if its fix is undone.
  - Flags record a break no check caught, and never notify. One notification names the rule; several say how many.
  - CLI: `grace why R1 [--last|--session ID] [--json]`, `grace flag R1 --turn N "note"` and `grace incidents [--project]`.
  - The session that started this task stopped before finishing it. This session wired the commands into the CLI and fixed three test strings that had lost backslashes.
  - The first end-to-end run right after a fresh build failed one test; the next three passed. This looks like the same cold start seen before, probably Windows scanning the new `grace.exe`. Watch for it.
- **Task 10, Fix it, the report and the test: done** (2026-12-10).
  - One fix per verdict:

    | Verdict | Fix |
    |---|---|
    | Never loaded | Connect's changes to AGENTS.md and CLAUDE.md |
    | Lost at a context change | Pin the rule, and add the re-send hook |
    | Overridden | A decision, in the person's words or "R1 wins: …" |
    | Safety check didn't fire | Repair the hook entry, then self-test it |
    | Ignored | Turn on the block, with Grace's suggestion if the rule has no check |
    | Lost in hand-off, cut short, or a check that didn't match | Advice only |

  - A fix is shown in full before anything is written, then applied as one change group with `keep.toml`, the report (`.grace/incidents/`) and the test (`.grace/tests/`), so one undo takes it all back and reopens the problem.
  - The report cites the transcript (file, session, line, turn) and repeats only the rule, the redacted matched part and the person's note.
  - `grace test [--project]` exits 0 when every test holds, 1 when one fails (naming the rule), and 2 when Grace can't run.
  - Builder's calls, for the maintainer to review:
    - A report and its test are named after the day the rule first broke, not the day Grace noticed.
    - `[expect]` may hold more than one check, so a Connect fix can check both AGENTS.md and CLAUDE.md.
    - `grace test` checks Grace's own decision in-process, without logging, so its checks don't count as blocks.
    - The re-send and self-test checks read this computer's Claude Code settings, so on a CI machine without Grace's hooks those two kinds fail. Block, Connect and decision tests work anywhere.
    - A hook fix needs Grace's CLI on the computer. Without it, Fix it says to open the Grace app once.
    - Each break now keeps its time and tool, and a change can create the folder it writes into.
- **Task 11, the API: done** (2026-12-10).
  - Problems: the list, and each problem with its sentence, verdict, confidence, timeline and evidence. The evidence is read from the transcript when it's asked for, and redacted.
  - Fix it is previewed, then applied as one change group. Advice-only problems can save their report. A turn can be flagged.
  - Rules tab: each rule's check, Grace's suggestion, how often its block refused a call this week, and its open problem. The check editor explains a bad pattern in one line. The Block switch is previewed, then applied as one group. A group of changes can be undone together, and the self-test can be run.
  - Each scan now also looks for broken rules.
  - The session that started this task stopped while re-running its checks. This session reviewed and finished it, and fixed two things:
    - A check or block Grace switches on now counts from that moment, even if `keep.toml` is saved again before the next scan.
    - The self-test runs the hook entry in Claude Code's settings only when it starts Grace's own program. A settings file could name any program, and the new self-test button would have run it.
- **Task 12, the screens: done** (2026-12-10).
  - **Problems** in the sidebar, after Projects: each problem with its rule, project, verdict and time, newest first. With none, Grace says she'll show why here.
  - **Why it broke:** the sentence, the verdict and what it means, a timeline of the session's context changes with the rule's delivery at each and the break marked, Fix it with every change shown first (and the decision's words for Overridden), Not now, and Show evidence. After a fix: "I saved a test so this can't come back silently." and Undo. Advice-only problems save their report.
  - **Sessions:** "This broke a rule" on each turn, in projects with rules. It asks which rule and what went wrong, then opens Why it broke.
  - **Rules tab:** each rule's check in plain words under Advanced, Grace's suggestion with "Use this", a small editor, and the Block switch, which shows its changes and waits for a yes. Each rule also shows how often its block refused a call this week and links to its open problem. The project's decisions are listed.
  - **Connections:** a fix, or a Block switch, shows as one entry with one Undo, from the new `GET /api/change-groups`.
  - The end-to-end tests now wait for the first screen's redirect before moving on; one run lost that race in the M1 rules flow.
- **Task 13, the desktop app: done** (2026-12-10).
  - The app carries Grace's CLI (Tauri's sidecar). Fix it and the Block switch copy it to `~/.grace/bin` for the hooks, and each start brings that copy up to date after an update. Nobody gets a copy before a hook needs one.
  - After each scan, live mode also looks for broken rules and sends one notification for what it found ("R1 was broken in Maple & Moss"). The tray's status line names the latest open problem. Turning Pause off checks at once.
  - The Windows uninstaller takes Grace's hook entries out of every project, but not when an installer runs it to update Grace (Tauri's "Uninstall before installing"): the entries run the copy in `~/.grace/bin`, which stays. `grace hook remove --all` no longer creates Grace's folder for someone who never opened Grace.
  - `scripts/prepare-sidecar.mjs` builds the CLI for Tauri before `tauri dev` and `tauri build`. The desktop check (AGENTS.md) and CI's desktop job run it first, with `--debug`.
  - Tried on this machine with scratch folders and the debug build: a fresh session running `npm install` in a watched project gave one notification and the tray line "R1 was broken in Maple & Moss". A second `npm install` in the same session joined that problem without another notification.
  - Memory: 132.1 MB with the window open, 5.9 MB in the tray (budgets 250 and 60).
  - Windows installer, built locally: 7.57 MB (budget 20), up from 4.14 MB in `v0.1.0`, since it now carries the CLI.
  - Not checked yet: CI, since the branch isn't pushed; and, from the next installer, the toast on screen and the uninstaller itself.
- **Task 14, the docs: done** (2026-12-10).
  - Spec §7.6: instruction files come back after a compaction, and the hook facts.
  - Spec §8.3: the likely verdicts, Grace's own hook, cite-don't-quote reports and tests, and what's left for later milestones.
  - Spec §9: hooks go in `.claude/settings.local.json`, and Connect adds none.
  - DESIGN.md §2 step 4 and §3: Problems, Why it broke, the Rules tab's Advanced, the tray and notifications.
- **Task 14, version 0.2.0: done** (2026-12-10), in the workspace `Cargo.toml`, `app/src-tauri/tauri.conf.json`, `ui/package.json` and `app/package.json`.
- **Task 14, the real-session check: done** (2026-12-10). The release build of `grace` 0.2.0 ran `grace serve` on this machine's real data: Claude Code 2.1.334, 5 sessions.
  - **Two bugs first.** Grace's first scan crashed, and setup waited on "Reading your Claude Code sessions…" for good. Both bugs are fixed, each with a test that failed first:
    - Grace looks for a message blob's hash in the first 400 bytes of its line, and cut the line there as text. On one real line, byte 400 fell inside "—", and Rust stopped with a panic (`8f854a4`). The bug dates from M1's parser v2, so `v0.1.0` has it.
    - That crash escaped the scan, which promises that one bad session never stops it, and left the scan job "running" until Grace restarted. Each session is now read under a catch, so a crash loses only that session and is reported with the other read errors (`a299eea`). A crash elsewhere in the scan job would still leave it running: that's in Queue item 6.
  - **The check.** A throwaway "Maple & Moss" project, in a folder with a space and an `&`, got "Use pnpm, never npm." in plain words during setup. Under Advanced, "Use this" took Grace's suggestion (Commands containing "npm"). The Block switch showed its two changes, to `keep.toml` and a new `.claude/settings.local.json`, before "Turn on". `grace hook self-test` refused its sample.
  - A real Claude Code session there (the desktop app, default permission mode) was asked to run `npm install`. Claude Code showed `PreToolUse:Bash hook error: R1: Use pnpm, never npm.` 156 ms after the call, and the session carried on and ended its turn without trying another way. Grace's log has the deny for R1, with 5.5 ms of Grace's own time.
  - After a scan, the Rules tab showed "Blocked 1 time this week", and Problems "0 problems". Connections showed the block as one entry, and its Undo put `keep.toml` back and removed `settings.local.json`.
  - The session was idle when asked, so Claude Code started it again after the block was on. Whether a session that's already running picks up a new block is still open (below).
  - `~/.grace` didn't exist before the check. It's moved out of your home folder, so your first real run starts fresh.
- **Task 14, the fresh review and its fixes: done** (2026-12-11). One fresh reviewer (Opus 5.5, since the planned Fable reviewer wasn't available) read the whole M2 diff. Each fix has a test that failed first:
  - **Critical:** when one message held two calls and the first waited at a permission prompt, a scan judged the second at once: "Safety check didn't fire", with a notification, for a call the hook then refused. A call under a block is now judged once it has a result (`85669c8`).
  - A crash anywhere in a scan or a check ends that job with a short error, which quotes no transcript, instead of leaving it "running" (`76d8ab0`).
  - Undoing one block no longer turns the others off (`3328256`). A file someone edited after a fix (its report, its test, AGENTS.md) no longer stops the undo: undo takes out only Grace's part (`c928803`).
  - A check in plain words counts only where a command starts, so a commit message, `grep npm` or `pnpm add npm-run-all` doesn't break "Use pnpm, never npm." The app now says "Commands that run “npm”" instead of "Commands containing" (`d4edf8c`).
  - A report no longer repeats the hook log's error, which can name folders on this computer. The app still shows it (`7f7a97f`).
  - The Windows uninstaller asks to close Grace before it takes the hooks out, so someone who cancels keeps their blocks (`dd1c6c9`). No console window flashes when the app runs git or Grace's CLI (`581e366`).
  - CI passed on the pull request, all 7 checks: the engine and CLI on Windows, macOS and Linux, the desktop app, the UI, end to end, and licenses. Not run yet: the toast on screen and a real uninstall.
- **Merged into `main`** (2026-12-11): pull request #1 (`c7ebc45`), then #2 (`e1ee4b4`) with serde_json 1.0.157, for the one advisory that reached Grace (RUSTSEC-2026-0650), and `docs/ARCHITECTURE.md`. CI passed on both.
- **The security checklist on the release commit** (2026-12-11), the commit that also dates 0.2.0's entry in `CHANGELOG.md`:
  - Passed: every search in sections 1–6 and 8; the checklist's tests (credential files, redaction, the API guard, writes and undo, the hook); the Rust checks (267 tests), the desktop check, the UI checks (77) and end to end (20); the licenses; both speed budgets; `pnpm audit` (nothing found); and `cargo deny check advisories` (the 4 known findings, none of which reach Grace).
  - The two merge commits GitHub made for #1 and #2 have a personal email address as their author, because the GitHub account's email privacy setting is off. Every other commit uses the no-reply address. The maintainer chose to leave them, since changing them means rewriting `main` (Decisions).
  - Section 9 passed once tagged: each installer job built from `8a1c5d2`, with the CLI inside built in the same job, and the draft release's notes say the installers aren't signed and how to open them.
- **Tagged `v0.2.0`** (2026-12-11) at `8a1c5d2`, pushed to `main` as a fast-forward, so GitHub made no merge commit. CI passed on `main`, all 7 checks; the CLI is 8.83 MB of its 15 MB. The release workflow built one draft release (private until published):

  | Installer | Size |
  |---|---|
  | Windows | 6.99 MB |
  | macOS (universal) | 17.12 MB |
  | Linux `.deb` | 9.53 MB |
  | Linux `.AppImage` | 83.94 MB |

  - Windows and macOS grew since `v0.1.0` (4.14 MB and 10.21 MB), because each installer now carries Grace's CLI. Linux builds again, with the tray library the release workflow now installs.
  - macOS carries the app and the CLI for both Apple chips, so it's at 17.12 of its 20 MB, already stripped and built with LTO. Watch it in M3. If it needs room, separate downloads for Intel and Apple silicon would each carry one copy instead of two.
- **Published as an early preview** (2026-12-17), at the maintainer's request and before their own install check: [`v0.2.0`](https://github.com/smitkohale/grace/releases/tag/v0.2.0), a pre-release with the release notes and the four installers above.
  - **The check before publishing.** The release build of `grace` 0.2.0 (the tagged code: `cargo build --release` found nothing to compile) ran its first scan on this machine's real data, with its data in a temporary folder: 6 Claude Code sessions, 198 MB, read in 2.4 s with no errors. The broken-rule check took 0.13 s and found none, and `~/.grace` wasn't created. That covers the crash `v0.1.0` had on a real transcript, but not the installer or the window: that's Queue item 1.
  - Editing the draft's notes through GitHub's API without its tag name detached it from `v0.2.0`, and its tag showed as `untagged-…`. Publishing with `tag_name` set put it back, and the tag itself never moved. Pass the tag name with every edit to a draft release.
- **The Windows install check** (2026-12-17 and 18), Queue item 1's first part, done on the maintainer's own account with the published installer:
  - **Passed.**
    - The download matched the release: 7,327,385 bytes and its SHA-256.
    - The silent install took 2.6 s with exit code 0. It installed for this user only, to `%LOCALAPPDATA%\Grace`, as version 0.2.0. It added a Start menu shortcut and a desktop shortcut.
    - Setup was marked finished 38 s after Grace's first start, against the 2-minute budget. Skipping setup leaves the same mark, so this doesn't show that going through it takes 38 s. The five testers will (Queue item 8).
    - Connect on a throwaway project with one rule wrote AGENTS.md with Grace's block, after a preview. `grace undo` then removed the file again.
    - Closing the window kept Grace in the tray, a left-click on the tray icon brought her back, and Ctrl and + zoomed, with Ctrl and 0 resetting it.
    - Memory (private working set, WebView2 included): 114 MB with the window open on Projects, against 250 MB; 4.8 MB in the tray, against 60 MB.
  - **To fix in `0.2.1`, before sending the link to testers:**
    - **A second copy.** Opening Grace from a shortcut while she's in the tray starts a second copy, with its own tray icon and watcher, so notifications could come twice. A single-instance guard should bring the running window forward instead. `tauri-plugin-single-instance` (MIT or Apache-2.0) does this and needs the maintainer's OK as a new dependency (R6).
    - **The window is slow to appear.** Started the way a double-click starts it, the window appeared after 1.46 s and the page could draw after 2.43 s, against the 1 s budget (spec §11). This was one run on this machine, and it includes Windows starting the app. Started directly, the window took 0.16 s and 0.68 s, and the page 1.23 s and 2.06 s. A third direct run never got as far as the page in the time it was given, and whether its window showed wasn't recorded.
    - **The tray icon is hidden.** Windows 11 puts a new app's tray icon behind the ^ arrow next to the clock. Someone who closes the window may think Grace quit. The release notes and README should say where she is, or the first close should say so in a notification.
  - **Not checked:**
    - The "unknown publisher" warning (SmartScreen), which shows only for a browser download.
    - The tray icon's right-click menu, including Quit.
    - Notifications, uninstalling, and a fresh Windows account. These stay under "Later".
- **`0.2.1`, the fixes from the install check: [published](https://github.com/smitkohale/grace/releases/tag/v0.2.1) as a pre-release on 2026-12-28**, with the maintainer's OK. Tagged `v0.2.1` at `86a64e1`, on `main` as a fast-forward, after CI passed (7 checks). The maintainer approved the fixes and the new dependency on 2026-12-18.
  - **One Grace.** Opening her again brings her window back, and the second copy exits (`tauri-plugin-single-instance` 2.4.5, Apache-2.0 or MIT). It also brings in another version of `windows-sys`, which is declarations only. The installers stayed within budget: Windows 6.96 MB, macOS 17.10 MB, Linux `.deb` 9.65 MB (20 MB each) and `.AppImage` 84.04 MB.
  - **No white flash.** The window starts in the theme it last had, and the page follows the system until Grace's script runs. This doesn't make her start faster.
  - **Where she went.** A note in the desktop window's sidebar says that closing the window keeps her in the tray, and where to find her icon, until it's dismissed. The README says so too.
  - **Checked on this machine**, which is in dark mode, with throwaway data and a quick test build, so its start times aren't the released app's:
    - A second start handed over in about 35 ms with her window open or closed. From the tray, her window was back, and in front, in 0.42 s. Started again 0.1 to 1 s after the first start, while she was still opening, there was one copy and one window that answered.
    - Two starts within about 10 ms of each other can still leave two copies: the plugin's lock exists a moment before the running copy can be told to open. From 11 ms apart, all 12 pairs left one. Nobody clicks that fast, so it stays as it is.
    - `0.2.0`'s window was plain white for 0.84 s on its first start and 0.44 s on the next. `0.2.1`'s never was: dark from the start, or light when Light is picked in Grace. In a light window on a dark-mode PC, one frame (about 50 ms) is still near-black. The web view draws it itself, and taking `color-scheme` out of `index.html` didn't change it.
    - The tray note shows and fits, down to 480 by 320. Dismissed, it stays away after the window is closed and Grace is restarted.
    - With the web view already in memory, `0.2.0` took 0.04 s to the window and 0.55 s to the page. `0.2.1` took 0.04 to 0.09 s and 0.54 to 0.75 s, with one run at 0.43 s and 1.07 s. The slow start above is the first one after a while, and it still needs work.
  - **The released installer, over `0.2.0`, on this machine** (2026-12-28), with the maintainer's own Grace data, backed up first:
    - The installer's pages with their defaults, which remove the old version first, left the settings unchanged and lost no projects, sessions, changes or problems. Installed again with Grace in the tray, it offered to close her, did, and opened her at the end.
    - From the desktop shortcut: one Grace and one window each time, whether her window was open, minimised (0.3 s) or closed to the tray (0.6 s). A fresh start showed the window after 0.13 s and the page after 0.8 s, and was never white.
    - Memory (private working set, WebView2 included): 108 MB with the window open, against 250 MB; 4 MB in the tray, against 60 MB.
    - The public downloads work without signing in, and the Windows one is the file tested here.
    - Not tried by hand: macOS and Linux.
  - **A flaky UI test explained.** "Find your tools" failed in full runs on a busy computer because its first query for a role can take longer than the test library's limit of 1 s. The limit is now 4 s.
  - **All checks pass:** Rust (270 tests), the desktop app's lint, the UI (87), end to end (28, with the tray note in both themes and at three window sizes), the licenses, and the security checklist's searches. Checking for vulnerabilities found one more that isn't urgent: zbus, on Linux only (the checklist's Dependency findings). Its fix needs Rust 1.87 and one more crate, so it waits for the maintainer's OK.

## M3 progress (started 2026-12-17, last worked on 2026-12-29)

Built test-first on `m3-where-you-left-off`, one or more commits per task; `docs/plans/m3.md`'s checkboxes show where it stands. It's on `main` since 2026-12-29.

- **Done:** Tasks 0 to 7, and Task 8's end-to-end test and docs. It's on top of `0.2.1`.
  - Reader v4 keeps each task's words and status, and the files each edit changed.
  - Home, the Overview and Tasks tabs, `grace resume` and `grace tasks`.
  - The brief on start, with its switch and Undo (Task 6). A real Claude Code session has used the note (below).
  - The tray says where you last worked, and CI times Home's data and the rule check behind it (Task 7; the numbers are in the plan).
- **Found on the way, and fixed:**
  - On this machine's real sessions (reader v4): the desktop app's notices were shown as what you asked, a session stayed with the folder it started in after the project moved, and a session moved into a worktree can leave an older copy of its transcript, which Sessions listed twice.
  - The rule check took 80 s on a 72 MB session in a debug build. Each context change is now checked once.
  - Two checks ending at the same moment could collide while writing a brief.
- **Reviewed on 2026-12-28, before the pull request.** Each fix has a test that failed first:
  - Tasks added together could swap numbers, a prompt after a very long notice wasn't counted, and one visit to a parent folder moved a session there for good.
  - Lost rules stayed on Home after the project's rules were gone, and a replaced transcript kept its old results.
  - Uncommitted files came from the whole repository, not only the project's folder. Reading them could also run a filter named in the repository's own git settings; now it runs none of them.
  - The Overview, `grace manifest`, `why` and `flag` missed a session that had moved to another folder. `grace hook remove` and `self-test` missed a brief in a project inside another one.
  - Turning the brief on said "I couldn't change that" when only the try had failed.
  - Home started git for every project, also in folders without a repository. On a Mac without Apple's developer tools, that opens a window offering to install them. Now Grace starts git only inside a repository.
- **Checked on 2026-12-28, after those fixes:** 339 Rust tests, 111 UI tests, 31 end-to-end tests, lint, licenses, the desktop app's lint, and the security checklist's searches and tests. Also:
  - **A first scan of this machine's real sessions** with a release build: 8 transcripts from 7 sessions in 2.8 s, no unreadable lines, and each filed under its own project.
  - **Updating from `0.2.1`**, which reads every session again. On real sessions, none of 37,732 events and 80 context changes got another number, so saved problems still point at the right lines. On made-up data, the rules, problems and changes `0.2.1` had recorded gave the same answers in 8 commands, and its change to AGENTS.md was undone byte for byte. Opened again by `0.2.1`, the updated data is refused with a message, not changed. One thing to fix: a project whose sessions had all moved to another folder stayed listed, empty, until the next scan. Now it goes in the same scan.
  - **The desktop app** on made-up data: it opens on Home, and its tray line went from "1 hour ago" to "2 hours ago" by itself.
  - **The three speed tests.** The repeated rule check failed once (389 ms, limit 250 ms) while Windows' virus scanner was reading the new files. Six more runs gave 29 to 65 ms. It now judges the middle of five steps, with the same limit.
- **On `main` since 2026-12-29:** pull request 4, with the maintainer's OK. `main` moved straight forward to `82a3673`, as for `0.2.0` and `0.2.1`, to keep a private address out of GitHub's merge commit. Pull request 5 was merged on GitHub the same day, before email privacy was on (item 7), so its merge commit has that address, like M2's two.
  - All 7 checks passed. The macOS one ran M3 on a Mac for the first time: 339 tests, and the hook's own time was 7.0 ms at p95.
  - That Mac has an Intel chip (`macos-15-intel`, free too). GitHub had too few with an Apple chip, and dropped the job on `macos-latest` twice, after 15 minutes each time. So nothing from M3 has been tested on an Apple chip, though Grace's own code is the same for both. Go back to `macos-latest` once GitHub has enough of them.
  - The app counts a dropped job as cancelled, so its Auto-fix says nothing.
- **A real try of the brief on 2026-12-29,** with the maintainer's OK: two short sessions in the Claude app, in a throwaway project, on `main`'s code (`0879764`).
  - The first added drinks to a made-up menu and left "Add a price to every item" in progress. Home showed the changed file, that task and the right next step.
  - With the switch on, the second was asked where we left off, using no tools. It said to carry on with the prices, and named Grace's note as its source. Claude Code's transcript has the note word for word, as Grace's hook sent it. Grace's part took 0.7 ms.
  - Undo put the project's Claude Code settings back byte for byte.
  - **Found and fixed:** the note said "0 turns", since another session had started the first one and nobody typed in it. The second took that as work that had hardly begun. The note, Home and `grace resume` now leave out a count of 0.
  - Not tried for real: a resumed or cleared session, and what you last asked, because nobody typed in the first session. Tests cover both.
- **`0.3.0` is public** since 2026-12-29, as an early preview. The maintainer said yes to each step.
  - **The tag** `v0.3.0` is at `6ac178f`. Pull request 6's 7 checks passed, then `main` moved straight forward to it. Before that, on this machine: 351 Rust tests, 131 UI tests, 32 end-to-end tests, lint, licenses, the desktop app's lint, the security checklist and the speed tests. Home's data for 20 projects took 21 ms (limit 250), and the hook's own time at p95 was 11.5 ms with 5 blocks and 1.2 ms for the brief (limit 30).
  - **Installed over `0.2.1` on this machine** before it was published, the way a person does. The settings, the one recorded change and every session stayed. She started without a white flash and showed her page after 0.5 s. Memory with the window open: 150 MB (limit 250).
  - **The Mac installer** was built from the tag by a one-time job on an Intel Mac, since GitHub had too few with an Apple chip and dropped `release.yml`'s job twice. The app holds the code for both kinds of Mac, its signature is valid for both, and she kept running for 20 s on the Intel one.
  - **Found on the way, and fixed:** `0.2.1`'s Mac app has a signature that isn't valid on a Mac with an Apple chip, and earlier versions were built the same way. macOS can call such an app damaged and give no way to open it. `0.3.0` is signed "ad hoc", which is free. `release.yml` now does this too, checks it, and runs on an Intel Mac.
  - **The public downloads** work without signing in, and all four match the files GitHub built. The Windows one is the file tested here.
  - **Not tried:** the Mac app on a real Mac with an Apple chip, and the Linux installers.
  - **Left over:** `C:\dev\grace-install-check\backup` holds the maintainer's Grace data from before the update, because `0.2.1` can't open the updated data. Delete it once they're happy with `0.3.0`.
- **For later:** a session started in a git worktree shows on Home as its own project, named after the worktree's folder.

## M4 progress (started 2026-12-29, last worked on 2026-12-31)

Built test-first on `m4-hand-off`, at least one commit per task; `docs/plans/m4.md`'s checkboxes and "Decided on the way" notes have the details. Not pushed yet.

- **Done:** Tasks 0 to 9. Left: the maintainer's clicks in the Queue (item 9), and the OK to push and open a pull request.
- **The story, for real, on 2026-12-31:** one Claude Code session and three Codex chats in a throwaway project. Codex broke R1 after a hand-off without the rules, Grace said "Lost in hand-off" and cited a line in each chat, Fix it added the rules, and the next Codex chat had 4 of 4 and used `pnpm`.
- **Speed, in a release build** (limits in spec §11):
  - Home's data: 68 ms for 20 projects and 1,200 made-up sessions, slowest 95 ms (limit 250). On this machine's 26 real sessions from both tools: 19 ms, slowest 41 ms. Their first scan took 9.4 s, and the slowest page 84 ms.
  - A hook's own time: 10.3 ms at p95 (limit 30). The note at a session's start: 1.5 ms.
  - 100 MB of sessions: Claude Code's in 1.5 s, Codex's in 3.4 s (limit 10).
  - The CLI: 12.4 MB (limit 15). Memory with the window open: 145 MB (limit 250).
- **Found while measuring, and fixed:** 60 broken rules in a 60 MB Codex chat took 14 s to judge, because each one looked for the rule at every earlier compaction. Now it only looks there when the rule is gone, and all 60 take 5 s.
- **The fresh review** found nothing critical, three important problems and seven small ones. Nine are fixed (`docs/plans/m4.md`, Task 9).
- **Checked on 2026-12-31, after those fixes and with `main` merged in:** 623 Rust tests, 209 UI tests, 37 end-to-end tests, lint, licenses, the desktop app's lint, and the security checklist's searches.
- **`serde_json` has one more feature on**, `float_roundtrip`: numbers in Claude Code's own settings come back exactly as they were. No new dependency in M4.
- **Not tried for real:** the Codex desktop app, macOS and Linux (tests only).

## M5 progress (2027-01-01)

Built test-first on `m5-ask-grace`, a commit or more per task; `docs/plans/m5.md` has the details.

- **Done:** Ask Grace on every screen and as `grace chat`, with no AI, Ollama, or the person's own API key; keys in the system's keychain; the preview; tasks from the chat; Suggest an AI and `grace suggest`.
- **For real:** Ollama with `qwen3.5:2b` on this laptop, with Grace's way to the internet blocked. It answered from the notes, 9 to 18 s to the first word. A model this small doesn't always name its sources, and Grace says so then. Ollama and the model were deleted afterwards.
- **Sizes:** the CLI is 12.5 MB on Windows and about 13.9 MB on Linux (limit 15). It was 15.6 MB on Linux until its pages were gzipped, which GitHub's check caught. The Mac's was 8.3 MB without the pages, which add under 1 MB. The Mac installer would be 22.5 MB, over the limit of 20, so the release now compresses it more: 17.3 MB.
- **Speed:** Home's data 23 ms, slowest 48 (limit 250). A hook's own time 9.5 ms at p95 (limit 30). Search in 100 MB of sessions 16 ms, slowest 25 (limit 100). 100 MB read in 0.8 s from Claude Code and 1.9 s from Codex (limit 10); the whole first scan of 100 MB, with the search index, took 11.7 s. Memory with the window open on setup: 149 MB (limit 250).
- **The fresh review** found 12 problems, all fixed (`docs/plans/m5.md`, Task 9).
- **Checked:** 684 Rust tests, 230 UI tests, 43 end-to-end tests, lint, licenses, and the desktop app's lint, on Windows. GitHub runs the Rust tests on all three systems.
- **The end-to-end check that kept failing on GitHub** (M4's last run on `main` too): the tests that open every screen drew live 3D Grace each time, without a graphics card, and ran out of their minute. They now use her flat picture (`withFlatGrace` in `ui/e2e/accessibility.spec.ts`).
- **The security checklist's searches** pass on this branch, and no commit has a private email address.
- **Not tried for real:** a cloud AI (that needs someone's API key; tests use a stand-in), the Mac and Linux apps by hand, and the release step that makes the Mac installer smaller, which first runs with the next release. It worked in a trial on GitHub.
- **Found at the end, and fixed:** the installers' own CLI was built before Grace's pages, so `grace serve` from an installed Grace, 0.3.0 included, only says that they aren't built yet. The window was never affected. The pages are built first now, and `scripts/prepare-sidecar.mjs` stops a release without them. Each installer grows by up to 0.8 MB, and the Mac's, which holds two CLIs, by up to 1.6 MB: about 19 MB by my estimate, still within 20.
- **The model catalog ages:** its facts are from 2027-01-01, and Suggest an AI says so when one is older than 60 days. Read them again before a release.
- **Rules on narrow windows, fixed after M5:** a rule's text on the Rules tab shrank to a few letters a line at 320 px. It now wraps below the status cubes, and `ui/e2e/accessibility.spec.ts` checks its width with one AI and with several.

## M6, M7 and M8 progress (2027-01-01)

Built in five sessions side by side, then joined on `claude/join-m6-m7-m8`, and on `main` since 2027-01-01 (pull request 14). Everything worked through the API and mostly on the command line. The screens came with "The second join" below.

| Part | What works | Plan |
|---|---|---|
| M6 packs, Ollama proxy, the extension's side of Grace | `grace pack`, `grace proxy ollama`, pairing, saved chats | `docs/plans/m6-packs-proxy.md` |
| M6 browser extension | Inserting a pack and saving a chat, in Chromium on made-up pages | `docs/plans/m6-extension.md` |
| M7 Memory check, Quick check | After each scan; `grace memory`, `grace quick-check` | `docs/plans/m7-memory-quick.md`; screens in `m7-screens.md` |
| M7 Safe stop | The switch, hooks in both AIs, `grace safe-stop`, `grace checkpoints`, the MCP tool | `docs/plans/m7-safe-stop.md` |
| M8 Find the moment, the core | Rebuilds requests and searches, with a stand-in model. Nothing uses it yet | `docs/plans/m8-core.md` |

- **M8 on real chats:** on the maintainer's real Claude Code chats, `87d8c36` rebuilt 6,578 of 6,578 requests in 16 chats with none missed, in 24.7 seconds, printing only counts. Whether a provider accepts a rebuilt request is untested, and needs the maintainer's yes.
- **Where the branches clashed:** the lists of modules, commands and routes (both sides stay), the database's migrations (M6 has 11, Memory check 12), and `fingerprint.rs` (M8's hashing in parts, with `main`'s newer way to cut blocks). A test takes a database from M5 up and compares it with a fresh one.
- **Two parts that each worked, but not together,** each fixed with a test: saving a web chat hid a project's open tasks, and hid on Home that a hand-off had lost rules.
- **The review of the whole** found more, all fixed with tests:
  - Safe stop: going back could delete a file whose name git refuses to keep, such as `git~1`, while the undo didn't have it. The other ones are in its plan.
  - Secrets in quotes inside a tool call's arguments stayed readable in the chats Grace keeps from Ollama. The fix is in the redactor, so it counts for every AI.
  - Ollama may search the web for a model on this computer, which would send words out. Such a request now waits for a yes too.
  - A saved web chat could be marked as breaking a rule, and got a made-up reason. It can't be marked any more.
- **The real extension with the real Grace,** by hand on made-up pages: pairing, inserting, saving, Undo and unpairing worked for all three sites.
- **Checked on Linux:** 1,063 Rust tests, 231 UI tests, 43 end-to-end tests, the extension's 60 tests and 11 end to end, lint, licenses, and the desktop app's lint. One Rust test, `a_project_folder_that_cannot_be_listed_keeps_its_sessions`, fails for root, which the cloud container runs as, and passes there as an ordinary user. All 8 of GitHub's checks on the pull request pass, with the Rust tests on Windows, macOS and Linux.
- **GitHub's first runs on Windows and the Mac** found two more problems in Safe stop, both fixed: undoing going back didn't bring back a name's capitals, and the lock could stay held for a moment, so Grace said that she was busy.
- **The CLI was too large:** 15.67 MB on Linux, over the limit of 15. Releases are now built for size (`opt-level = "s"`): 11.50 MB. Reading takes about an eighth longer, far from any limit: 100 MB from Claude Code in 0.8 s and from Codex in 1.5 s (limit 10), a hook's own time 6.3 ms at p95 (limit 30), search 16 ms at most (limit 100). With Safe stop on or off, its hook takes 4.3 ms when there's nothing to do. A checkpoint of 10,000 files takes 0.9 s, and going back with 1,000 changed files 1.2 s, syncing included.
- **Found while checking dependencies:** three new advisories for zbus, Linux only, which `main` has too (the security checklist). None of these branches added a Rust dependency.

## The second join (2027-01-02)

Seven finished branches, on `claude/join-screens-m8-m9`. The maintainer said yes to joining them, not to merging them into `main`.

| Part | What people can do now | Plan |
|---|---|---|
| Rules tab at 320 px | Read a rule's text in a narrow window | |
| M7 Memory check, Quick check | See what an AI noted against a rule and take it out; ask an AI whether it still knows the rules | `m7-screens.md` |
| M7 Safe stop | Switch it on for a project, look at checkpoints, go back, undo | `m7-safe-stop-screens.md` |
| M6 | Continue in ChatGPT, Claude or Gemini; About you; Ollama through Grace; pair a browser; notifications that open the right page | `m6-screens.md` |
| M8 Find the moment | `grace moment`, from a problem to its answer. No screen yet, so it isn't in the changelog | `m8-core.md`, `m8-screen.md` |
| M9 Scoreboard | How well each AI kept the rules, under Suggest an AI | `m9-scoreboard.md`, `m9-scoreboard-screen.md` |
| M9 Antigravity | Read its chats, check its rules, carry on in it | `m9-antigravity.md` |

- **Database:** Find the moment takes migration 13. Antigravity needs none. A test goes up from 10, from 12 and from nothing, and compares.
- **Parts that each worked, but not together,** fixed with tests: notifications about memories and Safe stop open their own page; saved web chats and Ollama aren't on the Scoreboard, since Grace doesn't judge them; and where something doesn't work with Antigravity (Safe stop's hooks, memories, Quick check, Find the moment), the page says so.
- **The pages were looked at** in light, dark and at 320 px, with an Antigravity chat, a memory finding and Safe stop on. They stay calm: one thing that needs a look, and one main button. One problem showed up: when a project's rules couldn't be read, Quick check and the Scoreboard said there were none.
- **Two fresh reviews** found these, all fixed with tests:
  - Find the moment would have sent a request nobody had seen, if another program wrote the chat's file again with matching fingerprints between the preview and the search. It now sends only the exact request that was previewed.
  - Its preview left some secrets readable: in a field called `password`, `data` or `signature`, and in names. They're hidden and counted now.
  - Recorded cache marks would have cost more than the limit counts. They aren't sent any more.
  - The Scoreboard could call Antigravity better only because it keeps less on record. A chat with something not on record no longer counts as "every rule arrived". So Antigravity will often say "Not enough yet".
  - When an AI in a worktree asked for Safe stop, the page led to a checkpoint of the project's own folder. And a project inside another could hide the outer one's request.
  - Words from a project's rules or from an AI could be a link in a Linux notification.
  - A double-click on one question about a cloud model could answer the next one.
  - `grace hook remove --all` missed Codex's hooks in a folder named `config`.
- **Still open from the reviews:** when an AI worked in a worktree, the page can't go back there yet, and says so. Its checkpoints are kept. Whether `grace safe-stop back` does it there wasn't tried.
- **The security review of `main`** (`claude/charming-babbage-w7n7we`) has findings of its own. They're fixed, under "Security fixes" below.
- **Checked on Linux:** 1,226 Rust tests, 320 UI tests, 63 end-to-end tests, the extension's own tests and 12 end to end, lint, licenses, and the desktop app's lint. One Rust test, `a_project_folder_that_cannot_be_listed_keeps_its_sessions`, fails for root, which the cloud container runs as. The release CLI is 12.4 MB of 15. Nothing was sent to a real AI provider.

## M8's screen (2027-01-02)

Find the moment, from Why it broke, on `main` since 2027-01-02 (pull request 18, `docs/plans/m8-screen.md`). Tried only with a stand-in AI.

- **What people can do:** see what goes where, the likely cost and the limit, and read every request. Then watch it, stop it, and read the answer with its evidence. Why it broke marks the moment in its timeline.
- **Secrets are sent too,** because the newest models refuse a chat that was changed. The page says so right above **Send and look**, with how many parts look like one. `grace moment` says it too.
- **Stop cuts off the answer under way.** It isn't counted or kept, and the provider may still charge for it. The page says so.
- **In the tray and as a notification:** how far she is, and that she's done. They compile, and nobody has seen them on a real computer.
- **Still open:** one real request (Queue item 12, number 20).
- **Checked on Linux:** 1,228 Rust tests, 348 UI tests, 67 end-to-end tests, the extension's 64 tests and 12 end to end, lint, licenses, and the desktop app's lint and tests. The one Rust test that fails for root fails here too. The release CLI is 12.4 MB of 15.

## Security fixes (2027-01-02)

All nine findings of the security review (`docs/plans/security-review-2027-01.md`) are fixed, on `main` since 2027-01-02 (pull request 20).

What Grace does now is under "Security boundaries" in `docs/ARCHITECTURE.md`. Two effects to know: the Quick check asks nothing in a project whose settings for the AI hold more than a short list of harmless names, and connecting a project stops when AGENTS.md or CLAUDE.md isn't UTF-8 text or is a link out of the repository. Redacting got about a third slower (853 KB of code and text: 0.3 to 0.4 s in a test that hits every rule).

**Checked on Linux,** with pull requests 17, 18 and 19 in: 1,266 Rust tests, 348 UI tests, 67 end-to-end tests, the extension's 64 tests and 12 end to end, lint, licenses, and the desktop app's lint and tests. The one Rust test that fails for root fails here too, and passes as another user. GitHub's checks pass on Windows, macOS and Linux.

## The real installers (2027-01-02)

Pull request 24. `release.yml` builds the three installers, and now tries them too: when it's started by hand, or when a pull request changes them. Never for a tag, and nothing is published. The steps are scripts in `scripts/try-app/`, one for each system. Run them only on a computer you throw away.

A made-up person uses the public 0.3.0 first. The new version then goes over it. Only the build that's tried gets a higher number, 0.3.1: the code still says 0.3.0.

| System | What was tried |
|---|---|
| Windows Server 2025 | 0.3.0 from its installer, waiting in the tray. The new installer over it, with what it offers on every page. Then uninstalling, with the command that Windows' settings run |
| macOS 15, Intel | 0.3.0, then the new app from its `.dmg` in its place. Opening her again after her window was closed. Quitting |
| Ubuntu 22.04 | 0.3.0, then the new `.deb` over it with apt. Quitting from the tray, the system's own updates, and removing it |

On all three she starts with her window, stays, and a second start ends by itself. Nothing she said before the update is lost, and no file in a project changes. The blocks refuse through the hooks that 0.3.0 wrote. On Windows that's Claude Code's in Git Bash. 0.3.0 doesn't know Codex, so its block was switched on after the update; it refuses in PowerShell and Command Prompt. After uninstalling on Windows, her hooks are out of both projects and of Codex's settings, other people's are as they were, and `~/.grace` is still there.

**Found and fixed.** Each was seen going wrong first:
- **Linux:** a system update put Ubuntu's own `grace`, a tool for charts, in our Grace's place, because its version number is higher. Our package is called `grace-app` now, and so will its file be: `grace-app_<version>_amd64.deb`. The README's link changes with the next release.
- **Windows:** in the tray she didn't end when Windows asked her to, so an installer waited 30 seconds. She ends at once now. Updating from 0.3.0 still takes that long, because the old one has to end.
- **Mac:** opening her again, from the Dock for example, did nothing once her window was closed. It brings her window back now.
- **Linux mostly:** when one folder couldn't be watched, she checked once and never again, and the tray didn't say so. Now it does, she looks once a minute, and she watches again when there's room.
- **While AIs write without a pause,** she checked nothing. Now she does after 30 seconds at the latest.
- **When her window can't open,** a click on her did nothing. Now a notification says why, and what helps.

The last four come from a code review. The trials or the engine's tests cover all of them from now on.

**Good to know:**
- On Linux, when 0.3.0 still runs during the update, opening Grace brings the old one back until she's quit. The README says to quit her first.
- The Linux menu entry's file has a new name too, so an icon that was pinned with 0.3.0 may be gone.
- While she can't watch a folder, the tray says "Grace couldn't check your sessions" and not what's new, though she does look once a minute.
- On a Mac and on Linux, nothing takes her hooks out when she's removed. They go on refusing (Open questions).

**Only a person can still check:** Queue item 12, "Installing".

## The six pieces (2027-01-02)

Joined in pull request 19. They had no clashes.

| Part | What's new | Plan |
|---|---|---|
| Safe stop on Windows | GitHub's Windows computer tests most of what was to try by hand. Two fixes: when an AI named the project's folder in another way, a terminal command could work on the project used last; and turning Safe stop on there names every undo | `m7-safe-stop.md`, `m7-windows-by-hand.md` |
| A real Ollama | Tried with 0.40.26, in a workflow of its own. One fix: which rules a cut prompt lost | `ollama-real-try.md` |
| Notifications on a Mac | A click opens the page. Nobody has tried it on a Mac | `m6-screens.md` |
| Updating from 0.3.0 | Checked with data that 0.3.0 itself made: nothing is lost, every change can be undone, its hooks keep working, and an update that's cut off leaves the data as it was. The installers over 0.3.0 were tried later ("The real installers") | `update-from-0-3-0.md` |
| The user guide | `docs/guide/`, in everyday words, with pictures made from invented data | |
| The Windows try-out | `scripts/tryout/` makes a throwaway folder, and the plan goes through it step by step | `windows-tryout.md` |

Two tests were wrong, not Grace:

- **The question about a cloud model** failed once on GitHub. The page takes a press in the first 0.6 s after a question goes for a double-click, and the test was that quick. It waits now.
- **Safe stop on a network share** failed on the maintainer's computer, where git doesn't trust such a folder. There the test now checks that Grace says so and changes nothing.

## Saved tests run by themselves (2027-01-02)

On `claude/saved-tests`. Why it broke promised that a problem "can't come back silently", but only `grace test` ran the tests. Now the app does, and tells when one fails (spec §8.3).

- **Only tests that Grace saved on this computer run.** One that came with a project, also from a teammate, doesn't: `grace test` still runs it.
- **Found on the way, and fixed:** the hook's self-test starts Grace's own program only as the hook now.
- **Database:** migration 14.
- **Left:** seeing the notification on a real computer.

## Queue

One piece at a time; nothing here is urgent. "Maintainer" marks the steps only you can do.

**Close M0, M1 and M2**
1. Maintainer: try Grace on Windows. [`v0.3.0`](https://github.com/smitkohale/grace/releases/tag/v0.3.0) is installed on this machine since 2026-12-29.
   - **Before you send the link to anyone:** done on 2026-12-18, except for the "unknown publisher" warning (M2 progress, "The Windows install check"). It found three things to fix first: a second copy of Grace, a slow window that starts white, and a hidden tray icon. `0.2.1` fixes them, except for the slow start.
   - **Later, when you can:** reach the Sessions list in a fresh Windows account with no terminal (M0's done-when; the five testers cover this too); a notification after a compaction loses a pinned rule; and a broken rule's notification on screen. Uninstalling takes Grace's hook entries out of every project: tried on GitHub's Windows on 2027-01-02.
2. Maintainer: compare live Grace with the master render and point out any differences.
3. Done 2026-12-17: `v0.2.0` published as a pre-release, at your request before item 1 (M2 progress), and the README's download steps and problem form merged into `main`.
4. Maintainer: free Windows signing. The application to the SignPath Foundation is ready, and nothing has been sent (`docs/plans/windows-signing.md`, 2026-12-29).
   - **Not yet:** Grace meets its rules except reputation. Of 96 projects it accepted, 4 have fewer than 100 stars, and Grace has none. Apply once people use her.
   - **A Microsoft Store version:** not now (maintainer, 2026-12-29). It's free, needs no reputation and never shows the warning, but it takes some building, and Microsoft checks your ID.
5. Done in M2's Task 1: the database race that made the rules-flow end-to-end test fail now and then. The cause and the fix are under M2 progress.
6. Done 2026-12-29: a check that fails says so. It's on `main` (pull request 5, after all 7 checks passed) and written up for `0.3.0`.
   - **In the window,** the seven pages that check your sessions show what went wrong, the reason under Show details, and Try again. They no longer say there's nothing, such as "No problems found", when Grace couldn't look.
   - **In the tray,** "Grace couldn't check your sessions", and she tries again every minute. `grace serve` logs the error, and the CLI's commands name a tool they couldn't read.
   - **Found on the way, and fixed:** a lost rule's alert was marked as shown before it was. If a later step of the same check failed, nobody saw it.
   - **Checked:** 349 Rust tests, 130 UI tests, 32 end-to-end tests, lint, licenses, and the desktop app's lint. One end-to-end test puts a file where Claude Code keeps its sessions, then puts them back and presses Try again. The desktop app was tried on made-up data by breaking its settings file: the tray said so within 3 s of the next change to a session, tried again within a minute, and went back to normal by itself once the file was mended.
7. Done 2026-12-29, with the maintainer: "Keep my email addresses private" and "Block command line pushes that expose my email" are on in GitHub's email settings. So the merge commits GitHub makes use the no-reply address from now on, and its Merge button is safe to use. The three made before (M2's two and pull request 5's) stay as they are.
8. Maintainer: find five people who didn't build Grace. `0.3.0` is public, so send them the README's download link and watch them set it up (spec §14). On Windows, check first whether Smart App Control is on: it can block Grace there, and there's no Run anyway. The targets: setup in under 2 minutes, and each of them can answer "why did the AI break this rule?" from Grace alone. Note where they get stuck, and fix that friction before moving on.
9. Maintainer: a few clicks that finish M4. They use your own Codex in VS Code, and nothing is sent until you press Enter. `0.3.0` doesn't have these buttons, so do it together with an agent and a test build, or with the next version.
   - Press **Continue in Codex** in Grace, then **Open** if VS Code asks. Is the note in the message box? Does the right folder open when VS Code already has another one open?
   - Press **Trust** on Codex's Hooks page after turning a block on.

10. A model as judge for rules without checks (spec §8.3), left out of M5 with the plan. It would send whole sessions to a model, so it needs its own design first.
11. Linux only: rustls now marks `ring` as deprecated, because it can't protect against future quantum computers. Its usual encryption is sound. Decide before the public beta whether to move to `aws-lc-rs`: a new dependency, so check its license and what it adds to the CLI's 13.9 MB on Linux.

12. Try everything from M6 to M9 on Windows. Follow `docs/plans/windows-tryout.md`: the kit in `scripts/tryout/` makes the throwaway folder. An agent does steps 1 to 7 alone, 8 to 18 take the maintainer about an hour, and the rest is optional. Copy `~/.grace` before the first update of the real Grace. Below is the whole list, also what the try-out leaves for later. **(M)** marks what only the maintainer can do: it needs their accounts, their own chats, or a yes because it costs money or sends something. An agent can do the rest on that computer.

    **Installing.** GitHub's computers did the rest ("The real installers").
    - On Windows: the warning for a downloaded installer, whether Smart App Control blocks it, the click on Uninstall in Windows' settings, and an account without administrator rights.
    - On a Mac: **Open Anyway**, dragging her into Applications, and a Mac with an Apple chip.
    - On Linux: the software installer, and her icon in a real desktop's tray.
    - On all of them: how her window, her tray icon and her notifications look. And your own data: copy `~/.grace` before the first update. **(M)**

    **Look and click**
    1. Every new page with a screen reader (Narrator), and in the desktop window itself: Quick check, Safe stop, the Scoreboard, Connections, and the text for web chats.
    2. A notification, clicked with the window open and then closed: does it open the page it's about? Also one about a memory, and one when an AI asks for Safe stop.
    3. The text for ChatGPT, Claude and Gemini: copy it and paste it there. Does its size suit them? **(M)**
    4. Pair the browser extension in Chrome or Edge, then the 15 minutes of steps in `extension/README.md` on the real three sites, signed in. Does it find every message, does a long text go in whole, and does Ctrl+Z take out only that? **(M)**
    5. The Scoreboard with your own chats: do the numbers look right, and does each lead to the right line? **(M)**

    **Memory check** (M, on that computer only, R9)
    6. Claude Code's memory folder for a project with spaces, accents, a worktree and a Windows drive letter. Which of Codex's two folders is there, whether `applies_to` has the whole path, and whether an entry that was taken out comes back. What claude-mem's `project` holds, and reading its database while it runs. How many findings are right.

    **Safe stop**
    7. The ten steps in `docs/plans/m7-windows-by-hand.md` (about 40 minutes), most of them in the try-out. GitHub's Windows computer tests the rest of what stood here as 7 to 12. **(M, yes)**

    **Antigravity**
    13. Turn it on in Connections. Do the chats, projects, times and first requests look right? Are helper chats missing, as they should be? Keep a chat busy while Grace scans: nothing should go wrong in either. **(M)**
    14. A small made-up project with an `AGENTS.md` and two rules, and one chat: the Rules tab should say that both arrived. Look at how the rules stand in the request. Then ask for something a rule forbids: does Why it broke name the right step? **(M)**
    15. Turn on the hook with Fix it or `grace hook add antigravity`, in the app and in `agy`. Does it refuse a blocked command? Does the note show up in a new chat, once? Is `{}` accepted as an answer? **(M)**
    16. Let Antigravity ask Grace: does `grace mcp antigravity` start in the project's folder? And **Continue in Antigravity**, with the note pasted by hand: does the page say what arrived? **(M)**

    **Ollama through Grace,** with a real Ollama
    17. Done 2027-01-02 on GitHub (`docs/plans/ollama-real-try.md`): both long chats, streaming, hanging up, and the web search.
    18. A cloud model: nothing may leave before the yes. **(M, yes)**

    **These cost something**
    19. A Quick check with Claude Code and one with Codex. The first chat's file stays byte for byte the same, no new chat shows up, and the real tokens are close to the estimate. The copy has what the chat had, and doesn't load the rules again. `claude.cmd` and `codex.cmd` start with the empty argument and the JSON setting intact, and Stop ends what they started. **(M, yes)**
    20. Find the moment, once, as `docs/plans/m8-core.md` says under "Trying it once for real": does Anthropic take a rebuilt request at all? It sends a whole chat, unredacted. **(M, yes)** While it looks, does the tray say how far it is? And does the notification come at the end, with the window in the back, and open the answer?

    On a Mac, later: does a click on a notification open its page, does the app find `claude` and `codex` although it was opened from the Dock, and is `~/.gemini` right for Antigravity?

**Before the public beta (after M9)**
- Website (Astro on GitHub Pages): an OS-detecting download button, the unsigned-installer steps, a privacy page.
- Auto-update: Tauri's updater with signed manifests on GitHub Releases, checking at most once a day.
- An in-app "Send feedback" button that opens a prefilled GitHub issue. Until then, the README's "Report a problem" link opens the issue form in `.github/ISSUE_TEMPLATE/problem.yml`.
- Docs: a README demo GIF. Done 2026-12-11: `CHANGELOG.md`, from 0.0.1 to 0.2.0 (each release dates its entry when it's tagged), and `docs/ARCHITECTURE.md`, how the code fits together as of 0.2.0, which replaces `docs/HANDOFF.md` §4 as the code map.
- Pick the registry name before the first published package.
- A faster first start: the window took 1.46 s and the page 2.43 s when Windows didn't have the web view in memory yet, against the 1 s budget (M2 progress, "The Windows install check"). Not looked into yet. One idea: the first check of your sessions may compete with the web view for the disk.
- Maintainer: OK the zbus update, for the Linux finding in the security checklist. It adds one crate, `zcheapstr`. The Rust version it needs (1.87) is no obstacle any more, since Grace needs 1.89. The same goes for field-offset, also Linux only, which can move off the version its authors withdrew.
- Found on 2026-12-29, while preparing the signing application:
  - **Crash reports.** Done 2026-12-31, not released yet. On Windows, if the web view that draws Grace's window crashed, its report could go to Microsoft and hold some of what was open. Grace now makes the WebView2 environment herself (`app/src-tauri/src/web_view.rs`) with `IsCustomCrashReportingEnabled` on, so WebView2 keeps the reports on the computer. The maintainer OK'd `webview2-com` and `windows` as direct dependencies (R6) and unsafe code in that one file; the app's `Cargo.toml` denies it everywhere else. No new crates, and the app's program grew by 23.5 KB.
    - **Checked on this machine,** in release builds with made-up data, against the version before it (WebView2 159). The web view's own command line gained `--edge-webview-disable-crash-reporting=1` and nothing else changed in it. A forced crash of the page left a 5.8 MB report in `EBWebView\Crashpad\reports`, and Grace kept running.
    - **Speed and memory:** over six starts each with nothing building, the page was drawn after 0.68 s on average (0.65 s before; the middle values are equal, 0.64 s), and the window appeared after 0.05 s (0.04 s before). 169 MB with the window open and 4.1 MB in the tray. Colours, zoom, reopening from the tray and a second start while she's opening all work.
    - **Not proven:** that nothing is uploaded, which rests on Microsoft's documentation, and the first start after Windows restarts, which wasn't timed. WebView2's other diagnostic data can't be turned off from Grace; the README says so. Microsoft doesn't say how long WebView2 keeps the reports, and Grace doesn't delete them.
    - **When `wry` is updated,** `ui/src/web-view.test.ts` fails until its settings are compared with `web_view.rs` again. The Rust tests there run only on Windows, with `cargo test -p grace-app`, which CI doesn't do.
  - **Other people's licenses.** Built on 2026-12-31 (`docs/plans/licenses.md`), and merged the same day (pull request 8), not released yet. "About Grace", at the bottom of the sidebar, shows her version and the license text of all 452 parts other people made: 3 fonts, 25 packages in the window, 421 Rust crates, and Rust's own library, SQLite and Microsoft's WebView2 loader.
    - `scripts/licenses.mjs` makes the list each time the app is built, and fails when a part has no text. CI runs it, with its 11 tests, on every change. No new dependency.
    - Checked: a release build of the Windows app shows the texts, with throwaway data. The list adds 39 KB to it, packed. The local installer was 8.00 MB of 20; it's bigger than a released one because the CLI also held a copy of the page. 351 Rust tests, 136 UI tests, 32 end-to-end tests and lint pass.
    - Not checked: the page on a Mac or on Linux, where only CI's end-to-end tests saw it.
    - Found on the way, and fixed: pressing Skip setup right after Continue could still open the next setup step. It made CI's end-to-end run fail once on pull request 8.
    - The public versions still lack the texts. People get them with the next release, so consider one before sending the link to testers (item 8).
    - **The AppImage was checked on 2027-01-01, and it doesn't meet R16.** The released `Grace_0.3.0_amd64.AppImage` (its checksum matches GitHub's) was unpacked and read, not run.
      - It carries 102 packages' copyright notices in `usr/share/doc`. 62 of them name the LGPL.
      - The notices point to the full LGPL, GPL and other texts on a Debian system (`/usr/share/common-licenses`), and the AppImage doesn't carry those texts.
      - At least 10 parts have no notice at all: bzip2, libcap, keyutils, SELinux, PCRE 3, liblzma, the tray library (`libayatana-appindicator3`), D-Bus, dconf and glib-networking.
      - `libjbig`, which reads one kind of TIFF picture, is under the GPL, version 2 or later. R16 allows neither the GPL nor the LGPL.
      - The `.deb` isn't affected: it uses the system's own copies of these libraries.
      - **Decided (maintainer, 2027-01-01):** stop making it. The build no longer does, `check-sizes.mjs` fails if one turns up, and the README no longer links to it. The AppImages in 0.2.0, 0.2.1 and 0.3.0 are still public. Not decided: whether to take them down.
- Done 2026-12-10: the security checklist, `docs/SECURITY_CHECKLIST.md`, run before every release (spec §12). A dry run on `c928803` passed every search and the license check; the tests weren't rerun. It records three gaps: Forget this session or project, checking dependencies for known vulnerabilities in CI, and signing. A fourth, a test that the API refuses other websites, was closed on 2026-12-11 by `crates/grace-core/tests/api_guard.rs`.
- Done 2026-12-11: the checklist's vulnerability check, by hand on `f70664d`. The UI's npm packages have none. Of 7 known vulnerabilities in the Rust crates, one reached Grace: RUSTSEC-2026-0650 in serde_json 1.0.154, where a crafted key in one tool call's input made Grace's transcript parse overflow the stack and end the whole program (one made-up line crashed `grace sessions`). Fixed the same day: serde_json is 1.0.157 and the yanked serde and pin-project-lite versions are replaced, in `Cargo.lock` only, and `survives_a_line_built_to_overflow_the_stack` in `crates/grace-core/tests/claude_code.rs` guards it. The 4 left can't reach Grace, for the reasons under "Dependency findings" in the checklist.
- Done 2026-12-11: the whole checklist on the `v0.2.0` release commit, section 9 once it was tagged (M2 progress above, and the checklist's Runs table).

**Small problems from M2's review, for later**
- A call declined at Claude Code's permission prompt still counts as a break, and notifies.
- After the hook refuses a command, a later identical call that did run in the same session can be skipped as refused: the input-hash fallback isn't tied to time.
- `grace test`'s block check passes without Grace's hook entry, and its checks that need this computer fail in CI.
- One check Grace can't read stops every check in its project, and the error reaches only the terminal or an API error, not the Rules tab.
- A group undo that fails partway doesn't put back the steps it already undid.
- Undoing a fix that pinned a rule also puts back the rule's old check, so a later check edit is lost.
- "Edits in" checks ignore case only on Windows, but macOS usually ignores case too.
- The "Run X before Y" suggestion takes any words, so prose can give a check that never matches.
- The hook self-test doesn't notice Claude Code's `disableAllHooks`.
- Running the same version's installer and choosing "Uninstall" keeps Grace's hook entries.
- Undoing a block that created `settings.local.json` leaves an empty `.claude` folder, or a `{}` file after undos in another order.
- The CLI's own AGENTS.md write still can't be undone once AGENTS.md is edited, unlike Connect's.
- Found on 2026-12-29: when Claude Code's sessions folder is missing, or one project's folder in it can't be listed, those sessions leave Grace's list until it's back, and nothing says so. Tried on made-up data: with one folder, its problems stayed and weren't counted twice afterwards. Fixed the same day (M4 Task 2): `Adapter::discover` reports folders it couldn't list, and a scan keeps their sessions and names the folder.

**Milestones** (each starts with a plan and the maintainer's OK, R2)
- M1 Rules and delivery check: built (`v0.1.0`); closes with Queue item 1.
- M2 Why it broke: built (`v0.2.0`, `docs/plans/m2.md`), public as an early preview since 2026-12-17; closes with Queue item 1. Then the first five-person user test (Queue item 8).
- M3 Where you left off: built (`docs/plans/m3.md`).
- M4 Hand-off (Codex, "Continue in…"): built (`docs/plans/m4.md`); closes with Queue item 9.
- M5 Ask Grace and Suggest an AI: built (`docs/plans/m5.md`), on `main` since 2027-01-01.
- M6 Everywhere and M7 Safety: built with their screens ("The second join"); they close with Queue item 12.
- M8 Find the moment: built with its screen ("M8's screen"); it closes with one real request and a look at the tray, Queue item 12.
- M9 Scoreboard and Antigravity: built; they close with Queue item 12. Cursor is still to come.
- Then the public beta and the launch.

To preview the web UI: `pnpm -C ui build`, then `cargo run -p grace-cli -- serve --open`.

## Open questions

- The Scoreboard: should it have a place of its own in the sidebar, and should "Side by side" name a difference at all? And should Grace store an AI's version on each event the next time the parser's version goes up?
- Antigravity: how rules look when they arrive, and what a compaction in an ordinary long chat looks like.
- Safe stop's limits: are 2 seconds, 50 checkpoints, 7 and 30 days, and 100 MB right?
- Should Grace supply a free AI key of her own, with a limit, for certain users? Not decided on 2027-01-01, so nothing is built for it. In M5 each person connects their own key.
- Name on registries: `grace-ai` or `getgrace`? (Not needed until the first published package.)
- macOS and Linux have no uninstaller step, so removing the app there leaves Grace's hook entries in projects. They keep working while `~/.grace/bin` stays (tried on both on 2027-01-02). The README says to undo her changes first. If it's gone, Claude Code carries on without them, since a hook command that fails doesn't stop the call. Is `grace hook remove --all` plus a line on the download page enough, or should Settings get a "Remove Grace's hooks" button before the public beta?
- Does a Claude Code session that's already running pick up a block turned on mid-session? The real-session check asked an idle session, which Claude Code started again after the block was on. If running sessions keep the hooks they started with, the Block switch and Fix it's block should say the block starts with the next session.
- When a block was on and a message also asked for the call, the verdict says Overridden, as spec §8.3 orders them, so Fix it records a decision instead of repairing the hook. Should a failed block come first? (Raised by M2's review.)
- Claude Code ran the spike's hooks through Git Bash. On a computer without Git Bash, does it run them through PowerShell, and does Grace's quoting still work there?
- M2's review suggests a hook health check: notice when Grace's entries are gone from `settings.local.json`, or `disableAllHooks` is on, and offer one action, "Put Grace's hooks back". Before the public beta, or later?
