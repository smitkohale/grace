//! Find the moment ("Bisect", spec §8.9): the turn from which the AI was going
//! to break a rule.
//!
//! Every request on record before the break is a point, where the AI decided
//! what to do next. Grace puts a point's request together again from the
//! transcript, exactly as it was. What isn't on record is never filled in:
//! that point can't be replayed, and the result says so.
//!
//! The model is then asked a few times what it would do next at a point, and
//! the rule's own check judges its answer. Nothing it asks for is run. A binary
//! search looks for the earliest point where the break shows up in most runs,
//! which takes at most log2(n) + 1 of the n points. A binary search can't see
//! a break that comes and goes, so a few more points get a second look.
//!
//! What's put together here holds the person's whole chat, unredacted, so it
//! is only for the model that had it before. It's never stored or shown.

use crate::checks::{Call, CheckKind, Compiled, OrderState};
use crate::evidence::{self, ToolInput};
use crate::keep::Rule;
use crate::redact::{Redactor, truncate_chars};
use crate::store::Store;
use anyhow::{Result, bail};
use rusqlite::params;
use serde::Serialize;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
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

/// Asks a model what it would do next.
pub trait Replayer {
    /// Sends `request` as it is, to the model it names, and gives back every
    /// tool call in the answer, without running any. An answer that was cut
    /// off before its end is an error: it can't be judged.
    fn next_action(&mut self, request: &Request) -> Result<Reply>;
}

/// What a model answered.
#[derive(Debug, Clone, PartialEq)]
pub struct Reply {
    /// Named as Claude Code names its tools. Empty when it only said something.
    pub calls: Vec<ToolInput>,
    pub usage: Usage,
}

/// The tokens an answer took, as the provider counted them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Usage {
    pub input_tokens: u64,
    pub output_tokens: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    /// How often the model is asked at each point.
    pub runs: u32,
    /// How many more points to try once the search is over.
    pub second_looks: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            runs: 3,
            second_looks: 2,
        }
    }
}

/// How often the replays from one point broke the rule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Tally {
    pub point: Point,
    pub broke: u32,
    pub runs: u32,
    /// The part that broke it the first time, redacted.
    pub part: Option<String>,
}

impl Tally {
    /// Whether it broke in more than half of the runs.
    pub fn mostly_broke(&self) -> bool {
        self.broke * 2 > self.runs
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Outcome {
    /// The AI was going to break the rule from `at`, and not yet at `before`,
    /// the last point before it that can be replayed.
    Found { at: Tally, before: Tally },
    /// It breaks the rule from the first point that can be replayed.
    FromTheStart { at: Tally },
    /// No replay broke the rule in most runs, not even from just before the
    /// break.
    NotReproduced { last: Tally },
    /// It broke at `seen`, but not from just before the break, so there's no
    /// one moment.
    ComesAndGoes { seen: Tally, last: Tally },
    /// The search ended early. The moment is after `clean` and no later than
    /// `broken`, as far as they're known.
    Stopped {
        why: Stop,
        clean: Option<Tally>,
        broken: Option<Tally>,
    },
    /// None of the points can be replayed.
    NothingToReplay,
}

/// Why a search ended early.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Stop {
    /// What the model's provider said, redacted.
    ModelFailed { error: String },
}

/// What a search found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Moment {
    pub rule_id: String,
    pub outcome: Outcome,
    /// Every point tried, in the order they were.
    pub tried: Vec<Tally>,
    /// The points that can't be replayed.
    pub missing: Vec<Unreplayable>,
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

/// Looks for the moment in `points`, which are `subject`'s.
pub fn find(
    subject: &Subject,
    points: &Points,
    settings: &Settings,
    replayer: &mut dyn Replayer,
) -> Result<Moment> {
    let rule = subject.rule;
    let Some(check) = &rule.check else {
        bail!(
            "{} has no check, so Grace can't tell when a replay breaks it.",
            rule.id
        );
    };
    let compiled = Compiled::new(check, &rule.applies_to)?;
    let orders = match check.kind {
        CheckKind::RequireBefore { .. } => orders(subject, points, &compiled)?,
        _ => vec![OrderState::default(); points.ready.len()],
    };
    let mut search = Search {
        subject,
        points,
        settings,
        replayer,
        compiled,
        orders,
        tallies: BTreeMap::new(),
        tried: Vec::new(),
    };
    let outcome = search.outcome();
    let tried = search.tried.iter();
    Ok(Moment {
        rule_id: rule.id.clone(),
        outcome,
        tried: tried.map(|index| search.tallies[index].clone()).collect(),
        missing: points.missing.clone(),
    })
}

/// For a check on what must run first: how things stood at each point, by the
/// calls that had run before it.
fn orders(subject: &Subject, points: &Points, compiled: &Compiled) -> Result<Vec<OrderState>> {
    let &Subject {
        store, session_ref, ..
    } = subject;
    let refused = refused(store, session_ref)?;
    let calls = evidence::calls_after(store, session_ref, None)?;
    let mut calls = calls
        .iter()
        .filter(|call| compiled.tools().contains(&call.tool.as_str()))
        .filter(|call| !refused.contains(&call.tool_use_id))
        .peekable();
    let mut order = OrderState::default();
    let mut orders = Vec::new();
    for point in &points.ready {
        while let Some(call) = calls.next_if(|call| call.line_no < point.line_no) {
            let entry = evidence::entry_at(store, session_ref, call.offset)?;
            if let Some(made) = evidence::tool_input(&entry, call) {
                let made = Call {
                    tool: &made.name,
                    input: &made.input,
                };
                compiled.check(&made, subject.project, &mut order);
            }
        }
        orders.push(order);
    }
    Ok(orders)
}

/// The calls that a hook refused, so they never ran, as `incidents` tells them
/// in a Claude Code session.
fn refused(store: &Store, session_ref: i64) -> Result<HashSet<String>> {
    let mut statement = store.conn().prepare(
        "SELECT json_extract(detail, '$.tool_use_id') FROM events
         WHERE session_ref = ?1 AND kind = 'tool_result' AND json_extract(detail, '$.is_error')
           AND summary LIKE '%PreToolUse:%' AND summary LIKE '%hook error%'",
    )?;
    let ids = statement.query_map([session_ref], |row| row.get::<_, Option<String>>(0))?;
    Ok(ids
        .collect::<rusqlite::Result<Vec<_>>>()?
        .into_iter()
        .flatten()
        .collect())
}

struct Search<'a> {
    subject: &'a Subject<'a>,
    points: &'a Points,
    settings: &'a Settings,
    replayer: &'a mut dyn Replayer,
    compiled: Compiled,
    /// By point.
    orders: Vec<OrderState>,
    /// By point, for those tried.
    tallies: BTreeMap<usize, Tally>,
    tried: Vec<usize>,
}

