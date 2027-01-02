# What stays on your computer, and what can leave it

Grace works on your computer. There's no account, she reports nothing about you or how you use her, and she doesn't look for updates.

## What Grace reads

- The chats that Claude Code, Codex and Antigravity keep, if you left them on under **Settings**, in **What I read**
- Your projects' rules files, and which files git says you've changed
- The notes your AIs write for themselves (the [Memory check](memory-and-quick-check.md))

She never opens the files where your AIs keep their logins.

## Where she keeps things

- **In the `.grace` folder in your home folder:** her own data, your tasks, your chats with her, saved web chats, and a copy of each file she changes. She blanks out the passwords, keys and email addresses she recognises in your chats. She can miss some.
- **In your project's own `.grace` folder:** your rules, problem reports and tests. **If you share the project, they go along.**
- **In your project's git folder:** your [save points](safe-stop.md). An ordinary push to GitHub doesn't send them.
- **In your computer's keychain:** API keys, if you gave her any.

## Every way something can leave your computer

Your AIs send your chats to their own companies. That's how they work, with or without Grace. The first table is what Grace adds to that.

**Through the AIs you already use**

| What | What's added to your chat | When |
|---|---|---|
| [Your rules](rules.md) | The rules and decisions in AGENTS.md | After you press **Add my rules** or accept a fix |
| [A block](rules.md#stop-an-ai-before-it-breaks-a-rule) | The rule, when Grace stops a step | After you turn it on |
| [Rules again after a chat was summarised](why-a-rule-broke.md#fix-it) | Your Important rules | After you accept that fix |
| [The note for new chats](where-you-left-off.md#let-new-chats-know-where-you-were) | Where you left off | After you turn it on |
| [Continue in another AI](continue-in-another-ai.md) | The note | When you press Enter there |
| [AIs that can look things up in Grace](continue-in-another-ai.md#let-an-ai-look-things-up-by-itself) | What the AI looks up | After you turn it on |
| [Save points](safe-stop.md) | That you went back, your rules, and where you left off | After you go back |
| [Quick check](memory-and-quick-check.md) | Questions about your rules, in a copy of your chat or a new one. **It uses your tokens.** | When you press **Ask now** |

**To somewhere else**

| What | What's sent, and to whom | When |
|---|---|---|
| [Ask Grace](ask-grace.md) with an AI that isn't on your computer | Your question, the notes she found and sometimes your last questions, to the company you chose. **It may cost money.** | When you press **Send**, after she shows it |
| Setting up that AI | Your key, and a request for its list of models | When you press **Check it** |
| [The text for a web chat](web-chats.md) | Your rules, where you left off and what you wrote about yourself | When you paste it. The site can save it before you press send |
| [Ollama's own computers](ollama.md) | What your other app asks | After you press **Let it go to Ollama** |
| [Find the moment](find-the-moment.md) | The chat as it was, **passwords and keys included**, to Anthropic. **It costs money.** | When you press **Send and look** |

Everything else in this guide stays on your computer.

## On Windows

Windows draws Grace's window with a part of its own, called WebView2. It can send Microsoft technical data about itself, and Grace can't turn that off. You can limit it in Windows' settings, under **Privacy & security**, then **Diagnostics & feedback**. If your computer doesn't have WebView2, the installer downloads it from Microsoft.

## Delete what Grace has

- **Your chats with her:** open **Ask Grace** and press **Clear this chat**.
- **A saved web chat, or one with Ollama:** open it under **Chats** and press **Delete this chat**.
- **A single chat from Claude Code, Codex or Antigravity:** not possible yet. Turning that AI off stops new ones, but she keeps what she has read.
- **Everything:** see [Remove Grace](../../README.md#remove-grace). Then delete the `.grace` folder in your home folder. On a Mac you may have to press Cmd, Shift and the full stop to see it.
