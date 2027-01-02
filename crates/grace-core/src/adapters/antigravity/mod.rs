//! Antigravity adapter (spec §7.6).
//!
//! The app, the CLI and the IDE each have a folder in `~/.gemini`, with a
//! database for every chat and a log beside it. Checked against the app 2.41.3
//! and the CLI 1.1.5 (`docs/plans/m9-antigravity-format.md`).
//!
//! Antigravity goes back to steps it has written, and fills them in. So a chat
//! that changed is read again from its first step. What a finding cites is the
//! step's own number, in the place where the other tools have a line.

pub(crate) mod chat;
mod db;
mod index;
mod log;
mod proto;
pub(crate) mod rules;
pub(crate) mod tools;

use super::parser::{PATH_CHARS, Parser, SUMMARY_CHARS, Sink, ev};
use super::{Adapter, Discovered, EditRef, ParseOutcome, ParseState, Parsed, SessionRef, Unlisted};
use crate::{BoundaryKind, EventKind, Redactor, ToolId, paths};
use anyhow::Result;
use chat::{Asked, Chat, Step};
use index::About;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

const PARSER_VERSION: u32 = 1;

/// The products' folders in `~/.gemini`: the app, the CLI, the IDE, and one
/// that was empty when it was last looked at.
pub(crate) const PRODUCTS: [&str; 4] = [
    "antigravity",
    "antigravity-cli",
    "antigravity-ide",
    "antigravity-unified-session",
];

/// How many numbers each step has for its events. They come from the step, so
/// an event keeps its own when the steps before it fill up.
const SEQS: u64 = 1000;
/// Where the calls of an answer start, after what it says.
const FIRST_CALL: u64 = 10;

/// Reads Antigravity's chats under `~/.gemini`.
pub struct Antigravity {
    home: PathBuf,
    /// Each product's index, as the last look for chats found it.
    indexes: Mutex<HashMap<PathBuf, HashMap<String, About>>>,
}

impl Antigravity {
    /// `home` is `~/.gemini`.
    pub fn new(home: PathBuf) -> Self {
        Self {
            home,
            indexes: Mutex::default(),
        }
    }

    pub fn from_env() -> Option<Self> {
        paths::gemini_home().map(Self::new)
    }

    /// The folders of the products that are here.
    pub fn products(&self) -> Vec<PathBuf> {
        let all = PRODUCTS.iter().map(|name| self.home.join(name));
        all.filter(|folder| folder.is_dir()).collect()
    }

    fn about(&self, product: &Path, id: &str) -> About {
        let mut indexes = self.indexes.lock().unwrap_or_else(PoisonError::into_inner);
        let index = indexes
            .entry(product.to_path_buf())
            .or_insert_with(|| index::read(product).unwrap_or_default());
        index.get(id).cloned().unwrap_or_default()
    }
}

impl Adapter for Antigravity {
    fn tool(&self) -> ToolId {
        ToolId::Antigravity
    }

    fn parser_version(&self) -> u32 {
        PARSER_VERSION
    }

    fn roots(&self) -> Vec<PathBuf> {
        let all = PRODUCTS.iter().map(|name| self.home.join(name));
        all.map(|product| product.join("conversations")).collect()
    }

    fn rereads(&self) -> bool {
        true
    }

