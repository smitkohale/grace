# Grace: handoff for the next session

*Written 2026-12-03, at commit `fdc7777` on `main` (35 commits). The working tree is clean and everything is pushed.*

Read this first in a new session, then `docs/STATUS.md`, which is the living record and the work queue. `CLAUDE.md` and `AGENTS.md` (rules R1–R16) load on their own, and so do Claude's memory notes for this project.

---

## 1. Where Grace stands

Grace is a free, local-first app for people who work with many AIs. You write your rules once; Grace carries them to every AI, proves with no AI whether each one received them, and investigates when a rule breaks (spec §1).

| Milestone | Share of plan | State |
|---|---|---|
| M0 Foundation | ~10% | **Built.** Waiting on the maintainer's install test and mascot review. |
| M1 Rules + delivery check | ~14% | **Built**, tagged `v0.1.0`. Waiting on the maintainer's hands-on checks (§6A). |
| M2 Why it broke | ~12% | **Next.** Plan first, then wait for the maintainer's OK (R2). |
| M3–M9 | ~64% | Not started. Private alpha after M2, public beta after M3, launch after M4. |

That's about 24% built. Grace's core promise works end to end:

- You set up rules in the app; Grace writes them into AGENTS.md, with undo.
- After every compaction Grace checks each rule with no AI and shows the transcript line as proof.
- It notifies once from the tray when a pinned rule is lost.

**Releases:** all are private drafts on GitHub; nothing is published yet.

| Tag | Installers | Notes |
|---|---|---|
| `v0.1.0` | Windows 4.14 MB, macOS 10.21 MB | No Linux build (see §6B) |
| `v0.0.2` | Windows, macOS, Linux `.deb` and `.AppImage` | M0 plus the accessibility fixes |
| `v0.0.1` | — | Draft deleted at the maintainer's request; the tag stays |

**Checks:** CI is green on every push up to `64145c1`; the run for `fdc7777` (docs only) was still queued when this was written. Tests: 112 Rust tests plus 1 release-mode speed test, 30 UI unit tests, and 12 end-to-end tests. Lint and license checks are clean.

---

## 2. What was built, in order

**M0 Foundation** (commits `bfc94ba` → `0f871b1`)

- **Engine** (`grace-core`):
  - an event model, and redaction of keys, tokens and emails before anything is stored;
  - a Claude Code transcript reader that is incremental and drift-tolerant (100 MB parses in about 1 s);
  - a SQLite store (WAL mode, migrations);
  - tool discovery for Claude Code, Codex, Antigravity, Ollama and Cursor, without ever opening credential files;
  - a local API on 127.0.0.1 with a token, an origin allowlist and a Host check.
- **CLI:** `grace doctor`, `grace sessions`, `grace serve` (the web UI without the desktop app).
- **UI** (React): onboarding steps 1–2, the Sessions list and session detail, light and dark themes, and the DESIGN.md tokens.
- **Grace the mascot:** a live, interactive three.js model, built by a Blender script from measurements of `assets/brand/grace-mascot.png`. Stills and the app icon are rendered from the same model.
- **Desktop app:** a Tauri 2 shell running the API in-process.
- **CI, releases and accessibility:**
  - CI on 3 OSes, plus license and size checks, and draft-release installers on `v*` tags;
  - an accessibility pass with automated WCAG checks;
  - GPU-memory leak fixes in the mascot;
  - window zoom with Ctrl or Cmd and + or −.

**M1 Rules and delivery check** (commits `ec5d205` → `fdc7777`; task list in `docs/plans/m1.md`, all ticked)

1. **Rules:** `.grace/keep.toml` (hand edits survive), importing rules from AGENTS.md and CLAUDE.md, Grace's managed block in AGENTS.md, and the commands `grace init`, `grace keep add|list|sync`, `grace decide`.
2. **Change history:** every file Grace writes is backed up; `grace changes` lists them and `grace undo` restores exact bytes, refusing if the file changed since.
3. **Evidence reader (parser v2):** a blob index read from line prefixes, requests rebuilt from `base`/`keep`/`tail`, and instruction file text read back by line.
4. **The delivery check:** each rule is classed as reached, cut short, changed or lost at each context change, and CLAUDE.md shadowing AGENTS.md is flagged. `grace manifest` exits 1 when a pinned rule is lost.
5. **API:** projects, rules, the delivery check, connect (preview, then apply), and changes with undo.
6. **UI:** setup steps 3–4, Projects with a Rules tab and status cubes, and Connections with Undo.
7. **Live mode:** a file watcher that triggers a rescan and a check, one notification per lost pinned rule, the tray, and closing the window to the tray.
8. **Shipping:** an end-to-end test of the whole rules flow, docs updated, and the `v0.1.0` tag.

