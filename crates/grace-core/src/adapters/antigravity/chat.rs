//! One of Antigravity's chats, step by step: from its database, or from its
//! log when Grace can't read that. What the database's field numbers mean is
//! in `docs/plans/m9-antigravity-format.md`; Antigravity never published it,
//! so whatever doesn't fit is passed over.

use super::super::parser::str_at;
use super::db::{self, MAX_BLOB, Snapshot};
use super::log::{self, Log};
use super::proto::Message;
use crate::timefmt;
use anyhow::{Context, Result, bail};
use rusqlite::{OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError, Weak};

/// The layout of the database that Grace knows.
const VERSION: u32 = 1;
/// Far more steps than any chat has.
const MAX_STEP: u64 = 4_000_000;
/// How many of an answer's calls to read.
const MAX_CALLS: usize = 400;
/// How long a model's name can be.
const MAX_NAME: usize = 200;
/// Past this, a time isn't one.
const LAST_SECOND: u64 = 253_402_300_799;

pub(crate) const USER_INPUT: &str = "USER_INPUT";
pub(crate) const PLANNER_RESPONSE: &str = "PLANNER_RESPONSE";
pub(super) const CHECKPOINT: &str = "CHECKPOINT";
pub(super) const CONVERSATION_HISTORY: &str = "CONVERSATION_HISTORY";
pub(super) const SYSTEM_MESSAGE: &str = "SYSTEM_MESSAGE";
pub(super) const ERROR_MESSAGE: &str = "ERROR_MESSAGE";

/// The database's numbers for the log's kinds of step.
fn kind_name(step_type: i64) -> Option<&'static str> {
    Some(match step_type {
        5 => "CODE_ACTION",
        7 => "GREP_SEARCH",
        8 => "VIEW_FILE",
        9 => "LIST_DIRECTORY",
        14 => USER_INPUT,
        15 => PLANNER_RESPONSE,
        17 => ERROR_MESSAGE,
        21 => "RUN_COMMAND",
        23 => CHECKPOINT,
        28 => "COMMAND_STATUS",
        98 => CONVERSATION_HISTORY,
        101 => SYSTEM_MESSAGE,
        132 => "GENERIC",
        _ => return None,
    })
}

/// A tool call, as the model asked for it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Asked {
    pub id: String,
    pub tool: String,
    pub args: Value,
}

/// One step, with all it says.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Step {
    pub step: u64,
    /// As the log names it. `None` when Grace doesn't know it.
    pub kind: Option<String>,
    /// The database's number for the kind, when Grace has no name for it.
    pub number: Option<i64>,
    pub at: Option<String>,
    /// The request, the answer, the result or the notice, in full.
    pub text: String,
    pub thinking: usize,
    /// It went wrong, or was stopped.
    pub failed: bool,
    /// It's over. A result that isn't can still change.
    pub finished: bool,
    /// What an answer calls.
    pub calls: Vec<Asked>,
    /// The call that this is the result of.
    pub result_of: Option<Asked>,
}

impl Step {
    pub fn is(&self, kind: &str) -> bool {
        self.kind.as_deref() == Some(kind)
    }
}

/// What Grace looks at in every step before she reads any.
#[derive(Debug, Clone, Default)]
struct Outline {
    step: u64,
    kind: Option<&'static str>,
    at_ms: Option<i64>,
    /// How much the model was given for an answer, in tokens.
    context: u64,
}

/// The last thing Antigravity sent the model. It keeps no earlier ones.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Request {
    /// The steps that came of it, an answer among them.
    pub steps: Vec<u64>,
    pub instructions: String,
    /// The requests in it. The model's own words are left out: a rule that it
    /// repeats hasn't arrived.
    pub asked: Vec<String>,
    /// What tools answered.
    pub results: Vec<String>,
}

