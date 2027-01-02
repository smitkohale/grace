# Architecture

How Grace is built today, as of 2027-01-02: 0.3.0, plus M4 to M9. The spec ([`GRACE_SPEC.md`](GRACE_SPEC.md) §6–7) describes where Grace is going; this file describes the code as it is. When the parts, or the way they fit together, change, update this file in the same commit.

## 1. The big picture

Grace is one engine with three ways in:

- **grace-core** (`crates/grace-core`), the engine: a Rust library that reads sessions, checks rules, explains breaks and changes files safely. None of it needs an AI (R10).
- **The desktop app** (`app/src-tauri`): runs the engine and its local API in-process, and lives in the tray.
- **The CLI** (`crates/grace-cli`, the `grace` program): commands for power users and CI, `grace serve` for a browser, and the hook that Claude Code runs before tool calls and when a session starts.
- **The web UI** (`ui/`): React screens, shown in the desktop window or a browser. It reaches the engine only through the local API.

```
web UI (React screens)
  │  HTTP on 127.0.0.1, with a token
  ▼
local API (axum), inside the desktop app or grace serve
  │
  │   desktop app: window, tray, live mode ──┐
  │   grace CLI: commands ───────────────────┤
  │   Claude Code ─► grace hook … ───────────┤
  ▼                                          │
grace-core, the engine ◄─────────────────────┘
  read sessions → delivery check → find breaks → why it broke → Fix it, blocks, undo
                └► where you left off: cards, tasks, next step, brief on start
  │
  ├─ reads   transcripts in ~/.claude/projects, AGENTS.md, CLAUDE.md, .grace/keep.toml
  ├─ keeps   ~/.grace: the database, settings, backups, hook log, briefs, CLI copy
  └─ writes  .grace/ in each project; and, each shown first with Undo:
             Grace's block in AGENTS.md, the @AGENTS.md line in CLAUDE.md,
             Grace's hook entries in .claude/settings.local.json
```

Grace only reads transcripts. It changes your files only through `changes.rs`, which shows each change first, backs the file up and can undo it (R4, R12).

### Names in the code

The UI uses plain labels, docs and the website use the brand names (DESIGN.md §4), and the code uses short internal names:

| On screen | Brand name | In the code |
|---|---|---|
| Where you left off (Home) | | `resume.rs`; a project on it is a `Card` |
| Tell new sessions where you left off | | a brief, `briefs.rs` |
| Rules | Keep | `keep.rs`, `.grace/keep.toml` |
| Connect | | `connect.rs` |
| Delivery check | Manifest | `manifest.rs`, table `rule_deliveries` |
| Context change | Boundary | `event.rs`, table `boundaries` |
| Problems | | `incidents.rs`, tables `incidents` and `breaks` |
| This broke a rule | | a flag, `incidents::flag` |
| Why it broke | Probable Cause | `verdict.rs` |
| Fix it | | `fixes.rs` |
| Block | | a check's `block`, `hook.rs` |
| Your tasks, From your AI sessions | | `tasks.rs`, tables `user_tasks` and `session_tasks` |
| Ask Grace | | `chat.rs`, `search.rs`, `providers/`, table `chat_messages` |
| Suggest an AI | | `suggest.rs`, `catalog.rs`, `catalog/models.toml` |
| Continue in… | Hand-off | `handoff.rs`, `open_in.rs`, table `handoffs` |
| Context pack | | `pack.rs`, `profile.rs` |
| Memory check | Clearance | `memory_check.rs`, `memory_watch.rs`, tables `memory_…` |
| Quick check | Readback | `quick_check.rs`, `quick_ask.rs`, table `quick_checks` |
| Safe stop | Go-Around | `safe_stop.rs`, `checkpoints.rs` |
| Find the moment | Bisect | `bisect.rs`, `moment.rs`, tables `moment_runs` and `moments` |
| Scoreboard | Retention Index | `scoreboard.rs` |

## 2. The repo