---

## 3. Key decisions and why

| Decision | Why | Recorded in |
|---|---|---|
| Rust engine and CLI, Tauri 2 desktop, React + TypeScript UI | Fast hooks, small installers, one UI for the app and `grace serve` | Spec §6, R3 |
| Free only: permissive licenses, free CI and hosting, no paid services | The maintainer: "people will use this not just me" | R16, spec §4.9; CI runs `cargo deny` and `scripts/check-licenses.mjs` |
| Local-first: no telemetry, network only to configured AI providers | Privacy | R7, spec §4.2 |
| The mascot is a live, interactive 3D model that must look "exactly the same" as the master render | The maintainer's explicit request | DESIGN §5, memory notes |
| Window RAM budget raised from 200 to 250 MB | Live 3D adds about 45 MB; WebView2 alone uses about 170 MB. The maintainer chose this over using stills. | Spec §11 |
| No AppImage after 0.3.0; Linux gets the `.deb` | It carries GPL and LGPL system libraries, without their full texts | R16, STATUS Decisions, `scripts/check-sizes.mjs` |
| Public repo `smitkohale/grace`, Apache-2.0 | Free CI, Pages and Windows signing need a public OSI-licensed repo | STATUS Decisions, ADR 0001 |
| Windows signing through the SignPath Foundation (later); macOS unsigned, with "Open Anyway" | Both free; Apple's signing costs $99 a year | Spec §10 |
| Live checks come from a file watcher, not Claude Code hooks (M1) | Same result, and nothing in the user's Claude Code settings changes | Spec §8.2, M1 plan |
| Hooks and the CLI sidecar (`~/.grace/bin`) move to M2 | M2's "Fix it" needs hooks first | Spec §7.2, §9 |
| Connect (M1) = Grace's AGENTS.md block, plus an `@AGENTS.md` line in CLAUDE.md | Claude Code skips AGENTS.md when a CLAUDE.md applies | Spec §9, DESIGN §2 |
| Closing the window destroys the web view; Grace stays in the tray | The web view is most of the memory: 5.5 MB in the tray against 150 MB open | Spec §7.2, DESIGN §3 |
| Request blobs exist only for messages that aren't already chat entries; missing ones are counted, not errors | Seen on real data (792 blobs for 5,156 referenced messages); rule text arrives in the injected messages | Spec §7.6 (R14) |
| Delivery classes: exact after normalizing → reached; a line ending in at least the first half of the rule → cut short; a line at least 75% similar → changed; otherwise → lost | Deterministic, and explainable in plain words | `crates/grace-core/src/manifest.rs` |
| Hash routing; Skip to content is a button | A `#main` link would change the route | `ui/src/components/AppShell.tsx` |
| One task at a time; plan, then the maintainer's OK, then build; test-first | The maintainer's working style; R2, R13 | Memory notes, AGENTS.md |

---

## 4. The code today

