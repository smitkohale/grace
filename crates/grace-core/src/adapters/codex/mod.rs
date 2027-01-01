//! Codex adapter (spec §7.6).
//!
//! Finds sessions at `<codex home>/sessions/YYYY/MM/DD/rollout-*.jsonl` and
//! archived ones in `<codex home>/archived_sessions`. Codex has written
//! commands and edits in four ways so far, from plain tool calls to small
//! programs, and with or without its own record of what ran. All of them
//! become the same events here. Verified against versions 0.129 to 0.180, and
//! against Codex's own code for older ones.

pub(crate) mod agents_md;
pub(crate) mod calls;
pub(crate) mod context;
pub(crate) mod messages;
mod patch;
mod program;

use super::parser::{
    Ev, Lines, PATH_CHARS, Parser, REMEMBERED_TOOL_IDS, SUMMARY_CHARS, Sink, ev,
    refuse_credentials, str_at, timestamp,
};
use super::{Adapter, Discovered, EditRef, ParseOutcome, ParseState, Parsed, SessionRef};
use crate::fingerprint::fnv1a64;
use crate::{BoundaryKind, Event, EventKind, Redactor, ToolId, paths};
use anyhow::{Context, Result};
use calls::{Answer, Call, Record, Source};
use messages::Prompt;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;

const PARSER_VERSION: u32 = 2;

/// Lines that carry no event, by what they are: bookkeeping, copies of what
/// another line says, or context Grace doesn't need.
const IGNORED: &[&str] = &[
    "world_state",
    "token_usage_record",
    "retained_context",
    "security_risk_score",
    "dynamic_tools_updated",
    "inter_agent_communication",
    "inter_agent_communication_metadata",
    "realtime_item",
    "event/token_count",
    "event/task_started",
    "event/turn_started",
    "event/task_complete",
    "event/turn_complete",
    "event/turn_aborted",
    "event/thread_settings_applied",
    "event/thread_goal_updated",
    "event/thread_name_updated",
    "event/thread_rolled_back",
    "event/user_message",
    "event/agent_message",
    "event/agent_reasoning",
    "event/agent_reasoning_raw_content",
    "event/entered_review_mode",
    "event/exited_review_mode",
    "event/context_compacted",
    "event/image_generation_end",
    "event/sub_agent_activity",
    "item/HookPrompt",
    "item/AgentMessage",
    "item/Plan",
    "item/Reasoning",
    "item/SubAgentActivity",
    "item/ContextCompaction",
    "item/FunctionCallOutput",
    "item/Sleep",
    "response_item/additional_tools",
    "response_item/agent_message",
    "response_item/tool_search_call",
    "response_item/tool_search_output",
    "response_item/web_search_call",
    "response_item/image_generation_call",
    "response_item/configuration_update",
    "response_item/ghost_snapshot",
    "response_item/compaction",
    "response_item/compaction_summary",
    "response_item/context_compaction",
];
/// The first version that keeps a record of each command and edit in the
/// newer format, also of those inside programs.
const RECORDS_ALL: (u32, u32) = (0, 177);
/// Programs Grace waits for at a time. Codex runs one, now and then two.
const MAX_PROGRAMS: usize = 16;
/// Calls to remember that may still run when their program is over.
const MAX_BACKGROUND: usize = 64;

/// Reads Codex's sessions under its folder.
pub struct Codex {
    home: PathBuf,
}

impl Codex {
    pub fn new(home: PathBuf) -> Self {
        Self { home }
    }

    pub fn from_env() -> Option<Self> {
        paths::codex_home().map(Self::new)
    }

    /// Where chats are, and where they go once archived. That second folder
    /// only exists after the first time.
    fn folders(&self) -> [PathBuf; 2] {
        ["sessions", "archived_sessions"].map(|name| self.home.join(name))
    }

    /// The version of Codex that started a chat.
    pub fn version(&self, session: &SessionRef) -> Option<String> {
        header(session).ok()??.cli_version
    }
}

/// What a chat's first line says about where it came from.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Header {
    cli_version: Option<String>,
    source: Value,
    thread_source: Value,
}

