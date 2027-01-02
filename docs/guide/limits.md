# What Grace can't do yet

Grace is young. This page says where she stops, so that nothing surprises you.

## AIs she works with

- **She reads Claude Code, Codex and Antigravity.** Antigravity has [limits of its own](#antigravity). She can find Cursor on your computer, but can't read its sessions yet.
- **ChatGPT, Claude and Gemini in the browser:** she gives you a text to paste. She can't check whether your rules arrived there, or were kept.
- **Codex's compressed older chats** can't be read.

## Antigravity

Grace reads its chats, finds broken rules in them, and can carry on from there. But:

- It keeps only its last request. For anything earlier, she says "Couldn't check".
- She makes no checkpoints there by herself, doesn't read its notes, and can't ask it a Quick check.
- Blocks, and letting it ask Grace, are experiments.

## What she can't tell

- **Whether an AI will follow a rule.** She can show that it arrived.
- **Whether a rule without a check was broken.** You can [mark it yourself](why-a-rule-broke.md#mark-one-yourself).
- **What an AI's files don't say.** Then she says "Couldn't check" or "Not on record".

## What's missing in the app

- **The browser extension** isn't in any store yet.
- **You can't delete a rule,** only change it.
- **You can't turn off notifications** in Grace. You can in your computer's own settings.
- **You can't make her forget** a single session from Claude Code, Codex or Antigravity.
- **She doesn't update herself.** To get a new version, download it again.
- She speaks English only.

## What hasn't been tried for real

These pass their tests, but only with made-up data so far:

- the browser extension on the real ChatGPT, Claude and Gemini
- Ollama through Grace, with a real Ollama
- the Quick check, with the real Claude Code and Codex
- Find the moment, with the real AI
- everything with Antigravity
- Safe stop, in daily work

**On a Mac or Linux,** automatic tests run, but nobody has tried the app there by hand. Expect rough edges. On Linux there's a download for Ubuntu and Debian only.

The installers aren't signed, so your computer may warn you about them. Some Windows computers block Grace completely.

## Found something else?

[Tell us what happened](https://github.com/smitkohale/grace/issues/new?template=problem.yml). That page is public, so please leave out your chats, your rules and anything private.
