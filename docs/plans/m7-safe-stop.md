# M7: Safe stop and retry, the engine core

*Started 2027-01-01 at the maintainer's request. Spec §8.8. This is the engine only: nothing here is connected to a hook, a screen, a command or an MCP tool yet.*

**The rule above all others:** uncommitted work is never lost without an explicit yes.

## What gets built

Everything is in `crates/grace-core/src/checkpoints.rs`, with its tests in `crates/grace-core/tests/checkpoints.rs`.

- [x] `make`, `list`, `prune`: make a checkpoint, list them, remove old ones
- [x] `preview`: what going back would change
- [x] `restore`: go back to what the preview showed
- [x] `due`: whether now is the time for a checkpoint
- [x] `brief`: what the AI reads after going back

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
- **When a checkpoint is due:** a session starts (not after a compaction, where the same work goes on), or a command is about to run that can take away or replace files: `rm`, `mv`, `git reset`, `git checkout`, `sed -i`, `Remove-Item` and the like. Grace looks for these words anywhere in the command, so she sometimes makes one too many. She doesn't count `>` or a script that deletes files itself.
- **A file that git ignores by now, but that the checkpoint holds,** goes into the undo checkpoint, since going back overwrites it. It's the only way an ignored file gets into one.

## How work could still be lost

- **What was never in a checkpoint.** Going back leaves it alone, but can't bring it back either: ignored files, `.env` and keys, files over 100 MB, changes inside submodules, and what happened between two checkpoints.
- **A program that keeps writing to a file it has open** while Grace goes back, such as a log. What it writes after Grace checked the file is lost.
- **After 30 days,** the undo checkpoint goes, if `prune` runs. Deleting the repository's `.git` folder takes all of them.
- **A power cut while going back** leaves some files missing from the project. They're in the undo checkpoint and in `.git/grace/going-back`. Nothing tells the person yet (`cut_off` finds them; see below), and going back again works after 10 minutes.
- **Not the contents, but what's around them:** for a file that appears again, who may read it goes back to the system's default. Times, extra attributes and empty folders aren't kept. `git add -N` comes back as an empty staged file.

## Good to know

- Files that hold a secret under an ordinary name are in checkpoints, in the project's own `.git` folder. `.env.example` is left out too, because of its name.
- If a `.env` was committed, it's in that commit, which is the checkpoint's parent. The checkpoint itself doesn't have it.
- `git push` doesn't send checkpoints. `git push --mirror` does, and `git log --all` and some git apps show them.
- Measured on Linux with 10,000 small text files with Windows line endings: 1.3 s for the first checkpoint, 0.5 s when nothing changed, 1.1 s to go back with 1,000 files changed. That's far over the hook's 30 ms.

## Left to connect

| Part | What it must do |
|---|---|
| Hook | Ask `due` at session start and before each tool call. Call `make` from a separate process at session start, since it takes longer than the hook may. Before a risky command it has to finish first: decide how long the person waits, and let the command run if it fails. The hook covers only projects with a block today, so its settings must cover the command tools where Safe stop is on. |
| Opt-in | A switch per project on Connections, with the change shown first and Undo, as for the brief. |
| `prune` | Run it after a scan, or when the app starts. |
| `cut_off` | Look when a project opens. If there's something, say so, with "Bring it back" as the one action: the newest checkpoint from before going back. |
| API | `GET` the checkpoints and a preview, `POST` a restore with `id`, `seen` and `yes`, all behind the token. Turn each `Stop` into its own answer: for `Changed`, show the new preview. |
| Screens | "Safe stop" on the project page: the preview in plain words (changes, appears, goes, left alone, commits that stay), one button to go back, then Undo. Tell the person to stop the AI first. Words in `strings`. |
| MCP `safe_stop` | Make a checkpoint (`Asked`), tell the AI to stop, and notify the person. **It mustn't go back on its own:** the yes is the person's. Change the stub's text and description in `mcp.rs`. |
| Brief | After a restore, hand `brief` to the AI on the next prompt (a `UserPromptSubmit` hook, or the brief on start for a new chat), once. |
| CLI | `grace checkpoints`, `grace safe-stop [--to ID]`, which shows the preview and stops unless `--yes` is there. |
| Database | Nothing is needed: git holds it all. The `checkpoints` table in spec §7.5 can go, unless the timeline wants one. |
| AGENTS.md | If going back changed Grace's block there, offer to write it again from `keep.toml`, which stays. |

## What the shared documents should say

- **STATUS:** M7's Safe stop engine is built on its branch and isn't connected. Next is the table above. Open: how long a risky command may wait for its checkpoint, and whether 50 checkpoints, 30 days and 100 MB are right.
- **Spec §8.8:** the hook makes checkpoints; only the person goes back, after a preview. The branch never moves. Name what a checkpoint leaves out, and the limits.
- **Spec §7.5:** no `checkpoints` table.
- **ARCHITECTURE:** `checkpoints.rs` holds Safe stop: one commit for each checkpoint under `refs/grace/checkpoints`, git's filters and hooks off, files moved and never overwritten.
- **DESIGN:** words for the preview and for each `Stop`. Their text in `checkpoints.rs` is a first draft.
- **CHANGELOG:** nothing until it's connected.

## To test on Windows

The Windows code compiles and passes clippy from Linux, but nothing has run there. CI runs these tests on Windows and macOS once there's a pull request. By hand:

- a file open in Word or Excel, or locked by a virus scanner, while going back: everything should be put back;
- paths over 260 letters, a project on a network share, and one in OneDrive;
- `core.autocrlf=true`, the usual setting there, with files of both kinds;
- a file renamed from `readme.md` to `README.md`;
- a worktree on another drive than the repository;
- files marked read-only;
- how long the first checkpoint of a big project takes, with the virus scanner on;
- no console window flashing up.
