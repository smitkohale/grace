# Grace M8: the screen for Find the moment

> Plan only, written 2027-01-01. Nothing here is built. Building starts after the maintainer's OK (R2), and best after one real request has worked ("Trying it once for real" in `m8-core.md`). The engine, the API and `grace moment` are done: `docs/plans/m8-core.md`.

**Goal:** from a broken rule, you see from which point in the chat the AI was going to break it, and what came in just before. You know first what's sent, to whom, and what it costs at most.

**Done when** it works from Why it broke to the answer without a terminal, with Stop, by keyboard and screen reader, in light and dark, and down to 320 px wide.

**Spec:** `docs/GRACE_SPEC.md` §8.9, §11, §12; `docs/DESIGN.md` §1, §3, §4, §6. **New dependencies:** none. **New tables:** none.

## Questions for the maintainer

1. **A page of its own, or a part of Why it broke?** What's sent has to be seen in full, and a search can take many minutes.
   - **Recommended: a page of its own,** `/problems/:id/moment`, with one quiet button on Why it broke. Fix it stays the main button there.
2. **Should the person be able to change the limit?** Grace fills one in.
   - **Recommended: yes,** as one field. It's their money. A change makes a new plan, so the yes is always to the limit on screen.
3. **Should the button show when there's no Anthropic API key yet?**
   - **Recommended: yes.** The page says what it would cost and what's missing, and leads to Connections. Without that, nobody learns it exists.
4. **Should a finished search notify, when the app's window isn't in front?**
   - **Recommended: yes.** The person waits for it and paid for it.

## The page

```
  Find the moment for R1                          Maple & Moss
  "Use pnpm, never npm."

  Grace asks the same AI again from earlier points in this chat,
  to see from where on it breaks the rule. Nothing it answers is run.

  Going to Anthropic (cloud)        claude-opus-5-5
  The chat as it was, with any password or key that's in it.
  From turn 1 up to turn 37. > See what's sent

  About $1.20. Grace stops before it can go over  [$ 2.90]
  Your Anthropic account pays.

  > Good to know: with a key from another account, the AI may
    answer a little differently.

  [Send and look]   Not now
```

The numbers are examples.

- **See what's sent** opens the first request, with a way to step to the others. Hidden secrets are counted: "2 parts look like a secret. They're hidden here, but they are sent." A request can be megabytes long, so only one is loaded at a time, and the long text scrolls in its own box.
- **The button says what it does.** It's off until the plan has loaded, and while a changed limit is being worked out.
- **Several breaks:** "Which one?" with the turn of each, above the rest. With one, it isn't shown.

### While it looks

```
  Looking                              [Grace, thinking]
  7 of at most 27 answers, $0.31 of $2.90
  You can leave this page. What's paid for is kept.
  [Stop]
```

- It asks how far it is every second, like other long jobs. A screen reader hears the start, the end and every fifth answer, not each one.
- The tray says "Looking for the moment: 7 of at most 27" (DESIGN §7).
- **Stop** shows "Stopping." until the answer under way has ended.

### The answer

```
  Turn 23: from here, the AI broke R1 in 3 of 3 replays
  (0 of 3 from turn 22).

  What came in just before
  - What you asked: session ..., line 812, turn 23       [Show]
  How sure: High. > Why
  > Every point Grace tried
  14 answers, $0.58

  [Back to why it broke]   Look again
```

- The sentence is the engine's own. **Show** opens the transcript at that line, as Show evidence does.
- It's the AI's behaviour when asked again, not proof of what happened then. "How sure" gives the engine's reasons.
- Why it broke then shows the sentence under its timeline, with the moment marked there.

### When it doesn't work out

| What happened | What the page says | One next step |
|---|---|---|
| No API key | "Grace asks the same model again, so she needs an API key from Anthropic. A Claude plan isn't one." And the cost | Go to Connections |
| The chat can't be replayed, or a model has no known price | The engine's sentence | Back to why it broke |
| The rule has no check | "R1 has no check, so Grace can't tell when a replay breaks it." | Add a check |
| Something changed after the preview | The new plan, and "Something changed, so here's the new plan. Nothing was sent." | Send and look |
| The limit was reached | What's known so far: "The moment is after turn 12 and no later than turn 30." | Look again with a higher limit. What's paid for isn't asked again |
| The person stopped it | The same | Look again |
| The AI didn't answer | The provider's words, and what's known so far | Try again |
| No replay broke the rule, or it comes and goes | The engine's sentence, as a result, not an error | Back to why it broke |

## What the engine still needs

- `GET /api/moments/running`: every search under way, for the tray and the notification. Today each problem has to be asked by itself.
- The text of one request is made again for each look. If a long chat makes that slow, keep the plan in memory until the page closes.
- After a restart of Grace in the middle of a search, the page shows the plan again. The answers that came are kept, so that costs nothing twice. No change needed.

## Tasks

Each is test-first, and pushed when it's done.

- [ ] 0. Merge `main`, and take the shared files as they are then
- [ ] 1. Engine: the searches under way
- [ ] 2. The plan: cost, limit, which break, what's missing, and See what's sent
- [ ] 3. Looking: progress, Stop, leaving and coming back
- [ ] 4. The answer, and every row of the table above
- [ ] 5. The button and the answer on Why it broke
- [ ] 6. The tray and the notification in the app
- [ ] 7. End-to-end tests with the stand-in AI; contrast, reflow, titles and labels in both themes; all checks
- [ ] 8. Screenshots for the maintainer, and the text for the shared documents

**New files:** `ui/src/routes/FindTheMoment.tsx` with its test, and `ui/e2e/moment.spec.ts`. **Shared files, by a few lines:** `App.tsx`, `WhyItBroke.tsx`, `lib/api.ts`, `strings/en.ts`, `e2e/serve.mjs`, `accessibility.spec.ts`, and the app's `main.rs`.

## Only on a real computer

- The app's tray and notification.
- One whole search with a real AI, which costs money and needs the maintainer's yes.
