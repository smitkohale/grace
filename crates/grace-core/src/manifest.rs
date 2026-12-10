//! The delivery check ("Manifest", spec §8.2). With no AI, it checks that every
//! rule reached the model after each context change: at session start, after
//! every compaction, on resume and on a model switch. For each change it takes
//! the first request sent afterwards (plus the instruction files loaded since)
//! and classifies each rule:
//! - `reached`: the rule's text is there (whitespace and markdown ignored);
//! - `cut_short`: only its beginning is there;
//! - `changed`: something close but different is there;
//! - `lost`: it isn't there.

use crate::evidence::{self, InstructionLoad, RequestRef};
use crate::keep::Rule;
use crate::store::Store;
use crate::timefmt;
use anyhow::{Result, bail};
use regex::Regex;
use rusqlite::params;
use serde::Serialize;
use std::path::Path;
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
}

impl Status {
    pub fn as_str(self) -> &'static str {
        match self {
            Status::Reached => "reached",
            Status::CutShort => "cut_short",
            Status::Changed => "changed",
            Status::Lost => "lost",
        }
    }
}

/// One rule at one context change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Delivery {
    pub rule_id: String,
    pub pinned: bool,
    pub status: Status,
    /// The transcript line that shows it: the request checked.
    pub line_no: u64,
}

/// One context change and what reached the model after it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Check {
    pub boundary_idx: i64,
    /// `session_start`, `compaction`, `resume`, `model_switch`, `handoff`.
    pub kind: String,
    pub line_no: u64,
    /// The first request after the change; `None` when none was sent yet.
    pub request_line: Option<u64>,
    /// Instruction files loaded after the change, by file name.
    pub files_loaded: Vec<String>,
    pub deliveries: Vec<Delivery>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Manifest {
    pub session_ref: i64,
    pub checks: Vec<Check>,
    /// Set when CLAUDE.md was loaded and AGENTS.md wasn't, although the
    /// project has one: Claude Code reads AGENTS.md only without a CLAUDE.md.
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
    let rule = normalize_line(rule_text);
    if rule.is_empty() {
        return Status::Lost;
    }
    if normalize(received).contains(&rule) {
        return Status::Reached;
    }
    let lines = received_lines(received);
    if cut_short_in(&rule, &lines).is_some() {
        return Status::CutShort;
    }
    if lines
        .iter()
        .any(|line| strsim::normalized_levenshtein(line, &rule) >= CHANGED_SIMILARITY)
    {
        return Status::Changed;
    }
    Status::Lost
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
    /// `session_start`, `compaction`, `resume`, `model_switch`, `handoff`.
    pub kind: String,
    pub event_seq: u64,
    pub line_no: u64,
}

pub(crate) fn context_changes(store: &Store, session_ref: i64) -> Result<Vec<ContextChange>> {
    let mut statement = store.conn().prepare(
        "SELECT idx, kind, event_seq, line_no FROM boundaries WHERE session_ref = ?1 ORDER BY idx",
    )?;
    let rows = statement.query_map([session_ref], |row| {
        Ok(ContextChange {
            idx: row.get(0)?,
            kind: row.get(1)?,
            event_seq: row.get::<_, i64>(2)? as u64,
            line_no: row.get::<_, i64>(3)? as u64,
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
        .find(|change| change.event_seq <= request.seq)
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

/// Checks a session's context changes against the project's rules.
/// `project` is the project folder, used to notice a shadowed AGENTS.md.
pub fn check_session(
    store: &Store,
    session_ref: i64,
    rules: &[Rule],
    project: Option<&Path>,
) -> Result<Manifest> {
    let changes = context_changes(store, session_ref)?;
    let requests = evidence::requests(store, session_ref)?;
    let loads = evidence::instruction_loads(store, session_ref)?;

    let mut checks = Vec::new();
    for (i, change) in changes.iter().enumerate() {
        let next = changes.get(i + 1).map_or(u64::MAX, |c| c.event_seq);
        let request = requests
            .iter()
            .find(|r| r.seq > change.event_seq && r.seq < next);
        let until = request.map_or(next, |r| r.seq);
        let window: Vec<&InstructionLoad> = loads
            .iter()
            .filter(|load| load.seq >= change.event_seq && load.seq < until)
            .collect();
        let mut files_loaded: Vec<String> = Vec::new();
        for load in &window {
            let name = file_name(&load.path).to_string();
            if !files_loaded.contains(&name) {
                files_loaded.push(name);
            }
        }
        let mut deliveries = Vec::new();
        if let Some(request) = request {
            let received = received_with(store, session_ref, request, &window)?.text;
            for rule in rules {
                deliveries.push(Delivery {
                    rule_id: rule.id.clone(),
                    pinned: rule.pinned,
                    status: classify(&rule.text, &received),
                    line_no: request.line_no,
                });
            }
        }
        checks.push(Check {
            boundary_idx: change.idx,
            kind: change.kind.clone(),
            line_no: change.line_no,
            request_line: request.map(|r| r.line_no),
            files_loaded,
            deliveries,
        });
    }

    let loaded: Vec<&str> = loads.iter().map(|load| file_name(&load.path)).collect();
    let shadowing = match project {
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

/// Saves the results, replacing earlier ones for the session.
pub fn save(store: &Store, manifest: &Manifest) -> Result<()> {
    let conn = store.conn();
    let now = timefmt::now_rfc3339();
    conn.execute(
        "DELETE FROM rule_deliveries WHERE session_ref = ?1",
        [manifest.session_ref],
    )?;
    let mut insert = conn.prepare(
        "INSERT INTO rule_deliveries (session_ref, boundary_idx, rule_id, status, line_no, pinned, checked_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
    )?;
    for check in &manifest.checks {
        for d in &check.deliveries {
            insert.execute(params![
                manifest.session_ref,
                check.boundary_idx,
                d.rule_id,
                d.status.as_str(),
                d.line_no as i64,
                d.pinned,
                now,
            ])?;
        }
    }
    Ok(())
}

/// The saved results for a session.
pub fn saved(store: &Store, session_ref: i64) -> Result<Vec<Delivery>> {
    let mut statement = store.conn().prepare(
        "SELECT rule_id, pinned, status, line_no FROM rule_deliveries WHERE session_ref = ?1 ORDER BY boundary_idx, rule_id",
    )?;
    let rows = statement.query_map([session_ref], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, bool>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, i64>(3)?,
        ))
    })?;
    let mut deliveries = Vec::new();
    for row in rows {
        let (rule_id, pinned, status, line_no) = row?;
        let status = match status.as_str() {
            "reached" => Status::Reached,
            "cut_short" => Status::CutShort,
            "changed" => Status::Changed,
            "lost" => Status::Lost,
            other => bail!("unknown delivery status {other:?} in the database"),
        };
        deliveries.push(Delivery {
            rule_id,
            pinned,
            status,
            line_no: line_no as u64,
        });
    }
    Ok(deliveries)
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
    fn lost_when_nothing_like_it_arrived() {
        assert_eq!(
            classify(R1, "You are Claude Code.\n- [R2] Never edit migrations/."),
            Status::Lost
        );
        assert_eq!(classify(R1, ""), Status::Lost);
    }
}
