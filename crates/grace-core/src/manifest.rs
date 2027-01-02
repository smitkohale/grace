//! The delivery check ("Manifest", spec §8.2). With no AI, it checks that every
//! rule reached the model after each context change: at session start, after
//! every compaction, on resume, on a model switch and when AGENTS.md changed.
//! For each change it takes the first request sent afterwards (plus the
//! instruction files loaded since), or for Codex everything the model had been
//! given before its first answer, and classifies each rule:
//! - `reached`: the rule's text is there (whitespace and markdown ignored);
//! - `cut_short`: only its beginning is there;
//! - `changed`: something close but different is there;
//! - `lost`: it isn't there;
//! - `not_on_record`: it isn't there, but some of what the model was given
//!   isn't on record.
//!
//! Antigravity keeps only its last request (`antigravity`).

pub(crate) mod antigravity;

use crate::adapters::codex::agents_md::{self, AgentsMd};
use crate::adapters::codex::context::{self, Missing};
use crate::evidence::{self, InstructionLoad, RequestRef};
use crate::keep::{Keep, Rule};
use crate::store::{ProjectRow, SessionQuery, SessionRow, Store};
use crate::{BoundaryKind, ToolId, timefmt};
use anyhow::{Result, bail};
use regex::Regex;
use rusqlite::params;
use serde::Serialize;
use serde_json::Value;
use std::cell::OnceCell;
use std::collections::{BTreeSet, HashMap};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

/// How close a line must be to a rule to count as `changed` (0 to 1).
const CHANGED_SIMILARITY: f64 = 0.75;

static LINE_PREFIX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?:[-*+]|[0-9]+[.)])?\s*(?:\[r[0-9]+\]\s*)?").unwrap());

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Reached,
    CutShort,
    Changed,
    Lost,
    /// Part of what the model received isn't on record, and the rule wasn't
    /// in the rest.
    NotOnRecord,
}

impl Status {
    pub fn as_str(self) -> &'static str {
        match self {
            Status::Reached => "reached",
            Status::CutShort => "cut_short",
            Status::Changed => "changed",
            Status::Lost => "lost",
            Status::NotOnRecord => "not_on_record",
        }
    }

    fn parse(text: &str) -> Option<Status> {
        [
            Status::Reached,
            Status::CutShort,
            Status::Changed,
            Status::Lost,
            Status::NotOnRecord,
        ]
        .into_iter()
        .find(|status| status.as_str() == text)
    }
}

/// Why a rule never was in what an AI had, by the files it loaded. Codex can
/// have reasons of its own (`agents_md::Why`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Absent {
    /// AGENTS.md loaded, and Grace's block there doesn't have it.
    NotSynced,
    /// Claude Code loads AGENTS.md only without a CLAUDE.md, or when that one
    /// imports it.
    Shadowed,
    NotLoaded,
}

impl Absent {
    /// `loaded` says whether the AI loaded a file with this name.
    pub fn of(loaded: impl Fn(&str) -> bool, project: &Path) -> Absent {
        if loaded("AGENTS.md") {
            Absent::NotSynced
        } else if loaded("CLAUDE.md") && project.join("AGENTS.md").exists() {
            Absent::Shadowed
        } else {
            Absent::NotLoaded
        }
    }

    pub fn reason(self) -> &'static str {
        match self {
            Absent::NotSynced => "agents_not_synced",
            Absent::Shadowed => "shadowing",
            Absent::NotLoaded => "file_not_loaded",
        }
    }

    pub fn because(self, id: &str) -> String {
        match self {
            Absent::NotSynced => {
                format!("AGENTS.md loaded, but Grace's block there didn't have {id}.")
            }
            Absent::Shadowed => format!("CLAUDE.md loaded without AGENTS.md, where {id} is kept."),
            Absent::NotLoaded => format!("AGENTS.md, where {id} is kept, wasn't loaded."),
        }
    }
}

/// One rule at one context change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Delivery {
    pub rule_id: String,
    /// The rule's words when it was checked.
    pub rule_text: String,
    pub pinned: bool,
    pub status: Status,
    /// The transcript line that shows it: the request checked.
    pub line_no: u64,
}

