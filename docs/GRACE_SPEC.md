# Grace: Build Spec v2.0

*Updated 2026-11-26.*

## How to use this spec

1. Keep this file at `docs/GRACE_SPEC.md` in a new repo, next to `docs/DESIGN.md`, `docs/STATUS.md`, `AGENTS.md` and `CLAUDE.md`. All of them come in the starter kit, with the mascot in `assets/brand/`.
2. Open Claude Code in the repo and send:
   > Read AGENTS.md, docs/STATUS.md, docs/GRACE_SPEC.md and docs/DESIGN.md. Then, with my permission, do the read-only discovery in section 13 and propose the Milestone 0 plan. Don't write code until I say OK.
3. Don't paste the spec into the chat. Pasted text gets summarized away when a long conversation is compacted, while instruction files are re-read. That is exactly the problem Grace exists to solve.

---

## 0. Your role (coding agent)

You are the lead engineer building Grace for the people who will use it: developers who work with AI coding agents every day, and anyone who hops between AI chats, local models and accounts.

- Work one milestone at a time (section 14). Start each with a short plan (files, key decisions, risks, demo) and wait for the maintainer's OK.
- **Complex inside, simple outside.** The engine can be sophisticated. Everything a user sees or does, including installing and setting up, must be simple. `docs/DESIGN.md` is the rulebook for that. Read it before any UI, copy or setup work.
- **Light to ship and run.** Stay within the size and speed budgets in section 11.
- Tool formats change often. If this spec is wrong about a tool, trust what you observe, tell the maintainer, and fix the spec in the same commit.
- Explain new concepts in one or two plain sentences the first time they come up.

---

## 1. What Grace is

Grace is a local-first companion for people who work with many AIs. It carries your context to every AI you use, proves your rules actually reached each one, and investigates when a rule gets broken.

- **One line:** Write your rules once. Grace carries them to every AI and proves where any rule got lost: at load, at compaction, or in a hand-off.
- **Second line:** Evicted, overridden or ignored? Grace tells you which.
- **Identity:** an air-crash investigator for your AI. Calm, evidence first, no blame, works with any vendor.
- **Mascot:** Grace is also a small low-poly robot with teal accents who guides users through setup, explains findings and keeps them company (see `docs/DESIGN.md`).

Grace does four jobs:

| Job | What the user gets |
|---|---|
| **Remember** | One context (rules, decisions, tasks, where you left off) that follows you across coding agents (Claude Code, Codex CLI/IDE/app; later Antigravity and Cursor), local models (Ollama) and web chats (ChatGPT, Claude.ai, Gemini), across browsers and accounts. |
| **Prove** | Evidence, from what each AI actually received, that every rule arrived and survived each context change: load, compaction, resume, model switch, hand-off to another AI. |
| **Investigate** | For each broken rule: why, where (the exact turn), a fix, and a saved test so it can't come back silently. |
| **Assist** | "Ask Grace": a chat on any model the user picks (local Ollama, free or paid API) that tracks tasks, shows where you left off, and suggests the best free or paid AI for a task, based on evidence. |

### Glossary

- **Rule**: an instruction the AI must follow, with a stable ID (`R1`).
- **Decision**: a recorded project choice (`D1`), e.g. "PostgreSQL, not MySQL".
- **Boundary**: a moment the AI's context changes: session start, compaction, resume, model switch, hand-off. (UI label: "context change".)
- **Delivery**: whether a rule's text was in the request the AI actually received.
- **Verdict**: Grace's finding on why a rule broke (section 8.3).
- **Hand-off**: moving work from one AI to another (Claude Code → Codex, or to a web chat).
- **Context pack**: a compact, budgeted brief Grace builds for a target AI.
- **Checkpoint**: a git ref Grace creates so "Safe stop" can roll back safely.

---

## 2. The problem

1. **Context doesn't travel.** Switching AI, account, browser or session means re-explaining everything. Hitting a context limit mid-task loses the thread.
2. **Rules break and nobody can tell why.** AIs agree to rules, then break them. Was the rule never loaded, dropped at compaction, cut short, overridden or ignored? Today you can't tell.
3. **People lose track** of what they were doing across many AI sessions.
4. **Choosing an AI is guesswork.** Leaderboards don't reflect your own projects.

Evidence for the README and website (verify each figure against its source before publishing):

- Safety rules retained fell from 53% to 10% as compactions went from 1 to 5 ("compaction cliff"); typed handling kept 96%.
- ARCBench: in 21.1% of runs the agent broke a rule it still had in context; violations rose from 9.6% to 37.8% after compaction.
- Lost in Compaction: only 17% of constraints retained.
- Ollama silently trims prompts longer than its context window, from the front, with only a server-side log line. Its default window is 4,096 tokens on machines with under ~23 GiB of VRAM.
- Claude Code reads AGENTS.md only when no CLAUDE.md applies. A September 2026 check found that in 161 of 283 top repos with an AGENTS.md, Claude Code still read CLAUDE.md instead.
- ImpossibleBench: giving the model an abort option cut GPT-5's cheating from 54% to 9% (basis for "Safe stop").
- I-PASS structured hand-offs cut medical errors by 23% (basis for the context pack format).

---

## 3. What already exists: reuse it, don't rebuild it

| Stage of a rule's life | Existing tools (Nov 2026) | Grace's role |
|---|---|---|
| Write once | AGENTS.md standard; rulesync, Ruler | Reuse AGENTS.md as the carrier format |
| Carry everywhere | Rule-sync tools; memory layers (Supermemory, Mem0/OpenMemory, CORE); session movers (casr, continues, ai-memory); vendor memory import (Claude, Gemini) | Interoperate, don't compete |
| Predict what will load | rulereach, agents-doctor, whichrules, agnix, Claude Code `/doctor prompt-audit` | Optional input. Grace proves instead of predicting |
| **Prove it arrived and survived** | Fragments only: skill-souffleur (Claude Code skills), ctxray (user instructions dropped by compaction) | **Core** |
| **Prove it survived a hand-off to another AI** | None found | **Core: the new part** |
| Check it was followed | RuleProbe (output checks), hookify (guards) | Reuse ideas; ship simple built-in checks |
| **Explain why and where it broke** | agent-triage, Microsoft AgentRx (general agents, not coding agents or instruction files) | **Core**: verdicts + "Find the moment" |
| Suggest the best AI | Public leaderboards | **New angle**: the user's own evidence + a dated catalog |