| Folder | What's there |
|---|---|
| `crates/grace-core/` | The engine, with integration tests in `tests/`. The local API is behind its `server` feature. |
| `crates/grace-cli/` | The `grace` program: `main.rs` (commands), `rules.rs`, `problems.rs`, `left_off.rs`, `hook.rs`, `mcp.rs`, `chat.rs`, `suggest.rs`, `pack.rs`, `proxy.rs`, `memory.rs`, `quick_check.rs`, `safe_stop.rs`, `moment.rs`, `scoreboard.rs`, `output.rs` (terminal tables) and `assets.rs` (the UI, embedded for `grace serve`). |
| `app/src-tauri/` | The desktop app: `src/main.rs`, `src/notices.rs`, which shows notifications and remembers the last one's page, and `src/web_view.rs`, which keeps the Windows web view's crash reports on the computer. With `tauri.conf.json` and `windows/hooks.nsh` for the Windows uninstaller. `tauri.linux.conf.json` and `linux/` only change the Linux package: it's called `grace-app`, because Ubuntu and Debian have a program called `grace`, and their updates would replace ours with it. |
| `ui/` | The React UI: `src/routes/` (one file per screen), `src/components/`, `src/lib/api.ts` (every endpoint and its types), `src/lib/outside.ts` (the same for web chats, Ollama and the extension), `src/strings/en.ts` (every word on screen), `src/mascot/` (live 3D Grace, three.js) and `e2e/` (Playwright). |
| `extension/` | The browser extension (WXT, React): `lib/sites/` (one file for each site, with only its selectors), `lib/page.ts` (reading and inserting), `lib/grace.ts` (the requests), `lib/contract.ts`, and `stand-in/`, a made-up Grace and made-up pages for its tests. |
| `tests/fixtures/` | Tiny synthetic transcripts, a folder per tool. |
| `catalog/` | `models.toml`: what's known about the AIs that Suggest an AI picks from, each with its source and the day it was read. Built into the engine. |
| `assets/brand/` | The mascot's master render, the logo, and `mascot/`: the Blender script that builds `grace.glb`, and stills. |
| `scripts/` | `check-licenses.mjs`, `check-sizes.mjs`, `prepare-sidecar.mjs`, and `licenses.mjs`, which collects the license text of everything that ships for the About page. Texts missing from a package are in `assets/licenses/`. |
| `.github/workflows/` | `ci.yml`; `release.yml`, which also builds the installers without a release, when a pull request changes them or it's started by hand, and then tries them (`scripts/try-app/`); and `ollama-real.yml`, a try with a real Ollama. |
| `docs/` | The spec, design, status, plans (`plans/`), decisions (`adr/`), the security checklist, the M1 handoff and this file. |

Planned in the spec but not built yet: an adapter for Cursor, the Claude Code and Codex plugins (`plugins/`) and the website (`site/`).

## 3. The engine, module by module

All paths are under `crates/grace-core/src/`. Each module starts with a comment saying what it does and why.

**Reading sessions**
- `adapters/`: the `Adapter` trait (spec §7.3), `claude_code.rs`, `codex/` and `antigravity/`. An adapter reads a transcript once, line by line, and turns it into events, context changes (`event.rs`), the session's task list as the agent last left it, and the files its edits changed. It returns a `ParseState`, so a growing transcript is read on from where it stopped. Raising its `PARSER_VERSION` makes Grace read that tool's sessions again once. Entry types it doesn't know are counted in the `drift` table, never fatal. What both adapters share is in `parser.rs`.
- `adapters/codex/`: Codex has written commands and edits in several ways, and `mod.rs` turns them all into the same events. `calls.rs` knows each shape, `program.rs` reads the calls out of Codex's small JavaScript programs, `patch.rs` reads its patches, and `messages.rs` tells the person's words from the text Codex adds. `context.rs` rebuilds what the model had been given at any line, following a forked chat into the one it continues. `agents_md.rs` works out which rules Codex would load for a folder, and what keeps the others out.
- `adapters/antigravity/`: Antigravity keeps each chat in a SQLite database whose blobs are protobuf without a schema. `db.rs` copies it with its `-wal` into a private temporary folder and reads that, `proto.rs` reads fields by number and trusts nothing, `log.rs` reads the JSON log beside it, and `chat.rs` puts both together step by step. `index.rs` tells helper chats, `tools.rs` gives calls the names the checks know, and `rules.rs` says which rules files it loads. Antigravity changes steps it has written, so a chat that changed is read from the start (`Adapter::rereads`), and an event's `seq` comes from its step. Where the others have a line, it has a step number (`ToolId::place`).
- `redact.rs`: removes secrets and personal data before anything is stored or shown. Replacements read `[redacted:<kind>]`.
- `scan.rs`: finds the sessions of every tool that's switched on, reads only what changed, and stores it. A session whose file moved, as when Codex archives a chat, stays the same session. One bad session never stops a scan, even one that crashes a reader. Nor does a tool whose sessions can't be listed: the report names it in `unread`, and what was read before stays.
- `store/`: one SQLite file in WAL mode, shared by the desktop app, `grace serve` and the CLI. Only redacted text is written. Each write transaction takes the write lock as it begins, so a second writer waits instead of failing. The schema is in `migrations.rs`.
- `evidence.rs`: reads full text back from a transcript when it's needed, by line or byte offset: instruction files, a request's messages rebuilt from its blob hashes, and whole tool calls. The store keeps only short summaries and offsets, and nothing read here is stored.
- `discover.rs`: which AI tools are installed, for `grace doctor` and "Find your tools". It reads only first lines and `--version`.
- `paths.rs` and `config.rs`: where everything lives, with environment variables that keep tests away from real data (`GRACE_HOME`, `CLAUDE_CONFIG_DIR`, `CODEX_HOME`, `GRACE_DISCOVERY_HOME`), the credential files Grace never opens, and Grace's settings in `~/.grace/config.toml`. In a test's home (`GRACE_DISCOVERY_HOME`) Grace never looks for this computer's own Codex or Claude app, so a test can't open one.

