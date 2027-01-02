# Grace M6, browser extension: plan

> The extension part of M6 only. The maintainer asked on 2027-01-01 to start it now, without the usual wait (R2). The Rust side, context packs and the Ollama proxy are separate work. Tick boxes as you go.

**Goal:** on chatgpt.com, claude.ai or gemini.google.com you click Grace, press **Insert context**, and your project's context is in the chat box, ready for you to read and send. Press **Save this chat**, and the conversation on the page is in Grace.

**Done when** both work end to end in Chromium, on made-up copies of the three sites, against a stand-in for Grace's API that follows the contract below. Tests, type check and lint pass.

**Spec:** `docs/GRACE_SPEC.md` §8.7, §11 and §12; `docs/DESIGN.md` §3 (extension popup), §4 and §6.

## How it works

```
popup (the only part that runs)
  |-- asks Grace at 127.0.0.1:24723 for projects and a pack
  |-- on a click, puts one site's adapter into the open tab
         insert: types the text at the end of the chat box
         read:   returns the messages on the page
```

- **Nothing runs until you click.** There's no background part, and no script sits on the chat pages. The adapter goes in when a button is pressed.
- **Inserting never sends.** The extension only inserts text. It presses no key and clicks nothing on the page. What you had typed stays, and the context goes after it. Ctrl+Z takes it out again and leaves your draft. Editors undo edits made within a second of each other as one, so the context goes in at least 1.1 seconds after the popup opened. Most clicks come later than that anyway.
- **Grace's answer is checked** before it's used, and is only ever treated as plain text.

## Contract with Grace's local API (version 1)

`extension/lib/contract.ts` has the types, and `extension/stand-in/server.ts` follows them.

**Where:** `http://127.0.0.1:24723/api/extension/v1`. The extension can't learn the random port and token that the app makes at each start, so this needs a fixed port. Everything is JSON. An error is `{ "error": "plain words" }`, as in the rest of the API.

| Request | Body | Answer |
|---|---|---|
| `POST /pair` (no token) | `{ "code": "123456" }` | 200 `{ "token": "…" }`; 400 when the code is wrong, used or expired |
| `DELETE /pair` | | 204: this browser is forgotten |
| `GET /projects` | | 200 `{ "projects": [{ "id": 1, "name": "Maple & Moss" }] }`, last worked on first |
| `POST /packs` | `{ "project_id": 1, "for": "chatgpt" }` | 200 `{ "text": "…" }`, sized for that AI; 404 when the project is gone |
| `POST /chats` | see below | 201 `{ "id": "…" }`; 404 when the project is gone; 413 when it's too big |
| `DELETE /chats/{id}` | | 204: that save is taken back (Undo) |

`for` and `site` are `chatgpt`, `claude` or `gemini`. A chat is:

```json
{
  "site": "claude",
  "chat_id": "the id in the page's address, or null",
  "url": "https://claude.ai/chat/…",
  "title": "Spring menu",
  "project_id": 1,
  "messages": [{ "role": "user", "text": "…" }, { "role": "assistant", "text": "…" }]
}
```

- `url` has no query or fragment. `project_id` is null when the person picked "No project".
- `text` is Markdown-like plain text. Code is fenced. A message with only a picture or a file has the text `[No text: a picture or a file]`.
- Everything but `POST /pair` sends `Authorization: Bearer <token>`. 401 means this browser isn't paired (any more), and the extension then forgets its token.
- 404 on `/pair` or `/projects` means this Grace is too old for the extension.

### What the Rust side must provide

- [ ] **Its own listener on 127.0.0.1:24723 with only these routes.** The existing API stays on its random port, and the extension's token opens nothing else. If the port is taken, Connections says so.
- [ ] **The same guard as `api/mod.rs`:** refuse any Host but `127.0.0.1:24723`, and any Origin but the paired extension's.
  - Seen in Chromium 159: POST and DELETE carry `Origin: chrome-extension://<id>`, but **GET carries no Origin**, because the extension has permission for the address. So a GET without an Origin is normal, and only the token guards it. Pages on the web are refused by their Origin, or have no token.
  - There's no preflight, so no CORS headers are needed.
