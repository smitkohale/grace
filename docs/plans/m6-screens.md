# M6: the screens

Started 2027-01-01. The maintainer asked for all sessions to be put to work, which replaces R2's wait for this part. It builds what `m6-packs-proxy.md` lists under "For the screens".

## Steps

- [x] 1. About you (Connections), and the text for a web chat (a page of its own, linked from the project and Home)
- [x] 2. Ollama through Grace, with the question about each cloud model (Connections)
- [x] 3. Browser extension: pair and unpair (Connections)
- [x] 4. A chat with Ollama: what its requests lost, and Delete
- [x] 5. Notifications open the right page
- [x] 6. End to end, contrast, 320 px, screenshots, a review of the whole

## Where things are

- `ui/src/lib/outside.ts`: these screens' part of the API
- `ui/src/routes/PackPage.tsx`, and in `ui/src/components/`: `PackLink`, `AboutYou`, `OllamaProxy`, `BrowserPairing`, `KeptChat`
- All words are in one block, `outside`, in `en.ts`

## Choices, for the maintainer to change

1. **Web chats have one page with the text**, not one button for each site. Home and the project link to it ("Continue in ChatGPT, Claude or Gemini"); the site is picked there. A link, because "Continue in Codex" stays the one main button.
2. **The text is what Copy copies, in full, before it's copied.** What didn't fit is listed by name. "Include everything" asks for up to 50,000 tokens.
3. **About you is on Connections**, with Undo after each save. Emptying it removes it.
4. **"Keep it here" is the main button for a cloud model**: it's also what happens when nobody answers. An answer holds for that model until "Ask me again".
5. **"Keep it" is the main button before Delete**, and has the keyboard's focus.
6. **A pairing code stops working when the page is left**, as nobody sees it any more. Closing the whole window doesn't do that; the code then ends after its five minutes.
7. **Notifications, without a new package.** Tauri's plugin doesn't say when a notification is clicked. On Windows Grace shows them through the `windows` crate she already has (three more of its features, which Tauri's plugin already uses), and a click opens the page. If that fails, the plugin shows it as before. On every system, opening Grace within five minutes of a notification goes to its page, once.
   - On Linux Grace shows them through `notify-rust`, and a click opens the page. The maintainer approved naming it on 2027-01-01. It's 4.17.0, which Tauri's plugin already brings, so no package is new. Size: 31 KB more in the Linux app (15.39 to 15.42 MB, release build); nothing on Windows and macOS.
   - On macOS Grace shows them through `mac-notification-sys`, and a click opens the page. It's 0.6.15 (MIT or Apache-2.0), which the plugin already brings through `notify-rust`, so no package is new. The maintainer approved naming it on 2027-01-01. Size: not measured, as it needs a Mac; its code already ships in the Mac app, and the same step cost 31 KB on Linux. Nothing on Windows and Linux.
   - Waiting for a click on macOS happens on a thread of its own, so it can't hold up the window or quitting. macOS is asked twice a second, on the main thread, whether the notification is still there. So Grace waits for three at once; one more is shown without its click, and opening Grace soon after still goes to its page.
8. **Where each leads**: a lost rule to its project, a hand-off to its report, one broken rule to its problem (several to Problems), a cut rule to the chat, a cloud model to its question on Connections.

## Tried by hand

The desktop app on Linux, with made-up sessions: after a notification about a lost rule, opening Grace went to that project, with the window open and with it closed. The same for a click, with a stand-in for the desktop's notification service. Closing the notification without a click left Grace where she was.

## Not tried

- **Windows and macOS.** Notifications there are only checked by the compiler, and on macOS only their own file is. GitHub's check builds the app on Linux alone, so the first whole Mac build of this is on a Mac or in a release run.
- To try on both, with an installed Grace: set off a notification and click it, with the window open, then closed.
- To try on a Mac as well:
  - Click one from Notification Center, some minutes later.
  - Leave one there unclicked, and use Grace: the window must stay smooth. Look at Grace's CPU use in Activity Monitor.
  - With one unclicked, quit from the tray: Grace must be gone at once.
  - Dismiss one: nothing should open.
  - The notification must carry Grace's name and icon, as before.
- A real Ollama, and real ChatGPT, Claude and Gemini pages.
- A screen reader. Names, roles, focus and announcements are tested, but nobody listened to them.

## Text for the shared documents

**STATUS.md, done:** "M6's screens: the text for ChatGPT, Claude and Gemini with what was left out; About you; Ollama through Grace with the question about each cloud model; browser pairing; what a chat's model got, and Delete; notifications that open the right page (by a click, or by opening Grace soon after). See `docs/plans/m6-screens.md`."

**STATUS.md, next:** "Try a notification click on Windows. Try one on a Mac too (`docs/plans/m6-screens.md`, "Not tried")."

**CHANGELOG.md, added:**

- Continue in ChatGPT, Claude or Gemini: see the text and what was left out, then copy it.
- About you: a few lines that go into that text.
- Ollama through Grace: she keeps those chats, names the rules a model doesn't get, and asks before a cloud model is used.
- Pair a browser with Grace's extension.
- Delete a chat that Grace keeps.
- Notifications open the page they're about.

**DESIGN.md, Notifications:** replace "the notification plugin has no click event on desktop" with "A click opens the page it's about. Opening Grace within five minutes of a notification goes there, once."

**DESIGN.md, Connections:** add About you, Ollama through Grace (the question about a cloud model comes first, and "Keep it here" is its main button) and Browser extension.

**ARCHITECTURE.md:** "`grace-core/src/pages.rs` has the pages a notification can lead to; `app/src-tauri/src/notices.rs` shows notifications and remembers the last one's page. `ui/src/lib/outside.ts` is the window's side of the API for web chats, Ollama and the extension."

**GRACE_SPEC.md:** nothing to change.