/// None while Codex is still writing the first line.
fn header(session: &SessionRef) -> Result<Option<Header>> {
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Line {
        payload: Header,
    }
    refuse_credentials(&session.path)?;
    let file = File::open(&session.path)
        .with_context(|| format!("couldn't open {}", session.path.display()))?;
    let mut first = Vec::new();
    BufReader::new(file).read_until(b'\n', &mut first)?;
    if first.last() != Some(&b'\n') {
        return Ok(None);
    }
    let line: Line = serde_json::from_slice(&first).unwrap_or_default();
    Ok(Some(line.payload))
}

impl Adapter for Codex {
    fn tool(&self) -> ToolId {
        ToolId::Codex
    }

    fn parser_version(&self) -> u32 {
        PARSER_VERSION
    }

    fn roots(&self) -> Vec<PathBuf> {
        self.folders().to_vec()
    }

    fn discover(&self) -> Discovered {
        let mut found = Discovered::default();
        let [sessions, archived] = self.folders();
        // One folder in another for the year, the month and the day.
        let mut folders = vec![sessions];
        for depth in 0..3 {
            let mut inside = Vec::new();
            for folder in &folders {
                let entries = match depth {
                    0 => found.list_root(folder),
                    _ => found.list(folder),
                };
                let entries = entries.iter();
                let dirs = entries.filter(|entry| entry.file_type().is_ok_and(|t| t.is_dir()));
                inside.extend(dirs.map(|entry| entry.path()));
            }
            folders = inside;
        }
        if self.home.is_dir() {
            folders.push(archived);
        } else {
            // All of Codex's folder is away, so its archive may be too.
            found.list_root(&archived);
        }
        for folder in &folders {
            for file in found.list(folder) {
                let name = file.file_name().to_string_lossy().into_owned();
                if let Some(id) = name.strip_suffix(".jsonl").and_then(session_id) {
                    found.add(ToolId::Codex, id.to_string(), folder, &file);
                } else if let Some(id) = name.strip_suffix(".jsonl.zst").and_then(session_id) {
                    found.compressed.push(id.to_string());
                }
            }
        }
        found.newest_first()
    }

    /// Codex runs chats of its own next to the person's, for its helpers, for
    /// looking at risky commands and for its memory. The first line says so.
    fn wanted(&self, session: &SessionRef) -> Result<bool> {
        let Some(header) = header(session)? else {
            // The next scan can tell.
            return Ok(false);
        };
        let on_the_side = matches!(
            header.thread_source.as_str(),
            Some("subagent" | "guardian_review" | "memory_consolidation")
        ) || ["subagent", "internal"]
            .iter()
            .any(|kind| header.source.get(kind).is_some());
        Ok(!on_the_side)
    }

