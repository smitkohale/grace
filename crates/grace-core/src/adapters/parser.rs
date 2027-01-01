//! What the readers share: going through a session file line by line, and
//! giving each event its place in it.

use super::{ParseOutcome, ParseState, ParseStats, Parsed, SessionRef, TaskItem};
use crate::{
    Boundary, BoundaryKind, Event, EventKind, Redactor, TaskStatus, handoff, paths, prefix_chars,
    truncate_chars,
};
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::borrow::Cow;
use std::fs::File;
use std::io::{BufRead, BufReader, Seek, SeekFrom};
use std::path::Path;

pub(super) const SUMMARY_CHARS: usize = 160;
/// Edited files' paths are kept whole up to this many characters.
pub(super) const PATH_CHARS: usize = 400;
pub(super) const TITLE_CHARS: usize = 80;
pub(super) const PROMPT_CHARS: usize = 200;
/// How much text to look at before summarizing (secrets are redacted within it).
pub(super) const TEXT_WINDOW: usize = SUMMARY_CHARS * 4 + 64;
/// How much of a message search can find.
pub(super) const SEARCH_CHARS: usize = 4000;
pub(super) const REMEMBERED_TOOL_IDS: usize = 256;
const LINE_CAPACITY: usize = 64 * 1024;
const MAX_KEPT_LINE_CAPACITY: usize = 16 << 20;

pub(super) type Sink<'a> = &'a mut dyn FnMut(Parsed) -> Result<()>;

/// Tool logins are never opened (R8).
pub(super) fn refuse_credentials(path: &Path) -> Result<()> {
    if paths::is_credential_file(path) {
        bail!("refusing to read a credential file: {}", path.display());
    }
    Ok(())
}

/// A session file's lines, from where the last read stopped.
pub(super) struct Lines {
    reader: BufReader<File>,
    buf: Vec<u8>,
}

impl Lines {
    pub fn open(session: &SessionRef, offset: u64) -> Result<Self> {
        refuse_credentials(&session.path)?;
        let file = File::open(&session.path)
            .with_context(|| format!("couldn't open {}", session.path.display()))?;
        let mut reader = BufReader::with_capacity(256 * 1024, file);
        reader.seek(SeekFrom::Start(offset))?;
        Ok(Self {
            reader,
            buf: Vec::with_capacity(LINE_CAPACITY),
        })
    }

    /// The next whole line, which `parser` then stands at. None at the end,
    /// or before a line that's still being written.
    pub fn next(&mut self, parser: &mut Parser) -> Result<Option<Cow<'_, str>>> {
        if self.buf.capacity() > MAX_KEPT_LINE_CAPACITY {
            self.buf = Vec::with_capacity(LINE_CAPACITY);
        }
        self.buf.clear();
        let read = self.reader.read_until(b'\n', &mut self.buf)?;
        if self.buf.last() != Some(&b'\n') {
            return Ok(None);
        }
        parser.line_start = parser.state.offset;
        parser.state.offset += read as u64;
        parser.state.line_no += 1;
        parser.stats.lines += 1;
        Ok(Some(String::from_utf8_lossy(&self.buf)))
    }
}

/// An event before it gets its position.
pub(super) struct Ev {
    pub kind: EventKind,
    pub label: String,
    pub summary: String,
    pub detail: Value,
    pub model: Option<String>,
}

pub(super) fn ev(kind: EventKind, label: impl Into<String>, summary: String, detail: Value) -> Ev {
    Ev {
        kind,
        label: label.into(),
        summary,
        detail,
        model: None,
    }
}

pub(super) struct Parser<'r> {
    pub state: ParseState,
    pub stats: ParseStats,
    pub redactor: &'r Redactor,
    /// Byte offset of the line being parsed.
    pub line_start: u64,
}

impl<'r> Parser<'r> {
    /// Carries on from `state`, or starts at the beginning.
    pub fn new(
        session: &SessionRef,
        state: Option<ParseState>,
        parser_version: u32,
        redactor: &'r Redactor,
    ) -> Self {
        Self {
            state: state.unwrap_or_else(|| ParseState {
                parser_version,
                ..ParseState::new(&session.session_id)
            }),
            stats: ParseStats::default(),
            redactor,
            line_start: 0,
        }
    }

    /// A line's JSON object. Anything else is counted as a bad line.
    pub fn object(&mut self, line: &str) -> Option<Value> {
        match serde_json::from_str::<Value>(line) {
            Ok(entry) if entry.is_object() => Some(entry),
            _ => {
                self.stats.bad_lines += 1;
                None
            }
        }
    }

