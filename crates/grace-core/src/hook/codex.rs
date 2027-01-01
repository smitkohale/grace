//! Grace's hook for Codex. Codex runs `grace hook codex pre-tool-use` before
//! every command and edit, and `grace hook codex session-start` when a chat
//! starts or was compacted. Its settings cover every project, so most of what
//! it asks about isn't Grace's business, and Grace leaves at once.
//!
//! Codex takes the same answers as Claude Code. What it asks has another form:
//! every shell is `Bash`, and an edit is a patch, which can change many files.

use super::{Block, HookInput, Refused, Reply};
use super::{blocks, find_project, first_refused, log, notes_path};
use crate::ToolId;
use crate::adapters::codex::calls;
use crate::checks::{self, CheckKind};
use crate::redact::truncate_chars;
use serde_json::{Value, json};
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::Instant;

/// How far from its end Grace looks through a chat's file for the folder it
/// works in now.
const TAIL: u64 = 1 << 20;
/// The most of a chat's first line that Grace reads. It's about 19 KB.
const FIRST_LINE: u64 = 1 << 20;
/// Where in a line its type is.
const LINE_START: usize = 200;

/// Decides one command or edit: refuses it when a rule with Block on forbids
/// it. Where nothing is blocked, it says nothing and leaves no trace.
pub fn pre_tool_use(input: &HookInput, grace_home: &Path) -> Reply {
    let started = Instant::now();
    let Some(project) = project_of(input) else {
        return Reply::Allow;
    };
    let blocks = match blocks(&project) {
        Ok(blocks) if blocks.is_empty() => return Reply::Allow,
        blocks => blocks,
    };
    let ai = ToolId::Codex;
    let notes = notes_path(grace_home, ai, &input.session_id);
    let calls = calls_in(input);
    let mut about = 0;
    let outcome = blocks.and_then(|blocks| {
        let refused = first_refused(&blocks, &calls, &project, &notes)?;
        Ok(match refused {
            Some(Refused {
                call,
                block,
                matched,
            }) => {
                about = call;
                let reason = reason(block, &matched, &calls[call].1, &project);
                block.deny(reason, matched)
            }
            None => Reply::Allow,
        })
    });
    // Logged as Grace reads it from the chat's file later: of several files,
    // the one that was refused.
    let (tool, tool_input) = calls.into_iter().nth(about).unwrap_or_default();
    let asked = HookInput {
        session_id: input.session_id.clone(),
        tool_use_id: input.tool_use_id.clone(),
        tool_input,
        ..HookInput::default()
    };
    let project = Some(project.as_path());
    log(grace_home, ai, &asked, &tool, project, &outcome, started);
    outcome.unwrap_or(Reply::Allow)
}

/// A chat that starts gets the project's brief, when it's on. After a
/// compaction, the project's pinned rules go out again.
pub fn session_start(input: &HookInput, grace_home: &Path) -> Reply {
    super::started(ToolId::Codex, input, grace_home)
}

/// The project whose rules count: the chat's, which can run a command in any
/// other folder. A chat in a folder without rules gets those of the folder
/// where the command runs.
fn project_of(input: &HookInput) -> Option<PathBuf> {
    let chat = input.transcript_path.as_deref().and_then(chat_folder);
    let folders = [chat.as_deref(), input.cwd.as_deref()];
    folders.into_iter().flatten().find_map(find_project)
}

/// The folder a chat works in, from its file: the latest Codex wrote down, or
/// else the one it began in.
pub(crate) fn chat_folder(file: &Path) -> Option<PathBuf> {
    let mut file = File::open(file).ok()?;
    let from = file.metadata().ok()?.len().saturating_sub(TAIL);
    file.seek(SeekFrom::Start(from)).ok()?;
    let mut tail = Vec::new();
    file.by_ref().take(TAIL).read_to_end(&mut tail).ok()?;
    let mut lines = tail.rsplit(|byte| *byte == b'\n');
    let latest = lines.find_map(|line| {
        let start = String::from_utf8_lossy(&line[..line.len().min(LINE_START)]);
        let is_turn = start.contains("\"turn_context\"");
        is_turn.then(|| folder_in(line, "turn_context")).flatten()
    });
    latest.or_else(|| {
        file.seek(SeekFrom::Start(0)).ok()?;
        let mut first = Vec::new();
        let mut start = BufReader::new(file.take(FIRST_LINE));
        start.read_until(b'\n', &mut first).ok()?;
        folder_in(&first, "session_meta")
    })
}

/// The folder in a line of this type.
fn folder_in(line: &[u8], kind: &str) -> Option<PathBuf> {
    let line: Value = serde_json::from_slice(line).ok()?;
    let folder = line["payload"]["cwd"].as_str()?;
    (line["type"] == kind && !folder.is_empty()).then(|| folder.into())
}

/// What the call does, as Grace's checks and her reader know it: a command, or
/// each file of an edit.
fn calls_in(input: &HookInput) -> Vec<(String, Value)> {
    let tool = input.tool_name.as_deref().unwrap_or_default();
    let shell = if cfg!(windows) { "PowerShell" } else { "Bash" };
    let folder = input.cwd.as_deref().unwrap_or(Path::new(""));
    let folder = folder.to_string_lossy();
    let calls = calls::asked(tool, &input.tool_input);
    calls
        .iter()
        .map(|call| (call.tool(shell).to_string(), call.input(&folder)))
        .collect()
}

/// A sample call in the words of Claude Code's tools, as Codex would ask about
/// it.
pub(super) fn as_codex_asks(tool: &str, input: &Value) -> (&'static str, Value) {
    let text = |key: &str| input[key].as_str().unwrap_or_default();
    let file = text("file_path");
    let change = match tool {
        "Edit" => format!("*** Update File: {file}\n@@\n"),
        "Write" => {
            let added = text("content").lines().map(|line| format!("+{line}\n"));
            format!("*** Add File: {file}\n{}", added.collect::<String>())
        }
        _ => return ("Bash", input.clone()),
    };
    let patch = format!("*** Begin Patch\n{change}*** End Patch");
    (calls::APPLY_PATCH, json!({ "command": patch }))
}

/// The rule's own words, then what it was about. Codex passes this on without
/// saying which call it means, and one program of its model's can make many.
fn reason(block: &Block, matched: &str, input: &Value, project: &Path) -> String {
    let part = truncate_chars(matched, 200);
    let what = match &block.check.kind {
        CheckKind::BashForbid { .. } | CheckKind::RequireBefore { .. } => format!("`{part}`"),
        CheckKind::PathForbid { .. } => format!("an edit to `{part}`"),
        CheckKind::TextForbid { .. } => {
            let file = checks::edited_file(input);
            let file = file.and_then(|file| checks::relative_path(project, file));
            let file = file.unwrap_or_default();
            format!("an edit that adds `{part}` to `{file}`")
        }
    };
    let rule = &block.rule;
    format!("{}: {} (Grace stopped {what}.)", rule.id, rule.text)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A self-test's sample has to hold what the rule forbids, or it would
    /// say that a block doesn't work.
    #[test]
    fn a_sample_of_a_new_file_holds_its_text() {
        let sample = json!({ "file_path": "menu.md", "content": "Chai\n$4\n" });
        let (tool, input) = as_codex_asks("Write", &sample);
        assert_eq!(tool, "apply_patch");
        assert_eq!(
            input["command"],
            "*** Begin Patch\n*** Add File: menu.md\n+Chai\n+$4\n*** End Patch"
        );
    }
}