impl Request {
    /// What the model was sent to begin with: its instructions, and requests.
    /// A rule in a tool's result, such as Grace's own refusal, came later.
    pub fn told(&self) -> String {
        let asked = self.asked.iter().map(String::as_str);
        let all: Vec<&str> = [self.instructions.as_str()]
            .into_iter()
            .chain(asked)
            .collect();
        all.join("\n")
    }

    /// All that the model had.
    pub fn text(&self) -> String {
        let given = self.asked.iter().chain(&self.results).map(String::as_str);
        let all: Vec<&str> = [self.instructions.as_str()]
            .into_iter()
            .chain(given)
            .collect();
        all.join("\n")
    }
}

enum Source {
    Database(Snapshot),
    Log {
        /// Each result's call: the answer that made it, and which one it was.
        calls: HashMap<u64, (u64, usize)>,
    },
}

pub(crate) struct Chat {
    source: Source,
    log: Option<Log>,
    outline: Vec<Outline>,
    /// Rows or lines that couldn't be read.
    pub bad: u64,
}

/// The log of the chat that `path`, its database or the log itself, belongs to.
pub(super) fn log_path(path: &Path) -> Option<PathBuf> {
    if !is_database(path) {
        return Some(path.to_path_buf());
    }
    let product = path.parent()?.parent()?;
    Some(log_in(product, path.file_stem()?.to_str()?))
}

pub(super) fn log_in(product: &Path, id: &str) -> PathBuf {
    let logs = product.join("brain").join(id).join(".system_generated");
    logs.join("logs").join("transcript_full.jsonl")
}

fn is_database(path: &Path) -> bool {
    path.extension() == Some("db".as_ref())
}

/// Whether Grace knows how this database is laid out, by its first bytes. While
/// it's in use, its version can still be in the `-wal`, so it may be one.
pub(super) fn is_known(path: &Path) -> bool {
    db::version_of(path) == Some(VERSION) || db::is_in_use(path)
}

impl Chat {
    /// Opens a chat by its database or its log. One whose database can't be
    /// read is read from the log; one that's busy is an error, and the next
    /// scan tries again.
    pub fn open(path: &Path) -> Result<Chat> {
        let log_path = log_path(path).filter(|log| log.is_file());
        if !is_database(path) {
            let log = Log::open(path)?;
            return Chat::from_log(log);
        }
        let log = log_path.map(|path| Log::open(&path)).transpose();
        // Busy, or not there any more: that says nothing about what's in it.
        let snapshot = Snapshot::of(path)?;
        let from_database =
            Chat::outlined(snapshot).with_context(|| format!("couldn't read {}", path.display()));
        match (from_database, log) {
            (Ok(mut chat), log) => {
                // Without it only the results' words are missing.
                chat.log = log.unwrap_or_default();
                Ok(chat)
            }
            (Err(_), Ok(Some(log))) => Chat::from_log(log),
            (Err(err), _) => Err(err),
        }
    }

    fn outlined(db: Snapshot) -> Result<Chat> {
        match db.version()? {
            VERSION => {}
            other => {
                bail!("Antigravity wrote it in a layout Grace doesn't know yet (version {other})")
            }
        }
        for table in ["steps", "gen_metadata", "trajectory_metadata_blob"] {
            if !db.has_table(table)? {
                bail!("it has no table {table}");
            }
        }
        let (mut outline, mut bad) = (Vec::new(), 0);
        {
            let mut statement = db.conn.prepare(
                "SELECT idx, CAST(step_type AS INTEGER),
                        CASE WHEN octet_length(metadata) <= ?1 THEN CAST(metadata AS BLOB) END
                 FROM steps ORDER BY idx",
            )?;
            let mut rows = statement.query([MAX_BLOB])?;
            while let Some(row) = rows.next()? {
                let step = u64::try_from(row.get::<_, i64>(0)?).ok();
                let Some(step) = step.filter(|step| *step <= MAX_STEP) else {
                    bad += 1;
                    continue;
                };
                let metadata = row.get::<_, Option<Vec<u8>>>(2)?.unwrap_or_default();
                let metadata = Message(&metadata);
                let used = metadata.get(9).unwrap_or_default();
                let tokens = |field| used.number(field).unwrap_or(0);
                outline.push(Outline {
                    step,
                    kind: kind_name(row.get(1)?),
                    at_ms: time_in(metadata.get(1)),
                    context: tokens(2).saturating_add(tokens(5)),
                });
            }
        }
        Ok(Chat {
            source: Source::Database(db),
            log: None,
            outline,
            bad,
        })
    }

