# Grace M7: the screens for Memory check and Quick check

> Built 2027-01-01. The planning session passed on the maintainer's "ok put all sessions to work". It also chose the recommended answer to all four questions, so those are **provisional until the maintainer answers them**. The engine and the commands came before: `docs/plans/m7-memory-quick.md`. Safe stop's screen belongs to its own session.

**Goal:** you see when an AI's own notes go against your rules, and take the note out with one press. And you can ask an AI whether it still knows your rules, knowing the cost first.

**Done when** both work from start to end in the app without a terminal, with Undo, by keyboard and screen reader, in light and dark, and down to 320 px wide.

**Spec:** `docs/GRACE_SPEC.md` §4, §8.8, §11; `docs/DESIGN.md` §1, §3, §4, §6. **New dependencies:** none. **New tables:** none.

## Questions for the maintainer

Built with "yes" to all four, provisionally. Where to change each one:

| Question | Where |
|---|---|
| 1. Only sure findings on Home and in notifications | `WORTH_A_LOOK` in `memory_watch.rs`: add `Sureness::Likely` |
| 2. Copy the missed rules | `Remind` in `ui/src/routes/QuickCheck.tsx` |
| 3. Stop, and going on in the background | `Checks` in `api/quick_check.rs`, and `Asking` in `QuickCheck.tsx` |
| 4. An offer on the Rules tab only | `quick_ask::offer`, shown by `QuickCheckOffer.tsx`. `live::check` could tell of it too |

1. **Should Home and notifications show only findings Grace is sure about?**
   - **Recommended: yes.** The "Likely" ones wait on the Rules tab. Home promises "needs a look", and a wrong alarm there costs trust.
2. **When an AI misses a rule, should the main button copy the missed rules, for you to paste into that chat?** The first plan said "pin it". But pinning alone doesn't send a rule again: that also needs Grace's hook, and it only helps after the next compaction.
   - **Recommended: yes.** Pasting helps at once, works in both AIs, and changes no file.
3. **Should a running Quick check have a Stop button, and keep going when you leave the page?** It can take three minutes. This needs a small addition to the engine.
   - **Recommended: yes.** It spends your tokens, so you should be able to stop it, and leaving the page shouldn't lose an answer you paid for.
4. **Should Grace offer a Quick check after a compaction only on the Rules tab, without a notification?**
   - **Recommended: yes.** A compaction isn't a problem by itself, and DESIGN §1 says to notify only when action is needed.

## Memory check

### On the project's Rules tab

Cards above the rules, like "What's left to do". Nothing shows when there's nothing to say.

```
  Your AIs' memories
  +------------------------------------------------------------------+
  | Claude Code's memory says "Use npm."                      [Sure] |
  | R1 says "Use pnpm, never npm."                                   |
  | It says to use what R1 says not to.                              |
  | > Show where it says so                                          |
  | [Take it out]   It's fine                                        |
  +------------------------------------------------------------------+
  > 1 that you said is fine
```

- **Take it out** opens the preview in the card: each file with the lines that go, and the note that Codex may write it again. Then **Take it out** and Cancel. Afterwards: "It's out of Claude Code's memory." with **Undo**. It's also under "Changes to your files" on Connections.
- **If the memory changed in the meantime,** the card shows the new preview and says so. Nothing was changed.
- **claude-mem:** no Take it out. "Grace can't change claude-mem's memory. Delete number 7 there."
- **It's fine** moves the card to the fold below, where **Show it again** brings it back.
- **If it came back:** "You took this out before, and Codex wrote it down again. Tell Codex to forget it."
- **"Likely"** says "Likely" and why, so nobody takes it for a fact.
- **What couldn't be read** is one line under the cards: which memory, and why.

### On Home

One more kind of thing in "needs a look", linked to the Rules tab: "Claude Code's memory goes against R1 in Maple & Moss." Only open ones, by question 1 only the sure ones. Home reads them from the database, not from the memory files, so it stays fast.

### Notification

One for each check that finds something new: "Claude Code's memory goes against R1", or "3 memories go against your rules". The text below names the project, and says to open Grace.

## Quick check

### Where it starts

A line at the top of the Rules tab: **Quick check**, "See whether an AI still knows these rules." If the latest chat was compacted and hasn't been checked since, it says: "Claude Code's chat was compacted 20 minutes ago. Does it still know your rules?"

### Its own page: `/projects/:id/quick-check`

It has a page of its own, like Continue in…, because what gets sent has to be seen in full.

```
  Does Claude Code still know your rules?

  Ask    (o) a copy of "Wire up the build"   ( ) a new chat
  AI     [Claude Code v]
         Your own chat stays as it is.

  About 20,700 tokens: 20,500 for your chat so far, which the AI
  reads again, and 200 for the questions and answers. (...)
  > Show exactly what I'd ask

  [Ask now]   Not now

  Earlier: 1 January, Claude Code knew 3 of 5. It missed R2 and R5.
```

- **While it runs:** Grace's "thinking" pose, "Claude Code is answering. This can take up to three minutes.", and **Stop**.
- **The result:** the summary first ("Claude Code knew 3 of 5 rules. It missed R2 and R5."), then one line for each rule: Right, Wrong, Didn't know or No answer, with an icon and the word. The AI's own words sit under "Model opinion".
- **One next step:**
  - missed in a copy of your chat: **Copy the missed rules**, "Paste them into your chat.";
  - missed in a new chat: **See whether they arrived**, which leads to the cubes on the Rules tab;
  - it looked something up: "This check doesn't count", and **Ask again**, which shows the cost again;
  - all right: nothing to do.
