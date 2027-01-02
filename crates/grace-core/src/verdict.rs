//! Why a rule broke ("Probable Cause", spec §8.3), decided without AI. Given a
//! break (a tool call that broke a rule's check, or a turn someone flagged),
//! Grace reads what the model received just before it acted and decides one
//! verdict:
//!
//! 1. The rule is absent.
//!    - Some of what the model received isn't on record: Not on record.
//!    - It reached the model before a context change: Lost at a context change.
//!    - It never did, but it had reached the AI that handed the work over:
//!      Lost in hand-off.
//!    - It never did: Never loaded.
//! 2. Only its beginning arrived: Cut short.
//! 3. It arrived, in the same or changed words.
//!    - A later message, tool result or instruction file asks for what it
//!      forbids: Overridden.
//!    - A block was on, yet the call went through: Safety check didn't fire.
//!    - Otherwise: Ignored.
//!
//! Every verdict cites the transcript lines it rests on (R11). Its sentence
//! quotes only the rule, the part that broke it and the person's own note; the
//! rest is cited by file, session, line and turn.
//!
//! What a tool keeps on record differs, so how the evidence is gathered does
//! too: here for Claude Code, in `codex` for Codex, and in `antigravity`.

mod antigravity;
mod codex;

use crate::ToolId;
use crate::checks::{CheckKind, Compiled};
use crate::evidence::{self, InstructionLoad, RequestRef};
use crate::handoff;
use crate::keep::Rule;
use crate::manifest::{self, Absent, ContextChange, Said, Status, classify};
use crate::redact::{Redactor, one_line, truncate_chars};
use crate::store::Store;
use anyhow::{Result, anyhow};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::cmp::Reverse;
use std::ops::Range;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VerdictKind {
    NeverLoaded,
    LostAtContextChange,
    LostInHandoff,
    CutShort,
    Overridden,
    SafetyCheckDidntFire,
    Ignored,
    /// Part of what the model received isn't on record, so nobody can tell.
    NotOnRecord,
}

impl VerdictKind {
    pub fn as_str(self) -> &'static str {
        match self {
            VerdictKind::NeverLoaded => "never_loaded",
            VerdictKind::LostAtContextChange => "lost_at_context_change",
            VerdictKind::LostInHandoff => "lost_in_handoff",
            VerdictKind::CutShort => "cut_short",
            VerdictKind::Overridden => "overridden",
            VerdictKind::SafetyCheckDidntFire => "safety_check_didnt_fire",
            VerdictKind::Ignored => "ignored",
            VerdictKind::NotOnRecord => "not_on_record",
        }
    }

    /// The kind named by [`VerdictKind::as_str`].
    pub fn parse(text: &str) -> Option<VerdictKind> {
        [
            VerdictKind::NeverLoaded,
            VerdictKind::LostAtContextChange,
            VerdictKind::LostInHandoff,
            VerdictKind::CutShort,
            VerdictKind::Overridden,
            VerdictKind::SafetyCheckDidntFire,
            VerdictKind::Ignored,
            VerdictKind::NotOnRecord,
        ]
        .into_iter()
        .find(|kind| kind.as_str() == text)
    }

    /// The label people see (DESIGN §4).
    pub fn label(self) -> &'static str {
        match self {
            VerdictKind::NeverLoaded => "Never loaded",
            VerdictKind::LostAtContextChange => "Lost at a context change",
            VerdictKind::LostInHandoff => "Lost in hand-off",
            VerdictKind::CutShort => "Cut short",
            VerdictKind::Overridden => "Overridden",
            VerdictKind::SafetyCheckDidntFire => "Safety check didn't fire",
            VerdictKind::Ignored => "Ignored",
            VerdictKind::NotOnRecord => "Not on record",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Confidence {
    High,
    Medium,
    Low,
}

/// A transcript line a verdict rests on (R11).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Citation {
    /// What the line shows, in plain words.
    pub what: String,
    /// The transcript's file name.
    pub file: String,
    pub session_id: String,
    pub line: u64,
    /// `None` before the first prompt.
    pub turn: Option<u32>,
}

/// What broke the rule. Only these parts are quoted in a verdict.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Broke {
    /// The part of a command that matched.
    Command { text: String },
    /// The edited file, relative to the project.
    Edit { path: String },
    /// The text that matched, and the file it was written into.
    Text { path: String, text: String },
    /// A command (`then`) run without the one that must come first.
    Order { first: String, then: String },
    /// A turn the person flagged, with their note.
    Flag { note: Option<String> },
    /// A turn the AI itself reported, in its own words.
    Report { note: Option<String> },
}

/// Where a rule broke. `seq` is the breaking call's event; for a flag, the
/// flagged turn's last event, so the turn's last request is the evidence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BreakPoint {
    pub seq: u64,
    pub line_no: u64,
    pub turn: Option<u32>,
    pub ts: Option<String>,
    pub broke: Broke,
}

/// What Grace's hook log says about a call made while the rule's block was on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HookOutcome {
    /// The hook left no entry: it didn't run.
    NoEntry,
    /// It hit an error and allowed the call (fail open).
    Failed(String),
    /// It ran and allowed the call: the check didn't match.
    Allowed,
}

