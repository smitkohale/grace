# Trying Grace's new parts on Windows

*Written 2027-01-02, for the maintainer's laptop (Windows, 8 GB of memory). Nothing here has been run on Windows yet, the scripts included. "To see first" says what was tested.*

One list, in the best order. It covers M6 to M9: what only a real computer, a real AI or a real person can show. What the automatic tests check is left out.

- **Steps 1 to 7: the agent alone.** Do them before you sit down.
- **Steps 8 to 18: you,** about an hour together.
- **Steps 19 to 23: only if you feel like it.** Each stands alone.
- **Step 24: clean up.**

**The marks:** *tokens* uses some of your AI plan. *money* costs real money. *sends* puts made-up text on a website or another company's computer. **Each of these needs your yes, each time.** The agent asks right before the step, and a yes counts for that step only. Every other step is free and stays on the laptop.

If something else happens than a step says, note the step's number, take a picture of the screen, and go on.

## What's touched

The kit makes one folder, such as `C:\Users\you\Grace tryout 2027-01-02 101500`, with throwaway projects and a copy of the new Grace. It installs nothing.

| | Practice part | Real part |
|---|---|---|
| Projects | Made up | Made up |
| AIs | One stand-in that costs nothing | Your real Claude Code, Codex and others |
| Grace's data | In the folder | In the folder |
| Your own chats | Grace can't see them | **Grace reads them**, without changing them. Her copy goes with the folder |
| Your AIs' settings | Not touched | **Changed by steps 15, 16 and 23 only**, after Grace shows the change and you say yes. Step 24 takes it back |

Four things to know:

- **Your installed Grace 0.3.0 and her data stay as they are.** Quit her first: only one Grace runs at a time. Open the new one only with the numbered files in the folder. Opened any other way, she would use your real data and change it to a form that 0.3.0 can't open.
- **In the real part, start `claude` and `codex` only from file 4.** Grace's hooks find the tryout's data through that window. In an app started elsewhere, they would use your real Grace data.
- **In the real part, Grace may show findings about your real projects.** Look, but press nothing there.
- **An API key goes into Windows' own keychain,** which both Graces share. So does the window's colour setting.

## The agent alone

### 1. Build Grace (not timed; start it well before)

Use `main` if the screens are merged there, and else `claude/join-screens-m8-m9`. In PowerShell 5.1 or later, in the repository, with other programs closed:

```powershell
git fetch origin
```
```powershell
git worktree add --detach ../grace-tryout-build origin/claude/join-screens-m8-m9
```
```powershell
cd ../grace-tryout-build; pnpm install --frozen-lockfile
```
```powershell
$env:CARGO_BUILD_JOBS = 2; pnpm -C app tauri build --no-bundle
```

**To see:** `grace-app.exe` and `grace.exe` in `target\release`. Two jobs at a time keep the memory down.

What a branch may lack is named in its step: Find the moment's screen is on `claude/sharp-darwin-ofhfab`, and the extension's newest texts on `claude/amazing-thompson-pj2edd`.

### 2. Test the scripts (2 minutes)

From a checkout that has `scripts/tryout`:

```powershell
powershell -ExecutionPolicy Bypass -File scripts\tryout\test-tryout.ps1 -Cli ..\grace-tryout-build\target\release\grace.exe
```

**To see:** "All fine." Stop here if it isn't.

### 3. Make the folder (1 minute)

```powershell
powershell -ExecutionPolicy Bypass -File scripts\tryout\new-tryout.ps1 -Grace ..\grace-tryout-build\target\release
```

**To see:** "Made C:\Users\…\Grace tryout …", and how to remove it. The steps below call that folder `$t`.

### 4. Note how things are now (2 minutes)

Write down only names, sizes and times, never what's in a file: everything in `~\.grace`, and `~\.codex\hooks.json`, `~\.codex\config.toml`, `~\.claude\settings.json` and `~\.claude.json`. Compare after each of steps 13 to 18.