**Rules**
- `keep.rs`: `.grace/keep.toml` holds the rules, their pins and checks, and decisions. It imports bullet rules from AGENTS.md and CLAUDE.md, and writes Grace's block into AGENTS.md between `<!-- grace:begin … -->` and `<!-- grace:end -->`. Hand edits keep their comments and layout (`toml_edit`).
- `checks.rs`: the four kinds of check (a command, an edit in a folder, text written into a file, a command that must run first), the plain words for each pattern, and Grace's suggestion from a rule's words. `ui/src/lib/checks.ts` mirrors the plain words.
- `connect.rs`: Connect plans Grace's block in AGENTS.md and the `@AGENTS.md` line in CLAUDE.md.

**Proving delivery (M1)**
- `manifest.rs`: the delivery check (4.2).
- `live.rs`: the file watcher, the desktop app's live check, and alerts that fire once per lost pinned rule, and once per hand-off that lost rules.

**Investigating breaks (M2)**
- `incidents.rs`: finds breaks and records flags (4.3).
- `verdict.rs`: decides why a rule broke. How the evidence is found differs by tool: Claude Code's part is in the file itself, Codex's in `verdict/codex.rs`, and Antigravity's in `verdict/antigravity.rs`.
- `fixes.rs`: one Fix it for each verdict (4.4).
- `report.rs` and `regression.rs`: the report in `.grace/incidents/` and the test in `.grace/tests/` that each fix saves, and `grace test`.
- `saved_tests.rs`: runs those tests after each scan when something they rest on changed, or once a day, and remembers which fail. Only the ones a standing fix wrote on this computer.

**Where you left off (M3)**
- `resume.rs`: Home's status and cards, the suggested next step, git's uncommitted changes, the brief's text and the tray's "Last worked in…" (4.8).
- `tasks.rs`: each session's task list, and the tasks people add themselves.
- `overview.rs`: a project's last 7 days, as one timeline.
- `briefs.rs`: the switch for the brief on start, and the files it keeps in `~/.grace/briefs`.

**The hand-off (M4)**
- `handoff.rs`: what it takes to carry on in another AI, the note's mark, and what arrived there (4.9). The note's words are in `resume.rs`.
- `open_in.rs`: which app on this computer can start a chat with the other AI, and the link that opens it with the note typed in.

**What the AIs can ask (M4)**
- `search.rs`: finds sessions, rules, decisions, tasks and problems by their words, with SQLite's full-text index `event_words` (M5).
- `chat.rs`: Ask Grace. It searches, numbers what it found, prepares the request, and later sends exactly that text. It reads which notes an answer names and which task changes it proposes. Table `chat_messages`.
- `providers/`: the three ways to talk to an AI (Ollama's, the OpenAI way, Anthropic's), with the HTTP client in `http.rs`. The only code that can reach another computer.
- `keys.rs`: API keys, in the system's keychain. Each is kept with its address and never sent to another.
- `catalog.rs`, `computer.rs`, `suggest.rs`: Suggest an AI. The facts, this computer's memory and graphics, and the ranking with the counts from the person's own projects.
- `mcp.rs`: the server behind `grace mcp`, one line of JSON-RPC per message. It works out which chat asks and in which folder, reads what's new in the sessions, and answers from the modules above. An AI can add a decision, a task or a report, and never changes or removes anything.
- `ask.rs`: Grace's entry in each AI's own settings, `~/.claude.json` or Codex's `config.toml`. It holds Claude Code's own lock while it writes, shows only Grace's part, and keeps the copy of a private file out of Grace's folder. Of Antigravity's `mcp_config.json`, which can hold other servers' keys, it keeps no copy: `json_text.rs` changes Grace's entry in the text and leaves every other byte.

**Blocking (M2)**
- `hook.rs`: what Claude Code runs (4.5): the check before a tool call, and what a new session is told. `hook/sample.rs` makes the self-test's sample calls.
- `hook/antigravity.rs` and `antigravity_settings.rs`: the same for Antigravity, from its guide and not tried in the real app. A switch of their own, apart from the Block switch.
- `hooklog.rs`: one JSON line per hook decision.
- `claude_settings.rs`: Grace's entries in `.claude/settings.local.json`, leaving everything else in the file as it was.
- `sidecar.rs`: the CLI copy in `~/.grace/bin` that those entries run.

**Everywhere (M6)**
- `pack.rs` and `profile.rs`: a context pack for a web chat, fitted to a budget, and what the person lets Grace say about them.
- `ollama_proxy.rs`: the proxy. It passes bytes on unchanged, one thread for each connection, and holds a request until it knows that it stays on this computer or has a yes. `ollama_chats.rs` keeps each chat, says which rules were cut and asks about cloud models. `ollama_switch.rs` turns it on and off.
- `saved_chats.rs`: chats that Grace keeps the transcript of herself, in `chats/`, as sessions like any other. `web_chats.rs`: those from the browser extension. `ToolId::is_web` marks them: no rules reach them, they have no tasks, and their words are only quoted.
- `browsers.rs`: the paired browsers, and the code that pairs one.

