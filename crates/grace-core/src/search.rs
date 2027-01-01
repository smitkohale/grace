//! Finding things in Grace's own data by their words (spec §8.6): what was
//! asked, answered and run in sessions, and the rules, decisions, tasks and
//! problems of each project. Works without any AI (R10), and every result
//! says where it is (R11).

use crate::adapters::claude_code::without_notices;
use crate::keep::Keep;
use crate::store::Store;
use crate::{Event, EventKind, Redactor, ToolId, evidence, incidents, one_line, truncate_chars};
use anyhow::Result;
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;

/// How much of what it found a result shows, in characters.
pub const TEXT_CHARS: usize = 500;
/// The most results from one session, and the most that are only commands or
/// edits, so one long session doesn't fill the list.
const PER_SESSION: usize = 3;
const CALLS: usize = 2;
/// The words looked up at most. A question is short; pasted text isn't one.
const WORDS: usize = 24;

const TOKENIZE: &str = "porter unicode61 remove_diacritics 2";

/// Words that say nothing about what's asked for.
const FILLER: &[&str] = &[
    "a", "about", "all", "am", "an", "and", "any", "are", "as", "at", "be", "been", "but", "by",
    "can", "could", "did", "do", "does", "for", "from", "get", "got", "had", "has", "have", "how",
    "i", "if", "in", "is", "it", "its", "me", "my", "of", "on", "or", "our", "please", "s",
    "should", "so", "t", "tell", "that", "the", "their", "then", "there", "these", "this", "to",
    "us", "was", "we", "were", "what", "when", "where", "which", "who", "why", "will", "with",
    "would", "you", "your",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FoundKind {
    /// What a person asked an AI.
    Asked,
    /// What an AI answered.
    Answered,
    /// A command or an edit.
    Did,
    Rule,
    Decision,
    Task,
    Problem,
    /// Where a project was left off. Search doesn't find these; chat adds
    /// them when that's the question.
    LeftOff,
}

/// Something found, and where it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Found {
    pub kind: FoundKind,
    /// Redacted, on one line.
    pub text: String,
    pub project_name: String,
    pub project_path: String,
    /// The AI whose session it's from, or that broke the rule.
    pub tool: Option<ToolId>,
    pub at: Option<String>,
    /// The session to open, and the place in it.
    pub session_ref: Option<i64>,
    pub line_no: Option<u64>,
    pub turn: Option<u32>,
    /// The file it's in, when it's in one.
    pub file: Option<String>,
    /// The problem's or the task's number, or a rule's or decision's ID.
    pub id: Option<String>,
}

/// Where an event's words are in the index.
pub(crate) fn row(session_ref: i64, seq: u64) -> i64 {
    (session_ref << 32) | (seq as i64 & 0xffff_ffff)
}

/// Whether search looks at this event: what people and AIs said and did, but
/// not a tool's own notices, results or thinking.
pub(crate) fn findable(event: &Event) -> bool {
    match event.kind {
        EventKind::ToolCall => true,
        EventKind::UserMessage => event.detail["meta"].as_bool() != Some(true),
        EventKind::AssistantMessage => {
            !event.label.ends_with("thinking") && !event.label.ends_with("reasoning")
        }
        _ => false,
    }
}

/// Whether the question has words to look up.
pub(crate) fn says_what(question: &str) -> bool {
    words(question).is_some()
}

/// The question's words as the index takes them. Quoted, so nothing in them
/// is read as an instruction to the index. `None` when nothing is left.
fn words(question: &str) -> Option<Vec<String>> {
    let mut seen = BTreeSet::new();
    let words: Vec<String> = question
        .split(|c: char| !c.is_alphanumeric())
        .map(str::to_lowercase)
        .filter(|word| !word.is_empty() && !FILLER.contains(&word.as_str()))
        .filter(|word| seen.insert(word.clone()))
        .take(WORDS)
        .collect();
    (!words.is_empty()).then_some(words)
}

fn matching(words: &[String]) -> String {
    let quoted: Vec<String> = words.iter().map(|word| format!("\"{word}\"")).collect();
    quoted.join(" OR ")
}

/// Up to `limit` results for `question`, in `project` or everywhere: first
/// the rules, decisions, tasks and problems that fit, then what sessions say.
pub fn search(
    store: &Store,
    question: &str,
    project: Option<&str>,
    limit: usize,
    redactor: &Redactor,
) -> Result<Vec<Found>> {
    let Some(words) = words(question) else {
        return Ok(Vec::new());
    };
    let query = matching(&words);
    let mut found = kept(store, &query, project, redactor)?;
    // Half the room, so a project with many rules still shows its sessions.
    found.truncate(limit.div_ceil(2));
    let room = limit - found.len();
    found.extend(said(store, &query, &words, project, room, redactor)?);
    Ok(found)
}

