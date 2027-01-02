# Find out why a rule broke

When an AI breaks a rule, Grace tells you why, and offers a fix where there is one. No AI takes part.

## See what happened

1. Open **Problems**. The newest is first.
2. Pick one. The page starts with one sentence that says what the AI did, and why the rule didn't stop it.

![Why it broke, with the sentence first and the fix below](images/why.png)

Below it you find:

- a label for the reason, and how sure Grace is;
- a **Timeline** with each time that chat changed, such as when it was summarised, and where the rule broke;
- **Show evidence**, with the lines from your own chat.

Grace finds these by herself only for rules with a [check](rules.md#let-grace-notice-when-a-rule-is-broken).

## What the labels mean

| Label | What happened |
|---|---|
| **Never reached the AI** | The rule wasn't in anything the AI got in that chat. |
| **Lost when the chat changed** | It was there, and then dropped out, for example when the chat was summarised. |
| **Lost when you moved to Codex** (or another AI) | It didn't come along when you carried on there. |
| **Cut short** | Only the start of it arrived. |
| **Asked otherwise later** | It arrived, but something later asked for the opposite. |
| **The block didn't work** | A block was on, but it didn't stop the AI. |
| **Ignored** | It arrived, nothing spoke against it, and the AI did it anyway. |
| **Couldn't tell** | The AI's files don't show enough. |

## Fix it

1. Look at what Grace would change. Nothing is written yet.
2. Press **Fix it**, or **Not now**.

The fix depends on the reason. For a rule that never reached the AI, Grace puts it where the AI reads it. For one that was ignored, she turns on a block, which stops the next step that breaks it. Sometimes there's nothing for her to change, and she says what you can do instead.

A fix also saves a short report and a small test in your project's `.grace` folder. They hold the rule, the part that broke it, and where to find it, but not your chat.

**Undo** takes all of it back, and the problem is open again.

## Look further back

For a chat with Claude Code, [Find the moment](find-the-moment.md) can show where in the chat it started to go wrong. That costs money and sends the chat to Anthropic, so Grace asks first.

## Mark one yourself

For a rule without a check, or something Grace missed:

1. Open **Chats** and pick the chat.
2. Find the message where it went wrong, and press **This broke a rule**. A message here is one of yours, with the AI's work on it.
3. Pick the rule. If you like, say what went wrong.
4. Press **Show why**.

This works in projects that have rules, for chats with Claude Code, Codex and Antigravity.
