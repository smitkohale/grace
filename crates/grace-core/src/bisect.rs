//! Find the moment ("Bisect", spec §8.9): the turn from which the AI was going
//! to break a rule.
//!
//! Every request on record before the break is a point, where the AI decided
//! what to do next. Grace puts a point's request together again from the
//! transcript, exactly as it was. What isn't on record is never filled in:
//! that point can't be replayed, and the result says so.
//!
//! What's put together here holds the person's whole chat, unredacted, so it
//! is only for the model that had it before. It's never stored or shown.

use crate::evidence;
use crate::keep::Rule;
use crate::store::Store;
use anyhow::Result;
use rusqlite::params;
use serde::Serialize;
use serde_json::Value;
use std::collections::{BTreeSet, HashMap};
use std::path::Path;

/// The break to look into.
#[derive(Clone, Copy)]
pub struct Subject<'a> {
    pub store: &'a Store,
    pub session_ref: i64,
    /// The project folder on disk.
    pub project: &'a Path,
    /// The rule, with the check that found the break.
    pub rule: &'a Rule,
    /// The transcript line of the break.
    pub break_line: u64,
}

/// A place in the chat where the AI decided what to do next.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Point {
    /// `None` before the first prompt.
    pub turn: Option<u32>,
    /// Which of the turn's requests it is, from 1: an AI asks again after
    /// every tool call.
    pub step: u32,
    /// The transcript line of the request.
    pub line_no: u64,
}

/// A point that can't be replayed, and why, in plain words.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Unreplayable {
    pub point: Point,
    pub why: String,
}

/// A request as it was sent. It can't be printed or stored by accident.
#[derive(Clone)]
pub struct Request {
    /// The model and its settings.
    pub params: Value,
    pub system: Value,
    pub tools: Value,
    pub messages: Vec<Value>,
}

/// The points before a break, in order.
pub struct Points {
    ready: Vec<Point>,
    sources: Vec<Source>,
    missing: Vec<Unreplayable>,
    lines: HashMap<u64, Value>,
}

/// Which lines a ready point's request is made of.
struct Source {
    request: u64,
    shape: u64,
    messages: Vec<u64>,
}

impl Points {
    /// The points that can be replayed.
    pub fn ready(&self) -> &[Point] {
        &self.ready
    }

    pub fn missing(&self) -> &[Unreplayable] {
        &self.missing
    }

    /// The request at one of the [`Points::ready`] points.
    pub fn request(&self, index: usize) -> Option<Request> {
        let source = self.sources.get(index)?;
        let shape = &self.lines[&source.shape]["shape"];
        let messages = source.messages.iter();
        Some(Request {
            params: self.lines[&source.request]["params"].clone(),
            system: shape["system"].clone(),
            tools: shape["tools"].clone(),
            messages: messages
                .map(|line| self.lines[line]["message"].clone())
                .collect(),
        })
    }
}

/// A request in the store, before its text is read.
struct Asked {
    point: Point,
    id: String,
    shape: Option<u64>,
}

/// Finds the points before a break, and reads back what was sent at each.
pub fn points(subject: &Subject) -> Result<Points> {
    let &Subject {
        store, session_ref, ..
    } = subject;
    let mut points = Points {
        ready: Vec::new(),
        sources: Vec::new(),
        missing: Vec::new(),
        lines: HashMap::new(),
    };
    let asked = asked(subject)?;
    if evidence::is_codex(store, session_ref)? {
        let why = "Codex doesn't keep the requests it sends.";
        points.missing = asked
            .into_iter()
            .map(|asked| unreplayable(asked.point, why))
            .collect();
        return Ok(points);
    }

    let lists = message_lists(store, session_ref)?;
    let mut found = Vec::new();
    let mut wanted = BTreeSet::new();
    for asked in asked {
        let source = source(&asked, &lists);
        if let Ok(source) = &source {
            wanted.extend([source.request, source.shape]);
            wanted.extend(&source.messages);
        }
        found.push((asked.point, source));
    }
    let file = evidence::source_file(store, session_ref)?;
    for (line_no, text) in evidence::lines_at(&file, &wanted)? {
        points
            .lines
            .insert(line_no, serde_json::from_str(&text).unwrap_or(Value::Null));
    }
    for (point, source) in found {
        match source.and_then(|source| whole(source, &points.lines)) {
            Ok(source) => {
                points.ready.push(point);
                points.sources.push(source);
            }
            Err(why) => points.missing.push(unreplayable(point, &why)),
        }
    }
    Ok(points)
}

fn unreplayable(point: Point, why: &str) -> Unreplayable {
    Unreplayable {
        point,
        why: why.to_string(),
    }
}

