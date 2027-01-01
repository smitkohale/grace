# M9: how Antigravity stores its chats

> Checked on 2027-01-01 on the maintainer's Windows computer, for the Antigravity adapter. Read-only, from copies that were deleted afterwards. This file holds structure and counts only, and every sample in it is made up. No file that looked like a login or key was opened.

## Verdict

**An adapter can be built now, and it covers most of what Grace needs.** Nothing in the chats is encrypted.

| Part | Can it be built from samples? | How sure |
|---|---|---|
| Find chats, project folder, times, model | Yes | High |
| The person's messages, the AI's answers, tool calls and results | Yes | High |
| Hooks and Grace's MCP server | Yes, from Antigravity's own guide | Medium: documented, not tried |
| Proof that the rules arrived | Mostly: the instructions the model got are stored whole, but only for the latest request, and no chat here had a rules file | Medium |
| Context compaction | Partly: seen only in two browser helper chats | Low |

One short test chat in Antigravity would settle the rules question (see "Still open").

## What was read

- **The app** ("Antigravity 2.0" in its own guide), version 2.41.3: 19 chats in `~/.gemini/antigravity/`.
- **The CLI**, `agy` 1.1.5: 2 chats in `~/.gemini/antigravity-cli/`.
- `~/.gemini/antigravity-unified-session/` is empty.
- The guides Antigravity installs in `builtin/skills/agy-customizations/`. What they say is marked "documented" below.
- `%APPDATA%\Antigravity` is the app's browser data (local storage, cookies, caches). Not opened, and not needed.
- The **IDE** is a third product and keeps its data in `antigravity-ide/` (documented). It isn't on this computer, so it's unchecked.

## Where a chat is

Each chat has a UUID. Under the product's folder:

| Path | What it is |
|---|---|
| `conversations/<uuid>.db` | The whole chat, in SQLite (with `-wal` and `-shm` beside it while in use) |
| `brain/<uuid>/.system_generated/logs/transcript_full.jsonl` | The same chat as plain JSON lines |
| `brain/<uuid>/.system_generated/logs/transcript.jsonl` | The same lines with long fields cut; `truncated_fields` names them |
| `brain/<uuid>/.system_generated/logs/chunks/…` | The logs in numbered pieces. A piece can end in the middle of a line, so join them before reading. Not needed |
| `brain/<uuid>/.system_generated/messages/`, `subagents/`, `tasks/`, `steps/` | Messages between agents, helper chats, and long outputs |
| `conversation_summaries.db` | An index of chats: title, preview, folder, times, parent |
| `history.jsonl` (CLI only) | What was typed: `display`, `timestamp`, `workspace`, sometimes `conversationId` and `type` |
| `implicit/<uuid>.pb` (CLI only) | 3 small binary files, purpose unknown, not read |

All 21 databases have a log. **Use the database as the source and the log as a fallback**, because the log leaves things out:

- results of `command_status` (17 of 17) and a few others (6);
- everything before a fork, in the one forked chat: its log starts at step 150, its database at 0;
- model and token counts, in 513 of 836 answers, including every CLI one.

What both hold agrees: all 836 answers and their thinking, and every time, were the same.

## The log

One JSON object per line; 2,038 lines, none broken. Field names:

`step_index`, `source`, `type`, `status`, `created_at` (UTC), and when they apply `content`, `thinking`, `tool_calls[]` (`name`, `args`), `media[]` (`mime_type`, `uri`), `model`, `input_tokens`, `cache_read_tokens`, `output_tokens`, `exit_code`, `error`, `error_code`.

| `source` | `type` | Meaning |
|---|---|---|
| `USER_EXPLICIT` | `USER_INPUT` | A request |
| `MODEL` | `PLANNER_RESPONSE` | The AI's answer, thinking and tool calls |
| `MODEL` | `RUN_COMMAND`, `VIEW_FILE`, `CODE_ACTION`, `LIST_DIRECTORY`, `GREP_SEARCH`, `GENERIC` | A tool's result |
| `SYSTEM` | `SYSTEM_MESSAGE`, `ERROR_MESSAGE`, `CONVERSATION_HISTORY`, `CHECKPOINT` | Added by Antigravity |

- `status` is `DONE`, `RUNNING`, `ERROR`, `CANCELED` or `INVALID`. `RUNNING` can stay in the log after the step has finished.
- Sort by `step_index`: 3 of the 21 logs aren't in order.
- Tool calls carry **no id** here. Results follow in the order of the calls; after sorting, that gave the right pair 1,002 times out of 1,004.
- Results start with `Created At:` and, once finished, `Completed At:` lines.