```
crates/grace-core/src/
  event.rs, redact.rs, timefmt.rs, paths.rs, fingerprint.rs   basics
  adapters/claude_code.rs   transcript reader (PARSER_VERSION = 2: blob index, request base and tail hashes)
  store/                    SQLite; migrations v1–v5 (sessions, events, boundaries, drift,
                            changes, blobs, rule_deliveries, alerts). Never edit a released migration.
  scan.rs, discover.rs, config.rs
  keep.rs                   rules file, import, managed block, @AGENTS.md import, suggestions
  changes.rs                writes with backup; undo (exact bytes; refuses after outside edits)
  evidence.rs               instruction text and rebuilt request messages, read back from transcripts
  manifest.rs               the delivery check, classify(), save() and saved()
  live.rs                   new_alerts() (once per problem), watch() (debounced)
  api/mod.rs, api/rules.rs  local HTTP API; errors answer 400 or 409 with a plain message
crates/grace-cli/src/       main.rs (commands), rules.rs (init, keep, decide, manifest, changes, undo), output.rs
app/src-tauri/src/main.rs   desktop: in-process API, tray, watcher, notifications, close to tray
ui/src/
  routes/   Welcome, FindTools, YourRules (step 3), ConnectStep (step 4 and project connect),
            Projects, ProjectPage (Rules tab), Connections, Sessions, SessionDetail
  components/  AppShell, OnboardingLayout, RulesPicker, ConnectPanel, StatusCube, ToolCard, ui/*
  lib/      api.ts (every endpoint), useScan, usePageTitle, theme, time
  mascot/   GraceMascot, scene.ts (three.js), motion.ts, GraceGlyph
  strings/en.ts   every UI string
ui/e2e/     rules.spec.ts (runs first), accessibility.spec.ts, onboarding.spec.ts, contrast.ts,
            serve.mjs (a temp home with a real project folder)
tests/fixtures/claude_code/   synthetic only, project "Maple & Moss":
            basic, compaction, delivery (R2 lost at line 17), shadowing, model_switch, resume, secrets
scripts/    check-sizes.mjs, check-licenses.mjs
.github/workflows/   ci.yml (7 jobs), release.yml (tauri-action v1 builds draft installers)
```

**API endpoints:**
- `/api/health`, `/api/doctor`, `/api/config`, `/api/scan`
- `/api/sessions`, `/api/sessions/{id}`, `/api/sessions/{id}/manifest`
- `/api/projects`, `/api/projects/{id}/rules` (GET and POST), `/api/projects/{id}/rules/setup`, `/api/projects/{id}/rules/{rule_id}` (PUT)
- `/api/projects/{id}/manifest`, `/api/projects/{id}/connect` (GET previews, POST applies)
- `/api/changes`, `/api/changes/{id}/undo`

**CLI commands:** `doctor`, `sessions`, `serve`, `init`, `keep add|list|sync [--yes]`, `decide`, `manifest [--session] [--json]`, `changes`, `undo <id>`.

---

## 5. Running and checking

The commands are in `AGENTS.md` under "Commands". In short:

- **Rust:** `cargo fmt --all --check && cargo clippy -p grace-core -p grace-cli --all-targets -- -D warnings && cargo test`, and `cargo clippy -p grace-app -- -D warnings` for the desktop app.
- **UI:** `pnpm -C ui lint && pnpm -C ui test`.
- **End to end:** `cargo build -p grace-cli && pnpm -C ui build && pnpm -C ui e2e`. Locally it uses Edge; CI uses Chromium.
- **Desktop app in dev:** `pnpm -C app tauri dev`. Or run Vite on 5173 plus `target/debug/grace-app.exe`, with a scratch `GRACE_HOME` and `CLAUDE_CONFIG_DIR` so real data stays untouched.

**Releasing:**

1. Bump the version in four places: `Cargo.toml` (workspace), `app/package.json`, `app/src-tauri/tauri.conf.json` and `ui/package.json`. Then run `cargo update --workspace`.
2. Commit, push, and wait for green CI.
3. `git tag -a vX.Y.Z`, then push the tag. `release.yml` builds the draft installers and checks their sizes.
4. Once it's public, put its number and its installers' checksums in `scripts/try-app/released.mjs`. The trials then update from that version. The README's links change too: the Linux file is called `grace-app_X.Y.Z_amd64.deb` after 0.3.0.

---

## 6. Unfinished, broken and unverified

**A. Needs the maintainer** (STATUS Queue, "Close M0 and M1")

1. Install `Grace_0.1.0_x64-setup.exe` from the `v0.1.0` draft.
   - In a fresh Windows account: reach the Sessions list in under 2 minutes with no terminal. This is M0's done-when.
   - In their own account, on a real project: set up rules and Connect. Then check that a notification appears when a pinned rule is lost at a compaction, that closing to the tray and reopening works, and that Ctrl and + zooms.
2. Review live Grace against the master render.
3. Publish a release, and update the README's "Not ready to install yet" line.
4. Apply for SignPath once a release is public.

**B. Broken or limited**