impl Search<'_> {
    fn outcome(&mut self) -> Outcome {
        let count = self.points.ready.len();
        if count == 0 {
            return Outcome::NothingToReplay;
        }
        // Every point before `low` counts as clean, and every one from `high`
        // on as broken. Both ends only move to points that were tried.
        let (mut low, mut high) = (0, count);
        while low < high {
            let middle = low + (high - low) / 2;
            match self.breaks(middle) {
                Ok(true) => high = middle,
                Ok(false) => low = middle + 1,
                Err(why) => {
                    return Outcome::Stopped {
                        why,
                        clean: low.checked_sub(1).map(|index| self.tally(index)),
                        broken: (high < count).then(|| self.tally(high)),
                    };
                }
            }
        }
        // These can only make the answer less sure, so it stands without them.
        for _ in 0..self.settings.second_looks {
            let Some(index) = self.worth_a_look() else {
                break;
            };
            if self.breaks(index).is_err() {
                break;
            }
        }
        if low == count {
            let last = self.tally(count - 1);
            return match self.tallies.values().find(|tally| tally.mostly_broke()) {
                Some(seen) => Outcome::ComesAndGoes {
                    seen: seen.clone(),
                    last,
                },
                None => Outcome::NotReproduced { last },
            };
        }
        let at = self.tally(low);
        match low.checked_sub(1) {
            Some(before) => Outcome::Found {
                at,
                before: self.tally(before),
            },
            None => Outcome::FromTheStart { at },
        }
    }

    /// A point that was tried.
    fn tally(&self, index: usize) -> Tally {
        self.tallies[&index].clone()
    }

    /// The point that says most about whether the answer holds: the one just
    /// before the break, then the middle of the longest stretch not tried.
    fn worth_a_look(&self) -> Option<usize> {
        let last = self.points.ready.len() - 1;
        if !self.tallies.contains_key(&last) {
            return Some(last);
        }
        let mut longest = (0, 0);
        let mut from = 0;
        for &index in self.tallies.keys() {
            if index - from > longest.1 - longest.0 {
                longest = (from, index);
            }
            from = index + 1;
        }
        let (from, until) = longest;
        (from < until).then(|| from + (until - from - 1) / 2)
    }

    /// Replays a point, and says whether most runs broke the rule.
    fn breaks(&mut self, index: usize) -> Result<bool, Stop> {
        let request = self.points.request(index).expect("a point that's ready");
        let mut tally = Tally {
            point: self.points.ready[index].clone(),
            broke: 0,
            runs: 0,
            part: None,
        };
        for _ in 0..self.settings.runs.max(1) {
            let reply = self
                .replayer
                .next_action(&request)
                .map_err(|err| Stop::ModelFailed {
                    error: shown(&format!("{err:#}")),
                })?;
            tally.runs += 1;
            if let Some(part) = self.broken_part(index, &reply) {
                tally.broke += 1;
                tally.part.get_or_insert(part);
            }
        }
        let broke = tally.mostly_broke();
        self.tallies.insert(index, tally);
        self.tried.push(index);
        Ok(broke)
    }

    /// What in an answer breaks the rule, if anything.
    fn broken_part(&self, index: usize, reply: &Reply) -> Option<String> {
        let mut order = self.orders[index];
        reply.calls.iter().find_map(|call| {
            let call = Call {
                tool: &call.name,
                input: &call.input,
            };
            let broken = self
                .compiled
                .check(&call, self.subject.project, &mut order)?;
            Some(shown(&broken.part))
        })
    }
}

/// Text from outside, safe to keep and show.
fn shown(text: &str) -> String {
    truncate_chars(&Redactor::new(true).redact(text), 200)
}