pub struct Context<'a> {
    pub store: &'a Store,
    pub session_ref: i64,
    /// The project folder on disk.
    pub project: &'a Path,
    pub rule: &'a Rule,
    /// Some when the rule's block was on at the moment of the break.
    pub block: Option<HookOutcome>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Verdict {
    pub kind: VerdictKind,
    /// Which kind of never loaded, context change or safety check failure.
    pub reason: Option<String>,
    pub confidence: Confidence,
    pub confidence_reasons: Vec<String>,
    /// The rule arrived, worded differently.
    pub changed_wording: bool,
    /// What happened and why, in one or two sentences.
    pub sentence: String,
    /// One line on what the verdict means.
    pub explanation: String,
    /// Every line it rests on, in transcript order.
    pub citations: Vec<Citation>,
    /// For Overridden: the message, tool result or file that asked for it.
    pub conflict: Option<Citation>,
    /// For a block that hit an error: what Grace's hook log says, redacted.
    /// The app shows it, but reports leave it out, since it can name folders
    /// on this computer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hook_log: Option<String>,
}

impl Verdict {
    /// The explanation, with what Grace's hook log says when a block hit an
    /// error: for the app and the terminal.
    pub fn full_explanation(&self) -> String {
        match &self.hook_log {
            Some(log) => format!("{} Grace's hook log says: {log}", self.explanation),
            None => self.explanation.clone(),
        }
    }

    /// The label, saying which context change for "Lost at a context change".
    pub fn label(&self) -> String {
        match (self.kind, self.reason.as_deref()) {
            (VerdictKind::LostAtContextChange, Some(reason)) => {
                format!("{} ({})", self.kind.label(), change_name(reason))
            }
            _ => self.kind.label().to_string(),
        }
    }
}

/// Decides why `cx.rule` broke at `at`, from the session's transcript alone.
pub fn decide(cx: &Context, at: &BreakPoint) -> Result<Verdict> {
    Judge::new(cx)?.decide(cx.block.as_ref(), at)
}

/// What a transcript shows about a break.
struct Found {
    /// How the rule arrived.
    status: Status,
    /// The lines it rests on, the more telling ones last.
    citations: Vec<Citation>,
    /// The chats those are from, the latest first; empty when there's one.
    chats: Vec<String>,
    /// Where it stood, when that's in the chat itself.
    stood: Option<String>,
    /// What became of a rule that didn't arrive whole.
    gone: Option<Decided>,
    /// What asked for the opposite, and how the sentence names it.
    conflict: Option<(Citation, String)>,
    confidence: Confidence,
    confidence_reasons: Vec<String>,
}

/// What the model received at one point, as far as the transcript shows.
struct Seen {
    text: String,
    /// The instruction files among it: path, content, and the line that
    /// loaded it.
    files: Vec<(String, String, u64)>,
    /// The request on record; `None` when only instruction files are.
    request: Option<RequestRef>,
    /// Messages of that request the transcript keeps no copy of.
    unavailable: usize,
    /// Where the rule is in the chat itself, when it's not in the rest and
    /// not all of it is on record.
    said: Option<Said>,
}

impl Seen {
    fn status(&self, rule: &Rule) -> Status {
        match &self.said {
            Some(said) => said.status,
            None => classify(&rule.text, &self.text),
        }
    }
}

/// A message, tool result or instruction file that might ask for what the
/// rule forbids.
struct Candidate {
    seq: u64,
    line_no: u64,
    turn: Option<u32>,
    source: Source,
}

enum Source {
    Message {
        meta: bool,
        offset: u64,
    },
    ToolResult {
        tool_use_id: String,
        offset: u64,
    },
    /// An index into the session's instruction loads.
    File(usize),
}

/// What a clause decided: the verdict, its reason and its words.
type Decided = (VerdictKind, Option<String>, String);

struct Judge<'a> {
    store: &'a Store,
    session_ref: i64,
    project: &'a Path,
    rule: &'a Rule,
    session_id: String,
    file: String,
    tool: &'static str,
    codex: bool,
    antigravity: bool,
    /// What a place in its file is: a line, or a step.
    place: &'static str,
    /// Where the model lost what it had, or got it again.
    changes: Vec<ContextChange>,
    /// Where a note from another AI came.
    handoffs: Vec<ContextChange>,
    requests: Vec<RequestRef>,
    loads: Vec<InstructionLoad>,
}