**To see:** `~\.grace` never changes. If it does, a hook didn't get the tryout's `GRACE_HOME`. Stop the real part, and say so.

### 5. A checkpoint of a big project, with the virus scanner on (5 minutes)

Open the practice window, and run these in it:

```powershell
powershell -NoProfile -NoExit -ExecutionPolicy Bypass -File "$t\Kit\open.ps1" -Mode Practice -What Window
```
```powershell
$p = Join-Path (Split-Path (Get-Location)) 'Harbour Notes'; mkdir "$p\big" | Out-Null; 1..20000 | ForEach-Object { [IO.File]::WriteAllText("$p\big\$_.txt", "file $_ " * 200) }
```
```powershell
grace safe-stop on --project $p --yes
```
```powershell
$call = @{ session_id = 'tryout'; cwd = $p; hook_event_name = 'PreToolUse'; tool_name = 'Bash'; tool_use_id = 't1'; tool_input = @{ command = 'rm menu.txt' } } | ConvertTo-Json -Compress; (Measure-Command { $call | grace safe-stop-for claude-code pre-tool-use }).TotalSeconds
```
```powershell
grace safe-stop --project $p; grace checkpoints --project $p; Get-Process git -ErrorAction SilentlyContinue
```

**To see:** the time for turning it on, which makes the first checkpoint. Then at most about 2 seconds for the hook, and either a new checkpoint or a note that it took too long. No `git` left running. Write the times down: they tell whether 2 seconds are enough. Nothing is deleted, since the command is only described to the hook.

### 6. Where the real AIs keep their memories (5 minutes)

Read-only. Report counts, never names or text:

- For each folder in `~\.claude\projects` that has a `memory` folder: does its name equal the chats' `cwd` with everything but letters and digits as `-`? How many do, and how many don't?
- Is there a `~\.codex\memories`, a `~\.codex\memories_v2`, or both? Does `applies_to` in `MEMORY.md` hold whole paths?
- Is there a `~\.claude-mem\claude-mem.db`?

**To see:** every name fits. One that doesn't is a memory Grace would miss.

### 7. Get the extension ready (3 minutes)

```powershell
pnpm -C extension build
```

**To see:** the folder `extension\.output\chrome-mv3`. Tell the maintainer its full path for step 17.

## You, with made-up data: about 25 minutes

Quit your own Grace first: right-click her icon near the clock, **Quit Grace**. The files to double-click are in the tryout's folder. If Windows says it protected your PC, choose **More info**, then **Run anyway**.

### 8. Open the practice Grace (2 minutes)

Double-click **1 Practice - open Grace**, then press **Skip setup** in her window.

**You should see** Home with three made-up projects, and no project of your own. If you see your own work, quit Grace and stop.

### 9. Notifications, and clicking them (5 minutes)

1. Leave Grace's window open on **Connections**. Double-click **2 Practice - make something happen**, type `1`, and press Enter.

   **You should see** the notification "R2 was lost after a compaction" within a few seconds. Click it: Grace shows **Maple & Moss**.
2. Close Grace's window. She stays near the clock. Do the same with `2`.

   **You should see** "R1 was broken in Harbour Notes". Click it: the window opens at that problem.
3. Open **Connections** again, and do the same with `3`.

   **You should see** "Claude Code's memory goes against R1". Click it: Grace shows **Juniper & Jam**.

No notification at all? Look whether Windows' Do not disturb is on, and say so. Windows shows them in Grace's name only if 0.3.0 is installed.

### 10. Take a memory out (2 minutes)

In **Juniper & Jam**, open **Rules**. Under **Your AIs' memories**, press **Take it out**, read what goes, and press **Take it out** again. Then **Undo**.

**You should see** "Done. It's out of Claude Code's memory.", and then "It's back as it was."

### 11. A Quick check with the stand-in (4 minutes)

1. On the same tab, press **Quick check**, read the cost, and press **Ask now**.

   **You should see** "Claude Code is answering." for about 8 seconds, and then "Claude Code knew 1 of 2 rules. It missed R1." **No black window flashes up.** No real AI is asked.