**Safety (M7)**
- `memory_check.rs`: reads what AIs wrote down for themselves, compares it with rules and decisions, and takes an entry out through `changes.rs`. `memory_watch.rs` runs it after each scan, and keeps in the database what it found, without the words.
- `quick_check.rs`: the questions, the cost and the scoring. `quick_ask.rs`: which chat, the yes, and the AIs' own commands, behind the `Asker` trait.
- `checkpoints.rs`: one git commit for each checkpoint, under `refs/grace/checkpoints`, with git's filters and hooks off. Going back moves files and never overwrites one. `safe_stop.rs` connects it: the switch, the hooks, what an AI may ask for, and what it reads afterwards. Its hook entries (`safe_stop/settings.rs`) run `grace safe-stop-for AI EVENT`, apart from `grace hook`.

**Find the moment (M8)**
- `bisect.rs`: finds the point from which the AI was going to break a rule. It rebuilds earlier requests from the transcript in one pass, checks each against its `requestDigest`, asks a model through the `Replayer` trait, judges the answers with the rule's check, and keeps them through the `Cache` trait. It never sends anything itself.
- `moment.rs`: from a problem to its moment. It says what a search would send, to whom and for how much, makes the token that stands for exactly that, and searches only with it. It keeps the answers in `moment_runs` and the last result of each problem in `moments`. `providers::replay` and `send_replay` turn a recorded request into one for Anthropic and send it; `catalog::prices` says what a model costs, by its exact name.
- `api/moment.rs`: keeps the searches under way, and tells the app through `Beside` how far they are (the tray) and when one ends (the notification). The page (`FindTheMoment.tsx`) asks every second while one runs.

**Scoreboard (M9)**
- `scoreboard.rs`: how well each AI kept the rules, by tool, model and version, and the counts behind "From your projects". It only reads: the database, and one line of a Claude Code transcript to learn its version. Only AIs whose sessions Grace judges are on it (`ToolId::is_judged`), so saved web chats and Ollama aren't.

**Notifications**
- `pages.rs`: the pages a notification can lead to.

**Changing files**
- `changes.rs`: backups, change groups and undo (4.6).

**The local API** (`api/`, `server` feature)
- `mod.rs`: the router, the guard (section 6), the scan job, sessions, settings and discovery.
- `rules.rs`: projects, rules, checks, blocks, the delivery check, Connect, changes and undo, and the self-test.
- `incidents.rs`: problems, their evidence, Fix it, reports and flags.
- `left_off.rs`: Home, a project's Overview, its tasks, its uncommitted changes and the brief's switch.
- `handoffs.rs`: which AIs Grace reads or could read, what a hand-off would take, starting one, opening the other app, and what arrived.
- `packs.rs`, `ollama.rs`, `memory.rs`, `quick_check.rs`, `safe_stop.rs`, `moment.rs` and `scoreboard.rs`: one for each part above. `quick_check.rs` keeps each project's latest check in memory: asking, done, stopped or failed. `moment.rs` runs the search in the background.
- `extension.rs`: what the browser extension talks to, on a listener of its own, and pairing on Connections.
- `beside.rs`: starts what runs beside the API, on 127.0.0.1:11435 (the proxy) and 127.0.0.1:24723 (the extension).

**Helpers:** `files.rs` (writing files whole, and reading the ones a project brings), `timefmt.rs` (times stay RFC 3339 strings), `fingerprint.rs` (FNV-1a and SHA-256), `panics.rs` (a crash becomes an error), `process.rs` (starting programs without a console window on Windows) and `window_theme.rs` (whether the desktop window was last light or dark, so the next one starts in that colour).

## 4. How the parts work together

### 4.1 Scanning

A scan brings the database up to date with the transcripts.

1. Something starts it: the desktop app (at start, then 2 s after session files change), the UI (`POST /api/scan`, then it polls `GET /api/scan`), or a CLI command that reads sessions (`sessions`, `resume`, `tasks`, `handoff`, `manifest`, `flag`, `why`, `incidents`).
2. `scan::adapters_for` picks the adapters for the tools in Grace's settings, and each one finds its sessions.
3. For each new or grown session, the adapter reads on from where it stopped, redacting as it goes. Each session's new events, context changes, tasks, edited files and blob index are written in one transaction.
4. After a scan, the desktop app and the API re-run the delivery check (4.2), look for broken rules with `incidents::find_breaks` (4.3), and write the briefs (4.8). `grace why` and `grace incidents` do the last two.

A session that moved into a git worktree can leave an older copy of its transcript behind. The view `latest_sessions` has each session once, by its latest copy, for the task lists. `project_sessions` has each once for each project, for the Overview: what happened in the first folder still happened there. `Store::list_sessions` does one or the other, depending on whether it's asked for a project.

### 4.2 The delivery check