    fn parse(
        &self,
        session: &SessionRef,
        state: Option<ParseState>,
        redactor: &Redactor,
        sink: &mut dyn FnMut(Parsed) -> Result<()>,
    ) -> Result<ParseOutcome> {
        let mut parser = Parser::new(session, state, PARSER_VERSION, redactor);
        let mut lines = Lines::open(session, parser.state.offset)?;
        let own = parser.state.codex.take().unwrap_or_default();
        let mut reader = Reader { p: parser, own };
        while let Some(text) = lines.next(&mut reader.p)? {
            let line = text.trim();
            if line.is_empty() {
                continue;
            }
            if ignorable_without_parsing(line) {
                let time = line.strip_prefix(r#"{"timestamp":""#);
                let time = time.and_then(|rest| rest.split_once('"'));
                reader.p.seen_at(time.map(|(time, _)| time));
                reader.p.stats.ignored += 1;
            } else if let Some(entry) = reader.p.object(line) {
                let before = reader.p.state.seq;
                reader.entry(&entry, sink)?;
                if reader.p.state.seq == before {
                    reader.p.stats.ignored += 1;
                }
            }
        }
        reader.p.state.codex = Some(reader.own);
        Ok(reader.p.finish())
    }
}

/// The id at the end of `rollout-2026-12-29T14-16-41-<id>`.
fn session_id(name: &str) -> Option<&str> {
    let rest = name.strip_prefix("rollout-")?;
    let id = rest.get(rest.len().checked_sub(36)?..)?;
    let hex = |byte: u8| byte.is_ascii_hexdigit() || byte == b'-';
    (id.bytes().all(hex) && id.matches('-').count() == 4).then_some(id)
}

/// What a line is, and what's in it, read from its start, since a line can
/// be megabytes: `{"timestamp":"…","ordinal":4,"type":"world_state",…` or
/// `…,"type":"event_msg","payload":{"type":"token_count",…`.
fn kinds(line: &str) -> Option<(&str, Option<&str>)> {
    let start = line.find(r#""type":""#).filter(|start| *start < 120)?;
    let (kind, rest) = line[start + 8..].split_once('"')?;
    let inner = rest
        .strip_prefix(r#","payload":{"type":""#)
        .and_then(|rest| rest.split_once('"'));
    Some((kind, inner.map(|(inner, _)| inner)))
}

fn ignorable_without_parsing(line: &str) -> bool {
    let label = match kinds(line) {
        Some(("event_msg", Some(inner))) if inner != "user_message" => format!("event/{inner}"),
        Some(("response_item", Some(inner))) => format!("response_item/{inner}"),
        Some((kind, _)) => kind.to_string(),
        None => return false,
    };
    IGNORED.contains(&label.as_str())
}

/// What a line is, for its label and the drift log.
pub(crate) fn label(kind: &str, payload: &Value) -> String {
    let of = |value: &Value| str_at(value, "type").unwrap_or("(none)").to_string();
    match (kind, str_at(payload, "type")) {
        ("event_msg", Some("item_completed")) => format!("item/{}", of(&payload["item"])),
        ("event_msg", _) => format!("event/{}", of(payload)),
        ("response_item", _) => format!("response_item/{}", of(payload)),
        _ => kind.to_string(),
    }
}

/// `0.176.0-alpha.10` → `(0, 176)`.
fn version_number(version: &str) -> (u32, u32) {
    let mut numbers = version.split('.').map(|part| part.parse().unwrap_or(0));
    (numbers.next().unwrap_or(0), numbers.next().unwrap_or(0))
}

/// What the reader needs to know about a session from its earlier lines.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CodexState {
    /// The session's own first line has been read.
    started: bool,
    /// The folder the AI works in now, which the paths in its edits start from.
    folder: String,
    /// The kind of shell its commands run in, if the session said.
    shell: Option<String>,
    /// Whether every command that runs gets a record, and every other call.
    records_commands: bool,
    records_others: bool,
    /// The model's calls whose answer isn't read yet.
    open: Vec<String>,
    /// Its programs that haven't ended yet.
    programs: Vec<Waiting>,
    /// Calls of ended programs that had no record by then, each with its key
    /// and the program's line. One can still run, and get its record later.
    background: Vec<(String, u64)>,
    /// The AGENTS.md the model has now, by its text's fingerprint.
    rules: Option<String>,
    /// The model has answered since its context last changed.
    answered: bool,
}

/// A program that hasn't ended, with its calls that have no record so far.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Waiting {
    id: String,
    /// The call whose answer says how the program ended: its own, or the
    /// last one that waited for it.
    answered_by: String,
    /// Codex's number for it, once it runs on in the background.
    cell: Option<String>,
    calls: Vec<WaitingCall>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct WaitingCall {
    key: String,
    is_command: bool,
    /// The call as an event at the program's line, to write once it's clear
    /// that it ran.
    event: Event,
    edit: Option<EditRef>,
}

struct Reader<'r> {
    p: Parser<'r>,
    own: CodexState,
}

impl Reader<'_> {
    fn entry(&mut self, e: &Value, sink: Sink) -> Result<()> {
        self.p.seen_at(str_at(e, "timestamp"));
        let kind = str_at(e, "type").unwrap_or("(no type)");
        let payload = &e["payload"];
        if !payload.is_object() {
            // How Codex wrote its sessions before mid-2025.
            *self.p.stats.unknown.entry(kind.to_string()).or_insert(0) += 1;
            return Ok(());
        }
        let label = label(kind, payload);
        match kind {
            "session_meta" => return self.header(payload, e, sink),
            "turn_context" => return self.turn_context(payload, e, sink),
            "compacted" => return self.compacted(payload, e, sink),
            "response_item" | "event_msg" => {
                // The model's own calls are named by their kind alone.
                let short = label.strip_prefix("response_item/").unwrap_or(&label);
                match str_at(payload, "type") {
                    Some("message") => return self.message(payload, e, sink),
                    Some("reasoning") => return self.thinking(payload, e, sink),
                    _ => {}
                }
                if let Some(cell) = calls::waits_for(payload) {
                    self.own.answered = true;
                    self.waits(&cell, str_at(payload, "call_id").unwrap_or_default());
                    return Ok(());
                }
                if let Some(record) = calls::record_in(payload) {
                    return match record.from {
                        Source::Model => self.called(&record, short, e, sink),
                        Source::Program => self.program(&record, e, sink),
                        Source::Ran(_) => self.ran(&record, short, e, sink),
                    };
                }
                if let Some((id, answer)) = calls::answer_in(payload) {
                    return self.answered(id, &answer, short, e, sink);
                }
                if let Some(prompt) = messages::prompt_in(payload) {
                    return self.prompt(&prompt, short, e, sink);
                }
            }
            _ => {}
        }
        match IGNORED.contains(&label.as_str()) {
            true => Ok(()),
            false => self.p.unknown(label, e, sink),
        }
    }

