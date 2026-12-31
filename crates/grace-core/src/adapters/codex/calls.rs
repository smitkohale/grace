//! The tool calls and answers in one line of a Codex session.
//!
//! The reader keeps short summaries of them. `evidence` reads them back in
//! full with the same code, so both always mean the same call. Everything
//! here takes a line's `payload`.

use super::super::parser::str_at;
use super::patch::{self, Change, What as Changed};
use super::program;
use crate::fingerprint::fnv1a64;
use crate::paths;
use serde_json::{Value, json};

/// Codex's tool for editing files.
pub(crate) const APPLY_PATCH: &str = "apply_patch";
/// Codex's tool for running a small program.
pub(crate) const EXEC: &str = "exec";
pub(crate) const UPDATE_PLAN: &str = "update_plan";
/// The calls of one program that Grace keeps.
const MAX_PROGRAM_CALLS: usize = 200;
/// How Codex tells the model that a hook said no, before the reason.
const REFUSED: [&str; 2] = [
    "Command blocked by PreToolUse hook:",
    "Tool call blocked by PreToolUse hook:",
];
/// How an answer starts that has a few facts before its `Output:`.
const FACTS: [&str; 5] = [
    "Exit code: ",
    "Chunk ID: ",
    "Wall time: ",
    "Process ",
    "Script ",
];
/// How an answer starts when the call didn't work.
const ERRORS: [&str; 8] = [
    "apply_patch verification failed",
    "exec_command failed",
    "write_stdin failed",
    "failed to parse",
    "aborted by user",
    "execution error",
    "unsupported call",
    "unsupported custom tool call",
];
/// Codex writes this before a PowerShell command, so its output is UTF-8.
const POWERSHELL_PREFIXES: [&str; 2] = [
    "try { [Console]::OutputEncoding=[System.Text.Encoding]::UTF8 } catch {}\n",
    "[Console]::OutputEncoding=[System.Text.Encoding]::UTF8;\n",
];

/// The calls one line holds.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Record {
    /// Codex's name for the call, which its answer repeats.
    pub id: String,
    pub calls: Vec<Call>,
    pub from: Source,
}

/// Who says so.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Source {
    /// The model, calling its tools.
    Model,
    /// The model, in a small program that may not get to all of its calls.
    Program,
    /// Codex, once they had run, with the answer if it keeps one.
    Ran(Option<Answer>),
}

/// One thing the AI did with a tool.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Call {
    /// `shell` is the kind of shell that ran it, if the line says so.
    Command {
        text: String,
        shell: Option<&'static str>,
    },
    /// One file of an edit.
    Edit(Change),
    Other {
        tool: String,
        input: Value,
    },
}

/// What a tool answered.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Answer {
    pub text: String,
    pub is_error: bool,
    /// How many calls a hook refused.
    pub refused: usize,
    /// The program goes on in the background, under this number.
    pub running: Option<String>,
}

impl Record {
    /// Each call with an id of its own: the record's, or `<id>#2` for the
    /// second of several.
    pub fn numbered(&self) -> impl Iterator<Item = (String, &Call)> {
        let several = self.calls.len() > 1;
        self.calls.iter().enumerate().map(move |(index, call)| {
            let id = match several {
                true => format!("{}#{}", self.id, index + 1),
                false => self.id.clone(),
            };
            (id, call)
        })
    }
}

impl Call {
    /// The tool's name, as Grace's checks know it. `shell` is for a command
    /// whose line doesn't say which one ran it.
    pub fn tool<'c>(&'c self, shell: &'c str) -> &'c str {
        match self {
            Call::Command { shell: own, .. } => own.unwrap_or(shell),
            Call::Edit(_) => APPLY_PATCH,
            Call::Other { tool, .. } => tool,
        }
    }

