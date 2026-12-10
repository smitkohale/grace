# Security checklist

Run this before every release (spec §12), on the commit you're about to tag. Each check says what to run and what passing looks like. If one fails, fix it, or write down why it can wait, before tagging. Then add a line under **Runs**.

Commands run from the repo's folder in Git Bash (it comes with Git for Windows). `<last tag>` is the previous release's tag, such as `v0.1.0`.

## 1. No secrets or personal data in the repo (R8, R9)

- [ ] **Secret-shaped strings are made up.** Every hit of this search is in a test or fixture, and is plainly fake: counting digits, `EXAMPLE`, or a key's standard first bytes.
  ```
  git grep -n -E "ghp_[A-Za-z0-9]{36}|github_pat_[A-Za-z0-9_]{20,}|sk-(ant-)?[A-Za-z0-9_-]{20,}|AKIA[0-9A-Z]{16}|-----BEGIN [A-Z ]*PRIVATE KEY|xox[abprs]-[A-Za-z0-9-]{10,}|AIza[0-9A-Za-z_-]{35}"
  ```
- [ ] **Fixtures are tiny made-up samples, never real transcripts.** `git diff --stat <last tag>..HEAD -- tests/fixtures` lists only small files. Open each new one and check that every line is invented.
- [ ] **No names, home paths or private emails.** `git grep -n -i -F "$USERNAME"` prints nothing, and `git log --format="%ae%n%ce" <last tag>..HEAD | sort -u` shows only GitHub no-reply addresses.

## 2. Credential files are never opened (R8)

- [ ] This search finds them only in the deny-list in `crates/grace-core/src/paths.rs`, and in tests:
  ```
  git grep -n -E "auth\.json|\.credentials\.json|oauth_creds|google_accounts|keychain" -- crates app/src-tauri/src ui/src
  ```
- [ ] `cargo test -p grace-core --test claude_code never_reads_credential_files` passes.

## 3. Secrets are redacted (spec §12)

- [ ] `cargo test -p grace-core --all-features redact` passes. It runs the redactor's own tests, redaction as sessions are read (`redacts_secrets_on_ingest`), and the evidence view's (`evidence_is_redacted`).

## 4. Nothing leaves the computer (R7)

Calls to an AI provider the person configured are allowed (R7), after a preview (spec §12). There are none yet.

- [ ] **No telemetry.** `git grep -n -i -E "sentry|posthog|segment|mixpanel|amplitude|analytics|telemetry" -- "*.toml" "*package.json"` prints nothing.
- [ ] **No HTTP client in the apps.** `cargo tree -i reqwest -e normal` finds nothing that uses it: it says there's nothing to print, or that `reqwest` didn't match any packages. Tauri needs `reqwest` only for Android and iOS. If another HTTP client appears in `Cargo.lock`, find out why before releasing.
- [ ] **Every outgoing connection is local.** `git grep -n -E "TcpStream::connect|UdpSocket" -- crates/grace-core/src crates/grace-cli/src app/src-tauri/src` finds only the Ollama check in `discover.rs`, which refuses any address but this computer's. `git grep -n -E "fetch\(|WebSocket|XMLHttpRequest|EventSource|sendBeacon" -- ui/src` finds only Grace's API client in `ui/src/lib/api.ts`.
- [ ] **The window can only reach Grace.** In `app/src-tauri/tauri.conf.json`, `security.csp` still limits `connect-src` to `'self'`, Tauri's IPC and `http://127.0.0.1:*`.

## 5. The local API answers only Grace (spec §12)

- [ ] **It listens on this computer only.** `git grep -n "TcpListener::bind" -- crates/grace-core/src crates/grace-cli/src app/src-tauri/src` shows only `127.0.0.1`.
- [ ] **Its guard works.** `cargo test -p grace-core --all-features api::tests` passes (the host check, and the token's length and matching). So does `cargo test -p grace-core --all-features --test api_guard`: a page on another website is refused even with the token, and so is a request sent to another host name (DNS rebinding), while Grace's own page and window get answers. The end-to-end run passes too (`pnpm -C ui e2e`).
- [ ] **The token stays out of logs.** It reaches the window after the `#` in the address, which browsers never send to a server, and `ui/src/lib/api.ts` moves it into session storage.

## 6. Your files change only with a backup and Undo (R12, R4)

- [ ] **Direct writes touch only Grace's own files.** Each hit of this search is a test, or writes Grace's config, hook log or notes in Grace's folder, the project's `.grace/keep.toml`, or the CLI copy in Grace's folder. Every other change goes through `changes::write`, which backs the file up and can be undone.
  ```
  git grep -n -E "fs::write\(|File::create\(|OpenOptions::new\(|fs::copy\(|fs::rename\(|fs::remove_file\(" -- crates/grace-core/src crates/grace-cli/src app/src-tauri/src | grep -v changes.rs
  ```
- [ ] `cargo test -p grace-core --test connect --test fixes` passes: writing with backups, and undo.

## 7. Grace's hook can't be turned against you (M2)

- [ ] `cargo test -p grace-core --test claude_settings --test hook` passes. Claude Code runs only Grace's own CLI, from Grace's folder, quoted so a path with a space or `&` stays one path (`command_quotes_a_path_with_spaces`). The hook only answers allow or refuse; it never runs the call itself.

## 8. Dependencies stay free and known (R16, R6)

- [ ] `node scripts/check-licenses.mjs` passes, and CI's `cargo deny check licenses` is green.
- [ ] **Every new dependency was approved.** `git diff <last tag>..HEAD -- Cargo.toml "*/Cargo.toml" "*package.json"` adds only dependencies (or features of them) that STATUS.md or the approved milestone plan records, with their size and license.
- [ ] **No known vulnerabilities.** `cargo deny check advisories` (or `cargo audit`) and `pnpm audit --prod` report none, or each one is noted with why it can't reach Grace. Neither Rust tool is set up locally or in CI yet (see Known gaps).

## 9. The release itself

- [ ] CI built the installers from the tagged commit, within the size budget (`scripts/check-sizes.mjs`). The CLI inside the app was built from the same commit: `beforeBuildCommand` in `app/src-tauri/tauri.conf.json` runs `scripts/prepare-sidecar.mjs`.
- [ ] Until signing is set up, the release notes say the installers aren't signed and how to open them anyway (`releaseBody` in `.github/workflows/release.yml`).

## Known gaps

What spec §12 asks for that isn't built yet. At each release, check that none has become urgent.

- **Forget this session or project.** Spec §12 says Grace offers it. It isn't built yet.
- **Checking dependencies for known vulnerabilities.** CI checks licenses only, and `deny.toml` has no `[advisories]` section.
- **Signed installers and signed updates.** Windows signing waits for the SignPath Foundation (Queue item 4), and Grace has no updater yet.

## Runs

| Date | Commit | Result |
|---|---|---|
| 2026-12-10 | `c928803`, a dry run during M2's review | Every search passes (sections 1, 2, 4, 5, 6, 8 and 9): the secret-shaped strings are fake test values, the six new fixtures are invented, and the two dependency changes (`globset`, serde_json's `preserve_order`) are in the approved M2 plan. The license script passes. Not run: the tests (the review's own runs cover them) and the vulnerability checks. Four known gaps. |
