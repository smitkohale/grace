# Write your rules, and see whether they arrived

A rule is a sentence your AIs should follow in one project, such as "Use pnpm, never npm." You write it once. Grace brings it to your AIs, and checks that it got there.

## Add a rule

1. Open **Projects** and pick your project.
2. Open the **Rules** tab.
3. Type the rule under **Add a rule in plain words** and press **Add**.
4. If it says "AGENTS.md doesn't have your latest rules yet", press **Review changes**, look at the change, and press **Connect**.

The last step is the one that brings the rule to your AIs. A chat keeps the rules it started with, so start a new one afterwards.

To change a rule, press **Edit** beside it. A rule can't be deleted in the app yet.

## See whether it arrived

![The Rules tab, with a mark for each rule](images/rules.png)

Each rule has a small cube for each AI. It shows what happened in that AI's latest chat, after the last context change.

| Cube | What it means |
|---|---|
| **Reached** | The whole rule arrived. |
| **Cut short** | Only the start of it arrived. |
| **Changed** | Something close to it arrived, but not the same words. |
| **Lost** | It wasn't there. |
| **Not checked yet** | No chat to check yet. |
| **Couldn't check** | The AI's files don't say, so Grace doesn't guess. |

**Show evidence** names the line in the session that Grace looked at.

For Antigravity you'll often see "Couldn't check". It keeps only its last request, so Grace can't tell about earlier ones.

"Reached" means the AI got the rule. It doesn't mean the AI will follow it.

## Hear about it when a rule gets lost

Turn on **Pin** beside a rule. Grace then sends one notification if that rule gets lost in a chat.

## Let Grace notice when a rule is broken

Grace needs to know what breaking the rule looks like.

1. Open **Advanced** under the rule.
2. If Grace suggests a check, press **Use this**. If not, press **Add a check** and choose what counts as breaking it:
   - **Commands that run** something
   - **Edits in** a folder or file
   - **Text in edits containing** something
   - **Run one command before another**
3. Press **Save check**.

From then on she notices when an AI breaks the rule, and shows it under [Problems](why-a-rule-broke.md). She doesn't judge work from before the check.

Some rules can't be checked this way, such as "Write friendly error messages." You can still [mark a broken rule yourself](why-a-rule-broke.md#mark-one-yourself).

## Stop an AI before it breaks a rule

Under **Advanced**, turn on **Block**. Grace shows what she'd change, and you press **Turn on**. When the AI is about to break the rule, Grace refuses that step and tells it the rule.

- **Codex needs one more step.** A card says "Now press Trust in Codex". Press **Open Hooks in Codex** and follow the steps. Once is enough for all your projects.
- **In Antigravity,** blocks are an experiment. Grace adds one only with **Fix it**, after Antigravity ignored a rule, and nobody has tried it in the real app.
- If something goes wrong inside Grace, the AI's step goes ahead. A mistake of hers never stops your work.

## Good to know

- Your rules are in your project's `.grace` folder and in AGENTS.md. If you share the project, they go along.
- Rules cost nothing by themselves. Like everything in AGENTS.md, they're part of what your AI reads in each chat.