    fn header(&mut self, header: &Value, e: &Value, sink: Sink) -> Result<()> {
        // A chat forked from another repeats its lines, the first one too.
        if std::mem::replace(&mut self.own.started, true) {
            return Ok(());
        }
        let version = str_at(header, "cli_version");
        let newer = str_at(header, "history_mode") == Some("paginated");
        let all = newer && version.is_some_and(|v| version_number(v) >= RECORDS_ALL);
        self.own.records_commands = all;
        // The older format keeps one of each edit and each server's tool.
        self.own.records_others = all || !newer;

        let info = &mut self.p.state.info;
        info.version = version.map(String::from);
        info.entrypoint = str_at(header, "originator").map(String::from);
        let branch = str_at(&header["git"], "branch").filter(|branch| !branch.is_empty());
        info.git_branch = branch.map(String::from);
        self.works_in(str_at(header, "cwd"));
        // A fork goes on from another chat. Going back in a chat makes a new
        // file too, which goes on from part of the one before.
        let base = str_at(&header["history_base"], "thread_id");
        let own_id = Some(self.p.state.info.session_id.as_str());
        let went_back = base.is_some() && str_at(header, "id") != own_id;
        let via = if went_back { "revert" } else { "fork" };
        if let Some(from) = base.or(str_at(header, "forked_from_id")) {
            let short: String = from.chars().take(8).collect();
            let detail = json!({ "from_session": from, "via": via });
            self.p
                .boundary(BoundaryKind::Resume, e, detail.clone(), sink)?;
            let summary = format!("Continued from session {short} ({via})");
            let forked = ev(EventKind::Resume, "session_meta/forked", summary, detail);
            self.p.push(forked, e, sink)?;
            // The model may have rules from there, which this file doesn't show.
            self.own.rules = Some(String::new());
        }
        Ok(())
    }

    fn works_in(&mut self, folder: Option<&str>) {
        if let Some(folder) = folder {
            self.own.folder = folder.to_string();
            self.p.in_folder(folder);
        }
    }

    fn turn_context(&mut self, turn: &Value, e: &Value, sink: Sink) -> Result<()> {
        self.works_in(str_at(turn, "cwd"));
        match str_at(turn, "model") {
            Some(model) => {
                self.p.saw_model(model);
                self.p.answers(model, "turn_context/model_switch", e, sink)
            }
            None => Ok(()),
        }
    }

