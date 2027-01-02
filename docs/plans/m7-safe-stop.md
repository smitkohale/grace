# M7: Safe stop and retry, without the screens

*Started 2027-01-01 at the maintainer's request. Spec §8.8. The engine came first, then the switch, the hooks, the API, the commands and the MCP tool. There are no screens yet.*

**The rule above all others:** uncommitted work is never lost without an explicit yes.

## What gets built

The engine is `crates/grace-core/src/checkpoints.rs`. What connects it is in `safe_stop.rs`, `safe_stop/settings.rs` and `api/safe_stop.rs` beside it, and in `crates/grace-cli/src/safe_stop.rs`. Each has its own tests.

- [x] `make`, `list`, `prune`: make a checkpoint, list them, remove old ones
- [x] `preview`: what going back would change
- [x] `restore`: go back to what the preview showed
- [x] `due`: whether now is the time for a checkpoint
- [x] `brief`: what the AI reads after going back
- [x] A second review for ways to lose work, with a test for each fix
- [x] The switch per project, off by default, shown first, with Undo
- [x] The hooks: at session start, before a risky command, and with the next prompt after going back
- [x] Cleanup of old checkpoints, and finding a restore that was cut off
- [x] The API, `grace safe-stop`, `grace checkpoints`, and the MCP tool `safe_stop`
- [ ] The screens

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
- **What isn't in a checkpoint is never touched by going back either:** ignored files, credential files, other repositories inside the project (submodules too), files over 100 MB, files that can't be read, names that aren't Unicode or that git refuses, and on Windows, links.
- **Credential files** are those in `paths::is_credential_file`, and also private keys and the logins of common tools (`.npmrc`, `.netrc`, `id_rsa`, `*.pem`, `*.env`, `*.tfvars`, `secrets.yaml`, Docker's and Kubernetes' settings and so on), by name (`paths::holds_a_login`). Grace doesn't open them.
- **`.grace/` stays as it is.** So does any `.claude/settings.local.json`, which holds Grace's hooks. Rules are the person's. One they added because of what the AI did shouldn't vanish when they go back.
- **Limits:** the newest 50 checkpoints for each folder, and every one from the last 7 days. The ones made before going back are kept for 30 days and aren't counted, since they can hold the only copy of someone's work.
- **Nothing changed, nothing new:** if the newest checkpoint holds the same, `make` returns that one.
- **When a checkpoint is due:** a session starts (not after a compaction, where the same work goes on), or a command is about to run that can take away or replace files: `rm`, `mv`, `git reset`, `git checkout`, `sed -i`, `Remove-Item` and the like. Grace looks for these words anywhere in the command, so she sometimes makes one too many. Since the review, copying over files, unpacking archives and `>` into a file count too. A script that deletes files itself doesn't.
- **A file that git ignores by now, but that the checkpoint holds,** goes into the undo checkpoint, since going back overwrites it. It's the only way an ignored file gets into one.
- **One going back at a time.** A lock that the system lets go of when Grace ends keeps two apart. It needs Rust 1.89, so `rust-version` went up from 1.88.
- **If the undo checkpoint can't give the same bytes back,** the originals stay in a folder, and the answer names it (`kept`).

## How work could still be lost

- **What was never in a checkpoint.** Going back leaves it alone, but can't bring it back either: ignored files, `.env` and keys, files over 100 MB, changes inside submodules, and what happened between two checkpoints.
- **A program that keeps writing to a file it has open** while Grace goes back, such as a log. What it writes after Grace checked the file is lost.
- **After 30 days,** the undo checkpoint goes, if `prune` runs. Deleting the repository's `.git` folder takes all of them.
- **A power cut while going back** leaves some files missing from the project. They're in the undo checkpoint and in `.git/grace/going-back`. Safe stop's state names both, and `grace safe-stop` shows them. The app shows it once there are screens.
- **A command that doesn't wait.** After 2 seconds without a checkpoint, a risky command runs anyway, and Grace writes down that there's none. With tens of thousands of changed files that can still happen ("How fast it is").
- **The first second of a session.** That checkpoint is made in the background, so a very quick AI can change a file before it's in.
- **`git stash drop` and `git stash clear`** lose the stashes. A checkpoint holds files, not stashes.
- **A worktree that was removed.** Its checkpoints stay for a while, but only git can show them.
- **Not the contents, but what's around them:** for a file that appears again, who may read it goes back to the system's default. Times, extra attributes and empty folders aren't kept. `git add -N` comes back as an empty staged file.

- **A clock that is wrong by weeks.** Checkpoints go by their time. If it's far ahead while `prune` runs, old ones go too early; if it was ahead once, later ones carry that date.

## Found in the review of the joined parts (2027-01-01), and fixed

Each has a test in `checkpoints.rs` or `safe_stop.rs`, except the syncing, which was only checked to work.