    /// Helper chats, which another chat's AI started, are left out like the
    /// other tools' helpers.
    fn discover(&self) -> Discovered {
        let mut found = Discovered::default();
        let mut indexes = HashMap::new();
        for product in PRODUCTS.iter().map(|name| self.home.join(name)) {
            let index = match index::read(&product) {
                Ok(index) => index,
                Err(err) => {
                    let why = format!(
                        "couldn't read {}: {err:#}",
                        product.join(index::FILE).display()
                    );
                    found.unlisted.push(Unlisted {
                        folder: product,
                        why,
                        missing: false,
                    });
                    continue;
                }
            };
            let is_helper = |id: &str| index.get(id).is_some_and(|about| about.is_helper);
            let chats = product.join("conversations");
            let mut readable = HashSet::new();
            for file in found.list_root(&chats) {
                let path = file.path();
                let id = path.file_stem().and_then(|stem| stem.to_str());
                let Some(id) = id.filter(|id| chat::is_uuid(id)) else {
                    continue;
                };
                if path.extension() != Some("db".as_ref()) || is_helper(id) {
                    continue;
                }
                let log = chat::log_in(&product, id);
                if chat::is_known(&path) || !log.is_file() {
                    readable.insert(id.to_string());
                    found.add(ToolId::Antigravity, id.to_string(), &chats, &file);
                }
            }
            // Chats with a log alone, or whose database is of another kind.
            let brain = product.join("brain");
            for folder in found.list(&brain) {
                let id = folder.file_name().to_string_lossy().into_owned();
                if !chat::is_uuid(&id) || readable.contains(&id) || is_helper(&id) {
                    continue;
                }
                let log = chat::log_in(&product, &id);
                let logs = log.parent().unwrap_or(&brain).to_path_buf();
                let name = log.file_name();
                for file in found.list(&logs) {
                    if Some(file.file_name().as_os_str()) == name {
                        found.add(ToolId::Antigravity, id.clone(), &logs, &file);
                    }
                }
            }
            indexes.insert(product, index);
        }
        *self.indexes.lock().unwrap_or_else(PoisonError::into_inner) = indexes;
        // The newest steps can be in the `-wal`, and some words in the log.
        for session in &mut found.sessions {
            let stamps = chat::stamps(&session.path);
            session.size = stamps.iter().map(|(size, _)| size).sum();
            session.mtime_ms = stamps.iter().filter_map(|(_, changed)| *changed).max();
        }
        found.newest_first()
    }

    /// Always from the start, whatever `state` says.
    fn parse(
        &self,
        session: &SessionRef,
        _state: Option<ParseState>,
        redactor: &Redactor,
        sink: &mut dyn FnMut(Parsed) -> Result<()>,
    ) -> Result<ParseOutcome> {
        let mut chat = Chat::open(&session.path)?;
        let about = match product_of(&session.path) {
            Some(product) => self.about(&product, &session.session_id),
            None => About::default(),
        };
        let mut reader = Reader {
            p: Parser::new(session, None, PARSER_VERSION, redactor),
            folder: chat.folder().or(about.folder),
            models: chat.models(),
            compactions: chat.compactions(),
            edits: HashMap::new(),
        };
        if let Some(folder) = &reader.folder {
            reader.p.in_folder(folder);
        }
        reader.p.state.summary_title = about.title.map(|title| reader.p.clean(&title, 80));
        reader.p.stats.bad_lines = chat.bad;
        let parent = chat.parent();
        let own = parent.as_ref().map_or(0, |_| chat.forked_at());
        for number in chat.steps() {
            reader.p.stats.lines += 1;
            let Some(step) = chat.step(number) else {
                reader.p.stats.bad_lines += 1;
                continue;
            };
            if number < own {
                reader.copied(&step);
                continue;
            }
            reader.at(number);
            let e = json!({ "timestamp": step.at });
            reader.p.seen_at(step.at.as_deref());
            if let Some(parent) = parent.as_ref().filter(|_| !reader.p.state.started) {
                reader.forked(parent, &e, sink)?;
            }
            reader.step(&step, &e, sink)?;
        }
        Ok(reader.p.finish())
    }
}

/// The product's folder that a chat's database or log is in.
fn product_of(path: &Path) -> Option<PathBuf> {
    let mut folders = path.ancestors();
    folders
        .find(|folder| {
            let name = folder.file_name().and_then(|name| name.to_str());
            name.is_some_and(|name| PRODUCTS.contains(&name))
        })
        .map(Path::to_path_buf)
}

struct Reader<'r> {
    p: Parser<'r>,
    folder: Option<String>,
    /// The model behind each step.
    models: HashMap<u64, String>,
    /// The checkpoints that shrank the context.
    compactions: HashSet<u64>,
    /// Edits whose result isn't read yet, by call.
    edits: HashMap<String, EditRef>,
}