    fn compacted(&mut self, payload: &Value, e: &Value, sink: Sink) -> Result<()> {
        self.p.state.info.compactions += 1;
        self.p
            .boundary(BoundaryKind::Compaction, e, json!({}), sink)?;
        let summary = "Context compacted".to_string();
        let compacted = ev(EventKind::Compaction, "compacted", summary, json!({}));
        self.p.push(compacted, e, sink)?;
        self.own.answered = false;
        self.own.rules = None;
        self.rules(payload, "compacted/agents_md", e, sink)
    }

    fn message(&mut self, message: &Value, e: &Value, sink: Sink) -> Result<()> {
        if str_at(message, "role") == Some("assistant") {
            let text = calls::output_text(&message["content"]);
            if text.trim().is_empty() {
                return Ok(());
            }
            let summary = self.p.clean(&text, SUMMARY_CHARS);
            self.said("message/assistant", summary, json!({}), e, sink)?;
            return self.p.searchable(&text, sink);
        }
        self.rules(message, "message/agents_md", e, sink)?;
        for (kind, text) in messages::parts(message) {
            if kind == Some("hooks.additional_context") {
                let summary = "A hook added context".to_string();
                let hook = ev(EventKind::HookRun, "message/hook", summary, json!({}));
                self.p.push(hook, e, sink)?;
            } else if let Some(shell) = messages::shell_in(text) {
                self.own.shell = Some(calls::shell_kind(shell).unwrap_or("Bash").to_string());
            }
        }
        Ok(())
    }

    fn thinking(&mut self, reasoning: &Value, e: &Value, sink: Sink) -> Result<()> {
        let parts = reasoning["summary"].as_array().into_iter().flatten();
        let texts = parts.filter_map(|part| str_at(part, "text"));
        let chars: usize = texts.map(|text| text.chars().count()).sum();
        let summary = match chars {
            0 => "(thinking)".to_string(),
            _ => format!("(thinking, {chars} characters)"),
        };
        self.said("reasoning", summary, json!({ "chars": chars }), e, sink)
    }

    fn said(
        &mut self,
        label: &str,
        summary: String,
        detail: Value,
        e: &Value,
        sink: Sink,
    ) -> Result<()> {
        self.own.answered = true;
        let said = Ev {
            model: self.p.state.last_model.clone(),
            ..ev(EventKind::AssistantMessage, label, summary, detail)
        };
        self.p.push(said, e, sink)
    }

    /// The rules a line gives the model. Once it has been at work with other
    /// ones, that's a context change.
    fn rules(&mut self, payload: &Value, label: &str, e: &Value, sink: Sink) -> Result<()> {
        let given = messages::rules_in(payload);
        let Some(last) = given.last() else {
            return Ok(());
        };
        let now = (!last.removed).then(|| fnv1a64(last.text.as_bytes()));
        if self.own.answered && now != self.own.rules {
            self.own.answered = false;
            self.p
                .boundary(BoundaryKind::InstructionsChanged, e, json!({}), sink)?;
        }
        self.own.rules = now;
        for rules in given {
            let path = match rules.folder {
                Some(folder) => patch::absolute(folder, "AGENTS.md"),
                None => "AGENTS.md".to_string(),
            };
            let mut detail = json!({
                "path": self.p.redactor.redact(&path),
                "type": "Project",
                "chars": rules.text.chars().count(),
                "hash": fnv1a64(rules.text.as_bytes()),
            });
            let mut summary = "Loaded AGENTS.md (Project)";
            if rules.removed {
                detail["removed"] = true.into();
                summary = "AGENTS.md no longer applies";
            }
            let loaded = ev(EventKind::InstructionLoad, label, summary.into(), detail);
            self.p.push(loaded, e, sink)?;
        }
        Ok(())
    }

