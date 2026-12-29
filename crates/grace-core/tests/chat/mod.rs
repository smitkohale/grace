//! The lines of a made-up Codex chat, for the tests that write their own.

#![allow(dead_code)]

use serde_json::{Value, json};

/// A line's type, and what it says.
pub type Line = (&'static str, Value);

/// A chat's file: a header for `folder` with `fields` put in, and then these
/// lines, one a second from ten o'clock. The header is line 1.
pub fn text(folder: &str, fields: &Value, lines: &[Line]) -> String {
    let mut meta = json!({
        "id": "01a2c000-0000-7000-8000-000000000009", "timestamp": "2026-12-29T10:00:00.000Z",
        "cwd": folder, "originator": "codex_vscode", "cli_version": "0.180.0",
        "source": "vscode", "history_mode": "paginated",
    });
    for (key, value) in fields.as_object().unwrap() {
        meta[key.as_str()] = value.clone();
    }
    let mut text = String::new();
    for (index, (kind, payload)) in [("session_meta", meta)].iter().chain(lines).enumerate() {
        let at = format!("2026-12-29T10:00:{index:02}.000Z");
        text += &json!({ "timestamp": at, "type": kind, "payload": payload }).to_string();
        text.push('\n');
    }
    text
}

pub fn item(item: Value) -> Line {
    (
        "event_msg",
        json!({ "type": "item_completed", "item": item }),
    )
}

/// Codex's record of what the person asked. It comes after the message that
/// gave it to the model.
pub fn prompt(text: &str) -> Line {
    let content = json!([{ "type": "text", "text": text, "text_elements": [] }]);
    item(json!({ "type": "UserMessage", "id": "u", "content": content }))
}

/// A message without a word on what its text is, as before 0.174.
pub fn said(role: &str, text: &str) -> Line {
    let content = json!([{ "type": "input_text", "text": text }]);
    (
        "response_item",
        json!({ "type": "message", "role": role, "content": content }),
    )
}

/// A message to the model, each part with what Codex says it is.
pub fn given(role: &str, parts: &[(&str, &str)]) -> Line {
    let (kinds, texts): (Vec<&str>, Vec<&str>) = parts.iter().copied().unzip();
    let content: Vec<Value> = texts
        .iter()
        .map(|text| json!({ "type": "input_text", "text": text }))
        .collect();
    (
        "response_item",
        json!({ "type": "message", "role": role, "content": content,
            "internal_chat_message_metadata_passthrough": { "content_item_kinds": kinds } }),
    )
}

/// What the person asked, as the model got it.
pub fn you(text: &str) -> Line {
    given("user", &[("user.text", text)])
}

/// The project's rules, as Codex wraps them for its model.
pub fn wrapped(folder: &str, text: &str) -> String {
    format!("# AGENTS.md instructions for {folder}\n\n<INSTRUCTIONS>\n{text}\n</INSTRUCTIONS>")
}

/// How Codex says that `text` is the new AGENTS.md.
pub fn replaced(text: &str) -> String {
    format!(
        "These AGENTS.md instructions replace all previously provided AGENTS.md instructions.\n\n{text}"
    )
}

/// How it says that there's no AGENTS.md any more.
pub const REMOVED: &str = "# AGENTS.md instructions\n\n<INSTRUCTIONS>\nThe previously provided AGENTS.md instructions no longer apply.\n</INSTRUCTIONS>";

/// Codex made room: from here on the model has these messages.
pub fn compacted(kept: &[Line]) -> Line {
    let kept: Vec<&Value> = kept.iter().map(|(_, message)| message).collect();
    (
        "compacted",
        json!({ "message": "", "replacement_history": kept }),
    )
}

/// The model from here on.
pub fn model(name: &str) -> Line {
    ("turn_context", json!({ "model": name }))
}

pub fn call(id: &str, name: &str, arguments: Value) -> Line {
    let arguments = arguments.to_string();
    (
        "response_item",
        json!({ "type": "function_call", "name": name, "arguments": arguments, "call_id": id }),
    )
}

pub fn called(id: &str, output: Value) -> Line {
    (
        "response_item",
        json!({ "type": "function_call_output", "call_id": id, "output": output }),
    )
}

/// A small program, which Codex's newer versions write instead of plain calls.
pub fn program(id: &str, code: &str) -> Line {
    (
        "response_item",
        json!({ "type": "custom_tool_call", "call_id": id, "name": "exec", "input": code }),
    )
}

/// One that runs a command.
pub fn runs(id: &str, command: &str) -> Line {
    let command = json!(command);
    program(
        id,
        &format!("await tools.exec_command({{cmd: {command}}});"),
    )
}

pub fn program_said(id: &str, output: &str) -> Line {
    (
        "response_item",
        json!({ "type": "custom_tool_call_output", "call_id": id, "output": output }),
    )
}

/// Codex's record of a command that ran.
pub fn ran(id: &str, command: &[&str], code: i64) -> Line {
    item(json!({
        "type": "CommandExecution", "id": id, "command": command, "cwd": "file:///C:/x",
        "source": "unified_exec_startup", "aggregated_output": "", "exit_code": code,
        "status": if code == 0 { "completed" } else { "failed" },
    }))
}

/// Codex's record of an edit: each file with what happened to it.
pub fn edited(id: &str, changes: Value) -> Line {
    item(json!({ "type": "FileChange", "id": id, "changes": changes, "status": "completed" }))
}