/// One context change and what reached the model after it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Check {
    pub boundary_idx: i64,
    /// A `BoundaryKind`, such as `session_start` or `compaction`.
    pub kind: String,
    pub line_no: u64,
    /// The first request after the change; `None` when none was sent yet. For
    /// Codex, the model's first answer.
    pub request_line: Option<u64>,
    /// Instruction files loaded after the change, by file name.
    pub files_loaded: Vec<String>,
    pub deliveries: Vec<Delivery>,
    /// Why part of what the model received isn't on record, when a rule
    /// wasn't in the rest.
    pub missing: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Manifest {
    pub session_ref: i64,
    pub checks: Vec<Check>,
    /// What keeps AGENTS.md, or a rule in it, from loading, and what to do
    /// about it. Claude Code reads AGENTS.md only without a CLAUDE.md; Codex
    /// has reasons of its own (`agents_md::Why`).
    pub shadowing: Option<String>,
}

impl Manifest {
    /// Pinned rules lost at the latest context change that was checked.
    pub fn pinned_lost(&self) -> Vec<&Delivery> {
        self.checks
            .iter()
            .rev()
            .find(|check| check.request_line.is_some())
            .map(|check| {
                check
                    .deliveries
                    .iter()
                    .filter(|d| d.pinned && d.status == Status::Lost)
                    .collect()
            })
            .unwrap_or_default()
    }
}

/// Lowercase, without markdown marks, with whitespace collapsed.
fn normalize(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .filter(|c| !matches!(c, '*' | '_' | '`' | '#' | '>'))
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// One received line, normalized, without its list marker or rule ID.
fn normalize_line(line: &str) -> String {
    let line = normalize(line);
    LINE_PREFIX.replace(&line, "").trim().to_string()
}

/// How a rule's text shows up in what the model received.
pub fn classify(rule_text: &str, received: &str) -> Status {
    Cleaned::new(received).classify(rule_text)
}

/// What the model received, cleaned up once to look for many rules.
pub(crate) struct Cleaned<'a> {
    received: &'a str,
    whole: String,
    /// Its lines, for the rules that aren't there word for word.
    lines: OnceCell<Vec<String>>,
}

impl<'a> Cleaned<'a> {
    pub fn new(received: &'a str) -> Self {
        Cleaned {
            received,
            whole: normalize(received),
            lines: OnceCell::new(),
        }
    }

    pub fn classify(&self, rule_text: &str) -> Status {
        let rule = normalize_line(rule_text);
        if rule.is_empty() {
            return Status::Lost;
        }
        if self.whole.contains(&rule) {
            return Status::Reached;
        }
        let lines = self.lines.get_or_init(|| received_lines(self.received));
        if cut_short_in(&rule, lines).is_some() {
            return Status::CutShort;
        }
        if lines.iter().any(|line| is_close(line, &rule)) {
            return Status::Changed;
        }
        Status::Lost
    }
}

/// Whether a line is close enough to a rule to be a changed copy of it.
/// Comparing letter by letter is slow, and each letter one of them has more of
/// takes an edit, so counting letters rules out nearly every line first.
fn is_close(line: &str, rule: &str) -> bool {
    let (a, b) = (letters(line), letters(rule));
    let longer = a.iter().sum::<u32>().max(b.iter().sum());
    let more = |a: &[u32; 32], b: &[u32; 32]| -> u32 {
        a.iter().zip(b).map(|(a, b)| a.saturating_sub(*b)).sum()
    };
    let fewest_edits = more(&a, &b).max(more(&b, &a));
    1.0 - f64::from(fewest_edits) / f64::from(longer) >= CHANGED_SIMILARITY
        && strsim::normalized_levenshtein(line, rule) >= CHANGED_SIMILARITY
}

/// How many of each letter a line has. Letters that share a slot only make the
/// count of edits smaller, never larger.
fn letters(line: &str) -> [u32; 32] {
    let mut counts = [0; 32];
    for letter in line.chars() {
        counts[letter as usize % 32] += 1;
    }
    counts
}