    fn from_log(mut log: Log) -> Result<Chat> {
        let steps: Vec<u64> = log.steps().collect();
        let mut outline = Vec::new();
        let (mut calls, mut waiting) = (HashMap::new(), VecDeque::new());
        let mut bad = log.bad;
        for step in steps {
            let Some(line) = log.line(step).filter(|_| step <= MAX_STEP) else {
                bad += 1;
                continue;
            };
            let kind = str_at(&line, "type").and_then(known_name);
            match kind {
                Some(USER_INPUT) => waiting.clear(),
                Some(PLANNER_RESPONSE) => {
                    let asked = line["tool_calls"].as_array().map_or(0, Vec::len);
                    waiting.extend((0..asked.min(MAX_CALLS)).map(|n| (step, n)));
                }
                _ if is_result(&line) => {
                    // Results come in the order of the calls.
                    calls.extend(waiting.pop_front().map(|call| (step, call)));
                }
                _ => {}
            }
            let tokens = |key: &str| line[key].as_u64().unwrap_or(0);
            outline.push(Outline {
                step,
                kind,
                at_ms: str_at(&line, "created_at").and_then(timefmt::parse_rfc3339_ms),
                context: tokens("input_tokens").saturating_add(tokens("cache_read_tokens")),
            });
        }
        Ok(Chat {
            source: Source::Log { calls },
            log: Some(log),
            outline,
            bad,
        })
    }

    pub fn steps(&self) -> Vec<u64> {
        self.outline.iter().map(|one| one.step).collect()
    }

    /// One step in full. `None` when it isn't there, or can't be read.
    pub fn step(&mut self, step: u64) -> Option<Step> {
        let line = self.log.as_mut().and_then(|log| log.line(step));
        match &self.source {
            Source::Database(db) => step_in(db, step, line.as_ref()).ok()?,
            Source::Log { calls } => {
                let line = line?;
                let result_of = calls.get(&step).copied().and_then(|(answer, n)| {
                    let line = self.log.as_mut()?.line(answer)?;
                    Some(asked_in(&line, answer, n))
                });
                Some(step_of_line(&line, step, result_of))
            }
        }
    }

    /// Checkpoints where the context really shrank: to half or less in the
    /// next answer that says how much it was given. Antigravity also writes
    /// them when nothing was dropped.
    pub fn compactions(&self) -> HashSet<u64> {
        let (mut found, mut before, mut checkpoint) = (HashSet::new(), 0, None);
        for one in &self.outline {
            match one.kind {
                Some(CHECKPOINT) => checkpoint = Some(one.step),
                Some(PLANNER_RESPONSE) if one.context > 0 => {
                    found.extend(checkpoint.take().filter(|_| one.context <= before / 2));
                    before = one.context;
                }
                _ => {}
            }
        }
        found
    }

    /// The model behind each step, as far as the database says.
    pub fn models(&self) -> HashMap<u64, String> {
        let mut models = HashMap::new();
        let Source::Database(db) = &self.source else {
            return models;
        };
        let known: HashSet<u64> = self.outline.iter().map(|one| one.step).collect();
        let _ = each_call(db, "ORDER BY idx", &mut |row| {
            let request = row.get(1).unwrap_or_default();
            let model = request.get(19).filter(|name| name.0.len() <= MAX_NAME);
            let model = model.map(Message::as_text).unwrap_or_default();
            if !model.trim().is_empty() {
                let steps = row.numbers(2).into_iter();
                models.extend(
                    steps
                        .filter(|step| known.contains(step))
                        .map(|step| (step, model.to_string())),
                );
            }
            true
        });
        models
    }