    /// What the tool was given, in the words Claude Code's tools use. The AI
    /// was working in `folder`.
    pub fn input(&self, folder: &str) -> Value {
        match self {
            Call::Command { text, .. } => json!({ "command": text }),
            Call::Edit(change) => change.input(folder),
            Call::Other { input, .. } => input.clone(),
        }
    }

    /// The file this call changed: where it is now, or was.
    pub fn edited(&self, folder: &str) -> Option<String> {
        match self {
            Call::Edit(change) if !matches!(change.what, Changed::MovedTo(_)) => {
                Some(patch::absolute(folder, &change.path))
            }
            _ => None,
        }
    }

    /// Names a file by where it is from the folder the AI works in.
    pub fn needs_folder(&self) -> bool {
        matches!(self, Call::Edit(change) if !patch::is_absolute(&change.path))
    }

    /// A command, which not every session keeps a record of.
    pub fn is_command(&self) -> bool {
        matches!(self, Call::Command { .. })
    }

    /// What this call has in common with Codex's own record of it, or with
    /// [`Call::unclear`] when the program doesn't spell it out.
    pub fn key(&self, folder: &str) -> String {
        match self {
            Call::Command { text, .. } if text.is_empty() || text.contains("${") => self.unclear(),
            Call::Edit(change) if change.path.contains("${") => self.unclear(),
            Call::Command { text, .. } => format!("command {}", fnv1a64(text.trim().as_bytes())),
            Call::Edit(change) => {
                let path = patch::absolute(folder, &change.path);
                format!("edit {}", paths::folder_key(&path))
            }
            Call::Other { .. } => self.unclear(),
        }
    }

    pub fn unclear(&self) -> String {
        match self {
            Call::Command { .. } => "command ?".into(),
            Call::Edit(_) => "edit ?".into(),
            // `mcp__my-notes__search` is `mcp__my_notes__search` in a program.
            Call::Other { tool, .. } => match tool.as_str() {
                "web__run" | "web_search" => "tool web_search".into(),
                tool => format!("tool {}", tool.replace(|c: char| !c.is_alphanumeric(), "_")),
            },
        }
    }
}

/// The calls in a line, or None when it's about something else. A call that
/// only looks whether something is done yet doesn't count, nor does what the
/// person ran themselves: those give a record without calls.
pub(crate) fn record_in(payload: &Value) -> Option<Record> {
    let id = |value: &Value, key: &str| str_at(value, key).unwrap_or_default().to_string();
    let kind = str_at(payload, "type")?;
    if kind == "item_completed" {
        let item = &payload["item"];
        let (calls, answer) = ran(str_at(item, "type")?, item)?;
        return Some(Record {
            id: id(item, "id"),
            calls,
            from: Source::Ran(answer),
        });
    }
    let (calls, from) = match kind {
        "function_call" => {
            let arguments = str_at(payload, "arguments").unwrap_or_default();
            let given = serde_json::from_str(arguments).ok();
            (called(&full_name(payload, "name"), given), Source::Model)
        }
        "custom_tool_call" => {
            let given = payload["input"].clone();
            match full_name(payload, "name").as_str() {
                EXEC => (
                    in_program(given.as_str().unwrap_or_default()),
                    Source::Program,
                ),
                name => (called(name, Some(given)), Source::Model),
            }
        }
        "local_shell_call" => (
            called("shell", Some(payload["action"].clone())),
            Source::Model,
        ),
        _ => {
            let (calls, answer) = ran(kind, payload)?;
            (calls, Source::Ran(answer))
        }
    };
    Some(Record {
        id: id(payload, "call_id"),
        calls,
        from,
    })
}

/// The answer to a call the model made, with that call's id.
pub(crate) fn answer_in(payload: &Value) -> Option<(&str, Answer)> {
    match str_at(payload, "type")? {
        "function_call_output" | "custom_tool_call_output" => {
            let id = str_at(payload, "call_id")?;
            Some((id, answer(output_text(&payload["output"]))))
        }
        _ => None,
    }
}

