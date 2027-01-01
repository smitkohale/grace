# Grace's browser extension

Puts your project's context into ChatGPT, Claude or Gemini, and saves a chat to Grace when you ask. The plan, the contract with Grace and the choices made are in `docs/plans/m6-extension.md`.

It doesn't work with the Grace app yet: the app's side is still to come. Until then, try it against a stand-in with made-up data:

1. `pnpm install`, then `pnpm -C extension build`
2. `pnpm -C extension stand-in` shows a pairing code
3. In Chrome or Edge, open the extensions page, turn on developer mode, choose **Load unpacked** and pick `extension/.output/chrome-mv3`

**Checks:** `pnpm -C extension lint`, `test` and `e2e`. The last one builds first. It uses Playwright's Chromium (`pnpm -C extension exec playwright install chromium`), or the one that `GRACE_CHROMIUM` names.

**When a site changes its page,** its file in `lib/sites/` is the one to fix. Change the made-up page in `stand-in/pages/` with it.