Made-up sample:

```json
{"step_index":0,"source":"USER_EXPLICIT","type":"USER_INPUT","status":"DONE","created_at":"2026-01-02T03:04:05Z","content":"<USER_REQUEST>\nAdd a blue button\n</USER_REQUEST>\n<ADDITIONAL_METADATA>\nsample metadata\n</ADDITIONAL_METADATA>"}
{"step_index":1,"source":"SYSTEM","type":"CONVERSATION_HISTORY","status":"DONE","created_at":"2026-01-02T03:04:05Z"}
{"step_index":2,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","created_at":"2026-01-02T03:04:07Z","model":"sample-model","input_tokens":1200,"cache_read_tokens":800,"output_tokens":40,"thinking":"Sample thinking.","tool_calls":[{"name":"run_command","args":{"CommandLine":"npm test","WaitMsBeforeAsync":1000,"toolSummary":"Run tests"}}]}
{"step_index":3,"source":"MODEL","type":"RUN_COMMAND","status":"DONE","created_at":"2026-01-02T03:04:08Z","content":"Created At: 2026-01-02T03:04:08Z\nCompleted At: 2026-01-02T03:04:09Z\nsample output"}
{"step_index":4,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","created_at":"2026-01-02T03:04:10Z","content":"The button is blue."}
```

## The database

`PRAGMA user_version` is 1 in all 21 (3 in the index). The tables are the same in the app and the CLI:

```sql
CREATE TABLE trajectory_meta (trajectory_id text PRIMARY KEY, cascade_id text, trajectory_type integer, source integer);
CREATE TABLE trajectory_metadata_blob (id text DEFAULT "main" PRIMARY KEY, data blob);
CREATE TABLE steps (idx integer PRIMARY KEY, step_type integer NOT NULL DEFAULT 0, status integer NOT NULL DEFAULT 0,
  has_subtrajectory numeric NOT NULL DEFAULT false, metadata blob, error_details blob, permissions blob,
  task_details blob, render_info blob, step_payload blob, step_format integer NOT NULL DEFAULT 0);
CREATE TABLE gen_metadata (idx integer PRIMARY KEY, data blob, size integer NOT NULL DEFAULT 0);
CREATE TABLE executor_metadata (idx integer PRIMARY KEY, data blob);
CREATE TABLE parent_references (idx integer PRIMARY KEY, data blob);
CREATE TABLE battle_mode_infos (idx integer PRIMARY KEY, data blob);
```

The blobs are **protobuf without a published schema**: fields have numbers, not names. They decode cleanly. The meanings below come from comparing them with the log, and the numbers can change in any release. So the adapter should check `user_version`, skip what it doesn't know, and fall back to the log.

`step_type`, as matched with the log: 5 `CODE_ACTION`, 7 `GREP_SEARCH`, 8 `VIEW_FILE`, 9 `LIST_DIRECTORY`, 14 `USER_INPUT`, 15 `PLANNER_RESPONSE`, 17 `ERROR_MESSAGE`, 21 `RUN_COMMAND`, 23 `CHECKPOINT`, 28 `command_status` results, 98 `CONVERSATION_HISTORY`, 101 `SYSTEM_MESSAGE`, 132 `GENERIC`. The program knows over 100 types, so others will turn up.

`status`, as matched with the log: 3 done, 2 and 6 seen with `RUNNING` (6 once with `CANCELED`), 7 `ERROR`, 4 `INVALID`.

| Where | Field | Meaning | Checked |
|---|---|---|---|
| `trajectory_metadata_blob` | 1.1 | Project folder, as a `file:///` address | 19 of 21 chats have one |
| | 2.1 | Start time, in seconds | 21 of 21, likely |
| `steps.metadata` | 1.1, 1.2 | Time, in seconds and nanoseconds | Seconds: 2,038 of 2,038 |
| | 4.1, 4.2, 4.3 | On a result: the call's id, tool name and arguments (JSON) | 1,134 of 1,134 calls paired by id |
| | 9.2, 9.3, 9.5 | Tokens: input, output, read from cache | 323 of 323 |
| `steps.step_payload`, type 14 | 19.2 | What was asked, without the wrapping | 87 of 91; the other 4 had no text |
| type 15 | 20.1, 20.3 | Answer, thinking | 836 of 836 |
| | 20.7 (1, 2, 3) | Tool calls: id, name, arguments (JSON) | All |
| `gen_metadata`, one row per model call | 2 | The steps the call made (packed numbers) | 868 of 868 include an answer |
| | 1.19 | Model | Set in 868 of 868. The name can differ from the log's |
| | 1.1 | **The full instructions sent to the model** | Last row only, 21 of 21 |
| | 1.16 (1, 2) | The same in named sections, such as `user_information` and `customizations` | Last row only |
| | 1.2 | **The messages sent** (2: 1 user, 2 AI, 4 tool result; 3: text; 6: calls; 7: call id) | Last row only, 21 of 21 |
| | 1.8 (1, 2, 3) | The tools offered: name, description, schema | Last row only |

