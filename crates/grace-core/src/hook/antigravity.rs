//! Grace's hook for Antigravity. It runs `grace hook antigravity
//! pre-tool-use` before a command or an edit, and `pre-invocation` before each
//! call of its model, since not every version has an event for a chat's start.
//!
//! All from its documentation, and not tried in the real app: what it sends is
//! only partly known, so Grace takes each fact wherever it may be, and says
//! nothing when she can't find it. Its answers are checked strictly, so they
//! hold nothing but what the guide names.

use super::{HookInput, Refused, Reply, blocks, find_project, first_refused, log, notes_path};
use crate::ToolId;
use crate::adapters::antigravity::chat::{folder_at, is_uuid};
use crate::adapters::antigravity::tools;
use crate::{briefs, hooklog};
use anyhow::{Context, Result, anyhow};
use serde_json::{Value, json};
use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::time::Instant;

const AI: ToolId = ToolId::Antigravity;

/// Decides one command or edit. Where nothing is blocked, it leaves no trace.
pub fn pre_tool_use(input: &Value, grace_home: &Path) -> Reply {
    let started = Instant::now();
    let call = ["toolCall", "tool_call"]
        .iter()
        .find_map(|key| input.get(*key));
    let call = call.unwrap_or(&Value::Null);
    let Some(tool) = call["name"].as_str() else {
        return Reply::Allow;
    };
    let args = ["args", "arguments"].iter().find_map(|key| call.get(*key));
    let args = match args {
        Some(Value::String(text)) => serde_json::from_str(text).unwrap_or_default(),
        args => args.cloned().unwrap_or_default(),
    };
    let mut folders = folders(input);
    // The command's own folder says less: it can be any.
    folders.extend(args["Cwd"].as_str().map(PathBuf::from));
    let Some(project) = folders.iter().find_map(|folder| find_project(folder)) else {
        return Reply::Allow;
    };
    let blocks = match blocks(&project) {
        Ok(blocks) if blocks.is_empty() => return Reply::Allow,
        blocks => blocks,
    };
    let chat = chat_id(input);
    let known = tools::known(tool, &args, folders[0].to_str());
    let calls = [(known.tool.into_owned(), known.input)];
    let notes = notes_path(grace_home, AI, &chat);
    let outcome = blocks.and_then(|blocks| {
        Ok(match first_refused(&blocks, &calls, &project, &notes)? {
            Some(Refused { block, matched, .. }) => {
                let reason = format!("{}: {}", block.rule.id, block.rule.text);
                block.deny(reason, matched)
            }
            None => Reply::Allow,
        })
    });
    // Logged as Grace reads it from the chat later.
    let [(tool, tool_input)] = calls;
    let asked = HookInput {
        session_id: chat,
        tool_input,
        ..HookInput::default()
    };
    let project = Some(project.as_path());
    log(grace_home, AI, &asked, &tool, project, &outcome, started);
    outcome.unwrap_or(Reply::Allow)
}

/// Gives a chat the project's note before the model's first call in it, when
/// the note is on. This runs before every call, so most of them end at once.
pub fn pre_invocation(input: &Value, grace_home: &Path) -> Reply {
    let started = Instant::now();
    if input["invocationNum"].as_u64() != Some(0) {
        return Reply::Allow;
    }
    let chat = chat_id(input);
    if chat.is_empty() {
        return Reply::Allow;
    }
    let folders = folders(input);
    let Some(folder) = folders.first() else {
        return Reply::Allow;
    };
    let outcome = briefs::read(grace_home, folder).and_then(|brief| match brief {
        Some(brief) if !is_under_way(input) && is_first(grace_home, &chat)? => {
            Ok(Reply::Context(brief))
        }
        _ => Ok(Reply::Allow),
    });
    if !matches!(outcome, Ok(Reply::Allow)) {
        let asked = HookInput {
            session_id: chat,
            ..HookInput::default()
        };
        let project = find_project(folder);
        let project = project.as_deref();
        log(
            grace_home,
            AI,
            &asked,
            "SessionStart",
            project,
            &outcome,
            started,
        );
    }
    outcome.unwrap_or(Reply::Allow)
}

