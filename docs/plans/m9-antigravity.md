# Grace M9: Antigravity support, in the engine

> The maintainer approved this build on 2027-01-01. It was built by a scheduled session with nobody watching, so the choices below are mine, for the maintainer to change. The format is in [`m9-antigravity-format.md`](m9-antigravity-format.md), called "the report" here.

**Where it stands:** built and tested with made-up chats only. Nobody has run it against a real Antigravity yet.

**Goal:** Grace reads Antigravity's chats like Claude Code's and Codex's, says which rules are proven to have arrived, finds broken ones, and carries work on from there.

**Shape:** the same as Codex's reader: `adapters/antigravity/` turns chats into Grace's events, `evidence.rs` reads full text back, `manifest/antigravity.rs` and `verdict/antigravity.rs` judge delivery and breaks.

## Tasks

- [x] 1. Find the chats, in every product folder; correct `discover.rs`.
- [x] 2. Read them: a small protobuf reader, a safe copy of the database, the log as the fallback.
- [x] 3. Put them into Grace: project, times, model, requests, answers, calls, results, tasks. Helpers, forks and the voice agent kept apart.
- [x] 4. Rules: arrived, or not on record.
- [x] 5. Broken rules, "Where I left off", "Continue in…".
- [x] 6. Hooks and Grace's MCP server: off, shown, backed up, undoable, "not tried in the real app".
- [x] 7. The command line, the API, and names in the UI's lists.
- [x] 8. Checks, the speed of a large scan, and the documents.

## Choices, for the maintainer to change

**Reading**
- **A chat is read whole each time it changes.** Antigravity changes steps it has already written, so reading on from the end would miss that. One changed chat of about 1 MB takes 29 ms.
- **Grace reads a copy.** Even a read-only look at a database in use can write beside it, so she copies the `.db` and its `-wal` to a private temporary folder, reads that and deletes it. A copy that a stopped Grace left is deleted after an hour.
- **A finding cites Antigravity's own step number,** counted from 0 as in its files, where the other tools have a line.
- **Helper chats are left out,** as Codex's are. Only Antigravity's index says which they are. In an index of a newer version Grace still trusts the column `parent_conversation_id`, since its name says what it is.
- **A fork starts where it left its first chat.** The steps before it belong to that chat.
- **Compaction** means that the next answer's context is half or less of what it was. The two real ones fell to about a third and a quarter.
- **Off until the person says yes,** like Codex: Home offers it in one line, and setup has a switch.

**Judging**
- **Nothing is remembered from earlier looks.** Grace could keep "arrived" from when she saw an earlier request, but that proof is gone from the file, so she says "not on record".
- **Only the instructions and the requests count as proof.** The AI's own words don't, nor does a tool's result: that one could be Grace's own refusal, which quotes the rule. For Codex a tool's result does count, which may be worth another look.
- **PowerShell or Bash:** Antigravity doesn't say which shell it uses, so a project on a drive means PowerShell, as for Codex.

**Settings**
- **Antigravity's hook has a switch of its own,** apart from the Block switch, because nobody has tried it. It can be turned on through Fix it on a rule that Antigravity ignored, `grace hook add antigravity`, or the API (`/api/antigravity/hooks`). There's no switch for it in the UI yet.
- **It's in the global file,** once for all projects, like Codex's, so it doesn't show up in a project's git.
- **Grace keeps no copy of `mcp_config.json`.** The task asked for a backup, and also never to copy the other servers' keys. She undoes by taking out her own entry instead, and every other byte stays.
- **The hook answers `{}` when it has nothing to say,** never "allow".

**No database migration is needed,** so nothing has to be renumbered when the branches are joined.

## Guesses that the report doesn't cover

- Names for the text that an edit writes: `CodeContent`, `ReplacementContent`, `Content`, `NewText` and a few more. An edit with none of them is counted as unknown, and a rule about a file's folder still works.
- The shape of an `update_steps` item: several names for its words and status are tried.
- The index's table name and ID column: Grace looks for the table with `parent_conversation_id`.
- What a hook gets on its input: `toolCall`, `workspacePaths`, `conversationId` and close variants. The public guide couldn't be opened from the build's network, and a search confirmed only `toolCall`, `transcriptPath` and the folders of `hooks.json`.
- **Paths:** only the Windows folders are from a real computer. On macOS and Linux, `~/.gemini`, `/Applications/Antigravity.app`, `agy` on the PATH, and hooks running in the system's shell are assumed.