    pub fn clean(&self, text: &str, max: usize) -> String {
        self.redactor.summary(text, max)
    }

    /// The current turn, once the first prompt has started one.
    pub fn turn(&self) -> Option<u32> {
        (self.state.turn > 0).then_some(self.state.turn)
    }

    /// Counts a tool input whose shape Grace doesn't know, for the drift log.
    pub fn unknown_input(&mut self, tool: &str) {
        *self
            .stats
            .unknown
            .entry(format!("tool_input/{tool}"))
            .or_insert(0) += 1;
    }

    /// The folder the tool works in at this line.
    ///
    /// The session's project is its first folder, or the folder it moved to
    /// later, but not the subfolders `cd` goes into along the way. Back in
    /// its first folder, that's the project again, also when it had gone to
    /// a folder above it.
    pub fn in_folder(&mut self, cwd: &str) {
        if cwd.is_empty() {
            return;
        }
        let first = self
            .state
            .first_folder
            .get_or_insert_with(|| cwd.to_string());
        let inside = |folder: &str| paths::relative_to(cwd, folder).is_some();
        let project = self.state.info.project_path.as_deref();
        if inside(first) {
            if project != Some(first.as_str()) {
                self.state.info.project_path = Some(first.clone());
            }
        } else if !project.is_some_and(inside) {
            self.state.info.project_path = Some(cwd.to_string());
        }
    }

    /// When this line was written.
    pub fn seen_at(&mut self, timestamp: Option<&str>) {
        let info = &mut self.state.info;
        if let Some(ts) = timestamp {
            if info.started_at.is_none() {
                info.started_at = Some(ts.to_string());
            }
            info.last_active_at = Some(ts.to_string());
        }
    }

