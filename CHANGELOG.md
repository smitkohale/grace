# Changelog

What changed in each version of Grace, newest first. Versions before 0.2.0 were draft releases for testing, and were never published.

## Not released yet: Everywhere, Safety, Find the moment, the Scoreboard and Antigravity

Carry your rules to web chats and Ollama, go back when an AI breaks your files, find the point where an AI went wrong, see which AIs kept your rules, and use Antigravity too.

### Added

- **Continue in ChatGPT, Claude or Gemini:** see the text and what was left out, then copy it. **About you,** on Connections, adds a few lines about you to it.
- **The browser extension** puts that text into the chat box, and saves a chat when you ask. Pair each browser on Connections. It isn't in the Chrome Web Store yet.
- **Ollama through Grace:** she keeps those chats, names the rules a model doesn't get, and asks before a model on Ollama's own computers is used. Off until you turn it on.
- **Delete a chat** that Grace keeps.
- **Memory check:** Grace tells you when an AI's own notes go against your rules, and takes them out with Undo.
- **Quick check** asks an AI whether it still knows your rules, with the questions and the cost shown first.
- **Safe stop:** keep a way back in a project. Grace keeps a copy of your files when an AI session starts and before a risky command, shows what would change, and brings them back with Undo. Off until you turn it on. An AI can ask you for it, but only you can go back.
- **Find the moment:** when an AI broke a rule in Claude Code, see from which point in the chat it was going to. Grace asks the same AI again from earlier points, with your own Anthropic API key. You see what's sent, passwords included, what it costs and the limit, and say yes first. Stop whenever you like. While she looks, the tray says how far she is, and a notification tells you when she's done.
- **The Scoreboard,** under Suggest an AI: how well each AI kept your rules, with the sessions behind every number.
- **Antigravity:** Grace can read its chats, from its app, CLI and IDE. She's off for it until you say yes. She checks whether your rules reached it, but it keeps only its last request, so for earlier turns she says "Couldn't check". You can carry on from Antigravity in another AI, and the other way round.
- **Experimental, not tried in the real app:** blocks in Antigravity, and letting it ask Grace.
- **Notifications open the page they're about** when you click them, or when you open Grace within five minutes.
- **A user guide** in everyday words, in [`docs/guide/`](docs/guide/README.md).
- **Grace checks her own fixes:** after she fixes a problem, she looks by herself whether the fix still holds. If it doesn't, she tells you once, and you can fix it again from there.
- **CLI:** `grace pack`, `grace proxy ollama`, `grace memory`, `grace quick-check`, `grace safe-stop`, `grace checkpoints`, `grace moment` and `grace scoreboard`.

### Changed

- After this update, an older Grace can't open her data any more. Nothing is lost, and updating again brings it back.
- **More care with what a project brings:** Grace checks its files, links and AI settings first. She adds your rules only when AGENTS.md and CLAUDE.md are plain text inside the project, and the Quick check asks nothing in a project with unusual AI settings.

### Fixed

- "From your projects" counted hand-offs that nobody had answered, counted some for the wrong AI, and counted context changes twice in some older Codex chats.
- A rule's text on the Rules tab shrank to a few letters a line in a narrow window.
- Passwords in quotes inside a tool call weren't always hidden.
- Grace's test of her own safety check is stricter about what it starts.
- When an AI had opened a project through a link or one of Windows' short names, a terminal command such as `grace tasks` could work on the project you used last.
- On Ubuntu and Debian, a system update could put another program in Grace's place: a tool for drawing charts that's also called `grace`, with a higher version number. Grace's package is called `grace-app` now. Installing it over 0.3.0 replaces the old one and keeps your data.
- On Windows, updating or uninstalling Grace while she was in the tray took half a minute longer than it should, because she didn't end when Windows asked her to. Updating from 0.3.0 still takes that long, as it's the old version that has to end.
- On a Mac, opening Grace again from the Dock, Launchpad or Finder did nothing once her window was closed. It brings her window back now.
- On Linux, when other programs had used up the number of folders a computer can watch, Grace checked your sessions once and never again, and didn't say so. Now her tray says so, she looks once a minute, and she watches again as soon as there's room.
- While several AIs wrote without a pause, Grace checked nothing. She now does after 30 seconds at the latest.
- When Grace's window couldn't open, for example on Windows without WebView2, a click on her did nothing. She now tells you why, and what to do.