- **The `claude` or `codex` command is missing:** the page says so before anything else, with what to install. Common for people who only have the desktop app. No Ask button then.
- **The cost changed after you saw it:** "Your chat grew, so here's the new cost." Nothing was asked.
- **After a stop or a failure:** what happened, that nothing in your chat changed, and that it may still have used tokens.

Grace's database keeps how a check went, not the AI's words. So Earlier shows only counts and rule IDs.

## What the engine got

- `/api/home`: a fifth kind, `memory`, with the project, the rule and whose memory it is. Read from `memory_findings` and `memory_entries`.
- The app's `main.rs`: the notification, from `found.memories`. The words are made in `memory_watch.rs`, so they can be tested.
- With question 3: a check runs in the background. `POST …/quick-check` starts it, `GET …/quick-check/now` says how it's going or what came out, and whether a compaction makes this a good moment (`offer`), and `POST …/quick-check/stop` stops it. The last result stays in memory until Grace closes. The command line keeps waiting, as now.

## Tasks

Each is test-first, and pushed when it's done.

- [x] 0. Merge `main`, which has M5 now. Take the numbers and shared files as they are then: if M6 is in, the migration becomes 12.
- [x] 1. Engine: the findings on Home, and the words for the notification
- [x] 2. Engine: a Quick check in the background, with Stop (question 3)
- [x] 3. Memory cards on the Rules tab: list, preview, take out, Undo, "It's fine", claude-mem
- [x] 4. Home's line, and the notification in the app
- [x] 5. The Quick check page: choose, cost, ask, result, next step, and every way it can fail
- [x] 6. The line on the Rules tab, also after a compaction
- [x] 7. End-to-end tests with a made-up memory and a stand-in AI; contrast, reflow, titles and labels for the new screens in both themes; all checks
- [x] 8. Screenshots looked at, and the text for the shared documents (below)

**New files:** `ui/src/components/MemoryFindings.tsx`, `ui/src/components/QuickCheckOffer.tsx`, `ui/src/routes/QuickCheck.tsx`, each with its test, and `ui/e2e/memory-quick.spec.ts`. **Shared files, by a few lines:** `App.tsx`, `ProjectPage.tsx`, `Home.tsx`, `lib/api.ts`, `strings/en.ts`, `e2e/serve.mjs`, `accessibility.spec.ts`, and the app's `main.rs`. Safe stop and M6 will touch some of these too, so merge often.

## How it differs from the plan

- A result stays on the Quick check's page for an hour, with **Ask again**. After that it's only among the earlier checks.
- When the command is missing, **Try again** looks again once it's installed.
- The notification doesn't name the rule's text, but what the memory says: "Maple & Moss: it says “Use npm.” Open Grace to see what to do."

## Limits to know about

- **Quitting Grace during a Quick check** doesn't stop the AI, which finishes its one answer. The answer is lost. Closing the window is fine.
- **With Grace's window open,** the window's own scan can find a memory first. Then Home names it and no notification comes.
- **Found on the way, not changed:** at 320 px, a rule's text on the Rules tab is squeezed to a few letters a line (`RuleRow` in `ProjectPage.tsx`). Nothing scrolls sideways, so the tests don't see it.
- **Found on the way, in Safe stop:** `checkpoints::tests::what_was_written_to_a_held_file_is_not_thrown_away` failed once in two full runs, with "Grace is going back in this folder right now".

## For the shared documents

**DESIGN §3, Home:** "An AI's memory that goes against a rule is one of the things that need a look, when Grace is sure: “Claude Code's memory goes against R1 in Maple & Moss.” It leads to the Rules tab."

**DESIGN §3, Rules tab:**
- "**Your AIs' memories** (M7): a card for each thing an AI wrote down for itself that goes against a rule. It says what both say, why, and Sure or Likely. **Take it out** shows the lines that go and waits for a yes, then offers Undo. **It's fine** puts it away, and it can be shown again. claude-mem's memory is the person's to change, and the card says which number to delete."
- "One line leads to the **Quick check**, and says so when the latest chat was compacted and not checked since."

**DESIGN §3, a new part, Quick check (M7):** "A page of its own. It asks a copy of the latest chat, or a new one, and shows the cost and the exact questions before **Ask now**. It goes on when the page is left, and **Stop** ends it. The result names the missed rules first, then each answer: Right, Wrong, Didn't know or No answer, with the AI's words as “Model opinion”. One next step: **Copy the missed rules**, or after a new chat, **See whether they arrived**."

**DESIGN §3, Notifications:** "From M7, one for memories that go against a rule, when Grace is sure: “Claude Code's memory goes against R1”, or “3 memories go against your rules”."

**ARCHITECTURE:** "`api/quick_check.rs` keeps each project's latest Quick check in memory: asking, done, stopped or failed. `quick_ask::Stop` stops its program. `memory_watch::worth_a_look` gives Home its line, from the database alone."

**STATUS:** "M7: the screens for Memory check and Quick check are built, with four provisional answers in `docs/plans/m7-screens.md`. Not tried yet: a real Quick check, the notification, and Windows and macOS."

**CHANGELOG:** "Grace tells you when an AI's own notes go against your rules, and takes them out with Undo. And a Quick check asks an AI whether it still knows your rules, with the cost shown first."

## Only on a real computer

- The notification. The app compiled and passed its lint in the cloud session, and the words are tested, but nobody has seen it appear.
- Windows and macOS: nothing here ran on either. The stand-in `claude.cmd` in `memory-quick.spec.ts` hasn't run yet.
- One real Quick check with each AI, which spends tokens and needs the maintainer's yes, and Stop during one.
- The other checks at the end of `m7-memory-quick.md`.
