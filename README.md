<p align="center">
  <img src="assets/brand/logo.jpeg" width="72" alt="Grace logo: a terracotta leaf">
</p>

<h1 align="center">Grace</h1>

<p align="center">
  <img src="assets/brand/grace-mascot.png" width="360" alt="Grace, a small low-poly robot with white hair, teal accents, amber eyes and a tail of floating teal cubes">
</p>

**Write your rules once. Grace carries them to every AI and proves where any rule got lost: at load, at compaction, or in a hand-off.**

> **Status:** early preview, version 0.2.0. Grace works with Claude Code today; Codex and others come later. Expect rough edges, and please [report a problem](https://github.com/smitkohale/grace/issues/new?template=problem.yml) when you find one.

Grace is a local-first companion for people who work with many AIs: Claude Code, Codex, local models and web chats. It's free, needs no account and sends no telemetry. Your sessions never leave your computer.

## What it does today

- **Rules** (Keep): write your project's rules once, in plain words. Grace writes them into AGENTS.md and connects it to Claude Code.
- **Delivery check** (Manifest): see whether each rule reached Claude Code, when a session starts and after each compaction.
- **Why it broke** (Probable Cause): when Claude Code breaks one of your rules, Grace finds the moment, says why in one plain sentence, and offers one Fix it that you can undo.
- **Blocks:** turn on a rule's block, and Grace refuses a tool call that would break the rule before Claude Code runs it.

None of this uses AI.

## Download

Version 0.2.0 is an early preview. Pick the file for your computer:

| Computer | File |
|---|---|
| Windows | [Grace_0.2.0_x64-setup.exe](https://github.com/smitkohale/grace/releases/download/v0.2.0/Grace_0.2.0_x64-setup.exe) (7 MB) |
| Mac, Intel or Apple silicon | [Grace_0.2.0_universal.dmg](https://github.com/smitkohale/grace/releases/download/v0.2.0/Grace_0.2.0_universal.dmg) (17 MB) |
| Linux: Ubuntu or Debian | [Grace_0.2.0_amd64.deb](https://github.com/smitkohale/grace/releases/download/v0.2.0/Grace_0.2.0_amd64.deb) (10 MB) |
| Linux: other versions | [Grace_0.2.0_amd64.AppImage](https://github.com/smitkohale/grace/releases/download/v0.2.0/Grace_0.2.0_amd64.AppImage) (84 MB) |

The release notes are on the [release page](https://github.com/smitkohale/grace/releases/tag/v0.2.0).

The installers aren't signed yet, so your computer warns you the first time:

- **Windows:** if you see "Windows protected your PC", choose **More info**, then **Run anyway**. Grace installs for you only, without admin rights.
- **Closing the window doesn't quit Grace.** She keeps watching from the tray. On Windows, click **^** next to the clock to find her icon. To quit, right-click her icon and choose **Quit Grace**.
- **Mac:** open the file and drag Grace to Applications. The first time, macOS won't let Grace open: go to **System Settings**, then **Privacy & Security**, and choose **Open Anyway**.
- **Linux:** open the .deb with your software installer. For the AppImage, allow it to run as a program in its file properties, then open it.

When Grace opens, setup takes about two minutes. Grace shows which folders she will read, and changes none of your files until you say yes.

Grace doesn't update itself yet. To get a new version, download it again here.

## Report a problem

[Open a problem report](https://github.com/smitkohale/grace/issues/new?template=problem.yml) and say what you did, what happened, and what you expected. Reports are public, so please don't paste transcripts, rules or anything private. We never need them to look into a problem.

## For contributors

- What we're building: [docs/GRACE_SPEC.md](docs/GRACE_SPEC.md)
- How it looks and sounds: [docs/DESIGN.md](docs/DESIGN.md)
- Rules for AI agents working here: [AGENTS.md](AGENTS.md)

## License

[Apache-2.0](LICENSE)
