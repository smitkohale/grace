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
//! Before anything is sent, [`estimate`] says what it can cost. The cap is held
//! against the most each run could cost before it starts, so a search stops
//! before passing it. Money is counted in millionths of a US dollar.
//!
//! What's put together here holds the person's whole chat, unredacted, so it
//! is only for the model that had it before. It's never stored or shown.

use crate::checks::{Call, CheckKind, Compiled, OrderState};
use crate::evidence::{self, ToolInput};
use crate::fingerprint;
use crate::keep::Rule;
use crate::redact::{Redactor, truncate_chars};
use crate::store::Store;
use anyhow::{Result, bail};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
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
    /// The longest answer allowed, when the request says. [`find`] fills it in
    /// from its settings when it doesn't.
    pub max_output_tokens: Option<u64>,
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
    /// How long the system prompt, tools and messages are together.
    bytes: u64,
}

impl Points {
    /// The points that can be replayed.
    pub fn ready(&self) -> &[Point] {
        &self.ready
    }

    pub fn missing(&self) -> &[Unreplayable] {
        &self.missing
    }

    /// The models the points were sent to, so the ones that need a price.
    pub fn models(&self) -> Vec<&str> {
        let models = (0..self.ready.len()).map(|index| self.model(index));
        models.collect::<BTreeSet<_>>().into_iter().collect()
    }

    fn params(&self, index: usize) -> &Value {
        &self.lines[&self.sources[index].request]["params"]
    }

    fn model(&self, index: usize) -> &str {
        self.params(index)["model"].as_str().unwrap_or_default()
    }

