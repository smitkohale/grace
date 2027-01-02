# Updating from Grace 0.3.0

Checked on 2027-01-02, with data that the real 0.3.0 made for two made-up projects: first the data alone, on Linux, and then the real installers on Windows, macOS and Linux. The data had no problem. The installers had two, and both are fixed ("With the real installers").

0.3.0 reads only Claude Code and has no hand-offs, so its data can't hold other tools or a hand-off. Everything else it can keep is in there: rules, decisions, checks, blocks, the note at a session's start, settings, 14 changes (one undone), tasks, a fixed problem and an open one.

| Question | Answer |
|---|---|
| Is anything lost? | No. Everything 0.3.0 said about projects, sessions, rules, tasks, problems, changes and settings is the same right after the update, and after the first scan. |
| Can old changes be undone? | Yes, all of them, also in two files that the person had edited since. Their edits stay. |
| Do its hooks keep working? | Yes, with 0.3.0's program and with the new one. An update changes no file in a project. |
| What if the update is cut off? | It happens all at once or not at all. Killed at 10, 40 and 80% of the way, the database was whole and still 0.3.0's, 0.3.0 could open it, and the next start finished the update. |
| What if several start at once? | Three did, and all of them worked. |
| How long does it take? | A made-up database of 455 MB with 1.5 million events: about 4 s, with 15 MB of memory, and it grows to 525 MB. After that a start takes no time. Reading 166 MB of sessions again, once after the update: 5 to 6 s, in the background. |
| What if someone goes back? | 0.3.0 opens nothing and writes nothing. It says: "this database was made by a newer version of Grace (schema 13, this version knows 8); update Grace to read it", and "Your data is safe." Its hooks go on refusing, since they don't need the database. Updating again brings everything back. |

Going back means doing without Grace's window until the next update. Whoever wants to go back for good needs a copy of `~/.grace` from before the update: the update doesn't make one.

## With the real installers

GitHub's computers install the public 0.3.0, use it as that made-up person, and install the new version over it (`scripts/try-app/`).

| | Windows | Mac | Linux |
|---|---|---|---|
| How | The new installer, with what it offers: it closes Grace and takes the old version off first | The app from the new `.dmg`, in the old one's place | `apt install` of the new `.deb` |
| She starts with her window, and stays | Yes | Yes | Yes |
| What she said before the update is the same, right after and after reading every chat again | Yes | Yes | Yes |
| Files in the projects | Unchanged | Unchanged | Unchanged |
| The blocks refuse through 0.3.0's hooks | Yes, in Git Bash | Yes | Yes |
| The copy of Grace that the hooks run | The new one, seconds after she starts | The same | The same |

Two problems, both fixed for the versions after this one:

- **Linux:** 0.3.0's package is called `grace`, like a tool for charts that Ubuntu and Debian have, with a higher version number. Any system update puts that one in Grace's place. The data stays, but Grace is gone. The new package is called `grace-app`, and takes the old one off. So 0.3.0's users on Linux are safe from it once they update.
- **Windows:** closing 0.3.0 takes 30 seconds when she's in the tray, because she doesn't end when Windows asks. The installer waits with no sign of life. That's 0.3.0's own doing, so this one update stays slow. The new version ends at once.

On Linux, quit 0.3.0 before the update. Otherwise the old one keeps running, and opening Grace only brings her back.

## Tests

- `crates/grace-core/tests/update.rs`: nothing lost, every undo, an update stopped in its last step, and an older Grace with newer data. It doesn't count on how many database steps there are, and passes on `claude/join-screens-m8-m9` (`a110e2b`) as well. The large database and the kills were tried on both too, with the same results.
- `crates/grace-cli/tests/update.rs`: 0.3.0's hook entries with today's program.
- `tests/fixtures/grace-0.3.0/`: the data, and `make.mjs`, which makes it with the real 0.3.0.

## Not checked

- Codex's blocks through 0.3.0's hooks: 0.3.0 doesn't know Codex. Switched on after the update, they refuse.
- A Mac with an Apple chip, and Windows 11 itself: GitHub's computers have an Intel chip and Windows Server 2025.
- What macOS and Windows ask about a file that was downloaded.
- The maintainer's own data. Copy `~/.grace` before the first update, to be sure.

## For STATUS.md

> Updating from 0.3.0 was checked on 2027-01-02 with data that 0.3.0 itself made: nothing is lost, every change can be undone, its hooks keep working, and an update that's cut off leaves the data as it was. Tests check it from now on (`docs/plans/update-from-0-3-0.md`). The real installers were tried over 0.3.0 on all three systems.