Made-up row for a test, in protobuf text form with field numbers:

```text
steps(idx=2, step_type=15, status=3)
  metadata:     1 { 1: 1767323047  2: 0 }  9 { 2: 1200  3: 40  5: 800 }
  step_payload: 20 { 1: "I'll run the tests."  3: "Sample thinking."
                     7 { 1: "call_1"  2: "run_command"  3: "{\"CommandLine\":\"npm test\"}" } }
steps(idx=3, step_type=21, status=3)
  metadata:     1 { 1: 1767323048  2: 0 }  4 { 1: "call_1"  2: "run_command"  3: "{\"CommandLine\":\"npm test\"}" }
gen_metadata(idx=0)
  data: 1 { 1: "<user_information>sample</user_information>"  16 { 1: "user_information"  2: "sample" }
            2 { 2: 1  3: "Add a blue button" }  19: "sample-model" }  2: [2, 3]
trajectory_metadata_blob(id="main")
  data: 1 { 1: "file:///c:/work/sample-app" }  2 { 1: 1767323045 }
```

**Reading it safely:** a database in use keeps its newest steps in the `-wal` file. Copy the `.db` and `-wal` together and read the copy, or open it read-only and allow for the WAL.

## Telling things apart

- **Project folder:** `trajectory_metadata_blob` 1.1 (19 of 21), or `workspace_uris` in the index (18 of 20 in the app, 6 of 6 in the CLI). `project_id` leads to `~/.gemini/config/projects/<id>.json` (19 of 19), which has the name and folders. A chat can have no folder at all.
- **Title:** often empty in the index (21 of 26). Use the start of the first request instead.
- **The index isn't complete:** it listed 7 chats that have no database and missed 2 that do. List the databases, and use the index for extras.
- **What the person said:** only the text in `<USER_REQUEST>`, or field 19.2. Around it Antigravity adds `<ADDITIONAL_METADATA>` and sometimes `<USER_SETTINGS_CHANGE>`.
- **Voice:** 34 of 91 requests have `<talker_agent_context>` inside `<USER_REQUEST>`. That part comes from Antigravity's voice agent, so don't quote it as the person's words.
- **Helper chats:** 8 of the 20 app chats in the index have a parent (`parent_conversation_id`). A helper's first message also says `USER_EXPLICIT`, although the other agent wrote it. Leave helper chats out of "what the person asked".
- **Forked chats:** one, with a row in `parent_references` holding the parent's id.
- **File edits** come under two sets of tool names: `write_to_file`, `replace_file_content`, `view_file` with `TargetFile` or `AbsolutePath`, and `write_file`, `edit_file`, `read_file` with `Path`. Commands are always `run_command` with `CommandLine`.
- **Task lists:** `update_steps` calls (`steps`), 27 seen.
- **Antigravity's version** isn't in any field I recognised.

## Compaction

**A `CHECKPOINT` step is not proof of a compaction.** There are 10 in the 21 chats:

| Seen | How many | What happened to the context |
|---|---|---|
| Early, at step 3 or 4, starting `{{ CHECKPOINT 0 }}` | 7 | Nothing was dropped in 6; the other chat ended there |
| Later, starting `{{ CHECKPOINT 1 }}` | 1 | Nothing was dropped; it went on growing to 207,000 tokens |
| In browser helper chats, with no number | 2 | It fell from about 61,000 to 19,000 tokens, and from 74,000 to 18,000 |

The numbered ones say that earlier parts "have been truncated" even when nothing was. So Grace should call it a compaction only when the next answer's context (input plus cached tokens) is much smaller. After both real ones, the last stored request also held fewer messages than the chat has steps (20 and 14 of 57).

What an ordinary long chat looks like after a compaction is still unknown.

## Rules files