/// Whether `text` holds the rule's words (whitespace, markdown and list
/// markers ignored): `classify`'s `Reached`, without the slower tests.
pub(crate) fn holds_rule(rule_text: &str, text: &str) -> bool {
    let rule = normalize_line(rule_text);
    !rule.is_empty() && normalize(text).contains(&rule)
}

/// When only the start of a rule arrived: how many of its words did.
pub(crate) fn cut_short_words(rule_text: &str, received: &str) -> Option<usize> {
    cut_short_in(&normalize_line(rule_text), &received_lines(received))
}

fn received_lines(received: &str) -> Vec<String> {
    received
        .lines()
        .map(normalize_line)
        .filter(|line| !line.is_empty())
        .collect()
}

/// Cut short: a line ends with the rule's first words, at least half of them
/// (and at least 3).
fn cut_short_in(rule: &str, lines: &[String]) -> Option<usize> {
    let words: Vec<&str> = rule.split(' ').collect();
    let shortest = words.len().div_ceil(2).max(3);
    (shortest..words.len()).rev().find(|&count| {
        let start = words[..count].join(" ");
        lines.iter().any(|line| line.ends_with(&start))
    })
}

pub(crate) fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// A context change as the scan stored it. Events from `event_seq` on belong
/// to what came after it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ContextChange {
    pub idx: i64,
    /// A `BoundaryKind`, such as `session_start` or `compaction`.
    pub kind: String,
    pub event_seq: u64,
    pub line_no: u64,
    /// When it happened, as the transcript has it.
    pub at: Option<String>,
    /// A hand-off's own.
    pub mark: Option<String>,
}

impl ContextChange {
    /// Whether what the AI had before is gone, or sent again. A hand-off only
    /// adds a note to it.
    pub fn starts_over(&self) -> bool {
        self.kind != BoundaryKind::Handoff.as_str()
    }
}

pub(crate) fn context_changes(store: &Store, session_ref: i64) -> Result<Vec<ContextChange>> {
    let mut statement = store.conn().prepare(
        "SELECT idx, kind, event_seq, line_no, ts, json_extract(detail, '$.mark')
         FROM boundaries WHERE session_ref = ?1 ORDER BY idx",
    )?;
    let rows = statement.query_map([session_ref], |row| {
        Ok(ContextChange {
            idx: row.get(0)?,
            kind: row.get(1)?,
            event_seq: row.get::<_, i64>(2)? as u64,
            line_no: row.get::<_, i64>(3)? as u64,
            at: row.get(4)?,
            mark: row.get(5)?,
        })
    })?;
    Ok(rows.collect::<std::result::Result<_, _>>()?)
}

/// What the model received with one request: the request's messages, plus the
/// instruction files loaded since the last context change before it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Received {
    /// Everything joined, as `classify` reads it.
    pub text: String,
    /// The instruction files among it: path, content, and the line that
    /// loaded it.
    pub files: Vec<(String, String, u64)>,
    /// Messages of the request the transcript keeps no copy of.
    pub unavailable: usize,
    pub request_line: u64,
}

pub fn received(store: &Store, session_ref: i64, request: &RequestRef) -> Result<Received> {
    let start = context_changes(store, session_ref)?
        .iter()
        .rev()
        .find(|change| change.event_seq <= request.seq && change.starts_over())
        .map_or(0, |change| change.event_seq);
    let loads = evidence::instruction_loads(store, session_ref)?;
    let window: Vec<&InstructionLoad> = loads
        .iter()
        .filter(|load| load.seq >= start && load.seq < request.seq)
        .collect();
    received_with(store, session_ref, request, &window)
}

fn received_with(
    store: &Store,
    session_ref: i64,
    request: &RequestRef,
    loads: &[&InstructionLoad],
) -> Result<Received> {
    let messages = evidence::request_messages(store, session_ref, &request.id)?;
    let mut parts: Vec<String> = messages
        .messages
        .into_iter()
        .map(|message| message.text)
        .collect();
    let mut files = Vec::new();
    for load in loads {
        if let Ok(text) = evidence::instruction_text(store, session_ref, load) {
            parts.push(text.clone());
            files.push((load.path.clone(), text, load.line_no));
        }
    }
    Ok(Received {
        text: parts.join("\n"),
        files,
        unavailable: messages.unavailable,
        request_line: request.line_no,
    })
}