- **No Linux installers in `v0.1.0`.** Tauri's tray feature needs an appindicator library at packaging time. Fixed in `release.yml` (`64145c1`), but untested until the next tag. Tag `v0.1.1` to verify, after bumping the version.
- **Clicking a notification opens nothing.** The notification plugin has no click event on desktop. The tray's status line names the problem instead.
- **One stall in the end-to-end rules flow.** It stalled once at the Projects link on a cold start and didn't happen again in 4 runs. Watch for it in CI.
  - *Likely cause, found later on 2026-12-03:* a database race when two connections first open or write the store. The same symptom failed CI on `2ba459b`. See STATUS Queue item 5.

**C. Gaps and small follow-ups** (not in M1's scope, or deferred)

- Rules can't be **deleted** in the app or the API; there is add, edit and pin only.
- **Decisions** (`D1`, `grace decide`) are stored but not shown in the UI.
- Rule **`applies_to`** path globs are read but not used by the check. `globset` is approved but not added.
- Setup step 3 lists only **folders that have sessions**; there is no folder picker. That would need the Tauri dialog plugin, a new dependency (ask first, R6).
- **Notifications can't be turned off** in settings; the tray only has Pause.
- **Backups are never pruned.** DESIGN §1 says undo lasts 30 days.
- The **tray icon** is the app icon, not DESIGN §5's flat eye glyph.
- **Docs:** `CHANGELOG.md`, `docs/ARCHITECTURE.md` and a README demo GIF are still to write.
- **Before the private alpha:** the website (Astro on GitHub Pages), auto-update, and an in-app "Send feedback" button.
- **Not started:** `site/`, `plugins/`, `extension/` (M4–M6).

**D. Not measured yet:** cold start time (budget 1 s), and hook run time (M2, budget 30 ms p95).

---

## 7. Where to continue

1. **The maintainer's checks** with `v0.1.0` on Windows (§6A). Fix whatever they find first, one task at a time.
2. **Plan M2, "Why it broke"**, in plan mode. Read spec §8.3, DESIGN §3 ("Why it broke") and §4 (verdict labels), and `docs/STATUS.md` first. Then wait for the OK (R2). The likely scope:
   - **Finding violations:** deterministic checks on tool calls (`bash_forbid`, `path_forbid`, `text_forbid`, `require_before`), and a "This broke a rule" flag on any turn (`grace flag`).
   - **Verdicts with no AI:** Never loaded, Lost at a context change, Lost in hand-off, Cut short, Overridden, Safety check didn't fire, Ignored. Each carries evidence lines and a confidence level.
   - **Fix it, with undo.** For "Lost at a context change", re-send pinned rules after compaction through a SessionStart(compact) or PostCompact hook. That brings in hooks and installing the CLI sidecar to `~/.grace/bin`, both moved here from M1. Make the hook command work from PowerShell and cmd too.
   - **Outputs:** an incident report (`.grace/incidents/`), a regression test (`.grace/tests/`), and the commands `grace why`, `grace incidents`, `grace test`.
   - **The Why it broke screen:** one sentence, the moment on a timeline, Fix it, Show evidence.
   - Consider folding in small M1 gaps: deleting a rule, showing decisions.
3. **Tag `v0.1.1`** when convenient, to verify the Linux installer fix.

---

## 8. Working notes for Claude (lessons from this session)

- **Backslashes in shell scripts:** in this setup, Python run through a Bash heredoc receives `\\` as `\`, which corrupts `\n` and Windows paths. Write code with the Write and Edit tools, or use `chr(92)`.
- **The PowerShell tool ends processes it started** when the command finishes. To start the desktop app and measure it, do both in one command.
- Run long work with `run_in_background` and wait for the notification; never poll.
- **Real transcripts:** read-only, and print only entry types and line numbers. Never commit them (R9). Fixtures are synthetic: project "Maple & Moss".
- **Driving the desktop app:** set `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9222`, then use Playwright `connectOverCDP` from a scratch script. Count memory as the private working set of `grace-app` plus its `msedgewebview2` child processes.
- **This machine:** 7.7 GB RAM and Iris Xe graphics. Don't run cargo builds in parallel; CI builds the release installers.
- **The public repo:** no personal names, emails or local user paths in anything committed. Commits use the GitHub no-reply address and end with the Co-Authored-By trailer.
- When the store schema changes, `tests/store.rs` asserts the new schema version (5 now). Bump `PARSER_VERSION` when parsing changes, so stored sessions are re-read.
- **End-to-end order:** Playwright projects run the rules flow first, against a fresh project. The other specs reuse the server it leaves behind; the accessibility setup adds rules only if they're missing.