- Git leaves a file called `git~1`, `.git.` and the like out of a tree with only a warning. Going back then deleted it, and the undo didn't have it. Such files are named now and left alone.
- Nothing was synced to the disk before the originals went. Going back now syncs the undo checkpoint and the files first. Windows can't sync what git had stored earlier.
- One checkpoint that a power cut damaged hid all the others. Now only that one is missing, and its name goes after 7 days.
- A folder whose only file changed was made again, with looser rights.
- Files in a folder that can be listed but not entered, and files that differ from another only in capitals in a repository copied from Windows, were left out without a word.
- Going back lost git's `skip-worktree` and `assume-unchanged` marks.
- Going back to another checkpoint hid that an earlier one had been cut off.
- On Windows and most Macs, undoing going back didn't bring back the capitals in a renamed file's name.
- The lock could stay held for a moment after she was done, while another thread was starting a program. The next going back was then told that she was busy.

## Good to know

- Files that hold a secret under an ordinary name are in checkpoints, in the project's own `.git` folder. `.env.example` is left out too, because of its name.
- If a `.env` was committed, it's in that commit, which is the checkpoint's parent. The checkpoint itself doesn't have it.
- `git push` doesn't send checkpoints. `git push --mirror` does, and Grace says so where Safe stop is turned on, and `git log --all` and some git apps show them.
- How long a checkpoint takes is under "How fast it is".

## How it's connected

**The switch** is a list of folders in `~/.grace/safe-stop-projects.txt`, plus three hook entries of their own in each AI's settings. They're apart from Grace's other hooks, so nothing gets slower where Safe stop is off.

| Hook | What it does |
|---|---|
| Session start | Makes a checkpoint and removes old ones, in the background (`"async": true`). Not after a compaction. |
| Before a command | If the command is risky, makes a checkpoint first. |
| With a prompt | Hands over what happened after going back, once. |

Every one of them exits with 0 and never refuses anything.

**Choices made:**

- **Two seconds,** counted from the moment the hook's program starts. Then Grace stops git, lets the command go, and writes a note. The note says why, which session and which call, never the command. Notes are in `~/.grace/safe-stop/log-YYYY-MM.jsonl`, this month's and the last one's.
- **The first checkpoint is made when Safe stop is turned on.** It's the slowest, so better then than before a command.
- **Turning it off keeps the checkpoints.**
- **Codex has one list of hooks for all projects.** Its entries stay while any project needs them. So while Safe stop is on somewhere, Codex starts Grace's hook in every project, which then leaves at once. Codex also asks for Trust for each of the three.
- **A worktree or repository inside the project** gets its own checkpoints when an AI works in it.
- **The AI can only ask.** `safe_stop` makes a checkpoint, notes why, and tells the AI to stop and wait. Where Safe stop is off it only says so.
- **Going back in the terminal has no `--yes`.** It takes a typed yes at a real terminal, so an AI's shell is refused. This is a guard rail and not a wall: a program that runs as the person could imitate a terminal. Even then, the undo checkpoint is made first.
- **The message to the AI** goes to the first prompt in the project within 7 days, in either AI. Going back and undoing it before then sends nothing. When Safe stop is off, the answer says that the AI won't hear of it.
- **Cleanup** runs at session start and whenever the project's Safe stop state is read.
- **The uninstaller** (`grace hook remove --all`) takes these hooks out too.
- **No database migration** was needed.

Measured on Linux, start to exit: 3.7 ms at p95 where there's nothing to do, with Safe stop on or off. The other hook is at 6.5 ms. The limit is 30 ms.

## How fast it is

*Added 2027-01-02. On the maintainer's Windows laptop, with the virus scanner on and 20,000 small files, every risky command went ahead without its checkpoint, also when nothing had changed.*

**What Grace does now:**

- **She remembers the files.** `.git/grace/known-<which folder>` has each file's size, times and hash from her last look. Before a command, she reads only the files that differ. Everywhere else she reads every file: when a session starts, when someone asks for a checkpoint, for a preview, and when going back.
- **When the list isn't trusted:** it's missing or damaged, the clock is behind the time of the last look, or `refs/grace/known/<which folder>` isn't the commit that the list names. That commit holds every file in the list, so git can't clean one of them up.
- **A file that changed less than 2 seconds before a look** isn't remembered. It could change again and keep its time. This is stricter than git.
- **Only what git doesn't have gets stored.** More than 100 new files go in as one pack, through `git fast-import`, with the bytes unchanged. Files over 1 MB go in one by one.
- **Time that ran out isn't lost.** Git finishes the pack with what it has, and the next checkpoint goes on from there.
- **After a miss,** the app gets to know the files in the background. It makes no checkpoint, since the command was running. Without the app, the next session's first checkpoint does it. The hook starts no program for this: on Windows, the AI could then wait for that program to end.
- **When a session starts,** git is asked for every file, so one that a power cut left empty is named then. Before a command, only the new ones are checked.

**What can still be missed before a command,** until the next session starts or someone makes a checkpoint. Going back isn't touched by this, since it reads every file:

- On Windows, a change that keeps both the size and the time of a file, as some tools for copying and unpacking can. Linux and macOS also keep a time that nobody can set, so it's seen there.
- On Windows, in a project with more than 2,000 files, what a program wrote to a file that it still has open, such as a log or a database. Windows shows the new size and time in a folder's listing only once the file is closed. Asking for each file would show it, but takes 1.7 s for 20,000.
- What a program changed through memory (`mmap`), until the system writes down the time.
- A project on a network drive with its repository elsewhere, when the two clocks differ and a file changes twice within a moment.
- An object that gets damaged in `.git` after the session started.

