# Find the moment

[Why it broke](why-a-rule-broke.md) tells you what the AI had in front of it when it broke a rule. Find the moment looks for where in the chat it started to go wrong.

Grace asks the same AI again from earlier points in that chat, and sees from which one on it breaks the rule. Nothing it answers is carried out.

**This costs money, and it sends your chat to Anthropic.** Read the next part first. It's also new, and hasn't been tried with the real AI yet.

## Before you use it

- **Your own API account pays.** You need a key from Anthropic (an API key). That's a code from its developer site, and not the same as a Claude subscription. Add it under **Settings**, in **Who writes my answers**.
- **The chat is sent as it was, with any password or key that's in it.** Grace can't take those out, because the newest models refuse a chat that was changed. She counts what looks like a secret and tells you, but she can miss some.
- **It works for chats with Claude Code,** on rules that have a [check](rules.md#let-grace-notice-when-a-rule-is-broken). Some chats can't be replayed, and then she says why.

## Look for it

1. Open the problem under **Problems**, and press **Find the moment**.
2. Look at **What I'd send**: where it goes, how much of the chat, and about what it costs. **See what's sent** shows each request in full. What looks like a secret is hidden there, but it's sent.
3. Under **Stop before it can go over, in US dollars**, keep Grace's limit or type your own. She works with estimates, so in rare cases the cost can end slightly above it.
4. Read the line about secrets just above the button.
5. Press **Send and look**, or **Not now**. Nothing is sent before that.

You can leave the page while she looks. Near the clock, her icon's menu says how far she is, and a notification tells you when she's done.

**Stop** ends it. An answer she was waiting for isn't counted on the page, but you may still pay for it.

## Read the answer

**What I found** starts with one sentence, such as "Message 23: from here, the AI broke R1 in 3 of 3 replays". Below it are what came in just before, how sure she is, and what it cost.

This is how the AI acts when it's asked again. It isn't proof of what it did then.

If she reached the limit first, she says what she knows so far. **Look again with a higher limit** goes on from there. Answers you've paid for are kept, and cost nothing again.