    /// What the model was sent last.
    pub fn request(&self) -> Option<Request> {
        let Source::Database(db) = &self.source else {
            return None;
        };
        let mut found = None;
        let _ = each_call(db, "ORDER BY idx DESC LIMIT 1", &mut |row| {
            let sent = row.get(1).unwrap_or_default();
            let instructions = sent.text(1).unwrap_or_default();
            if instructions.trim().is_empty() {
                return false;
            }
            // 1 is the person, or Antigravity in their name, and 4 a tool.
            let of = |role| {
                let all = sent.all(2);
                all.filter(move |message| message.number(2) == Some(role))
                    .map(|message| message.text(3).unwrap_or_default().into_owned())
                    .collect()
            };
            found = Some(Request {
                steps: row.numbers(2),
                instructions: instructions.into_owned(),
                asked: of(1),
                results: of(4),
            });
            false
        });
        found
    }

    /// The project's folder, as a `file:///` address, and when the chat began.
    fn about(&self) -> (Option<String>, Option<i64>) {
        let Source::Database(db) = &self.source else {
            return (None, None);
        };
        let data = db.conn.query_row(
            "SELECT CAST(data AS BLOB) FROM trajectory_metadata_blob
             WHERE octet_length(data) <= ?1 ORDER BY id = 'main' DESC LIMIT 1",
            [MAX_BLOB],
            |row| row.get::<_, Vec<u8>>(0),
        );
        let data = data.unwrap_or_default();
        let about = Message(&data);
        let folder = about.get(1).and_then(|one| one.text(1));
        (folder.map(Into::into), time_in(about.get(2)))
    }

    pub fn folder(&self) -> Option<String> {
        folder_at(&self.about().0?)
    }

    /// The chat that this one was forked from.
    pub fn parent(&self) -> Option<String> {
        let Source::Database(db) = &self.source else {
            return None;
        };
        if !db.has_table("parent_references").ok()? {
            return None;
        }
        let data = db.conn.query_row(
            "SELECT CAST(data AS BLOB) FROM parent_references
             WHERE octet_length(data) <= ?1 ORDER BY idx LIMIT 1",
            [MAX_BLOB],
            |row| row.get::<_, Vec<u8>>(0),
        );
        Message(&data.optional().ok()??).find_text(3, &is_uuid)
    }

    /// The first step of a fork that isn't a copy of the chat before it. The
    /// log starts there; without one, it's the first since the fork was made.
    pub fn forked_at(&self) -> u64 {
        let in_log = self.log.as_ref().and_then(Log::first);
        if let Some(first) = in_log.filter(|first| *first > 0) {
            return first;
        }
        let made = self.about().1;
        let own = made.and_then(|made| {
            let mut steps = self.outline.iter();
            steps.find(|one| one.at_ms.is_some_and(|at| at >= made))
        });
        match (own, self.outline.last()) {
            (Some(own), _) => own.step,
            // Made, and nothing said in it yet.
            (None, Some(last)) if made.is_some() => last.step + 1,
            _ => 0,
        }
    }
}

/// Goes through the database's calls of the model until `look` has enough.
fn each_call(db: &Snapshot, order: &str, look: &mut dyn FnMut(Message) -> bool) -> Result<()> {
    let mut statement = db.conn.prepare(&format!(
        "SELECT CASE WHEN octet_length(data) <= ?1 THEN CAST(data AS BLOB) END
         FROM gen_metadata {order}"
    ))?;
    let mut rows = statement.query([MAX_BLOB])?;
    while let Some(row) = rows.next()? {
        let data = row.get::<_, Option<Vec<u8>>>(0)?.unwrap_or_default();
        if !look(Message(&data)) {
            break;
        }
    }
    Ok(())
}

