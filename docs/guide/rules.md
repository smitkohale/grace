# Write your rules, and see whether they arrived

A rule is a sentence your AIs should follow in one project, such as "Use pnpm, never npm." You write it once. Grace brings it to your AIs, and checks that it got there.

## Add a rule

1. Open **Projects** and pick your project.
2. Open the **Rules** tab.
3. Type the rule under **Add a rule in plain words** and press **Add**.
4. If it says "Your AIs' instructions file (AGENTS.md) doesn't have your latest rules yet", press **Review changes**, look at the change, and press **Add my rules**.

The last step is the one that brings the rule to your AIs. A chat keeps the rules it started with, so start a new one afterwards.

To change a rule, press **Edit** beside it. A rule can't be deleted in the app yet.

## See whether it arrived

![The Rules tab, with a mark for each rule](images/rules.png)

Each rule has a small cube for each AI you use in this project. It shows whether the rule reached that AI in its latest chat, when the chat started or last changed.

| Cube | What it means |
|---|---|
| **Reached** | The whole rule arrived. |
| **Cut short** | Only the start of it arrived. |
| **Changed** | Something close to it arrived, but not the same words. |
| **Lost** | It wasn't there. |
| **Not checked yet** | No chat to check yet. |
| **Couldn't tell** | The AI's files don't say, so Grace doesn't guess. |

**Show evidence** names the line in the chat that Grace looked at.

For Antigravity you'll often see "Couldn't tell". It keeps only its last request, so Grace can't tell about earlier ones.

**Reached means the AI got the rule. It doesn't show whether it followed it.**

## Mark a rule as Important

Turn on **Important** beside the rules that matter most.

- Grace tells you when that rule gets lost in a chat, with one notification.
- It goes first where there isn't room for all your rules, such as in a Quick check or the text for a web chat.
- If a rule got lost in Claude Code when the chat changed, the [fix](why-a-rule-broke.md#fix-it) makes it Important. From then on, Grace sends your Important rules to Claude Code again each time a chat is summarised.

## Let Grace notice when a rule is broken

Grace needs to know what breaking the rule looks like.

1. Open **Advanced** under the rule.
2. If Grace suggests a check, press **Use this**. If not, press **Add a check** and choose what counts as breaking it:
   - **The AI runs a command with…** the words you type
   - **The AI changes files in…** a folder
   - **The AI writes text with…** the words you type
   - **The AI runs a command without another one first**
3. Press **Save check**.

From then on she notices when an AI breaks the rule, and shows it under [Problems](why-a-rule-broke.md). She doesn't judge work from before the check.

Some rules can't be checked this way, such as "Write friendly error messages." You can still [mark a broken rule yourself](why-a-rule-broke.md#mark-one-yourself).

## Stop an AI before it breaks a rule

Under **Advanced**, turn on the block. Its switch names the rule, such as **Block steps that break R1**. Grace shows what she'd change, and you press **Turn on**. Before the AI does a step that breaks the rule, Grace stops it and tells it the rule.

- **Codex needs one more step.** A card says "Press Trust in Codex, so it can ask me first". Press **Open Codex's settings** and follow the steps. Once is enough for all your projects.
- **In Antigravity,** blocks are an experiment. Grace adds one only with **Fix it**, after Antigravity ignored a rule, and nobody has tried it in the real app.
- If something goes wrong inside Grace, the AI's step goes ahead. A mistake of hers never stops your work.

## Good to know

- Your rules are in your project's `.grace` folder and in AGENTS.md. If you share the project, they go along.
- Rules cost nothing by themselves. Like everything in AGENTS.md, they're part of what your AI reads in each chat.