**Measured on Linux** (4 cores, 20,000 files of 2 KB, release build, `checkpoint_speed.rs`):

| | Before | Now |
|---|---|---|
| First checkpoint | 4.7 s | 3.7 s |
| When a session starts | 2.0 s | 1.0 s |
| Before a command, nothing changed | 1.8 s | 0.2 s |
| Before a command, one file changed | 2.0 s | 0.4 s |
| Before a command, 1,000 new files | 2.2 s | 0.6 s |

On Windows it isn't measured yet. CI checks there that one changed file takes less than a second. Before the change, the laptop took 82 s for the first checkpoint.

## What the screens need

| Part | What it must do |
|---|---|
| State | `GET /api/projects/{id}/safe-stop`: `on`, `unavailable` (why it can't work), `runs` for each AI, `checkpoints`, `cut_off`, `asked`, `missed`. Ask when the project opens. |
| Switch | `GET …/safe-stop/preview?on=`, then `POST …/safe-stop` with `on` and `files` (the optional ones that were ticked), like the brief's switch. `problem` says why the first checkpoint failed. For Codex in `waiting`, show how to press Trust. |
| Make one now | `POST …/checkpoints`. |
| Go back | `GET …/checkpoints/{id}` for the preview, then `POST …/checkpoints/{id}/restore` with its `seen` and `yes: true`. Tell the person to stop the AI first. |
| Preview in words | `files` (changes, appears, goes), `staged`, `files_only`, `left_alone` with why, `head_moved`, `commits_since` (those stay). |
| After it | Undo is going back to `undo.id`, with its own preview. If there's `kept`, say where the originals are. If there's `problem`, say that the AI wasn't told. |
| Refusals | `{"error", "stop": {"kind", "about"}}`, status 409, or 404 for `gone`. For `changed`, load the preview again and say so. |
| `cut_off` | Say that files may be missing, with "Bring them back" as the one action, which goes back to `bring_back`. Without it, show `folders`. `POST …/safe-stop/settle` clears what checkpoints hold as well. |
| `asked` | The AI's own words, labelled as the AI's, with "Look at the checkpoints" and a way to dismiss (`POST …/safe-stop/dismiss`). A notification on the desktop belongs here. |
| `missed` | "No checkpoint was made", when and why. |
| AGENTS.md | If going back changed Grace's block there, offer to write it again from `keep.toml`, which stays. |

## What the shared documents should say

- **STATUS:** Safe stop works from the terminal, the API and both AIs, and has no screens. Next are the screens, then Windows by hand. Open: whether 2 seconds, 50 checkpoints, 7 and 30 days and 100 MB are right.
- **Spec §8.8:** the hook makes checkpoints; only the person goes back, after a preview. The branch never moves. A risky command waits 2 seconds at most. Name what a checkpoint leaves out, and the limits.
- **Spec §7.5:** no `checkpoints` table. **§7.2:** `grace safe-stop [on|off|back ID]` and `grace checkpoints`.
- **Spec, MCP tools:** `safe_stop` takes `what_happened`, and never goes back.
- **ARCHITECTURE, added 2027-01-02:** `checkpoints/known.rs` is the list of known files, trusted only before a command. The app calls `safe_stop::catch_up` after a miss. CI checks the speed on Windows (`checkpoint_speed.rs`).
- **ARCHITECTURE:** `checkpoints.rs` holds the engine: one commit for each checkpoint under `refs/grace/checkpoints`, git's filters and hooks off, files moved and never overwritten. `safe_stop.rs` connects it. Its hooks run as `grace safe-stop-for AI EVENT`, apart from `grace hook`.
- **DESIGN:** words for the preview and for each `Stop`. Their text in `checkpoints.rs` is a first draft.
- **CHANGELOG:** "Safe stop: keep a project's files as they are before risky commands, and go back", once there are screens.

## Windows

GitHub's Windows computer now runs most of what was to try by hand: `crates/grace-core/tests/safe_stop_files.rs` and `crates/grace-cli/tests/safe_stop_shells.rs`. What's left is in `docs/plans/m7-windows-by-hand.md`, in ten steps.

The tests found two problems in the terminal command, both fixed:

- `grace safe-stop on` named only the first undo, which left the hooks in place. It names every one now.
- When an AI had named the project's folder otherwise than the system does, through a link or with Windows' short names, commands without `--project` went to the project worked on last. So Safe stop was turned on in another project. This touched `grace tasks`, `grace handoff` and the others too.

Known, and not changed: a file marked read-only comes back without that mark on Windows. A git that was stopped can leave `tmp_obj_*` files in `.git/objects` until git cleans up.

**STATUS, Queue item 12** should say: "**Safe stop on Windows:** the ten steps in `docs/plans/m7-windows-by-hand.md` (about 40 minutes; yes)." It replaces the list there.