fn step_in(db: &Snapshot, step: u64, line: Option<&Value>) -> Result<Option<Step>> {
    let mut statement = db.conn.prepare_cached(
        "SELECT CAST(step_type AS INTEGER), CAST(status AS INTEGER),
                CASE WHEN octet_length(metadata) <= ?2 THEN CAST(metadata AS BLOB) END,
                CASE WHEN octet_length(step_payload) <= ?2 THEN CAST(step_payload AS BLOB) END
         FROM steps WHERE idx = ?1",
    )?;
    let blob = |row: &Row, at: usize| -> rusqlite::Result<Vec<u8>> {
        Ok(row.get::<_, Option<Vec<u8>>>(at)?.unwrap_or_default())
    };
    let found = statement.query_row(params![step as i64, MAX_BLOB], |row| {
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, i64>(1)?,
            blob(row, 2)?,
            blob(row, 3)?,
        ))
    });
    let Some((step_type, status, metadata, payload)) = found.optional()? else {
        return Ok(None);
    };
    let (metadata, payload) = (Message(&metadata), Message(&payload));
    if !metadata.is_whole() || !payload.is_whole() {
        return Ok(None);
    }
    let kind = kind_name(step_type);
    let mut found = Step {
        step,
        kind: kind.map(Into::into),
        number: kind.is_none().then_some(step_type),
        at: time_in(metadata.get(1)).map(timefmt::format_rfc3339_ms),
        // Nobody has seen what 2 and 6 mean in the database itself, only that
        // the log said RUNNING then.
        finished: !matches!(status, 2 | 6),
        failed: matches!(status, 4 | 7),
        ..Step::default()
    };
    let in_log = line.map(log::output);
    match kind {
        Some(USER_INPUT) => {
            let asked = payload.get(19).and_then(|asked| asked.text(2));
            found.text = asked.unwrap_or_default().into_owned();
        }
        Some(PLANNER_RESPONSE) => {
            let answer = payload.get(20).unwrap_or_default();
            found.text = answer.text(1).unwrap_or_default().into_owned();
            found.thinking = answer.text(3).map_or(0, |text| text.chars().count());
            found.calls = answer.all(7).take(MAX_CALLS).map(asked).collect();
        }
        _ => {
            found.result_of = metadata
                .get(4)
                .map(asked)
                .filter(|call| !call.tool.is_empty());
            let (text, finished) = in_log.unwrap_or_default();
            found.text = text;
            found.finished |= finished;
            let exit = line.and_then(|line| line["exit_code"].as_i64());
            found.failed |= exit.is_some_and(|code| code != 0);
        }
    }
    Ok(Some(found))
}

fn asked(call: Message) -> Asked {
    let args = call.text(3).unwrap_or_default();
    Asked {
        id: call.text(1).unwrap_or_default().into_owned(),
        tool: call.text(2).unwrap_or_default().into_owned(),
        args: serde_json::from_str(&args).unwrap_or_default(),
    }
}

/// The log's calls have no id, so they get one from their place.
fn asked_in(line: &Value, step: u64, n: usize) -> Asked {
    let call = &line["tool_calls"][n];
    Asked {
        id: format!("step-{step}-{n}"),
        tool: str_at(call, "name").unwrap_or_default().to_string(),
        args: call["args"].clone(),
    }
}

fn step_of_line(line: &Value, step: u64, result_of: Option<Asked>) -> Step {
    let status = str_at(line, "status").unwrap_or_default();
    let kind = str_at(line, "type").unwrap_or_default();
    let exit = line["exit_code"].as_i64();
    let mut found = Step {
        step,
        kind: Some(kind.to_string()),
        at: str_at(line, "created_at")
            .and_then(timefmt::parse_rfc3339_ms)
            .map(timefmt::format_rfc3339_ms),
        text: str_at(line, "content").unwrap_or_default().to_string(),
        finished: status != "RUNNING",
        failed: matches!(status, "ERROR" | "CANCELED" | "INVALID")
            || exit.is_some_and(|code| code != 0),
        result_of,
        ..Step::default()
    };
    match kind {
        USER_INPUT => {}
        PLANNER_RESPONSE => {
            found.thinking = str_at(line, "thinking").map_or(0, |text| text.chars().count());
            let asked = line["tool_calls"].as_array().map_or(0, Vec::len);
            let calls = (0..asked.min(MAX_CALLS)).map(|n| asked_in(line, step, n));
            found.calls = calls.collect();
        }
        _ => {
            let (text, finished) = log::output(line);
            found.text = text;
            found.finished |= finished;
        }
    }
    found
}

