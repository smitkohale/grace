//! Find the moment ("Bisect", spec §8.9): the turn from which the AI was going
//! to break a rule.
//!
//! Every request on record before the break is a point, where the AI decided
//! what to do next. Grace puts a point's request together again from the
//! transcript, exactly as it was, and checks it against the fingerprint Claude
//! Code took of it. What isn't on record is never filled in: that point can't
//! be replayed, and the result says so.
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

use crate::ToolId;
use crate::checks::{Call, CheckKind, Compiled, OrderState};
use crate::evidence::{self, ToolInput};
use crate::fingerprint::{self, Sha256};
use crate::incidents;
use crate::keep::Rule;
use crate::manifest;
use crate::redact::{Redactor, truncate_chars};
use crate::store::Store;
use crate::verdict::{Citation, Confidence};
use anyhow::{Context, Result, bail};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};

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

/// The points before a break, in order. It holds where their requests are in
/// the transcript, not what they say.
pub struct Points {
    file: PathBuf,
    ready: Vec<Point>,
    sources: Vec<Source>,
    missing: Vec<Unreplayable>,
    /// Every message the requests share, by number.
    places: Vec<Place>,
}

/// Where a message is in the transcript.
enum Place {
    /// A copy that Claude Code kept for the request.
    Copy(u64),
    /// A line of the chat.
    Line(u64),
    /// Lines of the chat that were sent as one message.
    Lines(Vec<u64>),
}

impl Place {
    fn lines(&self) -> &[u64] {
        match self {
            Place::Copy(line) | Place::Line(line) => std::slice::from_ref(line),
            Place::Lines(lines) => lines,
        }
    }

    /// The message itself, from its lines.
    fn message(&self, lines: &HashMap<u64, Value>) -> Option<Value> {
        let message = |line| Some(&lines.get(line)?["message"]).filter(|said| said.is_object());
        match self {
            Place::Copy(line) => message(line).cloned(),
            Place::Line(line) => {
                let message = message(line)?;
                Some(json!({ "role": message["role"], "content": message["content"] }))
            }
            Place::Lines(lines) => {
                let mut blocks = Vec::new();
                for line in lines {
                    match in_blocks(message(line)?["content"].clone()) {
                        Value::Array(more) => blocks.extend(more),
                        _ => return None,
                    }
                }
                let role = &message(lines.first()?)?["role"];
                Some(json!({ "role": role, "content": blocks }))
            }
        }
    }
}

/// What a ready point's request is made of.
struct Source {
    request: u64,
    shape: u64,
    /// The fingerprint of its system prompt and tools.
    shape_hash: String,
    params: Value,
    /// By number, as in [`Points::places`].
    messages: Vec<usize>,
    /// How long the system prompt, tools and messages are together.
    bytes: u64,
    /// The fingerprint it was checked against.
    digest: String,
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
        &self.sources[index].params
    }

    fn model(&self, index: usize) -> &str {
        self.params(index)["model"].as_str().unwrap_or_default()
    }

    /// Where a search begins, when there's anything to replay.
    pub fn first(&self) -> Option<usize> {
        (!self.ready.is_empty()).then_some(self.ready.len() / 2)
    }

    /// How long a point's system prompt, tools and messages are together.
    pub fn bytes(&self, index: usize) -> u64 {
        self.sources[index].bytes
    }

    pub fn message_count(&self, index: usize) -> usize {
        self.sources[index].messages.len()
    }

    /// Stands for every request that can be replayed, whole and in order.
    pub fn fingerprint(&self) -> String {
        let requests = self.sources.iter().map(|source| source.digest.as_str());
        let requests: Vec<&str> = requests.collect();
        fingerprint::sha256(requests.join("\n").as_bytes())
    }

    /// Everything that replaying any of the points can send, line by line of
    /// the chat: each system prompt with its tools, and each message, once.
    pub(crate) fn each_part(&self, mut each: impl FnMut(Value)) -> Result<()> {
        let mut wanted = BTreeSet::new();
        for source in &self.sources {
            wanted.insert(source.shape);
            for number in &source.messages {
                wanted.extend(self.places[*number].lines());
            }
        }
        // One at a time, so a long chat isn't all in memory.
        evidence::each_line(&self.file, &wanted, |_, text| {
            let mut line: Value = serde_json::from_str(text).unwrap_or_default();
            each(match line["shape"].is_object() {
                true => line["shape"].take(),
                false => line["message"]["content"].take(),
            });
        })
    }

    /// The request at one of the [`Points::ready`] points, read back from the
    /// transcript. It fails if that isn't what it was any more.
    pub fn request(&self, index: usize) -> Result<Request> {
        let source = self.sources.get(index).context("there's no such point")?;
        let places = source.messages.iter().map(|number| &self.places[*number]);
        let mut wanted = BTreeSet::from([source.request, source.shape]);
        wanted.extend(places.clone().flat_map(Place::lines));
        let lines: HashMap<u64, Value> = evidence::lines_at(&self.file, &wanted)?
            .into_iter()
            .map(|(line_no, text)| (line_no, serde_json::from_str(&text).unwrap_or_default()))
            .collect();
        let changed = "the chat's file changed";
        let record = lines.get(&source.request).context(changed)?;
        let shape = &lines.get(&source.shape).context(changed)?["shape"];
        let messages: Option<Vec<Value>> = places.map(|place| place.message(&lines)).collect();
        let messages = messages.context(changed)?;
        let said: Vec<Vec<u8>> = messages.iter().cloned().map(plain).collect();
        let digest = Digester::default().digest(
            record,
            &sorted(&shape["system"]),
            &sorted(&shape["tools"]),
            &said
                .iter()
                .map(Vec::as_slice)
                .enumerate()
                .collect::<Vec<_>>(),
        );
        // The person said yes to the request as it was read then. A file that
        // agrees with itself can still have another one in that place.
        if digest.as_deref() != Some(source.digest.as_str()) {
            bail!(changed);
        }
        Ok(Request {
            params: record["params"].clone(),
            system: shape["system"].clone(),
            tools: shape["tools"].clone(),
            messages,
            max_output_tokens: record["params"]["max_tokens"].as_u64(),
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

/// What a [`Replayer`] says when the person stopped the search.
#[derive(Debug)]
pub struct Halted;

impl std::fmt::Display for Halted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Stopped.")
    }
}

impl std::error::Error for Halted {}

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
    /// When long requests cost more.
    pub long: Option<Long>,
}

/// What a request of more than `over` tokens costs, all of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Long {
    pub over: u64,
    pub input: u64,
    pub output: u64,
}