## Not released yet: Ask Grace and Suggest an AI

Ask Grace about your work on any screen, and see which AI suits a job. It works with no AI at all.

### Added

- **Ask Grace,** on every screen (Ctrl or Cmd and K). She looks in your own sessions, tasks, rules, decisions and problems, and links to where she found it. Without an AI you get what she finds. With one, it puts that into words, marked "Model opinion".
- **Your choice of AI:** none, one on your computer through Ollama, or one with your own API key: Gemini, Groq, OpenRouter, Anthropic, OpenAI, or any address that works the OpenAI way. Setup asks once, with "No AI" picked, and you can change it on Connections.
- **You see what leaves your computer first.** Before a question goes to an AI elsewhere, Grace shows exactly what goes out, with secrets hidden. It goes when you press Send.
- **Keys stay in your computer's own keychain,** never in a file, and go only to the AI they belong to.
- **Tasks from the chat.** Ask Grace to add, finish or reword a task. When an AI proposes one, nothing changes until you press it, and there's an Undo.
- **Suggest an AI:** say what you want to do, and see up to five that suit it. Each shows the facts, with their source and the day they were checked, and how that AI's tool did in your own projects. "Runs on my computer" shows only the ones that fit in this computer's memory.
- **CLI:** `grace chat` and `grace suggest "fix a bug" --free --local`.

### Changed

- Grace reads your sessions again once after this update, so she can search them.
- After this update, an older Grace can't open her data any more.

### Fixed

- `grace serve` from an installed Grace opened a page that said her web UI isn't built yet. It now opens Grace.

## Not released yet: Hand-off

Start in Claude Code, carry on in Codex, and see that your rules came along. Grace now reads Codex too, and shows where a rule got lost between the two. None of this uses AI.

### Added

- **Codex.** Grace reads the sessions Codex keeps on your computer, and does for them what she does for Claude Code: which rules arrived, why one broke, your tasks and where you left off. If you already use Grace, it's off until you say yes: Home offers it in one line, and it names the folder she'd read.
- **Continue in Codex, or in Claude Code,** on Home and on a project's page. Grace opens the other app with a short note about where you left off, and you press Enter there. She copies the note too, in case it isn't filled in. If your rules wouldn't arrive, she offers to add them first and shows the change.
- **What arrived.** Once the new chat has started, Grace says so: "Codex received 5 of 5 rules, and your note". The Overview shows both sessions with the hand-off between them.
- **Lost in hand-off.** When a rule reached the first AI but not the second, and the second one broke it, Grace shows the line in each chat. Fix it adds the rule to AGENTS.md, and you can undo it.
- **Why a rule never reached Codex:** it's only in CLAUDE.md, an AGENTS.override.md hides it, AGENTS.md is too long, or Codex doesn't trust the folder.
- **Blocks, pinned rules and the note at the start** work in Codex too. Grace shows you her entry in Codex's settings first. Then you press Trust in Codex once.
- **Who can ask me,** on Connections: let Claude Code or Codex look up your rules and where you left off, save a decision or a task, and report a broken rule. It's off until you turn it on, and you can undo it.
- **"Not on record":** when a chat's file doesn't say whether a rule arrived, Grace tells you so and doesn't guess.
- **About Grace**, at the bottom of the sidebar: which version you have, and the license of every font, library and other part Grace is built with. Earlier versions didn't carry these texts.
- **CLI:** `grace handoff --to codex` hands off from the terminal, and `grace mcp` is what the AIs ask through.

### Changed

- Grace reads every Claude Code session again once after this update.
- After this update, an older Grace can't open her data any more.
- **Crash reports stay on your computer (Windows).** If the part of Windows that draws Grace's window crashed, its report could go to Microsoft with some of what was open, when Windows was allowed to send optional diagnostic data. Grace now turns that off. The README's Privacy section says where the reports are.

### Fixed

- When two checks ran at the same moment, a session could be saved twice, and its problems counted double. The first check after this update puts that right.
- When Claude Code's sessions folder, or part of it, couldn't be read for a while, those sessions left Grace's list and nothing said so. Now they stay, and Grace names the folder.
- With two blocks on in one project, undoing the first one could switch the second one off too.
- Pressing Skip setup right after Continue could still take you to the next setup step. Now you stay on Home.