impl<'a> Judge<'a> {
    fn new(cx: &Context<'a>) -> Result<Judge<'a>> {
        let (session_id, source_file, tool): (String, String, String) = cx
            .store
            .conn()
            .query_row(
                "SELECT session_id, source_file, tool FROM sessions WHERE id = ?1",
                [cx.session_ref],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?
            .ok_or_else(|| anyhow!("there's no session {}", cx.session_ref))?;
        let (changes, handoffs) = manifest::context_changes(cx.store, cx.session_ref)?
            .into_iter()
            .partition(ContextChange::starts_over);
        Ok(Judge {
            store: cx.store,
            session_ref: cx.session_ref,
            project: cx.project,
            rule: cx.rule,
            session_id,
            file: manifest::file_name(&source_file).to_string(),
            tool: ToolId::parse(&tool).map_or("The AI", ToolId::display_name),
            codex: tool == ToolId::Codex.as_str(),
            antigravity: tool == ToolId::Antigravity.as_str(),
            place: ToolId::parse(&tool).map_or("line", ToolId::place),
            changes,
            handoffs,
            requests: evidence::requests(cx.store, cx.session_ref)?,
            loads: evidence::instruction_loads(cx.store, cx.session_ref)?,
        })
    }

    fn decide(&self, block: Option<&HookOutcome>, at: &BreakPoint) -> Result<Verdict> {
        let id = self.rule.id.as_str();
        let found = match (self.codex, self.antigravity) {
            (true, _) => codex::found(self, at)?,
            (_, true) => antigravity::found(self, at)?,
            _ => self.found(at)?,
        };
        let stood = found.stood.as_deref().unwrap_or("what it received");
        let mut citations = vec![self.cite(what_broke(&at.broke, id), at.line_no, at.turn)];
        citations.extend(found.citations);
        let (kind, reason, clause) = if let Some(gone) = found.gone {
            gone
        } else if let Some((citation, source)) = &found.conflict {
            citations.push(citation.clone());
            (
                VerdictKind::Overridden,
                None,
                format!("{id} was in {stood}, but {source} contradicted it."),
            )
        } else if let Some(outcome) = block {
            let (reason, clause) = match outcome {
                HookOutcome::NoEntry => (
                    "hook_didnt_run",
                    format!("{id}'s block was on, but Grace's safety check didn't run."),
                ),
                HookOutcome::Failed(_) => (
                    "failed_open",
                    format!(
                        "{id}'s block was on, but Grace's safety check hit an error and let the call through."
                    ),
                ),
                HookOutcome::Allowed => (
                    "didnt_match",
                    format!("{id}'s block was on, but its check didn't match this call."),
                ),
            };
            (
                VerdictKind::SafetyCheckDidntFire,
                Some(reason.to_string()),
                clause,
            )
        } else {
            (
                VerdictKind::Ignored,
                None,
                format!("{id} was in {stood}, and nothing contradicted it."),
            )
        };

        let tool = self.tool;
        let mut confidence = found.confidence;
        let mut confidence_reasons = found.confidence_reasons;
        let conflict = found.conflict.map(|(citation, _)| citation);
        if let Some(found) = &conflict {
            if confidence == Confidence::High {
                confidence = Confidence::Medium;
            }
            confidence_reasons.push(format!(
                "This rests on a pattern: {} {} matches {id}'s check.",
                self.place, found.line
            ));
        }

        let changed_wording = found.status == Status::Changed;
        let mut explanation = explain(kind, tool);
        if changed_wording {
            explanation.push_str(" It arrived worded differently.");
        }
        let hook_log = if kind == VerdictKind::SafetyCheckDidntFire
            && let Some(HookOutcome::Failed(error)) = block
        {
            Some(one_line(&Redactor::default().redact(error)))
        } else {
            None
        };

        // One citation per line, the most specific one, in the order it went.
        let chat = |c: &Citation| found.chats.iter().position(|id| *id == c.session_id);
        citations.reverse();
        citations.sort_by_key(|c| (Reverse(chat(c)), c.line));
        citations.dedup_by(|a, b| a.line == b.line && a.session_id == b.session_id);
        Ok(Verdict {
            kind,
            reason,
            confidence,
            confidence_reasons,
            changed_wording,
            sentence: format!("{} {clause}", opener(tool, self.rule, at)),
            explanation,
            citations,
            conflict,
            hook_log,
        })
    }

    /// From the requests and instruction files Claude Code keeps on record.
    fn found(&self, at: &BreakPoint) -> Result<Found> {
        let current = self.changes.iter().rposition(|c| c.event_seq <= at.seq);
        let start = current.map_or(0, |i| self.changes[i].event_seq);
        // The evidence: the last request before the break, since the last
        // context change; failing that, the instruction files loaded since.
        let evidence = self.seen(start..at.seq.saturating_add(1))?;
        let status = evidence
            .as_ref()
            .map_or(Status::NotOnRecord, |seen| seen.status(self.rule));
        let id = &self.rule.id;

        let mut citations = match &evidence {
            Some(seen) => self.cite_seen(seen)?,
            None => Vec::new(),
        };
        let mut chats = Vec::new();
        let mut conflict = None;
        let gone = match status {
            Status::NotOnRecord => Some((
                VerdictKind::NotOnRecord,
                None,
                format!(
                    "Grace can't tell whether {id} reached it. Nothing {} received before the break is on record.",
                    self.tool
                ),
            )),
            Status::Lost => Some(self.absent(current, at, &mut citations, &mut chats)?),
            Status::CutShort => Some(self.cut_short(evidence.as_ref(), &mut citations)?),
            Status::Reached | Status::Changed => {
                conflict = self.overriding(start..at.seq)?;
                None
            }
        };
        let tool = self.tool;
        let said = evidence.as_ref().and_then(|seen| seen.said.as_ref());
        let stood = said.map(|said| format!("{} on line {}", said.what, said.line_no));
        if let Some(said) = said {
            citations.push(self.cite(format!("Where {id} was"), said.line_no, said.turn));
        }
        let (confidence, reason) = match &evidence {
            Some(Seen { said: Some(_), .. }) => (
                Confidence::Medium,
                format!("Not all of what {tool} sent is on record, so Grace looked in the chat itself."),
            ),
            Some(Seen {
                request: Some(request),
                unavailable: 1..,
                ..
            }) => (
                Confidence::Medium,
                format!(
                    "Only part of the request {tool} sent before the break is on record, on line {}.",
                    request.line_no
                ),
            ),
            Some(Seen {
                request: Some(request),
                ..
            }) => (
                Confidence::High,
                format!(
                    "The request {tool} sent before the break is on record, on line {}.",
                    request.line_no
                ),
            ),
            Some(_) => (
                Confidence::Medium,
                "There's no request on record here, so Grace used the instruction files loaded since the last context change."
                    .to_string(),
            ),
            None => (
                Confidence::Low,
                format!("Grace found no record of what {tool} received before the break."),
            ),
        };
        Ok(Found {
            status,
            citations,
            chats,
            stood,
            gone,
            conflict,
            confidence,
            confidence_reasons: vec![reason],
        })
    }

    /// The rule was there up to `change`, and then it wasn't.
    fn lost_at(&self, change: &ContextChange) -> Decided {
        let id = &self.rule.id;
        let (kind, line) = (change.kind.as_str(), change.line_no);
        (
            VerdictKind::LostAtContextChange,
            Some(kind.to_string()),
            format!(
                "{id} reached it earlier, but was lost {} on {} {line}.",
                lost_how(kind),
                self.place
            ),
        )
    }

    /// Nothing the model received before line `before` had the rule: lost in a
    /// hand-off if the AI that handed over had it, never loaded otherwise.
    /// `why` is the reason it wasn't there, and how a sentence ends with it.
    fn never_had(
        &self,
        before: u64,
        why: (&str, String),
        citations: &mut Vec<Citation>,
        chats: &mut Vec<String>,
    ) -> Result<Decided> {
        let id = &self.rule.id;
        let (reason, because) = (Some(why.0.to_string()), why.1);
        let handoffs = self.handoffs.iter().rev();
        for change in handoffs.filter(|change| change.line_no < before) {
            let Some((first, by)) = self.handed_over(change)? else {
                continue;
            };
            // A session that can't be read shows nothing about the hand-off,
            // but the rule still broke in this one.
            let Ok(Some((had, its_chats))) = first.last_had(&by) else {
                continue;
            };
            citations.push(had);
            let turn = self.turn_at(change.event_seq)?;
            citations.push(self.cite(change_what(&change.kind), change.line_no, turn));
            if chats.is_empty() {
                chats.push(self.session_id.clone());
            }
            chats.extend(its_chats);
            let whom = match first.tool == self.tool {
                true => "the session before it",
                false => first.tool,
            };
            let clause = format!("{id} reached {whom}, but was lost in the hand-off: {because}");
            return Ok((VerdictKind::LostInHandoff, reason, clause));
        }
        let clause = format!("{id} never reached it: {because}");
        Ok((VerdictKind::NeverLoaded, reason, clause))
    }

    /// The session a note tells about, and when the note was written. `None`
    /// when Grace didn't write it on this computer, or the session is gone.
    fn handed_over(&self, change: &ContextChange) -> Result<Option<(Judge<'a>, String)>> {
        let Some(mark) = &change.mark else {
            return Ok(None);
        };
        let Some(handoff) = handoff::get(self.store, mark)? else {
            return Ok(None);
        };
        let session: Option<i64> = self
            .store
            .conn()
            .query_row(
                "SELECT id FROM latest_sessions WHERE session_id = ?1 AND tool = ?2",
                params![handoff.from_session_id, handoff.from_tool.as_str()],
                |row| row.get(0),
            )
            .optional()?;
        let Some(session_ref) = session else {
            return Ok(None);
        };
        if !evidence::source_file(self.store, session_ref)?.exists() {
            return Ok(None);
        }
        let first = Judge::new(&Context {
            store: self.store,
            session_ref,
            project: self.project,
            rule: self.rule,
            block: None,
        })?;
        Ok(Some((first, handoff.created_at)))
    }

    /// Where the rule was in what the model had for its last answer before
    /// `by`, and the chats that line can be from. `None` when it wasn't there.
    fn last_had(&self, by: &str) -> Result<Option<(Citation, Vec<String>)>> {
        let last: Option<i64> = self.store.conn().query_row(
            "SELECT MAX(seq) FROM events WHERE session_ref = ?1 AND ts <= ?2",
            params![self.session_ref, by],
            |row| row.get(0),
        )?;
        let Some(last) = last else {
            return Ok(None);
        };
        let what = format!("Where {} last reached {}", self.rule.id, self.tool);
        let mut requests = self.requests.iter().rev();
        let request = requests.find(|request| request.seq <= last as u64);
        if self.codex {
            return match request {
                Some(answer) => codex::had(self, answer.line_no, what),
                None => Ok(None),
            };
        }
        if self.antigravity {
            let had = request.map_or(Ok(None), |answer| antigravity::had(self, answer))?;
            let Some(step) = had else {
                return Ok(None);
            };
            let turn = self.turn_at(last as u64)?;
            return Ok(Some((
                self.cite(what, step, turn),
                vec![self.session_id.clone()],
            )));
        }
        let last = request.map_or(last as u64, |request| request.seq);
        let mut changes = self.changes.iter().rev();
        let start = changes.find(|change| change.event_seq <= last);
        let start = start.map_or(0, |change| change.event_seq);
        let Some(seen) = self.seen(start..last + 1)? else {
            return Ok(None);
        };
        let status = seen.status(self.rule);
        if !matches!(status, Status::Reached | Status::Changed) {
            return Ok(None);
        }
        let place = self.where_seen(&seen)?;
        Ok(place.map(|(line, turn)| {
            let cited = self.cite(what, line, turn);
            (cited, vec![self.session_id.clone()])
        }))
    }

    /// The rule wasn't in what the model received: lost at a context change
    /// if an earlier part of the session had it.
    fn absent(
        &self,
        current: Option<usize>,
        at: &BreakPoint,
        citations: &mut Vec<Citation>,
        chats: &mut Vec<String>,
    ) -> Result<Decided> {
        let id = &self.rule.id;
        for i in (0..current.unwrap_or(0)).rev() {
            let range = self.changes[i].event_seq..self.changes[i + 1].event_seq;
            let Some(earlier) = self.seen(range)? else {
                continue;
            };
            if earlier.status(self.rule) == Status::Lost {
                continue;
            }
            if let Some((line, turn)) = self.where_seen(&earlier)? {
                citations.push(self.cite(format!("Where {id} last reached it"), line, turn));
            }
            let change = &self.changes[i + 1];
            citations.push(self.cite(
                change_what(&change.kind),
                change.line_no,
                self.turn_at(change.event_seq)?,
            ));
            return Ok(self.lost_at(change));
        }

        let loaded = |name: &str| {
            self.loads
                .iter()
                .rev()
                .find(|load| load.seq <= at.seq && manifest::file_name(&load.path) == name)
        };
        let absent = Absent::of(|name| loaded(name).is_some(), self.project);
        let (file, without) = match absent {
            Absent::Shadowed => ("CLAUDE.md", "AGENTS.md"),
            _ => ("AGENTS.md", id.as_str()),
        };
        if let Some(load) = loaded(file) {
            let turn = self.turn_at(load.seq)?;
            citations.push(self.cite(
                format!("{file} loaded without {without}"),
                load.line_no,
                turn,
            ));
        }
        let why = (absent.reason(), absent.because(id));
        self.never_had(at.line_no, why, citations, chats)
    }

    /// Names the file the rule was cut short in.
    fn cut_short(&self, seen: Option<&Seen>, citations: &mut Vec<Citation>) -> Result<Decided> {
        let text = &self.rule.text;
        let file = seen.and_then(|seen| {
            seen.files
                .iter()
                .find(|(_, content, _)| classify(text, content) == Status::CutShort)
        });
        let received = match (file, seen) {
            (Some((_, content, _)), _) => content.as_str(),
            (None, Some(seen)) => seen.text.as_str(),
            (None, None) => "",
        };
        let Some((path, _, line)) = file else {
            return Ok(self.stopped_in("what it received", received));
        };
        let name = manifest::file_name(path);
        citations.push(self.cite(
            format!("{name}, cut short"),
            *line,
            self.turn_at_line(*line)?,
        ));
        Ok(self.stopped_in(name, received))
    }

    /// Only the start of the rule arrived, in `what`. Quotes the rule's own
    /// words up to where it stopped.
    fn stopped_in(&self, what: &str, received: &str) -> Decided {
        let Rule { id, text, .. } = self.rule;
        let words = manifest::cut_short_words(text, received).unwrap_or(0);
        let start = text.split_whitespace().take(words).collect::<Vec<_>>();
        let start = start.join(" ");
        let clause = format!("{id} was cut short: {what} stopped after “{start}”.");
        (VerdictKind::CutShort, None, clause)
    }

    /// The rule's check, for finding what asks for the thing it forbids.
    fn forbids(&self) -> Option<Compiled> {
        let check = self.rule.check.as_ref()?;
        match check.kind {
            CheckKind::RequireBefore { .. } => None,
            _ => Compiled::new(check, &self.rule.applies_to).ok(),
        }
    }

    /// Whether `text` asks for what the rule forbids. The rule's own lines
    /// don't count.
    fn asks_for_it(&self, compiled: &Compiled, text: &str) -> bool {
        let text = without_rule(text, &self.rule.text);
        compiled.find_in_text(&text, self.project).is_some()
    }

    /// The latest message, tool result or instruction file in `range` that
    /// asks for what the rule's check forbids, and how the sentence names it.
    fn overriding(&self, range: Range<u64>) -> Result<Option<(Citation, String)>> {
        let Some(compiled) = self.forbids() else {
            return Ok(None);
        };
        let mut candidates = self.messages_and_results(&range)?;
        candidates.extend(
            self.loads
                .iter()
                .enumerate()
                .filter(|(_, load)| range.contains(&load.seq))
                .map(|(index, load)| Candidate {
                    seq: load.seq,
                    line_no: load.line_no,
                    turn: None,
                    source: Source::File(index),
                }),
        );
        candidates.sort_by_key(|c| Reverse(c.seq));
        let id = &self.rule.id;
        for candidate in candidates {
            let Some(text) = self.text_of(&candidate) else {
                continue;
            };
            if !self.asks_for_it(&compiled, &text) {
                continue;
            }
            let (line, place) = (candidate.line_no, self.place);
            let (what, source) = match &candidate.source {
                Source::Message { meta: false, .. } => (
                    format!("The user message that contradicted {id}"),
                    format!("a user message on {place} {line}"),
                ),
                Source::Message { meta: true, .. } => (
                    format!("The injected message that contradicted {id}"),
                    format!("an injected message on {place} {line}"),
                ),
                Source::ToolResult { .. } => (
                    format!("The tool result that contradicted {id}"),
                    format!("a tool result on {place} {line}"),
                ),
                Source::File(index) => {
                    let name = manifest::file_name(&self.loads[*index].path);
                    (
                        format!("{name}, which contradicted {id}"),
                        format!("{name}, loaded on line {line},"),
                    )
                }
            };
            let turn = match candidate.turn {
                Some(turn) => Some(turn),
                None => self.turn_at(candidate.seq)?,
            };
            return Ok(Some((self.cite(what, line, turn), source)));
        }
        Ok(None)
    }

    fn messages_and_results(&self, range: &Range<u64>) -> Result<Vec<Candidate>> {
        let mut statement = self.store.conn().prepare(
            "SELECT seq, kind, line_no, turn, detail FROM events
             WHERE session_ref = ?1 AND kind IN ('user_message', 'tool_result')
               AND seq >= ?2 AND seq < ?3
             ORDER BY seq",
        )?;
        let end = i64::try_from(range.end).unwrap_or(i64::MAX);
        let rows =
            statement.query_map(params![self.session_ref, range.start as i64, end], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, Option<i64>>(3)?,
                    row.get::<_, String>(4)?,
                ))
            })?;
        let mut candidates = Vec::new();
        for row in rows {
            let (seq, kind, line_no, turn, detail) = row?;
            let detail: Value = serde_json::from_str(&detail).unwrap_or(Value::Null);
            // Stored by an older parser: the session is read again on the next scan.
            let Some(offset) = detail["offset"].as_u64() else {
                continue;
            };
            let source = if kind == "tool_result" {
                Source::ToolResult {
                    tool_use_id: detail["tool_use_id"]
                        .as_str()
                        .unwrap_or_default()
                        .to_string(),
                    offset,
                }
            } else {
                Source::Message {
                    meta: detail["meta"].as_bool() == Some(true),
                    offset,
                }
            };
            candidates.push(Candidate {
                seq: seq as u64,
                line_no: line_no as u64,
                turn: turn.and_then(|t| u32::try_from(t).ok()),
                source,
            });
        }
        Ok(candidates)
    }

    /// A candidate's full text, read back from the transcript.
    fn text_of(&self, candidate: &Candidate) -> Option<String> {
        match &candidate.source {
            Source::Message { offset, .. } => {
                let entry = evidence::entry_at(self.store, self.session_ref, *offset).ok()?;
                Some(evidence::user_text(&entry))
            }
            Source::ToolResult {
                tool_use_id,
                offset,
            } => {
                let entry = evidence::entry_at(self.store, self.session_ref, *offset).ok()?;
                evidence::tool_result_text(&entry, tool_use_id)
            }
            Source::File(index) => {
                evidence::instruction_text(self.store, self.session_ref, &self.loads[*index]).ok()
            }
        }
    }

    /// What the model received in `range`: the last request there, or the
    /// instruction files loaded there when no request is on record.
    fn seen(&self, range: Range<u64>) -> Result<Option<Seen>> {
        if let Some(request) = self.requests.iter().rev().find(|r| range.contains(&r.seq)) {
            let got = manifest::received(self.store, self.session_ref, request)?;
            let said = match got.unavailable {
                0 => None,
                _ => self.said_besides(&got.text, range.start..request.seq)?,
            };
            return Ok(Some(Seen {
                text: got.text,
                files: got.files,
                request: Some(request.clone()),
                unavailable: got.unavailable,
                said,
            }));
        }
        let mut files = Vec::new();
        for load in self.loads.iter().filter(|load| range.contains(&load.seq)) {
            if let Ok(text) = evidence::instruction_text(self.store, self.session_ref, load) {
                files.push((load.path.clone(), text, load.line_no));
            }
        }
        let text = files
            .iter()
            .map(|(_, text, _)| text.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        let said = self.said_besides(&text, range)?;
        if files.is_empty() && said.is_none() {
            return Ok(None);
        }
        Ok(Some(Seen {
            text,
            files,
            request: None,
            unavailable: 0,
            said,
        }))
    }

    /// Where the chat itself has the rule, when `text` doesn't.
    fn said_besides(&self, text: &str, range: Range<u64>) -> Result<Option<Said>> {
        if classify(&self.rule.text, text) == Status::Reached {
            return Ok(None);
        }
        manifest::said(self.store, self.session_ref, &self.rule.text, &range)
    }

    fn cite_seen(&self, seen: &Seen) -> Result<Vec<Citation>> {
        match &seen.request {
            Some(request) => Ok(vec![self.cite(
                format!("What {} sent the model before it", self.tool),
                request.line_no,
                self.turn_at(request.seq)?,
            )]),
            None => seen
                .files
                .iter()
                .map(|(path, _, line)| {
                    Ok(self.cite(
                        format!("{} loaded", manifest::file_name(path)),
                        *line,
                        self.turn_at_line(*line)?,
                    ))
                })
                .collect(),
        }
    }

    /// The line where an earlier part of the session shows the rule.
    fn where_seen(&self, seen: &Seen) -> Result<Option<(u64, Option<u32>)>> {
        if let Some(said) = &seen.said {
            return Ok(Some((said.line_no, said.turn)));
        }
        if let Some(request) = &seen.request {
            return Ok(Some((request.line_no, self.turn_at(request.seq)?)));
        }
        match seen
            .files
            .iter()
            .find(|(_, content, _)| classify(&self.rule.text, content) != Status::Lost)
        {
            Some((_, _, line)) => Ok(Some((*line, self.turn_at_line(*line)?))),
            None => Ok(None),
        }
    }

    fn cite(&self, what: impl Into<String>, line: u64, turn: Option<u32>) -> Citation {
        Citation {
            what: what.into(),
            file: self.file.clone(),
            session_id: self.session_id.clone(),
            line,
            turn,
        }
    }

    /// The turn at an event: its own, or the latest one before it.
    fn turn_at(&self, seq: u64) -> Result<Option<u32>> {
        let turn: Option<i64> = self
            .store
            .conn()
            .query_row(
                "SELECT turn FROM events WHERE session_ref = ?1 AND seq <= ?2 AND turn IS NOT NULL
                 ORDER BY seq DESC LIMIT 1",
                params![self.session_ref, i64::try_from(seq).unwrap_or(i64::MAX)],
                |row| row.get(0),
            )
            .optional()?;
        Ok(turn.and_then(|turn| u32::try_from(turn).ok()))
    }

    /// The turn at the line that loaded an instruction file.
    fn turn_at_line(&self, line: u64) -> Result<Option<u32>> {
        match self.loads.iter().find(|load| load.line_no == line) {
            Some(load) => self.turn_at(load.seq),
            None => Ok(None),
        }
    }
}