For each context change (a session's start, each compaction, a resume, a model switch), `manifest.rs` takes the first request sent afterwards, plus the instruction files loaded since. `evidence.rs` rebuilds that request's messages from the transcript. Each active rule is then **reached**, **cut short**, **changed** or **lost**, ignoring whitespace and markdown. The check also lists which instruction files loaded, and notices when CLAUDE.md shadows AGENTS.md.

Codex doesn't write its requests down, but it writes everything it gives the model. So there the check takes the model's first answer after each change, and `adapters/codex/context.rs` rebuilds what it had by then. New AGENTS.md text in a chat is a context change too. In both tools a hand-off's note is a context change that takes nothing away (`ContextChange::starts_over`): what the AI loaded before it still counts. When a part isn't on record and a rule isn't in the rest, the rule is **not on record** ("Couldn't check"): Grace says why and raises no alert.

Antigravity keeps only the last request it sent, whole. `manifest/antigravity.rs` checks the rules in that one, for the context change before it. Anything earlier is **not on record**.

Results go to `rule_deliveries`. The Rules tab checks the project's latest session (`GET /api/projects/{id}/manifest`), and one session can be checked on its own (`GET /api/sessions/{id}/manifest`). Each project's latest session is re-checked after every scan (`check_latest`), so Home can say what needs a look, and live mode notifies once per lost pinned rule (`alerts` remembers which), and once per hand-off that lost rules (4.9). What was found at a context change is kept once it can't change any more, for the words the rule had then (`rule_deliveries.rule_text`), so checking a long session again takes well under a second. `grace manifest` exits 1 when a pinned rule was lost, so it works in CI.

### 4.3 Finding breaks and deciding why

1. `find_breaks` brings each project's check periods (`check_periods`) up to date with its `keep.toml`, as of the time the file last changed. A call is judged only by the checks that were on at its time, so a new check never judges older work.
2. Each tool call is judged once (`check_progress` remembers how far each session got), even while its session is still being written. A call that a block covers is judged once it has a result.
3. A call that Grace's hook refused never ran, so it isn't a break. The hook log, and the call's result in the transcript, say which calls were refused.
4. The breaks of one rule in one session make one incident (`incidents`, `breaks`). The desktop app sends one notification for the new ones.
5. `verdict.rs` decides each break's verdict once, when it's found, from what the model received just before it acted: one sentence, a confidence with its reasons, and the transcript lines it rests on (R11).

People can also flag a turn that no check caught (`POST /api/sessions/{id}/flags`, `grace flag`). A flag gets a verdict too, but never a notification.

### 4.4 Fix it

`fixes.rs` has one fix for each verdict (spec §8.3). `GET /api/incidents/{id}/fix` shows every change before anything is written. `POST` applies them as one change group, together with the report (`.grace/incidents/`) and the test (`.grace/tests/`), so one undo takes it all back and reopens the problem. Reports and tests cite the transcript by file, session, line and turn. The only words they repeat are the rule's, the part of the call that broke it, and the person's own note. A fix that needs Grace's hook copies the CLI to `~/.grace/bin` first.

### 4.5 Blocks and Grace's hook

1. Turning on a rule's Block (`/api/projects/{id}/rules/{rule_id}/block`, or the fix for Ignored) sets `block` on its check in `keep.toml`. It also adds a PreToolUse entry to the project's `.claude/settings.local.json` for the tools the blocks cover, such as `Bash|PowerShell`. The fix for Lost at a context change adds a SessionStart entry for compactions. Each entry runs the CLI copy in `~/.grace/bin`, which the block or fix puts there. The changes are shown first and undone together.
2. Before each covered tool call, Claude Code runs `grace hook claude-code pre-tool-use` with the call on stdin.
3. The hook finds the nearest folder with `.grace/keep.toml`, and checks the call against the rules with Block on. A match is refused in the rule's own words: "R1: Use pnpm, never npm." Every decision goes to the hook log. The hook never opens the database and always exits 0. When something of Grace's own goes wrong, the call goes ahead and the error goes to the log.
4. After a compaction, `grace hook claude-code session-start` sends the pinned rules back. When a session starts, resumes or is cleared, it sends the project's brief, if that's on (4.8).
5. `grace hook self-test` (and `POST /api/hooks/self-test`) sends a sample call for each block through the entry as Claude Code would run it, and checks that it's refused. It starts a sample session for the brief too, and checks that the note comes back. It runs the entry only if it starts Grace's own program.
6. In Codex the same two hooks are entries in its own `hooks.json` (`codex_settings.rs`), once for all projects. `hooks.rs` decides which AIs' settings a block or the note needs, and takes Codex's entry out when no project needs it. `hook/codex.rs` answers Codex: shell commands and `apply_patch`, whose patch it reads file by file. Whether Codex runs an entry comes from the trust it keeps in `config.toml`, or from Grace's own log. `GET /api/projects/{id}/hooks` says it for each AI, `HookHelp.tsx` shows what's left to do, and `POST /api/codex/hooks/open` opens Codex's Hooks page.

Grace's own time must stay within 30 ms at p95, and CI tests it. A refusal takes about 0.1 s end to end, mostly Claude Code starting the hook through Git Bash (spec §9). The Windows uninstaller runs `grace hook remove --all`, except when an installer is updating Grace.

### 4.6 Changes and undo

Every file Grace writes outside `~/.grace` goes through `changes.rs`. Grace backs the file up in `~/.grace/backups/` (`~/.claude.json` and Codex's `config.toml` can hold keys, so their copies stay in `~/.claude/backups` and `~/.codex/grace-backups`) and records the change, and Connections can undo it. Changes made together, such as one Fix it, form a group that's undone as a whole or not at all.

Undo puts back the exact bytes when the file is as Grace left it. If someone edited it since, undo takes out just Grace's part when the change says what that is: its block in AGENTS.md, a line it added, a rule's pin and check, a decision, or its hook entries, the brief's included. It keeps a copy of the file first. A file Grace created and someone has since changed is left alone, since it's theirs now. Otherwise undo refuses and names the file.

`keep.toml` is Grace's own file in the project. A rule edit saves it directly, through a temporary file. A fix or a block also records it in its change group, so undo puts it back too.

### 4.7 The desktop app and the window

At start, the desktop app (`app/src-tauri/src/main.rs`):

1. binds a random port on 127.0.0.1, makes a fresh token, and runs the local API in-process;
2. opens the window, unless another Grace is running. If it can't be made, a notification says why (`notices::no_window`);
3. builds the tray: a status line, Open Grace, Pause Grace and Quit Grace;
4. watches the session folders of the tools that are switched on, and follows a switch within a minute; 2 s after changes settle, or 30 s after the first if they never do, it scans, re-checks rules and looks for breaks (`live::check`), and notifies about what that found, even if a later step failed (`check_and_notify`);
5. updates the CLI copy in `~/.grace/bin` if there is one, then checks once.

The CLI carries the UI gzipped (`ui/dist-packed`, made by `ui/scripts/pack.mjs`), to stay within its size limit. The window loads the built UI (`ui/dist`, or Vite on port 5173 in development) and gets the API's address and token from the `api_info` command. Under `grace serve`, the same API also serves the UI from inside the program. The token comes after `#` in the address, which browsers never send to a server, and the UI moves it into session storage. The UI keeps server data in TanStack Query, and polls a running scan every 400 ms (`useScan`). After a scan that failed, each page that starts one shows `ScanProblem`, and doesn't call an empty list empty.

The tray's status line names the latest open problem, else the latest lost pinned rule, else where you last worked (`Status` in `main.rs`). It's written again every minute, so "2 hours ago" stays true. After a check that failed, it says that instead, and the app checks again every minute until one works. A folder that can't be watched counts as one: `live::Watcher` goes on without it, and tries it again every minute.

Closing the window destroys the web view, which is most of Grace's memory, and Grace keeps watching from the tray. Quit really quits.

Only one Grace runs. A second start hands over to the running one, which shows her window, and exits (`tauri-plugin-single-instance`). That counts every copy on the computer, `tauri dev` and copies with their own `GRACE_HOME` included. A Mac doesn't start a second one: it tells the one that runs (`RunEvent::Reopen`). The page tells the window its theme with the `page_theme` command, and Grace keeps it in `~/.grace/window-theme`, so the next window starts in the right colour before the web view is ready.

### 4.8 Where you left off

1. `resume::home` builds Home from the database alone: a card for each project worked on in the last 30 days, and what needs a look today, with `memory_watch::worth_a_look` for memories. An AI that asked for Safe stop isn't in the database, so the API adds it. Git's uncommitted changes come from a second request for each card (`GET /api/projects/{id}/uncommitted`), so a slow repository never holds Home back.
2. `next_step` picks each card's next step by fixed rules, with no AI. The first that applies: an open problem, the task in progress, uncommitted changes, what you last asked.
3. Turning on a project's brief (`/api/projects/{id}/brief`) adds a SessionStart entry to `.claude/settings.local.json`, shown first and undone like any other change, and copies the CLI to `~/.grace/bin`. Grace then tries the entry at once, and says so if the note wouldn't get through.
4. After each scan, `briefs::refresh` writes the brief of each project that has it on, and removes the rest. A brief has at most 300 tokens, is redacted, and says when it was written.
5. When a session starts, resumes or is cleared, the hook reads that file and hands it to Claude Code, which sends it to its AI with the chat. The hook never opens the database, so it stays as fast as the block check.

### 4.9 The hand-off

1. `handoff::plan` takes the project's last session, or the last one with a tool you name. It works out which rules and decisions the other AI would load by itself, what Grace would change so that the rest load too, and what keeps some out that only the person can change. Nothing is written yet.
2. `handoff::start` makes that change if the person said yes, as one change group with Undo. It writes the note (`resume::handoff_note`) and saves it in `handoffs`, with each rule and decision and whether it loads. The note's last line is a mark that no other hand-off has, such as "Grace hand-off 7K2F".
3. The note is copied, and then `handoff::opening` starts the other AI's app by a link that Grace builds herself. The two are separate steps because a page can only copy while its window has the focus. No link sends anything: the person presses Enter.
4. When a scan reads a prompt that ends with a mark, the reader records a hand-off as a context change (`adapters/parser.rs`). The chat's title and "last asked" stay what the person really asked, not the note.
5. `handoff::arrivals` finds the chats with the mark, wherever they are, and says what arrived in each: the note (whole, edited or in part), and every rule and decision.
6. If a rule breaks in such a chat and was never there, `verdict.rs` looks at the first AI's session, as it was when the note was written. If the rule was there, it got lost in the hand-off, and the verdict cites a line in each session. `fixes.rs` then puts the rule where the second AI loads it.
7. After each scan, `handoff::look_for_lost` looks at the hand-offs whose chats have grown, and saves which rules each one lost. `live.rs` notifies once for each, and Home lists them. Rules that weren't going to load when the person carried on don't count, nor do those they changed since.
8. In the window, `useCarryOn` copies the note first and then asks the API to open the app. `HandoffPage` asks for a scan every 4 seconds for 5 minutes, then every 30, until there's an answer, and only while the page can be seen.

## 5. What Grace keeps, and where

**Grace's folder**, `~/.grace` (or `$GRACE_HOME`):

| Path | What |
|---|---|
| `grace.db` | The database, below. |
| `config.toml` | Grace's settings. |
| `window-theme` | Whether the desktop window was last light or dark. |
| `backups/` | A copy of each file from before Grace changed it. |
| `logs/hooks-YYYY-MM-DD.jsonl` | The hook's decisions, kept 30 days. |
| `state/` | The hook's notes for each session, for "run this first" checks. |
| `bin/` | The CLI copy that Grace's hook entries run. |
| `briefs/` | "Where you left off" for new sessions, one file for each project that has it on. |
| `chats/` | The transcripts of chats with Ollama and saved web chats, redacted. |
| `safe-stop-projects.txt` | The projects where Safe stop is on. |
| `safe-stop/` | What Safe stop missed or was asked for, this month's and last month's, and what an AI should read after going back. `told` has the time of the newest request that was notified. |

**Each project's `.grace/`**, safe to commit and share: `keep.toml`, reports in `incidents/` and tests in `tests/`.

**Each project's `.git`**, where Safe stop is on: the checkpoints, under `refs/grace/checkpoints`, and `.git/grace/` while she works.

**Files Grace changes**, each shown first, backed up and undoable: Grace's block in `AGENTS.md`, the `@AGENTS.md` line in `CLAUDE.md`, Grace's entries in `.claude/settings.local.json` and in Codex's `hooks.json`, an entry she takes out of an AI's own memory, and her entry in `~/.claude.json` and Codex's `config.toml`, which lets that AI ask her. For Antigravity, her group in `~/.gemini/config/hooks.json` and her entry in `mcp_config.json` there.

**The database** (`store/migrations.rs`). Never edit a released migration; add a new one.

| Version | Milestone | Tables | What they hold |
|---|---|---|---|
| 1 | M0 | `projects`, `sessions`, `events`, `boundaries`, `drift` | Redacted session summaries, context changes, and entry types Grace didn't know |
| 2 | M1 | `changes` | Every file Grace wrote, for undo |
| 3 | M1 | `blobs` | Where each request message sits in its transcript |
| 4 | M1 | `rule_deliveries` | Delivery check results |
| 5 | M1 | `alerts` | Problems already notified |
| 6 | M2 | `change_groups` | Changes undone together, and how to take out just Grace's part |
| 7 | M2 | `check_periods`, `check_progress`, `incidents`, `breaks` | When each check was on, how far each session was judged, and the breaks |
| 8 | M3 | `session_tasks`, `session_edits`, `user_tasks`; the views `latest_sessions` and `project_sessions`; `rule_deliveries.rule_text` | Each session's task list and the files it edited, your own tasks, each session once, and the words each rule was checked with |
| 9 | M4 | `handoffs`; `incidents.tool` | Each note Grace wrote for another AI, with the rules and decisions it was to come with, the change that brought them along and those that got lost; and which AI broke a rule |
| 10 | M5 | `event_words`, `chat_messages` | The search index, and Ask Grace's chats |
| 11 | M6 | `profile`, `saved_chats`, `proxy_requests`, `proxy_told`, `browsers` | What Grace may say about the person, the chats she keeps herself, each request to Ollama and how much of it fitted, the cut rules already told, and the paired browsers with a hash of their token |
| 12 | M7 | `memory_checks`, `memory_entries`, `memory_findings`, `quick_checks` | Which memories were compared with which rules, what was found (never the words), and how each Quick check went |
| 13 | M8 | `moment_runs`, `moments` | Each replayed answer that was paid for, judged and without its words, and the last result for each problem |
| 14 | Saved tests | `saved_tests` | For each fix, whether its test held at the last check, and whether the person was told |

Rules and decisions live in `keep.toml`, not the database, so a project's rules travel with it. Your own tasks stay in the database, so they don't.

## 6. Security boundaries

- **This computer only.** The API binds 127.0.0.1, in the app and in `grace serve`. Its guard refuses a request sent to another host name (DNS rebinding), a page from another website, and any `/api/` call without the token. The window's content security policy lets it connect only to the app itself, 127.0.0.1 and Tauri's IPC. Tests: `api::tests` and `tests/api_guard.rs`.
- **The browser extension's address** answers only requests that name it exactly, come from the paired extension and carry its token. Only the token's hash is kept. Tests: `tests/extension.rs`.
- **Network.** Only `providers/` can reach another computer, for the AI the person set up (M5). Ollama's address must be a loopback one. The Ollama proxy listens and talks on this computer only, refuses web pages it doesn't know, and holds what Ollama would send to its own servers until there's a yes. The Quick check starts the person's own AI after a yes. Find the moment sends a whole chat, unredacted, to the person's own Anthropic account, only with the token of the preview they said yes to. No telemetry (R7).
- **Secrets.** Text is redacted before it's stored or shown, and Grace never opens credential files (R8).
- **A project can come from anyone.** `files.rs` reads and writes the files a project brings. A link there never leads Grace to a login, and instructions such as AGENTS.md have to be in the project's repository. A file that isn't UTF-8 text is never taken for a missing one. Every file is written under a new name, then renamed into place. `process::git` runs no hook or file watcher that a repository names. The Quick check asks nothing when the project's settings could redirect the AI. Tests: `tests/project_files.rs` and `tests/quick_ask.rs`.
- **Cite, don't quote.** Reports and tests in a project cite the transcript. The full evidence stays in the app.
- **A broken Grace never stops work.** When Grace itself fails, the hook lets the call through, and a crash in a scan or a check ends that job with an error (`panics.rs`).
- **Before every release:** [`SECURITY_CHECKLIST.md`](SECURITY_CHECKLIST.md).

## 7. Tests

- **Engine and CLI:** unit tests sit in each module. Integration tests are in `crates/grace-core/tests/`, one file per area, and in `crates/grace-cli/tests/` (the commands, the hook's speed and the uninstaller step). Snapshots (`insta`) are in `crates/grace-core/tests/snapshots/`. The API's tests need the `server` feature: plain `cargo test` turns it on through the CLI, and on its own the engine needs `cargo test -p grace-core --all-features`.
- **Fixtures:** `tests/fixtures/claude_code/` and `tests/fixtures/codex/` hold tiny synthetic transcripts for a made-up project, "Maple & Moss": one per case, such as a lost rule, CLAUDE.md shadowing AGENTS.md, secrets, each verdict, and each way Codex has written its sessions. Never commit real transcripts (R9).
- **UI:** Vitest and Testing Library, next to each screen (`*.test.tsx`), and Biome for lint.
- **End to end:** Playwright, in `ui/e2e/`. `serve.mjs` runs the built `grace serve` with a temporary home and a real project folder. The specs walk the rules flow (M1), the Why it broke flow (M2), where you left off (M3), the hand-off (M4), Ask Grace (M5), web chats, Ollama and pairing (M6), Memory check, Quick check and Safe stop (M7), the Scoreboard (M9), onboarding and a check that fails, and check accessibility in light and dark (contrast, 200% zoom, titles, reduced motion). They keep what a page copies inside the page, so they never touch the clipboard of the person at the computer.
- **The browser extension:** Vitest, and Playwright with the built extension in Chromium, against the stand-in and made-up pages.
- **The real app:** `scripts/try-app/` installs, starts, updates and removes Grace on GitHub's own computers, which are thrown away afterwards. `windows.ps1`, `mac.sh` and `linux.sh` first use the public version with a made-up person's projects, chats and blocks (`made-up.mjs`), and then put the new one over it. On Windows that goes through the installer's own pages, with what each of them offers. `release.yml` runs them after building the installers, unless a tag was pushed. Never run them on a computer you keep.
- **Budgets in CI** (spec §11): 100 MB parsed in under 10 s, the hook's own time within 30 ms at p95, Home's data for a month of 20 projects within 250 ms, a 72 MB session's delivery check, the CLI within 15 MB, and the installers' sizes at release.

## 8. Building and releasing

- The commands are in [`AGENTS.md`](../AGENTS.md). Plain `cargo test` covers the engine and CLI, the workspace's default members. The desktop app also needs the built UI and the CLI it carries: `scripts/prepare-sidecar.mjs` builds the CLI into `app/src-tauri/binaries/`, and Tauri's before-commands run it. Building the app also runs `scripts/licenses.mjs` first, which stops the build if a part has no license text.
- CI (`ci.yml`) has six jobs: the engine and CLI on Windows, macOS and Linux; the UI; the browser extension; end to end, with the CLI's size; the desktop app on Linux; and licenses.
- A release: bump the version in the four places listed in [`HANDOFF.md`](HANDOFF.md) §5, date the version's entry in [`CHANGELOG.md`](../CHANGELOG.md), run the security checklist, then push a `v*` tag. `release.yml` builds draft installers with tauri-action and checks their sizes.

## 9. Changing Grace

- Keep the deciding in grace-core. The app, the CLI and the API stay thin, so every way in behaves the same and tests reach the logic directly.
- **A new tool:** a new adapter behind the `Adapter` trait. Check its format on a real machine first (spec §7.6), and fix the spec when it's wrong (R14).
- **A new table or column:** a new migration.
- **A new file Grace writes outside `~/.grace`:** through `changes.rs`, shown first, with Undo (R4, R12).
- **A new endpoint:** in `api/`, where the guard covers it, with a test in `tests/api.rs` and the call in `ui/src/lib/api.ts`.
- **New words on screen:** in `ui/src/strings/en.ts`, following DESIGN.md §4.
- **A new dependency:** ask first and note its size (R6). Permissive licenses only (R16).
- **Anything that uses an AI:** keep it optional, and label its output "model opinion" (R10).
