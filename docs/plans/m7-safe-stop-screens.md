# M7: Safe stop's screens

*Built 2027-01-01, on top of the engine (`m7-safe-stop.md`). Built without waiting for an OK, so the choices below are the maintainer's to change.*

## What was built

- [x] **A Safe stop tab** on the project page: the switch with its preview and Undo, what's left to do in Codex (Trust, three entries), **Make a checkpoint now**, the list, and what a checkpoint leaves out
- [x] **Going back,** a page of its own: what would change in plain words, then **Go back**, then **Undo**
- [x] **What needs the person,** at the top of the tab: a restore that was cut off, an AI's request, missed checkpoints
- [x] **Grace's block in `AGENTS.md`:** when going back took the latest rules out of it, an offer to write them again, with the change shown first and Undo
- [x] **The AI's request elsewhere:** one desktop notification, and a line on Home that leads to the tab

Files: `ui/src/routes/SafeStop.tsx`, `SafeStopBack.tsx`, `ui/src/components/SafeStopHooks.tsx`, `SafeStopNotices.tsx`, `AgentsAgain.tsx`, `ui/src/lib/safeStop.ts`, the `safeStop` block in `en.ts`, and `ui/e2e/safe-stop.spec.ts`. In the engine: `waiting` and `untold` in `safe_stop.rs`, and `NeedsALook::SafeStop`.

## Choices

- **A tab, not a button everywhere.** Safe stop belongs to one project, so it's the fourth tab there.
- **Undo opens its own preview first.** It's one more click, but files may have changed since, and nobody is surprised.
- **Grace asks the person to stop the AI first.** She can't stop it herself. If files change meanwhile, she changes nothing and shows the new preview.
- **Files that go away are listed first,** since those are what people would miss.
- **The AI's own words are in quotes,** after "Claude Code says". Its request leads to the newest checkpoint from before it asked, never straight to going back.
- **One notification for each request,** and only the newest when one project has several. Clicking it opens nothing, as with the others, so Home names the project too. If the system doesn't show it, it doesn't come again.
- **Missed checkpoints can't be dismissed.** They go by themselves after 7 days.
- **Eight checkpoints are shown,** then "Show all".
- **A restore that was cut off shows only on the project's tab.** On Home it would mean asking git about every project each time Home opens.
- **Git is needed.** In a folder without it, the tab says why instead of showing a switch that can't work. Grace doesn't offer to make a repository.

## Not tested

- On Windows and macOS: only Linux was at hand. The engine's lint ran for Windows too.
- The desktop notification on a real desktop. Its text and that it comes once are tested; the app that shows it was only compiled and linted.
- Trust in a real Codex: the states come from the same code as for blocks, and are tested with sample settings.
- A screen reader. Names, roles, focus and contrast are checked by tests.

Worth trying by hand on Windows: turn it on, let Claude Code delete a file, go back, Undo, with the project open in an editor.

## For the shared documents

- **STATUS:** Safe stop's screens are built. Left: the list under "Not tested", and the choices above.
- **CHANGELOG:** "Safe stop: keep a way back in a project. Grace keeps a copy of your files when an AI session starts and before a risky command, shows what would change, and brings them back with Undo."
- **DESIGN §6, "Still to be drawn":** take Safe stop out. Add: "**Safe stop** (a tab in each project): what needs you comes first, then the switch, the checkpoints, and always what those leave out. Going back is a page of its own: what would change, *Stop the AI in this project first*, **Go back**, then **Undo**."
- **DESIGN, notifications:** add "From M7, one for each time an AI asks for Safe stop: 'Claude Code asks you for Safe stop'."
- **ARCHITECTURE:** `~/.grace/safe-stop/told` holds the time of the newest request that was notified. Home's `needs_a_look` has a `safe_stop` kind, which the API adds, since it isn't in the database.