/// The program that `wait` waits for, by its number.
pub(crate) fn waits_for(payload: &Value) -> Option<String> {
    if str_at(payload, "type") != Some("function_call") || str_at(payload, "name") != Some("wait") {
        return None;
    }
    let given: Value = serde_json::from_str(str_at(payload, "arguments")?).ok()?;
    match &given["cell_id"] {
        Value::String(cell) => Some(cell.clone()),
        Value::Number(cell) => Some(cell.to_string()),
        _ => None,
    }
}

/// A tool's name with the group it's in: `mcp__notes__` and `search`.
fn full_name(value: &Value, key: &str) -> String {
    let name = str_at(value, key).unwrap_or("tool");
    match str_at(value, "namespace") {
        None | Some("" | "functions") => name.to_string(),
        Some(group) if group.ends_with(['_', '.']) => format!("{group}{name}"),
        Some(group) => format!("{group}__{name}"),
    }
}

/// What a call the model wrote does. `given` is None when Grace couldn't
/// read it.
fn called(tool: &str, given: Option<Value>) -> Vec<Call> {
    let given = given.unwrap_or(Value::Null);
    match tool {
        "shell" | "container.exec" | "shell_command" | "exec_command" => command(&given),
        APPLY_PATCH => {
            let text = given.as_str().or_else(|| str_at(&given, "input"));
            let edits = edits(text.unwrap_or_default(), "");
            match edits.is_empty() {
                true => other(tool, json!({})),
                false => edits,
            }
        }
        "wait" => Vec::new(),
        // Sent to a program that runs; with nothing in it, only a look at it.
        "write_stdin" if str_at(&given, "chars").unwrap_or_default().is_empty() => Vec::new(),
        _ => other(tool, given),
    }
}

/// What Codex asks a hook about: a command, `Bash` in every shell, or a patch.
/// Both are in `command`.
pub(crate) fn asked(tool: &str, input: &Value) -> Vec<Call> {
    match tool {
        "Bash" => command(input),
        APPLY_PATCH => called(tool, Some(input["command"].clone())),
        _ => other(tool, input.clone()),
    }
}

fn other(tool: &str, input: Value) -> Vec<Call> {
    let tool = tool.to_string();
    vec![Call::Other { tool, input }]
}

/// The calls in one of the model's small programs, or the program itself
/// when it calls nothing.
fn in_program(code: &str) -> Vec<Call> {
    let found = program::calls(code);
    if found.is_empty() {
        return other(EXEC, json!({ "code": code }));
    }
    let calls = found.into_iter();
    calls
        .flat_map(|call| called(&call.tool, call.input))
        .take(MAX_PROGRAM_CALLS)
        .collect()
}

fn edits(patch: &str, folder: &str) -> Vec<Call> {
    let changes = patch::in_text(patch).into_iter();
    changes
        .map(|change| Call::Edit(change.within(folder)))
        .collect()
}

/// A command, from what one of Codex's shell tools was given.
fn command(given: &Value) -> Vec<Call> {
    let folder = str_at(given, "workdir")
        .or_else(|| str_at(given, "working_directory"))
        .unwrap_or_default();
    let written = match &given["command"] {
        Value::Null => &given["cmd"],
        command => command,
    };
    if let [Value::String(name), Value::String(patch)] =
        written.as_array().map_or(&[][..], Vec::as_slice)
        && name == APPLY_PATCH
    {
        return edits(patch, folder);
    }
    let (text, shell) = command_line(written);
    if text.trim_start().starts_with(APPLY_PATCH) {
        let edits = edits(&text, folder);
        if !edits.is_empty() {
            return edits;
        }
    }
    let named = str_at(given, "shell").map(|shell| shell_kind(shell).unwrap_or("Bash"));
    vec![Call::Command {
        text,
        shell: named.or(shell),
    }]
}

