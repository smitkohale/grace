# Use Ollama through Grace

Ollama is a free app that runs AIs on your own computer. If you chat with it in another app, Grace can keep those chats and tell you when the AI doesn't get all of your rules.

If you only want Ollama to write Grace's answers, you don't need this. See [Ask Grace](ask-grace.md).

**This is new, and hasn't been tried with a real Ollama yet.**

## Turn it on

1. Open **Connections** and find **Ollama through me**.
2. Turn on **Pass Ollama's chats through Grace**.
3. Press **Copy the address**.
4. In the app you chat in, paste it where Ollama's own address is now.

That app then reaches Ollama through Grace. **It can't reach Ollama while this is off or Grace is closed.** To stop, turn the switch off and put Ollama's own address back.

If you use Ollama from a web page, add that page under **Web pages that use Ollama**.

## See what the AI got

Your chats show under **Sessions**. Open one to see **What the model got**: whether the whole chat fits, and which rules the AI doesn't get. A long chat can be too much for a small AI, and then the start of it is cut. Grace says what you can do about it.

She finds rules by their number, such as [R1], as she writes them in AGENTS.md and in the text for web chats.

## When something would leave your computer

Some of Ollama's models run on Ollama's computers. When an app wants to use one, Grace holds the request and asks you.

- **Keep it here** sends nothing. The same happens if you don't answer within two minutes.
- **Let it go to Ollama** sends it, and every later request to that model too. **Ask me again** takes that back.

She also asks when a request would let Ollama search the web.

Ollama says itself where a model runs, and Grace relies on that.

## Delete a chat

Open it and press **Delete this chat**. This can't be undone. The chat in your other app stays.
