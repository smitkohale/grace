# Grace M9 (Scoreboard, the screen) Implementation Plan

> Started on 2027-01-01. The managing session passed on the maintainer's word of that day ("ok put all sessions to work"), so it's built without waiting. The engine, the API and what the screen needs are in `docs/plans/m9-scoreboard.md`. Every choice here can be changed later.

**Goal:** see how your AIs kept your rules, as counts you can follow back to the sessions, without a ranking.

## Choices

1. **No entry of its own in the sidebar.** It's a page of Suggest an AI, whose entry stays marked while you're on it, as hand-offs do under Projects. Why: it's looked at now and then, mostly when choosing an AI; the sidebar already has six entries and wraps to several lines on narrow windows; and other screens are being added at the same time. To give it one: a `NavLink` in `AppShell.tsx` and a word in `en.ts`.
2. **Two ways in from Suggest an AI:** a line under the heading, there before anything is asked, and a link under each "From your projects" that has numbers.
3. **The period and project are in the address** (`#/scoreboard/90/3`), so Back from a session returns to the same view.
4. **A card for each AI, most used first.** The page says that this order isn't a ranking. No colours, medals or sorting for how well one did, and no percentages.
5. **Each measure:** the count people know ("212 of 220"), and below it the count that AIs are compared by ("Every rule arrived in 38 of 40 sessions"). With too little, "Not enough yet" and what it takes.
6. **Every measure opens its sessions.** What went wrong comes first, 20 at a time, and it's only drawn when opened. Each leads to the line in the session, or to the hand-off's page. A session that's gone is named, without a link.
7. **Side by side:** tools are shown, models and versions are folded. A difference is worded as what happened ("Every rule arrived more often with Codex"), only when the engine says luck can't explain it. Otherwise "No clear difference. It could be chance."
8. **One hint at a time** when there's nothing to count: no rules yet, or no check watching, each with a link to where to change it.
9. **"How this is counted"** is at the end, folded, in the words of `en.ts`. The engine's own `method` stays for the CLI.
10. **Its data is refreshed by a scan** because its query key starts with `sessions`, which every scan refreshes. That needs no change in the shared `useScan.ts`.

## States

Reading the first sessions · loading · no sessions in the period · sessions but no rules · rules but no check · too little · all there · a project that's gone · couldn't load · the last check failed (`ScanProblem`, and then an empty page doesn't claim there's nothing).

## Files

New: `ui/src/routes/Scoreboard.tsx` and its test, `ui/src/lib/scoreboard.ts` (types), `ui/e2e/scoreboard.spec.ts`. Small additions: `App.tsx` (one route), `AppShell.tsx` (`also` on one entry), `api.ts` (one call), `en.ts` (one block), `Suggest.tsx` (two links), `playwright.config.ts` (one project).

## Tasks

- [x] The plan
- [x] The screen with its tests
- [x] The links from Suggest an AI
- [x] End to end, with contrast, 480 and 320 px, keyboard and screen reader names, light and dark
- [x] Screenshots looked at, and all checks run

## What was checked

- **Unit:** every state above, the counts, folds, links and their targets, long lists, the address, and that a difference is named only when the engine names one.
- **End to end:** five real sessions that broke R1, from Suggest an AI to the line in the session and back, by keyboard. Then the whole screen with two AIs from a made-up answer: contrast in light and dark, 480 and 320 px, a name of its own for each fold, and no percent sign anywhere. The full run of every spec passes in Chromium.
- **Looked at:** light, dark, 320 px, empty, and Suggest an AI.
- **Not checked:** the desktop window itself (no WebKitGTK on the build machine; nothing in `app/` changed), Edge, a real screen reader, and two real AIs side by side with enough sessions: that part is from the made-up answer.
- **When joining:** the sidebar's `also` takes one address. If another screen wants to sit under Suggest an AI too, it needs a list.

## For the shared documents

- **STATUS:** M9's Scoreboard has its screen on `claude/m9-scoreboard` (this plan). Next: joining it with M6 to M8, with the maintainer's yes. Open choices: a place of its own in the sidebar; whether "Side by side" should name a difference at all.
- **DESIGN §3, after Suggest an AI:** "**Scoreboard.** A page of Suggest an AI, reached from there. A period and a project to choose, both kept in the address. A card for each AI, the one used most first, and a line that says this isn't a ranking. Three counts with their totals, each with the count that AIs are compared by, or "Not enough yet" and what it takes. Each opens its sessions, what went wrong first, and each of those opens the session at its line. Models and versions are folded under their AI. Side by side names a difference only when luck is an unlikely reason; otherwise "No clear difference. It could be chance." No percentages, and no colour for who did well. How this is counted is at the end."
- **ARCHITECTURE:** nothing beyond the engine's text in `m9-scoreboard.md`.
- **CHANGELOG, Added:** the Scoreboard, under Suggest an AI: how well each AI kept your rules, with the sessions behind every number.