impl Prices {
    /// Answers that have to be made in the US cost a tenth more.
    fn in_the_us(self) -> Prices {
        let more = |price: u64| price + price.div_ceil(10);
        Prices {
            input: more(self.input),
            output: more(self.output),
            long: self.long.map(|long| Long {
                input: more(long.input),
                output: more(long.output),
                ..long
            }),
        }
    }

    fn cost(&self, usage: Usage) -> u64 {
        let (input, output) = match self.long {
            Some(long) if usage.input_tokens > long.over => (long.input, long.output),
            _ => (self.input, self.output),
        };
        let of = |tokens: u64, price: u64| u128::from(tokens) * u128::from(price);
        let cost = of(usage.input_tokens, input) + of(usage.output_tokens, output);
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

    /// The request with its longest answer filled in, as a search sends it.
    pub(crate) fn whole(&self, mut request: Request) -> Request {
        let longest = &mut request.max_output_tokens;
        longest.get_or_insert(self.max_output_tokens);
        request
    }

    /// What an answer to `request` cost.
    pub(crate) fn cost(&self, request: &Request, usage: Usage) -> u64 {
        self.prices_for(&request.params)
            .map_or(0, |prices| prices.cost(usage))
    }

    fn prices_for(&self, params: &Value) -> Option<Prices> {
        let prices = self.prices.get(params["model"].as_str()?)?;
        Some(match params["inference_geo"].as_str() {
            Some("us") => prices.in_the_us(),
            _ => *prices,
        })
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
    /// The most that one answer can cost. A cap below it can stop a search
    /// before its first answer.
    pub one_answer: u64,
}

/// A usual answer: a few words and a tool call.
const USUAL_OUTPUT_TOKENS: u64 = 1_000;
/// How many bytes make a token: usually, and at the least that's likely. It was
/// four until 2026, but newer models cut the same text into up to a third more.
const USUAL_BYTES: u64 = 3;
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
    let one_answer = most.first().copied().unwrap_or_default();
    let most = most[..tried].iter().sum::<u64>() * runs;
    let likely = costs.iter().map(|cost| cost.likely).sum::<u64>();
    Ok(Estimate {
        points: tried as u32,
        runs: (tried as u64 * runs) as u32,
        likely: (likely * tried as u64 * runs).div_ceil(count.max(1) as u64),
        most,
        one_answer,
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
        let Some(prices) = settings.prices_for(points.params(index)) else {
            bail!("Grace doesn't know what {} costs.", points.model(index));
        };
        let max = points.params(index)["max_tokens"].as_u64();
        let max = max.unwrap_or(settings.max_output_tokens);
        // The size in tokens is a guess, so close to where the price goes up,
        // the worst case takes the higher one.
        let worst = Prices {
            long: prices.long.map(|long| Long {
                over: long.over / 10 * 9,
                ..long
            }),
            ..prices
        };
        let cost = |prices: Prices, bytes: u64, output_tokens| {
            prices.cost(Usage {
                input_tokens: source.bytes.div_ceil(bytes),
                output_tokens,
            })
        };
        costs.push(Cost {
            prices,
            likely: cost(prices, USUAL_BYTES, max.min(USUAL_OUTPUT_TOKENS)),
            most: cost(worst, FEWEST_BYTES, max),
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
    /// The person stopped it.
    StoppedByYou,
    /// The chat's file isn't what it was when its points were found.
    ChatChanged,
}

/// What a search found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Moment {
    pub rule_id: String,
    pub outcome: Outcome,
    /// What it found, in a sentence.
    pub sentence: String,
    /// When it's found: what came into the chat, or changed, between the point
    /// before the moment and the moment, in transcript order.
    pub changed: Vec<Citation>,
    pub confidence: Confidence,
    pub confidence_reasons: Vec<String>,
    /// Every line it rests on, in transcript order.
    pub citations: Vec<Citation>,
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
    shape: Option<u64>,
}

/// Why none of a session's requests can be sent again, when its tool doesn't
/// keep them.
pub(crate) fn keeps_none(store: &Store, session_ref: i64) -> Result<Option<String>> {
    Ok(match evidence::tool_of(store, session_ref)? {
        None | Some(ToolId::ClaudeCode) => None,
        // The one it keeps has no form that could be sent again.
        Some(ToolId::Antigravity) => {
            Some("Antigravity keeps only the last request it sent.".to_string())
        }
        Some(tool) => Some(format!(
            "{} doesn't keep the requests it sends.",
            tool.display_name()
        )),
    })
}

/// Finds the points before a break, and reads back what was sent at each.
pub fn points(subject: &Subject) -> Result<Points> {
    let &Subject {
        store, session_ref, ..
    } = subject;
    let mut points = Points {
        file: evidence::source_file(store, session_ref)?,
        ready: Vec::new(),
        sources: Vec::new(),
        missing: Vec::new(),
        places: Vec::new(),
    };
    let asked = asked(subject)?;
    if let Some(why) = keeps_none(store, session_ref)? {
        points.missing = asked
            .into_iter()
            .map(|asked| unreplayable(asked.point, &why))
            .collect();
        return Ok(points);
    }

    let Lists { lists, messages } = message_lists(store, session_ref)?;
    let lists = asked
        .iter()
        .map(|asked| match lists.get(&asked.point.line_no) {
            Some(list) => list.clone(),
            None => Err("Its list of messages has gaps.".to_string()),
        });
    let mut reading = Reading::new(&asked, lists.collect(), messages);
    reading.read(&points.file)?;
    for (asked, found) in asked.into_iter().zip(reading.found) {
        let gone = || Err("Part of it couldn't be read back.".to_string());
        match found.unwrap_or_else(gone) {
            Ok(source) => {
                points.ready.push(asked.point);
                points.sources.push(source);
            }
            Err(why) => points.missing.push(unreplayable(asked.point, &why)),
        }
    }
    points.places = reading.places;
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
         WHERE session_ref = ?1 AND label = 'api-request-shape' ORDER BY seq",
    )?;
    let shapes = statement.query_map([subject.session_ref], |row| {
        Ok((row.get::<_, i64>(0)? as u64, row.get::<_, String>(1)?))
    })?;
    let mut shape_lines = HashMap::new();
    for shape in shapes {
        let (line_no, detail) = shape?;
        let detail: Value = serde_json::from_str(&detail).unwrap_or(Value::Null);
        if let Some(hash) = detail["shape_hash"].as_str() {
            // It can be written again later, after the requests that had it.
            shape_lines.entry(hash.to_string()).or_insert(line_no);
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
            shape: shape.and_then(|hash| shape_lines.get(hash).copied()),
        });
    }
    Ok(asked)
}

/// Every request's messages.
struct Lists {
    /// By the request's line, since an id can come back: its messages, by
    /// number, or why they can't be worked out.
    lists: HashMap<u64, Result<Vec<usize>, String>>,
    /// By number.
    messages: Vec<Named>,
}

/// A message as a request names it.
struct Named {
    hash: String,
    /// The line of its copy, when Claude Code kept one.
    copy: Option<u64>,
}

/// Works out every request's list of messages in one go. It gives the same as
/// [`evidence::request_messages`], which starts from the first request and
/// reads every message again each time: too slow for a whole chat.
fn message_lists(store: &Store, session_ref: i64) -> Result<Lists> {
    let mut statement = store
        .conn()
        .prepare("SELECT hash, line_no FROM blobs WHERE session_ref = ?1")?;
    let copies = statement
        .query_map([session_ref], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)? as u64))
        })?
        .collect::<rusqlite::Result<HashMap<_, _>>>()?;

    let mut statement = store.conn().prepare(
        "SELECT line_no, detail FROM events
         WHERE session_ref = ?1 AND label = 'api-request' ORDER BY seq",
    )?;
    let details = statement.query_map([session_ref], |row| {
        Ok((row.get::<_, i64>(0)? as u64, row.get::<_, String>(1)?))
    })?;
    let mut lists = HashMap::new();
    let mut by_id = HashMap::new();
    let mut messages: Vec<Named> = Vec::new();
    let mut numbers = HashMap::new();
    for detail in details {
        let (line_no, detail) = detail?;
        let detail: Value = serde_json::from_str(&detail).unwrap_or(Value::Null);
        let Some(id) = detail["request_id"].as_str() else {
            continue;
        };
        let base = detail["base"].as_str();
        let base = base.map(|id| lists.get(by_id.get(id)?));
        let list = message_list(&detail, base, |hash| {
            *numbers.entry(hash.to_string()).or_insert_with(|| {
                messages.push(Named {
                    hash: hash.to_string(),
                    copy: copies.get(hash).copied(),
                });
                messages.len() - 1
            })
        });
        by_id.insert(id.to_string(), line_no);
        lists.insert(line_no, list);
    }
    Ok(Lists { lists, messages })
}

