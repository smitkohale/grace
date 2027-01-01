# Grace M7: the screens for Memory check and Quick check

> Plan only, written 2027-01-01. Nothing here is built. Building starts after the maintainer's OK (R2). The engine, the API and the commands are done: `docs/plans/m7-memory-quick.md`. Safe stop's screen belongs to its own session.

**Goal:** you see when an AI's own notes go against your rules, and take the note out with one press. And you can ask an AI whether it still knows your rules, knowing the cost first.

**Done when** both work from start to end in the app without a terminal, with Undo, by keyboard and screen reader, in light and dark, and down to 320 px wide.

**Spec:** `docs/GRACE_SPEC.md` §4, §8.8, §11; `docs/DESIGN.md` §1, §3, §4, §6. **New dependencies:** none. **New tables:** none.

## Questions for the maintainer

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

## What the engine still needs

- `/api/home`: a fifth kind, `memory`, with the project, the rule and whose memory it is. Read from `memory_findings` and `memory_entries`.
- The app's `main.rs`: the notification, from `found.memories`. The words are made in `memory_watch.rs`, so they can be tested.
- With question 3: a check runs in the background. `POST …/quick-check` starts it, `GET …/quick-check/now` says how it's going or what came out, and `POST …/quick-check/stop` stops it. The last result stays in memory until Grace closes. The command line keeps waiting, as now.

## Tasks

Each is test-first, and pushed when it's done.

- [ ] 0. Merge `main`, which has M5 now. Take the numbers and shared files as they are then: if M6 is in, the migration becomes 12.
- [ ] 1. Engine: the findings on Home, and the words for the notification
- [ ] 2. Engine: a Quick check in the background, with Stop (question 3)
- [ ] 3. Memory cards on the Rules tab: list, preview, take out, Undo, "It's fine", claude-mem
- [ ] 4. Home's line, and the notification in the app
- [ ] 5. The Quick check page: choose, cost, ask, result, next step, and every way it can fail
- [ ] 6. The line on the Rules tab, also after a compaction
- [ ] 7. End-to-end tests with a made-up memory and a stand-in AI; contrast, reflow, titles and labels for the new screens in both themes; all checks
- [ ] 8. Screenshots for the maintainer, and the text for the shared documents

**New files:** `ui/src/components/MemoryFindings.tsx`, `ui/src/components/QuickCheckOffer.tsx`, `ui/src/routes/QuickCheck.tsx`, each with its test, and `ui/e2e/memory-quick.spec.ts`. **Shared files, by a few lines:** `App.tsx`, `ProjectPage.tsx`, `Home.tsx`, `lib/api.ts`, `strings/en.ts`, `e2e/serve.mjs`, `accessibility.spec.ts`, and the app's `main.rs`. Safe stop and M6 will touch some of these too, so merge often.

## Only on a real computer

- The app itself: it can't be built in the cloud session, which has no WebKitGTK. CI or the maintainer's computer builds it. So the notification is tested there.
- One real Quick check with each AI, which spends tokens and needs the maintainer's yes, and Stop during one.
- The other checks at the end of `m7-memory-quick.md`.