/// A command as text, and the shell that runs it: from the text itself, or
/// from a list such as `["bash", "-lc", "git status"]`.
fn command_line(written: &Value) -> (String, Option<&'static str>) {
    let words: Vec<&str> = match written {
        Value::String(text) => return (without_prefix(text), None),
        Value::Array(words) => words.iter().filter_map(Value::as_str).collect(),
        _ => return (String::new(), None),
    };
    let shell = words.first().and_then(|program| shell_kind(program));
    let flag = words.iter().position(|word| {
        matches!(
            word.to_ascii_lowercase().as_str(),
            "-c" | "-lc" | "-ic" | "-command" | "/c"
        )
    });
    match (shell, flag) {
        (Some(shell), Some(flag)) => (without_prefix(&words[flag + 1..].join(" ")), Some(shell)),
        _ => {
            let quoted: Vec<String> = words.iter().map(|word| quoted(word)).collect();
            (quoted.join(" "), Some("Bash"))
        }
    }
}

fn without_prefix(command: &str) -> String {
    let mut prefixes = POWERSHELL_PREFIXES.iter();
    let rest = prefixes.find_map(|prefix| command.strip_prefix(prefix));
    rest.unwrap_or(command).to_string()
}

/// "PowerShell" or "Bash", as Claude Code names its shell tools, for a
/// shell's name or path.
pub(crate) fn shell_kind(program: &str) -> Option<&'static str> {
    let name = program.rsplit(['/', '\\']).next().unwrap_or(program);
    let name = name.to_ascii_lowercase();
    match name.strip_suffix(".exe").unwrap_or(&name) {
        "powershell" | "pwsh" | "cmd" => Some("PowerShell"),
        "bash" | "sh" | "zsh" | "dash" | "fish" | "ksh" => Some("Bash"),
        _ => None,
    }
}

/// A word of a command, in quotes if a shell would otherwise split it.
fn quoted(word: &str) -> String {
    let plain = |c: char| c.is_alphanumeric() || "_-./:=@%+,~\\".contains(c);
    match !word.is_empty() && word.chars().all(plain) {
        true => word.to_string(),
        false => format!("'{}'", word.replace('\'', r"'\''")),
    }
}

/// Codex's own record of something that ran, and how it went.
fn ran(kind: &str, record: &Value) -> Option<(Vec<Call>, Option<Answer>)> {
    let status = str_at(record, "status").unwrap_or_default();
    let failed = matches!(status, "failed" | "declined" | "interrupted");
    let said = |text: String, is_error: bool| {
        // Turned down by the person, so there's nothing to show.
        let nothing = is_error && text.trim().is_empty() && status == "declined";
        Some(Answer {
            text: if nothing { status.into() } else { text },
            is_error,
            ..Answer::default()
        })
    };
    let text = |key: &str| str_at(record, key).unwrap_or_default().to_string();
    Some(match kind {
        "CommandExecution" | "exec_command_end" => {
            if let Some("user_shell" | "unified_exec_interaction") = str_at(record, "source") {
                return Some((Vec::new(), None));
            }
            let (command, shell) = command_line(&record["command"]);
            let code = record["exit_code"].as_i64().unwrap_or(0);
            (
                vec![Call::Command {
                    text: command,
                    shell,
                }],
                said(text("aggregated_output"), failed || code != 0),
            )
        }
        "FileChange" | "patch_apply_end" => {
            let changes = patch::in_record(&record["changes"]);
            let is_error = failed || record["success"] == false;
            let out = text(if is_error { "stderr" } else { "stdout" });
            (
                changes.into_iter().map(Call::Edit).collect(),
                said(out, is_error),
            )
        }
        "McpToolCall" => {
            let tool = mcp_name(record);
            let result = &record["result"];
            let error = str_at(&record["error"], "message").or_else(|| str_at(record, "error"));
            let is_error = failed || error.is_some() || result["isError"] == true;
            let out = error.map_or_else(|| output_text(&result["content"]), String::from);
            (
                other(&tool, record["arguments"].clone()),
                said(out, is_error),
            )
        }
        "mcp_tool_call_end" => {
            let call = &record["invocation"];
            let result = &record["result"];
            let is_error = result["Ok"].is_null() || result["Ok"]["is_error"] == true;
            let out = match str_at(result, "Err") {
                Some(error) => error.to_string(),
                None => output_text(&result["Ok"]["content"]),
            };
            (
                other(&mcp_name(call), call["arguments"].clone()),
                said(out, is_error),
            )
        }
        "DynamicToolCall" => {
            let is_error = failed || record["success"] == false;
            let out = match str_at(record, "error") {
                Some(error) => error.to_string(),
                None => output_text(&record["content_items"]),
            };
            (
                other(&full_name(record, "tool"), record["arguments"].clone()),
                said(out, is_error),
            )
        }
        "CollabAgentToolCall" => (
            other(
                str_at(record, "tool").unwrap_or("agent"),
                json!({ "prompt": record["prompt"] }),
            ),
            said(String::new(), failed),
        ),
        "ImageView" => (other("view_image", json!({ "path": record["path"] })), None),
        "WebSearch" | "web_search_end" => (
            other("web_search", json!({ "query": record["query"] })),
            None,
        ),
        _ => return None,
    })
}

