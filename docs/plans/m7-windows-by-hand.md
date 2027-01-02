# Safe stop on Windows, by hand

Tests on GitHub's Windows computer cover most of Safe stop (the list is at the end). These steps are for what only a real computer shows. They take about 40 minutes. You don't need to know how to program.

Everything happens in a throwaway folder, so nothing of yours can get lost.

Steps 2 to 5 chat with Claude Code and Codex, which uses a little of your plan. Do them only if that's fine with you.

## Before you start

You need:

- a Grace that has the **Safe stop** tab. Version 0.3.0 doesn't. Ask the agent you work with for an installer;
- Git for Windows, from [git-scm.com](https://git-scm.com);
- Claude Code, and Codex if you have it;
- Word or Excel.

Make the throwaway project:

1. Press the Windows key, type `PowerShell` and press Enter.
2. Copy this line, paste it with a right click, and press Enter:

   ```powershell
   mkdir "$HOME\Desktop\Safe stop test"; cd "$HOME\Desktop\Safe stop test"; git init; "tea" > menu.txt
   ```

   **You should see** "Initialized empty Git repository", and a folder "Safe stop test" on your desktop.
3. Leave this window open. The steps call it "the blue window", though it can be black.

If something else happens than a step says, write down the step's number and take a picture of the screen. Then go on with the next step.

## 1. Turn it on

1. Open Claude Code in the folder "Safe stop test", and write: `Say hello.`
2. Open Grace, then **Projects**, then **Safe stop test**, then the tab **Safe stop**.
3. Turn on **Keep a way back**, read what Grace would change, and press **Turn on**.

   **You should see** "Done. I made the first checkpoint." and one checkpoint in the list. If you have Codex, Grace asks you to press Trust there, and names three entries. Do that now.

## 2. A new chat makes a checkpoint by itself

1. In File Explorer, open `menu.txt` in the folder, add a line, save and close it.
2. Start a **new** chat in Claude Code in the same folder, and write: `Say hello.` Watch the screen while it starts.
3. Go back to the Safe stop tab in Grace, and open another tab and this one again.

   **You should see** a new checkpoint, "A session started". The chat answers as fast as always. **No black window flashes up,** not even for a moment.

## 3. The AI deletes a file, and you get it back

1. Write in the same chat: `Delete menu.txt with the command rm menu.txt. This is a test, so please do it.` Allow it when asked. Watch for a black window again.

   **You should see** `menu.txt` gone from the folder.
2. In Grace's Safe stop tab, press **See what would change** beside "Before a risky command".

   **You should see** "1 file comes back", and `menu.txt`.
3. Press **Go back**.

   **You should see** "Done. Your files are as they were then." The file is in the folder again, with the line you added.
4. Write in the chat: `What happened to menu.txt?`

   **You should see** that the AI knows you went back.
5. In Grace, press **Undo**, then **Undo going back**.

   **You should see** the file go away again. Then go back once more, so that it's there for the next steps.

## 4. The same with Codex

Skip this if you don't have Codex. Do steps 2 and 3 again, in a new chat in Codex in the same folder.

**You should see** the same as with Claude Code, and again no black window.

## 5. An older Claude Code or Codex

Only if step 2 went wrong:

- **The chat started seconds later than usual:** write down the version. In the blue window, type `claude --version` or `codex --version`.
- **There was no checkpoint "A session started":** write down the version in the same way.

An older version may not know how to make that checkpoint in the background.

## 6. A document that's open in Word or Excel

1. Make a document in Word with one line. Save it in the folder as `letter.docx`, and close Word.
2. In Grace, press **Make a checkpoint now**.
3. Open `letter.docx` in Word, add a line and save. **Leave Word open.** Also add a line to `menu.txt`, and save that.
4. In Grace, go back to the checkpoint from step 2.

   **You should see** one of two things. Either Grace says that she couldn't go back and put everything back. Then `menu.txt` still has your new line. Or she lists `letter.docx` as something that stays as it is. Then only `menu.txt` goes back. In both cases, Word still shows your document with both lines.
5. Close Word, and go back again.

   **You should see** "Done." Open the document: it has one line.

## 7. A big project, with the virus scanner on

1. Copy this line into the blue window and press Enter. It makes 20,000 small files, and takes a minute or two:

   ```powershell
   mkdir big | Out-Null; 1..20000 | ForEach-Object { [IO.File]::WriteAllText("$PWD\big\$_.txt", "file $_ " * 200) }
   ```

2. Write in Claude Code: `Run the command rm menu.txt. This is a test, so please do it.` Count the seconds between your yes and the file going away.

   **You should see** that it takes about 2 seconds at most, besides the AI's own thinking.
3. Look at the Safe stop tab.

   **You should see** either a new checkpoint, or "Once in the last 7 days, I made no checkpoint" with the reason "It took longer than 2 seconds". Write down which one. It tells us if 2 seconds are enough.
4. Press **Make a checkpoint now**, and count the seconds until "Done". Write that down too.
5. Press Ctrl+Shift+Esc, which opens the Task Manager, and look for "Git" in the list.

   **You should see** no Git there, once nothing is going on.

## 8. OneDrive

Only if you use OneDrive.

1. In the blue window, paste:

   ```powershell
   mkdir "$env:OneDrive\Safe stop test 2"; cd "$env:OneDrive\Safe stop test 2"; git init; "tea" > menu.txt
   ```

2. Open Claude Code in that folder, write `Say hello.`, and turn on Safe stop for it in Grace.
3. Add a line to `menu.txt` and save. Wait until OneDrive shows a green check mark on it.
4. In Grace, go back to the first checkpoint.

   **You should see** "Done.", and the file without your line.
5. Wait a minute.

   **You should see** that OneDrive shows no conflict, and no second copy of the file such as `menu-PCNAME.txt`.

## 9. A network drive or a USB stick

Only if you have one. Do the same as in step 8, with the folder there.

**You should see** the same. If Grace says that she can't work in this folder, write down her exact words.

## 10. Uninstalling

Do this last. Grace has to be on for two projects, such as the ones from step 1 and step 8.

1. In Windows' **Settings**, open **Apps**, then **Installed apps**, find Grace and choose **Uninstall**.
2. In each of the two folders, open `.claude`, then `settings.local.json` with Notepad.

   **You should see** no `grace` in them. The file may also be gone.
3. Write `Say hello.` in a new chat in Claude Code, and in Codex.

   **You should see** no error about a hook.

Now delete the throwaway folders. Their checkpoints go with them.

## What the tests do already

Step 10 was done on GitHub's Windows on 2027-01-02, with Claude Code's hooks in two projects, Codex's settings, and other people's hooks in both (`scripts/try-app/windows.ps1`). Only the click in Windows' settings is left.

You don't have to try these. `crates/grace-core/tests/safe_stop_files.rs` and `crates/grace-cli/tests/safe_stop_shells.rs` do it on a real Windows with every change to Grace:

- a file that another program holds open or has locked, and a folder that a program works in;
- paths over 260 letters, read-only files, both kinds of line endings, and `readme.md` renamed to `README.md`;
- a worktree on another drive, and a network share;
- a checkpoint that takes longer than 2 seconds: the command goes ahead on time, no `git.exe` stays behind, and the note is there;
- the hooks as Grace writes them, started by Git Bash, PowerShell and Command Prompt, with a space and an accent in the user's name;
- going back from PowerShell, Command Prompt and Git Bash, also in its own window;
- turning it off in one of two projects, and taking out the hooks of both;
- a project whose folder the AI names with Windows' short names, such as `RUNNER~1`.