    fn prompt(&mut self, prompt: &Prompt, label: &str, e: &Value, sink: Sink) -> Result<()> {
        // Whatever still runs, the person has moved on.
        for program in std::mem::take(&mut self.own.programs) {
            self.ended(program, None, label, e, sink)?;
        }
        let words = prompt.words.trim();
        if prompt.typed {
            self.p.state.turn += 1;
            self.p.state.info.turns = self.p.state.turn;
        }
        let summary = match words {
            "" => "(an image)".to_string(),
            words if prompt.typed => self.p.prompted(words, e, sink)?,
            words => self.p.clean(words, SUMMARY_CHARS),
        };
        let detail = json!({ "meta": !prompt.typed });
        self.p
            .push(ev(EventKind::UserMessage, label, summary, detail), e, sink)?;
        match prompt.typed {
            true => self.p.searchable(words, sink),
            false => Ok(()),
        }
    }

    /// The model called its tools itself. The answer comes on a later line.
    fn called(&mut self, record: &Record, label: &str, e: &Value, sink: Sink) -> Result<()> {
        let Some(first) = record.calls.first() else {
            return Ok(());
        };
        self.own.answered = true;
        let tool = first.tool(&self.shell()).to_string();
        self.p.remember_tool(&record.id, &tool);
        self.own.open.push(record.id.clone());
        if self.own.open.len() > REMEMBERED_TOOL_IDS {
            let gone = self.own.open.remove(0);
            self.p.state.pending_edits.retain(|(id, _)| *id != gone);
        }
        for (id, call) in record.numbered() {
            let event = self.event(call, &id, label, e);
            self.p.write(event, e, sink)?;
            if let Some(edit) = self.edit(call, e) {
                let edit = (record.id.clone(), edit);
                self.p.state.pending_edits.push(edit);
            }
            self.plan(call, label, e, sink)?;
        }
        Ok(())
    }

    /// The model wrote a program. Until it ends, or a record says so, nobody
    /// knows which of its calls ran. A plan is only ever here.
    fn program(&mut self, record: &Record, e: &Value, sink: Sink) -> Result<()> {
        if let [Call::Other { tool, .. }] = record.calls.as_slice()
            && tool == calls::EXEC
        {
            return self.called(record, "custom_tool_call/exec", e, sink);
        }
        self.own.answered = true;
        let mut waiting = Vec::new();
        for (id, call) in record.numbered() {
            if matches!(call, Call::Command { text, .. } if text.is_empty()) {
                self.p.unknown_input(calls::EXEC);
            }
            let event = self.event(call, &id, "custom_tool_call/exec", e);
            if matches!(call, Call::Other { tool, .. } if tool == calls::UPDATE_PLAN) {
                self.p.write(event, e, sink)?;
                self.plan(call, "custom_tool_call", e, sink)?;
                continue;
            }
            waiting.push(WaitingCall {
                key: call.key(&self.own.folder),
                is_command: call.is_command(),
                event,
                edit: self.edit(call, e),
            });
        }
        if waiting.is_empty() {
            return Ok(());
        }
        self.own.programs.push(Waiting {
            id: record.id.clone(),
            answered_by: record.id.clone(),
            cell: None,
            calls: waiting,
        });
        if self.own.programs.len() > MAX_PROGRAMS {
            let oldest = self.own.programs.remove(0);
            self.ended(oldest, None, "custom_tool_call/exec", e, sink)?;
        }
        Ok(())
    }

    /// The model waits for a program that runs in the background.
    fn waits(&mut self, cell: &str, id: &str) {
        let mut programs = self.own.programs.iter_mut();
        if let Some(program) = programs.find(|program| program.cell.as_deref() == Some(cell)) {
            program.answered_by = id.to_string();
        }
    }