### Removed

- **The Linux AppImage.** It carried parts of Linux whose licenses don't fit Grace's rule for what she ships. On Ubuntu or Debian, use the .deb. There's no download for other kinds of Linux yet.

## 0.3.0: Where you left off (2026-12-29, early preview)

Open Grace, and Home says where you were in every project: what you last asked, what's left to do, and what to do next. None of this uses AI.

### Added

- **Home.** It's the first thing you see. Grace says whether every rule reached your AIs today, and names each thing that needs a look. Below that is a card for each project from the last 30 days: the last session, what you last asked, the files it changed, open tasks and problems, uncommitted changes, and one suggested next step.
- **Overview**, on each project's page: the last 7 days as a timeline of sessions, context changes, problems, decisions and tasks. A line opens the session where it happened.
- **Tasks**, on each project's page: the task lists your AI kept in its sessions, and your own tasks, which you can add, tick and delete, with Undo. Your own tasks stay on this computer, not in the project.
- **Tell new sessions where you left off.** A switch on a project's Overview, off until you turn it on. New and resumed Claude Code sessions in that project then start with a short note: what you last asked, what's left to do, the files changed and any open problems. Grace shows you the exact note and the change to Claude Code's settings first, tries it at once, and you can undo it.
- **The tray** says where you last worked when nothing is wrong: "Last worked in Maple & Moss, 2 hours ago".
- **CLI:** `grace resume` prints where you left off in a project, and `grace tasks` lists its tasks. `grace tasks add` and `grace tasks done` keep your own.

### Changed

- Grace opens on Home instead of Projects.
- After every scan Grace checks each project's rules against its latest session, so Home can say what was lost without you opening the project. Each context change is checked once, which makes a long session's check many times faster.
- Grace reads every session again once after this update, for the tasks and edited files she didn't keep before.

### Fixed

- A session that moved into a git worktree was listed twice in Sessions, since Claude Code can leave the old copy of its transcript behind.
- What Claude Code's desktop app adds to a chat no longer shows as something you asked.
- An "&" in a project's name was missing in the tray.
- **A check that fails now says so.** When Grace couldn't read your sessions, her pages could still say "No problems found", and the tray said she was watching them. Now each page says what she couldn't do and why, with a Try again. The tray says it too, and Grace tries again every minute until it works. Commands such as `grace sessions` name the tool they couldn't read.
- When a check found a lost rule and then failed, its notification never came.
- The Mac app's signature wasn't valid on a Mac with an Apple chip. macOS can call such an app damaged and give no way to open it. It's valid now.

## 0.2.1: Fixes from the first install (2026-12-28, early preview)

### Fixed

- **Only one Grace runs.** Opening Grace while she was in the tray started a second copy, with a second tray icon, which could notify you twice. Now it brings her window back.
- **No white flash at start.** The window and the page now start in Grace's own colours, light or dark, while she loads.
- **Where Grace went.** Closing the window keeps Grace in the tray, and Windows 11 hides new tray icons behind the ^ next to the clock. A note in the window's sidebar now says so, until you dismiss it.

## 0.2.0: Why it broke (2026-12-11, early preview)

When an AI breaks one of your rules, Grace finds the moment, says why in one plain sentence, shows the transcript lines it rests on, and offers one Fix it that you can undo. It can also stop some tool calls that would break a rule before they run. None of this uses AI.

### Added

- **Checks on rules.** A rule can say what breaking it looks like: a command the AI mustn't run, files it mustn't edit, text it mustn't write, or a command it must run first. Grace suggests a check from the rule's words, so "Use pnpm, never npm." gets a check for `npm`. You can change it under Advanced on the Rules tab.
- **Problems.** Each scan looks for tool calls that broke a rule's check. A call is judged only by the checks that were on at the time, so adding a check never judges older work. You can also flag a turn yourself.
- **Why it broke.** For each problem, Grace decides why the rule broke: Never loaded, Lost at a context change, Lost in hand-off, Cut short, Overridden, Safety check didn't fire, or Ignored. It says how sure it is and why, shows a timeline, and shows the transcript lines it rests on, read from your own transcript with secrets hidden.
- **Fix it.** One recommended fix for each verdict, shown before anything changes:
  - Never loaded: connect your rules file.
  - Lost at a context change: pin the rule, and re-send it after a compaction.
  - Overridden: write down a decision.
  - Safety check didn't fire: repair Grace's safety check, then test it.
  - Ignored: turn on the rule's block.
  - For the rest, advice.

  A fix's changes are made together and undone together. Grace also saves a short report in `.grace/incidents/`, which names the session, line and turn and quotes only the rule and the part that broke it, and a test in `.grace/tests/`, which `grace test` runs.
