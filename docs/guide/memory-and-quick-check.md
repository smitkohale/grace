# Check what an AI remembers

Two things can go wrong even when your rules arrived. An AI can have a note of its own that says the opposite, or it can forget a rule in a long chat. Grace has a check for each.

Neither works with Antigravity yet.

## Memory check: notes that go against your rules

Some AIs write notes to themselves and use them in later chats. Grace compares these with your rules by herself. It costs nothing, and nothing is sent.

When she finds one that goes against a rule, it shows on the project's **Rules** tab, under **Your AIs' memories**. If she's sure, she also says so on **Home** and sends a notification.

- **Take it out** shows the lines that go, and then removes them. **Undo** brings them back.
- **It's fine** puts it away.
- **Show where it says so** names the file and the line.

She reads the notes of Claude Code, Codex and claude-mem, an add-on. She can't change claude-mem's, so you delete those there. She catches only plain sentences such as "Use npm." No warning doesn't mean there's nothing.

## Quick check: does the AI still know your rules?

Grace asks the AI a few short questions about your rules. **This uses tokens of your own plan or account with that AI, and sends it the questions.** It happens only when you press the button.

1. On the **Rules** tab, press **Quick check**.
2. Under **Where to ask**, pick one:
   - **In a copy of your latest chat** shows what's left of your rules in that chat. The AI reads the whole chat again, so a long one costs more.
   - **In a new chat** shows whether your rules arrive at all.
3. Look at **What it costs**. It's an estimate. **Show exactly what I'd ask** has the questions.
4. Press **Ask now**, or **Not now**.

It can take up to three minutes. You can leave the page, or press **Stop**. What was used until then still counts.

Your own chat and your files stay as they are. If the AI missed a rule, press **Copy the missed rules** and paste them into your chat.

**What you need:** the Claude Code or Codex command on your computer. Having only the desktop app isn't enough. If it's missing, the page says so.

Grace asks nothing when the project's own settings for that AI could send your login elsewhere or start a program. She says which setting it is.

**This is new, and hasn't been tried with the real AIs yet.**
