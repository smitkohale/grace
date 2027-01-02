# Security checklist

Run this before every release (spec §12), on the commit you're about to tag. Each check says what to run and what passing looks like. If one fails, fix it, or write down why it can wait, before tagging. Then add a line under **Runs**.

Commands run from the repo's folder in Git Bash (it comes with Git for Windows). `<last tag>` is the previous release's tag, such as `v0.1.0`.

## 1. No secrets or personal data in the repo (R8, R9)

- [ ] **Secret-shaped strings are made up.** Every hit of this search is in a test or fixture, and is plainly fake: counting digits, `EXAMPLE`, or a key's standard first bytes.
  ```
  git grep -n -E "ghp_[A-Za-z0-9]{36}|github_pat_[A-Za-z0-9_]{20,}|sk-(ant-)?[A-Za-z0-9_-]{20,}|AKIA[0-9A-Z]{16}|-----BEGIN [A-Z ]*PRIVATE KEY|xox[abprs]-[A-Za-z0-9-]{10,}|AIza[0-9A-Za-z_-]{35}"
  ```
- [ ] **Fixtures are tiny made-up samples, never real transcripts.** `git diff --stat <last tag>..HEAD -- tests/fixtures` lists only small files. Open each new one and check that every line is invented.
- [ ] **No names, home paths or private emails.** `git grep -n -i -F "$USERNAME"` prints nothing, and `git log --format="%ae%n%ce" <last tag>..HEAD | sort -u` shows only GitHub no-reply addresses. A merge commit that GitHub makes for a pull request uses the account's own address unless "Keep my email addresses private" is on in GitHub's email settings.

## 2. Credential files are never opened (R8)

- [ ] This search finds them only in the deny-list in `crates/grace-core/src/paths.rs`, and in tests:
  ```
  git grep -n -E "auth\.json|\.credentials\.json|oauth_creds|google_accounts|keychain" -- crates app/src-tauri/src ui/src
  ```
  `keychain` is also in the code and tests around `keys.rs` (`providers/`, `api/providers.rs`, `config.rs`), which keeps the API keys people give Grace herself. It only ever opens Grace's own entries.
- [ ] `cargo test -p grace-core --test claude_code never_reads_credential_files` passes.
- [ ] **API keys are in the keychain only** (M5). `cargo test -p grace-core --all-features --test api key` passes: it plants a key, uses it, and looks for it in every file Grace wrote and everything her API said.

## 3. Secrets are redacted (spec §12)

- [ ] `cargo test -p grace-core --all-features redact` passes. It runs the redactor's own tests, redaction as sessions are read (`redacts_secrets_on_ingest`), and the evidence view's (`evidence_is_redacted`).

## 4. Nothing leaves the computer (R7)

Calls to an AI provider the person configured are allowed (R7). One elsewhere gets a question only after a preview (spec §12), and setting it up asks it for its list of models. All of them are in `crates/grace-core/src/providers/`.

- [ ] **No telemetry.** `git grep -n -i -E "sentry|posthog|segment|mixpanel|amplitude|analytics|telemetry" -- "*.toml" "*package.json"` prints nothing.
- [ ] **No HTTP client in the apps.** `cargo tree -i reqwest -e normal` finds nothing that uses it: it says there's nothing to print, or that `reqwest` didn't match any packages. Tauri needs `reqwest` only for Android and iOS. Grace's own is `ureq`, since M5, and `git grep -l "ureq::" -- "*.rs"` finds it only in `providers/http.rs`. If another one appears in `Cargo.lock`, find out why before releasing.
- [ ] **An AI elsewhere gets only what was shown.** `cargo test -p grace-core --all-features --test ask_grace --test providers` passes, and the end-to-end test "a cloud gets exactly what was shown, and only after a yes".
- [ ] **Every outgoing connection is local.** `git grep -n -E "TcpStream::connect|UdpSocket" -- crates/grace-core/src crates/grace-cli/src app/src-tauri/src` finds only the checks whether Ollama is running, in `discover.rs` and `providers/ollama.rs`, and the Ollama proxy's own in `ollama_proxy.rs`, where `start` refuses any address but this computer's (`it_never_leaves_this_computer`). `git grep -n -E "fetch\(|WebSocket|XMLHttpRequest|EventSource|sendBeacon" -- ui/src` finds only Grace's API client in `ui/src/lib/api.ts`, and the same search in `extension/lib` and `extension/entrypoints` only `extension/lib/grace.ts`.
- [ ] **Ollama's own servers get nothing without a yes** (M6). `cargo test -p grace-core --test ollama_proxy` passes: cloud models and web searches are held, and a request that Grace can't place isn't sent. With each large release of Ollama, look again at how it marks what runs elsewhere.
- [ ] **The Quick check asks only after a yes** (M7). `cargo test -p grace-core --test quick_ask` passes: it starts the person's own AI only with the token of the plan they saw, and sends only the prompt it showed.
- [ ] **Find the moment sends only what was shown, after a yes** (M8). It's the one place where a chat leaves unredacted: `providers/anthropic.rs::send_replay`, to the address of the Anthropic provider the person set up. `git grep -n "send_replay" -- crates app` finds it used only by tests and by `moment.rs`, which needs the token of a preview. `cargo test -p grace-core -p grace-cli moment` passes, with `without_a_yes_to_exactly_this_nothing_is_sent` and `moment_shows_what_it_would_send_and_needs_a_person`. Grace's server for AIs (`grace mcp`) has no tool for it.
- [ ] **The window can only reach Grace.** In `app/src-tauri/tauri.conf.json`, `security.csp` still limits `connect-src` to `'self'`, Tauri's IPC and `http://127.0.0.1:*`.