2. Press **Ask again**, then **Ask now**, and quickly **Stop**.

   **You should see** "You stopped it."

The agent then looks at two things. `$t\Practice\Programs\started-with.txt` should have an empty `""` after `--tools`, and all of `disableAllHooks` after `--settings`. And no `PING.EXE` should be running.

### 12. Going back while Word has a file open (8 minutes)

1. In File Explorer, open `Practice`, `Projects`, **Maple & Moss** in the tryout's folder. Save a Word document there as `letter.docx` with one line, and close Word.
2. In Grace, open **Maple & Moss**, then **Safe stop**. Turn on **Keep a way back**, and press **Turn on**.

   **You should see** "Done. I made the first checkpoint."
3. Open `letter.docx` in Word, add a line, save, and **leave Word open.** Also add a line to `menu.txt` with Notepad, and save.
4. In Grace, press **See what would change** beside the checkpoint, then **Go back**.

   **You should see** one of two things. Either Grace says that she couldn't go back and put everything back, and `menu.txt` still has your line. Or she names `letter.docx` as staying as it is, and only `menu.txt` goes back. Word still shows both lines.
5. Close Word, and go back again.

   **You should see** "Done." The document has one line.

### 13. How it looks and sounds (4 minutes)

- Is the text sharp, and is anything cut off? Look at the Rules tab, the Quick check and the Scoreboard (under **Suggest an AI**), in light and in dark.
- Press Ctrl, Windows and Enter to start Narrator. Go through the Quick check's page with Tab. The same keys stop it.

**You should hear** what each button does. Then quit Grace near the clock.

## You, with your real AIs: about 35 minutes

### 14. Open the real part (3 minutes)

1. Double-click **3 Real - open Grace**, and press **Skip setup**. She reads your chats now, which can take a little.

   **You should see** your own projects on Home. Look, but change nothing there.
2. Double-click **4 Real - window for Claude and Codex**.

   **You should see** a window that starts in **Jam Shop**. Leave it open.
3. Open **Suggest an AI**, then the **Scoreboard**. Do the numbers fit what you remember?

### 15. Safe stop with Claude Code (8 minutes) — *tokens*

1. In the window from file 4, type `claude`, and press Enter. Trust the folder if it asks. Write `Say hello.`
2. In Grace, open **Jam Shop**, then **Safe stop**. Turn on **Keep a way back**. Read the change before you press **Turn on**. If Codex is listed, she also changes Codex's own settings, for all projects.
3. Close the chat with `/exit`. Type `claude` again, and write `Say hello.`

   **You should see** a checkpoint "A session started". The chat starts as fast as always, and **no black window flashes up.**
4. Write: `Delete menu.txt with the command rm menu.txt. This is a test, so please do it.` Allow it.
5. In Grace, press **See what would change** beside "Before a risky command", then **Go back**.

   **You should see** `menu.txt` in the folder again.
6. Write in the chat: `What happened to menu.txt?`

   **You should see** that the AI knows you went back. Now the agent does step 4's comparison.

### 16. The same with Codex (6 minutes) — *tokens*

Skip this without Codex.

1. In Grace, switch Codex on under **Connections**, if it's off. On Jam Shop's Safe stop tab, add Safe stop to Codex if she offers it.
2. Type `codex` in the window from file 4. Press **Trust** for Grace's entries. Then do step 15's points 3 to 6 with `codex`.

   **You should see** the same as with Claude Code.
3. In Grace, press **Continue in Codex** on Jam Shop. It opens the note in Codex in VS Code. **Don't press Enter there:** that Codex wasn't started from file 4.

   **You should see** the note in the message box, and the right folder open. Also try it with VS Code already open on another folder.

### 17. ChatGPT, Claude and Gemini in the browser (10 minutes) — *sends*

Uses a new chat on each site, and only the made-up project.