/// Where a rule stands in the chat itself.
pub(crate) struct Said {
    /// As it stood there, or in changed words.
    pub status: Status,
    /// Such as "a user message".
    pub what: &'static str,
    pub line_no: u64,
    pub turn: Option<u32>,
}

/// The latest place in the chat's own messages, results and summaries among
/// these events that has the rule: typed, read from a file or repeated. For
/// when what Claude Code sent isn't all on record.
pub(crate) fn said(
    store: &Store,
    session_ref: i64,
    rule_text: &str,
    range: &Range<u64>,
) -> Result<Option<Said>> {
    let mut statement = store.conn().prepare_cached(
        "SELECT kind, line_no, turn, detail FROM events
         WHERE session_ref = ?1 AND seq >= ?2 AND seq < ?3
           AND (kind IN ('user_message', 'tool_result')
                OR (kind = 'compaction' AND label = 'user/compact_summary'))
         ORDER BY seq DESC",
    )?;
    let end = i64::try_from(range.end).unwrap_or(i64::MAX);
    let mut rows = statement.query(params![session_ref, range.start as i64, end])?;
    while let Some(row) = rows.next()? {
        let (kind, detail): (String, String) = (row.get(0)?, row.get(3)?);
        let line_no = row.get::<_, i64>(1)? as u64;
        let detail: Value = serde_json::from_str(&detail).unwrap_or(Value::Null);
        let entry = match detail["offset"].as_u64() {
            Some(offset) => evidence::entry_at(store, session_ref, offset),
            None => evidence::entry_on(store, session_ref, line_no),
        };
        // A line that can't be read shows nothing.
        let Ok(entry) = entry else {
            continue;
        };
        let (text, what) = match kind.as_str() {
            "tool_result" => {
                let id = detail["tool_use_id"].as_str().unwrap_or_default();
                let text = evidence::tool_result_text(&entry, id).unwrap_or_default();
                (text, "a tool result")
            }
            "compaction" => (evidence::user_text(&entry), "the chat's summary"),
            _ if detail["meta"] == true => (evidence::user_text(&entry), "an injected message"),
            _ => (evidence::user_text(&entry), "a user message"),
        };
        let status = classify(rule_text, &text);
        if matches!(status, Status::Reached | Status::Changed) {
            let turn: Option<i64> = row.get(2)?;
            return Ok(Some(Said {
                status,
                what,
                line_no,
                turn: turn.and_then(|turn| u32::try_from(turn).ok()),
            }));
        }
    }
    Ok(None)
}

/// What became of each rule, and why some of what the model was given isn't on
/// record. Then a rule counts only when it's there: nobody knows about the
/// others.
type Outcome = (Vec<Status>, Option<Missing>);

/// The rules in what Codex's model had been given before each of these lines.
fn given_statuses(
    store: &Store,
    session_ref: i64,
    rules: &[Rule],
    lines: &BTreeSet<u64>,
) -> Result<HashMap<u64, Outcome>> {
    let mut found = HashMap::new();
    context::given_before(store, session_ref, lines, &mut |line_no, given| {
        let text = given.text();
        let received = Cleaned::new(&text);
        let status = |rule: &Rule| match (received.classify(&rule.text), given.missing) {
            (Status::Reached, _) => Status::Reached,
            (_, Some(_)) => Status::NotOnRecord,
            (status, None) => status,
        };
        found.insert(line_no, (rules.iter().map(status).collect(), given.missing));
    })?;
    Ok(found)
}