## 5. The local API answers only Grace (spec §12)

- [ ] **It listens on this computer only.** `git grep -n "TcpListener::bind" -- crates/grace-core/src crates/grace-cli/src app/src-tauri/src` shows only `127.0.0.1`, the Ollama proxy's `options.listen` (checked as above) and the extension's `address` (127.0.0.1:24723).
- [ ] **Its guard works.** `cargo test -p grace-core --all-features api::tests` passes (the host check, and the token's length and matching). So does `cargo test -p grace-core --all-features --test api_guard`: a page on another website is refused even with the token, and so is a request sent to another host name (DNS rebinding), while Grace's own page and window get answers. The end-to-end run passes too (`pnpm -C ui e2e`).
- [ ] **The browser extension's listener is guarded** (M6). `cargo test -p grace-core --all-features --test extension` passes: the exact host, the paired extension's origin, a token that's kept only as a hash, six digits with five tries, and nothing that deletes another program's sessions.
- [ ] **The extension asks for little** (M6). `pnpm -C extension e2e` passes: the built manifest has `activeTab`, Grace's address, `scripting` and `storage`, and no more, and the extension reaches only the tab where its icon was clicked. `extension/public/licenses.txt` covers what's built in.
- [ ] **The token stays out of logs.** It reaches the window after the `#` in the address, which browsers never send to a server, and `ui/src/lib/api.ts` moves it into session storage.

## 6. Your files change only with a backup and Undo (R12, R4)

- [ ] **Direct writes touch only Grace's own files.** Each hit of this search is a test, the shared writer in `files.rs` that the others use, or writes Grace's config, window theme, hook log or notes in Grace's folder, the project's `.grace/keep.toml`, the chats and Safe stop's notes in Grace's folder, the CLI copy there, or a private temporary copy of an Antigravity chat (`adapters/antigravity/db.rs`), which is deleted after reading. In a project, `checkpoints.rs` moves files when the person goes back, which has an undo of its own (below). Every other change goes through `changes::write`, which backs the file up and can be undone.
  ```
  git grep -n -E "fs::write\(|File::create\(|OpenOptions::new\(|fs::copy\(|fs::rename\(|fs::remove_file\(" -- crates/grace-core/src crates/grace-cli/src app/src-tauri/src | grep -v changes.rs
  ```
- [ ] `cargo test -p grace-core --test connect --test fixes` passes: writing with backups, and undo.
- [ ] **Safe stop never loses work** (M7). `cargo test -p grace-core --test checkpoints --test safe_stop` passes on Windows, macOS and Linux. Going back needs a yes to a preview, an undo checkpoint comes first, and credential files are never in one.
- [ ] **Antigravity's settings keep every byte that isn't Grace's** (M9). `cargo test -p grace-core antigravity` passes. `mcp_config.json` can hold other servers' keys: only Grace's entry is shown, and no copy is kept.
- [ ] **The memory check edits only AIs' own memory folders** (M7). `cargo test -p grace-core --test memory_check` passes: links out of them are refused.
- [ ] **Chats that Grace keeps are redacted** (M6). `cargo test -p grace-core --all-features --test extension --test ollama_chats --test ollama_proxy` passes.

## 7. Grace's hook and server can't be turned against you (M2, M4)

- [ ] `cargo test -p grace-core --test claude_settings --test hook` passes. Claude Code runs only Grace's own CLI, from Grace's folder, quoted so a path with a space or `&` stays one path (`command_quotes_a_path_with_spaces`). The hook only answers allow or refuse; it never runs the call itself.
- [ ] **A project's own files can't lead Grace astray.** `cargo test -p grace-core --test project_files --test quick_ask` passes: links, files that aren't plain text, and programs or addresses that a project's settings name. `git grep -n "\.tmp\"" -- "crates/*.rs"` finds temporary files only in `files.rs`, in `sidecar.rs` (Grace's own folder) and in tests. New code starts git through `process::git`, and reads a project's files through `files.rs`.
- [ ] `cargo test -p grace-core --test ask --test mcp` passes. An AI can ask Grace only after a yes, for each AI. It can add a decision (which has Undo), a task or a report, but not change a rule or remove anything, and secrets are taken out of what it saves. Claude Code's private settings are never shown, and never copied into Grace's folder.

## 8. Dependencies stay free and known (R16, R6)

- [ ] `node scripts/check-licenses.mjs` passes, and CI's `cargo deny check licenses` is green.
- [ ] `node scripts/licenses.mjs` passes, so everything that ships has its license text on the About page.
- [ ] **Every new dependency was approved.** `git diff <last tag>..HEAD -- Cargo.toml "*/Cargo.toml" "*package.json"` adds only dependencies (or features of them) that STATUS.md or the approved milestone plan records, with their size and license.
- [ ] **No known vulnerabilities.** `cargo deny check advisories` and `pnpm audit --prod` report none, or each finding is listed under **Dependency findings** with why it can't reach Grace. Install cargo-deny once with `cargo install cargo-deny --locked`. It checks every platform, Tauri's mobile-only crates included; `cargo tree -i <crate> -e normal --target <triple>` shows whether a crate ships on Windows, macOS or Linux. CI doesn't run this check yet (see Known gaps).

## 9. The release itself

- [ ] CI built the installers from the tagged commit, within the size budget (`scripts/check-sizes.mjs`). The CLI inside the app was built from the same commit: `beforeBuildCommand` in `app/src-tauri/tauri.conf.json` runs `scripts/prepare-sidecar.mjs`.
- [ ] The Mac job's signature check passed, for both kinds of Mac. The free "ad hoc" signature is enough. Without a valid one, a Mac with an Apple chip can call a downloaded Grace damaged and give no way to open her.
- [ ] Until signing is set up, the release notes say the installers aren't signed and how to open them anyway (`releaseBody` in `.github/workflows/release.yml`).

## Known gaps

What spec §12 asks for that isn't built yet. At each release, check that none has become urgent.

- **Forget this session or project.** Spec §12 says Grace offers it. It isn't built yet.
- **Checking dependencies for known vulnerabilities in CI.** CI checks licenses only, so section 8's vulnerability check runs by hand. Adding it to CI needs an `[advisories]` section in `deny.toml` that ignores each finding that can't reach Grace, with its reason.
- **Signed installers and signed updates.** Windows signing waits for the SignPath Foundation (Queue item 4), and Grace has no updater yet.

## Dependency findings

Known vulnerabilities in Grace's dependencies at the last check (section 8), and whether each can reach Grace. Last checked on 2027-01-01, on the branch that joins M6 to M8: three new ones in zbus, and the others as for `0.3.0`.

| Advisory | Crate | Can it reach Grace? | Fix |
|---|---|---|---|
| RUSTSEC-2026-0009 | time 0.3.45 | No: it needs RFC 2822 parsing, and none of the five crates that use `time` (cookie, plist, mac-notification-sys, tauri-codegen, tauri-plugin-notification) parses that format. | time 0.3.47, which the workspace's `rust-version` (1.89) now allows. The update is still to do |
| RUSTSEC-2026-0194, RUSTSEC-2026-0195 | quick-xml 0.38.4 | No: only `plist` uses it, to read Grace's own `Info.plist` on macOS, and `plist` uses neither `attributes()` nor `NsReader`. | None yet: plist 1.8.0 needs quick-xml 0.38 |
| RUSTSEC-2026-0459 | libsqlite3-sys 0.38.2 (SQLite 3.53.2) | Not in practice: it needs Grace to open a crafted database and `-wal` pair, but Grace opens only its own `~/.grace/grace.db`, so an attacker would already need to write in Grace's folder. | None yet: rusqlite 0.40.2 needs libsqlite3-sys 0.38 |
| RUSTSEC-2026-0724 | zbus 5.13.2 | Only on Linux, and only as a nuisance: another program running as the same person could cut Grace off from the desktop's messages. Until she's restarted, her notifications would stop, and opening her again wouldn't bring her window back. It gives access to nothing. | zbus 5.19.1, which adds a crate, `zcheapstr`, and waits for the maintainer's OK. The workspace's `rust-version` (1.89) allows it |
| RUSTSEC-2026-0740, -0741, -0752 | zbus 5.13.2 and zvariant 5.9.2 | Found on 2027-01-01. Only on Linux, and like the one above: a program running as the same person could use up Grace's memory or cut her off from the desktop's messages. `main` has these too. | zbus 5.19.2 or later, which needs the same OK |

Withdrawn by its authors, with no known vulnerability: field-offset 0.3.6, found on 2026-12-28. Only the Linux app uses it, through gtk. 0.3.8 fixes it, and the workspace's `rust-version` (1.89) now allows it. The update is still to do.

Fixed on 2026-12-11 by updating serde_json to 1.0.157: RUSTSEC-2026-0650, which let one crafted transcript line crash Grace's scan (see Runs), and RUSTSEC-2026-0649 and RUSTSEC-2026-0659, which couldn't reach Grace. The same `cargo update` replaced versions their authors had withdrawn: serde, serde_core and serde_derive 1.0.229 (now 1.0.230) and pin-project-lite 0.2.18 (now 0.2.19).

## Runs

| Date | Commit | Result |
|---|---|---|
| 2026-12-10 | `c928803`, a dry run during M2's review | Every search passes (sections 1, 2, 4, 5, 6, 8 and 9): the secret-shaped strings are fake test values, the six new fixtures are invented, and the two dependency changes (`globset`, serde_json's `preserve_order`) are in the approved M2 plan. The license script passes. Not run: the tests (the review's own runs cover them) and the vulnerability checks. Four known gaps. |
| 2026-12-11 | `f70664d`, section 8's vulnerability check only | `pnpm audit`: no known vulnerabilities in 245 packages, 28 of which ship. `cargo deny check advisories` (cargo-deny 0.22.3): 7 vulnerabilities in 4 crates, and 4 yanked versions, all under Dependency findings. One reaches Grace: RUSTSEC-2026-0650 in serde_json, shown by crashing `grace sessions` with one made-up transcript line. The release needs serde_json 1.0.157 first. |
| 2026-12-11 | `f70664d` with serde_json 1.0.157 | After updating serde_json, serde and pin-project-lite (only `Cargo.lock` changed), `cargo deny check advisories` finds 4 vulnerabilities in 3 crates and no yanked versions, all under Dependency findings, and none reaches Grace. serde_json now refuses a raw value nested inside another, so the made-up line costs the scan one bad line, and `grace sessions` lists its session. The hook would log such input as unreadable and let the call through, as it does with anything it can't read. `survives_a_line_built_to_overflow_the_stack` in `crates/grace-core/tests/claude_code.rs` overflowed the stack on 1.0.154 and passes on 1.0.157. The license checks, the Rust checks (267 tests) and the desktop app check pass. |
| 2026-12-11 | `8a1c5d2`, the `v0.2.0` release commit, on `e1ee4b4` | Passes, with one item the maintainer settled before the tag. Section 1: the secret-shaped strings are fake test values, the six new fixtures are invented, and the username appears nowhere; but the two merge commits GitHub made for pull requests #1 and #2 (`c7ebc45`, `e1ee4b4`) have a personal email address as their author, since the account's email privacy setting is off. Every other commit since `v0.1.0` uses the no-reply address. The maintainer chose to leave them, since changing them means rewriting `main`. Sections 2–8 pass: the searches, the checklist's tests, the Rust checks (267 tests), the desktop and UI checks, end to end (20), the licenses, `pnpm audit` (nothing found) and `cargo deny check advisories` (the 4 findings above, none of which reach Grace). Both speed budgets hold. Section 9, once tagged `v0.2.0`: each installer job built from `8a1c5d2`, with the CLI inside built in the same job by `prepare-sidecar.mjs`, and each installer is within budget (Windows 6.99 MB, macOS 17.12 MB, `.deb` 9.53 MB; the AppImage, 83.94 MB, isn't budgeted). The draft release's notes say the installers aren't signed and how to open them. |
| 2026-12-28 | `86a64e1`, the `v0.2.1` release commit, on `7c791d7` | Passes. Nothing under `crates` or `app`, and nothing in `Cargo.lock`, has changed since the tests ran on `29e819c`. Section 1: no new secret-shaped strings or fixtures, the username appears nowhere, and every commit since `v0.2.0` uses the no-reply address. Sections 2–7: the searches find only what they should, with one new file of Grace's own (`window_theme.rs` writes `~/.grace/window-theme`), and the Rust checks pass (270 tests), the checklist's own tests among them. Section 8: one new dependency, `tauri-plugin-single-instance` 2.4.5 (Apache-2.0 or MIT), which the maintainer approved on 2026-12-18. It talks only to a running Grace on the same computer: a window message on Windows, a socket file on macOS, D-Bus on Linux. The license script passes, `pnpm audit --prod` finds nothing, and `cargo deny check advisories` finds the four known vulnerabilities and a new one in zbus (Dependency findings), a nuisance at most, on Linux. The desktop app's lint, the UI checks (87 tests) and end to end (28) pass. Section 9 passes: each installer job built from `86a64e1` and is within the size budget (Windows 6.96 MB, macOS 17.10 MB, Linux `.deb` 9.65 MB), the CLI inside the Windows one says 0.2.1, and the release notes say the installers aren't signed and how to open them. |
| 2026-12-29 | `6ac178f`, the `v0.3.0` release commit, on `29c4108` | Passes, with one address that stays, as for `v0.2.0`. Section 1: the only new secret-shaped string is a made-up key in the tests, with letters and digits counting up, there are no new fixture files, and the username appears nowhere. Every commit since `v0.2.1` uses the no-reply address, except the merge commit GitHub made for pull request 5 (`0879764`). It has the same personal address as M2's two, from before the account's email privacy was on (Queue item 7), and changing it would mean rewriting `main`. Sections 2–7: the searches find only what they should, with one new file of Grace's own (`briefs.rs` writes the notes in `~/.grace/briefs`), and the checklist's own tests pass, among 351 Rust tests. Section 8: no new dependency; the license checks pass, `pnpm audit --prod` finds nothing, and `cargo deny check advisories` finds the same five known vulnerabilities and one withdrawn crate as for `0.2.1` (Dependency findings). The desktop app's lint, the UI checks (131 tests) and end to end (32) pass. Section 9 passes: every installer was built from `6ac178f` and is within the size budget (Windows 7.25 MB, macOS 17.96 MB, Linux `.deb` 10.04 MB), the CLI inside the Windows and Mac ones says 0.3.0, and the release notes say the installers aren't signed and how to open them. The Mac one came from a one-time job, on an Intel Mac and signed "ad hoc" (STATUS, M3 progress). |
| 2026-12-31 | `ad483d2`, a dry run at the end of M4 | The searches pass (sections 1, 2, 4, 5, 6 and 8): the secret-shaped strings are fake, the four new Codex fixtures are invented and hold 109 lines in all, the username appears nowhere, and every commit since `v0.3.0` uses the no-reply address. The tests of sections 2, 3, 5, 6 and 7 pass, as part of the whole suite. Section 8: two new direct dependencies, `webview2-com` and `windows`, came with pull request 9, and M4 added none. Not run: the vulnerability checks, and section 9, which is for a release. |
| 2027-01-01 | the branch that joins M6, M7 and M8's engine parts, a dry run of sections 1 to 8 | The searches pass: the secret-shaped strings are fake, no fixture files are new, and every commit uses the no-reply address. The new local connections and listeners are the Ollama proxy's and the browser extension's, as sections 4 and 5 now say. The tests of sections 2 to 7 pass, as part of the whole suite. Section 8: no new Rust dependency, and for the browser extension `wxt` as the only new package. The license checks and `pnpm audit --prod` pass, and `cargo deny check advisories` finds the five known ones and three new ones in zbus (Dependency findings). Not run: section 9, which is for a release. |
| 2027-01-02 | the branch that joins the screens, M8, the Scoreboard and Antigravity, a dry run of sections 1 to 8 | The searches pass: no fixture files are new, and every commit uses a no-reply address. The one new place where data leaves is Find the moment's `send_replay` (section 4). Two reviews by fresh eyes found eight problems in the joined code, all fixed (STATUS, "The second join"). Section 8: `notify-rust` is named as a dependency on Linux, which Tauri's plugin already brought; no package is new. The license checks pass. Not run: the vulnerability checks, and section 9, which is for a release. The findings of the separate security review of `main` are fixed in a session of their own. |
