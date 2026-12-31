# Windows signing

*Prepared on 2026-12-29, for Queue item 4. Nothing has been sent, and no account exists yet.*

**In short:** Grace meets the SignPath Foundation's rules except one, reputation, and that one decides. Applying now would very likely end in a no, so wait until people use her. The answers for the form are ready below. The other free way, the Microsoft Store, asks for no reputation and never shows the warning. It needs its own plan and the maintainer's OK.

## What people see

| | "Windows protected your PC" | Smart App Control | Cost |
|---|---|---|---|
| Not signed (now) | For every new version. They can choose Run anyway | Blocks her unless Microsoft already knows her as safe. Nobody can allow a single app | Free |
| Signed through SignPath | Can still show until enough people have installed her. Later versions build on that | Lets her run | Free |
| From the Microsoft Store | Never | Lets her run | Free |
| Azure Artifact Signing | As with SignPath | Lets her run | About $10 a month, and for one person only in the US and Canada |

Smart App Control turns itself on for many people. So check it on a tester's computer before they start: Windows Security, then App & browser control, then Smart App Control settings.

## SignPath's rules, and where Grace stands

From https://signpath.org/terms, which calls itself a draft.

| Rule | Grace |
|---|---|
| **People know and trust the project** | **Not yet.** On 2026-12-29: 0 stars, 0 forks, and 21 downloads of the two public versions, some of them ours |
| Open-source license, nothing proprietary inside | Met. Apache-2.0. Of the 315 Rust crates in the Windows app and CLI, only `notify` has no OSI-approved license: it's CC0-1.0, a public-domain dedication. CI checks the UI's packages. WebView2 is part of Windows |
| Maintained, released and described where people download it | Met: `v0.2.0`, `v0.2.1` and `v0.3.0`, all early previews |
| Signs only its own files, built from the repository | Met: `release.yml` builds each tag on GitHub's own machines |
| Isn't a hacking tool | Met |
| Respects privacy, and says what is sent | Met: the README's Privacy section |
| Warns before it changes the system | Met: every change is shown first and can be undone |
| Says how to remove it | Met: the README's Remove Grace section. A real uninstall hasn't been tried yet |
| Two-factor sign-in | Needed on both GitHub and SignPath |
| A "Code signing policy" on the home and download pages | Text below, for the day the application goes out |
| A name and version in every signed file | **To do before the first signed release.** `grace-app.exe` and the uninstaller have them, `grace.exe` (the CLI) has none |

**How much reputation?** SignPath gives no number. It says it can't sign programs "that nobody knows".
- Of 388 accepted projects, every fourth was looked up on 2026-12-29, and GitHub knew 96 of those. The middle one had about 790 stars. 4 had fewer than 100, and 16 fewer than 200. The counts are today's, so some had fewer when they applied.
- Being young is no obstacle: one that began in October 2026 is in, with 132 stars.
- A small Rust project, `tieo/ruscal`, writes that it was declined as not popular enough yet, and can apply again.

So, as a guide, apply when there's something real to show: 100 stars or more, steady downloads, or people writing about Grace.

## The form

https://signpath.org/apply. Fields marked * are required.

| Field | Answer |
|---|---|
| Project Name* | Grace. The form wants a name that a Google search finds, and "Grace" alone finds many other things. A website would help |
| Repository URL* | https://github.com/smitkohale/grace |
| Homepage URL* | https://github.com/smitkohale/grace, or the website once it's up |
| Download URL | https://github.com/smitkohale/grace#download |
| Privacy Policy URL | https://github.com/smitkohale/grace#privacy |
| Wikipedia URL | Leave empty |
| Tagline* | Write your rules once. Grace carries them to every AI and proves where any rule got lost. |
| Category* | AI Tools |
| Description* | Grace is a free desktop app for people who work with AI coding assistants. You write your project's rules once, in plain words. Grace passes them on, checks whether each rule arrived, and shows the moment and the reason when one is broken. It can also refuse an action that would break a rule. It works with Claude Code today, and support for other tools is planned. Everything runs on your own computer, with no account and no telemetry. |
| Reputation* | Write this on the day, from what is true then. Below is what to collect |
| Maintainer Type | Individual maintainer(s) |
| Build System* | GitHub Actions |
| First Name*, Last Name*, Email* | The maintainer's own. They become the SignPath account |
| Company Name | Leave empty |
| Primary Discovery Channel* | Whichever fits. For the exact source: Claude, an AI assistant |
| Agree to the Code of Conduct* | The maintainer reads https://signpath.org/terms first |
| Other communications from SignPath | Optional, so leave it off |
| Store and process my personal data* | The maintainer's choice; the form can't be sent without it |