    /// Codex's record of something that ran.
    fn ran(&mut self, record: &Record, label: &str, e: &Value, sink: Sink) -> Result<()> {
        let Source::Ran(answer) = &record.from else {
            return Ok(());
        };
        let Some(first) = record.calls.first() else {
            return Ok(());
        };
        let known = self.p.tool_name(&record.id).map(String::from);
        let mut tool = first.tool(&self.shell()).to_string();
        // The model's own call is written already, unless it typed an edit
        // into a shell.
        let is_new = known
            .as_ref()
            .is_none_or(|known| matches!(first, Call::Edit(_)) && known != calls::APPLY_PATCH);
        if is_new {
            for (id, call) in record.numbered() {
                let mut event = self.event(call, &id, label, e);
                if let Some(line) = self.asked_at(call) {
                    event.detail["asked"] = line.into();
                }
                self.p.write(event, e, sink)?;
                if let Some(edit) = self.edit(call, e)
                    && answer.as_ref().is_some_and(|answer| !answer.is_error)
                {
                    sink(Parsed::Edit(edit))?;
                }
            }
        }
        if known.is_none() {
            // From here on, commands and edits without a record didn't run.
            let kinds = [
                "item/CommandExecution",
                "item/FileChange",
                "item/McpToolCall",
            ];
            if kinds.contains(&label) {
                self.own.records_commands = true;
                self.own.records_others = true;
            }
        } else if let Some(index) = self.own.open.iter().position(|id| *id == record.id) {
            self.own.open.remove(index);
            tool = known.unwrap_or(tool);
        } else {
            return Ok(());
        }
        match answer {
            Some(answer) => self.result(&record.id, &tool, answer, label, e, sink),
            None => Ok(()),
        }
    }

    /// Takes a call off the program that made it, now that its record is
    /// written instead. Gives the program's line: the model asked there.
    fn asked_at(&mut self, call: &Call) -> Option<u64> {
        let keys = [call.key(&self.own.folder), call.unclear()];
        for key in &keys {
            for program in &mut self.own.programs {
                if let Some(index) = program.calls.iter().position(|call| call.key == *key) {
                    return Some(program.calls.remove(index).event.line_no);
                }
            }
        }
        let background = &mut self.own.background;
        let index = keys
            .iter()
            .find_map(|key| background.iter().position(|(known, _)| known == key))?;
        Some(background.remove(index).1)
    }

    /// An ended program's call without a record: it never ran, or it still
    /// does.
    fn may_still_run(&mut self, call: WaitingCall) {
        self.own.background.push((call.key, call.event.line_no));
        if self.own.background.len() > MAX_BACKGROUND {
            self.own.background.remove(0);
        }
    }

    /// The answer to the model's call `id`. Codex can write one twice, and
    /// some answer calls Grace doesn't keep.
    fn answered(
        &mut self,
        id: &str,
        answer: &Answer,
        label: &str,
        e: &Value,
        sink: Sink,
    ) -> Result<()> {
        let mut programs = self.own.programs.iter();
        if let Some(index) = programs.position(|program| program.answered_by == id) {
            if answer.running.is_some() {
                self.own.programs[index].cell = answer.running.clone();
                return Ok(());
            }
            let program = self.own.programs.remove(index);
            return self.ended(program, Some(answer), label, e, sink);
        }
        let Some(index) = self.own.open.iter().position(|open| open == id) else {
            return Ok(());
        };
        self.own.open.remove(index);
        let tool = self.p.tool_name(id).unwrap_or("tool").to_string();
        self.result(id, &tool, answer, label, e, sink)
    }

    /// A program ended, so what it did is clear: what has a record is written
    /// already. Of the rest, the first was refused if Codex says something
    /// was, and the others never ran. A session without records leaves only
    /// the program's own words, and one answer for all of it.
    fn ended(
        &mut self,
        program: Waiting,
        answer: Option<&Answer>,
        label: &str,
        e: &Value,
        sink: Sink,
    ) -> Result<()> {
        let refused = answer.map_or(0, |answer| answer.refused);
        let (commands, others) = (self.own.records_commands, self.own.records_others);
        if commands && others {
            let mut calls = program.calls;
            for call in calls.split_off(refused.min(calls.len())) {
                self.may_still_run(call);
            }
            let Some(answer) = answer else {
                return Ok(());
            };
            for call in calls {
                let part = |key| {
                    str_at(&call.event.detail, key)
                        .unwrap_or_default()
                        .to_string()
                };
                let (id, tool) = (part("tool_use_id"), part("tool"));
                self.p.write(call.event, e, sink)?;
                self.result(&id, &tool, answer, label, e, sink)?;
            }
            return Ok(());
        }
        let has_record = |call: &WaitingCall| match call.is_command {
            true => commands,
            false => others,
        };
        let mut tool = None;
        for call in program.calls {
            // Which one was refused isn't clear, so none counts as done.
            if refused == 0 && has_record(&call) {
                continue;
            }
            tool = tool.or_else(|| str_at(&call.event.detail, "tool").map(String::from));
            self.p.write(call.event, e, sink)?;
            if let Some(edit) = call.edit
                && answer.is_some_and(|answer| !answer.is_error && refused == 0)
            {
                sink(Parsed::Edit(edit))?;
            }
        }
        match (tool, answer) {
            (Some(tool), Some(answer)) => self.result(&program.id, &tool, answer, label, e, sink),
            _ => Ok(()),
        }
    }