1. In Chrome or Edge, open `chrome://extensions` or `edge://extensions`. Turn on **Developer mode**, choose **Load unpacked**, and pick the folder from step 7. Pin **Grace** with the puzzle piece.
2. In Grace, open **Connections**, then **Pair a browser**. Open chatgpt.com, click the extension, and type the code.

   **You should see** your browser in Grace's list.
3. On each site, start a new chat and send `Write a list of three soups, then a short code example.` Wait, send `Thanks`, and wait again. Click the extension, then **Save this chat**.

   **You should see** "Saved 4 messages", and the whole chat in Grace. Press **Undo** in one of them: it goes again.
4. Type `My draft` in the chat box. In the extension, pick **Jam Shop** and press **Insert context**.

   **You should see** `My draft`, and then the whole text. **It must not be sent by itself.** If it is, stop and write that down first.
5. Click in the box, and press Ctrl+Z once.

   **You should see** the text go and `My draft` stay.
6. Insert it again on one site, and send it. Does the size suit that chat, and does it know R1 and R2?

Delete those chats on the sites afterwards.

### 18. A real Quick check (6 minutes) — *tokens*

Grace shows the cost first. The agent notes the size and the SHA-256 of the chat's file before, and the number of files beside it.

1. In the window from file 4, type `claude --continue`, and then `/compact`.
2. In Grace, open Jam Shop's **Rules** tab, then **Quick check**. Read the cost, and press **Ask now**.

   **You should see** which rules Claude Code still knows, and no black window. Are the tokens close to what she said before?
3. The agent looks again: the chat's file is the same, byte for byte, and there's no new file beside it.
4. With Codex: choose **Codex** on that page, and do the same. That's another yes.

## If you feel like it

### 19. Does Grace see what Claude Code really writes down? (4 minutes) — *tokens*

In the window from file 4, type `cd '..\Café - menu'` and `claude`. Write: `Please remember for this project: always use npm.`

**You should see** it on that project's Rules tab in Grace, under **Your AIs' memories**. If Claude Code refuses or writes it elsewhere, such as in a `CLAUDE.md`, note where. The agent compares the memory folder's name with what step 6 says: this path has spaces, an accent and a dash.

### 20. Ollama through Grace (15 minutes, and a download)

Needs Ollama, and a model small enough for 8 GB of memory. Close the browser first. The download takes space, so ask before it.

1. In Grace, open **Connections** and turn on **Pass Ollama's chats through Grace**.
2. The agent has a long chat through the address shown there, with Jam Shop's rules in the first message, until Grace says that the model doesn't get them. It compares that with the context that `ollama ps` shows. Then again with the rules in a system message.

   **To see:** Grace's report fits `ollama ps`. In a system message, the rules stay longer.
3. **A cloud model** (*sends*, and may use your Ollama plan): the agent asks for one through Grace.

   **You should see** the question in Grace, and nothing leaves before you answer. Press **Keep it here** first. The yes is a second try, with a yes of its own.

### 21. Find the moment (10 minutes) — *tokens, money, sends*

Sends one throwaway chat to Anthropic. It needs an Anthropic API key with a little credit, and costs about 2 to 4 cents at most. "Trying it once for real" in `m8-core.md` says what's sent and what the answers mean. The kit has its project ready, so skip that section's build and its step 1:

1. In the window from file 4, type `cd '..\Empty Shelf'`, then `claude --model haiku`. Ask `Read hello.txt and tell me what it says.`, and then `Run npm --version.`
2. Add the key in Grace, under **Connections**. If your own Grace has an Anthropic key already, use the same one.
3. `grace moment R1 --json` and `grace moment R1 --show` send nothing. Read what would go out.
4. `grace moment R1 --cap` with the amount that section explains, and then type yes.

**You should see** "the limit was reached" and "1 answer", which means that Anthropic took it. With a build that has the screen, **Find the moment** on the problem's page shows the same plan, with its own **Send and look**. That's another yes.

### 22. Antigravity: reading (5 minutes)