/// Whether the AI has answered in the chat already, by the start of its log.
/// The note is for new ones.
fn is_under_way(input: &Value) -> bool {
    const ENOUGH: u64 = 1 << 20;
    let path = Path::new(input["transcriptPath"].as_str().unwrap_or_default());
    let name = path.file_name().and_then(|name| name.to_str());
    if !name.is_some_and(|name| name.starts_with("transcript")) {
        return false;
    }
    let mut start = Vec::new();
    let read = File::open(path).and_then(|file| file.take(ENOUGH).read_to_end(&mut start));
    read.is_ok() && String::from_utf8_lossy(&start).contains("\"PLANNER_RESPONSE\"")
}

/// Whether the chat hasn't had its note yet. From now on it has.
fn is_first(grace_home: &Path, chat: &str) -> Result<bool> {
    let mut mark = notes_path(grace_home, AI, chat);
    mark.set_extension("told");
    let folder = hooklog::state_dir(grace_home);
    fs::create_dir_all(&folder).with_context(|| format!("couldn't create {}", folder.display()))?;
    match OpenOptions::new().write(true).create_new(true).open(&mark) {
        Ok(_) => Ok(true),
        Err(err) if err.kind() == ErrorKind::AlreadyExists => Ok(false),
        Err(err) => Err(anyhow!("couldn't write {}: {err}", mark.display())),
    }
}

/// The JSON for a reply. `{}` says nothing, so Antigravity goes on as it would
/// have: an "allow" could skip a question it asks the person.
pub fn reply_json(reply: &Reply) -> String {
    match reply {
        Reply::Deny { reason, .. } => json!({ "decision": "deny", "reason": reason }),
        Reply::Context(text) => json!({ "injectSteps": [{ "systemMessage": text }] }),
        Reply::Allow => json!({}),
    }
    .to_string()
}

/// The chat's id, from where it's said, or from its log's path.
fn chat_id(input: &Value) -> String {
    let keys = ["conversationId", "conversation_id"];
    let said = keys.iter().find_map(|key| input[*key].as_str());
    let in_path = || {
        let path = input["transcriptPath"].as_str()?;
        let mut parts = path.split(['/', '\\']);
        parts.find(|part| is_uuid(part))
    };
    said.or_else(in_path).unwrap_or_default().to_string()
}

/// The folders the chat works in, as paths or `file:///` addresses.
fn folders(input: &Value) -> Vec<PathBuf> {
    let keys = ["workspacePaths", "workspaceUris", "workspaceFolders", "cwd"];
    let said = keys.iter().find_map(|key| input.get(*key));
    let all = match said {
        Some(Value::Array(all)) => all.iter().filter_map(Value::as_str).collect(),
        Some(Value::String(one)) => vec![one.as_str()],
        _ => Vec::new(),
    };
    let path = |one: &str| folder_at(one).unwrap_or_else(|| one.to_string());
    all.into_iter().map(|one| path(one).into()).collect()
}

/// A sample call in the words of Claude Code's tools, as Antigravity would ask
/// about it.
pub(super) fn as_antigravity_asks(tool: &str, input: &Value) -> (&'static str, Value) {
    let text = |key: &str| input[key].as_str().unwrap_or_default();
    let file = text("file_path");
    match tool {
        "Edit" => (
            "replace_file_content",
            json!({ "TargetFile": file, "ReplacementContent": text("new_string") }),
        ),
        "Write" => (
            "write_to_file",
            json!({ "TargetFile": file, "CodeContent": text("content") }),
        ),
        _ => (
            tools::RUN_COMMAND,
            json!({ "CommandLine": text("command") }),
        ),
    }
}