- **Blocks, for Claude Code.** Turn on a rule's block, and Grace refuses tool calls that break it before Claude Code runs them, saying why in the rule's own words. Grace adds its hook to the project's `.claude/settings.local.json` after showing you the change, and you can undo it. A self-test shows the block works. The same hook re-sends pinned rules after a compaction.
- **Live problems.** The desktop app notifies you when a check finds a rule broken, and the tray names the latest problem.
- **CLI:** `grace why`, `grace flag`, `grace incidents` and `grace test`. `grace hook` is what Claude Code runs. You can run `grace hook self-test` to check your blocks, and `grace hook remove` to take Grace's hooks out, which you can undo.

### Changed

- The desktop app carries Grace's CLI, which its hook runs. Grace copies it to `~/.grace/bin`.
- Uninstalling Grace on Windows takes its hooks out of Claude Code's settings, after asking you to close Grace.
- Undo can take out just Grace's part of a file you've edited since, where it knows what that part is, instead of refusing.

### Fixed

- Grace's first scan of a real transcript could stop at a line with a wide character at byte 400, and leave setup waiting. This was 0.1.0's known problem.
- One session that Grace can't read no longer stops the whole scan, and a crash anywhere in a check no longer stops Grace checking.
- Two saves at the same moment no longer fail now and then: the second waits for the first.
- No console window flashes when Grace starts a program on Windows.

### Security

- One crafted line in a transcript could crash Grace while it read your sessions: a special key in a tool call's input made serde_json, the library Grace reads JSON with, overflow the stack (RUSTSEC-2026-0650). serde_json 1.0.157 refuses such a line, so Grace skips it and reads on.

## 0.1.0: Rules and delivery check (2026-12-03, draft release)

Write your rules once, and Grace shows whether they reached Claude Code. None of this uses AI.

### Added

- **Rules.** Write rules in plain words, or pick them from your AGENTS.md and CLAUDE.md. Grace keeps them in `.grace/keep.toml`, which is safe to commit and share.
- **Connect.** Grace writes your rules into a block in AGENTS.md, and offers to add `@AGENTS.md` to CLAUDE.md so Claude Code loads it. It shows the exact change and asks first, and you can undo it.
- **Delivery check.** After every context change, such as a compaction, Grace checks each rule against what the model actually received: reached, cut short, changed or lost. Each result cites the file, session and line.
- **Screens:** setup steps 3 and 4 ("Your rules" and "Connect"); Projects, with a Rules tab; and Connections, which lists every change Grace made, each with Undo.
- **Live mode.** The desktop app keeps running in the tray, watches for new compactions, and notifies you once when a pinned rule is lost.
- **CLI:** `grace init`, `grace keep add`, `grace keep list`, `grace keep sync`, `grace decide`, `grace manifest`, `grace changes` and `grace undo`.

### Known problem

- The first scan can crash on a real transcript and leave setup waiting. 0.2.0 fixes it, so install 0.2.0 instead.

## 0.0.2 (2026-11-27, draft release)

- Accessibility fixes on the first screens, checked against WCAG 2.2 AA.
- You can zoom the desktop window.

## 0.0.1 (2026-11-27)

The first build. Its draft release was deleted; use 0.0.2.

- Grace reads Claude Code's sessions on your computer and finds their context changes, such as compactions. It hides secrets as it reads, keeps what it needs in a local database, and reads only what's new on later scans.
- It finds which AI tools are on your computer.
- The desktop app: the first two setup steps, and the Sessions list.
- Grace, the mascot, as a live 3D model.
- Installers for Windows, macOS and Linux, built by CI.
- **CLI:** `grace doctor`, `grace sessions` and `grace serve`.