The maintainer also does the "I'm not a robot" check, if one appears, and presses Submit.

**For Reputation, collect:**
- stars, forks and downloads on the day, with links;
- posts, reviews and discussions about Grace that others wrote, with links;
- what the five testers did with her, if they agree to be mentioned;
- signs of care: releases, the changelog, and tests on Windows, macOS and Linux for every change.

## Text for the README and the release notes

Add this on the day the application goes out, not before. The form asks for it on the download page.

```markdown
## Code signing policy

We've asked the SignPath Foundation to sign Grace's Windows installers. Until it says yes, they aren't signed.

Free code signing provided by [SignPath.io](https://about.signpath.io), certificate by [SignPath Foundation](https://signpath.org).

- Committers and reviewers: [smitkohale](https://github.com/smitkohale)
- Approvers: [smitkohale](https://github.com/smitkohale)
- Privacy policy: [Privacy](#privacy)
```

Once it says yes, take out the first paragraph. In release notes, link to this section under the words "Code signing policy".

## After a yes

From SignPath's documentation, not tried yet.

1. The maintainer turns on two-factor sign-in at SignPath, installs its GitHub app, and saves its token as a secret in the repository's settings.
2. Give `grace.exe` its name and version when it's built. `tauri-winres` and `embed-resource` can do it. Both are MIT and already in `Cargo.lock`, but this would make one a direct dependency, so it needs the maintainer's OK (R6).
3. Split the Windows job in `release.yml`. SignPath can't open an NSIS installer, so it first signs `grace-app.exe` and `grace.exe`, and then the installer built from them. The uninstaller inside needs an answer too.
4. The maintainer approves each release at SignPath before it's signed.
5. Windows then names the publisher "SignPath Foundation", not Grace. Say so on the download page.

## The other way: the Microsoft Store

**What's known**
- Free for one person, in nearly 200 markets. Microsoft checks a government ID and a selfie, which only the maintainer can do.
- Microsoft signs the package, and the warning never shows.
- Each version goes through Microsoft's review. Another Tauri app's first one took about 48 hours.
- The GitHub installers can stay for everyone else.

**What a plan has to work out**
- An MSIX package. Tauri doesn't make one, so Grace needs a build step with Microsoft's own tool.
- The hook. Grace copies her CLI to `~/.grace/bin`, and Claude Code runs it from there. That copy isn't signed, so Smart App Control could still block it, and Claude Code would carry on without the check. A Store app can offer a command under a fixed name instead, which may solve it.
- Uninstalling. A Store app has no step of its own there, so Grace's entries would stay in Claude Code's settings, as on a Mac.
- The tray, notifications and "only one Grace runs", inside a package.
- What Microsoft wants to know about an app that reads other apps' files.

## Sources

Read on 2026-12-29.

- SignPath: [terms](https://signpath.org/terms), [form](https://signpath.org/apply), [accepted projects](https://signpath.org/projects), [GitHub setup](https://docs.signpath.io/trusted-build-systems/github), [file types](https://docs.signpath.io/artifact-configuration/reference)
- Microsoft: [the warning](https://learn.microsoft.com/en-us/windows/apps/package-and-deploy/smartscreen-reputation), [ways to sign](https://learn.microsoft.com/en-us/windows/apps/package-and-deploy/code-signing-options), [Smart App Control](https://support.microsoft.com/en-us/windows/smart-app-control-frequently-asked-questions-285ea03d-fa88-4d56-882e-6698afdb7003), [free Store accounts](https://learn.microsoft.com/en-us/windows/apps/publish/whats-new-individual-developer)
- Others: [`tieo/ruscal` on signing](https://github.com/tieo/ruscal/blob/master/docs/SIGNING.md), [a Tauri app's road to the Store](https://dev.to/octasoft-ltd/building-wsl-ui-the-microsoft-store-journey-2428), [Tauri on the Store](https://v2.tauri.app/distribute/microsoft-store/)
