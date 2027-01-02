# Grace: Design Guide

*How Grace looks, sounds and feels. Read this before any UI, copy or setup work. Updated 2027-01-02.*

---

## 1. Complex inside, simple outside

Grace's engine is sophisticated. Users should never feel that.

1. **Answer first, evidence on tap.** Every screen leads with one plain sentence. Details sit behind "Show evidence".
2. **One clear next step.** Every alert has one recommended action button, plus "Not now".
3. **Undo everything.** Any change Grace makes can be undone from the same place for 30 days.
4. **No terminal, no file editing.** Everything a normal user needs works in the app. The CLI is for power users and automation.
5. **Safe defaults.** Private by default, no AI required, advanced options under "Advanced".
6. **Calm, not noisy.** Notify only when action is needed, and never more than once per problem.
7. **Fast feel.** Navigation under 100 ms. Slow work runs in the background while Grace shows her "thinking" state.
8. **Accessible.** WCAG 2.2 AA:
   - keyboard navigation, screen-reader labels and visible focus;
   - colour is never the only signal;
   - reduced motion is respected;
   - usable at 200% zoom, with nothing scrolling sideways down to 320 px wide;
   - every screen names itself in the window title ("Chats · Grace").

   `ui/e2e/accessibility.spec.ts` checks contrast, reflow, titles, the skip control and screen-reader labels on every screen, in light and dark.

---

## 2. Setup: two minutes, no terminal

### Install
- The website's download button picks the right installer for the visitor's OS.
- Windows: per-user installer, no admin rights. macOS: drag to Applications. Linux: .deb.
- The installers aren't signed yet, so the download page says what to expect:
  - Windows: "Windows protected your PC", then More info and Run anyway. Where Smart App Control is on, Windows can block Grace, and there's no such step. The free ways to sign, and why they wait, are in `docs/plans/windows-signing.md`.
  - macOS: the one-time "Open Anyway" step in System Settings. This stays, because Apple's signing costs money.

### First run: four short steps, each skippable, with Grace guiding

