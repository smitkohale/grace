//! Claude Code adapter v0 (spec §7.6).
//!
//! Finds transcripts at `<claude home>/projects/<encoded path>/<session id>.jsonl`
//! and turns each line into normalized events and context changes. Verified
//! against Claude Code 2.1.330. Unknown entry types are logged, never fatal.

use super::{
    Adapter, BlobRef, EditRef, ParseOutcome, ParseState, ParseStats, Parsed, SessionRef, TaskItem,
};
use crate::fingerprint::fnv1a64;
use crate::{
    Boundary, BoundaryKind, Event, EventKind, Redactor, TaskStatus, ToolId, paths, prefix_chars,
    timefmt, truncate_chars,
};
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::fs::File;
use std::io::{BufRead, BufReader, ErrorKind, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// 1: first release of the M0 parser (turns counted from `promptIndex`, 1-based).
// 2: blob index, and requests keep their base and tail hashes (M1).
// 3: tool calls, user messages and tool results keep their line's byte offset (M2).
// 4: each task's words and status, and the files edits changed (M3).
const PARSER_VERSION: u32 = 4;
const SUMMARY_CHARS: usize = 160;
/// Edited files' paths are kept whole up to this many characters.
const PATH_CHARS: usize = 400;
const TITLE_CHARS: usize = 80;
const PROMPT_CHARS: usize = 200;
/// How much text to look at before summarizing (secrets are redacted within it).
const TEXT_WINDOW: usize = SUMMARY_CHARS * 4 + 64;
const REMEMBERED_TOOL_IDS: usize = 256;
const MAX_KEPT_LINE_CAPACITY: usize = 16 << 20;

/// Entry types that carry no event: bookkeeping, or context Grace doesn't need yet.
const IGNORED_TYPES: &[&str] = &[
    "api-request-blob",
    "agent-name",
    "mode",
    "relocated",
    "tools-used",
    "atis-latch",
    "queue-operation",
    "data-flow-records",
    "file-history-snapshot",
    "file-history-delta",
    "cost-state",
];
const IGNORED_SYSTEM: &[&str] = &["informational"];
const IGNORED_ATTACHMENTS: &[&str] = &[
    "environment",
    "date",
    "model",
    "skill_listing",
    "deferred_tools_record",
    "deferred_tools_delta",
    "agent_listing_delta",
    "mcp_instructions_delta",
    "auto_mode",
    "session_context",
    "credential_org",
    "remote_session_change",
    "silent_turn_reminder",
    "thinking_drop",
    "command_permissions",
    "read_truncation_notice",
    "file",
    "edited_text_file",
    "queued_command",
    // Seen 2026-11-27 through Grace's own drift log.
    "plan_mode",
    "plan_mode_exit",
];
/// The agent's own task lists: the desktop app's plan tool and the CLI's task tools.
const TASK_TOOLS: &[&str] = &[
    "mcp__ccd_turn__update_plan",
    "TodoWrite",
    "TaskCreate",
    "TaskUpdate",
];
/// Tools whose call changes a file, with the input key that names the file.
const EDIT_TOOLS: &[(&str, &str)] = &[
    ("Edit", "file_path"),
    ("Write", "file_path"),
    ("MultiEdit", "file_path"),
    ("NotebookEdit", "notebook_path"),
];

/// Reads Claude Code transcripts under `<claude home>/projects`.
pub struct ClaudeCode {
    root: PathBuf,
}

impl ClaudeCode {
    pub fn new(projects_dir: PathBuf) -> Self {
        Self { root: projects_dir }
    }

    pub fn from_env() -> Option<Self> {
        paths::claude_home().map(|home| Self::new(home.join("projects")))
    }

    pub fn root(&self) -> &Path {
        &self.root
    }
}

impl Adapter for ClaudeCode {
    fn tool(&self) -> ToolId {
        ToolId::ClaudeCode
    }

    fn parser_version(&self) -> u32 {
        PARSER_VERSION
    }

    fn discover(&self) -> Result<Vec<SessionRef>> {
        let mut sessions = Vec::new();
        let projects = match std::fs::read_dir(&self.root) {
            Ok(entries) => entries,
            Err(err) if err.kind() == ErrorKind::NotFound => return Ok(sessions),
            Err(err) => {
                return Err(err).with_context(|| format!("couldn't list {}", self.root.display()));
            }
        };
        for project in projects.flatten() {
            if !project.file_type().is_ok_and(|t| t.is_dir()) {
                continue;
            }
            let Ok(files) = std::fs::read_dir(project.path()) else {
                continue;
            };
            for file in files.flatten() {
                let path = file.path();
                if path.extension().and_then(|e| e.to_str()) != Some("jsonl") {
                    continue;
                }
                let Ok(meta) = file.metadata() else { continue };
                if !meta.is_file() {
                    continue;
                }
                let session_id = path
                    .file_stem()
                    .and_then(|stem| stem.to_str())
                    .unwrap_or_default()
                    .to_string();
                sessions.push(SessionRef {
                    tool: ToolId::ClaudeCode,
                    session_id,
                    size: meta.len(),
                    mtime_ms: meta.modified().ok().and_then(timefmt::system_time_ms),
                    path,
                });
            }
        }
        sessions.sort_by(|a, b| {
            b.mtime_ms
                .cmp(&a.mtime_ms)
                .then_with(|| a.path.cmp(&b.path))
        });
        Ok(sessions)
    }

    fn parse(
        &self,
        session: &SessionRef,
        state: Option<ParseState>,
        redactor: &Redactor,
        sink: &mut dyn FnMut(Parsed) -> Result<()>,
    ) -> Result<ParseOutcome> {
        if paths::is_credential_file(&session.path) {
            bail!(
                "refusing to read a credential file: {}",
                session.path.display()
            );
        }
        let state = state.unwrap_or_else(|| ParseState {
            parser_version: PARSER_VERSION,
            ..ParseState::new(&session.session_id)
        });
        let mut parser = Parser {
            state,
            stats: ParseStats::default(),
            redactor,
            line_start: 0,
        };
        let file = File::open(&session.path)
            .with_context(|| format!("couldn't open {}", session.path.display()))?;
        let mut reader = BufReader::with_capacity(256 * 1024, file);
        reader.seek(SeekFrom::Start(parser.state.offset))?;

        let mut buf = Vec::with_capacity(64 * 1024);
        loop {
            buf.clear();
            let read = reader.read_until(b'\n', &mut buf)?;
            // Stop at the end, or before a line Claude Code is still writing.
            if read == 0 || buf.last() != Some(&b'\n') {
                break;
            }
            let line_start = parser.state.offset;
            parser.state.offset += read as u64;
            parser.state.line_no += 1;
            parser.stats.lines += 1;

            let text = String::from_utf8_lossy(&buf);
            let line = text.trim();
            if line.is_empty() {
                continue;
            }
            if let Some(hash) = blob_hash(line) {
                sink(Parsed::Blob(BlobRef {
                    hash: hash.to_string(),
                    offset: line_start,
                    line_no: parser.state.line_no,
                }))?;
            }
            if ignorable_without_parsing(line) {
                parser.stats.ignored += 1;
            } else {
                match serde_json::from_str::<Value>(line) {
                    Ok(entry) if entry.is_object() => {
                        parser.line_start = line_start;
                        parser.entry(&entry, sink)?
                    }
                    _ => parser.stats.bad_lines += 1,
                }
            }
            if buf.capacity() > MAX_KEPT_LINE_CAPACITY {
                buf = Vec::with_capacity(64 * 1024);
            }
        }
        Ok(parser.finish())
    }
}

/// A message blob's hash, read from the start of its line without parsing the
/// (possibly huge) message: `{"type":"api-request-blob","sessionId":…,"hash":"…"`.
fn blob_hash(line: &str) -> Option<&str> {
    let rest = line.strip_prefix(r#"{"type":"api-request-blob""#)?;
    // Look in the first 400 bytes, ending on a whole character: the message
    // after the hash can put "—" or an emoji right across byte 400.
    let mut cut = rest.len().min(400);
    while !rest.is_char_boundary(cut) {
        cut -= 1;
    }
    let head = &rest[..cut];
    let start = head.find(r#""hash":""#)? + 8;
    let end = rest[start..].find('"')?;
    Some(&rest[start..start + end])
}

/// When `"type"` is the first key and names an ignored type, skip the JSON
/// parse entirely: these lines (message blobs, file history) can be megabytes.
fn ignorable_without_parsing(line: &str) -> bool {
    let Some(rest) = line.strip_prefix(r#"{"type":""#) else {
        return false;
    };
    rest.find('"')
        .is_some_and(|end| IGNORED_TYPES.contains(&&rest[..end]))
}

/// An event before it gets its position.
struct Ev {
    kind: EventKind,
    label: String,
    summary: String,
    detail: Value,
    model: Option<String>,
}

fn ev(kind: EventKind, label: impl Into<String>, summary: String, detail: Value) -> Ev {
    Ev {
        kind,
        label: label.into(),
        summary,
        detail,
        model: None,
    }
}

type Sink<'a> = &'a mut dyn FnMut(Parsed) -> Result<()>;

struct Parser<'r> {
    state: ParseState,
    stats: ParseStats,
    redactor: &'r Redactor,
    /// Byte offset of the line being parsed.
    line_start: u64,
}

impl Parser<'_> {
    fn clean(&self, text: &str, max: usize) -> String {
        self.redactor.summary(text, max)
    }

    /// The current turn, once the first prompt has started one.
    fn turn(&self) -> Option<u32> {
        (self.state.turn > 0).then_some(self.state.turn)
    }

    /// Counts a tool input whose shape Grace doesn't know, for the drift log.
    fn unknown_input(&mut self, tool: &str) {
        *self
            .stats
            .unknown
            .entry(format!("tool_input/{tool}"))
            .or_insert(0) += 1;
    }

    fn entry(&mut self, e: &Value, sink: Sink) -> Result<()> {
        self.observe(e);
        match str_at(e, "type").unwrap_or("(no type)") {
            "user" => self.user(e, sink),
            "assistant" => self.assistant(e, sink),
            "system" => self.system(e, sink),
            "attachment" => self.attachment(e, sink),
            "api-request" => self.api_request(e, sink),
            "api-request-shape" => self.api_request_shape(e, sink),
            "derived-from" => self.derived_from(e, sink),
            "custom-title" => {
                let title = str_at(e, "customTitle").map(|t| self.clean(t, TITLE_CHARS));
                if title.is_some() {
                    self.state.custom_title = title;
                }
                self.stats.ignored += 1;
                Ok(())
            }
            "summary" => {
                let title = str_at(e, "summary").map(|t| self.clean(t, TITLE_CHARS));
                if title.is_some() {
                    self.state.summary_title = title;
                }
                self.stats.ignored += 1;
                Ok(())
            }
            "last-prompt" => {
                let prompt = str_at(e, "lastPrompt").map(|t| self.clean(t, PROMPT_CHARS));
                if prompt.is_some() {
                    self.state.info.last_prompt = prompt;
                }
                self.stats.ignored += 1;
                Ok(())
            }
            kind if IGNORED_TYPES.contains(&kind) => {
                self.stats.ignored += 1;
                Ok(())
            }
            kind => {
                let label = kind.to_string();
                self.unknown(label, e, sink)
            }
        }
    }

    /// Session-wide facts carried on most entries.
    fn observe(&mut self, e: &Value) {
        let info = &mut self.state.info;
        // The session's project: its first folder, or the folder it moved to
        // later, but not the subfolders `cd` goes into along the way. Back in
        // its first folder, that's the project again, also when it had gone
        // to a folder above it.
        if let Some(cwd) = str_at(e, "cwd").filter(|cwd| !cwd.is_empty()) {
            let first = self
                .state
                .first_folder
                .get_or_insert_with(|| cwd.to_string());
            let inside = |folder: &str| paths::relative_to(cwd, folder).is_some();
            let project = info.project_path.as_deref();
            if inside(first) {
                if project != Some(first.as_str()) {
                    info.project_path = Some(first.clone());
                }
            } else if !project.is_some_and(inside) {
                info.project_path = Some(cwd.to_string());
            }
        }
        if let Some(version) = str_at(e, "version") {
            info.version = Some(version.to_string());
        }
        if info.entrypoint.is_none() {
            info.entrypoint = str_at(e, "entrypoint").map(String::from);
        }
        if let Some(branch) = str_at(e, "gitBranch").filter(|b| !b.is_empty()) {
            info.git_branch = Some(branch.to_string());
        }
        if let Some(ts) = str_at(e, "timestamp") {
            if info.started_at.is_none() {
                info.started_at = Some(ts.to_string());
            }
            info.last_active_at = Some(ts.to_string());
        }
    }

    fn ensure_started(&mut self, e: &Value, sink: Sink) -> Result<()> {
        if self.state.started {
            return Ok(());
        }
        self.state.started = true;
        sink(Parsed::Boundary(Boundary {
            kind: BoundaryKind::SessionStart,
            event_seq: self.state.seq,
            line_no: self.state.line_no,
            timestamp: timestamp(e),
            detail: json!({}),
        }))
    }

    /// A context change at the next event.
    fn boundary(&mut self, kind: BoundaryKind, e: &Value, detail: Value, sink: Sink) -> Result<()> {
        self.ensure_started(e, sink)?;
        sink(Parsed::Boundary(Boundary {
            kind,
            event_seq: self.state.seq,
            line_no: self.state.line_no,
            timestamp: timestamp(e),
            detail,
        }))
    }

    fn push(&mut self, mut ev: Ev, e: &Value, sink: Sink) -> Result<()> {
        self.ensure_started(e, sink)?;
        // Checks and verdicts read these entries back in full (`evidence`).
        if matches!(
            ev.kind,
            EventKind::ToolCall | EventKind::UserMessage | EventKind::ToolResult
        ) && let Value::Object(detail) = &mut ev.detail
        {
            detail.insert("offset".into(), self.line_start.into());
        }
        let event = Event {
            seq: self.state.seq,
            kind: ev.kind,
            label: ev.label,
            line_no: self.state.line_no,
            turn: self.turn(),
            timestamp: timestamp(e),
            uuid: str_at(e, "uuid").map(String::from),
            parent_uuid: str_at(e, "parentUuid").map(String::from),
            model: ev.model,
            summary: ev.summary,
            detail: ev.detail,
        };
        self.state.seq += 1;
        sink(Parsed::Event(event))
    }

    fn user(&mut self, e: &Value, sink: Sink) -> Result<()> {
        let message = &e["message"];
        if e["isCompactSummary"].as_bool() == Some(true) {
            let chars = content_chars(&message["content"]);
            let summary = format!("Compaction summary ({chars} characters)");
            let detail = json!({ "chars": chars });
            return self.push(
                ev(
                    EventKind::Compaction,
                    "user/compact_summary",
                    summary,
                    detail,
                ),
                e,
                sink,
            );
        }
        // `promptIndex` counts prompts from 1 (verified on 2.1.330 transcripts).
        let prompt_index = e["turnPosition"]["promptIndex"].as_u64();
        if let Some(index) = prompt_index {
            self.state.turn = u32::try_from(index.max(1)).unwrap_or(u32::MAX);
        }

        let mut had_tool_result = false;
        for block in message["content"].as_array().into_iter().flatten() {
            if str_at(block, "type") == Some("tool_result") {
                had_tool_result = true;
                self.tool_result(block, e, sink)?;
            }
        }
        if had_tool_result {
            return Ok(());
        }

        let text = content_text(&message["content"], PROMPT_CHARS * 4 + 64);
        if text.trim().is_empty() {
            return Ok(());
        }
        // The person's own words. The desktop app adds its notices to their
        // message in `<system-reminder>` tags, and sometimes sends one alone.
        let words = person_words(&message["content"], PROMPT_CHARS * 4 + 64);
        let human = e["isMeta"].as_bool() != Some(true) && is_human(e) && !words.trim().is_empty();
        if human {
            if prompt_index.is_none() {
                self.state.turn += 1;
            }
            let prompt = self.clean(&words, PROMPT_CHARS);
            if self.state.info.first_prompt.is_none() {
                self.state.info.first_prompt = Some(prompt.clone());
            }
            self.state.info.last_prompt = Some(prompt);
            self.state.info.turns = self.state.info.turns.max(self.state.turn);
        }
        let label = if human { "user/prompt" } else { "user/meta" };
        let summary = self.clean(if human { &words } else { &text }, SUMMARY_CHARS);
        self.push(
            ev(
                EventKind::UserMessage,
                label,
                summary,
                json!({ "meta": !human }),
            ),
            e,
            sink,
        )
    }

    fn tool_result(&mut self, block: &Value, e: &Value, sink: Sink) -> Result<()> {
        let id = str_at(block, "tool_use_id").unwrap_or_default();
        let name = self.tool_name(id).unwrap_or("tool").to_string();
        let is_error = block["is_error"].as_bool() == Some(true);
        let text = content_text(&block["content"], TEXT_WINDOW);
        let head = if is_error {
            format!("{name} result (error)")
        } else {
            format!("{name} result")
        };
        let summary = if text.trim().is_empty() {
            head
        } else {
            truncate_chars(
                &format!("{head}: {}", self.clean(&text, SUMMARY_CHARS)),
                SUMMARY_CHARS,
            )
        };
        let detail = json!({ "tool": name, "tool_use_id": id, "is_error": is_error });
        self.push(
            ev(EventKind::ToolResult, "user/tool_result", summary, detail),
            e,
            sink,
        )?;

        if name == "TaskCreate" {
            self.task_created(id, &text, is_error, sink)?;
        }
        // An edit counts once its result says it worked.
        if let Some(index) = self
            .state
            .pending_edits
            .iter()
            .position(|(known, _)| known == id)
        {
            let (_, edit) = self.state.pending_edits.remove(index);
            if !is_error {
                sink(Parsed::Edit(edit))?;
            }
        }
        Ok(())
    }

    /// TaskCreate's result gives the new task its number ("Task #4 created
    /// successfully: …"), which TaskUpdate uses. A failed TaskCreate added
    /// nothing, so its task comes off the list again.
    fn task_created(&mut self, id: &str, result: &str, is_error: bool, sink: Sink) -> Result<()> {
        let Some(index) = self
            .state
            .pending_creates
            .iter()
            .position(|(known, _)| known == id)
        else {
            return Ok(());
        };
        let (_, number) = self.state.pending_creates.remove(index);
        let Some(task) = self.task_keyed(&pending_key(id, &number)) else {
            return Ok(());
        };
        if is_error {
            self.state.tasks.remove(task);
            return sink(Parsed::Tasks(self.state.tasks.clone()));
        }
        self.state.tasks[task].key = Some(task_number(result).unwrap_or(number));
        Ok(())
    }

    /// Where the task with this key is in the list.
    fn task_keyed(&self, key: &str) -> Option<usize> {
        let mut tasks = self.state.tasks.iter();
        tasks.position(|task| task.key.as_deref() == Some(key))
    }

    fn tool_name(&self, id: &str) -> Option<&str> {
        self.state
            .tool_names
            .iter()
            .rev()
            .find(|(known, _)| known == id)
            .map(|(_, name)| name.as_str())
    }

    fn remember_tool(&mut self, id: &str, name: &str) {
        self.state
            .tool_names
            .push((id.to_string(), name.to_string()));
        if self.state.tool_names.len() > REMEMBERED_TOOL_IDS {
            self.state.tool_names.remove(0);
        }
    }

    fn assistant(&mut self, e: &Value, sink: Sink) -> Result<()> {
        let message = &e["message"];
        let model = str_at(message, "model")
            .filter(|m| *m != "<synthetic>")
            .map(String::from);
        let sidechain = e["isSidechain"].as_bool() == Some(true);
        if let Some(model) = &model {
            if !self.state.info.models.contains(model) {
                self.state.info.models.push(model.clone());
            }
            if !sidechain {
                if let Some(previous) = self.state.last_model.clone().filter(|p| p != model) {
                    let detail = json!({ "from": previous, "to": model });
                    self.boundary(BoundaryKind::ModelSwitch, e, detail.clone(), sink)?;
                    let summary = format!("Model changed: {previous} → {model}");
                    let switch = ev(
                        EventKind::ModelSwitch,
                        "assistant/model_switch",
                        summary,
                        detail,
                    );
                    self.push(
                        Ev {
                            model: Some(model.clone()),
                            ..switch
                        },
                        e,
                        sink,
                    )?;
                }
                self.state.last_model = Some(model.clone());
            }
        }

        match &message["content"] {
            Value::String(text) => self.assistant_text(text, &model, e, sink)?,
            Value::Array(blocks) => {
                for block in blocks {
                    match str_at(block, "type") {
                        Some("text") => {
                            let text = str_at(block, "text").unwrap_or_default();
                            self.assistant_text(text, &model, e, sink)?;
                        }
                        Some("thinking" | "redacted_thinking") => {
                            let chars = str_at(block, "thinking").map_or(0, |t| t.chars().count());
                            // The desktop app often stores thinking without its text.
                            let summary = if chars == 0 {
                                "(thinking)".to_string()
                            } else {
                                format!("(thinking, {chars} characters)")
                            };
                            let thinking = ev(
                                EventKind::AssistantMessage,
                                "assistant/thinking",
                                summary,
                                json!({ "chars": chars }),
                            );
                            self.push(
                                Ev {
                                    model: model.clone(),
                                    ..thinking
                                },
                                e,
                                sink,
                            )?;
                        }
                        Some("tool_use" | "server_tool_use") => {
                            self.tool_use(block, &model, e, sink)?;
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn assistant_text(
        &mut self,
        text: &str,
        model: &Option<String>,
        e: &Value,
        sink: Sink,
    ) -> Result<()> {
        if text.trim().is_empty() {
            return Ok(());
        }
        let summary = self.clean(text, SUMMARY_CHARS);
        let message = ev(
            EventKind::AssistantMessage,
            "assistant/text",
            summary,
            json!({}),
        );
        self.push(
            Ev {
                model: model.clone(),
                ..message
            },
            e,
            sink,
        )
    }

    fn tool_use(
        &mut self,
        block: &Value,
        model: &Option<String>,
        e: &Value,
        sink: Sink,
    ) -> Result<()> {
        let name = str_at(block, "name").unwrap_or("tool").to_string();
        let id = str_at(block, "id").unwrap_or_default().to_string();
        self.remember_tool(&id, &name);
        let input = &block["input"];
        let preview = tool_preview(input);
        let summary = if preview.trim().is_empty() {
            name.clone()
        } else {
            truncate_chars(
                &format!("{name}: {}", self.clean(&preview, SUMMARY_CHARS)),
                SUMMARY_CHARS,
            )
        };
        let detail = json!({ "tool": name, "tool_use_id": id });
        let call = ev(EventKind::ToolCall, "assistant/tool_use", summary, detail);
        self.push(
            Ev {
                model: model.clone(),
                ..call
            },
            e,
            sink,
        )?;

        if TASK_TOOLS.contains(&name.as_str()) {
            let (summary, detail, changed) = self.apply_task_tool(&name, &id, input, e);
            let summary = self.clean(&summary, SUMMARY_CHARS);
            let update = ev(
                EventKind::TaskUpdate,
                "assistant/task_update",
                summary,
                detail,
            );
            self.push(
                Ev {
                    model: model.clone(),
                    ..update
                },
                e,
                sink,
            )?;
            if changed {
                sink(Parsed::Tasks(self.state.tasks.clone()))?;
            }
        }
        let edited = EDIT_TOOLS
            .iter()
            .find(|(tool, _)| *tool == name)
            .and_then(|(_, key)| str_at(input, key));
        if let Some(path) = edited {
            let edit = EditRef {
                path: self.clean(path, PATH_CHARS),
                line_no: self.state.line_no,
                turn: self.turn(),
                timestamp: timestamp(e),
            };
            self.state.pending_edits.push((id.clone(), edit));
            if self.state.pending_edits.len() > REMEMBERED_TOOL_IDS {
                self.state.pending_edits.remove(0);
            }
        }
        Ok(())
    }

    /// Applies one task tool call to the session's task list. Returns the
    /// event's summary and detail, and whether the list changed.
    fn apply_task_tool(
        &mut self,
        tool: &str,
        id: &str,
        input: &Value,
        e: &Value,
    ) -> (String, Value, bool) {
        let at = Stamp {
            line_no: self.state.line_no,
            turn: self.turn(),
            timestamp: timestamp(e),
        };
        match tool {
            "TaskCreate" => {
                let Some(subject) =
                    str_at(input, "subject").or_else(|| str_at(input, "description"))
                else {
                    self.unknown_input(tool);
                    return ("Task added: a task".into(), json!({ "tool": tool }), false);
                };
                // Claude Code numbers tasks in the order they're added, but
                // can be ahead of this count. Until its result gives the
                // number (`task_created`), the task goes by its call.
                self.state.task_creates += 1;
                let number = self.state.task_creates.to_string();
                self.state
                    .pending_creates
                    .push((id.to_string(), number.clone()));
                if self.state.pending_creates.len() > REMEMBERED_TOOL_IDS {
                    let (id, number) = self.state.pending_creates.remove(0);
                    if let Some(task) = self.task_keyed(&pending_key(&id, &number)) {
                        self.state.tasks[task].key = Some(number);
                    }
                }
                let task = TaskItem {
                    text: self.clean(subject, SUMMARY_CHARS),
                    status: TaskStatus::Pending,
                    line_no: at.line_no,
                    turn: at.turn,
                    timestamp: at.timestamp,
                    key: Some(pending_key(id, &number)),
                };
                self.state.tasks.push(task);
                (
                    format!("Task added: {subject}"),
                    json!({ "tool": tool }),
                    true,
                )
            }
            "TaskUpdate" => {
                let status = str_at(input, "status").unwrap_or("updated");
                let detail = json!({ "tool": tool, "status": status });
                let number = match &input["taskId"] {
                    Value::String(number) => number.clone(),
                    Value::Number(number) => number.to_string(),
                    _ => {
                        self.unknown_input(tool);
                        return (format!("Task ?: {status}"), detail, false);
                    }
                };
                let summary = format!("Task {number}: {status}");
                let changed = self.update_task(tool, &number, input, at);
                (summary, detail, changed)
            }
            _ => {
                let changed = if let Some(items) = input["items"]
                    .as_array()
                    .or_else(|| input["todos"].as_array())
                {
                    self.replace_tasks(tool, items, at)
                } else if tool == "mcp__ccd_turn__update_plan"
                    && (input["advance"].as_bool() == Some(true)
                        || input["done"].is_array()
                        || input["start"].is_u64())
                {
                    self.step_plan(input, &at)
                } else {
                    self.unknown_input(tool);
                    return (
                        "Task list progress updated".into(),
                        json!({ "tool": tool }),
                        false,
                    );
                };
                let tasks = &self.state.tasks;
                let count = |status| tasks.iter().filter(|task| task.status == status).count();
                let (total, done, active) = (
                    tasks.len(),
                    count(TaskStatus::Completed),
                    count(TaskStatus::InProgress),
                );
                let noun = if total == 1 { "item" } else { "items" };
                (
                    format!("Task list: {total} {noun}, {done} done, {active} in progress"),
                    json!({ "tool": tool, "items": total, "done": done, "in_progress": active }),
                    changed,
                )
            }
        }
    }

    /// A whole new list, from the desktop app's plan or TodoWrite. A task left
    /// as it was keeps the line where it last changed.
    fn replace_tasks(&mut self, tool: &str, items: &[Value], at: Stamp) -> bool {
        let previous = std::mem::take(&mut self.state.tasks);
        let mut unmatched = previous.clone();
        let mut tasks = Vec::with_capacity(items.len());
        for item in items {
            let Some(text) = str_at(item, "content")
                .or_else(|| str_at(item, "text"))
                .or_else(|| str_at(item, "subject"))
            else {
                self.unknown_input(tool);
                continue;
            };
            let text = self.clean(text, SUMMARY_CHARS);
            let status = match str_at(item, "status").and_then(TaskStatus::parse) {
                Some(status) => status,
                None => {
                    self.unknown_input(tool);
                    TaskStatus::Pending
                }
            };
            let kept = unmatched
                .iter()
                .position(|task| task.text == text && task.status == status)
                .map(|index| unmatched.remove(index));
            tasks.push(kept.unwrap_or_else(|| TaskItem {
                text,
                status,
                line_no: at.line_no,
                turn: at.turn,
                timestamp: at.timestamp.clone(),
                key: None,
            }));
        }
        let changed = tasks.len() != previous.len()
            || tasks
                .iter()
                .zip(&previous)
                .any(|(new, old)| new.text != old.text || new.status != old.status);
        self.state.tasks = tasks;
        changed
    }

    /// The desktop app's plan, a step at a time: `advance` finishes the task
    /// in progress and starts the next one; `done` and `start` name tasks by
    /// number, from 1.
    fn step_plan(&mut self, input: &Value, at: &Stamp) -> bool {
        let tasks = &mut self.state.tasks;
        let mut changed = false;
        let mut set = |task: &mut TaskItem, status| {
            if task.status != status {
                task.status = status;
                at.apply(task);
                changed = true;
            }
        };
        if input["advance"].as_bool() == Some(true) {
            let mut from = 0;
            if let Some(index) = tasks
                .iter()
                .position(|task| task.status == TaskStatus::InProgress)
            {
                set(&mut tasks[index], TaskStatus::Completed);
                from = index + 1;
            }
            let next = (from..tasks.len())
                .chain(0..from)
                .find(|&index| tasks[index].status == TaskStatus::Pending);
            if let Some(index) = next {
                set(&mut tasks[index], TaskStatus::InProgress);
            }
        }
        let numbered = |n: &Value| {
            n.as_u64()
                .and_then(|n| n.checked_sub(1))
                .and_then(|index| usize::try_from(index).ok())
        };
        for index in input["done"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(numbered)
        {
            if let Some(task) = tasks.get_mut(index) {
                set(task, TaskStatus::Completed);
            }
        }
        if let Some(task) = numbered(&input["start"]).and_then(|index| tasks.get_mut(index)) {
            set(task, TaskStatus::InProgress);
        }
        changed
    }

    /// TaskUpdate: one task's status or words, found by its number. A task
    /// Grace hasn't seen, such as one from another session, is skipped.
    fn update_task(&mut self, tool: &str, number: &str, input: &Value, at: Stamp) -> bool {
        // A number Claude Code gave wins over one Grace expects.
        let expected = || {
            let mut pending = self.state.pending_creates.iter();
            let (id, _) = pending.find(|(_, expected)| expected == number)?;
            self.task_keyed(&pending_key(id, number))
        };
        let Some(index) = self.task_keyed(number).or_else(expected) else {
            return false;
        };
        let mut changed = false;
        match str_at(input, "status") {
            Some("deleted") => {
                self.state.tasks.remove(index);
                return true;
            }
            Some(status) => match TaskStatus::parse(status) {
                Some(status) if status != self.state.tasks[index].status => {
                    self.state.tasks[index].status = status;
                    changed = true;
                }
                Some(_) => {}
                None => self.unknown_input(tool),
            },
            None => {}
        }
        if let Some(subject) = str_at(input, "subject") {
            let text = self.clean(subject, SUMMARY_CHARS);
            if text != self.state.tasks[index].text {
                self.state.tasks[index].text = text;
                changed = true;
            }
        }
        if changed {
            at.apply(&mut self.state.tasks[index]);
        }
        changed
    }

    fn system(&mut self, e: &Value, sink: Sink) -> Result<()> {
        match str_at(e, "subtype").unwrap_or("(none)") {
            "compact_boundary" => {
                let meta = &e["compactMetadata"];
                let trigger = str_at(meta, "trigger").unwrap_or("unknown").to_string();
                let (pre, post) = (meta["preTokens"].as_u64(), meta["postTokens"].as_u64());
                self.state.info.compactions += 1;
                let detail = json!({ "trigger": trigger, "pre_tokens": pre, "post_tokens": post });
                self.boundary(BoundaryKind::Compaction, e, detail.clone(), sink)?;
                let summary = match (pre, post) {
                    (Some(pre), Some(post)) => format!(
                        "Context compacted ({trigger}): {} → {} tokens",
                        short_count(pre),
                        short_count(post)
                    ),
                    _ => format!("Context compacted ({trigger})"),
                };
                self.push(
                    ev(
                        EventKind::Compaction,
                        "system/compact_boundary",
                        summary,
                        detail,
                    ),
                    e,
                    sink,
                )
            }
            "stop_hook_summary" => {
                let ran = e["hookCount"].as_u64().unwrap_or(0);
                let errors = e["hookErrors"].as_array().map_or(0, Vec::len);
                let stopped = e["preventedContinuation"].as_bool() == Some(true);
                let mut summary = format!(
                    "Stop hooks: {ran} ran, {errors} {}",
                    if errors == 1 { "error" } else { "errors" }
                );
                if stopped {
                    summary.push_str(", stopped the turn");
                }
                let detail = json!({
                    "hook_event": "Stop",
                    "ran": ran,
                    "errors": errors,
                    "prevented_continuation": stopped,
                });
                self.push(
                    ev(
                        EventKind::HookRun,
                        "system/stop_hook_summary",
                        summary,
                        detail,
                    ),
                    e,
                    sink,
                )
            }
            subtype if IGNORED_SYSTEM.contains(&subtype) => {
                self.stats.ignored += 1;
                Ok(())
            }
            subtype => {
                let label = format!("system/{subtype}");
                self.unknown(label, e, sink)
            }
        }
    }

    fn attachment(&mut self, e: &Value, sink: Sink) -> Result<()> {
        let attachment = &e["attachment"];
        let kind = str_at(attachment, "type").unwrap_or("(none)").to_string();
        match kind.as_str() {
            "instructions" => {
                for file in attachment["files"].as_array().into_iter().flatten() {
                    let path = str_at(file, "path").unwrap_or_default();
                    let file_type = str_at(file, "type").unwrap_or("unknown");
                    let content = str_at(file, "content").unwrap_or_default();
                    let summary = self.clean(
                        &format!("Loaded {} ({file_type})", file_name(path)),
                        SUMMARY_CHARS,
                    );
                    let detail = json!({
                        "path": self.redactor.redact(path),
                        "type": file_type,
                        "chars": content.chars().count(),
                        "hash": fnv1a64(content.as_bytes()),
                    });
                    self.push(
                        ev(
                            EventKind::InstructionLoad,
                            "attachment/instructions",
                            summary,
                            detail,
                        ),
                        e,
                        sink,
                    )?;
                }
                Ok(())
            }
            "prompt_snapshot" => {
                let parts = attachment["systemPrompt"].as_array().map_or(0, Vec::len);
                let tools = attachment["tools"].as_array().map_or(0, Vec::len);
                let summary = format!("System prompt snapshot ({parts} parts, {tools} tools)");
                self.push(
                    ev(
                        EventKind::RequestSnapshot,
                        "attachment/prompt_snapshot",
                        summary,
                        json!({ "parts": parts, "tools": tools }),
                    ),
                    e,
                    sink,
                )
            }
            "compact_file_reference" => {
                let path = str_at(attachment, "filename")
                    .or_else(|| str_at(attachment, "displayPath"))
                    .unwrap_or_default();
                let summary = self.clean(
                    &format!("Re-attached {} after compaction", file_name(path)),
                    SUMMARY_CHARS,
                );
                let detail = json!({ "path": self.redactor.redact(path) });
                self.push(
                    ev(
                        EventKind::Compaction,
                        "attachment/compact_file_reference",
                        summary,
                        detail,
                    ),
                    e,
                    sink,
                )
            }
            hook if hook.starts_with("hook_") => {
                let event = str_at(attachment, "hookEvent").unwrap_or("hook");
                let name = str_at(attachment, "hookName").unwrap_or(event);
                let outcome = match hook {
                    "hook_additional_context" => "added context",
                    "hook_success" => "ran",
                    "hook_error" | "hook_blocking_error" => "failed",
                    other => other.trim_start_matches("hook_"),
                };
                let summary = self.clean(&format!("Hook {name} {outcome}"), SUMMARY_CHARS);
                let detail = json!({ "hook_event": event, "hook_name": name });
                self.push(
                    ev(
                        EventKind::HookRun,
                        format!("attachment/{hook}"),
                        summary,
                        detail,
                    ),
                    e,
                    sink,
                )
            }
            ignored if IGNORED_ATTACHMENTS.contains(&ignored) => {
                self.stats.ignored += 1;
                Ok(())
            }
            other => {
                let label = format!("attachment/{other}");
                self.unknown(label, e, sink)
            }
        }
    }

    fn api_request(&mut self, e: &Value, sink: Sink) -> Result<()> {
        let model = str_at(&e["params"], "model").map(String::from);
        let tail = e["tail"].as_array().map_or(0, Vec::len);
        let detail = json!({
            "request_id": str_at(e, "id"),
            "shape_hash": str_at(e, "shapeHash"),
            "keep": e["keep"].as_u64(),
            "tail": tail,
            "has_base": str_at(e, "base").is_some_and(|base| !base.is_empty()),
            "base": str_at(e, "base").filter(|base| !base.is_empty()),
            "tail_hashes": e["tail"].as_array().map(|tail| {
                tail.iter().filter_map(Value::as_str).collect::<Vec<_>>()
            }),
            "query_source": str_at(e, "querySource"),
        });
        let summary = format!(
            "Request to {} ({tail} new {})",
            model.as_deref().unwrap_or("the model"),
            if tail == 1 { "message" } else { "messages" }
        );
        let request = ev(EventKind::RequestSnapshot, "api-request", summary, detail);
        self.push(Ev { model, ..request }, e, sink)
    }

    fn api_request_shape(&mut self, e: &Value, sink: Sink) -> Result<()> {
        let shape = &e["shape"];
        let parts = shape["system"].as_array().map_or(0, Vec::len);
        let tools = shape["tools"].as_array().map_or(0, Vec::len);
        let hash = str_at(e, "shapeHash").unwrap_or_default();
        let short: String = hash.chars().take(8).collect();
        let summary = format!(
            "System prompt ({parts} parts) and {tools} {} (shape {short})",
            if tools == 1 { "tool" } else { "tools" }
        );
        let detail = json!({ "shape_hash": hash, "parts": parts, "tools": tools });
        self.push(
            ev(
                EventKind::RequestSnapshot,
                "api-request-shape",
                summary,
                detail,
            ),
            e,
            sink,
        )
    }

    /// Lineage. `via: "compact"` repeats the compaction marker; anything else is
    /// a resume or fork (shape not yet seen on a real machine).
    fn derived_from(&mut self, e: &Value, sink: Sink) -> Result<()> {
        let mut resumed = false;
        for source in e["sessions"].as_array().into_iter().flatten() {
            let via = str_at(source, "via").unwrap_or("unknown");
            if via == "compact" {
                continue;
            }
            resumed = true;
            let from = str_at(source, "id").unwrap_or_default();
            let short: String = from.chars().take(8).collect();
            let detail = json!({ "from_session": from, "via": via });
            self.boundary(BoundaryKind::Resume, e, detail.clone(), sink)?;
            let summary = format!("Continued from session {short} ({via})");
            self.push(
                ev(EventKind::Resume, "derived-from", summary, detail),
                e,
                sink,
            )?;
        }
        if !resumed {
            self.stats.ignored += 1;
        }
        Ok(())
    }

    /// Logged as drift; the event carries no content from the entry.
    fn unknown(&mut self, label: String, e: &Value, sink: Sink) -> Result<()> {
        *self.stats.unknown.entry(label.clone()).or_insert(0) += 1;
        let summary = format!("Unknown entry: {label}");
        self.push(ev(EventKind::Unknown, label, summary, json!({})), e, sink)
    }

    fn finish(mut self) -> ParseOutcome {
        let title = self
            .state
            .custom_title
            .clone()
            .or_else(|| self.state.summary_title.clone())
            .or_else(|| {
                self.state
                    .info
                    .first_prompt
                    .as_deref()
                    .map(|prompt| truncate_chars(prompt, TITLE_CHARS))
            });
        self.state.info.title = title;
        ParseOutcome {
            state: self.state,
            stats: self.stats,
        }
    }
}

fn str_at<'v>(value: &'v Value, key: &str) -> Option<&'v str> {
    value.get(key)?.as_str()
}

fn timestamp(e: &Value) -> Option<String> {
    str_at(e, "timestamp").map(String::from)
}

/// A human typed it, rather than a hook, notification or the app itself.
fn is_human(e: &Value) -> bool {
    match str_at(&e["origin"], "kind") {
        Some(kind) => kind == "human",
        None => str_at(e, "turnOrigin").is_none_or(|origin| origin == "human"),
    }
}

/// Text of a message's content (a string, or text blocks), up to about `limit` characters.
fn content_text(content: &Value, limit: usize) -> String {
    let mut out = String::new();
    let mut add = |text: &str| {
        if out.chars().count() >= limit {
            return;
        }
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(prefix_chars(text, limit));
    };
    match content {
        Value::String(text) => add(text),
        Value::Array(blocks) => {
            for block in blocks {
                if str_at(block, "type") == Some("text") {
                    add(str_at(block, "text").unwrap_or_default());
                }
            }
        }
        _ => {}
    }
    out
}

/// A task's key until Claude Code gives it a number: the call that added it,
/// and the number it probably gets.
fn pending_key(id: &str, number: &str) -> String {
    format!("{id} #{number}")
}

/// A message's text without the `<system-reminder>` notices in it, up to
/// about `limit` characters.
fn person_words(content: &Value, limit: usize) -> String {
    let mut out = String::new();
    let mut add = |text: &str| {
        let words = without_notices(text);
        let words = words.trim();
        if words.is_empty() || out.chars().count() >= limit {
            return;
        }
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(prefix_chars(words, limit));
    };
    match content {
        Value::String(text) => add(text),
        Value::Array(blocks) => {
            for block in blocks {
                if str_at(block, "type") == Some("text") {
                    add(str_at(block, "text").unwrap_or_default());
                }
            }
        }
        _ => {}
    }
    out
}

/// `text` with each `<system-reminder>…</system-reminder>` taken out. An
/// unclosed one runs to the end.
fn without_notices(text: &str) -> String {
    const OPEN: &str = "<system-reminder>";
    const CLOSE: &str = "</system-reminder>";
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find(OPEN) {
        out.push_str(&rest[..start]);
        rest = match rest[start..].find(CLOSE) {
            Some(end) => &rest[start + end + CLOSE.len()..],
            None => "",
        };
    }
    out.push_str(rest);
    out
}

fn content_chars(content: &Value) -> usize {
    match content {
        Value::String(text) => text.chars().count(),
        Value::Array(blocks) => blocks
            .iter()
            .filter_map(|block| str_at(block, "text"))
            .map(|text| text.chars().count())
            .sum(),
        _ => 0,
    }
}

/// The most telling part of a tool's input: the command, path, query and so on.
fn tool_preview(input: &Value) -> String {
    const KEYS: [&str; 9] = [
        "command",
        "file_path",
        "path",
        "pattern",
        "url",
        "query",
        "description",
        "prompt",
        "subject",
    ];
    KEYS.iter()
        .find_map(|key| str_at(input, key))
        .or_else(|| input.as_object()?.values().find_map(Value::as_str))
        .map(|text| prefix_chars(text, TEXT_WINDOW).to_string())
        .unwrap_or_default()
}

/// Where a task last changed.
struct Stamp {
    line_no: u64,
    turn: Option<u32>,
    timestamp: Option<String>,
}

impl Stamp {
    fn apply(&self, task: &mut TaskItem) {
        task.line_no = self.line_no;
        task.turn = self.turn;
        task.timestamp = self.timestamp.clone();
    }
}

/// The number in TaskCreate's result: "Task #4 created successfully: …".
fn task_number(result: &str) -> Option<String> {
    let start = result.find('#')? + 1;
    let digits: String = result[start..]
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    (!digits.is_empty()).then_some(digits)
}

/// `150000` → `150k`.
fn short_count(n: u64) -> String {
    if n >= 1_000 {
        format!("{}k", (n + 500) / 1_000)
    } else {
        n.to_string()
    }
}

/// The last component of a Windows or Unix path.
fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skips_known_heavy_lines_without_parsing() {
        assert!(ignorable_without_parsing(
            r#"{"type":"api-request-blob","hash":"x"}"#
        ));
        assert!(!ignorable_without_parsing(r#"{"type":"user"}"#));
        assert!(!ignorable_without_parsing(
            r#"{"parentUuid":null,"type":"api-request-blob"}"#
        ));
    }

    #[test]
    fn helpers() {
        assert_eq!(short_count(150_000), "150k");
        assert_eq!(short_count(999), "999");
        assert_eq!(file_name(r"C:\a b\CLAUDE.md"), "CLAUDE.md");
        assert_eq!(file_name("/x/AGENTS.md"), "AGENTS.md");
    }
}