/// A connected server's tool, as the model and Claude Code name it.
fn mcp_name(call: &Value) -> String {
    let part = |key| str_at(call, key).unwrap_or_default();
    format!("mcp__{}__{}", part("server"), part("tool"))
}

/// An answer's text: plain, or in parts, each starting on a line of its own.
pub(super) fn output_text(output: &Value) -> String {
    let parts = match output {
        Value::String(text) => return text.clone(),
        Value::Array(parts) => parts.iter().filter_map(|part| str_at(part, "text")),
        _ => return String::new(),
    };
    let mut whole = String::new();
    for text in parts {
        if !whole.is_empty() && !whole.ends_with('\n') {
            whole.push('\n');
        }
        whole.push_str(text);
    }
    whole
}

/// Reads an answer as Codex words it for the model.
fn answer(text: String) -> Answer {
    // The oldest versions wrap it: `{"output": "…", "metadata": {"exit_code": 1}}`.
    if text.starts_with('{')
        && let Ok(wrapped) = serde_json::from_str::<Value>(&text)
        && let Some(output) = str_at(&wrapped, "output")
        && let Some(code) = wrapped["metadata"]["exit_code"].as_i64()
    {
        return Answer {
            text: output.to_string(),
            is_error: code != 0,
            ..Answer::default()
        };
    }
    let has_facts = FACTS.iter().any(|start| text.starts_with(start));
    let (facts, said) = match text.split_once("\nOutput:\n") {
        Some((facts, said)) if has_facts => (facts, said),
        _ if has_facts => (text.as_str(), text.as_str()),
        _ => ("", text.as_str()),
    };
    let failed = |line: &str| {
        let code = line
            .strip_prefix("Exit code: ")
            .or_else(|| line.strip_prefix("Process exited with code "));
        code.is_some_and(|code| code.trim() != "0")
            || line.starts_with("Script failed")
            || line.starts_with("Script terminated")
    };
    // A program can print these words from somewhere else, such as a log.
    let refusal = |line: &str| {
        let line = line.trim_start();
        let line = line.strip_prefix("Error: ").unwrap_or(line);
        REFUSED.iter().any(|start| line.starts_with(start))
    };
    let refused = match facts.starts_with("Script ") {
        true => said.lines().filter(|line| refusal(line)).count(),
        false => usize::from(refusal(&text)),
    };
    Answer {
        is_error: refused > 0
            || facts.lines().any(failed)
            || ERRORS.iter().any(|start| text.starts_with(start)),
        refused,
        running: facts
            .strip_prefix("Script running with cell ID ")
            .and_then(|rest| rest.lines().next())
            .map(|cell| cell.trim().to_string()),
        text: said.to_string(),
    }
}