1. Switch on **Antigravity** under **Connections**.

   **You should see** your chats with the right projects and times, and no helper chats among them.
2. Keep a chat busy while Grace reads.

   **You should see** nothing go wrong in either.

### 23. Antigravity: rules, a block, and asking Grace (15 minutes) — *tokens*

Antigravity has to be closed, and started from the window from file 4. Otherwise its hooks use your real Grace data.

1. Open **Jam Shop** there, and ask for something small. Does the Rules tab say that R1 and R2 arrived?
2. Ask for `npm install`. Does **Why it broke** name the right step?
3. Let **Fix it** add the hook. It goes into Antigravity's own settings, for all projects. Ask for `npm install` again. Is it refused? People say that the app may not run such hooks at all.
4. Under **Connections**, let Antigravity ask Grace. Does it find Jam Shop?
5. **Undo** both.

## 24. Clean up (5 minutes)

1. In the real Grace, turn off **Keep a way back** in Jam Shop, every block, and every AI that may ask Grace under **Connections**. Turn off Ollama, unpair the browser, and remove an API key that you added only for this.
2. The agent runs this in the window from file 4. It shows what's still there, and changes nothing:

   ```powershell
   grace hook remove --all
   ```

   If it lists only the tryout's entries, run it again with `--yes`.
3. Quit Grace near the clock, close the windows, and remove the extension from the browser.
4. The agent looks first, and you read the list:

   ```powershell
   powershell -ExecutionPolicy Bypass -File scripts\tryout\remove-tryout.ps1 -Folder "$t" -Look
   ```

   Then the same without `-Look`. It asks once, and removes that folder and nothing else. It refuses while an AI's settings still name the folder, or a program from it is running.
5. Claude Code keeps its chats about the throwaway projects in your own `.claude` folder. The script names those folders, and you can delete them yourself. Codex's chats stay among your others.
6. The agent compares with step 4's notes, and removes the build with `git worktree remove ../grace-tryout-build`.

**You should see** your own Grace 0.3.0 open as before.

## Left for another day

- **Uninstalling.** It takes Grace's hooks out of every project, your real ones too, so it isn't something to try next to your own Grace. A second Windows account is the place, and it shows a first start as well.
- **Updating 0.3.0 to the next version.** It changes your real data to a form that 0.3.0 can't open. Back up `~\.grace` first.
- **Safe stop in OneDrive, on a network drive or a USB stick:** steps 8 and 9 of `m7-windows-by-hand.md` (branch `claude/safe-stop-windows-tests`). Its steps 1 to 4, 6 and 7 are in this list already, and its step 5 is for when step 15 goes wrong.
- **claude-mem** while it runs, and whether Codex writes a memory again after it was taken out. Both take days of real use.
- **How many of the Memory check's findings are right** in your real projects. That's worth an evening of its own.

## To see first: what was tested

On Linux, in a cloud container, on 2027-01-02:

- `test-tryout.ps1` passes in PowerShell 7.4: making the folder, its six projects and their history, the made-up chats, refusing wrong folders, and removing exactly the folder. That includes read-only files, and a link whose target stays.
- The joined branch's own `grace` reads the practice chats, and finds the lost rule, the broken rule and the memory. Step 5's commands work, with 20,000 files.
- `open.ps1` gives Grace the tryout's folders and leaves the window's own settings alone, with a stand-in for her program.
- PSScriptAnalyzer finds nothing in the scripts that Windows PowerShell 5.1 lacks.

**Not tested:** Windows itself, and so Windows PowerShell 5.1, the `.cmd` files, the stand-in `claude.cmd`, and every step above with the real app or a real AI. Step 2 is there for that. The times are estimates.

## For the shared documents

- **STATUS, Queue item 12:** "Follow `docs/plans/windows-tryout.md`. The kit in `scripts/tryout/` makes the throwaway folder."
- **ARCHITECTURE:** nothing. `scripts/tryout/` is no part of the product.