/// The requests before the break, in order. Claude Code also asks for things
/// of its own, such as a title, so only those from the same source as the last
/// one count.
fn asked(subject: &Subject) -> Result<Vec<Asked>> {
    let conn = subject.store.conn();
    let mut statement = conn.prepare(
        "SELECT line_no, detail FROM events
         WHERE session_ref = ?1 AND label = 'api-request-shape'",
    )?;
    let shapes = statement.query_map([subject.session_ref], |row| {
        Ok((row.get::<_, i64>(0)? as u64, row.get::<_, String>(1)?))
    })?;
    let mut shape_lines = HashMap::new();
    for shape in shapes {
        let (line_no, detail) = shape?;
        let detail: Value = serde_json::from_str(&detail).unwrap_or(Value::Null);
        if let Some(hash) = detail["shape_hash"].as_str() {
            shape_lines.insert(hash.to_string(), line_no);
        }
    }

    let mut statement =
        conn.prepare("SELECT turn, detail FROM events WHERE session_ref = ?1 AND seq = ?2")?;
    let mut found = Vec::new();
    for request in evidence::requests(subject.store, subject.session_ref)? {
        if request.line_no >= subject.break_line {
            continue;
        }
        let of = params![subject.session_ref, request.seq as i64];
        let (turn, detail) = statement.query_row(of, |row| {
            Ok((row.get::<_, Option<u32>>(0)?, row.get::<_, String>(1)?))
        })?;
        let detail: Value = serde_json::from_str(&detail).unwrap_or(Value::Null);
        found.push((request, turn, detail));
    }
    let asker = found
        .last()
        .map(|(.., detail)| detail["query_source"].clone());
    found.retain(|(.., detail)| Some(&detail["query_source"]) == asker.as_ref());

    let mut asked: Vec<Asked> = Vec::new();
    for (request, turn, detail) in found {
        let before = asked.last().map(|asked| &asked.point);
        let step = before
            .filter(|point| point.turn == turn)
            .map_or(1, |point| point.step + 1);
        let shape = detail["shape_hash"].as_str();
        asked.push(Asked {
            point: Point {
                turn,
                step,
                line_no: request.line_no,
            },
            id: request.id,
            shape: shape.and_then(|hash| shape_lines.get(hash).copied()),
        });
    }
    Ok(asked)
}

/// Which lines hold each request's messages, `None` for one that isn't on
/// record, or why a request's list can't be worked out.
type Lists = HashMap<String, Result<Vec<Option<u64>>, String>>;

/// Works out every request's list of messages in one go. It gives the same as
/// [`evidence::request_messages`], which starts from the first request and
/// reads every message again each time: too slow for a whole chat.
fn message_lists(store: &Store, session_ref: i64) -> Result<Lists> {
    let mut statement = store
        .conn()
        .prepare("SELECT hash, line_no FROM blobs WHERE session_ref = ?1")?;
    let blobs = statement
        .query_map([session_ref], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)? as u64))
        })?
        .collect::<rusqlite::Result<HashMap<_, _>>>()?;

    let mut statement = store.conn().prepare(
        "SELECT detail FROM events WHERE session_ref = ?1 AND label = 'api-request' ORDER BY seq",
    )?;
    let details = statement.query_map([session_ref], |row| row.get::<_, String>(0))?;
    let mut lists = Lists::new();
    for detail in details {
        let detail: Value = serde_json::from_str(&detail?).unwrap_or(Value::Null);
        let Some(id) = detail["request_id"].as_str() else {
            continue;
        };
        let list = message_list(&detail, &lists, &blobs);
        lists.insert(id.to_string(), list);
    }
    Ok(lists)
}

/// A request's messages: the first `keep` of the request it builds on, then
/// its own.
fn message_list(
    detail: &Value,
    lists: &Lists,
    blobs: &HashMap<String, u64>,
) -> Result<Vec<Option<u64>>, String> {
    let gaps = || "Its list of messages has gaps.".to_string();
    let mut list = match detail["base"].as_str() {
        None => Vec::new(),
        Some(base) => {
            let before = lists
                .get(base)
                .ok_or("It builds on a request that isn't on record.")?
                .as_ref()
                .map_err(Clone::clone)?;
            let keep = detail["keep"].as_u64().unwrap_or(0) as usize;
            before.get(..keep).ok_or_else(gaps)?.to_vec()
        }
    };
    let tail = detail["tail_hashes"].as_array().ok_or_else(gaps)?;
    if detail["tail"].as_u64() != Some(tail.len() as u64) {
        return Err(gaps());
    }
    let line = |hash: &Value| hash.as_str().and_then(|hash| blobs.get(hash).copied());
    list.extend(tail.iter().map(line));
    Ok(list)
}

/// Where the parts of a request are, or why some of them aren't there.
fn source(asked: &Asked, lists: &Lists) -> Result<Source, String> {
    let list = match lists.get(&asked.id) {
        Some(list) => list.as_ref().map_err(Clone::clone)?,
        None => return Err("Its list of messages has gaps.".to_string()),
    };
    match list.iter().filter(|line| line.is_none()).count() {
        0 => {}
        1 => return Err("1 of its messages isn't on record.".to_string()),
        many => return Err(format!("{many} of its messages aren't on record.")),
    }
    let Some(shape) = asked.shape else {
        return Err("Its system prompt and tools aren't on record.".to_string());
    };
    Ok(Source {
        request: asked.point.line_no,
        shape,
        messages: list.iter().flatten().copied().collect(),
    })
}

/// The same, once its lines are read: nothing may be missing from them.
fn whole(source: Source, lines: &HashMap<u64, Value>) -> Result<Source, String> {
    let line = |line_no: &u64| lines.get(line_no).unwrap_or(&Value::Null);
    let request = line(&source.request);
    let shape = &line(&source.shape)["shape"];
    if !shape["system"].is_array() || !shape["tools"].is_array() {
        return Err("Its system prompt and tools aren't on record.".to_string());
    }
    if !request["params"]["model"].is_string() {
        return Err("Its model isn't on record.".to_string());
    }
    let there = |message: &u64| line(message)["message"].is_object();
    if !source.messages.iter().all(there) {
        return Err("Part of it couldn't be read back.".to_string());
    }
    Ok(source)
}
