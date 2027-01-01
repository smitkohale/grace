# M7: Safe stop and retry, the engine core

*Started 2027-01-01 at the maintainer's request. Spec §8.8. This is the engine only: nothing here is connected to a hook, a screen, a command or an MCP tool yet.*

**The rule above all others:** uncommitted work is never lost without an explicit yes.

## What gets built

Everything is in `crates/grace-core/src/checkpoints.rs`, with its tests in `crates/grace-core/tests/checkpoints.rs`.

- [ ] `make`, `list`, `prune`: make a checkpoint, list them, remove old ones
- [ ] `preview`: what going back would change
- [ ] `restore`: go back to what the preview showed
- [ ] `due`: whether now is the time for a checkpoint
- [ ] `brief`: what the AI reads after going back

## How it works

**A checkpoint is one git commit** that no branch leads to, under `refs/grace/checkpoints/<which folder>/<time>-<random>`. It holds:

| Part | What |
|---|---|
| `files/` | the files on disk, tracked and untracked, byte for byte |
| `index/` | what was staged |
| `ignored` | the names of what git ignores, left out of the checkpoint |
| the message | when, why, the branch, and what was skipped and why |

Its parent is the commit the person was on, so that stays too, even if an AI resets the branch.

Git stores the files with its filters off. So line endings come back exactly as they were, and no program named in a repository's settings ever runs. Grace uses a temporary index and never the person's own.

**Going back** takes these steps. Nothing in the project changes before step 5.

1. Look at the folder again. If it's not what the preview showed, stop.
2. Without a yes, stop.
3. Make a checkpoint of how it is now. That's the undo.
4. Write the checkpoint's files to a work folder, and check them.
5. Move the files that change or go into the work folder, then check that they are what step 3 kept. An edit made in between shows up here, and everything goes back.
6. Move the new files into place. This never overwrites a file.
7. Set what's staged, in one git command that either happens or doesn't.

If a step fails, everything is moved back. If even that fails, the message names the undo checkpoint and the work folder.

## Choices made

- **Every change needs a yes,** not only a change to uncommitted work. Telling the two apart depends on git's idea of "unchanged", which line endings and flags can fool.
- **The branch never moves.** Commits made since the checkpoint stay. The files go back, so git then shows the difference as uncommitted.
- **Only the project's folder.** In a bigger repository, files outside the folder are neither kept nor changed.
- **Going back stops** on another branch than the checkpoint's, during a merge, rebase, cherry-pick or revert, with unsolved conflicts, in a sparse checkout, and when something Grace doesn't keep is in the way.
- **A checkpoint made during a merge or rebase** brings back the files, and leaves what's staged alone.
- **What isn't in a checkpoint is never touched by going back either:** ignored files, credential files, other repositories inside the project (submodules too), files over 100 MB, files that can't be read, names that aren't Unicode, and on Windows, links.
- **Credential files** are those in `paths::is_credential_file`, and also private keys and the logins of common tools (`.npmrc`, `.netrc`, `id_rsa`, `*.pem` and so on), by name. Grace doesn't open them.
- **`.grace/` stays as it is.** Rules are the person's. One they added because of what the AI did shouldn't vanish when they go back.
- **Limits:** the newest 50 checkpoints for each folder. The ones made before going back are kept for 30 days and aren't counted, since they can hold the only copy of someone's work.
- **Nothing changed, nothing new:** if the newest checkpoint holds the same, `make` returns that one.