/// Checks a session's context changes against the project's rules.
/// `project` is the project folder, used to notice a shadowed AGENTS.md.
///
/// Transcripts only grow, so a result already saved is used again: a rule that
/// arrived has arrived. One that didn't is looked up again until the check
/// was made after the next context change, because Claude Code can write a
/// message's copy after the request that used it. Codex writes everything
/// down before the model answers, so there only what isn't on record is looked
/// up again: the chat it continues can turn up.
pub fn check_session(
    store: &Store,
    session_ref: i64,
    rules: &[Rule],
    project: Option<&Path>,
) -> Result<Manifest> {
    if evidence::tool_of(store, session_ref)? == Some(ToolId::Antigravity) {
        return antigravity::check_session(store, session_ref, rules, project);
    }
    let codex = evidence::is_codex(store, session_ref)?;
    let loads = evidence::instruction_loads(store, session_ref)?;
    let checks = check_changes(store, session_ref, rules, codex, &loads, None)?;

    let loaded: Vec<&str> = loads.iter().map(|load| file_name(&load.path)).collect();
    let shadowing = match project {
        Some(project) if codex => {
            let file = evidence::source_file(store, session_ref)?;
            let loaded = loads.last().is_some_and(|load| !load.removed);
            kept_out(&checks, agents_md::home_of(&file), project, loaded)
        }
        Some(project)
            if loaded.contains(&"CLAUDE.md")
                && !loaded.contains(&"AGENTS.md")
                && project.join("AGENTS.md").exists() =>
        {
            Some(
                "Claude Code loaded CLAUDE.md, so it skipped AGENTS.md, where Grace keeps your rules. Add a line with `@AGENTS.md` to CLAUDE.md so both load."
                    .to_string(),
            )
        }
        _ => None,
    };
    Ok(Manifest {
        session_ref,
        checks,
        shadowing,
    })
}

/// One of a session's context changes, checked as [`check_session`] does.
pub(crate) fn check_change(
    store: &Store,
    session_ref: i64,
    rules: &[Rule],
    boundary_idx: i64,
) -> Result<Option<Check>> {
    if evidence::tool_of(store, session_ref)? == Some(ToolId::Antigravity) {
        let only = Some(boundary_idx);
        return Ok(antigravity::check_changes(store, session_ref, rules, only)?.pop());
    }
    let codex = evidence::is_codex(store, session_ref)?;
    let loads = evidence::instruction_loads(store, session_ref)?;
    let only = Some(boundary_idx);
    Ok(check_changes(store, session_ref, rules, codex, &loads, only)?.pop())
}

