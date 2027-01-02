<p align="center">
  <img src="assets/brand/logo.jpeg" width="72" alt="Grace logo: a terracotta leaf">
</p>

<h1 align="center">Grace</h1>

<p align="center">
  <img src="assets/brand/grace-mascot.png" width="360" alt="Grace, a small low-poly robot with white hair, teal accents, amber eyes and a tail of floating teal cubes">
</p>

**Write your rules once. Grace carries them to every AI and proves where any rule got lost: at load, at compaction, or in a hand-off.**

> **Status:** early preview, version 0.3.0. Grace works with Claude Code today; Codex and others come later. Expect rough edges, and please [report a problem](https://github.com/smitkohale/grace/issues/new?template=problem.yml) when you find one.

Grace is a local-first companion for people who work with many AIs: Claude Code, Codex, local models and web chats. It's free, needs no account and sends no telemetry. Your sessions stay on your computer: see [Privacy](#privacy).

## What it does today

- **Rules** (Keep): write your project's rules once, in plain words. Grace writes them into AGENTS.md and connects it to Claude Code.
- **Delivery check** (Manifest): see whether each rule reached Claude Code, when a session starts and after each compaction.
- **Why it broke** (Probable Cause): when Claude Code breaks one of your rules, Grace finds the moment, says why in one plain sentence, and offers one Fix it that you can undo.
- **Blocks:** turn on a rule's block, and Grace refuses a tool call that would break the rule before Claude Code runs it.
- **Where you left off:** open Grace to see, for each project, what you last asked, what's left to do and one suggested next step. You can also have each new Claude Code session start with a short note that says the same.

None of this uses AI.

## Download

Version 0.3.0 is an early preview. Pick the file for your computer:

| Computer | File |
|---|---|
| Windows | [Grace_0.3.0_x64-setup.exe](https://github.com/smitkohale/grace/releases/download/v0.3.0/Grace_0.3.0_x64-setup.exe) (7 MB) |
| Mac, Intel or Apple silicon | [Grace_0.3.0_universal.dmg](https://github.com/smitkohale/grace/releases/download/v0.3.0/Grace_0.3.0_universal.dmg) (18 MB) |
| Linux: Ubuntu or Debian | [Grace_0.3.0_amd64.deb](https://github.com/smitkohale/grace/releases/download/v0.3.0/Grace_0.3.0_amd64.deb) (10 MB) |

The release notes are on the [release page](https://github.com/smitkohale/grace/releases/tag/v0.3.0).

The installers aren't signed yet, so your computer warns you the first time:

- **Windows:** if you see "Windows protected your PC", choose **More info**, then **Run anyway**. Grace installs for you only, without admin rights. If Windows says Smart App Control blocked Grace, she can't run on that computer yet: Windows has no way to allow a single app that isn't signed.
- **Mac:** open the file and drag Grace to Applications. The first time, macOS won't let Grace open: go to **System Settings**, then **Privacy & Security**, and choose **Open Anyway**.
- **Linux:** open the .deb with your software installer. There's no download for other kinds of Linux yet.

When Grace opens, setup takes about two minutes. Grace shows which folders she will read, and changes none of your files until you say yes.

Closing the window doesn't quit Grace: she keeps watching from the tray. On Windows, click **^** next to the clock to find her icon. To quit, right-click her icon and choose **Quit Grace**.

Grace doesn't update itself yet. To get a new version, download it again here, and your data stays:

- **Windows:** keep what the installer offers. It closes Grace, which can take half a minute, and takes the old version off first.
- **Mac and Linux:** quit Grace first. Otherwise the old version keeps running.

## Remove Grace

- **Windows:** in **Settings**, open **Apps**, then **Installed apps**. Find Grace and choose **Uninstall**. This also takes Grace's entries out of your projects' Claude Code settings.
- **Mac and Linux:** first open **Connections** in Grace and choose **Undo** next to each change, because deleting the app doesn't do that. Then quit Grace and delete the app.

Grace's data stays in the `.grace` folder in your home folder. On Windows, **Delete the application data** doesn't change that: it only removes what her window keeps, such as light or dark. What you wrote with her stays in your projects: their `.grace` folder, and the rules block in AGENTS.md. Once Grace is gone, delete any of these you don't want.

## Privacy

Grace works on your computer. There's no account, no telemetry and no update check. Her own code contacts another computer only if you set up an AI elsewhere for Ask Grace, and then she shows you what a question sends before it goes. Your API key stays in your computer's keychain.

- **What she reads:** the session files Claude Code keeps, your projects' rules files, and which files git says you've changed. Setup shows you the folders first.
- **Where she keeps it:** in the `.grace` folder in your home folder. She blanks out the passwords and keys she recognises in a session. For Undo, she also keeps a copy there of each file she changes. Your rules, problem reports and tests are in the project's own `.grace` folder, so they go along when you share the project.
- **What Claude Code gets from her:** your rules and, in projects where you turn it on, a short note about where you left off. Claude Code sends these to its AI along with your chat.
- **One exception, on Windows:** WebView2, the part of Windows that draws Grace's window, can send Microsoft diagnostic data about itself, and Grace can't turn that off. You can limit it in Windows' settings, under **Privacy & security**, then **Diagnostics & feedback**. Microsoft explains it [here](https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/data-privacy). If your computer doesn't have WebView2, Grace's installer downloads it from Microsoft.
- **If her window crashes, on Windows:** after version 0.3.0, Grace tells WebView2 not to send Microsoft the crash report. The report stays on your computer, in `%LOCALAPPDATA%\app.grace.desktop\EBWebView\Crashpad\reports`, and you can delete it. It can include some of what was open, so don't share it. Up to 0.3.0, WebView2 can send it if you let Windows send optional diagnostic data.

## Report a problem

[Open a problem report](https://github.com/smitkohale/grace/issues/new?template=problem.yml) and say what you did, what happened, and what you expected. Reports are public, so please don't paste transcripts, rules or anything private. We never need them to look into a problem.

## For contributors

- What we're building: [docs/GRACE_SPEC.md](docs/GRACE_SPEC.md)
- How it looks and sounds: [docs/DESIGN.md](docs/DESIGN.md)
- Rules for AI agents working here: [AGENTS.md](AGENTS.md)

## License

[Apache-2.0](LICENSE)