impl Reader<'_> {
    /// Goes to a step: what's read next is from there.
    fn at(&mut self, step: u64) {
        self.p.state.line_no = step;
        self.p.state.offset = step;
        self.p.line_start = step;
        self.p.state.seq = step * SEQS;
    }

    /// The chat goes on from another one, whose steps are its own to tell.
    fn forked(&mut self, parent: &str, e: &Value, sink: Sink) -> Result<()> {
        let short: String = parent.chars().take(8).collect();
        let detail = json!({ "from_session": parent, "via": "fork" });
        self.p
            .boundary(BoundaryKind::Resume, e, detail.clone(), sink)?;
        let summary = format!("Continued from session {short} (fork)");
        let forked = ev(EventKind::Resume, "forked", summary, detail);
        self.p.push(forked, e, sink)
    }

    /// A step from before the fork. Only its task list still counts.
    fn copied(&mut self, step: &Step) {
        self.p.state.line_no = step.step;
        for call in &step.calls {
            self.plan(call, step);
        }
        if let Some(model) = self.models.get(&step.step) {
            self.p.state.last_model = Some(model.clone());
        }
    }

    fn step(&mut self, step: &Step, e: &Value, sink: Sink) -> Result<()> {
        let Some(kind) = step.kind.as_deref() else {
            let number = step.number.unwrap_or_default();
            return self.p.unknown(format!("step_type/{number}"), e, sink);
        };
        let label = kind.to_lowercase();
        match kind {
            chat::USER_INPUT => self.request(step, &label, e, sink),
            chat::PLANNER_RESPONSE => self.answer(step, &label, e, sink),
            chat::CHECKPOINT => self.checkpoint(step, &label, e, sink),
            chat::CONVERSATION_HISTORY => self.ignored(),
            chat::SYSTEM_MESSAGE | chat::ERROR_MESSAGE => {
                self.p.ensure_started(e, sink)?;
                if step.text.trim().is_empty() {
                    return self.ignored();
                }
                let summary = self.p.clean(&step.text, SUMMARY_CHARS);
                let notice = ev(
                    EventKind::UserMessage,
                    label,
                    summary,
                    json!({ "meta": true }),
                );
                self.p.push(notice, e, sink)
            }
            _ if step.result_of.is_some() => self.result(step, &label, e, sink),
            _ => self.p.unknown(format!("step/{kind}"), e, sink),
        }
    }

    fn ignored(&mut self) -> Result<()> {
        self.p.stats.ignored += 1;
        Ok(())
    }

    fn request(&mut self, step: &Step, label: &str, e: &Value, sink: Sink) -> Result<()> {
        let words = chat::persons_words(&step.text);
        self.p.state.turn += 1;
        self.p.state.info.turns = self.p.state.turn;
        let summary = match words.as_str() {
            "" => "(no text)".to_string(),
            words => self.p.prompted(words, e, sink)?,
        };
        let asked = ev(
            EventKind::UserMessage,
            label,
            summary,
            json!({ "meta": false }),
        );
        self.p.push(asked, e, sink)?;
        self.p.searchable(&words, sink)
    }

    fn answer(&mut self, step: &Step, label: &str, e: &Value, sink: Sink) -> Result<()> {
        if let Some(model) = self
            .models
            .get(&step.step)
            .map(|model| self.p.clean(model, SUMMARY_CHARS))
        {
            self.p.saw_model(&model);
            self.p
                .answers(&model, &format!("{label}/model_switch"), e, sink)?;
        }
        if step.thinking > 0 {
            let chars = step.thinking;
            let summary = format!("(thinking, {chars} characters)");
            self.said(
                &format!("{label}/thinking"),
                summary,
                json!({ "chars": chars }),
                e,
                sink,
            )?;
        }
        if !step.text.trim().is_empty() {
            let summary = self.p.clean(&step.text, SUMMARY_CHARS);
            self.said(label, summary, json!({}), e, sink)?;
            self.p.searchable(&step.text, sink)?;
        }
        for (n, call) in step.calls.iter().enumerate() {
            self.p.state.seq = step.step * SEQS + FIRST_CALL + 2 * n as u64;
            self.call(call, step, label, e, sink)?;
        }
        Ok(())
    }

    fn said(
        &mut self,
        label: &str,
        summary: String,
        detail: Value,
        e: &Value,
        sink: Sink,
    ) -> Result<()> {
        let mut said = ev(EventKind::AssistantMessage, label, summary, detail);
        said.model = self.p.state.last_model.clone();
        self.p.push(said, e, sink)
    }

    fn call(
        &mut self,
        call: &Asked,
        step: &Step,
        label: &str,
        e: &Value,
        sink: Sink,
    ) -> Result<()> {
        let known = tools::known(&call.tool, &call.args, self.folder.as_deref());
        if known.unclear {
            self.p.unknown_input(&call.tool);
        }
        let summary = self.p.call_summary(&known.tool, &known.input);
        let detail = json!({ "tool": known.tool, "tool_use_id": call.id });
        let mut event = ev(
            EventKind::ToolCall,
            format!("{label}/{}", call.tool),
            summary,
            detail,
        );
        event.model = self.p.state.last_model.clone();
        self.p.push(event, e, sink)?;
        if let Some(file) = known.edits() {
            let at = self.p.stamp(e);
            let edit = EditRef {
                path: self.p.clean(file, PATH_CHARS),
                line_no: at.line_no,
                turn: at.turn,
                timestamp: at.timestamp,
            };
            self.edits.insert(call.id.clone(), edit);
        }
        if let Some(changed) = self.plan(call, step) {
            let (summary, detail) = self.p.task_list(&call.tool);
            let update = ev(
                EventKind::TaskUpdate,
                format!("{label}/task_update"),
                summary,
                detail,
            );
            self.p.push(update, e, sink)?;
            if changed {
                sink(Parsed::Tasks(self.p.state.tasks.clone()))?;
            }
        }
        Ok(())
    }

    /// The whole new task list, when the call sets one, and whether it's
    /// another than before.
    fn plan(&mut self, call: &Asked, step: &Step) -> Option<bool> {
        if call.tool != tools::UPDATE_STEPS {
            return None;
        }
        let Some(items) = tools::plan(&call.args) else {
            self.p.unknown_input(&call.tool);
            return None;
        };
        let at = self.p.stamp(&json!({ "timestamp": step.at }));
        Some(self.p.replace_tasks(&call.tool, &items, at))
    }

    fn result(&mut self, step: &Step, label: &str, e: &Value, sink: Sink) -> Result<()> {
        let Some(call) = step.result_of.as_ref().filter(|_| step.finished) else {
            return self.ignored();
        };
        let known = tools::known(&call.tool, &call.args, self.folder.as_deref());
        let tool = known.tool.into_owned();
        let summary = self.p.result_summary(&tool, step.failed, &step.text);
        let detail = json!({ "tool": tool, "tool_use_id": call.id, "is_error": step.failed });
        self.p
            .push(ev(EventKind::ToolResult, label, summary, detail), e, sink)?;
        // An edit counts once its result says it worked.
        match self.edits.remove(&call.id).filter(|_| !step.failed) {
            Some(edit) => sink(Parsed::Edit(edit)),
            None => Ok(()),
        }
    }

    fn checkpoint(&mut self, step: &Step, label: &str, e: &Value, sink: Sink) -> Result<()> {
        if !self.compactions.contains(&step.step) {
            return self.ignored();
        }
        self.p.state.info.compactions += 1;
        self.p
            .boundary(BoundaryKind::Compaction, e, json!({}), sink)?;
        let summary = "Context compacted".to_string();
        self.p.push(
            ev(EventKind::Compaction, label, summary, json!({})),
            e,
            sink,
        )
    }
}
