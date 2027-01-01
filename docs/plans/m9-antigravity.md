# Grace M9: Antigravity support, in the engine

> The maintainer approved this build on 2027-01-01. It was built by a scheduled session with nobody watching, so the choices below are mine, for the maintainer to change. The format is in [`m9-antigravity-format.md`](m9-antigravity-format.md), called "the report" here.

**Goal:** Grace reads Antigravity's chats like Claude Code's and Codex's, says which rules are proven to have arrived, finds broken ones, and carries work on from there.

**Shape:** the same as Codex's reader: `adapters/antigravity/` turns chats into Grace's events, `evidence.rs` reads full text back, `manifest/antigravity.rs` and `verdict/antigravity.rs` judge delivery and breaks.

## Tasks

- [ ] 1. Find the chats, in every product folder; correct `discover.rs`.
- [ ] 2. Read them: a small protobuf reader, a safe copy of the database, the log as the fallback.
- [ ] 3. Put them into Grace: project, times, model, requests, answers, calls, results, tasks. Helpers, forks and the voice agent kept apart.
- [ ] 4. Rules: arrived, or not on record.
- [ ] 5. Broken rules, "Where I left off", "Continue in…".
- [ ] 6. Hooks and Grace's MCP server: off, shown, backed up, undoable, "not tried in the real app".
- [ ] 7. The command line, the API, and names in the UI's lists.
- [ ] 8. Checks, the speed of a large scan, and the documents.

## Choices

- **A chat is read whole each time it changes.** Antigravity changes steps it has already written, so reading on from the end would miss that.
- **Grace reads a copy.** Even a read-only look at a database in use can write beside it, so she copies the `.db` and its `-wal` to a private temporary folder, reads that and deletes it.
- **A finding cites Antigravity's own step number,** counted from 0 as in its files, where the other tools have a line.
- **Helper chats are left out,** as Codex's are.
- **No database migration is needed.**
