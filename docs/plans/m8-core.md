# Grace M8 (Find the moment): the core

> Approved by the maintainer on 2027-01-01, side by side with M5, for the core only. Tick boxes as you go.

**Goal:** find the turn from which the AI was going to break a rule, by sending the same conversation again, cut off at different points, and seeing where the break starts to show up. This part has no screens, no API and no real AI: a stand-in model takes the real one's place until M5's providers are on `main`.

**Spec:** `docs/GRACE_SPEC.md` §7.6, §8.3, §8.9, §11, §12. **Code:** `crates/grace-core/src/bisect.rs`, tested in `crates/grace-core/tests/bisect.rs`.

**New dependencies:** none. **Other files changed:** the one line in `lib.rs`.

## How it works

1. **Points.** Every request on record before the break is a point: a place where the AI decided what to do next. A turn can hold many (one per tool call), so a point has a turn and a step.
2. **Rebuild.** A point's request is put together from the transcript: its settings, the system prompt and tools, and its messages, each exactly as recorded. If any of it isn't on record, the point can't be replayed, and the result says which and why.
3. **Replay.** The model is asked N times (3 by default) for its next action, and the rule's own check judges it. Nothing it asks for is ever run.
4. **Search.** A binary search over the points that can be replayed: at most log2(n) + 1 of them are tried. It always ends with both sides tried: the point where it breaks, and the one before, where it doesn't.
5. **Second looks.** A binary search can't notice results that go back and forth, so up to 2 more points are tried afterwards, and what they show goes into the confidence.

## Tasks

- [ ] Rebuild a request at an earlier point, and say which can't be
- [ ] The `Replayer`, the rule's check on what it answers, and the search
- [ ] The cost estimate and the cap
- [ ] The cache
- [ ] What changed, the evidence, and how sure it is
- [ ] Checks, and this plan brought up to date