## Known limits

- A command's output is shown only if Antigravity's log has it.
- When a refused call is made again later with the same input, Grace can take the second for refused too, because the hook isn't told the call's ID. Claude Code has the same problem when its ID is missing.
- After a compaction, pinned rules aren't sent again: Antigravity has no event for it.
- When Antigravity's index can't be read, Grace reads no chats from that product until it can, and says so. Otherwise a helper's words could pass for the person's.
- A helper chat that isn't in the index yet counts as the person's until the next scan. A broken rule found meanwhile stays on the list.
- Undoing the Fix it that added the hook leaves the hook while any project still has a block or the note on.

## To try in the real app, on Windows

1. Turn on Antigravity in Connections. Do the chats, their projects, times and first requests look right? Are helper chats missing from the list, as they should be?
2. Open a chat in Antigravity and keep it busy while Grace scans. Nothing should go wrong in either, and the newest steps should show.
3. **The open question from the report:** a small made-up project with an `AGENTS.md` and two rules, and one chat there. The Rules tab should say that both arrived. Look at how the rules stand in the request, and whether AGENTS.md's text is really in it.
4. Ask for something a rule forbids. Does Why it broke name the right step?
5. Turn on the hook with Fix it or `grace hook add antigravity`, in the app and in `agy`. Does it refuse a blocked command? People in Google's forum say that the app may not run `PreToolUse` hooks at all. Does the note show up in a new chat, once? Is `{}` accepted as an answer?
6. Let Antigravity ask Grace, under Connections. Does it start `grace mcp antigravity` in the project's folder? If not, Grace can't tell which project is meant.
7. **Continue in Antigravity**, with the note pasted by hand. Does the hand-off's page say what arrived?

## What was checked

On Linux, in a cloud container, with made-up chats only:

- **Passed:** formatting, clippy, 765 Rust tests, 232 UI tests, lint, 43 end-to-end tests in Chromium, licenses, and clippy for the Linux desktop app.
- **Known failure:** `a_project_folder_that_cannot_be_listed_keeps_its_sessions`, because the container runs as root.
- **Clippy for Windows** passes for the engine, the CLI and their tests. SQLite and the other C code were replaced by stand-ins, so no Windows program was built or run.
- **Speed** (release build): 200 made-up chats, 237 MB with their logs, were scanned for the first time in 4.5 s. With nothing new it took 5 ms, and with one chat changed 29 ms. 100 MB of Claude Code's sessions took 0.5 s, and of Codex's 1.2 s. Home's data: 16 ms. A hook's own time, measured with Claude Code's: 2.8 ms at p95.
- **Size:** the Linux CLI is 14.1 MB of 15.
- **A fresh review** found seven problems, all fixed, six of them with tests. The seventh, a busy chat copied again for every call, has none.

Not checked: the tests on Windows and macOS, memory with the window open, `cargo deny` (not installed here), the Windows desktop app, and anything in a real Antigravity. Opening a pull request would run GitHub's checks on all three systems.

## For STATUS.md

> **M9, Antigravity support in the engine** (2027-01-01, branch `claude/m9-antigravity`, not merged). Grace reads the chats of Antigravity's app, CLI and IDE from a private copy of their database, with the log as the fallback. She says that a rule arrived only when its words are in the last request Antigravity kept, and "not on record" for anything before. Broken rules, Where you left off and Continue in… work with it. Its hooks and Grace's server there are off until a yes, and not tried in the real app. Next: the seven checks in `docs/plans/m9-antigravity.md`, on Windows. Open: how rules look when they arrive, and what a compaction in an ordinary long chat looks like.
>
> Correct the discovery table: `~/.gemini/antigravity/` is the app's folder, not the IDE's, which is `antigravity-ide/`.

## For the changelog

> - Grace can read Antigravity's chats, from its app, CLI and IDE. She's off for it until you say yes.
> - She checks whether your rules reached Antigravity. It keeps only its last request, so for earlier turns she says "Couldn't check".
> - You can carry on from Antigravity in another AI, and the other way round.
> - Experimental, not tried in the real app: blocks in Antigravity, and letting it ask Grace.