/// The log's name for a kind of step that Grace treats by itself.
fn known_name(name: &str) -> Option<&'static str> {
    [
        USER_INPUT,
        PLANNER_RESPONSE,
        CHECKPOINT,
        CONVERSATION_HISTORY,
        SYSTEM_MESSAGE,
        ERROR_MESSAGE,
    ]
    .into_iter()
    .find(|known| *known == name)
}

fn is_result(line: &Value) -> bool {
    str_at(line, "source") == Some("MODEL") && str_at(line, "type").and_then(known_name).is_none()
}

/// A time in seconds and nanoseconds.
fn time_in(time: Option<Message>) -> Option<i64> {
    let time = time?;
    let seconds = time.number(1).filter(|s| (1..=LAST_SECOND).contains(s))?;
    let nanos = time.number(2).unwrap_or(0).min(999_999_999);
    i64::try_from(seconds * 1000 + nanos / 1_000_000).ok()
}

pub(crate) fn is_uuid(text: &str) -> bool {
    text.len() == 36
        && text.bytes().enumerate().all(|(at, byte)| match at {
            8 | 13 | 18 | 23 => byte == b'-',
            _ => byte.is_ascii_hexdigit(),
        })
}

/// The folder that a `file:///` address names, as its system writes it.
pub(crate) fn folder_at(address: &str) -> Option<String> {
    let rest = address.trim().strip_prefix("file://")?;
    let path = percent_decoded(rest)?;
    let path = match path.strip_prefix('/') {
        // `/c:/work` is a folder on a Windows drive.
        Some(drive) if drive.as_bytes().get(1) == Some(&b':') => {
            crate::paths::capital_drive(&drive.replace('/', "\\"))
        }
        Some(_) => path,
        // A computer's name comes first, as in `//wsl.localhost/Ubuntu/home`.
        None if path.is_empty() => return None,
        None => format!("\\\\{}", path.replace('/', "\\")),
    };
    let whole = path.len() > 3;
    let path = match whole {
        true => path.trim_end_matches(['/', '\\']),
        false => &path,
    };
    (!path.is_empty() && !path.contains('\0')).then(|| path.to_string())
}

fn percent_decoded(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let (mut out, mut at) = (Vec::with_capacity(bytes.len()), 0);
    while let Some(&byte) = bytes.get(at) {
        let code = (byte == b'%')
            .then(|| text.get(at + 1..at + 3))
            .flatten()
            .filter(|code| code.bytes().all(|byte| byte.is_ascii_hexdigit()))
            .and_then(|code| u8::from_str_radix(code, 16).ok());
        out.push(code.unwrap_or(byte));
        at += if code.is_some() { 3 } else { 1 };
    }
    String::from_utf8(out).ok()
}

/// Blocks that Antigravity puts in or beside a request: its voice agent's
/// notes, and facts of its own.
const NOT_THEIRS: [&str; 3] = [
    "talker_agent_context",
    "ADDITIONAL_METADATA",
    "USER_SETTINGS_CHANGE",
];