/// The session's context changes, or only this one.
fn check_changes(
    store: &Store,
    session_ref: i64,
    rules: &[Rule],
    codex: bool,
    loads: &[InstructionLoad],
    only: Option<i64>,
) -> Result<Vec<Check>> {
    let changes = context_changes(store, session_ref)?;
    let requests = evidence::requests(store, session_ref)?;
    let saved = saved(store, session_ref)?;

    // The first request after each change, and the rules settled for it.
    let mut firsts = Vec::new();
    for (i, change) in changes.iter().enumerate() {
        if only.is_some_and(|only| only != change.idx) {
            continue;
        }
        let next = changes.get(i + 1);
        let until = next.map_or(u64::MAX, |next| next.line_no);
        let request = requests
            .iter()
            .find(|r| r.line_no > change.line_no && r.line_no < until);
        let known = |rule: &Rule| {
            let line_no = request?.line_no;
            let next_at = next.and_then(|next| next.at.as_deref());
            saved
                .iter()
                .find(|saved| {
                    saved.boundary_idx == change.idx
                        && saved.delivery.line_no == line_no
                        && saved.delivery.rule_id == rule.id
                        && saved.delivery.rule_text == rule.text
                })
                .filter(|saved| match saved.delivery.status {
                    Status::Reached => true,
                    Status::NotOnRecord => false,
                    _ => codex || next_at.is_some_and(|next| saved.checked_at.as_str() > next),
                })
                .map(|saved| saved.delivery.status)
        };
        let known: Vec<Option<Status>> = rules.iter().map(known).collect();
        // What was loaded since the AI last started over is still there.
        let mut before = changes[..=i].iter();
        let since = before.rfind(|change| change.starts_over());
        let since = since.map_or((0, 0), |change| (change.line_no, change.event_seq));
        firsts.push((change, since, request, until, known));
    }
    let unsettled = firsts.iter().filter(|(.., known)| known.contains(&None));
    let unsettled: BTreeSet<u64> = unsettled
        .filter_map(|(_, _, request, ..)| request.map(|r| r.line_no))
        .collect();
    let mut given = match codex {
        true => given_statuses(store, session_ref, rules, &unsettled)?,
        false => HashMap::new(),
    };

    let mut checks = Vec::new();
    for (change, (since, since_seq), request, until, known) in firsts {
        let until = request.map_or(until, |r| r.line_no);
        let window: Vec<&InstructionLoad> = loads
            .iter()
            .filter(|load| load.line_no >= since && load.line_no < until)
            .collect();
        let mut files_loaded: Vec<String> = Vec::new();
        for load in window.iter().filter(|load| !load.removed) {
            let name = file_name(&load.path).to_string();
            if !files_loaded.contains(&name) {
                files_loaded.push(name);
            }
        }
        let mut deliveries = Vec::new();
        let mut missing = None;
        if let Some(request) = request {
            let found = match given.remove(&request.line_no) {
                Some((found, why)) => {
                    missing = why;
                    found
                }
                None if known.contains(&None) => {
                    let got = received_with(store, session_ref, request, &window)?;
                    let received = Cleaned::new(&got.text);
                    let mut found = Vec::new();
                    for rule in rules {
                        let mut status = received.classify(&rule.text);
                        if status != Status::Reached && got.unavailable > 0 {
                            let range = since_seq..request.seq;
                            let said = said(store, session_ref, &rule.text, &range)?;
                            status = said.map_or(status, |said| said.status);
                        }
                        found.push(status);
                    }
                    found
                }
                None => Vec::new(),
            };
            for (i, (rule, known)) in rules.iter().zip(known).enumerate() {
                deliveries.push(Delivery {
                    rule_id: rule.id.clone(),
                    rule_text: rule.text.clone(),
                    pinned: rule.pinned,
                    status: known.unwrap_or_else(|| found[i]),
                    line_no: request.line_no,
                });
            }
        }
        let unknown = deliveries.iter().any(|d| d.status == Status::NotOnRecord);
        checks.push(Check {
            boundary_idx: change.idx,
            kind: change.kind.clone(),
            line_no: change.line_no,
            request_line: request.map(|r| r.line_no),
            files_loaded,
            deliveries,
            missing: missing.filter(|_| unknown).map(|m| m.why().to_string()),
        });
    }
    Ok(checks)
}

/// What keeps a rule in the project's files from reaching Codex, when one
/// didn't arrive last time, and what to do about it.
fn kept_out(
    checks: &[Check],
    codex_home: Option<&Path>,
    project: &Path,
    loaded: bool,
) -> Option<String> {
    let last = checks.iter().rfind(|check| check.request_line.is_some())?;
    let mut absent = last
        .deliveries
        .iter()
        .filter(|d| !matches!(d.status, Status::Reached | Status::NotOnRecord))
        .peekable();
    absent.peek()?;
    let files = AgentsMd::find(codex_home, project, None);
    absent.find_map(|delivery| {
        let why = files.why_not(&delivery.rule_text, loaded)?;
        why.advice(&delivery.rule_id)
    })
}

/// A project's latest session, checked against its rules.
#[derive(Debug, Clone)]
pub struct LatestCheck {
    pub project: ProjectRow,
    pub tool: ToolId,
    pub rules: Vec<Rule>,
    pub manifest: Manifest,
}

/// How far back a chat can still be one of today's, wherever the person is:
/// the longest day has 25 hours.
const TODAY_MS: i64 = 25 * 3_600_000;