/// A request's messages: the first `keep` of the request it builds on, then
/// its own. `base` is that request's list, if it's on record.
fn message_list(
    detail: &Value,
    base: Option<Option<&Result<Vec<usize>, String>>>,
    mut number: impl FnMut(&str) -> usize,
) -> Result<Vec<usize>, String> {
    let gaps = || "Its list of messages has gaps.".to_string();
    let mut list = match base {
        None => Vec::new(),
        Some(base) => {
            let before = base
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
    for hash in tail {
        list.push(number(hash.as_str().ok_or_else(gaps)?));
    }
    Ok(list)
}

/// A system prompt and tools, as [`sorted`] writes them.
struct Shape {
    system: Vec<u8>,
    tools: Vec<u8>,
    hash: String,
}

/// A message as it counts in a digest, and how long it is as it was sent.
struct Said {
    text: Vec<u8>,
    bytes: u64,
}

/// The chat's line, as far as a message needs it.
#[derive(Deserialize)]
struct ChatLine {
    message: Value,
}

/// What kind of line it is, without the rest.
#[derive(Deserialize)]
struct Kind<'a> {
    #[serde(rename = "type", borrow)]
    kind: Cow<'a, str>,
}

/// Chat lines that may have been sent as one message.
#[derive(Default)]
struct Joined {
    /// An answer's `message.id`. Empty for `user` lines.
    answer: String,
    lines: Vec<u64>,
    /// Their blocks, as [`sorted`] writes them, with commas between.
    blocks: Vec<u8>,
    /// How many of its lines were there when it was last looked up.
    looked_up: usize,
}

impl Joined {
    fn add(&mut self, line_no: u64, blocks: &[u8]) {
        if !self.blocks.is_empty() && !blocks.is_empty() {
            self.blocks.push(b',');
        }
        self.blocks.extend_from_slice(blocks);
        self.lines.push(line_no);
    }
}

/// How many answers can have lines still to come. They hardly ever mix, so
/// this is only what keeps a long chat out of memory.
const OPEN_ANSWERS: usize = 16;

/// One pass over a transcript, which finds the parts of every request and
/// checks each request as its line comes by. A part is on record before the
/// first request that has it, and it's let go after the last, so no more is in
/// memory than what the AI itself was working with.
struct Reading {
    /// The requests to check, by their line.
    requests: HashMap<u64, usize>,
    /// By request: its messages, by number, or why they can't be worked out.
    lists: Vec<Result<Vec<usize>, String>>,
    /// By request: the line of its system prompt and tools.
    shape_lines: Vec<Option<u64>>,
    /// The last request with each system prompt, by line.
    shape_until: HashMap<u64, usize>,
    /// The hashes of the messages with a copy, by its line.
    copies: HashMap<u64, String>,
    /// The messages that aren't found yet, by hash. One can be in a copy and
    /// in the chat, in either order, and whichever comes first is used.
    wanted: HashMap<String, usize>,
    /// Answers that were read, the newest last, and every `user` line since
    /// the last one: results, and words that came with them.
    answers: VecDeque<Joined>,
    between: Joined,
    /// The last request with each message, by number.
    until: Vec<usize>,
    /// By number, for messages that were read.
    said: HashMap<usize, Said>,
    shapes: HashMap<u64, Shape>,
    places: Vec<Place>,
    digester: Digester,
    /// By request, once its line came by.
    found: Vec<Option<Result<Source, String>>>,
}

impl Reading {
    fn new(
        asked: &[Asked],
        lists: Vec<Result<Vec<usize>, String>>,
        messages: Vec<Named>,
    ) -> Reading {
        let mut until = vec![0; messages.len()];
        let mut sent = vec![false; messages.len()];
        for (request, list) in lists.iter().enumerate() {
            for &number in list.iter().flatten() {
                until[number] = request;
                sent[number] = true;
            }
        }
        let mut shape_until = HashMap::new();
        for (request, asked) in asked.iter().enumerate() {
            shape_until.extend(asked.shape.map(|line| (line, request)));
        }
        let mut copies = HashMap::new();
        let mut places = Vec::new();
        let mut wanted = HashMap::new();
        for (number, message) in messages.into_iter().enumerate() {
            // Until it's found.
            places.push(Place::Lines(Vec::new()));
            if sent[number] {
                copies.extend(message.copy.map(|line| (line, message.hash.clone())));
                wanted.insert(message.hash, number);
            }
        }
        Reading {
            requests: asked
                .iter()
                .enumerate()
                .map(|(request, asked)| (asked.point.line_no, request))
                .collect(),
            shape_lines: asked.iter().map(|asked| asked.shape).collect(),
            shape_until,
            copies,
            wanted,
            answers: VecDeque::new(),
            between: Joined::default(),
            until,
            said: HashMap::new(),
            shapes: HashMap::new(),
            places,
            digester: Digester::default(),
            found: lists.iter().map(|_| None).collect(),
            lists,
        }
    }

    fn read(&mut self, file: &Path) -> Result<()> {
        let Some(&last) = self.requests.keys().max() else {
            return Ok(());
        };
        let open = File::open(file).with_context(|| format!("couldn't open {}", file.display()))?;
        let mut reader = BufReader::with_capacity(256 * 1024, open);
        let mut line = Vec::new();
        for line_no in 1..=last {
            line.clear();
            if reader.read_until(b'\n', &mut line)? == 0 {
                break;
            }
            if let Some(&request) = self.requests.get(&line_no) {
                self.look_up_runs();
                let record = serde_json::from_slice(&line).unwrap_or_default();
                self.found[request] = Some(self.check(request, line_no, &record));
                self.let_go(request);
            } else if let Some(hash) = self.copies.get(&line_no) {
                if let Some(&number) = self.wanted.get(hash) {
                    let mut entry: Value = serde_json::from_slice(&line).unwrap_or_default();
                    let message = entry["message"].take();
                    if message.is_object() {
                        self.wanted.remove(hash);
                        let bytes = message.to_string().len();
                        self.keep(number, Place::Copy(line_no), plain(message), bytes);
                    }
                }
            } else if self.shape_until.contains_key(&line_no) {
                let entry: Value = serde_json::from_slice(&line).unwrap_or_default();
                let (system, tools) = (&entry["shape"]["system"], &entry["shape"]["tools"]);
                if system.is_array() && tools.is_array() {
                    let (system, tools) = (sorted(system), sorted(tools));
                    let hash = fingerprint::sha256(&[&system[..], &tools].concat());
                    self.shapes.insert(
                        line_no,
                        Shape {
                            system,
                            tools,
                            hash,
                        },
                    );
                }
            } else if !self.wanted.is_empty()
                && let Ok(Kind { kind }) = serde_json::from_slice(&line)
            {
                match &*kind {
                    "user" | "assistant" => self.chat_line(line_no, &kind, &line),
                    // Another of Claude Code's own, such as for a title.
                    "api-request" => self.look_up_runs(),
                    _ => {}
                }
            }
        }
        Ok(())
    }

    /// Looks a chat line up as a message of its own, and adds it to the lines
    /// it may have been sent with.
    fn chat_line(&mut self, line_no: u64, kind: &str, line: &[u8]) {
        if kind == "assistant" {
            let between = std::mem::take(&mut self.between);
            self.look_up(between);
        }
        let Ok(ChatLine { mut message }) = serde_json::from_slice(line) else {
            return;
        };
        if message["role"] != kind || message["content"].is_null() {
            return;
        }
        let sent = json!({ "role": kind, "content": message["content"].take() });
        let bytes = sent.to_string().len();
        let text = plain(sent);
        let run = match message["id"].as_str() {
            _ if kind == "user" => Some(&mut self.between),
            Some(id) => Some(self.answer(id)),
            None => None,
        };
        if let Some(run) = run {
            let (before, after) = around(kind);
            run.add(line_no, &text[before.len()..text.len() - after.len()]);
        }
        if let Some(number) = self.wanted.remove(&fingerprint::sha256(&text)) {
            self.keep(number, Place::Line(line_no), text, bytes);
        }
    }

    /// The lines of an answer so far.
    fn answer(&mut self, id: &str) -> &mut Joined {
        let known = self.answers.iter().rposition(|run| run.answer == id);
        let index = known.unwrap_or_else(|| {
            if self.answers.len() == OPEN_ANSWERS
                && let Some(oldest) = self.answers.pop_front()
            {
                self.look_up(oldest);
            }
            self.answers.push_back(Joined {
                answer: id.to_string(),
                ..Joined::default()
            });
            self.answers.len() - 1
        });
        &mut self.answers[index]
    }

    /// Looks up every run as it is before a request.
    fn look_up_runs(&mut self) {
        let answers = std::mem::take(&mut self.answers);
        self.answers = answers.into_iter().map(|run| self.look_up(run)).collect();
        let between = std::mem::take(&mut self.between);
        self.between = self.look_up(between);
    }

    /// Looks a run up as one message. One line was looked up on its own.
    fn look_up(&mut self, mut run: Joined) -> Joined {
        if run.lines.len() > 1 && run.lines.len() > run.looked_up {
            let (before, after) = around(match run.answer.is_empty() {
                true => "user",
                false => "assistant",
            });
            let text = [before.as_bytes(), &run.blocks, after.as_bytes()].concat();
            if let Some(number) = self.wanted.remove(&fingerprint::sha256(&text)) {
                let bytes = text.len();
                self.keep(number, Place::Lines(run.lines.clone()), text, bytes);
            }
        }
        run.looked_up = run.lines.len();
        run
    }

    fn keep(&mut self, number: usize, place: Place, text: Vec<u8>, bytes: usize) {
        let bytes = bytes as u64;
        self.said.insert(number, Said { text, bytes });
        self.places[number] = place;
    }

    /// Forgets what no later request has.
    fn let_go(&mut self, request: usize) {
        self.said.retain(|number, _| self.until[*number] > request);
        let until = &self.shape_until;
        self.shapes.retain(|line, _| until[line] > request);
    }

    /// Puts a request together, and checks that it's the one that was sent.
    fn check(&mut self, request: usize, line_no: u64, record: &Value) -> Result<Source, String> {
        let list = self.lists[request].as_ref().map_err(Clone::clone)?;
        let said: Vec<&Said> = list.iter().flat_map(|one| self.said.get(one)).collect();
        match list.len() - said.len() {
            0 => {}
            1 => return Err("1 of its messages isn't on record.".to_string()),
            many => return Err(format!("{many} of its messages aren't on record.")),
        }
        let shape = self.shape_lines[request];
        let Some((shape_line, shape)) =
            shape.and_then(|line| Some((line, self.shapes.get(&line)?)))
        else {
            return Err("Its system prompt and tools aren't on record.".to_string());
        };
        if !record["params"]["model"].is_string() {
            return Err("Its model isn't on record.".to_string());
        }
        let Some(expected) = record["requestDigest"].as_str() else {
            return Err(
                "Its fingerprint isn't on record, so Grace can't check what she put together."
                    .to_string(),
            );
        };
        let texts = said.iter().map(|said| &said.text[..]);
        let messages: Vec<(usize, &[u8])> = list.iter().copied().zip(texts).collect();
        let digest = self
            .digester
            .digest(record, &shape.system, &shape.tools, &messages);
        if digest.as_deref() != Some(expected) {
            return Err(
                "What Grace put together doesn't match the request's own fingerprint.".to_string(),
            );
        }
        let of_shape = (shape.system.len() + shape.tools.len()) as u64;
        Ok(Source {
            request: line_no,
            shape: shape_line,
            shape_hash: shape.hash.clone(),
            params: record["params"].clone(),
            messages: list.clone(),
            bytes: of_shape + said.iter().map(|said| said.bytes).sum::<u64>(),
            digest: expected.to_string(),
        })
    }
}

/// What [`sorted`] writes before and after the blocks of a message from `role`.
fn around(role: &str) -> (&'static str, String) {
    (r#"{"content":["#, format!(r#"],"role":"{role}"}}"#))
}

/// Takes the fingerprint that Claude Code takes of a whole request
/// (`requestDigest`). A request mostly repeats the one before, so it goes on
/// from the last message they share.
#[derive(Default)]
struct Digester {
    /// What came before the messages.
    head: Vec<u8>,
    /// The last request's messages.
    trail: Vec<Step>,
}

/// A message in a digest, and the digest up to it.
struct Step {
    number: usize,
    /// Its text, when it has a cache mark.
    marked: Option<Vec<u8>>,
    hash: Sha256,
}

impl Digester {
    /// `system`, `tools` and the messages are already in the form of
    /// [`sorted`] and [`plain`], and each message has its number. `None` when
    /// a cache mark belongs to a part that isn't there.
    fn digest(
        &mut self,
        record: &Value,
        system: &[u8],
        tools: &[u8],
        messages: &[(usize, &[u8])],
    ) -> Option<String> {
        let (mut system, mut tools) = (Cow::from(system), Cow::from(tools));
        let mut marked: HashMap<usize, Cow<[u8]>> = HashMap::new();
        for mark in record["cacheControl"].as_array().into_iter().flatten() {
            let path = steps(&mark["path"]);
            let (first, rest) = path.split_first()?;
            match first.as_str() {
                "system" => put_mark(&mut system, rest, mark)?,
                "tools" => put_mark(&mut tools, rest, mark)?,
                "messages" => {
                    let (index, rest) = rest.split_first()?;
                    let index = index.parse().ok()?;
                    let &(_, text) = messages.get(index)?;
                    put_mark(marked.entry(index).or_insert(text.into()), rest, mark)?;
                }
                _ => return None,
            }
        }

        let params = record["params"].as_object()?.iter();
        let mut fields: Vec<(&str, Cow<[u8]>)> = params
            .map(|(key, value)| (key.as_str(), sorted(value).into()))
            .collect();
        // The messages themselves don't go through here.
        fields.extend([
            ("system", system),
            ("tools", tools),
            ("messages", Cow::from(&b"["[..])),
        ]);
        fields.sort_by(|a, b| a.0.encode_utf16().cmp(b.0.encode_utf16()));
        let (mut head, mut tail) = (Vec::new(), b"]".to_vec());
        let mut out = &mut head;
        let mut before = b'{';
        for (key, value) in fields {
            out.push(before);
            write_text(key, out);
            out.push(b':');
            out.extend_from_slice(&value);
            before = b',';
            if key == "messages" {
                out = &mut tail;
            }
        }
        out.push(b'}');

        if head != self.head {
            self.trail.clear();
            self.head = head;
        }
        let same = self.trail.iter().zip(messages).enumerate();
        let same = same.take_while(|(index, (step, (number, _)))| {
            step.number == *number && step.marked.as_deref() == marked.get(index).map(|m| &m[..])
        });
        let same = same.count();
        self.trail.truncate(same);
        let mut hash = match self.trail.last() {
            Some(step) => step.hash.clone(),
            None => {
                let mut hash = Sha256::default();
                hash.update(&self.head);
                hash
            }
        };
        for (index, (number, text)) in messages.iter().enumerate().skip(same) {
            if index > 0 {
                hash.update(b",");
            }
            let marked = marked.remove(&index).map(Cow::into_owned);
            hash.update(marked.as_deref().unwrap_or(text));
            self.trail.push(Step {
                number: *number,
                marked,
                hash: hash.clone(),
            });
        }
        hash.update(&tail);
        Some(hash.finish())
    }
}

/// Puts a cache mark on the part of `text` that `steps` lead to.
fn put_mark(text: &mut Cow<[u8]>, steps: &[String], mark: &Value) -> Option<()> {
    let mut value: Value = serde_json::from_slice(text).ok()?;
    let mut marked = &mut value;
    for step in steps {
        marked = match marked {
            Value::Array(items) => items.get_mut(step.parse::<usize>().ok()?)?,
            Value::Object(fields) => fields.get_mut(step)?,
            _ => return None,
        };
    }
    let marked = marked.as_object_mut()?;
    marked.insert("cache_control".to_string(), mark["value"].clone());
    *text = sorted(&value).into();
    Some(())
}

/// The steps of a cache mark's path, to the part that has the mark: a list of
/// keys and numbers, or the same as text. Reading it wrong can't do harm,
/// since the digest wouldn't match.
fn steps(path: &Value) -> Vec<String> {
    let mut steps: Vec<String> = match path {
        Value::String(path) => path
            .split(['.', '/', '[', ']'])
            .filter(|step| !step.is_empty())
            .map(String::from)
            .collect(),
        Value::Array(steps) => steps
            .iter()
            .map(|step| step.as_str().map_or_else(|| step.to_string(), String::from))
            .collect(),
        _ => Vec::new(),
    };
    if steps.last().is_some_and(|step| step == "cache_control") {
        steps.pop();
    }
    steps
}

/// A message the way it counts in a fingerprint: text becomes a block, and the
/// marks for the cache are left out.
fn plain(mut message: Value) -> Vec<u8> {
    if let Some(content) = message.get_mut("content") {
        *content = in_blocks(content.take());
        unmark(content);
    }
    sorted(&message)
}

/// A message's content as blocks.
fn in_blocks(content: Value) -> Value {
    match content {
        Value::String(text) => json!([{ "type": "text", "text": text }]),
        blocks => blocks,
    }
}

/// Takes the cache marks off blocks, and off those in a tool's result. What a
/// tool was given stays as it is, whatever its keys are.
fn unmark(blocks: &mut Value) {
    for block in blocks.as_array_mut().into_iter().flatten() {
        if let Some(block) = block.as_object_mut() {
            block.shift_remove("cache_control");
            if let Some(content) = block.get_mut("content") {
                unmark(content);
            }
        }
    }
}

/// JSON as Claude Code takes a fingerprint of it: compact, keys in order at
/// every level, and everything written as JavaScript does.
fn sorted(value: &Value) -> Vec<u8> {
    let mut out = Vec::new();
    write_sorted(value, &mut out);
    out
}

fn write_sorted(value: &Value, out: &mut Vec<u8>) {
    match value {
        Value::Object(fields) => {
            let mut fields: Vec<_> = fields.iter().collect();
            // JavaScript compares text by its UTF-16 units.
            fields.sort_by(|a, b| a.0.encode_utf16().cmp(b.0.encode_utf16()));
            out.push(b'{');
            for (index, (key, value)) in fields.into_iter().enumerate() {
                if index > 0 {
                    out.push(b',');
                }
                write_text(key, out);
                out.push(b':');
                write_sorted(value, out);
            }
            out.push(b'}');
        }
        Value::Array(items) => {
            out.push(b'[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(b',');
                }
                write_sorted(item, out);
            }
            out.push(b']');
        }
        Value::String(text) => write_text(text, out),
        Value::Number(number) => out.extend(written(number).bytes()),
        other => out.extend(other.to_string().bytes()),
    }
}

/// serde_json escapes the same characters as JavaScript, in the same way.
fn write_text(text: &str, out: &mut Vec<u8>) {
    serde_json::to_writer(out, text).expect("text can always be written");
}

/// A number as JavaScript writes it: with all its digits from a millionth up
/// to 21 digits, and with an exponent beyond that.
fn written(number: &serde_json::Number) -> String {
    /// Up to here, JavaScript has every whole number.
    const WHOLE: u64 = 1 << 53;
    let small = number
        .as_i64()
        .filter(|whole| whole.unsigned_abs() <= WHOLE);
    if let Some(whole) = small {
        return whole.to_string();
    }
    let value = number.as_f64().unwrap_or_default();
    if value == 0.0 {
        return "0".to_string();
    }
    // The fewest digits that give the number back, as in JavaScript.
    let mut shortest = format!("{:e}", value.abs());
    // Halfway between two of those, JavaScript takes the even one, as Rust does
    // when it's told how many digits to write.
    let places = shortest.split('e').next().map_or(0, |digits| digits.len());
    let even = format!("{:.*e}", places.saturating_sub(2), value.abs());
    if even.parse() == Ok(value.abs()) {
        shortest = even;
    }
    let (digits, exponent) = shortest.split_once('e').expect("it's asked for");
    let exponent: i32 = exponent.parse().expect("a whole number");
    let digits = digits.replace('.', "");
    let count = digits.len() as i32;
    let text = match exponent {
        0..=20 if count <= exponent + 1 => digits + &"0".repeat((exponent + 1 - count) as usize),
        0..=20 => {
            let (whole, rest) = digits.split_at(exponent as usize + 1);
            format!("{whole}.{rest}")
        }
        -6..=-1 => {
            format!("0.{}{digits}", "0".repeat((-exponent - 1) as usize))
        }
        _ => {
            let (first, rest) = digits.split_at(1);
            let point = if rest.is_empty() { "" } else { "." };
            let sign = if exponent > 0 { "+" } else { "" };
            format!("{first}{point}{rest}e{sign}{exponent}")
        }
    };
    match value < 0.0 {
        true => format!("-{text}"),
        false => text,
    }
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
        looked_again: false,
        runs: 0,
        spent: 0,
    };
    let outcome = search.outcome();
    let teller = Teller {
        subject,
        points,
        tallies: &search.tallies,
        looked_again: search.looked_again,
        file: evidence::source_file(subject.store, subject.session_ref)?,
        session_id: subject.store.conn().query_row(
            "SELECT session_id FROM sessions WHERE id = ?1",
            [subject.session_ref],
            |row| row.get(0),
        )?,
    };
    let changed = match &outcome {
        Outcome::Found { at, before } => teller.changed(&before.point, &at.point)?,
        _ => Vec::new(),
    };
    let (confidence, confidence_reasons) = teller.confidence(&outcome, settings.runs());
    let tried = search.tried.iter();
    Ok(Moment {
        rule_id: rule.id.clone(),
        sentence: teller.sentence(&outcome),
        citations: teller.citations(&outcome, &changed)?,
        changed,
        confidence,
        confidence_reasons,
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
    let refused = incidents::refused_calls(store, session_ref)?;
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
    /// Whether it had every second look, or had none left to have.
    looked_again: bool,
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
        let mut looks = 0;
        self.looked_again = loop {
            let Some(index) = self.worth_a_look() else {
                break true;
            };
            if looks == self.settings.second_looks {
                break looks > 0;
            }
            if self.breaks(index).is_err() {
                break false;
            }
            looks += 1;
        };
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
        let request = self.points.request(index);
        let request = request.map_err(|_| Stop::ChatChanged)?;
        let request = self.settings.whole(request);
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
        let reply = reply.map_err(|err| match err.is::<Halted>() {
            true => Stop::StoppedByYou,
            false => Stop::ModelFailed {
                error: shown(&format!("{err:#}")),
            },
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

/// Puts what a search found into words, with the lines that show it.
struct Teller<'a> {
    subject: &'a Subject<'a>,
    points: &'a Points,
    tallies: &'a BTreeMap<usize, Tally>,
    /// Whether every second look was had, or none was left to have.
    looked_again: bool,
    file: PathBuf,
    session_id: String,
}

impl Teller<'_> {
    fn sentence(&self, outcome: &Outcome) -> String {
        let id = &self.subject.rule.id;
        match outcome {
            Outcome::Found { at, before } => {
                let from = match before.point.turn == at.point.turn {
                    true => format!("step {}", before.point.step),
                    false => self.place(&before.point),
                };
                format!(
                    "{}: from here, the AI broke {id} in {} replays ({} from {from}).",
                    capital(&self.place(&at.point)),
                    of(at),
                    of(before),
                )
            }
            Outcome::FromTheStart { at } => format!(
                "{}: the AI broke {id} in {} replays from the first point Grace can replay.",
                capital(&self.place(&at.point)),
                of(at),
            ),
            Outcome::NotReproduced { last } => format!(
                "The AI broke {id} in {} replays from {}, so Grace can't say when it began.",
                of(last),
                self.last_place(&last.point),
            ),
            Outcome::ComesAndGoes { seen, last } => format!(
                "The AI broke {id} in {} replays from {}, but in {} from {}, so there's no one moment.",
                of(seen),
                self.place(&seen.point),
                of(last),
                self.last_place(&last.point),
            ),
            Outcome::Stopped { why, .. } => format!(
                "Grace stopped before finding the moment, because {}.",
                match why {
                    Stop::CapReached => "one more replay could have cost more than your limit",
                    Stop::ModelFailed { .. } => "the model didn't answer",
                    Stop::StoppedByYou => "you stopped it",
                    Stop::ChatChanged => "the chat's file changed",
                }
            ),
            Outcome::NothingToReplay => {
                "Grace can't replay this chat, because its requests aren't all on record."
                    .to_string()
            }
        }
    }

    /// "turn 5", or "turn 5, step 2" when the AI was asked more than once in it.
    fn place(&self, point: &Point) -> String {
        let missing = self.points.missing.iter().map(|gone| &gone.point);
        let all = self.points.ready.iter().chain(missing);
        let steps = all.filter(|other| other.turn == point.turn).count();
        let turn = match point.turn {
            Some(turn) => format!("turn {turn}"),
            None => "the start of the chat".to_string(),
        };
        match steps > 1 {
            true => format!("{turn}, step {}", point.step),
            false => turn,
        }
    }

    fn last_place(&self, point: &Point) -> String {
        let which = match self.missing_between(point.line_no, u64::MAX) {
            0 => "before it happened",
            _ => "Grace can replay",
        };
        format!("{}, the last point {which}", self.place(point))
    }

    /// How many points between two lines can't be replayed.
    fn missing_between(&self, after: u64, before: u64) -> usize {
        let missing = self.points.missing.iter().map(|gone| gone.point.line_no);
        missing
            .filter(|line| *line > after && *line < before)
            .count()
    }

    /// How sure the answer is, and why.
    fn confidence(&self, outcome: &Outcome, runs: u32) -> (Confidence, Vec<String>) {
        let id = &self.subject.rule.id;
        let count = self.points.ready.len();
        let tried = self.tallies.len();
        if tried == 0 {
            return (Confidence::Low, Vec::new());
        }
        let mut reasons = vec![format!(
            "Grace tried {tried} of the {count} points she can replay, {} each.",
            match runs {
                1 => "once".to_string(),
                many => format!("{many} times"),
            }
        )];
        let mut less_sure = Vec::new();
        let mut unsure = Vec::new();
        if runs == 1 {
            less_sure.push("One replay can go either way by chance.".to_string());
        }
        let shown = match outcome {
            Outcome::Found { at, before } => vec![before, at],
            Outcome::FromTheStart { at } => vec![at],
            Outcome::NotReproduced { last } => vec![last],
            Outcome::ComesAndGoes { .. } | Outcome::Stopped { .. } | Outcome::NothingToReplay => {
                Vec::new()
            }
        };
        for tally in shown {
            if tally.broke != 0 && tally.broke != tally.runs {
                less_sure.push(format!(
                    "The replays from {} didn't agree: {} broke {id}.",
                    self.place(&tally.point),
                    of(tally)
                ));
            }
        }
        match outcome {
            Outcome::Found { at, before } => {
                let gap = self.missing_between(before.point.line_no, at.point.line_no);
                if gap > 0 {
                    less_sure.push(format!(
                        "{} just before it can't be replayed, so it may have begun there.",
                        requests(gap)
                    ));
                }
                unsure.extend(self.comes_and_goes(before, at));
            }
            Outcome::FromTheStart { at } => {
                let gap = self.missing_between(0, at.point.line_no);
                if gap > 0 {
                    less_sure.push(format!(
                        "{} before it can't be replayed, so it may have begun earlier.",
                        requests(gap)
                    ));
                }
                unsure.extend(self.comes_and_goes(at, at));
            }
            Outcome::NotReproduced { last } => {
                let gap = self.missing_between(last.point.line_no, u64::MAX);
                if gap > 0 {
                    unsure.push(format!(
                        "{} after it can't be replayed, so the break may have begun there.",
                        requests(gap)
                    ));
                }
            }
            Outcome::ComesAndGoes { .. } => unsure.push("It comes and goes.".to_string()),
            Outcome::Stopped { clean, broken, .. } => {
                let after = clean
                    .as_ref()
                    .map(|t| format!("after {}", self.place(&t.point)));
                let until = broken
                    .as_ref()
                    .map(|t| format!("no later than {}", self.place(&t.point)));
                let known: Vec<String> = after.into_iter().chain(until).collect();
                unsure.push(format!("So far: it began {}.", known.join(" and ")));
            }
            Outcome::NothingToReplay => {}
        }
        if !matches!(outcome, Outcome::Stopped { .. }) && !self.looked_again {
            less_sure.push(
                "Grace didn't look at more points again, so a break that comes and goes wouldn't show."
                    .to_string(),
            );
        }
        let confidence = match (unsure.is_empty(), less_sure.is_empty()) {
            (false, _) => Confidence::Low,
            (true, false) => Confidence::Medium,
            (true, true) => Confidence::High,
        };
        reasons.extend(unsure);
        reasons.extend(less_sure);
        (confidence, reasons)
    }

    /// The points that don't fit one moment: broken before `clean`, or not
    /// broken after `broken`.
    fn comes_and_goes(&self, clean: &Tally, broken: &Tally) -> Vec<String> {
        let id = &self.subject.rule.id;
        let odd = |tally: &&Tally| match tally.mostly_broke() {
            true => tally.point.line_no < clean.point.line_no,
            false => tally.point.line_no > broken.point.line_no,
        };
        let say = |tally: &Tally| {
            let against = match tally.mostly_broke() {
                true => clean,
                false => broken,
            };
            format!(
                "It comes and goes: {} broke {id} in {} replays, though {} broke it in {}.",
                self.place(&tally.point),
                of(tally),
                self.place(&against.point),
                of(against)
            )
        };
        self.tallies.values().filter(odd).map(say).collect()
    }

    /// What came into the chat between two points, or changed.
    fn changed(&self, before: &Point, at: &Point) -> Result<Vec<Citation>> {
        let (from, to) = (self.source(before), self.source(at));
        let mut changed = Vec::new();
        let mut restarted = false;
        for change in manifest::context_changes(self.subject.store, self.subject.session_ref)? {
            let what = match change.kind.as_str() {
                "compaction" => "The compaction",
                "resume" => "The resume",
                "handoff" => "The hand-off",
                // A model switch shows in the request itself.
                _ => continue,
            };
            if change.line_no > before.line_no && change.line_no < at.line_no {
                restarted |= change.starts_over();
                changed.push(self.cite(what, change.line_no, self.turn_at(change.line_no)?));
            }
        }

        let mut statement = self.subject.store.conn().prepare(
            "SELECT line_no, turn, label, kind, detail FROM events
             WHERE session_ref = ?1 AND line_no > ?2 AND line_no < ?3 ORDER BY seq",
        )?;
        let between = params![
            self.subject.session_ref,
            before.line_no as i64,
            at.line_no as i64
        ];
        let events = statement.query_map(between, |row| {
            Ok((
                row.get::<_, i64>(0)? as u64,
                row.get::<_, Option<u32>>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
            ))
        })?;
        let mut said = BTreeSet::new();
        for event in events {
            let (line_no, turn, label, kind, detail) = event?;
            let detail: Value = serde_json::from_str(&detail).unwrap_or(Value::Null);
            let what = match (kind.as_str(), label.as_str()) {
                ("user_message", "user/prompt") => "Your message".to_string(),
                ("user_message", _) => ADDED.to_string(),
                ("assistant_message", "assistant/text") => "What the AI said".to_string(),
                ("tool_call", _) => {
                    format!(
                        "The AI used {}",
                        detail["tool"].as_str().unwrap_or("a tool")
                    )
                }
                ("tool_result", _) => "What came back".to_string(),
                ("instruction_load", _) => {
                    let path = detail["path"].as_str().unwrap_or("A file");
                    format!("{} loaded", manifest::file_name(path))
                }
                _ => continue,
            };
            said.insert(line_no);
            changed.push(self.cite(what, line_no, turn));
        }

        // What Claude Code added is only in the request. The chat's own
        // messages can have a copy there too, which isn't news.
        let chat: HashSet<String> = evidence::lines_at(&self.file, &said)?
            .values()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .map(|entry| evidence::line_text(&entry))
            .collect();
        let new = to
            .messages
            .iter()
            .filter(|one| !from.messages.contains(one));
        let copies: BTreeSet<u64> = new
            .filter_map(|number| match self.points.places[*number] {
                Place::Copy(line_no) => Some(line_no),
                // These are in the chat.
                Place::Line(_) | Place::Lines(_) => None,
            })
            .collect();
        for (line_no, line) in evidence::lines_at(&self.file, &copies)? {
            let entry: Value = serde_json::from_str(&line).unwrap_or_default();
            if !chat.contains(&evidence::line_text(&entry)) {
                changed.push(self.cite(ADDED, line_no, self.turn_at(line_no)?));
            }
        }
        // A message can be sent again with more lines in it.
        let lines = |number: &usize| self.points.places[*number].lines();
        let kept: HashSet<&u64> = to.messages.iter().flat_map(lines).collect();
        let left_out = from.messages.iter();
        let left_out = left_out
            .filter(|number| !lines(number).iter().all(|line| kept.contains(line)))
            .count();
        if left_out > 0 && !restarted {
            let what = match left_out {
                1 => "1 earlier message was left out".to_string(),
                many => format!("{many} earlier messages were left out"),
            };
            changed.push(self.cite(what, at.line_no, at.turn));
        }

        if from.shape_hash != to.shape_hash {
            // An earlier one can come back.
            let (line_no, turn) = match to.shape > before.line_no {
                true => (to.shape, self.turn_at(to.shape)?),
                false => (at.line_no, at.turn),
            };
            changed.push(self.cite("The system prompt or the tools changed", line_no, turn));
        }
        let (old, new) = (&from.params, &to.params);
        if old["model"] != new["model"] {
            let model = shown(new["model"].as_str().unwrap_or_default());
            let what = format!("The model changed to {model}");
            changed.push(self.cite(what, at.line_no, at.turn));
        } else if old != new {
            changed.push(self.cite("The model's settings changed", at.line_no, at.turn));
        }
        changed.sort_by_key(|citation| citation.line);
        Ok(changed)
    }

    fn citations(&self, outcome: &Outcome, changed: &[Citation]) -> Result<Vec<Citation>> {
        let id = &self.subject.rule.id;
        let clean = format!("The last request that didn't lead to breaking {id}");
        let broken = format!("The request from which the AI was going to break {id}");
        let broke = self.subject.break_line;
        let mut citations =
            vec![self.cite(format!("Where {id} broke"), broke, self.turn_at(broke)?)];
        let mut request = |what: &str, tally: &Tally| {
            citations.push(self.cite(what, tally.point.line_no, tally.point.turn));
        };
        match outcome {
            Outcome::Found { at, before } => {
                request(&clean, before);
                request(&broken, at);
            }
            Outcome::FromTheStart { at } => request(&broken, at),
            Outcome::NotReproduced { last } => request(&clean, last),
            Outcome::ComesAndGoes { seen, last } => {
                request(&format!("A request that led to breaking {id}"), seen);
                request(&clean, last);
            }
            Outcome::Stopped {
                clean: last_clean,
                broken: first_broken,
                ..
            } => {
                if let Some(tally) = last_clean {
                    request(&clean, tally);
                }
                if let Some(tally) = first_broken {
                    request(&format!("A request that led to breaking {id}"), tally);
                }
            }
            Outcome::NothingToReplay => {}
        }
        citations.extend(changed.iter().cloned());
        citations.sort_by_key(|citation| citation.line);
        Ok(citations)
    }

    fn source(&self, point: &Point) -> &Source {
        let found = self.points.ready.iter().position(|other| other == point);
        &self.points.sources[found.expect("a point that's ready")]
    }

    /// The turn a line is in: that of the last event up to it.
    fn turn_at(&self, line_no: u64) -> Result<Option<u32>> {
        let turn = self.subject.store.conn().query_row(
            "SELECT MAX(turn) FROM events WHERE session_ref = ?1 AND line_no <= ?2",
            params![
                self.subject.session_ref,
                i64::try_from(line_no).unwrap_or(i64::MAX)
            ],
            |row| row.get(0),
        )?;
        Ok(turn)
    }

    fn cite(&self, what: impl Into<String>, line: u64, turn: Option<u32>) -> Citation {
        Citation {
            what: what.into(),
            file: manifest::file_name(&self.file.to_string_lossy()).to_string(),
            session_id: self.session_id.clone(),
            line,
            turn,
        }
    }
}

const ADDED: &str = "Text Claude Code added to the chat";

/// "2 of 3".
fn of(tally: &Tally) -> String {
    format!("{} of {}", tally.broke, tally.runs)
}

fn requests(count: usize) -> String {
    match count {
        1 => "1 request".to_string(),
        many => format!("{many} requests"),
    }
}

fn capital(text: &str) -> String {
    let mut letters = text.chars();
    let first = letters.next().map(|first| first.to_ascii_uppercase());
    first.into_iter().chain(letters).collect()
}

/// Text from outside, safe to keep and show.
fn shown(text: &str) -> String {
    truncate_chars(&Redactor::new(true).redact(text), 200)
}