    pub fn ensure_started(&mut self, e: &Value, sink: Sink) -> Result<()> {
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
    pub fn boundary(
        &mut self,
        kind: BoundaryKind,
        e: &Value,
        detail: Value,
        sink: Sink,
    ) -> Result<()> {
        self.ensure_started(e, sink)?;
        sink(Parsed::Boundary(Boundary {
            kind,
            event_seq: self.state.seq,
            line_no: self.state.line_no,
            timestamp: timestamp(e),
            detail,
        }))
    }

    /// An event at this line. It gets its `seq` once it's written.
    pub fn event(&self, mut ev: Ev, e: &Value) -> Event {
        // Checks and verdicts read these entries back in full (`evidence`).
        if matches!(
            ev.kind,
            EventKind::ToolCall | EventKind::UserMessage | EventKind::ToolResult
        ) && let Value::Object(detail) = &mut ev.detail
        {
            detail.insert("offset".into(), self.line_start.into());
        }
        Event {
            seq: 0,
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
        }
    }

    /// Writes an event, now that everything before it is written.
    pub fn write(&mut self, mut event: Event, e: &Value, sink: Sink) -> Result<()> {
        self.ensure_started(e, sink)?;
        event.seq = self.state.seq;
        self.state.seq += 1;
        sink(Parsed::Event(event))
    }

    pub fn push(&mut self, ev: Ev, e: &Value, sink: Sink) -> Result<()> {
        let event = self.event(ev, e);
        self.write(event, e, sink)
    }

    /// Lets search find what the event just written says beyond its summary.
    pub fn searchable(&self, text: &str, sink: Sink) -> Result<()> {
        if text.chars().nth(SUMMARY_CHARS).is_none() {
            return Ok(());
        }
        sink(Parsed::Words {
            seq: self.state.seq - 1,
            text: self.clean(text, SEARCH_CHARS),
        })
    }

    /// The person's message. Remembers what it asks for, for the session's
    /// title and card, and says so in one line. With Grace's note in it, it's
    /// a hand-off.
    pub fn prompted(&mut self, words: &str, e: &Value, sink: Sink) -> Result<String> {
        let mut asked = Some(Cow::Borrowed(words));
        if let Some(mark) = handoff::mark_in(words) {
            let detail = json!({ "mark": mark });
            self.boundary(BoundaryKind::Handoff, e, detail.clone(), sink)?;
            let summary = format!("Grace's note, hand-off {mark}");
            let handed = ev(EventKind::Handoff, "user/handoff", summary, detail);
            self.push(handed, e, sink)?;
            asked = handoff::asked_in(words).map(Cow::Owned);
        }
        if let Some(asked) = &asked {
            let prompt = self.clean(asked, PROMPT_CHARS);
            let info = &mut self.state.info;
            if info.first_prompt.is_none() {
                info.first_prompt = Some(prompt.clone());
            }
            info.last_prompt = Some(prompt);
        }
        Ok(self.clean(&asked.unwrap_or(Cow::Borrowed(words)), SUMMARY_CHARS))
    }

    pub fn saw_model(&mut self, model: &str) {
        let models = &mut self.state.info.models;
        if !models.iter().any(|known| known == model) {
            models.push(model.to_string());
        }
    }

    /// The model that answers from here on. Another one than before is a
    /// context change.
    pub fn answers(&mut self, model: &str, label: &str, e: &Value, sink: Sink) -> Result<()> {
        if let Some(previous) = self.state.last_model.clone().filter(|p| p != model) {
            let detail = json!({ "from": previous, "to": model });
            self.boundary(BoundaryKind::ModelSwitch, e, detail.clone(), sink)?;
            let summary = format!("Model changed: {previous} → {model}");
            let switch = Ev {
                model: Some(model.to_string()),
                ..ev(EventKind::ModelSwitch, label, summary, detail)
            };
            self.push(switch, e, sink)?;
        }
        self.state.last_model = Some(model.to_string());
        Ok(())
    }

    pub fn tool_name(&self, id: &str) -> Option<&str> {
        self.state
            .tool_names
            .iter()
            .rev()
            .find(|(known, _)| known == id)
            .map(|(_, name)| name.as_str())
    }

    pub fn remember_tool(&mut self, id: &str, name: &str) {
        self.state
            .tool_names
            .push((id.to_string(), name.to_string()));
        if self.state.tool_names.len() > REMEMBERED_TOOL_IDS {
            self.state.tool_names.remove(0);
        }
    }

    /// "Bash: pnpm install": a tool and the most telling part of its input.
    pub fn call_summary(&self, tool: &str, input: &Value) -> String {
        let preview = tool_preview(input);
        if preview.trim().is_empty() {
            return tool.to_string();
        }
        truncate_chars(
            &format!("{tool}: {}", self.clean(&preview, SUMMARY_CHARS)),
            SUMMARY_CHARS,
        )
    }

    /// "Bash result: Done in 2.1s": a tool and how its answer starts.
    pub fn result_summary(&self, tool: &str, is_error: bool, text: &str) -> String {
        let head = if is_error {
            format!("{tool} result (error)")
        } else {
            format!("{tool} result")
        };
        if text.trim().is_empty() {
            return head;
        }
        truncate_chars(
            &format!("{head}: {}", self.clean(text, SUMMARY_CHARS)),
            SUMMARY_CHARS,
        )
    }

    pub fn stamp(&self, e: &Value) -> Stamp {
        Stamp {
            line_no: self.state.line_no,
            turn: self.turn(),
            timestamp: timestamp(e),
        }
    }

    /// A whole new task list. A task left as it was keeps the line where it
    /// last changed. Returns whether anything changed.
    pub fn replace_tasks(&mut self, tool: &str, items: &[Value], at: Stamp) -> bool {
        let previous = std::mem::take(&mut self.state.tasks);
        let mut unmatched = previous.clone();
        let mut tasks = Vec::with_capacity(items.len());
        for item in items {
            let words = ["content", "text", "subject", "step"];
            let Some(text) = words.iter().find_map(|key| str_at(item, key)) else {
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

    /// The task list as it is now: "Task list: 2 items, 0 done, 1 in progress".
    pub fn task_list(&self, tool: &str) -> (String, Value) {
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
        )
    }

    /// Logged as drift; the event carries no content from the entry.
    pub fn unknown(&mut self, label: String, e: &Value, sink: Sink) -> Result<()> {
        *self.stats.unknown.entry(label.clone()).or_insert(0) += 1;
        let summary = format!("Unknown entry: {label}");
        self.push(ev(EventKind::Unknown, label, summary, json!({})), e, sink)
    }

    pub fn finish(mut self) -> ParseOutcome {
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

pub(super) fn str_at<'v>(value: &'v Value, key: &str) -> Option<&'v str> {
    value.get(key)?.as_str()
}

pub(super) fn timestamp(e: &Value) -> Option<String> {
    str_at(e, "timestamp").map(String::from)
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
pub(super) struct Stamp {
    pub line_no: u64,
    pub turn: Option<u32>,
    pub timestamp: Option<String>,
}

impl Stamp {
    pub fn apply(&self, task: &mut TaskItem) {
        task.line_no = self.line_no;
        task.turn = self.turn;
        task.timestamp = self.timestamp.clone();
    }
}