    /// The request at one of the [`Points::ready`] points.
    pub fn request(&self, index: usize) -> Option<Request> {
        let source = self.sources.get(index)?;
        let shape = &self.lines[&source.shape]["shape"];
        let messages = source.messages.iter();
        let params = self.params(index);
        Some(Request {
            params: params.clone(),
            system: shape["system"].clone(),
            tools: shape["tools"].clone(),
            messages: messages
                .map(|line| self.lines[line]["message"].clone())
                .collect(),
            max_output_tokens: params["max_tokens"].as_u64(),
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

/// One answer, judged.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Run {
    /// The part that broke the rule, redacted; `None` when it kept to it.
    pub broke: Option<String>,
}

/// Remembers what was paid for, so the same question isn't asked twice. A key
/// is a fingerprint of the whole request and the check, so neither it nor a
/// [`Run`] holds the chat's words.
pub trait Cache {
    /// The runs kept under `key`: none if there aren't any, or if they can't
    /// be read.
    fn get(&self, key: &str) -> Vec<Run>;
    /// Keeps `runs` under `key`, in place of what was there. It's called after
    /// every answer.
    fn put(&mut self, key: &str, runs: &[Run]);
}

/// A cache that lasts as long as it's held.
#[derive(Debug, Default)]
pub struct MemoryCache(HashMap<String, Vec<Run>>);

impl Cache for MemoryCache {
    fn get(&self, key: &str) -> Vec<Run> {
        self.0.get(key).cloned().unwrap_or_default()
    }

    fn put(&mut self, key: &str, runs: &[Run]) {
        self.0.insert(key.to_string(), runs.to_vec());
    }
}

/// What a model costs, in millionths of a US dollar for a million tokens: $5 is
/// 5,000,000.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Prices {
    pub input: u64,
    pub output: u64,
}

impl Prices {
    fn cost(&self, usage: Usage) -> u64 {
        let of = |tokens: u64, price: u64| u128::from(tokens) * u128::from(price);
        let cost = of(usage.input_tokens, self.input) + of(usage.output_tokens, self.output);
        u64::try_from(cost.div_ceil(1_000_000)).unwrap_or(u64::MAX)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    /// How often the model is asked at each point.
    pub runs: u32,
    /// How many more points to try once the search is over.
    pub second_looks: u32,
    /// The longest answer allowed, for a request that doesn't say.
    pub max_output_tokens: u64,
    /// By model, as the request names it.
    pub prices: BTreeMap<String, Prices>,
    /// The most a search may cost, in millionths of a US dollar.
    pub cap: u64,
}

impl Settings {
    pub fn new(prices: BTreeMap<String, Prices>, cap: u64) -> Settings {
        Settings {
            runs: 3,
            second_looks: 2,
            max_output_tokens: 32_000,
            prices,
            cap,
        }
    }

    fn runs(&self) -> u32 {
        self.runs.max(1)
    }
}

/// What a search can take, before it starts. Costs are in millionths of a US
/// dollar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Estimate {
    /// The most points it tries, second looks included.
    pub points: u32,
    /// The most answers it asks for.
    pub runs: u32,
    /// With answers as long as a usual tool call.
    pub likely: u64,
    /// With the longest answers allowed, from the points that cost the most.
    pub most: u64,
}

/// A usual answer: a few words and a tool call.
const USUAL_OUTPUT_TOKENS: u64 = 1_000;
/// How many bytes make a token: usually, and at the least that's likely.
const USUAL_BYTES: u64 = 4;
const FEWEST_BYTES: u64 = 2;

/// What looking for the moment in `points` can cost. Nothing is sent. Answers in
/// the cache aren't taken off.
pub fn estimate(points: &Points, settings: &Settings) -> Result<Estimate> {
    let costs = costs(points, settings)?;
    let count = costs.len();
    let search = count.checked_ilog2().map_or(0, |log| log + 1);
    let tried = (search.saturating_add(settings.second_looks) as usize).min(count);
    let runs = u64::from(settings.runs());
    let mut most: Vec<u64> = costs.iter().map(|cost| cost.most).collect();
    most.sort_unstable_by(|a, b| b.cmp(a));
    let most = most[..tried].iter().sum::<u64>() * runs;
    let likely = costs.iter().map(|cost| cost.likely).sum::<u64>();
    Ok(Estimate {
        points: tried as u32,
        runs: (tried as u64 * runs) as u32,
        likely: (likely * tried as u64 * runs).div_ceil(count.max(1) as u64),
        most,
    })
}

/// What one run costs at a point.
struct Cost {
    prices: Prices,
    likely: u64,
    most: u64,
}

fn costs(points: &Points, settings: &Settings) -> Result<Vec<Cost>> {
    let mut costs = Vec::new();
    for (index, source) in points.sources.iter().enumerate() {
        let model = points.model(index);
        let Some(&prices) = settings.prices.get(model) else {
            bail!("Grace doesn't know what {model} costs.");
        };
        let max = points.params(index)["max_tokens"].as_u64();
        let max = max.unwrap_or(settings.max_output_tokens);
        let cost = |bytes: u64, output_tokens| {
            prices.cost(Usage {
                input_tokens: source.bytes.div_ceil(bytes),
                output_tokens,
            })
        };
        costs.push(Cost {
            prices,
            likely: cost(USUAL_BYTES, max.min(USUAL_OUTPUT_TOKENS)),
            most: cost(FEWEST_BYTES, max),
        });
    }
    Ok(costs)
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
    /// One more run could have cost more than the cap leaves.
    CapReached,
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
    /// How many answers the model gave this time, without those in the cache.
    pub runs: u32,
    /// What they cost, in millionths of a US dollar. An answer that failed
    /// isn't in it, since nobody said what it took.
    pub spent: u64,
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
    let mut sizes = HashMap::new();
    for (point, source) in found {
        match source.and_then(|source| whole(source, &points.lines, &mut sizes)) {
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
        bytes: 0,
    })
}

/// The same, once its lines are read: nothing may be missing from them.
/// `sizes` remembers how long each line's part of a request is.
fn whole(
    mut source: Source,
    lines: &HashMap<u64, Value>,
    sizes: &mut HashMap<u64, u64>,
) -> Result<Source, String> {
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
    let length = |part: &Value| part.to_string().len() as u64;
    let of_shape = sizes
        .entry(source.shape)
        .or_insert_with(|| length(&shape["system"]) + length(&shape["tools"]));
    source.bytes = *of_shape;
    for message in &source.messages {
        let of_message = sizes.entry(*message);
        source.bytes += *of_message.or_insert_with(|| length(&line(message)["message"]));
    }
    Ok(source)
}

/// Looks for the moment in `points`, which are `subject`'s.
pub fn find(
    subject: &Subject,
    points: &Points,
    settings: &Settings,
    replayer: &mut dyn Replayer,
    cache: &mut dyn Cache,
) -> Result<Moment> {
    let rule = subject.rule;
    let Some(check) = &rule.check else {
        bail!(
            "{} has no check, so Grace can't tell when a replay breaks it.",
            rule.id
        );
    };
    let costs = costs(points, settings)?;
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
        cache,
        compiled,
        orders,
        costs,
        tallies: BTreeMap::new(),
        tried: Vec::new(),
        runs: 0,
        spent: 0,
    };
    let outcome = search.outcome();
    let tried = search.tried.iter();
    Ok(Moment {
        rule_id: rule.id.clone(),
        outcome,
        tried: tried.map(|index| search.tallies[index].clone()).collect(),
        missing: points.missing.clone(),
        runs: search.runs,
        spent: search.spent,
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
    cache: &'a mut dyn Cache,
    compiled: Compiled,
    /// By point.
    orders: Vec<OrderState>,
    /// By point.
    costs: Vec<Cost>,
    /// By point, for those tried.
    tallies: BTreeMap<usize, Tally>,
    tried: Vec<usize>,
    runs: u32,
    spent: u64,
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
        let mut request = self.points.request(index).expect("a point that's ready");
        request
            .max_output_tokens
            .get_or_insert(self.settings.max_output_tokens);
        let key = self.key(index, &request);
        let mut runs = self.cache.get(&key);
        let wanted = self.settings.runs() as usize;
        while runs.len() < wanted {
            let reply = self.ask(index, &request)?;
            let broke = self.broken_part(index, &reply);
            runs.push(Run { broke });
            self.cache.put(&key, &runs);
        }
        runs.truncate(wanted);
        let parts: Vec<String> = runs.into_iter().filter_map(|run| run.broke).collect();
        let tally = Tally {
            point: self.points.ready[index].clone(),
            broke: parts.len() as u32,
            runs: self.settings.runs(),
            part: parts.into_iter().next(),
        };
        let broke = tally.mostly_broke();
        self.tallies.insert(index, tally);
        self.tried.push(index);
        Ok(broke)
    }

    /// Everything an answer and its judgement depend on, as a fingerprint.
    fn key(&self, index: usize, request: &Request) -> String {
        let rule = self.subject.rule;
        let asked = json!([
            "bisect-1",
            request.params,
            request.system,
            request.tools,
            request.messages,
            request.max_output_tokens,
            rule.check.as_ref().map(|check| &check.kind),
            rule.applies_to,
            self.subject.project.to_string_lossy(),
            self.orders[index],
        ]);
        fingerprint::sha256(asked.to_string().as_bytes())
    }

    /// Asks the model once, if the cap has room for the most that can cost.
    fn ask(&mut self, index: usize, request: &Request) -> Result<Reply, Stop> {
        let cost = &self.costs[index];
        if self.spent.saturating_add(cost.most) > self.settings.cap {
            return Err(Stop::CapReached);
        }
        let reply = self.replayer.next_action(request);
        let reply = reply.map_err(|err| Stop::ModelFailed {
            error: shown(&format!("{err:#}")),
        })?;
        self.runs += 1;
        self.spent = self.spent.saturating_add(cost.prices.cost(reply.usage));
        Ok(reply)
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