Documented:

- `AGENTS.md` and `GEMINI.md`, in every folder from the working folder up to the repository's root.
- `.agents/rules/*.md` and `.agents/rules.json` on the same path. Rules marked `trigger: model_decision` are only offered to the model, not sent.
- Global ones in `~/.gemini/config/`. The guide for moving settings also names `~/.gemini/GEMINI.md`.
- `CLAUDE.md` isn't on the list of files it loads.
- **Limits** (the app's guide; the CLI's older one doesn't mention them): a file is cut at 24,000 bytes. All rules share 20,000 tokens, and past that the model gets only a file's path, not its text. Grace could warn about both.

**Does the chat show that they arrived?** It should. Field 1.1 of the last `gen_metadata` row is the whole instruction text, so Grace can look for each rule in it, with no guessing. The program also contains the heading "The following are user-defined rules" and a `<RULE[name]>` wrapper.

But **none of the 21 chats shows it happening**: no chat folder that still exists has a rules file, 4 chats' folders are gone, and neither that heading nor the wrapper is anywhere in the stored chats. The word `AGENTS.md` in 3 of them is only Antigravity's own explanation of the feature, so searching for the file name would give a false "arrived". Look for the rule's text.

**Only the latest request is kept.** Older rows lose their instructions and messages, so Grace can't look back and prove what the model had at an earlier turn. To keep a history, it has to read the chat as it goes, for example from a hook.

## Hooks and MCP

All documented, none tried. This computer has no `hooks.json` in the global folder, and I left `mcp_config.json` closed because it can hold keys.

- **Hooks** are Antigravity's own `hooks.json`, in a project's `.agents/` or, as another settings root, `~/.gemini/config/`.
- **Events:** `SessionStart`, `PreToolUse`, `PostToolUse`, `PreInvocation`, `PostInvocation`, `Stop`. The guide in CLI 1.1.5 doesn't list `SessionStart`.
- **They give Grace** the chat's id, folders and `transcriptPath`, as JSON on standard input.
- **They let Grace** add a note (`injectSteps` with `systemMessage`, from `SessionStart` or `PreInvocation`) and refuse a tool call (`PreToolUse` with `"decision": "deny"`).
- **No compaction hook.** `PreInvocation` runs before every model call, so it's the place to notice one. Use `invocationNum == 0` to act once per turn, and keep it fast.
- Answers are checked strictly: an unknown key makes Antigravity ignore the whole answer. On Windows, commands run through `cmd /c`, not Git Bash as in Claude Code.
- **MCP:** `~/.gemini/config/mcp_config.json`, with `mcpServers.<name>.command`, `args` and `env`. That fits Grace's server. The file can hold other servers' keys, so Grace must never show or copy the rest of it.

Made-up sample:

```json
{"grace":{"PreInvocation":[{"type":"command","command":"grace-sample hook","timeout":5}],"PreToolUse":[{"matcher":"run_command","hooks":[{"type":"command","command":"grace-sample hook"}]}]}}
```

## What can't be known

- What the model had at earlier turns, unless Grace was watching.
- Anything Google adds on its servers.
- Official names for the protobuf fields, and when they'll change.
- The IDE's format, macOS and Linux paths, and versions other than the two here.

## Still open

1. **How rules look when they arrive.** One chat in the Antigravity app, in a made-up folder with a small `AGENTS.md`, would show it. It uses the maintainer's Google account, so it needs them.
2. **Compaction in an ordinary long chat.** Until one is seen, treat it as "possible", not certain.
3. Whether hooks and MCP work on Windows as documented.

## Recommended build

1. Read the databases, with the log as the fallback. Find both product folders, and `antigravity-ide/` if it's there.
2. Test with databases made in the tests from the tables and field numbers above. A small protobuf reader is enough, so no new dependency should be needed.
3. Show delivery as "arrived" only when the rule's text is in the latest request. For earlier turns, say that it isn't on record.
4. Label hooks and MCP "not tried" until someone has run them in the real app.

## For the other documents

Left alone, since this task covers one file:

- **Spec §7.6** says the transcript format is unverified, calls `antigravity/` the IDE's folder (it's the app's; the IDE's is `antigravity-ide/`), and says hooks are inherited from Gemini CLI (they're its own `hooks.json`).
- **`docs/STATUS.md`** also lists `antigravity/brain/` as IDE data.
- **`discover.rs`** reports the CLI's folder when both exist, and doesn't look for `antigravity-ide/`.
