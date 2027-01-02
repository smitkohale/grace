# Grace M8: the screen for Find the moment

> Built 2027-01-01, on `claude/m8-screen`. The maintainer **confirmed** the four choices below on 2027-01-02, passed on by the planning session. One real request hasn't been tried yet ("Trying it once for real" in `m8-core.md`). The engine and `grace moment`: `docs/plans/m8-core.md`.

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

### Confirmed, and how to change it later

| Question | Chosen | To change it |
|---|---|---|
| 1. Where | A page of its own | `FindTheMoment` takes only the problem's number, so Why it broke can show it in place of `MomentOffer` |
| 2. The limit | One field | Take `<Limit>` out of `Plan` in `FindTheMoment.tsx`, and show the amount as text |
| 3. No key | The button shows | `canLook` in `MomentOffer.tsx` says when it does |
| 4. Notification | Yes, unless Grace's window is in front, or the person stopped it | `ended` in the app's `main.rs` |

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
- **Stop** cuts off the answer under way. It isn't counted and isn't kept, and the provider may still charge for it, so the page says so.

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

## What the engine got

- `secrets` in the plan: how many parts of everything that can be sent look like a secret, each counted once. It stands above Send, always in view. `grace moment` says it too.
- `GET /api/moments/running`: every search under way.
- `Beside::looking`, the tray's line, after every answer. `Beside::ended`, the notification. Both are tested in `api_moment.rs`.
- The text of one request is made again for each look. If a long chat makes that slow, keep the plan in memory until the page closes.
- After a restart of Grace in the middle of a search, the page shows the plan again. The answers that came are kept, so they cost nothing twice.

## Tasks

- [x] 0. Merge `main`
- [x] 1. Engine: the searches under way, and the count of what looks like a secret
- [x] 2. The plan: cost, limit, which break, what's missing, and See what's sent
- [x] 3. Looking: progress, Stop, leaving and coming back
- [x] 4. The answer, and every row of the table above
- [x] 5. The button and the answer on Why it broke
- [x] 6. The tray and the notification in the app. It compiles and passes clippy, but nobody has seen it run
- [x] 7. End-to-end tests with the stand-in AI, contrast, reflow and all checks
- [x] 8. The text for the shared documents, below

**Files:** `ui/src/routes/FindTheMoment.tsx`, `ui/src/components/MomentOffer.tsx`, `ui/src/lib/moment.ts`, their tests, `ui/e2e/moment.spec.ts` and `ui/e2e/bisect-chat.ts`. `GRACE_SHOTS=<folder>` makes the end-to-end test save screenshots of every state.

## Joined with the other screens

On 2027-01-02 `claude/join-screens-m8-m9` (`a110e2b`, then `304a96c`) was merged in here, so this branch goes in right after it. What was settled:

- The clashes in the app's `main.rs`, `api/mod.rs`, `playwright.config.ts` and `WhyItBroke.tsx` keep both sides.
- Clicking the notification opens this problem's page (`pages::moment`).
- `evidence::each_line` reads Antigravity's chats too. Git had joined two changes there into code that didn't compile.
- Antigravity keeps only its last request, so its problems don't offer Find the moment, like Codex's.
- `moment.spec.ts` runs last, and its stand-in AI is on port 4335, because Safe stop's tests use 4331.

## Text for the shared documents

All of it is in them since 2027-01-02.

- **STATUS, done:** "M8's screen: Find the moment, from Why it broke. What's sent, the cost and the limit first, then progress with Stop, then the answer with its evidence. Tried only with a stand-in AI."
- **STATUS, decisions:** "**Find the moment's screen** (maintainer, 2027-01-02, passed on by the planning session): it has a page of its own, the limit can be changed, the button shows without a key, and a notification tells when a search ends."
- **STATUS, open:** "One real request for Find the moment. The tray line and the notification on a real computer."
- **Changelog:** the entry in `m8-core.md` stands. Add: "While she looks, the tray says how far she is, and a notification tells you when she's done."
- **DESIGN, Why it broke:** "Under the timeline, a quiet button, Find the moment. Once it's found, its sentence stands there and the moment is marked in the timeline."
- **DESIGN, a part of its own, in place of the line under Still to be drawn:** "Find the moment: what goes where, what it costs and the limit, then how many parts look like a secret and that they're sent as well, right above Send and look. One main button in each state. The answer says it's how the AI acts when asked again, not proof."
- **DESIGN, tray:** "While she looks for a moment: 'Looking for the moment: 7 of at most 27'. It comes before every other line, also while paused, because it costs money."
- **DESIGN, notifications:** "From M8, one when looking for a moment ends, unless her window is in front or the person stopped it."
- **ARCHITECTURE:** "`api/moment.rs` keeps the searches under way and tells the app through `Beside`. The page asks every second while one runs."

## Only on a real computer

- The app's tray and notification.
- One whole search with a real AI, which costs money and needs the maintainer's yes.
