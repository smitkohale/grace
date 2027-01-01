# Grace's browser extension

Puts your project's context into ChatGPT, Claude or Gemini, and saves a chat to Grace when you ask. The plan, the contract with Grace and the choices made are in `docs/plans/m6-extension.md`.

Grace's side is built, and the two work together. But her app has no screen yet that shows the pairing code, so for now a stand-in with made-up projects takes her place.

## Try it on the real sites

This takes about 15 minutes, in Chrome or Edge, signed in as usual. Use a new, throwaway chat on each site, and nothing private. Two messages per site are enough.

### Get ready

The first two steps need a terminal, until the Grace app has that screen.

1. With this branch checked out, open a terminal in the `grace` folder and run `pnpm install`, then `pnpm -C extension build`.
2. Run `pnpm -C extension stand-in` and leave that window open. It shows a six-digit pairing code, and a new one every five minutes. Use the latest.
3. In the browser, open `chrome://extensions` (in Edge, `edge://extensions`) and turn on **Developer mode**.
4. Choose **Load unpacked** and pick the folder `extension/.output/chrome-mv3`. On a Mac, press Cmd+Shift+. in the file window to see `.output`.
5. Click the puzzle piece beside the address bar, and pin **Grace**.
6. Open chatgpt.com, click Grace, read what she says, type the code and press **Agree and pair**. Once is enough for all three sites, but stopping the stand-in ends the pairing.

### On each site: chatgpt.com, claude.ai and gemini.google.com

7. Start a new chat. Send: `Write a list of three soups, then a short code example.` Wait for the whole answer, then send `Thanks` and wait again.
8. **Does it find every message?** Click Grace, then **Save this chat**.
   - Grace should say "Saved 4 messages". The stand-in's window lists them: you, the AI, you, the AI, each with its first words.
   - Look for a message that's missing, cut short, or has a button's name in it.
9. **Does a long context go in whole?** Type `My draft` in the chat box and don't send it. Click Grace, pick the project **Harbour Notes** and press **Insert context**.
   - The box should have `My draft`, then the context, down to "This is the last line." Scroll through it: does the list look as it does under **See what goes in**?
   - It must not be sent. If it is, stop there and write that down first.
10. **What does Ctrl+Z take out?** Click in the chat box and press Ctrl+Z once (Cmd+Z on a Mac).
    - The context should go, and `My draft` should stay.
11. Empty the box, and delete the throwaway chat.

### Write down, for each site

- The browser, and whether steps 8, 9 and 10 went as described.
- If not, what Grace said, word for word, and what you saw. A screenshot helps, if nothing private is in it.

### Clean up

Remove Grace on the extensions page, and close the stand-in's window. It forgets everything when it closes.

## For builders

**Checks:** `pnpm -C extension lint`, `test` and `e2e`. The last one builds first. It uses Playwright's Chromium (`pnpm -C extension exec playwright install chromium`), or the one that `GRACE_CHROMIUM` names.

**For the Chrome Web Store:** `pnpm -C extension for-store` builds the zip, checks it and draws the pictures. `docs/store/` has the rest.

**When a site changes its page,** its file in `lib/sites/` is the one to fix. Change the made-up page in `stand-in/pages/` with it.