    fn result(
        &mut self,
        id: &str,
        tool: &str,
        answer: &Answer,
        label: &str,
        e: &Value,
        sink: Sink,
    ) -> Result<()> {
        let summary = self.p.result_summary(tool, answer.is_error, &answer.text);
        let mut detail = json!({ "tool": tool, "tool_use_id": id, "is_error": answer.is_error });
        if answer.refused > 0 {
            detail["refused"] = true.into();
        }
        let result = ev(EventKind::ToolResult, label, summary, detail);
        self.p.push(result, e, sink)?;
        // An edit counts once its answer says it worked.
        let pending = std::mem::take(&mut self.p.state.pending_edits);
        for (known, edit) in pending {
            if known != id {
                self.p.state.pending_edits.push((known, edit));
            } else if !answer.is_error {
                sink(Parsed::Edit(edit))?;
            }
        }
        Ok(())
    }

    /// The model's whole new task list, when `call` sets one.
    fn plan(&mut self, call: &Call, label: &str, e: &Value, sink: Sink) -> Result<()> {
        let Call::Other { tool, input } = call else {
            return Ok(());
        };
        if tool != calls::UPDATE_PLAN {
            return Ok(());
        }
        let Some(items) = input["plan"].as_array() else {
            self.p.unknown_input(tool);
            return Ok(());
        };
        let at = self.p.stamp(e);
        let changed = self.p.replace_tasks(tool, items, at);
        let (summary, detail) = self.p.task_list(tool);
        let label = format!("{label}/task_update");
        let update = Ev {
            model: self.p.state.last_model.clone(),
            ..ev(EventKind::TaskUpdate, label, summary, detail)
        };
        self.p.push(update, e, sink)?;
        if changed {
            sink(Parsed::Tasks(self.p.state.tasks.clone()))?;
        }
        Ok(())
    }

    /// The shell a command runs in when its line doesn't say: the session's,
    /// or the system's own. A folder on a drive means Windows.
    fn shell(&self) -> String {
        let windows = self.own.folder.as_bytes().get(1) == Some(&b':');
        let usual = if windows { "PowerShell" } else { "Bash" };
        self.own.shell.clone().unwrap_or_else(|| usual.to_string())
    }

    /// A call as an event at this line.
    fn event(&self, call: &Call, id: &str, label: &str, e: &Value) -> Event {
        let shell = self.shell();
        let tool = call.tool(&shell);
        let summary = self.p.call_summary(tool, &call.input(&self.own.folder));
        let mut detail = json!({ "tool": tool, "tool_use_id": id });
        if call.needs_folder() {
            detail["folder"] = self.p.redactor.redact(&self.own.folder).into();
        }
        let called = Ev {
            model: self.p.state.last_model.clone(),
            ..ev(EventKind::ToolCall, label, summary, detail)
        };
        self.p.event(called, e)
    }

    fn edit(&self, call: &Call, e: &Value) -> Option<EditRef> {
        Some(EditRef {
            path: self.p.clean(&call.edited(&self.own.folder)?, PATH_CHARS),
            line_no: self.p.state.line_no,
            turn: self.p.turn(),
            timestamp: timestamp(e),
        })
    }
}