/// Checks the latest session of each project with rules, and every other one
/// active in the last day, and saves the results, so Home and the tray can say
/// whether the rules arrived. Returns the latest ones. A project whose rules
/// or transcript can't be read is left out: its own page has the message. One
/// without rules any more has its old results removed.
pub fn check_latest(store: &Store) -> Result<Vec<LatestCheck>> {
    let mut checks = Vec::new();
    let since = timefmt::format_rfc3339_ms(timefmt::now_ms() - TODAY_MS);
    for project in store.list_projects()? {
        let folder = PathBuf::from(&project.path);
        let loaded = Keep::load(&folder).and_then(|keep| keep.map(|keep| keep.rules()).transpose());
        let Ok(rules) = loaded else {
            continue;
        };
        let rules = rules.unwrap_or_default();
        if rules.is_empty() {
            forget(store, project.id)?;
            continue;
        }
        let Some(session) = latest_session(store, &project.path)? else {
            continue;
        };
        if project.last_active_at.as_deref() >= Some(since.as_str()) {
            for (other, active) in active_since(store, project.id, &since)? {
                if other == session.id || is_settled(store, other, &active, &rules)? {
                    continue;
                }
                // Without a result, Home makes no promise about it.
                if let Ok(manifest) = check_session(store, other, &rules, Some(&folder)) {
                    save(store, &manifest)?;
                }
            }
        }
        let Ok(manifest) = check_session(store, session.id, &rules, Some(&folder)) else {
            continue;
        };
        save(store, &manifest)?;
        checks.push(LatestCheck {
            project,
            tool: session.tool,
            rules,
            manifest,
        });
    }
    Ok(checks)
}

/// The project's sessions active since then, with when they last were. Not
/// the web chats, which get no rules.
fn active_since(store: &Store, project_id: i64, since: &str) -> Result<Vec<(i64, String)>> {
    let mut statement = store.conn().prepare_cached(
        "SELECT id, tool, last_active_at FROM sessions
         WHERE project_id = ?1 AND last_active_at >= ?2 ORDER BY id",
    )?;
    let rows = statement.query_map(params![project_id, since], |row| {
        Ok((row.get(0)?, row.get::<_, String>(1)?, row.get(2)?))
    })?;
    let mut active = Vec::new();
    for row in rows {
        let (id, tool, last) = row?;
        if ToolId::parse(&tool).is_some_and(|tool| !tool.is_web()) {
            active.push((id, last));
        }
    }
    Ok(active)
}

/// Whether a session's saved results still hold: nothing came after them, and
/// they're for these rules. An AI can write a line down a little late.
fn is_settled(store: &Store, session_ref: i64, active: &str, rules: &[Rule]) -> Result<bool> {
    const LATE_MS: i64 = 10 * 60_000;
    let saved = saved(store, session_ref)?;
    let Some(last) = saved.last().map(|one| one.boundary_idx) else {
        return Ok(false);
    };
    let ms = |text: &str| timefmt::parse_rfc3339_ms(text);
    let after = |one: &Saved| {
        ms(&one.checked_at)
            .zip(ms(active))
            .is_some_and(|(checked, active)| checked - active > LATE_MS)
    };
    let held: Vec<&Delivery> = saved
        .iter()
        .filter(|one| one.boundary_idx == last)
        .map(|one| &one.delivery)
        .collect();
    let same = |rule: &Rule| {
        held.iter().any(|one| {
            (&one.rule_id, &one.rule_text, one.pinned) == (&rule.id, &rule.text, rule.pinned)
        })
    };
    Ok(saved
        .iter()
        .all(|one| after(one) && one.delivery.status != Status::NotOnRecord)
        && held.len() == rules.len()
        && rules.iter().all(same))
}

/// The project's latest session with an AI that gets its rules. A web chat
/// saved after it doesn't change whether they arrived.
pub fn latest_session(store: &Store, project: &str) -> Result<Option<SessionRow>> {
    let mut latest: Option<SessionRow> = None;
    for &tool in ToolId::ALL.iter().filter(|tool| !tool.is_web()) {
        let found = store.list_sessions(&SessionQuery {
            project: Some(project.to_string()),
            tool: Some(tool),
            limit: 1,
            ..SessionQuery::default()
        })?;
        let newer = |found: &SessionRow| {
            let known = latest.as_ref().map(|known| &known.last_active_at);
            known.is_none_or(|known| found.last_active_at > *known)
        };
        if let Some(found) = found.into_iter().next().filter(newer) {
            latest = Some(found);
        }
    }
    Ok(latest)
}

/// Removes what was saved for a project's sessions.
fn forget(store: &Store, project_id: i64) -> Result<()> {
    store.conn().execute(
        "DELETE FROM rule_deliveries
         WHERE session_ref IN (SELECT id FROM sessions WHERE project_id = ?1)",
        [project_id],
    )?;
    Ok(())
}

