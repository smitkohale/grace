# The Ollama proxy and a real Ollama

Tried on 2027-01-02 with Ollama 0.40.26 and `qwen3:0.6b` (Apache-2.0) on GitHub's Linux computer, without a graphics card. The trial is `crates/grace-core/tests/ollama_real.rs`, and `.github/workflows/ollama-real.yml` runs it, in under four minutes. It has no network while it tries things, so nothing can leave.

## What a real Ollama does

| Question | What it did | Grace's guess |
|---|---|---|
| A long chat, rules in the first message | Dropped the oldest messages whole, rules included. The model read 1,923 of 3,206 tokens, in a window of 2,048 | Right: both rules certain to be cut |
| A long chat, rules in the system message | Kept the system message, dropped old ones | Right: no rule at risk |
| A system message too long by itself | Cut it from the front, and kept 1,026 tokens of a window of 2,048. The model knew a password at the end of it, and not one at the front | **Wrong:** she thought the whole window was used. Fixed |
| The window, beside `ollama ps` | 2,048 when the app asked for that, 4,096 when it didn't | Right, on `/api/` and `/v1/` |
| Streaming | Came in some 80 pieces over 1.2 s through Grace, on both kinds of address | Right |
| Hanging up, streaming or not | Ollama stopped: with one answer at a time, the next one came within 0.1 s | Right |
| A `web_search` tool | On `/v1/responses`, tried to search at `ollama.com` by itself, for a model on this computer | Right, see below |

## What was wrong, and the fix

Once the messages that always stay are too long, Ollama cuts to half the window, to leave room for the answer (`contextShiftPromptLimit` in `llm/llama_server.go`). Grace's sum filled the window, so a rule in the half that went could be "may be cut", or not be named at all. `Cut::of` has the half now, with a test that failed first.

## Web search

Tried directly on Ollama, without an account or a network. Through Grace, the first three were held:

- **`/v1/responses`, type `web_search`:** Ollama tried `https://ollama.com/api/web_search` itself. The missing network stopped it.
- **`/v1/messages`, type `web_search_20250305`:** not shown. The small model thought about searching but never asked for it. By Ollama's code (`middleware/anthropic.go`), it would search in the same way.
- **`/v1/responses`, type `web_search_preview`:** Ollama answered without searching. Grace asks anyway, which is more careful than needed.
- **An app's own tool that is only named `web_search`,** on any address: Ollama hands the question back to the app and searches nothing. Grace rightly doesn't ask.

## Known limits, not fixed

- **`num_keep`:** an app can have Ollama keep the first tokens of a cut prompt. Grace doesn't read it, so she can call a rule there cut when it stays.
- **While it answers:** by its code, Ollama can also drop early tokens once an answer fills the window. Grace only looks at the prompt. Not tried.
- **Prompts with pictures** aren't cut this way, by the code. Not tried.

## For the shared documents

- **Spec section 7.6:** "Only if those alone don't fit is the prompt itself cut from the front, to about half the window." Replace the note that it's from others' quotes with "tried on Ollama 0.40.26".
- **STATUS, Queue item 12:** the two long chats, streaming, hanging up and the web search are done. Still open: a cloud model (yes).
