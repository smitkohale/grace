# Find the moment

**This isn't in the app yet.** Grace's engine can do it, but the screen isn't built, and it hasn't been tried with a real AI. This page says what it will do, and what it will cost, so that you can decide whether you'd want it.

## What it's for

[Why it broke](why-a-rule-broke.md) tells you what the AI had in front of it when it broke a rule. Find the moment looks for when it started to go wrong. Grace asks the same AI again from earlier points in that chat, and sees from which one on it breaks the rule. Nothing the AI answers is carried out.

## What to know before you'd use it

- **It costs money.** It needs your own API key from Anthropic, and your account there pays. A Claude plan isn't an API key. Grace shows the likely cost and a limit first. The limit rests on estimates, so a cost slightly above it is possible.
- **It sends your chat.** The chat goes to Anthropic as it was, **with any password or key that's in it.** Grace can't take those out, because Anthropic's newest AIs refuse a chat that was changed.
- **Nothing is sent without your yes** to exactly what she shows.
- **It works only for chats with Claude Code,** and not for all of them.

Until then, [Why it broke](why-a-rule-broke.md) is free and sends nothing.