/// Saves the results, replacing earlier ones for the session.
pub fn save(store: &Store, manifest: &Manifest) -> Result<()> {
    let tx = store.conn().unchecked_transaction()?;
    let now = timefmt::now_rfc3339();
    tx.execute(
        "DELETE FROM rule_deliveries WHERE session_ref = ?1",
        [manifest.session_ref],
    )?;
    let mut insert = tx.prepare(
        "INSERT INTO rule_deliveries (session_ref, boundary_idx, rule_id, rule_text, status, line_no, pinned, checked_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
    )?;
    for check in &manifest.checks {
        for d in &check.deliveries {
            insert.execute(params![
                manifest.session_ref,
                check.boundary_idx,
                d.rule_id,
                d.rule_text,
                d.status.as_str(),
                d.line_no as i64,
                d.pinned,
                now,
            ])?;
        }
    }
    drop(insert);
    tx.commit()?;
    Ok(())
}

/// A saved result, and when it was checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Saved {
    pub boundary_idx: i64,
    pub delivery: Delivery,
    pub checked_at: String,
}

/// The saved results for a session, in the order of its context changes.
pub fn saved(store: &Store, session_ref: i64) -> Result<Vec<Saved>> {
    let mut statement = store.conn().prepare_cached(
        "SELECT boundary_idx, rule_id, rule_text, pinned, status, line_no, checked_at
         FROM rule_deliveries WHERE session_ref = ?1 ORDER BY boundary_idx, rule_id",
    )?;
    let mut rows = statement.query([session_ref])?;
    let mut saved = Vec::new();
    while let Some(row) = rows.next()? {
        let status: String = row.get(4)?;
        let Some(status) = Status::parse(&status) else {
            bail!("unknown delivery status {status:?} in the database");
        };
        saved.push(Saved {
            boundary_idx: row.get(0)?,
            delivery: Delivery {
                rule_id: row.get(1)?,
                rule_text: row.get(2)?,
                pinned: row.get(3)?,
                status,
                line_no: row.get::<_, i64>(5)? as u64,
            },
            checked_at: row.get(6)?,
        });
    }
    Ok(saved)
}

#[cfg(test)]
mod tests {
    use super::*;

    const R1: &str = "Use pnpm, never npm.";

    #[test]
    fn reached_ignores_whitespace_markdown_and_ids() {
        assert_eq!(
            classify(R1, "## Project rules\n- [R1] Use pnpm, never npm.\n"),
            Status::Reached
        );
        assert_eq!(
            classify(
                "Run `pnpm test` before **every** commit.",
                "- Run pnpm test before every\n  commit."
            ),
            Status::Reached
        );
    }

    #[test]
    fn cut_short_when_only_the_start_arrived() {
        let rule = "Never edit files in the migrations folder without asking first.";
        assert_eq!(
            classify(rule, "- [R2] Never edit files in the migrations"),
            Status::CutShort
        );
    }

    #[test]
    fn changed_when_something_close_arrived() {
        assert_eq!(
            classify(R1, "- [R1] Use yarn, never npm.\n- [R2] Other."),
            Status::Changed
        );
    }

    #[test]
    fn close_means_a_quarter_of_the_longer_line_or_less_differs() {
        let rule = "Use pnpm now";
        for (line, status) in [
            ("Use the pnpm now", Status::Changed), // 4 of 16 letters
            ("Use thee pnpm now", Status::Lost),   // 5 of 17
            ("Use nmpp now", Status::Changed),     // same letters, 2 edits
            ("Usp pnem now", Status::Changed),     // 2 of 12
            ("won mpnp esU", Status::Lost),        // same letters, other order
            ("Use pnp", Status::Lost),             // 5 of 12 missing
        ] {
            assert_eq!(classify(rule, line), status, "{line}");
        }
    }

    #[test]
    fn lost_when_nothing_like_it_arrived() {
        assert_eq!(
            classify(R1, "You are Claude Code.\n- [R2] Never edit migrations/."),
            Status::Lost
        );
        assert_eq!(classify(R1, ""), Status::Lost);
    }
}