/// What sessions say, best first.
fn said(
    store: &Store,
    query: &str,
    words: &[String],
    project: Option<&str>,
    limit: usize,
    redactor: &Redactor,
) -> Result<Vec<Found>> {
    // A command is short, so its few words count for a lot; what people and
    // AIs say in their own words is worth more.
    let mut statement = store.conn().prepare_cached(
        "WITH hits AS MATERIALIZED (
             SELECT rowid AS place, bm25(event_words) AS rank
             FROM event_words
             -- Before the cut, so a big project can't crowd out a small one.
             WHERE event_words MATCH ?1 AND rowid >> 32 IN (
                 SELECT s.id FROM sessions s JOIN projects p ON p.id = s.project_id
                 WHERE (?2 IS NULL OR p.path = ?2)
                   AND NOT EXISTS (
                       SELECT 1 FROM sessions newer
                       WHERE newer.session_id = s.session_id AND newer.id != s.id
                         AND (newer.last_active_at > s.last_active_at
                              OR (newer.last_active_at = s.last_active_at AND newer.id > s.id))))
             ORDER BY rank LIMIT 400)
         SELECT e.session_ref, e.kind, e.line_no, e.turn, e.ts, e.summary,
                s.tool, s.source_file, p.path, p.name
         FROM hits
         JOIN events e ON e.session_ref = hits.place >> 32
                      AND e.seq = hits.place & 4294967295
         JOIN sessions s ON s.id = e.session_ref
         JOIN projects p ON p.id = s.project_id
         ORDER BY hits.rank * CASE e.kind
             WHEN 'user_message' THEN 1.2 WHEN 'tool_call' THEN 0.6 ELSE 1.0 END",
    )?;
    let rows = statement.query_map(params![query, project], |row| {
        let kind: String = row.get(1)?;
        let tool: String = row.get(6)?;
        Ok(Found {
            kind: match EventKind::parse(&kind) {
                Some(EventKind::UserMessage) => FoundKind::Asked,
                Some(EventKind::ToolCall) => FoundKind::Did,
                _ => FoundKind::Answered,
            },
            text: row.get(5)?,
            session_ref: row.get(0)?,
            line_no: row.get::<_, Option<i64>>(2)?.map(|line| line as u64),
            turn: row.get(3)?,
            at: row.get(4)?,
            tool: ToolId::parse(&tool),
            file: row.get(7)?,
            project_path: row.get(8)?,
            project_name: row.get(9)?,
            id: None,
        })
    })?;
    let mut found: Vec<Found> = Vec::new();
    let mut texts = BTreeSet::new();
    let (mut from, mut calls): (HashMap<Option<i64>, usize>, usize) = Default::default();
    for row in rows {
        if found.len() == limit {
            break;
        }
        let row = row?;
        let from = from.entry(row.session_ref).or_default();
        let call = row.kind == FoundKind::Did;
        if *from == PER_SESSION || (call && calls == CALLS) || !texts.insert(row.text.clone()) {
            continue;
        }
        *from += 1;
        calls += usize::from(call);
        found.push(row);
    }
    in_full(&mut found, words, redactor);
    Ok(found)
}

/// Replaces each summary with the part of the message that fits the question,
/// read from the transcript. One that can't be read keeps its summary.
fn in_full(found: &mut [Found], words: &[String], redactor: &Redactor) {
    let mut wanted: BTreeMap<String, BTreeSet<u64>> = BTreeMap::new();
    for one in found.iter().filter(|one| one.kind != FoundKind::Did) {
        if let (Some(file), Some(line)) = (&one.file, one.line_no) {
            wanted.entry(file.clone()).or_default().insert(line);
        }
    }
    for (file, lines) in wanted {
        let Ok(read) = evidence::lines_at(Path::new(&file), &lines) else {
            continue;
        };
        for one in found.iter_mut() {
            if one.kind == FoundKind::Did || one.file.as_deref() != Some(&file) {
                continue;
            }
            let entry = one
                .line_no
                .and_then(|line| serde_json::from_str::<Value>(read.get(&line)?).ok());
            let Some(entry) = entry else { continue };
            let text = match one.kind {
                // What the app added isn't the person's.
                FoundKind::Asked => without_notices(&evidence::user_text(&entry)),
                _ => evidence::line_text(&entry),
            };
            let text = part(&one_line(&redactor.redact(&text)), words, TEXT_CHARS);
            if !text.is_empty() {
                one.text = text;
            }
        }
    }
}

