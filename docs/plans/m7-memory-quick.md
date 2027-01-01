# Grace M7: Memory check and Quick check, the engine part

> Started 2027-01-01 at the maintainer's request, ahead of the usual wait (R2). It covers the engine only: two new modules in `grace-core`, with nothing connected yet. Safe stop, M7's third part, has its own session.

**Goal**
- **Memory check:** Grace reads the notes that AIs write for themselves, and says when one goes against a rule or a decision: "Claude Code's memory says “Use npm for installs.” R1 says “Use pnpm, never npm.”" One press takes the note out, after showing it, with Undo.
- **Quick check:** a few short questions ("Which rule covers `migrations/`?") show whether an AI still knows the rules. The chat you're working in isn't touched, and you see the cost first.

**Spec:** `docs/GRACE_SPEC.md` §4, §8.8, §11, §12. **New dependencies:** none. **New tables:** none.

## Steps

- [x] 1. Memory check: find and read the memory files
- [x] 2. Memory check: compare with rules and decisions
- [x] 3. Memory check: take an entry out, with Undo
- [x] 4. Quick check: questions, cost and scoring
- [x] 5. Full checks, and this plan brought up to date

Each step is test-first, and pushed when it's done.

## Where AIs keep their memory

Read on 2027-01-01. "To check" means it still has to be seen on a real computer.

### Claude Code: auto memory