- [ ] **Pairing:** six digits from the system's random generator, shown on Connections under "Browser extension", good for five minutes and one use. Five wrong tries end it. `/pair` accepts any `chrome-extension://` origin while a code is showing, and only then. The token is then tied to that origin.
- [ ] **The token:** 256 random bits, kept as a hash, valid until the person unpairs in the popup or in Connections. Connections lists each paired browser (the `User-Agent` header names it) with Unpair.
- [ ] **Saving:** redact on arrival, as for any session (§12). Check the shape. Allow 10 MB (axum's default is 2 MB) and answer 413 above that.
- [ ] **Each save is a snapshot.** Saving a chat again adds a newer one, and Home shows the newest per `site` and `chat_id`. Undo removes only that one. This matters because a page can hold just the end of a long chat, which must not replace a longer save.
- [ ] **A saved chat is data, not instructions.** Another AI or a web page may have written it. If part of it goes into a brief or pack, it's marked as a quote.
- [ ] **Packs** hold what §8.7 lists, redacted and within the budget for that AI.

## Choices made

- **Popup only, in React (R3).** No background part means nothing runs when the popup is closed. If you close it in the middle of a save, you don't see whether it worked.
- **Permissions:** `activeTab` (the open tab, only after a press on the extension's button; it took the place of the three sites on 2027-01-01), `http://127.0.0.1:24723`, `scripting` (to put the adapter in) and `storage` (to remember the pairing and the last project). Nothing else, and the popup's security policy allows connections to Grace only.
- **The token is kept away from page scripts** (`storage.local` limited to the extension's own pages).
- **"See what goes in"** shows the exact text first. Chat sites can store drafts before you press send, so the box itself isn't a private preview.
- **Both roles or nothing.** When a page shows only one side of a chat, nothing is saved, so a redesign can't quietly save half of it.
- **Only what the page holds is saved,** and the popup says how many messages that was. Long chats load older messages as you scroll.
- **Copy it instead** appears when inserting didn't work.
- **Your system's fonts, not Inter,** to keep the popup small. Light or dark follows the browser.
- **Port 24723** is below the range systems use for outgoing connections. Whether it's officially registered to another program wasn't checked.
- **Known limit:** another program on the same computer could listen on that port while Grace is closed and receive what the extension sends. A program that runs as you can already read Grace's files, so this is accepted for now.

## Packages

- `wxt` 0.21 (MIT), which the spec names. It's a build tool: only its thin `browser` wrapper ships.
- `react`, `react-dom` and the test tools, at the versions `ui` has. Nothing else, and no package is missing.

## Tasks

- [x] **0. Spike** (outside the repo): permissions with a port, the Origin header, and inserting text into ProseMirror and Quill, the editors these sites are said to use.
- [x] **1. Package:** `extension/` with WXT, type check, lint and tests; the contract's types.
- [x] **2. Stand-in Grace,** tested against the contract.
- [x] **3. Talking to Grace:** each request, each failure, answers checked.
- [x] **4. Adapters:** read and insert, on a made-up page per site.
- [x] **5. Popup:** pair, pick a project, preview, insert, save, undo, unpair, and every failure in plain words.
- [x] **6. End to end** in Chromium with the built extension, including contrast, narrow width, size (263 KB, limit 400 KB) and permissions.

**Also tried by hand** (Chromium 159, 2027-01-01; not in the tests, because these editors aren't among the allowed packages):
- The built extension inserted a pack after a draft in the real ProseMirror and Quill, and nothing was sent. One Ctrl+Z took out the pack and left the draft, in both (ProseMirror with its history plugin).
- The browser's real popup opens and shows the right tab's choices. The tests open the popup in a tab.

**Not tried:** the real sites. What the adapters look for comes from general knowledge of those pages and one public project that reads them (github.com/Mohith824/CHAT-CAPSULE), not from looking. Someone signed in has to try each site: `extension/README.md` has the steps. Look at these first: whether each chat box and message is found, whether a long pack goes in whole, whether a list in it turns into something odd, and Ctrl+Z.

## For the shared documents, when this merges

- **STATUS:** the extension is built against a stand-in, and untried on the real sites. Next is the Rust side above, then a try on each site by someone signed in.
- **Spec §7.2:** the extension has its own fixed port, 127.0.0.1:24723, with only its own routes. §8.7: "Save this chat" adds a snapshot, and Undo takes it back. §12: a GET from the extension has no Origin.
- **DESIGN §3, popup:** pairing with six digits; a project picker with "No project"; Insert context, with "See what goes in"; Save this chat, with the number of messages and Undo; Unpair. Connections: "Browser extension", with Pair a browser, the code and the paired browsers.
- **ARCHITECTURE:** `extension/lib/sites/` has one file per site with only its selectors. `lib/page.ts` does the reading and inserting, and `lib/grace.ts` the requests.
- **SECURITY_CHECKLIST:** the built manifest asks for the permissions above and no more (`extension/e2e` checks it). `public/licenses.txt` covers what's built in.
- **CHANGELOG:** "A browser extension puts your context into ChatGPT, Claude and Gemini, and saves a chat when you ask."
- **CI and `scripts/check-licenses.mjs`** cover `extension/` since 2027-01-01, changed on this branch.