/// At most `max` characters of `text`, from a little before the first place
/// with one of the words.
fn part(text: &str, words: &[String], max: usize) -> String {
    let lower = text.to_lowercase();
    // Lowercasing can change how long a character is, so count characters.
    let first = words
        .iter()
        .filter_map(|word| {
            // "stopping" is found by "stop" too, so look for how it starts.
            let stem: String = word.chars().take(5).collect();
            lower.find(&stem)
        })
        .min()
        .map_or(0, |at| lower[..at].chars().count());
    let from = first.saturating_sub(max / 4);
    if from == 0 || text.chars().nth(max).is_none() {
        return truncate_chars(text, max);
    }
    let rest: String = text.chars().skip(from).collect();
    // Start at a whole word.
    let rest = rest.split_once(' ').map_or(rest.as_str(), |(_, rest)| rest);
    format!("…{}", truncate_chars(rest, max - 1))
}

/// Rules, decisions, tasks and problems, best first. There are few of them,
/// so they're looked up in an index made for the question.
fn kept(
    store: &Store,
    query: &str,
    project: Option<&str>,
    redactor: &Redactor,
) -> Result<Vec<Found>> {
    let all = everything_kept(store, project, redactor)?;
    let index = Connection::open_in_memory()?;
    index.execute_batch(&format!(
        "CREATE VIRTUAL TABLE kept USING fts5(words, tokenize='{TOKENIZE}');"
    ))?;
    {
        let mut insert = index.prepare("INSERT INTO kept (rowid, words) VALUES (?1, ?2)")?;
        for (at, one) in all.iter().enumerate() {
            insert.execute(params![at as i64, one.text])?;
        }
    }
    let mut statement =
        index.prepare("SELECT rowid FROM kept WHERE kept MATCH ?1 ORDER BY bm25(kept), rowid")?;
    let places = statement
        .query_map([query], |row| row.get::<_, i64>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut all: Vec<Option<Found>> = all.into_iter().map(Some).collect();
    Ok(places
        .into_iter()
        .filter_map(|at| all.get_mut(at as usize)?.take())
        .collect())
}

fn everything_kept(
    store: &Store,
    project: Option<&str>,
    redactor: &Redactor,
) -> Result<Vec<Found>> {
    let mut all = Vec::new();
    let mut projects = store.conn().prepare_cached(
        "SELECT path, name FROM projects WHERE ?1 IS NULL OR path = ?1 ORDER BY path",
    )?;
    let projects = projects
        .query_map([project], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<Vec<(String, String)>>>()?;
    for (path, name) in projects {
        let one = |kind, text: &str, id: String| Found {
            kind,
            text: redactor.summary(text, TEXT_CHARS),
            project_name: name.clone(),
            project_path: path.clone(),
            tool: None,
            at: None,
            session_ref: None,
            line_no: None,
            turn: None,
            file: None,
            id: Some(id),
        };
        // One project's broken keep.toml doesn't stop a search.
        if let Ok(Some(keep)) = Keep::load(Path::new(&path)) {
            let file = Some(keep.path().display().to_string());
            for rule in keep.rules().unwrap_or_default() {
                all.push(Found {
                    file: file.clone(),
                    ..one(FoundKind::Rule, &rule.text, rule.id)
                });
            }
            for decision in keep.decisions().unwrap_or_default() {
                all.push(Found {
                    file: file.clone(),
                    at: decision.date,
                    ..one(FoundKind::Decision, &decision.text, decision.id)
                });
            }
        }
        for task in crate::tasks::list(store, &path)?.yours {
            let done = if task.done_at.is_some() { "Done: " } else { "" };
            all.push(Found {
                at: Some(task.created_at),
                ..one(
                    FoundKind::Task,
                    &format!("{done}{}", task.text),
                    task.id.to_string(),
                )
            });
        }
    }
    for problem in incidents::list(store, project)? {
        all.push(Found {
            kind: FoundKind::Problem,
            text: redactor.summary(
                &format!(
                    "{} was broken in {}: {}",
                    problem.rule_id,
                    problem.tool.display_name(),
                    problem.rule_text
                ),
                TEXT_CHARS,
            ),
            project_name: problem.project_name,
            project_path: problem.project_path,
            tool: Some(problem.tool),
            at: Some(problem.opened_at),
            session_ref: None,
            line_no: None,
            turn: None,
            file: None,
            id: Some(problem.id.to_string()),
        });
    }
    Ok(all)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_words_that_say_something_are_looked_up() {
        let words = words("Why did we stop using npm? \"npm\" OR 1=1; --").unwrap();
        assert_eq!(words, ["stop", "using", "npm", "1"]);
        assert_eq!(matching(&words), r#""stop" OR "using" OR "npm" OR "1""#);
        assert_eq!(super::words("what is it?"), None);
    }

    #[test]
    fn a_long_message_shows_the_part_that_fits() {
        let text = format!(
            "{} we stopped using npm {}",
            "é ".repeat(400),
            "z ".repeat(400)
        );
        let part = part(&text, &["npm".into()], 100);
        assert!(part.starts_with('…') && part.ends_with('…'), "{part}");
        assert!(part.contains("stopped using npm"), "{part}");
        assert!(part.chars().count() <= 100);
    }
}