Source: [memory](https://code.claude.com/docs/en/memory#storage-location), [settings reference](https://code.claude.com/docs/en/settings-reference#automemorydirectory), [sessions](https://code.claude.com/docs/en/sessions#where-transcripts-are-stored).

- `~/.claude/projects/<project>/memory/`, with `MEMORY.md` ("Index, one line per memory, loaded at session start") and one Markdown file per memory. On by default. `CLAUDE_CONFIG_DIR` moves `~/.claude`.
- "The `<project>` path is derived from the git repository, so all worktrees and subdirectories within the same repo share one auto memory directory. Outside a git repo, the project root is used instead."
- The documented name for transcripts is the folder's path "with non-alphanumeric characters replaced by `-`", and past 200 characters it's cut and gets a hash. **To check:** that the memory folder is named the same way, accents and Windows drive letters included.
- A memory file starts with frontmatter (`type`, and `modified` for when it was written).
- `autoMemoryDirectory` in the settings moves it. Grace follows the one in the person's own `settings.json`. All projects then share a folder, so findings there are never "sure". She doesn't follow one that a project's settings choose, because a cloned repository could point it anywhere; she says that she didn't look.
- "Auto memory files are plain markdown you can edit or delete at any time." So taking an entry out is a supported edit.
- Not read: `CLAUDE_CODE_PROJECT_DIR_NAME` (an environment variable the app can't see), and the memory of subagents.

### Codex: memories

The documentation site can't be reached from the build session. This comes from search results quoting [the memories page](https://developers.openai.com/codex/memories) and the [configuration reference](https://learn.chatgpt.com/docs/config-file/config-reference), and from OpenAI's source at [`cfbdbdc`](https://github.com/openai/codex/tree/cfbdbdcc4a6308425c91e70d30fca332f1bdd530/codex-rs/memories) (2026-12-28).

- Off by default (`features.memories`).
- Two versions: `$CODEX_HOME/memories/` (v1: `MEMORY.md` and `memory_summary.md`) and `$CODEX_HOME/memories_v2/` (v2: `memory_summary.md` only). A fresh home gets v2; one that has `memories/` stays on v1 (`protocol/src/memory_version.rs`, configuration reference).
- One store for all projects. In v1's `MEMORY.md`, each `# Task Group` has a line `applies_to: cwd=<folder>; …`. In `memory_summary.md`, `## User preferences`, `## User Profile` and `## General Tips` are for everything, and `## What's in Memory` is an index (`write/templates/memories/consolidation.md`, `consolidation_v2.md`).
- Grace reads those three files. She leaves out `raw_memories.md` and `rollout_summaries/`, which the memories are made from, and a task group for another folder or for none she can tell.
- **Codex writes these files again by itself.** The documentation says not to rely on editing them by hand. v2's own instructions tell Codex to "apply user edits", and not to restore what was taken out. So Grace offers to take an entry out, and says that it may come back. **To check:** whether it does, in v1 and v2.

### claude-mem

Source: the project's documentation in its repository ([database](https://github.com/thedotmack/claude-mem/blob/main/docs/public/architecture/database.mdx), [configuration](https://github.com/thedotmack/claude-mem/blob/main/docs/public/configuration.mdx), [folder context](https://github.com/thedotmack/claude-mem/blob/main/docs/public/usage/folder-context.mdx)); its website can't be reached from here.

- Everything is in a SQLite database, `~/.claude-mem/claude-mem.db`. `CLAUDE_MEM_DATA_DIR` moves the folder. Grace reads the newest 500 rows of `observations` for the project, read-only.
- **No undo there.** Grace's backups are for text files, and the documentation names no way to delete one observation. A finding cites the row, and the person changes it in claude-mem.
- **To check:** what `project` holds. Grace takes it to be the folder's name. Two projects can share a name, so findings there are never "sure".
- Not read: the `<claude-mem-context>` part it can write into CLAUDE.md files. That's off by default, and made from the same rows.

## Comparing, without AI

Grace would rather miss a contradiction than raise a false alarm, so she only understands plain statements.

- A statement says to use something ("Use X", "The user prefers X", "Run `X`", "Package manager: X") or not to ("Never use X", "X, not Y"). It has to start its sentence or its part of it. "Claude tried to use npm" isn't one.
- Left out: questions, conditions (if, unless, until), the past (was, used to, no longer, deprecated), code blocks, quotes, comments, ticked lists, and anything under a heading like "Mistakes" or "Don't".
- **Sure:** the memory says to do what the rule forbids, or not to do what it asks, in so many words. Or it gives a command that breaks the rule's own check.
- **Likely:** the memory says it with a condition ("for the docs"), names a rival of what the rule asks (npm against "Use pnpm."; a short built-in list), tells to edit a folder the rule protects, or sits in a store that other projects share.
- No finding when another rule or decision says the same as the memory, or when the rule itself only holds in some cases.

Each finding has the memory's file and line (or row), the rule's line in `keep.toml`, how sure Grace is, and why. Text is redacted before it leaves the module.

## Separate sessions for the Quick check

No AI is started by this code or its tests. This is what the connecting step should run, and only after a yes.

### Claude Code

Source: [CLI reference](https://code.claude.com/docs/en/cli-reference), [sessions](https://code.claude.com/docs/en/sessions#branch-a-session), [headless](https://code.claude.com/docs/en/headless), [settings reference](https://code.claude.com/docs/en/settings-reference#disableallhooks).

```
claude -p --resume <session id> --fork-session --no-session-persistence --tools "" --disallowedTools "mcp__*" --max-turns 1 --settings '{"disableAllHooks":true}' --output-format json
```

- `--fork-session`: "When resuming, create a new session ID instead of reusing the original". For a branch, "the original is unchanged on disk".
- `--no-session-persistence`: "In print mode only, skip writing the session's transcript to disk". Without it, Grace would read the copy as one of the person's sessions.
- `--tools ""` turns off the built-in tools and `--disallowedTools "mcp__*"` the others, so the AI can't look the answers up.
- `disableAllHooks` matters: a fork starts the `SessionStart` hooks, and Grace's own could send the rules again and spoil the check.
- `--max-turns 1` and `--max-budget-usd` cap it. `--output-format json` gives `usage` and `total_cost_usd`; for a resumed chat, that's the whole chat's total.
- For a new chat instead of a copy, leave out `--resume` and `--fork-session`. Not `--bare`: it skips CLAUDE.md.

### Codex

Source: `codex-rs/exec/src/cli.rs` and `lib.rs` at the commit above; the [CLI reference](https://developers.openai.com/codex/cli/reference) agrees, by search.

```
codex exec --ephemeral --sandbox read-only --json --skip-git-repo-check -C <project> -c features.hooks=false fork <session id> -
```

- `fork`: "Fork a previous session by id into a new session." Not `resume`, which adds to the person's own chat.
- `--ephemeral`: "Run without persisting session files to disk." The source passes it on for a fork, and an ephemeral session doesn't feed Codex's memory.
- There's no option to turn all tools off. In `read-only`, Codex can still open AGENTS.md. `--json` lists every command it ran, so a check where it looked something up doesn't count.
- `--json` ends with `usage` (`input_tokens`, `cached_input_tokens`, `output_tokens`, …).
- For a new chat, leave out `fork <session id>`. Not `--ignore-user-config`: the check should see what the person's chats see.

**To check, both:** that the original file stays byte for byte the same; that the copy has what the chat had, and doesn't load the rules files again (that would hide a loss); that nothing new shows up in the list of chats; and the real number of tokens against the estimate.

## Choices made

Each is the simplest one that fits the spec. The maintainer can change any of them.

- **Nothing is stored yet.** `new_entries` takes the keys seen before, so the connecting step decides where to keep them. A key is a hash of the redacted text, never the text.
- **Opposite words in one entry, or a sentence Grace can't follow, mean no finding.** That misses some real contradictions.
- **What's taken out:** a line in an index goes with everything indented under it. A Claude Code memory with a file of its own is emptied, not deleted, because `changes::write` can't delete a file. Its line in `MEMORY.md` goes too.
- **Undo** puts back the exact file. If the AI wrote more in the meantime, a single line goes back at the end of the file (`Structural::AddLine`, which was there already). Anything longer refuses, as Undo does today, and says where the copy is.
- **The backup holds the file as it was**, a secret included if the AI wrote one down. That's how every backup in `~/.grace/backups` works. What Grace shows is redacted.
- **Scoring is strict.** An answer that names a wrong rule beside the right one is wrong. Another rule that covers the same thing is right too.
- **The cost is a floor, not a promise.** It uses `resume::estimate_tokens`, and says what it leaves out.

No file outside the brief was changed.

## To connect, once M5 is on `main`

**Database** (the next free migration)
- `memory_entries`: `key` (primary key), `project_id`, `source`, `first_seen`. Only keys, no text.
- `memory_findings`: `key`, `project_id`, `rule_id`, `sureness`, `found_at`, `dismissed_at`, `group_id` (the removal, so an undo brings the finding back).
- `quick_checks`: `project_id`, `session_id`, `ai`, `asked_at`, `asked`, `right`, `missed`, `counts`, `tokens`.

**Engine**
- Add `claude_mem_home` to `DiscoveryEnv`, from `CLAUDE_MEM_DATA_DIR`. `Places::new` uses the usual folder until then.
- Leave out the tools the person switched off in Grace (`Config::tool_enabled`).
- Run `read`, `new_entries` and `compare` after each scan, and watch the memory folders. A changed rule means comparing every entry again, not only new ones.
- Two real `Asker`s that run the commands above through `process::command`, with a time limit. They send the prompt on stdin, set `looked_up` from the events in Codex's `--json`, and never read a login file.
- `chat_tokens`: the last request's size from the session, or `postTokens` right after a compaction.

**API**
- `GET /api/projects/{id}/memory`: findings, and what couldn't be read.
- `GET /api/projects/{id}/memory/{key}/removal`: the plan. `POST` to the same address with its `token`: take it out.
- `POST /api/projects/{id}/quick-check/plan` with the AI and the way, then `POST /api/projects/{id}/quick-check` with the agreed cost. The server builds the plan again and compares.

**CLI**
- `grace memory [--project PATH] [--json]`, exit code 1 when something is found. `grace memory remove KEY` shows the change and asks; `--yes` skips the question.
- `grace quick-check [--project PATH] [--ai claude-code|codex] [--session ID | --new]`, which shows the cost and asks.

**Screens**
- Memory check: a card on the project's Rules tab and a line in "Needs a look" on Home. Say what both sides say, "Sure" or "Likely", and why. One action: **Take it out** (preview, then Undo on Connections), or for claude-mem "Delete it in claude-mem". A quieter "It's fine" hides the finding. Notify only when it's sure.
- Quick check: a button on the Rules tab, and an offer after a compaction. Show `cost.sentence` and `prompt` first. Then the result for each rule, with the AI's words labelled "model opinion" (R10). One action when it missed a rule: pin it, or start a new chat if it's pinned already.

## For the shared documents

- **STATUS:** "M7, started 2027-01-01: the engine of Memory check and Quick check is done, with tests and nothing connected (`docs/plans/m7-memory-quick.md`)." The checks on a real computer go in the Queue.
- **Spec §7.6:** where each tool keeps its memory, as above. **§8.8:** Codex writes its memory again by itself, and claude-mem's can't be undone by Grace; the Quick check's commands; a check where the AI looked something up doesn't count. **§8.3:** the "Ignored" fix can offer the Quick check.
- **ARCHITECTURE:** `memory_check.rs` (read, compare, take out through `changes.rs`) and `quick_check.rs` (questions, cost, scoring; AIs behind `Asker`).
- **DESIGN §3 and §4:** the two screens, and the words Sure and Likely.
- **CHANGELOG:** nothing until people can use it.
- **Security checklist §4:** the Quick check starts the person's own AI after a yes, and sends only the prompt it showed.

## To check on a real computer

1. Claude Code's memory folder: its name for a real project, with spaces, accents, a worktree and a Windows drive letter.
2. Codex: which of the two folders is there, that `applies_to` holds the folder's full path, and whether an entry that was taken out comes back.
3. claude-mem: what `project` holds, and reading the database while claude-mem is running.
4. How many findings are right on the maintainer's own memories. Look at them on that computer only (R9).
5. The Quick check's commands, as listed under "To check, both" above. This spends tokens, so it needs the maintainer's yes.
