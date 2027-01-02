# The Ollama proxy and a real Ollama

Tried on 2027-01-01 with Ollama 0.40.26 on Linux, without a graphics card. The trial is `crates/grace-core/tests/ollama_real.rs`, and `.github/workflows/ollama-real.yml` runs it on GitHub with `qwen3:0.6b`.

**Not run on GitHub yet.** What's below is from a cloud computer that can't reach Ollama's models. There, the real Ollama ran a tiny made-up model with random weights: enough to see what gets cut, streaming and hanging up, but not to see a model use a tool.

## What a real Ollama does

| Question | What it did | Grace's guess |
|---|---|---|
| A long chat, rules in the first message | Dropped the oldest messages whole, rules included. The model read 2,031 of 3,431 tokens, in a window of 2,048 | Right: both rules certain to be cut |
| A long chat, rules in the system message | Kept the system message, dropped old ones | Right: no rule at risk |
| A system message too long by itself | Cut it from the front, and kept 1,026 tokens of a window of 2,048 | **Wrong:** she thought the whole window was used. Fixed |
| The window, beside `ollama ps` | 2,048 when the app asked for that, 4,096 when it didn't | Right, on `/api/` and `/v1/` |
| Streaming | Came in some 50 pieces through Grace, on both kinds of address | Right |
| Hanging up, streaming or not | Ollama stopped: with one answer at a time, the next one came within 0.02 s | Right |
| A `web_search` tool | Not tried: needs a model that can use tools | See below |

## What was wrong, and the fix

Once the messages that always stay are too long, Ollama cuts to half the window, to leave room for the answer (`contextShiftPromptLimit` in `llm/llama_server.go`). Grace's sum filled the window, so a rule in the half that went could be "may be cut", or not be named at all. `Cut::of` has the half now, with a test that failed first.

## Web search, from Ollama's code only

- In `/v1/messages`, a tool whose type starts with `web_search` lets Ollama search at `https://ollama.com/api/web_search`, also for a model on this computer, once the model asks for it.
- In `/v1/responses`, only the type `web_search` does. Grace also asks about `web_search_preview`, which is more careful than needed.
- No such search was found for `/api/chat`, where the app runs its own tools.

So holding these requests looks right. GitHub's run, which has no network during the trial, would show whether Ollama tries.

## Known limits, not fixed

- **`num_keep`:** an app can have Ollama keep the first tokens of a cut prompt. Grace doesn't read it, so she can call a rule there cut when it stays.
- **While it answers:** by its code, Ollama can also drop early tokens once an answer fills the window. Grace only looks at the prompt. Not tried.
- **Prompts with pictures** aren't cut this way, by the code. Not tried.

## For the shared documents

- **Spec section 7.6:** "Only if those alone don't fit is the prompt itself cut from the front, to about half the window." Replace the note that it's from others' quotes with "tried on Ollama 0.40.26".
- **STATUS, Queue item 12:** the two long chats, streaming and hanging up are done. Still open: a cloud model (yes), and the web search with a real model.