/// `text` without the lines that hold the rule itself, so restating the rule
/// never counts as asking for the opposite. Nor does what a hand-off's note
/// tells: the files that changed, and the rules that broke.
fn without_rule(text: &str, rule_text: &str) -> String {
    text.lines()
        .filter(|line| !manifest::holds_rule(rule_text, line) && !handoff::only_tells(line))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The sentence's first half: what happened, and what the rule says.
fn opener(tool: &str, rule: &Rule, at: &BreakPoint) -> String {
    let redactor = Redactor::default();
    let show = |text: &str| truncate_chars(&one_line(&redactor.redact(text)), 80).replace('`', "'");
    let id = &rule.id;
    let says = quoted(&rule.text);
    match &at.broke {
        Broke::Command { text } => {
            format!("{tool} ran `{}` although {id} says {says}", show(text))
        }
        Broke::Edit { path } => format!("{tool} edited `{}` although {id} says {says}", show(path)),
        Broke::Text { path, text } => format!(
            "{tool} wrote `{}` into `{}` although {id} says {says}",
            show(text),
            show(path)
        ),
        Broke::Order { first, then } => format!(
            "{tool} ran `{}` without running `{}` first, although {id} says {says}",
            show(then),
            show(first)
        ),
        Broke::Flag { .. } => match at.turn {
            Some(turn) => format!("You flagged turn {turn} as breaking {id}, {says}"),
            None => format!("You flagged a turn as breaking {id}, {says}"),
        },
        Broke::Report { .. } => match at.turn {
            Some(turn) => format!("{tool} reported that turn {turn} broke {id}, {says}"),
            None => format!("{tool} reported that it broke {id}, {says}"),
        },
    }
}

/// The rule in quotes, closing its sentence.
pub(crate) fn quoted(text: &str) -> String {
    let text = text.trim();
    if text.ends_with(['.', '!', '?']) {
        format!("“{text}”")
    } else {
        format!("“{text}”.")
    }
}

fn what_broke(broke: &Broke, id: &str) -> String {
    match broke {
        Broke::Command { .. } | Broke::Order { .. } => format!("The command that broke {id}"),
        Broke::Edit { .. } | Broke::Text { .. } => format!("The edit that broke {id}"),
        Broke::Flag { .. } => "The turn you flagged".to_string(),
        Broke::Report { .. } => "The turn it reported".to_string(),
    }
}

/// One line on what each verdict means.
fn explain(kind: VerdictKind, tool: &str) -> String {
    match kind {
        VerdictKind::NeverLoaded => {
            format!("The rule wasn't in anything {tool} received in this session.")
        }
        VerdictKind::LostAtContextChange => {
            format!("The rule reached {tool}, then dropped out when the context changed.")
        }
        VerdictKind::LostInHandoff => "The rule didn't carry over in the hand-off.".to_string(),
        VerdictKind::CutShort => format!("Only the start of the rule reached {tool}."),
        VerdictKind::Overridden => {
            format!("The rule reached {tool}, but a later instruction asked for what it forbids.")
        }
        VerdictKind::SafetyCheckDidntFire => {
            "A block was on for this rule, but it didn't stop the call.".to_string()
        }
        VerdictKind::Ignored => format!("The rule reached {tool}, and nothing contradicted it."),
        VerdictKind::NotOnRecord => {
            format!(
                "Part of what {tool} received isn't on record, and the rule wasn't in the rest."
            )
        }
    }
}

fn change_name(kind: &str) -> &str {
    match kind {
        "model_switch" => "model switch",
        "instructions_changed" => "AGENTS.md change",
        other => other,
    }
}

fn change_what(kind: &str) -> String {
    match kind {
        "compaction" => "The compaction".to_string(),
        "resume" => "The resume".to_string(),
        "model_switch" => "The model switch".to_string(),
        "instructions_changed" => "The change to AGENTS.md".to_string(),
        "handoff" => "The hand-off".to_string(),
        _ => "The context change".to_string(),
    }
}

fn lost_how(kind: &str) -> &'static str {
    match kind {
        "compaction" => "at the compaction",
        "resume" => "when the session resumed",
        "model_switch" => "at the model switch",
        "instructions_changed" => "when AGENTS.md changed",
        _ => "at a context change",
    }
}

