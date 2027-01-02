# Updating from Grace 0.3.0

Checked on 2027-01-02 on Linux, with data that the real 0.3.0 made for two made-up projects. No problem was found, so nothing in Grace changed: this branch adds only the tests and their data.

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

## Tests

- `crates/grace-core/tests/update.rs`: nothing lost, every undo, an update stopped in its last step, and an older Grace with newer data. It doesn't count on how many database steps there are, and passes on `claude/join-screens-m8-m9` (`a110e2b`) as well. The large database and the kills were tried on both too, with the same results.
- `crates/grace-cli/tests/update.rs`: 0.3.0's hook entries with today's program.
- `tests/fixtures/grace-0.3.0/`: the data, and `make.mjs`, which makes it with the real 0.3.0.

## Not checked

- On Windows or macOS. The tests are written for them, and clippy for Windows passes, but nobody has run them there.
- The desktop app itself, and the installer over an installed 0.3.0. The engine underneath is the same.
- The maintainer's own data. Copy `~/.grace` before the first update, to be sure.

## For STATUS.md

> Updating from 0.3.0 was checked on 2027-01-02 with data that 0.3.0 itself made: nothing is lost, every change can be undone, its hooks keep working, and an update that's cut off leaves the data as it was. Tests check it from now on (`docs/plans/update-from-0-3-0.md`). Left: the installer over 0.3.0 on Windows.
