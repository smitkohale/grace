# Go back when an AI breaks something

Grace can make save points while an AI works. A save point is a copy of your files that you can go back to, for example when the AI deletes or ruins something.

**This is new.** It's tested on Windows, Mac and Linux with made-up projects, but nobody has used it in daily work yet. Keep your usual backups.

## Turn it on

Your project has to use git, the tool that keeps track of changes in code. In a folder without git, Grace says why she can't make save points there.

1. Open your project and its **Save points** tab.
2. Turn on **Keep a way back**, look at what Grace would change, and press **Turn on**.
3. If Codex is on your computer, a card asks you to press **Trust** there for three entries. Until you do, she makes none when Codex works.

**With Antigravity,** Grace can't make save points by herself yet. Press **Make a save point now** before you start it.

Grace then makes a save point when a chat starts, and before an AI runs a risky command, such as deleting files. You can press **Make a save point now** at any time.

## Go back

1. **Stop the AI in that project first,** so that it doesn't change files meanwhile.
2. On the **Save points** tab, find the one from before things went wrong.
3. Press **See what would change**. It lists each file that goes away, comes back or changes.
4. Press **Go back**, or **Not now**.

![The Save points tab, with the switch and the list](images/safe-stop.png)

Your files are kept first, so **Undo** works for 30 days. With your next message, the AI hears that you went back, along with your rules and where you left off. Antigravity doesn't hear it, so tell it yourself.

If the page says "Tell the AI yourself", do that, because Grace couldn't.

Commits you made since then stay. A commit is how git saves your changes.

## What a save point leaves out

Grace can't bring these back, and going back doesn't touch them:

- files that git ignores, such as files your project makes by itself
- passwords and keys, such as `.env` files
- files over 100 MB
- other git projects inside this one
- anything outside the project: databases, other folders, what was sent online
- what changed between two save points

**A save point isn't a backup.** It's in the project's own git folder. If you delete the project, its save points go with it. An ordinary `git push` doesn't send them, but `git push --mirror` does.

## Good to know

- Grace keeps the newest 50, and everything from the last 7 days.
- A risky command waits two seconds at most for its save point, then goes ahead without one. The tab says when that happened.
- An AI can ask you to step in, but it can't go back by itself. Only you can.