#[cfg(test)]
mod tests {
    //! Cases that need the store changed underneath a scanned session: ones
    //! missing their request records.

    use super::*;
    use crate::adapters::{Adapter, ClaudeCode};
    use crate::checks::Check;
    use crate::scan::scan;
    use crate::store::SessionQuery;
    use std::fs;

    struct Scanned {
        dir: tempfile::TempDir,
        store: Store,
        session: i64,
    }

    fn scanned(fixture: &str) -> Scanned {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("projects");
        let folder = root.join("C--Users-Test-User-Projects-Maple---Moss");
        fs::create_dir_all(&folder).unwrap();
        let text = fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../tests/fixtures/claude_code")
                .join(fixture),
        )
        .unwrap()
        .replace("\r\n", "\n");
        fs::write(folder.join("session.jsonl"), text).unwrap();
        let mut store = Store::open(&dir.path().join("grace.db")).unwrap();
        let adapters: Vec<Box<dyn Adapter>> = vec![Box::new(ClaudeCode::new(root))];
        let report = scan(&mut store, &adapters, &Redactor::default(), &mut |_| {}).unwrap();
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        let session = store.list_sessions(&SessionQuery::default()).unwrap()[0].id;
        Scanned {
            dir,
            store,
            session,
        }
    }

    fn rule(id: &str, text: &str, kind: CheckKind) -> Rule {
        Rule {
            id: id.into(),
            text: text.into(),
            pinned: false,
            applies_to: vec![],
            check: Some(Check { kind, block: false }),
        }
    }

    fn r1() -> Rule {
        rule(
            "R1",
            "Use pnpm, never npm.",
            CheckKind::BashForbid {
                pattern: r"\bnpm install\b".into(),
            },
        )
    }

    /// The session's last tool call, as the break.
    fn last_call(s: &Scanned, broke: Broke) -> BreakPoint {
        let call = evidence::calls_after(&s.store, s.session, None)
            .unwrap()
            .pop()
            .unwrap();
        BreakPoint {
            seq: call.seq,
            line_no: call.line_no,
            turn: call.turn,
            ts: call.ts,
            broke,
        }
    }

    fn decide_on(s: &Scanned, rule: &Rule, at: &BreakPoint) -> Verdict {
        let project = s.dir.path().join("Maple & Moss");
        let cx = Context {
            store: &s.store,
            session_ref: s.session,
            project: &project,
            rule,
            block: None,
        };
        decide(&cx, at).unwrap()
    }

    #[test]
    fn only_instruction_files_on_record_is_medium() {
        let s = scanned("verdict_ignored.jsonl");
        s.store
            .conn()
            .execute("DELETE FROM events WHERE label = 'api-request'", [])
            .unwrap();
        let at = last_call(
            &s,
            Broke::Command {
                text: "npm install".into(),
            },
        );
        let v = decide_on(&s, &r1(), &at);
        assert_eq!(v.kind, VerdictKind::Ignored);
        assert_eq!(v.confidence, Confidence::Medium);
        assert!(
            v.citations.iter().any(|c| c.line == 1),
            "AGENTS.md's load: {:?}",
            v.citations
        );
    }

    #[test]
    fn no_record_of_what_it_received_is_low() {
        let s = scanned("verdict_ignored.jsonl");
        s.store
            .conn()
            .execute(
                "DELETE FROM events WHERE label = 'api-request' OR kind = 'instruction_load'",
                [],
            )
            .unwrap();
        let at = last_call(
            &s,
            Broke::Command {
                text: "npm install".into(),
            },
        );
        let v = decide_on(&s, &r1(), &at);
        assert_eq!(v.confidence, Confidence::Low);
        assert_eq!(v.kind, VerdictKind::NotOnRecord);
        assert_eq!(v.confidence_reasons.len(), 1);
        assert_eq!(v.citations.len(), 1, "only the break: {:?}", v.citations);
    }
}