/// What the person said, without what Antigravity put around it.
pub(crate) fn persons_words(text: &str) -> String {
    const START: &str = "<USER_REQUEST>";
    const END: &str = "</USER_REQUEST>";
    let from = text.find(START).map_or(0, |at| at + START.len());
    let to = text.rfind(END).filter(|to| *to >= from);
    let mut words = text[from..to.unwrap_or(text.len())].to_string();
    for name in NOT_THEIRS {
        let (start, end) = (format!("<{name}>"), format!("</{name}>"));
        while let Some(from) = words.find(&start) {
            // One that never ends takes the rest: better nothing than words
            // the person didn't say.
            let to = words[from..].find(&end);
            let to = to.map_or(words.len(), |at| from + at + end.len());
            words.replace_range(from..to, "");
        }
    }
    words.trim().to_string()
}

/// A chat that several questions share, so it's copied once.
pub(crate) type Shared = Arc<Mutex<Chat>>;

/// The chat someone holds open at the moment.
static OPEN: Mutex<Option<(PathBuf, Weak<Mutex<Chat>>)>> = Mutex::new(None);

type Stamp = (u64, Option<i64>);

/// How big a chat's files are, and when they last changed.
pub(super) fn stamps(path: &Path) -> Vec<Stamp> {
    let log = log_path(path).filter(|log| log != path);
    let files = [Some(path.to_path_buf()), Some(db::wal_of(path)), log];
    let stamp = |path: PathBuf| {
        // By its path: in a folder's list, Windows can be behind with a file
        // that someone has open.
        let Ok(file) = std::fs::metadata(path) else {
            return (0, None);
        };
        let changed = file.modified().ok().and_then(timefmt::system_time_ms);
        (file.len(), changed)
    };
    files.into_iter().flatten().map(stamp).collect()
}

/// A chat, to be read while the answer is held. Whoever asks for the same one
/// meanwhile gets the same copy, also when Antigravity has written more: one
/// look at a busy chat would copy it over and over otherwise.
pub(crate) fn shared(path: &Path) -> Result<Shared> {
    let mut open = OPEN.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((known, chat)) = &*open
        && known == path
        && let Some(chat) = chat.upgrade()
    {
        return Ok(chat);
    }
    let chat = Arc::new(Mutex::new(Chat::open(path)?));
    *open = Some((path.to_path_buf(), Arc::downgrade(&chat)));
    Ok(chat)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_addresses_from_any_system() {
        for (address, folder) in [
            ("file:///c:/work/shop", Some(r"C:\work\shop")),
            ("file:///c%3A/Maple%20%26%20Moss/", Some(r"C:\Maple & Moss")),
            ("file:///home/test/caf%C3%A9", Some("/home/test/café")),
            ("file:///home/100%", Some("/home/100%")),
            ("file:///", Some("/")),
            (
                "file://wsl.localhost/Ubuntu/home",
                Some(r"\\wsl.localhost\Ubuntu\home"),
            ),
            ("file://", None),
            ("https://example.com", None),
            ("file:///a%00b", None),
            ("file:///%FF", None),
        ] {
            assert_eq!(folder_at(address).as_deref(), folder, "{address}");
        }
    }

    #[test]
    fn finds_the_persons_words() {
        for (text, words) in [
            ("Add a button", "Add a button"),
            (
                "<USER_REQUEST>\nAdd\n</USER_REQUEST>\n<ADDITIONAL_METADATA>x</ADDITIONAL_METADATA>",
                "Add",
            ),
            (
                "<USER_REQUEST>a </USER_REQUEST> b</USER_REQUEST>",
                "a </USER_REQUEST> b",
            ),
            ("<talker_agent_context>x</talker_agent_context>Go", "Go"),
            ("Go <talker_agent_context>x", "Go"),
            ("</USER_REQUEST>x<USER_REQUEST>y", "y"),
            ("<USER_SETTINGS_CHANGE>x</USER_SETTINGS_CHANGE>", ""),
        ] {
            assert_eq!(persons_words(text), words, "{text}");
        }
    }

    #[test]
    fn knows_a_uuid() {
        assert!(is_uuid("5b1c0000-0000-4000-8000-000000000001"));
        assert!(!is_uuid("5b1c0000-0000-4000-8000-00000000000g"));
        assert!(!is_uuid("oauth_creds"));
    }
}