Integration policy: interoperate through files, CLIs, plugins and MCP, with no hard dependency on any of these tools. Borrow ideas (AgentRx's step-by-step validation log, agent-triage's rule extraction, RuleProbe's AST checks) and respect their licenses.

---

## 4. Principles (non-negotiable)

1. **Simple outside.** Normal use needs no terminal and no file editing. Plain words. Every alert has one recommended action. Every change can be undone.
2. **Local-first and private.** Everything stays on the user's machine. Network calls go only to AI providers the user configures and to the update check. No telemetry.
3. **Evidence first.** Every finding cites file, session and line/turn. Model output is labelled "model opinion" and kept apart from evidence.
4. **Deterministic core.** Parsing, the delivery check, verdicts, "where you left off" and tasks work with no LLM. A model may add an optional opinion only where rules can't settle a case.
5. **Vendor neutral.** The same checks run for every tool. No tool is blamed or favoured.
6. **Light to ship and run.** Small installers, low memory, and no servers for us to run.
7. **The user's files are theirs.** Grace edits only its own managed blocks without asking, and backs up before any change.
8. **Shippable steps.** Every milestone ends with something a real user can install and try.
9. **Free to build, ship and use.** No paid service is needed to build, ship or use Grace. Dependencies are open source under permissive licenses (MIT, Apache-2.0, BSD, ISC, Zlib, OFL; MPL-2.0 only for unmodified files). CI, hosting, updates and distribution use free services. AI stays optional: free local models and free tiers come first, and anything that spends the user's own tokens is opt-in with a cost preview.

---

## 5. Scope and phases

**Phase 1: Prove (Claude Code first)**
- M0 Foundation: an installable app from day one
- M1 Rules and delivery check
- M2 Why it broke

**Phase 2: Remember (across tools)**
- M3 Where you left off: Home, tasks and the brief on start. The context graph waits until after the public beta (maintainer, 2026-12-17).
- M4 Hand-off: Codex, MCP, "Continue in…" (the flagship demo)

**Phase 3: Assist and reach**
- M5 Ask Grace and Suggest an AI
- M6 Everywhere: web-chat context packs, Ollama proxy, browser extension

**Phase 4: Protect and go deeper**
- M7 Safety: Quick check, Memory check, Safe stop
- M8 Find the moment
- M9 Scoreboard, plus Antigravity and Cursor support

**Releases:** an early preview after M2, published on GitHub as a pre-release for the first user test, with the website, auto-update and in-app feedback button following before the public beta (maintainer, 2026-12-17). Then building comes first: the public beta and the launch, with the hand-off demo, follow after M9 (maintainer, 2026-12-29).

**Not now:** cloud sync, accounts, teams, mobile apps, payments, background scraping of web chats, our own vector memory database, model training.

---

## 6. Stack

| Part | Choice | Why |
|---|---|---|
| Engine + CLI | **Rust** | Starts in milliseconds, which matters because hooks run on every tool call. Parses 100 MB transcripts quickly. Ships as one small binary per OS with no runtime to install. |
| Desktop app | **Tauri 2** | Uses the operating system's built-in web view instead of bundling a browser, so installers are a few MB and idle memory stays low. Built-in tray, notifications, installers and signed auto-updates. |
| UI | **React + TypeScript + Vite + Tailwind CSS + shadcn/ui (Radix) + React Flow** | Accessible components out of the box. One UI serves the desktop window and `grace serve`. |
| Storage | **SQLite** (rusqlite, bundled, with FTS5) | One local file with full-text search. No server. |
| Rules file | **TOML** via `toml_edit` | Easy to read and edit. Comments and formatting survive Grace's edits. |
| MCP | Grace's own small server (`mcp.rs`), no SDK | The same `grace` binary serves MCP over stdio. It needs five methods and one line of JSON each way, so the official SDK (rmcp) would only add size. |
| Local API | **axum + tokio** | Serves the UI and the browser extension. |
| Ollama proxy | Rust's standard library | It only passes bytes on, so it needs no web framework. |
| Secrets | **keyring-core** and one store per system | OS keychain on Windows, macOS and Linux. |
| Browser extension | **WXT + TypeScript** (Manifest V3) | One codebase for Chromium browsers; Firefox later. |
| Website | **Astro**, static | Free hosting on GitHub Pages or Cloudflare Pages. |

**Not chosen:** Electron (installers of 100 MB+, high idle memory) and bundled Python (large installers, slow start for hooks).

**Trade-off:** Rust compiles slowly. Use `cargo check` and incremental builds while developing, and let CI build the release installers.

---

## 7. Architecture

### 7.1 Repo layout

```
grace/
  Cargo.toml                  Rust workspace
  crates/
    grace-core/               engine library: adapters, store, keep, manifest, checks, verdict,
                              resume, tasks, packs, llm, advisor, redact
    grace-cli/                the `grace` binary: CLI, hooks, MCP (stdio), local API, `serve`, Ollama proxy
  app/                        Tauri 2 desktop shell (src-tauri); bundles grace-cli as a sidecar (from M2)
  ui/                         React + TypeScript web UI (desktop window and `grace serve`)
  extension/                  browser extension (WXT), M6
  plugins/
    claude-code/              Claude Code plugin: hooks, MCP server, /grace commands, skill
    codex/                    Codex plugin: MCP server, skill (hooks via config; see section 9)
  site/                       Astro landing page and docs
  assets/brand/               mascot renders and icons
  catalog/models.toml         model catalog (data, not code)
  tests/fixtures/             tiny redacted transcripts
  docs/                       GRACE_SPEC.md, DESIGN.md, STATUS.md, ARCHITECTURE.md, adr/
```

### 7.2 How the pieces fit

- **`grace` binary (grace-cli):**
  - CLI commands for power users and automation.
  - `grace hook <tool> <event>`: the fast path that agent hooks call.
  - `grace mcp claude-code|codex`: MCP server over stdio, which those AIs start with each chat.
  - `grace serve`: local API plus the embedded UI (`ui/dist-packed` via `rust-embed`, gzipped), for headless or remote machines.
  - `grace pack --for chatgpt|claude|gemini|generic [--budget N]` and `grace proxy ollama` (M6).
  - `grace memory [remove KEY|dismiss KEY]` and `grace quick-check [--ai …] [--session ID|--new]` (M7).
  - `grace safe-stop [on|off|back ID]` and `grace checkpoints` (M7). Going back asks for a typed yes at a real terminal. `grace safe-stop-for <tool> <event>` is what Safe stop's hooks call.
- **Desktop app (Tauri):**
  - Tray icon and main window.
  - Runs the background watcher and the local API in-process, using grace-core.
  - Bundles the CLI as a sidecar (M2). It's copied to `~/.grace/bin/` the first time a hook needs it and again after each update, so hooks and plugins call it by a stable path that survives updates. The Windows uninstaller takes Grace's hook entries out of every project, except when an installer runs it to update Grace. Still to come: offering to add the CLI to PATH.
  - Lives in the tray. Closing the window destroys the web view, which is most of the memory, and Grace keeps watching.
- **One local HTTP API** (axum, 127.0.0.1, random port, token). Used by the desktop window and `grace serve`.
- **Two fixed addresses** on 127.0.0.1, because other programs have to find them: 24723 for the browser extension, with only its own routes and only once a browser is paired or a code is asked for, and 11435 for the Ollama proxy, off until it's switched on.
- **One SQLite database** (WAL mode), shared safely by the app and the CLI.

### 7.3 Adapter contract

```rust
pub trait Adapter: Send + Sync {
    fn tool(&self) -> ToolId;                           // ClaudeCode, Codex, ...
    fn roots(&self) -> Vec<PathBuf>;                    // the folders to watch
    /// Read-only. Names the folders it couldn't list, and the sessions the tool
    /// compressed, so nothing read before is dropped.
    fn discover(&self) -> Discovered;
    /// False for a session the tool ran for itself, not for the person.
    fn wanted(&self, s: &SessionRef) -> Result<bool>;
    /// Streams a session from `state` (None = from the start) and calls `sink`
    /// for every event and context change, in order. Returns the state to resume
    /// from next time, so growing transcripts are read incrementally.
    fn parse(&self, s: &SessionRef, state: Option<ParseState>, redactor: &Redactor,
             sink: &mut dyn FnMut(Parsed) -> Result<()>) -> Result<ParseOutcome>;
}
```

Context changes (boundaries) are detected in the same pass, so a 100 MB transcript is never held in memory. The tool version comes from the entries themselves. Unknown entry types become `Event { kind: Unknown, .. }` and are logged, never fatal. (Refined in M0 from the first draft, which had separate `events` and `boundaries` passes, and in M4 with Codex.)

### 7.4 Normalized events

`EventKind`: `UserMessage`, `AssistantMessage`, `ToolCall`, `ToolResult`, `RequestSnapshot` (the exact system prompt and instructions sent, when the source records it), `InstructionLoad`, `Compaction`, `Resume`, `ModelSwitch`, `Handoff`, `TaskUpdate`, `HookRun` (a hook ran: its event, name and result), `Unknown`.

Every event keeps `source_file` (through its session), `line_no`, `turn` and `timestamp`, so any finding can point to its evidence.

### 7.5 Storage

- **Global** `~/.grace/` (override with `GRACE_HOME`): `grace.db`, `config.toml`, `window-theme`, `logs/`, `snapshots/`, `backups/` (for undo), `bin/`, `briefs/`, `chats/` (chats Grace keeps herself, M6), `safe-stop/` and `safe-stop-projects.txt` (M7).
- **Per project** `<repo>/.grace/`: `keep.toml`, `incidents/`, `tests/`. Safe to commit and share.
- **Tables** (first draft, refine in M0): `projects`, `sessions`, `events`, `boundaries`, `rules`, `rule_deliveries`, `decisions`, `tasks`, `incidents`, `changes` (every edit Grace made, for undo), `chat_messages`, `captures`, `provider_configs` (no secrets). Checkpoints have no table: they're in each project's own git (§8.8). `docs/ARCHITECTURE.md` §5 has the tables as they are.

### 7.6 Session sources

Verify each on a real machine before coding its adapter: formats change between releases.

**Claude Code**
- Transcripts: `~/.claude/projects/<encoded-project-path>/<session-id>.jsonl` (Windows: `%USERPROFILE%\.claude\projects\...`).
- Since 2.1.300 (Oct 14, 2026), transcripts record each API request. Verified on 2.1.330 (Nov 2026, desktop app) as three content-addressed entry types:
  - `api-request-shape`: the system prompt blocks and the tool list, keyed by `shapeHash`;
  - `api-request-blob`: one message, keyed by `hash`;
  - `api-request`: the call's `params` (model, betas, thinking, effort), its `shapeHash`, and its message list as a delta against an earlier request (`base`, `keep`, plus new blob hashes in `tail`).
  - Blobs exist only for messages that aren't already chat entries in the transcript, such as injected instruction files and reminders. On 2.1.330, 792 blob lines covered 5,156 referenced messages. Rule text arrives in those injected messages, so it's on record. The rest are named by a fingerprint alone, and are found in the chat itself (M8): one `user` or `assistant` line, the lines of one answer (`message.id`), or every `user` line between two answers. The first place in the file counts. A copy can also come after the request that needs it, and a shape can be written again later.
  - **The fingerprints** (`hash`, `shapeHash`, `requestDigest`) are SHA-256 of compact JSON with sorted keys, as JavaScript writes it. Text content counts as one text block, and cache marks are left out. `requestDigest` covers the whole request, so a rebuilt one can be checked. How each is made: "Rebuilding real requests" in `docs/plans/m8-core.md`.
  This is the delivery check's main evidence. Attachment `prompt_snapshot` also records the system prompt. For versions before 2.1.300, fall back to instruction attachments and hook logs, and say so in reports.
- Instruction loads are `attachment` entries of type `instructions`: `files[]` with `path`, `type` (`Project` for CLAUDE.md, `AutoMem` for MEMORY.md, …) and `content`.
- Compaction leaves a `system` entry with subtype `compact_boundary` (`compactMetadata`: `trigger` auto/manual, `preTokens`, `postTokens`, preserved segment; `parentUuid` is null and `logicalParentUuid` links back), then a `user` entry with `isCompactSummary`, `compact_file_reference` attachments for re-attached files, and a `derived-from` entry (`sessions[]` with `via: "compact"`). Resume and fork markers were not seen yet; `derived-from` with another `via` is the likely shape.
- After a compaction, Claude Code re-attaches every instruction file that was loaded (CLAUDE.md, AGENTS.md, MEMORY.md) before the next request: seen in both compactions on 2.1.330 where files had been loaded. So "Lost at a context change" is rare for rules kept in those files (§8.3).
- The agent's own task lists appear as tool calls: `mcp__ccd_turn__update_plan` in desktop-app sessions, TodoWrite or TaskCreate/TaskUpdate in the CLI. Support all of them.
- User entries carry `turnPosition.promptIndex`, the turn number counted from 1. Desktop-app sessions have `entrypoint: "claude-desktop"`, and the `claude` CLI may not be installed at all.
- Hooks are recorded as `system`/`stop_hook_summary` entries and `hook_*` attachments (`hookEvent`, `hookName`). A PreToolUse refusal shows only in the call's `tool_result` (`is_error: true`, `PreToolUse:<tool> hook error: <reason>`). The rest of what M2's hook spike found is in §9.
- Bookkeeping entries (`custom-title`, `last-prompt`, `cost-state`, `queue-operation`, `file-history-*`, …) carry session metadata such as the title.
- Transcripts include the user's email (`session_context` attachment) and org IDs: redact them on ingest.
- AGENTS.md is loaded only when no CLAUDE.md applies (2.1.277+). `@AGENTS.md` inside CLAUDE.md imports it.
- Hooks to use: SessionStart (matchers startup/resume/clear/compact; can add context), PreCompact, PostCompact, UserPromptSubmit, PreToolUse (can deny), PostToolUse, Stop. InstructionsLoaded exists but can't block and has known bugs, so treat it as a hint only.
- On Windows, hook commands run through Git Bash, in the desktop app too (2.1.334). Write the program's path in double quotes with forward slashes (§9).

**Codex (CLI, IDE extension, desktop app)**
- Checked on 2026-12-29 with the VS Code extension's Codex (0.180.0-alpha.5.1, Windows), against OpenAI's source at `rust-v0.180.0`, and by field names only in 13 real sessions (0.129 to 0.176).
- Sessions: `~/.codex/sessions/YYYY/MM/DD/rollout-<time>-<id>.jsonl`; archived ones lie flat in `~/.codex/archived_sessions/`. `CODEX_HOME` moves both. A resumed chat keeps its file and id. Codex can compress sessions older than a week to `.jsonl.zst`, but that's experimental and off, so Grace counts those files and doesn't read them.
- Each line has `timestamp`, `type` and `payload`. The first is `session_meta` (`id`, `cwd`, `cli_version`, `originator`, `git`). It doesn't hold the AGENTS.md text.
- **The rules** arrive as a `user` message that starts `# AGENTS.md instructions for <folder>`, and again in `world_state` (`state.agents_md`, since about 0.145).
- **A chat keeps the AGENTS.md it began with.** Codex reads the project's files once, when the chat starts. Editing them doesn't reach a running chat, and a compaction sends the old text again. It reads them again when the chat is opened again after a restart, or when its folder, trust or limit changes. New text comes with a sentence saying that it replaces the earlier one, and a removed file with "The previously provided AGENTS.md instructions no longer apply." The person's own file, `~/.codex/AGENTS.md`, is read on every turn.
- **Which files:** `~/.codex/AGENTS.override.md` or `~/.codex/AGENTS.md`, then one file per folder from the Git root down to the working folder: the first there is of `AGENTS.override.md`, `AGENTS.md` and the names in `project_doc_fallback_filenames`. The project's files share 32 KiB (`project_doc_max_bytes`): the one that crosses it is cut there, and later ones are skipped. A folder marked `trust_level = "untrusted"` in `config.toml`, or whose Git root is, loads none. CLAUDE.md is never read. Grace leaves out a project's own `.codex/config.toml`, which could raise the limit.
- **What the model had** at some point is everything it was given since the chat began or was last compacted, so a model switch takes nothing away. The session file holds all of it: with a stand-in model that kept what it was sent, nothing was missing and nothing was extra, in a new chat, a fork, a second turn and after a compaction (0.180).
- **A compaction** is a `compacted` line. Its `replacement_history` is everything the model has afterwards, with the AGENTS.md text in it again. Codex's own summary in it is encrypted. Older versions could leave the history out, so what the model kept isn't on record there.
- **What the person asked:** `item_completed` with an item of type `UserMessage` holds only their words. A `user` message can also be text Codex added (rules, `<environment_context>`, the IDE's open files). Since 0.174, `content_item_kinds` names each part; before that, only its first words tell.
- **Commands and edits** have changed shape several times: `shell_command` and `exec_command` calls, `apply_patch`, and since about 0.174 one tool, `exec`, whose input is a small JavaScript program that calls `tools.exec_command(…)` and `tools.apply_patch(…)`. From 0.177 each one also leaves a finished `CommandExecution` or `FileChange` item, if the session is in the newer format (`history_mode: "paginated"`); otherwise the program has to be read. A call that a hook refused leaves no such item. A command left running in the background gets its item only when it stops or Codex closes, so Grace sees it then.
- **Chats of its own:** Codex also runs chats for its helpers, to review risky commands, and for its memory. The first line says so (`thread_source`), and Grace leaves them out.
- **A forked chat** in the newer format holds only what's new and points to its parent (`history_base`: the file, and up to which byte). In the older format it repeats the parent's lines. Going back in a chat also makes a new file, which points to the first one the same way. Old versions wrote `thread_rolled_back` instead, which Grace doesn't follow; none of the real sessions has one.
- **Task lists:** `update_plan` calls. `codex exec` doesn't offer that tool.
- Windows sessions from VS Code can spell the drive in lower case (`c:\`), where Claude Code writes `C:\`.
- Never store the account fields (`account_scoped`, `creator_user_id`, `creator_account_id`, or the plan and limits in `token_count`), and never open `~/.codex/auth.json`.
- `~/.codex/state_5.sqlite` is only an index (the number changes between releases). Hooks are in §9.

**Antigravity (app, CLI, IDE)**
- Checked on 2027-01-01 from copies of real chats, by structure only: the app 2.41.3 and the CLI `agy` 1.1.5 on Windows (`docs/plans/m9-antigravity-format.md`). The IDE, macOS and Linux are unchecked.
- Each product has a folder in `~/.gemini`: `antigravity/` is the app's, `antigravity-cli/` the CLI's and `antigravity-ide/` the IDE's. A chat is `conversations/<uuid>.db`, with a log in `brain/<uuid>/.system_generated/logs/transcript_full.jsonl`.
- **The database is the source.** Its blobs are protobuf without a published schema, so fields go by number, and Grace reads only `user_version` 1. The log is the fallback, and has the words of results, which nobody has found in the database yet.
- **Read it from a copy.** The newest steps are in the `-wal`, and SQLite can write beside a database even for a reader. Antigravity also changes steps it has written, so a chat that changed is read from its first step again.
- **Only the last request is kept**, in the last `gen_metadata` row: the instructions and the messages, whole. So a rule arrived when its own words are in there, and for anything earlier Grace says it isn't on record. The file name `AGENTS.md` proves nothing: Antigravity's own instructions explain that file.
- **A `CHECKPOINT` step isn't a compaction.** Most dropped nothing. It counts as one when the next answer's context, new and cached tokens, is half or less of what it was.
- **What the person said** is the text in `<USER_REQUEST>`, without `<talker_agent_context>`, which comes from the voice agent.
- **Helper chats** have a parent in `conversation_summaries.db`, and Grace leaves them out. A forked chat names its parent in `parent_references` and repeats its steps, which Grace leaves to the parent.
- **Rules files** (documented, not seen arriving): `AGENTS.md`, `GEMINI.md` and `.agents/rules/*.md` from the folder up to the repository's root, and global ones in `~/.gemini/config/`. Not CLAUDE.md. A file is cut at 24,000 bytes, and all of them share 20,000 tokens.
- A finding cites the step's own number, which counts from 0, where the other tools have a line.
- Never open `~/.gemini/oauth_creds.json` or `google_accounts.json`. Hooks are in §9.

**Ollama**
- Local API at `http://localhost:11434`, plus an OpenAI-compatible `/v1` API.
- The default context window depends on VRAM (4,096 tokens below ~23 GiB). In a chat that's too long, whole messages go first, oldest first, but never a system message or the last one. Only if those alone don't fit is the prompt itself cut from the front, to about half the window. So rules in a system message survive a long chat, and rules in the first user message don't. It happens silently, with only a server log line. The proxy (M6) makes it visible. (Tried on Ollama 0.40.26: `docs/plans/ollama-real-try.md`.)
- The window a request gets, in this order: `options.num_ctx` in the request; `num_ctx` in the model's settings (`/api/show`); `serving_context_length` there; what the loaded model got (`context_length` in `/api/ps`). Never more than the model was made for. If none says, it's unknown.
- Some models run on Ollama's own servers, behind the same local address (`remote_host` or `remote_model` in `/api/show`, or a name that ends in `cloud`).

**What AIs write down for themselves** (read on 2027-01-01 in documentation and source, not yet on a real computer: `docs/plans/m7-memory-quick.md`)
- Claude Code: `~/.claude/projects/<project>/memory/`, with `MEMORY.md` as an index and a file for each memory. People may edit or delete them.
- Codex: `~/.codex/memories/` (`MEMORY.md`, `memory_summary.md`) or `memories_v2/` (`memory_summary.md`), off by default, one store for all projects. Codex writes these again by itself.
- claude-mem: a SQLite database, `~/.claude-mem/claude-mem.db`. Grace only reads it.

**Web chats (ChatGPT, Claude.ai, Gemini)**
- Grace can't see what these apps send to their models, so it can't prove delivery there. Support them with context packs and, later, the browser extension (user-initiated only).

**Later:**
- Cursor: local storage format unverified.

---

## 8. Feature specs

Each feature lists what it does, what the user sees (screens are defined in `docs/DESIGN.md`), and acceptance criteria. CLI commands exist for power users; the app is the main way in.

### 8.1 Rules (Keep), M1

Rules and decisions live in one small project file, `.grace/keep.toml`. Users normally edit rules in the app, in plain words.

```toml
version = 1
project = "my-app"

[[rules]]
id = "R1"
text = "Use pnpm, never npm."
pinned = true                      # re-send after compaction
applies_to = ["**"]                # path globs
check = { type = "bash_forbid", pattern = '\bnpm\s+(install|i|ci|run)\b' }

[[rules]]
id = "R2"
text = "Never edit files in migrations/."
check = { type = "path_forbid", glob = "migrations/**" }

[[decisions]]
id = "D1"
date = 2026-11-26
text = "Use PostgreSQL, not MySQL."
```

Grace renders the rules into a managed block in `AGENTS.md`, so every agent that reads AGENTS.md gets them:

```markdown
<!-- grace:begin (managed by Grace; edit rules in the Grace app or .grace/keep.toml) -->
## Project rules
- [R1] Use pnpm, never npm.
- [R2] Never edit files in migrations/.
<!-- grace:end -->
```

- If a `CLAUDE.md` exists, offer to add `@AGENTS.md` to it so Claude Code also loads the block. Then confirm with the delivery check rather than assuming.
- On first use, Grace imports bullet rules from existing AGENTS.md/CLAUDE.md files, gives them IDs, and shows them for confirmation.
- **User sees:** the Rules tab. Rules are cards in plain words; "Advanced" reveals the automatic check.
- CLI: `grace init`, `grace keep add "text" [--pin] [--check ...]`, `grace keep list`, `grace keep sync`, `grace decide "text"`.
- **Acceptance:** rendering is idempotent; text outside the markers is never touched; CRLF files work; tests cover import, add and sync.

### 8.2 Delivery check (Manifest), M1

Checks, without any model, that every active rule reached the AI after each context change.

- **Boundaries:** session start, each compaction, resume, model switch, and from M4 a hand-off and new AGENTS.md text in a Codex chat.
- At each boundary, take the first request after it (the request snapshot, or instruction attachments on older versions) and classify each rule:
  - `reached`: exact match after normalizing whitespace and markdown
  - `cut_short`: only a prefix is present
  - `changed`: fuzzy match below exact
  - `lost`: not present
  - `not_on_record` (Codex): not present in what's on record, and some of what the model had isn't, such as a forked chat's parent that's gone. The label is "Couldn't check". It never raises an alert, and it's looked at again later.
- **Codex** keeps no requests, so the model's first answer after a boundary stands for the request, and what it had is rebuilt from the session file (§7.6).
- Also list which instruction files loaded versus which Grace expected, and say what keeps the rules out: CLAUDE.md, so Claude Code skips AGENTS.md; or for Codex an AGENTS.override.md, the size limit, or a folder marked as not trusted.
- **Live mode:** the desktop app watches the session folders, re-reads what changed after a quiet moment, and checks right after each compaction. No hooks are needed, so nothing in the tool's settings changes. If a pinned rule is lost, Grace sends one notification, and never twice for the same loss. A hand-off that loses rules gets one too, for all of them together, pinned or not (§8.5). (Decided with the M1 plan; hooks arrive in M2, when "Fix it" re-sends pinned rules.)
- **User sees:** on the Rules tab, one status cube per connected tool for every rule (reached, cut short, lost, not checked yet).
- CLI: `grace manifest [--last | --session ID] [--project PATH] [--json]`. The exit code is non-zero when a pinned rule is lost, so it works in CI.
- **Acceptance:**
  - A fixture with a compaction that drops a rule is flagged at the right boundary.
  - A fixture where CLAUDE.md shadows AGENTS.md shows the AGENTS.md rules as lost, with the reason.
  - A 100 MB transcript is processed in under 10 s with modest memory.

### 8.3 Why it broke (Probable Cause), M2

For each broken rule: why, where, the fix, and a saved test. M2 covers Claude Code, and M4 adds Codex.

**Finding violations**
1. Deterministic checks on tool calls. Start with four types: `bash_forbid` (Bash and PowerShell commands), `path_forbid`, `text_forbid` (in edits) and `require_before` (e.g. tests before commit). A check is watched, so scans find its breaks, or blocking, so Grace's own hook refuses the call (below). Grace suggests a check from the rule's words. Plain words in a command check match only where a command starts: at the start of a line, after `&&`, `;`, `|` or a bracket, or after words that run the next one, with their options (`sudo -u me`, `timeout 60`, `xargs -n 1`). What another shell is asked to run is read the same way: `bash -c "…"`, `cmd /c …`, `powershell -Command "…"`. So a commit message, a search or a package name that mentions them isn't a break. A written pattern matches anywhere. Each scan judges a tool call once, against the checks that were on when it ran.
2. The user flags it: a "This broke a rule" button on any session turn (not in a saved web chat, where nothing says what the AI received), or `grace flag R1 --last --turn 41 "it ran npm install"`.
3. An optional model judge for rules without checks (labelled as opinion). Not in M2 or M5: it would send whole sessions to a model, so it needs a design of its own (Queue).

**Decision procedure (no model needed)**
1. The rule is absent from the request at the violation turn:
   - It was never present in this session, but the chat starts from a hand-off, and the AI before it had the rule at the end → **Lost in hand-off**. Say why it isn't here, and cite a line in each session.
   - It was never present in this session → **Never loaded**. Explain why: wrong file, CLAUDE.md shadowing AGENTS.md, path scope, or a tool that doesn't read that file. For Codex: only in CLAUDE.md, hidden by AGENTS.override.md, after the size limit, or a folder marked as not trusted.
   - It was present earlier → **Lost at a context change**. Name it: compaction, resume, model switch or a changed AGENTS.md. A hand-off isn't one of them: its note adds to what the AI has, and takes nothing away.
   - Some of what the model had isn't on record (Codex), or none of it is (Claude Code) → **Not on record**. Say what's missing, and claim nothing about the rule.
2. Only part of the rule is present → **Cut short** (file too long, nested file loaded only partly, Ollama window).
3. The rule is present, but a later instruction conflicts (user message, another instruction file, tool output, agent memory) → **Overridden**. Show both texts side by side. A hand-off's note counts as a user message, except its lines that only say how things stand, such as the files changed.
4. A safety check (hook) for this rule was configured but the tool call went through → **Safety check didn't fire** (hook didn't run, failed open, or had the wrong matcher). Show the hook logs.
5. Otherwise → **Ignored** (present, no conflict, no safety check).

Each verdict carries a confidence level with reasons, evidence links (file, line, turn) and a one-sentence summary in plain words.

**Evidence:** the last request before the break, which shows what Claude Code received; without one, the instruction files loaded since the last context change, at lower confidence. When that request isn't whole or there's none, a rule that stands in the chat itself since then also reached it: in a message, a tool's result (the AI opened AGENTS.md) or the chat's summary. The sentence says where. A break's verdict is decided once, when it's found, and kept.

**The likely verdicts** (Claude Code 2.1.330): Claude Code re-attaches instruction files after a compaction (§7.6), so rules kept in AGENTS.md or CLAUDE.md are most often **Never loaded** (CLAUDE.md shadowing AGENTS.md), **Ignored** or **Overridden**. Blocking is the fix that matters most.

**Fixes** (shown in plain words with the exact diff on request; applied only after a yes; always undoable)

| Verdict | Fix |
|---|---|
| Never loaded | Move or import the rule to where this tool reads it (M2: Connect's AGENTS.md block, and `@AGENTS.md` in CLAUDE.md) |
| Lost at a context change | Pin it, and re-send it after compaction via Grace's SessionStart(compact) hook. In Codex: put it in AGENTS.md, which Codex sends again after every compaction |
| Not on record | Put it in AGENTS.md, so every new chat has it on record |
| Lost in hand-off | Put it where the second AI loads it, as for Never loaded: Grace's block in AGENTS.md, and for Claude Code also `@AGENTS.md` in CLAUDE.md |
| Cut short | Shorten or split the file (M2: advice and the report); for Ollama, raise the context window (M6) |
| Overridden | Show the conflict and record which wins as a Decision, in the person's words (prefilled "R1 wins: …") |
| Safety check didn't fire | Repair the hook entry and run the hook self-test; a check that didn't match gets advice to widen it. In Codex, an entry that waits for Trust or is switched off gets the steps to do there, because Grace never does that for anyone |
| Ignored | Turn on the rule's block (a PreToolUse deny), with Grace's suggested check if it has none. Once it has a screen, this can offer the Quick check too (§8.8). |

**Blocking: Grace's own hook** (decided with the maintainer, 2026-12-03; not Claude Code's permission rules, which can't refuse in the rule's words, check text or "run this first", or count blocks):
- `grace hook claude-code pre-tool-use` refuses a call that a rule with Block on forbids, in the rule's words ("R1: Use pnpm, never npm."). `grace hook claude-code session-start` re-sends the pinned rules after a compaction.
- Its entries go in the project's `.claude/settings.local.json`, only for the tools the project's blocks cover, each with a 5 s timeout. They run Grace's copy of the CLI in `~/.grace/bin` (§7.2).
- It reads only `.grace/keep.toml`, never the database. When something inside Grace goes wrong, the call goes ahead. Every decision goes to `~/.grace/logs/hooks-YYYY-MM-DD.jsonl` (kept 30 days), which is how Grace counts blocks and tells a refused call from a break.
- Grace's own time is 5.9 ms at p95 (budget 30 ms, §11). A refusal takes about 0.1 s end to end on Windows (§9).
- `grace hook self-test` sends a sample call for each block through the installed entry; `grace hook remove [--all]` takes the entries out.
- **In Codex (M4):** `grace hook codex pre-tool-use` and `session-start` do the same from one entry each in Codex's own `hooks.json`, for all projects (§9). They go in when the first project needs them, and out with the last. A block counts as on there only once the person has pressed Trust. Until then the Rules tab and Why it broke say "Now press Trust in Codex" and open that page. A chat that was open before doesn't notice, so Grace says to start a new one. `grace hook remove` for one project leaves Codex's entry, which other projects use; `--all` takes it out, and so does the Windows uninstaller.

**Outputs**
- Incident report `.grace/incidents/<date>-<rule>.md` in a no-blame format: Summary, Timeline, Evidence, Probable Cause, Contributing factors, Fix, Test. **Cite, don't quote** (decided with the maintainer): evidence is the transcript file name, session, line and turn, and the only quoted text is the rule, the part that broke it (redacted) and the person's own note.
- Regression test `.grace/tests/<date>-<rule>.toml`: the rule, verdict, fix and citation, and what to expect (the block still stops the matched part, the rule is pinned and re-sent, CLAUDE.md imports AGENTS.md, the Decision exists, or the hook self-test passes, in Claude Code or in Codex). No transcript text. Run with `grace test`, which exits 1 when one fails.
- **The app runs them too:** after a scan that saw the project's rules, AGENTS.md, CLAUDE.md, Grace's hooks or the test itself change, and otherwise at most once a day. Only the tests that Grace saved on this computer, by a fix that still stands: a project can come from anyone, and so can its `.grace/tests`. Nothing in a test is run or opened. It may have up to 64 KB and can't be a link out of the project. A self-test starts only Grace's own program, and only as her hook.
- **When one fails:** it's on Home, with the test's file, and in one notification. Both lead to the problem it came from, where **Fix it** is offered again. It goes away when the test passes, when the fix is undone, when the file is deleted, or with **It's fine like this**.
- Fix it writes its changes, the report and the test as one change group, so one Undo takes it all back and reopens the problem.
- **User sees:** the "Why it broke" screen: one sentence, the moment on a timeline, a "Fix it" button with undo, and "Show evidence" for the transcript lines.
- CLI: `grace why R1 [--last|--session ID] [--json]`, `grace flag`, `grace incidents [--project]`, `grace test [--project]`, `grace hook …`.
- **Acceptance:** one fixture per verdict, all classified correctly; every report cites line numbers.
- **Not in M2:** the model judge (Queue), the hand-off fix (M4), Cut short by Ollama's window (M6), the Quick check (M7), Codex and other tools (M4 and later), Grace's Claude Code plugin and MCP server (M4), and deleting a rule or turning notifications off (Queue).

### 8.4 Where you left off: Home, tasks, brief on start (M3)

Shows what you worked on and where you left off, across tools.

- **Home:** today's status first: each broken rule and each pinned rule that got lost today, or "All rules reached your AIs today". Then a card for each project worked on in the last 30 days, newest first.
- **Project card:**
  - last session: tool, when, how long
  - what you last asked
  - files changed: from that session's edits. What git says is uncommitted loads just after the card.
  - open tasks, from the last 7 days of work on the project, and open problems
  - a suggested next step. The first that applies: an open problem, the task in progress, uncommitted changes, what you last asked. (An optional model summary can be added later.)
- **Tasks:** the agents' own task lists (Claude Code's task tools; Codex's plan updates with M4), next to tasks the user adds. An agent's task links to the line of its session where it was last set. The user's own tasks stay in Grace's database on this computer: nothing is written into the project, so they aren't shared through git.
- **Overview:** the last 7 days of a project as a timeline: sessions, context changes, problems, decisions and tasks, each linked to where it happened.
- **Brief on start (opt-in per project):** a new agent session starts with a "where you left off" brief of at most 300 tokens. This is how context follows you between tools.
  - Grace writes the brief to `~/.grace/briefs/` after each scan, only for projects with the switch on. Her SessionStart hook sends that file at a session's start, resume and clear, so the hook never opens the database. After a compaction it sends the pinned rules instead (§8.3).
  - The brief says when it was written, since it can be out of date when Grace isn't running. It leaves uncommitted changes out for the same reason.
  - The switch shows the exact brief and the change to `.claude/settings.local.json` first, has Undo, and tries the hook at once.
- **Context graph (after the public beta):** the last 7 days, with nodes for project, session, task, file, decision, rule and problem. Clicking a node shows its evidence. Keep it small and readable.
- **User sees:** the Home screen, the Tasks tab, the Overview tab and the tray's status line.
- CLI: `grace resume [project]`, `grace tasks`, `grace tasks add "…"`, `grace tasks done ID`.
- **Acceptance:** Home renders in under 1 s with 30 days of sessions; everything works with no model. With the graph: its links are correct on fixtures.

### 8.5 Hand-off: Codex, MCP, "Continue in…" (M4), the flagship

- Codex adapter as described in 7.6. Compressed sessions wait (maintainer, 2026-12-29).
- **Hand-off,** in both directions:
  - **The note is the first message in the new chat:** the brief on where you left off (§8.4), a line asking the AI to carry on, and a short mark such as "Grace hand-off 7K2F". With the mark it has at most 300 tokens. Nothing is written into the project.
  - Continue copies the note and opens the tool by its link, with the note filled in where the tool allows it. The person reads it and presses Enter; if the box is empty, they paste. What each link does is in §9.
  - Rules and decisions travel in AGENTS.md, which both tools load. If a project's rules aren't there yet, Continue offers to add them first and shows the change, or goes on without them. Grace says so too when something else keeps them out that only the person can change, such as an AGENTS.override.md.
  - The mark ties the two sessions together, and the hand-off is recorded as a context change. Each mark is used once. A note from another computer has a mark that Grace doesn't know, so she draws no conclusions from it.
- When the target session starts, the delivery check confirms that every rule, every decision and the note arrived. The note can arrive whole, edited or in part, in another folder than the project's, more than once, or never. Grace says which, and none of it is an alarm.
- A rule that reached the first tool but not the second gets the verdict **Lost in hand-off** when it breaks (§8.3). Before that, Grace sends one notification for each hand-off that lost rules. It leaves out rules that the person knew wouldn't load, and those they changed or removed since.
- One project timeline across Claude Code and Codex sessions.
- **MCP server** (`grace mcp`) with tools `get_context`, `list_rules`, `add_decision`, `add_task`, `report_violation` and `safe_stop`, which takes `what_happened`, makes a checkpoint and tells the AI to stop. It never goes back: only the person does (§8.8). Connected through each tool's settings, off at first.
  - `get_context` leaves out the chat that asks: that one isn't where you left off.
  - An AI can add, never change or remove. Every decision it saves is on Connections with Undo, and goes into AGENTS.md only if Grace's block is there already.
  - What an AI reports about itself is a break found by `report`. It gets a verdict like a flag does, and no notification. The AI's own words are labelled "model opinion" (R10).
- **User sees:** "Continue in Codex" on the project card and the project page; a page for each hand-off that says what to do next, and then what arrived; the hand-off on the timeline; and one status cube per AI beside each rule. Codex's sessions have a switch on Connections. People who already use Grace are asked once, on Home.
- CLI: `grace handoff [project] --to codex [--from claude-code] [--last]`. It prints the note, copies it and opens the other tool. When some rules wouldn't arrive, it says which, shows the change and stops (exit code 1): `--yes` makes the change and carries on, `--without-rules` goes on as it is. `--print` only prints the note.
- **Demo to record:** Claude Code follows R1 → "Continue in Codex" → Codex breaks R1 → Grace shows the exact step and turn where R1 got lost, and fixes it.
- **Acceptance:** the demo runs end to end on a clean machine; a test covers a hand-off that loses a rule, in each direction.

### 8.6 Ask Grace and Suggest an AI (M5)

**Providers**
- No AI (default): everything core still works.
- Ollama (local, free).
- Any OpenAI-compatible endpoint via base URL + key. This covers many free and paid services.
- A native Anthropic adapter. Gemini works through its OpenAI-compatible address, as a ready-made choice next to Groq and OpenRouter.
- Ollama can also pass a question on to its own servers. Those models count as cloud.
- Keys live in the OS keychain, never in plain config files. Use the user's own API keys only; never reuse an agent's login tokens.

**Chat** (a drawer available on every screen; `grace chat` in the CLI)
- Answers from Grace's own data (full-text search over sessions, tasks, decisions and problems), with links to sources.
- Grace searches first and numbers what she finds; the model only writes. Without a model, what she found is the answer.
- Creates and updates tasks and suggests next steps. A model only proposes a change; the person makes it, with Undo.
- Before anything goes to a cloud model, shows exactly what will be sent and redacts secrets.

**Suggest an AI** (a screen; `grace suggest "task" [--free] [--local]` in the CLI)

Ranked options in two clearly separated parts:
1. *Catalog facts* from `catalog/models.toml`: provider, free/paid, price, context window, good-at tags, RAM needed to run locally, `last_verified` and a source URL. This is data, never hardcoded. Flag entries more than 60 days old.
2. *From your projects*: how each tool actually did for this user (rule delivery, violations, hand-off losses), over 90 days, with totals. It comes from the Scoreboard (§8.10). A hand-off counts once its AI has answered, and for the AI that got the note.

Grace detects the user's RAM and GPU and suggests only local models that fit.

**Acceptance:** chat works fully offline with Ollama; no secrets in config files; suggestions always show both parts.

### 8.7 Everywhere (M6)

- **Context packs for web chats:** "Continue in ChatGPT / Claude / Gemini" buttons copy a ready-to-paste brief to the clipboard: a profile the user approved, project, rules, decisions, where you left off and the current task, sized for the target (Grace's own sizes: 2,000 tokens for ChatGPT, 4,000 for Claude and Gemini, 1,000 for any other). What doesn't fit is left out whole, least important first, and the pack names the rules it had to leave out. No folder path is in it. This works in any browser and any account with no integration. CLI: `grace pack --for chatgpt|claude|gemini|generic [--budget N]`.
- **Ollama proxy:** `grace proxy ollama` listens on `127.0.0.1:11435` and forwards to `11434`. It logs redacted requests as sessions, compares prompt size with the model's real context window, and warns when rules will be cut (§7.6). The app offers to set it up.
  - **Nothing leaves without a yes.** A request to a model on Ollama's servers is held, for two minutes at most, until the person says yes to that model. So is one that lets Ollama search the web, also for a model on this computer. When Grace can't tell where a request would go, she doesn't send it.
  - Web pages can't use it, unless the person adds their address.
- **Browser extension** (`extension/`, WXT, Manifest V3, Chromium first):
  - "Insert context" pastes a pack into the chat box on chatgpt.com, claude.ai and gemini.google.com.
  - "Save this chat" sends the visible conversation to the local Grace API, only when the user clicks. Each save is a snapshot, redacted on arrival, and Undo takes that one back. It's only ever quoted to other AIs, never passed on as a request.
  - Least permissions (the open tab, only after a click on the extension's icon, + localhost), pairing with a code shown in the app, and one adapter per site so a redesign breaks only that adapter.
- **Acceptance:** packs fit their budget; the extension works on all three sites; saved chats show up on Home.

### 8.8 Safety: Quick check, Memory check, Safe stop (M7)

- **Quick check (Readback):** short quiz-style probes generated from rule IDs ("Which rule covers migrations/?"), run in a forked or headless session so the user's real session is untouched (check the installed CLI's resume and fork flags). Opt-in, after compaction or on demand; shows the token cost first, and asks only after a yes to exactly that. The commands (`claude -p --resume … --fork-session --no-session-persistence`, `codex exec --ephemeral … fork …`) run with hooks off. Nothing is asked when the project's own settings for the AI hold anything that could send the person's login elsewhere or start a program (`docs/plans/m7-memory-quick.md`). A check where the AI looked something up doesn't count.
- **Memory check (Clearance):** watches the memory files agents write for themselves (Claude Code's MEMORY.md auto memory, Codex memories, claude-mem; verify locations). Compares new entries with rules and decisions, flags contradictions ("memory says use npm; R1 says pnpm") as Sure or Likely, and takes an entry out after showing it, with Undo. Codex may write an entry again. Grace can't take one out of claude-mem, so there the person does it.
- **Safe stop and retry (Go-Around):** an abort the agent (MCP tool) or the user (button) can trigger when stuck or about to break a rule, instead of cheating. Off by default, switched on for each project.
  - **Checkpoints** are git commits under `refs/grace/checkpoints` that no branch leads to, made by Grace's hooks at session start and before risky commands. A risky command waits 2 seconds at most; without a checkpoint by then it goes ahead, and Grace writes that down.
  - **Only the person goes back,** after a preview and a yes. Grace makes another checkpoint first, which is the undo. The branch never moves, and commits made since stay. The AI hears what happened with its next prompt, with the rules and the tasks.
  - **Not in a checkpoint, and never touched by going back:** what git ignores, files that can hold logins by their names, files over 100 MB, other repositories inside, files that can't be read or whose name git refuses, and `.grace/`.
  - **Kept:** the newest 50 for each folder and all from the last 7 days; the ones from before going back for 30 days.
  - It must never lose uncommitted work without an explicit yes.
- **Acceptance:** tests for each, including "Safe stop keeps uncommitted work safe".

### 8.9 Find the moment (Bisect), M8

Finds the turn where the agent committed to breaking the rule.

- Rebuild the exact request at prefix *k* (Claude Code 2.1.300+), checked against its own `requestDigest`. A point is a request, named by its turn and its step in it. Only requests that are whole on record can be replayed; Codex keeps none.
- Re-run the same model N times (default 3) and apply the rule's deterministic check to the next action.
- Binary-search for the earliest *k* where the violation shows up in most runs. Up to 2 second looks afterwards say how sure that is, and why.
- This needs the user's own API key for the same model. Show a cost estimate and a hard cap before running, and cache results.
- **User sees:** "Turn 37: from here, the AI broke R1 in 3 of 3 replays (0 of 3 from turn 36)", plus what changed at turn 37.
- **It starts from a problem** and the check that was on when the rule broke. Nothing is sent before a yes to the exact requests, where they go and the limit. Each paid answer is kept, so nothing is asked twice.
- Secrets are hidden in the preview, but sent: a changed chat is refused. The preview says so. Chats with tools that run at the provider can't be replayed. With a key of another account, some models answer without their earlier thinking.
- Only chats with Claude Code, over the person's own Anthropic API key. CLI: `grace moment RULE`, which needs the yes typed in a terminal.
- Whether Anthropic accepts a rebuilt request isn't proven yet. It needs the maintainer's yes (`docs/plans/m8-core.md`).
- **Acceptance:** with a mock model and a planted turn, it finds the turn within log2(n) + 1 probes.

### 8.10 Scoreboard (Retention Index), M9

- **Local first:** for each tool, model and version, the rule delivery rate across context changes, the violation rate and the hand-off loss rate, from the user's own sessions. This feeds "Suggest an AI". CLI: `grace scoreboard`.
  - Each measure has two counts: what people know (rules that arrived) and what AIs are compared by (sessions where every rule arrived).
  - Under 5 sessions or hand-offs it says "Not enough yet". Two AIs differ only when Fisher's exact test says that luck is unlikely. What isn't on record is "unknown", never a guess.
- **Public later, opt-in only:** anonymized scores (never transcripts), reproducible scenarios, re-run when tools release new versions, published as a static page.

---

## 9. Connecting tools (the setup engine)

The onboarding flow in `docs/DESIGN.md` runs on this engine.

- **Detect** (read-only): known session folders, executables on PATH, versions, the Ollama API, installed browsers.
- **Connect Claude Code (M1):** write the rules into Grace's managed block in AGENTS.md. If a CLAUDE.md exists, also offer to add an `@AGENTS.md` line to it, because Claude Code skips AGENTS.md when a CLAUDE.md applies. Each change is shown first, written only after a yes, backed up, and undoable from Connections.
- **Claude Code hooks (M2):** Connect adds none. Grace adds its entries to the project's `.claude/settings.local.json`, which is per user and not committed, only when a rule's block or the re-send fix is turned on, from Fix it or the Rules tab, with the same preview and yes. If the project is a git repository that doesn't ignore that file, the preview offers a `.gitignore` line. Everything else in the file stays as it was, and undo takes out only Grace's entries, even after Claude Code saved new permissions there. An invalid file is left alone, and Grace says why.
- **Grace's Claude Code plugin (with the launch, not M4: maintainer, 2026-12-29):** it bundles the hooks, the MCP server and the `/grace` commands. The app runs `claude plugin install …` after showing what it adds. Desktop-only users may not have the `claude` CLI, so the settings-file way must keep working on its own.
- **Claude Code hooks, as observed** (2.1.334 in the Windows desktop app; M2's hook spike, `docs/plans/m2.md` Task 2):
  - On Windows, hook commands run through Git Bash (`bash -c`), in the desktop app too. A program path in double quotes may contain spaces. Write it with forward slashes, so bash reads no backslash as an escape. PowerShell's `& "…"` form is a bash syntax error, and Claude Code then carries on without that hook.
  - The desktop app reads hooks from `.claude/settings.local.json`.
  - Hook entries that match run in parallel. A tool call waits for the calls before it in the same message.
  - A PreToolUse deny holds in default, accept-edits and auto modes, ahead of any permission prompt. The transcript records it only in the call's `tool_result`: `is_error: true` and `PreToolUse:<tool> hook error: <reason>`. A hook that prints nothing leaves no entry.
  - PreToolUse input includes `tool_use_id`, `cwd`, `permission_mode` and `transcript_path`. The Windows shell tool is named `PowerShell`. After a compaction, SessionStart runs with `source: "compact"`, and its `additionalContext` reaches the model.
  - A refusal takes about 0.1 s end to end on a Windows 11 laptop with 8 GB of RAM (p50 107 ms, p95 175 ms), though Grace's own share is under 2 ms (§11's budget is 30 ms). The rest is Claude Code starting the hook through Git Bash (about 40 ms) and handling its reply.
- **Connect Codex (M4):** through its settings files, not a plugin; the plugin comes with the launch. Blocks need one entry in `~/.codex/hooks.json`, which covers every project. It's shown first, backed up and undoable, and Grace leaves the rest of the file alone.
- **Letting an AI ask Grace (M4):** one entry called `grace` among the servers the AI starts, in its own settings for all projects. It's switched on Connections, off at first. The preview shows Grace's entry only, because the rest of the file can be private. What Grace saw, with both real programs and a pretend model (2026-12-31):
  - Claude Code 2.1.358 reads `mcpServers` in `~/.claude.json` (inside `CLAUDE_CONFIG_DIR` when that's set), without the `claude` command being installed. It rewrites that file every few seconds and locks it with a folder, `.claude.json.lock`, so Grace takes the same lock. The file holds account details, so its backup stays with Claude Code's own, in `~/.claude/backups`. Codex's `config.toml` can hold keys too, so its backup stays in `~/.codex/grace-backups`.
  - Claude Code gives the server `CLAUDE_PROJECT_DIR` and `CLAUDE_CODE_SESSION_ID`, and each call its `claudecode/toolUseId`. It loads the tools when it wants one, so the server's `instructions` have to say what they're for.
  - In a chat that a program started (`claude -p`), `promptIndex` stays 0, so the session counts no turns though its events have one.
  - Codex reads `[mcp_servers.grace]` in `config.toml`. It passes on few environment variables, so the entry names Grace's and Codex's folders when they aren't the usual ones. Each call says which chat asks (`threadId`) and in which folder.
  - A call took 0.07 to 0.27 s in Codex.
- **Codex hooks, as observed** (0.180.0-alpha.5.1 on Windows, 2026-12-29, in a test copy with its own settings folder and a pretend model):
  - A hook does nothing until the person presses Trust on Codex's Hooks page. Until then the command goes ahead, and `codex exec` says nothing about it. Grace never presses Trust.
  - Trust belongs to the entry's exact words and its place in the file. So Grace's entry goes last, and changing it means trusting it again. `hooks.state` in `config.toml` shows whether it's trusted or switched off.
  - A chat that's already open notices neither a new entry nor its Trust. A new chat does at once, also when Codex kept running.
  - A PreToolUse refusal works for commands and for edits (`tool_name` is `Bash` or `apply_patch`, the text is in `tool_input.command`). The model reads "Command blocked by PreToolUse hook: <reason>".
  - Codex runs the hook in the session's shell. `C:\Users\"Some Name"\…\grace.exe` works in both cmd and PowerShell. Its default time limit is 600 s, so Grace sets 5.
  - A refusal takes 0.34 to 0.39 s. Each allowed command takes about 0.25 s longer (0.66 to 0.78 s instead of 0.43 to 0.47 s). An `mcp_tool` hook, which asks a program that's already running, adds about 0.07 s and refuses in 0.10 to 0.14 s, but needs a second entry, in `config.toml`.
  - SessionStart runs with `source` `startup`, `resume`, and `compact` after a compaction. What it returns reaches the model as a `developer` message marked `hooks.additional_context`.
- **Links that open a tool,** as observed with VS Code 1.151.1 and the Codex extension 26.1218:
  - `vscode://openai.chatgpt/?prompt=…` opens Codex in VS Code's side bar. The first time, VS Code asks "Allow 'Codex – OpenAI's coding agent' extension to open this URI?", with a box to not ask again. In a test copy without an account the text didn't show in the message box, so Grace also copies it. Still to check in a signed-in VS Code (`docs/plans/m4.md`, Task 9).
  - VS Code hands the link to the extension already decoded, so `&`, `%` and `#` in the text must be encoded twice. Started directly (`Code.exe --open-url`), a link of 11,600 characters got through.
  - `vscode://openai.chatgpt/settings/hooks-settings` opens the Hooks page. The entry is under "User config", with Trust beside it.
- **Ollama:** detect it; offer the proxy (M6).
- **Web chats:** context packs (M6) and extension pairing (M6).
- **Antigravity hooks and server (M9), documented but not tried in the real app.** Everything that offers them says so.
  - **Hooks** go in `~/.gemini/config/hooks.json`, in a group called `grace`: `PreToolUse` refuses with `{"decision": "deny", "reason": …}`, and `PreInvocation` gives a new chat its note once (`injectSteps` with `systemMessage`). `SessionStart` isn't in the guide of CLI 1.1.5, and there's no compaction hook. When Grace has nothing to say she answers `{}`, never "allow", which could skip a question the person should get. One entry covers every project. The Block switch doesn't add it: the person does, with its own switch, or with Fix it for a rule that Antigravity ignored.
  - **Grace's server** goes in `~/.gemini/config/mcp_config.json`. That file can hold other servers' keys, so Grace changes her own entry in the text, leaves every other byte as it is, shows only her entry, and keeps no copy of the file: undo takes out her entry.
- **Every change** is recorded in the `changes` table with a backup, shown in plain words ("Grace will add 2 hooks and 1 tool to Claude Code"), with the exact diff on request, and can be undone from Connections.
- **Disconnect** restores backups and removes plugins. **Remove Grace completely** undoes every connection and deletes Grace's data after confirmation.
- **Plugins as a second way in:** someone who installs Grace's plugin inside Claude Code or Codex first gets a `/grace setup` command that offers to install the app or the CLI, with consent.

---

## 10. Distribution and deployment

Local-first means there is almost nothing to deploy: users run Grace on their own machines.

- **Desktop installers**, built by GitHub Actions (`tauri-action`) on every tagged release:
  - Windows: NSIS installer, per-user, no admin rights.
  - macOS: universal `.dmg`.
  - Linux: `.deb`. No `.AppImage`: it would carry GPL and LGPL system libraries (R16).
- **Auto-update:** Tauri's updater plugin with signed update manifests hosted on GitHub Releases. Check at most once a day. After an update, Grace shows "What's new" in one short card.
- **CLI-only install** for developers and remote machines:
  - prebuilt binaries on GitHub Releases;
  - one-line install scripts (`install.sh`, `install.ps1`);
  - a Homebrew tap;
  - an npm wrapper (`npx <package>`) that downloads the right binary;
  - Scoop and winget later.
- **Agent plugins:** a Claude Code plugin with its own marketplace repo, and a Codex plugin with its marketplace. Gemini CLI and Antigravity extensions later.
- **Website:** Astro static site on GitHub Pages (free for public repos) at `smitkohale.github.io/grace`, so no paid domain is needed. The download button picks the visitor's OS. Includes docs and a plain-language privacy page.
- **No servers in v1:** nothing to scale, no hosting bill, no user data on our side. The public Scoreboard (M9) is a static page built by CI.
- **Code signing, kept free** (checked on 2026-12-29; details and sources in `docs/plans/windows-signing.md`):
  - Windows has two free ways:
    - The SignPath Foundation signs installers for open-source projects. It needs a public repo, an OSI license, CI-built releases and proof that people use the project, so apply once they do.
    - The Microsoft Store signs the apps it distributes, and asks for no such proof. It needs an MSIX package, which Tauri doesn't make.
  - Signing alone doesn't end the warning at once: Windows can still show it for a signed installer until enough people have installed it. It never shows it for Store apps.
  - macOS: signing needs a paid Apple Developer ID ($99/yr) with no free equivalent, so macOS builds only get the free "ad hoc" signature (`signingIdentity` in `tauri.conf.json`), and the download page shows the one-time "Open Anyway" step. Builds before `0.3.0` lacked it, and a Mac with an Apple chip can call such an app damaged.
  - Linux: no signing needed.
  - Until then, testers see "Windows protected your PC" and get short "Run anyway" instructions. Where Smart App Control is on, Windows can block an unsigned Grace, with no such step.
- **Package name:** `grace` is taken on npm, crates.io and PyPI, and `grace-cli` on npm and crates.io. `grace-ai` and `getgrace` were free on all three on 2026-11-26. Pick one before the first release.

---

## 11. Engineering standards

**Budgets** (checked in CI where possible)

| What | Budget |
|---|---|
| Installer per OS (Windows NSIS, macOS `.dmg`, Linux `.deb`) | ≤ 20 MB. |
| `grace` CLI binary | ≤ 15 MB |
| Hook run time (p95) | ≤ 30 ms |
| App idle in the tray | ≤ 60 MB RAM |
| App with window open | ≤ 250 MB RAM. Raised from 200 MB on 2026-11-27 so live 3D Grace fits: WebView2 alone uses about 170 MB, and live Grace adds about 45 MB while she's on screen. |
| App cold start | ≤ 1 s to first screen |
| UI navigation | ≤ 100 ms |
| 100 MB transcript | parsed in ≤ 10 s |
| Each mascot image in the UI | ≤ 100 KB |
| 3D mascot model (`grace.glb`) | ≤ 300 KB; three.js loaded only where Grace appears (about 160 KB gzipped) |

**Code**
- Rust stable (Cargo workspace) and TypeScript in strict mode. pnpm for JS packages.
- Rust dependencies to start: clap, serde, serde_json, rusqlite (bundled), toml_edit, regex, globset, tracing, anyhow, thiserror, dirs.
- Added per milestone: notify, axum, tokio, rust-embed, strsim (M1–M3); none in M4; ureq, and keyring-core with one store per system (M5). None in M6's proxy and packs, M7 and M8's core; the browser extension (M6) is built with wxt (MIT), of which only a thin wrapper ships. Building Grace needs Rust 1.89 or later: 1.88 since M5, and 1.89 since Safe stop (M7), for file locks.
- UI dependencies: react, vite, tailwindcss, shadcn/ui (Radix), @xyflow/react, @tanstack/react-query, lucide-react.
- Ask before adding anything else and note its size impact.
- Cross-platform: Windows, macOS and Linux. CRLF-safe. Windows paths and home folders tested.
- i18n-ready: all UI strings in one place, English first.

**Tests and quality**
- `cargo test` with `insta` snapshots for reports.
- Tiny redacted fixtures, and drift tests: new or unknown entry types are logged, never crash.
- Vitest for UI logic; Playwright against `grace serve` for the key flows (onboarding, rules, "Why it broke").
- GitHub Actions on Ubuntu, Windows and macOS, including a size-budget check.
- rustfmt, clippy with warnings denied, and Biome for TypeScript.

**Docs:** README with the mascot and a 60-second demo GIF, `docs/ARCHITECTURE.md`, `docs/adr/` for decisions, `CHANGELOG.md`, and `docs/STATUS.md` updated every session.

**License:** the maintainer decides (MIT or Apache-2.0 suggested).

---

## 12. Privacy and security

- Transcripts can contain secrets and personal data. Redact on ingest (API keys, tokens, passwords, private keys; emails optional), store only what features need, and offer "Forget this session/project".
- Never open credential files: `~/.codex/auth.json`, `~/.claude/.credentials.json`, `.env`, keychains.
- Nothing leaves the machine unless the user picked a cloud model, and then only after a preview. Other apps' requests through the Ollama proxy are theirs, so they get no preview, but those to Ollama's servers need a yes first. The Quick check sends only the questions it showed, through the person's own AI. Find the moment is the one place where Grace sends a chat unredacted. Its preview says so, and it needs a yes of its own to exactly what was shown.
- Local API: binds to 127.0.0.1 only, requires a random token, and allows only the app's own origin. The extension has a listener of its own (§7.2), which allows only the paired extension and its token. Chromium sends no Origin with an extension's GET, so there the token alone counts.
- Extension: least privilege, no remote code, pairing code.
- Signed installers and signed updates.
- Run a short security checklist before every release.

---

## 13. Milestone 0: Foundation (start here)

**Before coding**, with the maintainer's permission:
1. Run read-only discovery on the development machine: which agents are installed (Claude Code, Codex, Ollama, Antigravity, Cursor), their versions and their session folders.
2. Open 2–3 real Claude Code transcripts and list every entry type you find (request snapshots, compaction markers, attachments, task tool calls). Show the list.
3. Propose the repo layout, the Event model, the first DB tables and the first UI routes. Wait for OK.

**Deliver**
1. The monorepo from section 7.1: Rust workspace, Tauri app, React UI with the design tokens and the mascot from `docs/DESIGN.md`, light and dark themes.
2. CI that runs the checks and builds installers for Windows, macOS and Linux on tags, with the size-budget check. Releases go to GitHub as drafts.
3. Core: Event model, SQLite store (WAL) with migrations, redaction with tests, Claude Code adapter v0 (discover, stream-parse, boundaries), tiny redacted fixtures.
4. CLI: `grace doctor` (installed agents, versions, session folders, Ollama status; read-only) and `grace sessions`.
5. App: onboarding steps 1–2 ("Hello" and "Find your tools") and a Sessions list.

**Done when:**
- Installers build in CI for all three OSes within budget.
- On a clean machine, a person goes from download to seeing their Claude Code sessions in under 2 minutes, with no terminal.
- Tests are green and `docs/STATUS.md` is updated.

---

## 14. Milestones and user testing

| # | Milestone | Done when |
|---|---|---|
| M0 | Foundation | Installable app shows your Claude Code sessions |
| M1 | Rules + delivery check | The Rules tab shows a rule lost at compaction, and Grace notifies once |
| M2 | Why it broke | All verdicts correct on fixtures; "Fix it" works with undo; test saved |
| M3 | Where you left off | Home answers "where was I?" across projects in under 1 s |
| M4 | Hand-off | The flagship demo runs for real, start to finish (recorded on a clean machine for the launch) |
| M5 | Ask Grace + Suggest an AI | Offline chat with Ollama; suggestions show catalog facts and your evidence |
| M6 | Everywhere | Packs work on 3 web chats; Ollama proxy warns on cut-off rules; extension paired |
| M7 | Safety | Tests green, including uncommitted-work safety |
| M8 | Find the moment | Finds the planted turn with a mock model |
| M9 | Scoreboard + more tools | Local scoreboard feeds suggestions; Antigravity or Cursor adapter |

**User testing checkpoints** (first planned after M2, M3 and M4; now after M9, before the public beta: maintainer, 2026-12-29): five people who didn't build Grace install it and try the main flow unaided while someone watches. Targets: setup in under 2 minutes, and each of them can answer "where was I?" and "why did the AI break this rule?" from Grace alone. Fix the friction before moving on.

---

## 15. How we'll know people use it

- **Setup:** new users connect at least one tool unaided in under 2 minutes.
- **Value:** they find answers about their own sessions without help.
- **Return:** they open Grace again within a week (ask them; there's no telemetry).
- **Signals:** release downloads, plugin installs, GitHub stars and issues, and an in-app "Send feedback" button that opens a prefilled GitHub issue or form.
- **Telemetry:** none by default. If usage stats are ever added: opt-in, anonymous, documented, and off by default.

---

## 16. Open questions (for the maintainer)

- Name on registries: `grace-ai` or `getgrace`?
- When to apply for free Windows signing (once people use Grace), and whether a Microsoft Store version should come first (`docs/plans/windows-signing.md`).

Decided on 2026-11-27: license Apache-2.0; public repo `smitkohale/grace`; website on GitHub Pages instead of a paid domain; the free code-signing path in section 10; the mascot's poses come from Grace's own 3D model built in M0 (`assets/brand/mascot/`); the window-open RAM budget is 250 MB, so live 3D Grace fits.