1. **Hello.** Grace waves: "Hi, I'm Grace. I keep your AIs on the same page. Setup takes about two minutes." [Let's go]
2. **Find your tools.** "Let me look for the AI tools you use." Grace scans read-only and shows cards: Claude Code ✓, Codex ✓, Ollama ✓, Cursor (not found). Each card says exactly which folder she will read, with a toggle.
3. **Your rules.** Pick a project folder, or one of the recent projects Grace found. Grace imports rules from AGENTS.md or CLAUDE.md as cards. The user ticks the ones that matter and can add new ones in plain words ("Never touch the migrations folder").
4. **Give your AIs your rules.** Each change Grace would make, in plain words, with a checkbox and "Show exact changes", then **Add my rules**.
   - In M1: "Add a rules block with 2 rules to AGENTS.md", and "Add @AGENTS.md to CLAUDE.md" when the project has a CLAUDE.md.
   - This step adds no hooks. From M2, Grace adds its hooks to the project's `.claude/settings.local.json` only when a rule's block is turned on, from Fix it or the Rules tab, with the same preview and yes.

   Then, optionally: "Want me to answer questions?", and **Choose who writes my answers**: No AI (default) · On this computer (Ollama) · Use a key from an AI company (API key).

**Done:** the Home screen with the first "Where you left off" card, or a friendly empty state.

### Setup rules
- Nothing changes on disk before the user says yes. Every change is listed in plain words, with the exact diff on request.
- Grace backs up anything she edits. Undo restores it.
- "Remove Grace completely" (Settings) undoes every change and deletes Grace's data after confirmation.
- Power users get the same flow in the terminal: `grace init`.
- Agent plugins are a second way in: Grace's Claude Code or Codex plugin offers to install the app, with consent.

---

## 3. Screens

**Layout:**
- A sidebar (Home · Projects · Problems · Chats · Suggest an AI · Settings), the main area, and the Ask Grace drawer on the right.
- Minimum window 960 × 640.
- On narrow windows, including the smallest one at 200% zoom, the sidebar becomes a top bar and tables stack into lines.
- People can zoom the desktop window with Ctrl or Cmd and + or −.

### Home: "Where you left off"
- Grace greets the user with today's status: "All rules reached your AIs today." or "1 thing needs a look.", with each thing named and linked to where to look. She promises only what was checked: with no rules checked today she says "Nothing needs a look today."
- One card per project worked on in the last 30 days, newest first: last tool and when, what you last asked, files changed, open tasks, problems. Long lists show five, then "and 12 more". How many changed files aren't saved in git yet appears a moment after the card, since git can be slow.
- Each card ends with one **Next step**, and a link to act on it: "Look at why “Use pnpm, never npm” (R1) broke.", "Carry on with “Add the tea list”.", "Check the 3 changed files, then save them in git (commit).", or "Pick up from what you last asked".
- Buttons: **Open project**, and from M4 **Continue in…**: the other AI on this computer that Grace can read (Codex after Claude Code, and the other way round; ChatGPT, Claude and Gemini have a link below it, since M6). It's the project page's main button too.
- Each broken or lost rule is named by its own words first, then its number: "“Use pnpm, never npm” (R1) was broken in Maple & Moss."
- A move that lost rules is one of the things that need a look: "“Use pnpm, never npm” (R1) was lost in Maple & Moss when you moved to Codex."
- An AI's memory that goes against a rule is one of them too, when Grace is sure (M7): "Claude Code's memory goes against R1 in Maple & Moss." It leads to the Rules tab. So is an AI that asks the person to step in.
- When there's an AI on this computer that Grace doesn't read yet, one line offers it: "I found Codex on this computer. Shall I read its chats too?", with the folder she'd read, **Read its chats** and **Not now**. She asks once.
- Empty state, with Grace: "No chats in the last 30 days. Start one in Claude Code or Codex and I'll pick it up." It names the AIs she reads. During the first scan she says she's still reading.

### Continue in… (M4)
- **Before:** a page only when there's something to decide. "Codex wouldn't get R1 and R2.", the rules in full, the exact change that puts it right, then **Add them and continue** or **Continue without them**. When all of them would arrive, the button on that page is just **Continue in Codex**.
- **After:** a page of its own, called "Moving to Codex", and "Moved to Codex" once the note is there. Its headline says what to do now: "Press Enter in Codex", or "Paste your note in Codex" when the app couldn't be opened or can't fill the note in, with the steps in order. Continue has copied the note either way, and **Copy the note** copies it again.
- She watches for the note while the page is open, and then the headline says what arrived: "Codex received 5 of 5 rules and your note." Below it, each rule and decision with its status cube and why, and the line she checked.
- If rules got lost: why, and one button that puts it right, usually **Continue again in Codex**, because a chat keeps the rules it started with.
- **What I changed** lists the change to AGENTS.md, with Undo. **Show the note** has the note's exact words.
- An edited note, half a note, a note in another folder or one that never arrives is said plainly, and is never a problem.
- With no other AI on this computer, the project's page says so and offers the web chats: "I didn't find Codex or Antigravity on this computer. You can still continue in a web chat:"

### Continue in ChatGPT, Claude or Gemini (M6)
- One page for all web chats. The site is picked there, and the text shows in full before **Copy** copies exactly that.
- What didn't fit is listed by name, and "Include everything" asks for a longer text.

### Project
- Tabs: **Overview**, **Rules**, **Tasks** and **Save points** (M7). Problems and Chats are screens of their own, in the sidebar.

### Overview tab
- **Tell new chats where you left off:** a switch, off until the person turns it on. It shows the exact note and the change to Claude Code's settings first, then waits for a yes. Once it's on, "What the note says now" shows the current one. Where Antigravity is used too, a line says that its new chats don't get the note.
- The last 7 days as a timeline, by day, newest first: chats and when they changed, moves to another AI, problems, decisions and tasks. A chat's line says which AI, how long and how many files changed. A move's says how many rules arrived, and opens its page. The others open the chat at the line they came from. The small context graph joins it after the public beta.

### Tasks tab
- **Your tasks** first: add, tick and delete, with Undo. They stay on this computer, and the tab says so.
- **From your chats:** each chat's task list as the AI last left it, with done tasks folded away.

### Rules tab
- Each rule is a row with one status cube per AI used in the project, each checked in its latest chat there: reached, cut short, lost, not checked yet (section 6). With only one AI there's one cube, and its name is left out. One line says how far that goes: "Reached means the AI got the rule. It doesn't show whether it followed it."
- The **Important** switch on a rule: Grace tells the person when that rule gets lost, and it goes first where there isn't room for all of them.
- Add or edit rules in plain words. "Advanced" reveals the automatic check in plain words ("The AI runs a command with “npm”"), Grace's suggestion with "Use this", a small editor, and the Block switch ("Block steps that break R1"), which shows its changes and waits for a yes.
- **What's left to do** (M4): when a block is on but an AI doesn't run it, a card above the rules says so. If the AI's settings don't have it, the card shows the change and a button that adds it. If Codex waits for the person, it says "Press Trust in Codex, so it can ask me first" with three steps and a button that opens that page. It goes away by itself once it's done, and says so. The rule's Block switch says "It doesn't work in Codex yet." and leads to the card. The note's switch on the Overview tab and Why it broke use the same card.
- **Your AIs' memories** (M7): a card for each thing an AI wrote down for itself that goes against a rule. It says what both say, why, and Sure or Likely. **Take it out** shows the lines that go and waits for a yes, then offers Undo. **It's fine** puts it away, and it can be shown again. claude-mem's memory is the person's to change, and the card says which number to delete.
- One line leads to the **Quick check** (M7), and says so when the latest chat was summarised and not checked since.
- When something doesn't work with an AI the project uses, a line says so instead of showing nothing: "Antigravity: I read its chats, but not what it writes down for itself, and I can't ask it a Quick check." (M9)
- Each rule says how often its block stopped a step this week ("Blocked 1 step this week"), and links to Why it broke while a problem is open. The project's decisions are listed at the end.

### Quick check (M7)
- A page of its own. It asks a copy of the latest chat, or a new one, and shows the cost and the exact questions before **Ask now**. It goes on when the page is left, and **Stop** ends it.
- The result names the missed rules first, then each answer: Right, Wrong, Didn't know or No answer, with the AI's words as "Model opinion". One next step: **Copy the missed rules**, or after a new chat, **See whether they arrived**.

### Save points tab (M7)
- What needs you comes first, then the switch, **Keep a way back**, the save points, and always what those leave out. "A save point is a copy of your files that you can go back to." stands there once.
- Going back is a page of its own: what would change, "Stop the AI in this project first", **Go back**, then **Undo**.

### Problems
- Every broken rule, newest first: the rule, the project, a verdict chip and when. A fixed problem says Fixed until its fix is undone.
- Problems come from watched checks and from "This broke a rule" on any message of a chat, in projects with rules. It asks which rule and what went wrong, then opens Why it broke.
- Empty state, with Grace: "No problems found. When an AI breaks one of your rules, I'll show you why here."

### Why it broke
- One sentence first: "Claude Code ran `npm install` although R1 says “Use pnpm, never npm.” R1 was in what it received, and nothing contradicted it." After a move (M4): "Codex ran `npm install` although R1 says “Use pnpm, never npm.” R1 reached Claude Code, but was lost when you moved to Codex: it's in CLAUDE.md, which Codex doesn't read."
- A verdict chip (e.g. "Ignored") with a one-line explanation, and how sure Grace is, with its reasons.
- A timeline of each time the chat changed, with the rule's status cube at each one and the break marked.
- **Fix it** (with undo) as the main button. Every change is shown first, with a checkbox for the optional ones; for Asked otherwise later, the decision in the person's words. **Not now** leaves it. A verdict with no fix yet gives advice and **Save report**.
- **Show evidence** expands the lines of the chat it rests on, read from the person's own file.
- Under the timeline, a quiet button, **Find the moment** (M8). Once it's found, its sentence stands there and the moment is marked in the timeline. Only for Claude Code, because the others don't keep what they sent.
- After a fix, small print: "I saved a test so this can't come back silently.", and Undo.

### Ask Grace (drawer)
- Available from every screen, from the button at the top of the sidebar or with Ctrl or Cmd and K. Escape closes it. It's a column beside the page on wide windows and lies over it on narrow ones, and it stays open while the person looks at a source.
- **Look in** (all projects, or the one on screen) and **Who answers**: "No AI: just what I find", the models in Ollama, marked "(on this computer)" or "(cloud)", and the cloud AIs that are set up.
- An answer shows the text, "Model opinion" with the model's name, and **What I found**: numbered, each with Open. A number in the answer is a link only when it's one of those. An answer without one says "It names no source, so check it against what I found."
- Before anything goes to a cloud model, a preview shows exactly what leaves the computer: "Going to Groq (cloud)", how many notes, how many secrets are hidden, **See it all**, **Send** and Cancel.
- A change to a task is a button that says what it does, then "Added" with Undo. An AI's proposal never happens by itself.
- "Clear this chat" asks once more. "Chats stay on this computer."

### Suggest an AI
- "What do you want to do?" plus toggles: Free only · Runs on my computer.
- Up to five ranked cards, each with a "Why" section, a "From your projects" section, and a "Last checked" date with the page the facts are from. Best match first; among equals, the AIs already in use, then cheaper ones.
- "From your projects" gives counts with their totals, or "Not enough yet" under five chats in 90 days. They don't change the order.
- Local models that need more memory than this computer has are left out, and one line says how many. "(my estimate)" marks a need that its maker doesn't state.

### Scoreboard (M9)
- A page of Suggest an AI, reached from there. A period and a project to choose, both kept in the address.
- A card for each AI, the one used most first, and a line that says this isn't a ranking. Three counts with their totals, each with the count that AIs are compared by, or "Not enough yet" and what it takes. Each opens its chats, what went wrong first, and each of those opens the chat at its line. Models and versions are folded under their AI.
- Side by side names a difference only when luck is an unlikely reason; otherwise "No clear difference. It could be chance."
- No percentages, and no colour for who did well. How this is counted is at the end.

### Settings
- **What I read:** a switch for each AI whose chats Grace can read, with the folder. Turning one off keeps what she has already read. When Codex has compressed some of its chats, she says how many she can't read.
- **AIs that can look things up in Grace:** a switch for each AI on this computer, off at first. Turning one on shows Grace's entry first, and it counts from the next chat. While it works, that AI can then look up the rules and where you left off, and save a decision, a task or a rule it broke.
- **Who writes my answers:** the AIs for Ask Grace. Pick one from Ollama, or **Use a key from an AI company (API key)**: "Check it" tries it, then a model is picked and saved. Each card has Use this one or Stop using it, Change and Remove, and Remove also deletes the key. The key's field says where it's kept.
- **About you** (M6): a few lines that go into the text for web chats, with Undo after each save.
- **Your Ollama chats** (M6): the switch, **Let me see your Ollama chats**, with the address to give other apps. A question about a model or a web search on Ollama's servers comes first, and **Keep it here** is its main button.
- **Browser extension** (M6): **Pair a browser** shows the code, and the paired browsers are listed. The code stops working when the page is left.
- **Changes to your files:** every change Grace made, with Undo.
- Every tool, Connected or Not connected, with what Grace changed and an Undo button.
- Still to come: privacy, and "Remove Grace completely".

### About Grace
- Linked at the bottom of the sidebar. Grace waves, next to her version and her own license.
- **Made with open source:** every part other people made, in four folds: Fonts, The window, The engine, Also inside. Each part opens to its license text, and says where its source is when its license asks for that.

### Tray / menu bar
- A status line, Open Grace, Pause watching (blocks and notes go on), Quit. Still to come: Copy project info for….
- The status line names the latest problem, the rule's own words first: "“Use pnpm, never npm” (R1) was broken in Maple & Moss", or "“Never edit files in migrations/” (R2) was lost in Maple & Moss when the chat was summarised". With no problem, it says where you left off: "Last worked in Maple & Moss, 2 hours ago".
- While she looks for a moment, it says "Looking for the moment: 7 of at most 27". That comes before every other line, also while paused, because it costs money.
- After a check that failed, it says "Grace couldn't check your chats" instead. She tries again every minute until one works.
- Closing the window keeps Grace in the tray and frees the window's memory. Open Grace, or a click on the tray icon, brings it back.
- Only one Grace runs. Opening her again, from a shortcut or the Start menu, brings her window back.
- Windows 11 hides a new app's tray icon behind the ^ next to the clock. Until it's dismissed, a note in the desktop window's sidebar says that closing it doesn't stop Grace, and where her icon is: "Closing this window doesn't stop me: I keep watching from the tray. To open me again, click ^ next to the clock, then my icon." On a Mac it names the menu bar.
- The window starts in the page's colour, light or dark as it was last time, so it isn't blank white while the web view starts. The very first window waits until the web view is ready, because nothing says yet which theme to use.

### Notifications
- Only for problems that need action, one per problem, and they can be turned off. Clicking one opens "Why it broke".
- A click opens the page it's about. Opening Grace within five minutes of a notification goes there too, once.
- From M2, one notification for the rules a check finds broken: "R1 was broken in Maple & Moss", or "3 rules were broken". Steps Grace blocked as asked, and flags, never notify.
- From M4, one for each move that lost rules: "R1 was lost when you moved to Codex", or "2 rules were lost when you moved to Codex". None for rules the person left behind on purpose, or changed since.
- From M7, one for memories that go against a rule, when Grace is sure: "Claude Code's memory goes against R1", or "3 memories go against your rules". And one for each time an AI asks the person to step in: "Claude Code asks you to step in".
- From M8, one when looking for a moment ends, unless Grace's window is in front or the person stopped it.

### Browser extension popup (M6)
- Built in `extension/`, with Grace's small avatar. Pairing once with the six digits from Settings.
- A project picker with "No project". **Add my project info**, with **See what goes in** beside it. She never sends it: "send it yourself". **Save this chat** says how many messages it saved, with Undo. **Unpair this browser**.
- When a page isn't recognised she says so and saves nothing, and offers **Copy it instead** when it couldn't add the text.

### Find the moment (M8)
- A page of its own, from Why it broke, with one main button in each state.
- First what goes where, what it likely costs and the limit, which can be changed. **See what's sent** opens every request. Right above **Send and look** stands how many parts look like a secret, and that they're sent as well.
- Without an API key, the page shows the cost and leads to Settings, under "Who writes my answers".
- While she looks: the answers and the cost so far, and **Stop**. Leaving the page doesn't stop it.
- The answer says that it's how the AI acts when it's asked again, not proof of what it did then. With it: what came in just before, how sure she is, and every point she tried.

### Empty states
- Teach the next step, with Grace: "No chats yet. Start one in Claude Code or Codex and I'll pick it up."

### When a check fails
- Every page that checks your chats says so at the top: "I couldn't finish checking your chats, so what you see here may be out of date. Your data is safe." When a folder with an AI's chats can't be read, it names the AI: "I couldn't read all of Claude Code's chats, so what you see here may be out of date. Your data is safe." What was read from that folder before stays.
- **Try again** checks again. **Show details** has the reason, as the computer gave it.
- What Grace already knew stays on the page. She never says there's nothing, or that all is well, when she couldn't look.

---

## 4. Words

Use plain labels in the UI. The aviation names are the brand: use them on the website, in docs and in tooltips.

| UI label | Brand name | Internal term |
|---|---|---|
| Rules | Keep | `keep.toml` |
| Delivery check | Manifest | `rule_deliveries` |
| Why it broke | Probable Cause | `verdict` |
| Find the moment | Bisect | `bisect` |
| Quick check | Readback | `readback` |
| Memory check | Clearance | `clearance` |
| Save points | Go-Around | `safe_stop` |
| Scoreboard | Retention Index | `retention` |
| When the chat changed | Boundary | `boundary` |
| Continue in… | Hand-off | `handoff` |

**One idea, one word.** The people who use Grace don't program. So the app, the tray, notifications, what the CLI prints and the guide all say it the same way:

| Say | Not |
|---|---|
| chat | session |
| Settings | Connections |
| save point, Save points | checkpoint, Safe stop |
| move: "Moving to Codex", "Moved to Codex" | hand-off, handed off |
| the chat was summarised, "Chat summarised" | compaction, compacted |
| when the chat changed: it started, was summarised, resumed, switched model or got new rules | context change |
| message 23: the person's message and the AI's work on it (say so once on a page) | turn 23 |
| the chat | transcript |
| Important | Pin, Pinned |
| Couldn't tell | Not on record, Couldn't check |
| block, stop a step | refuse a call, safety check |
| your AIs' instructions file (AGENTS.md) | AGENTS.md by itself |
| a key from an AI company (API key) | API key by itself |
| git's list of changes ready to save | staged |
| Add my project info | Insert context |
| token: "A token is a piece of a word." (say so once on a page) | tokens turned into words |

- **A rule goes by its own words first,** cut at about 40 characters, then its number: "“Use pnpm, never npm” (R1) was broken in Maple & Moss." A list of rules goes by number.
- **The old words stay** in the names of CLI commands and flags, the API, code, files and the database, and in texts that an AI reads. Codex's own words stay as Codex writes them: Trust, Hooks, User config, `/hooks`.
- **These names stay as they are:** Model opinion, Block, Scoreboard, Quick check, Ask Grace, Find the moment, memory.
- `ui/src/strings/en.test.ts` fails when an old word comes back.

**Verdict labels:** Never reached the AI · Couldn't tell · Lost when the chat changed (say how: it started, was summarised, resumed, switched model or got new rules) · Lost when you moved to Codex (or the AI it was) · Cut short · Asked otherwise later · The block didn't work · Ignored.

### Writing rules
- Short sentences, everyday words, active voice.
- Say what happened, why, and what to do, in that order.
- Never blame the user or any AI vendor. Describe, don't judge: "R1 didn't reach Codex", not "Codex failed you".
- Numbers over adjectives: "3 of 6 rules", not "some rules".
- Usually no exclamation marks; never more than one per screen.
- Errors say what went wrong, whether data is safe, and what to try.

---

## 5. Grace, the mascot

**Look:** a small, calm, low-poly robot. White angular hair with teal streaks and a single strand standing up on top, square black eyes lit with warm amber, teal plus marks on her cheeks, a black ribbon, a black scarf with a teal diamond emblem, black boots with teal bands, and a tail that trails small floating teal cubes.

**The cubes are the story.** They are the pieces of context Grace carries between AIs, and the same cube is the UI's status symbol (section 6). The mascot and the product say one thing.

**Personality:** an air-crash investigator in a tiny body. Calm, precise, kind, evidence first, never blames. Helpful, not chatty.

**Voice:** first person, short, warm, plain.

| Moment | Grace says |
|---|---|
| Welcome | "Hi, I'm Grace. I keep your AIs on the same page." |
| All clear | "All 6 rules reached Claude Code today." |
| Problem | "R1 was lost when you moved to Codex. Want me to fix it?" |
| Working | "Reading your chats…" |
| Fixed | "Done. I'll send R1 again each time a chat is summarised. [Undo]" |
| Error | "I couldn't read Codex's chats. Their files may have moved after an update. Your data is safe. [Show details]" |

### States (poses)

| State | Where | Pose |
|---|---|---|
| Hello | Onboarding, About | Waving |
| Thinking | Scans, loading | Cubes circling her |
| All clear | Home with no problems | Relaxed, eyes softly curved |
| Found something | Problem alerts | Top strand up, amber eyes brighter |
| Investigating | Why it broke | Holding a small clipboard |
| Carrying | While you move to another AI | Tail cubes streaming away along her tail, with a few more joining in |
| Sleeping | Paused, or nothing yet | Eyes closed, cubes resting |

**Where she appears:** onboarding, empty states, the Home greeting, problem alerts, the chat drawer avatar, the tray menu header, the extension popup and the website. Data screens (Rules, Chats) stay clean.

**Live 3D (maintainer's decision, 2026-11-27):** Grace is a real low-poly 3D model drawn with three.js, matching the master render's camera, colours and soft studio light.
- **Interaction:** she turns her head toward the pointer, blinks, and perks up her top strand on hover. Clicking her, or pressing Enter or Space on the big Grace, makes her wave, hop and burst her cubes. You can drag to turn her, and she springs back.
- **Restraint:** one live Grace per screen. At most 30 frames a second when idle. The 3D code loads only on screens that show her.

**Motion:** subtle. A 2 px bob, a blink every few seconds, slowly floating cubes. With the system's "reduce motion" setting she holds a still pose. She pauses when the window is hidden or she's scrolled away. Without WebGL she's a still image of the same model.

**Don't:** stretch or recolour her, place her on busy backgrounds, give her long paragraphs, or show her in front of an error. Problems get a clear message first; Grace supports it.

### Assets (`assets/brand/`)
- **The master:** `grace-mascot.png`, the reference for everything else.
- **The 3D model** in `mascot/`:
  - `build_grace.py` builds `grace.glb` in headless Blender. Every part is placed from measurements of the master, and `--compare` renders a front view aligned to it for overlays.
  - Keep the model at or under 300 KB.
- **Stills of the same model:**
  - `mascot/renders/grace-{512,256,128}.webp` (transparent), from `ui/scripts/render-stills.mjs`;
  - `mascot/renders/grace-icon-1024.png`: the head on her warm card, for the app icon.
- **Placement:** show Grace on a card with the master's warm gradient (`--mascot-bg`), in dark mode too.
- **Tray:** a flat, single-colour glyph of her two square eyes (`ui/src/mascot/GraceGlyph.tsx`), because a 3D render is unreadable at 16–22 px.
- Keep every UI image at or under 100 KB.
- **Logo:** the terracotta leaf (`logo.jpeg`) marks the website and README only. The app icon, installer and tray use Grace herself (a head render and the flat eye glyph).

---

## 6. Visual system

### Palette (sampled from the mascot render)

```css
:root {
  --paper: #F7F1EB;        /* app background */
  --surface: #FFFBF7;      /* cards */
  --ink: #35312E;          /* text and icons (11.5:1 on paper) */
  --muted: #6F665F;        /* secondary text (5.0:1 on paper) */
  --line: #E6DCD3;         /* decorative borders */
  --teal: #55C9CD;         /* brand fills: primary buttons, reached cubes */
  --teal-strong: #137879;  /* links, teal text, cube outlines, focus ring (4.7:1 on paper) */
  --amber: #FCC067;        /* "needs a look" fills */
  --amber-strong: #A86A12; /* amber outlines and icons (4.0:1 on paper) */
  --coral: #C2412D;        /* lost / error text, icons, outlines (4.6:1 on paper) */
  --on-accent: #1F1D1B;    /* text on teal or amber fills (8.5:1 on teal) */
  --mascot-bg: linear-gradient(180deg, #DCD1C8 0%, #F3E5DB 100%);
  --radius-card: 8px;
  --radius-control: 6px;
}

[data-theme="dark"] {
  --paper: #1F1D1B;
  --surface: #2A2724;
  --ink: #F3ECE6;          /* 14.4:1 on paper */
  --muted: #B3A9A1;        /* 7.3:1 */
  --line: #3A3632;
  --teal: #55C9CD;         /* 8.5:1 on paper */
  --teal-strong: #7AD8DB;  /* 10.1:1 */
  --amber: #FCC067;
  --amber-strong: #FCC067; /* 10.3:1 */
  --coral: #F08A76;        /* 6.9:1 */
  --on-accent: #1F1D1B;
}
```

**Rules**
- On light backgrounds, `--teal` is for fills only. As text it's 1.8:1, so use `--teal-strong` for links and teal text.
- Primary buttons: `--teal` fill with `--on-accent` text in both themes.
- Status shapes and focus rings use the `-strong` colours, so they meet the 3:1 contrast needed for non-text elements.

### Status cubes

| Status | Look | Colours | Label |
|---|---|---|---|
| Reached | Solid cube | `--teal` fill, `--teal-strong` outline | "Reached" |
| Cut short | Half-filled cube | `--amber` fill, `--amber-strong` outline | "Cut short" |
| Changed | Half-filled cube | `--amber` fill, `--amber-strong` outline | "Changed" (something close, but different, arrived) |
| Lost | Hollow cube | `--coral` outline | "Lost" |
| Not checked | Dashed cube | `--muted` outline | "Not checked yet" |
| Not on record | Dashed cube | `--muted` outline | "Couldn't tell" (the rule isn't in what's on record, and some of what arrived isn't) |

Always pair shape and colour with the label or a tooltip.

### Shape, type and icons
- **Shape:** 8 px card corners, 6 px controls, flat surfaces with one soft shadow level. Mascot cards may use one chamfered corner to echo her low-poly style.
- **Type:** Inter (UI), Space Grotesk (headings), JetBrains Mono (evidence and code). All are open-licensed and self-hosted, so the app works offline. Base size 14 px, line height 1.5.
- **Icons:** Lucide, 1.5 px stroke.

---

## 7. Performance feel

- The window appears within 1 s. Home renders from the local database immediately, then refreshes.
- Anything slower than 300 ms gets a skeleton loader and Grace's "thinking" state.
- Long jobs (the first scan, "Find the moment") run in the background, with progress in the tray.
- Images are lazy-loaded; each mascot image is at most 100 KB.
- Grace's 3D model (at most 300 KB) and three.js load only on screens that show her. Her still image appears at once, and the live model fades in over it.
- The extension and the website use the same tokens, cubes and voice.
